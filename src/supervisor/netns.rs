//! Helpers del netns: `ip`, `nsenter`, vecinos, interfaces y validaciones.
//!
//! Todas las operaciones de este módulo se ejecutan dentro del network
//! namespace del laboratorio (el supervisor ya vive en él), salvo las que
//! usan `nsenter`, que entran temporalmente al netns de otro PID (por
//! ejemplo el de un router anidado). Nunca se toca la red del host.

use super::*;
use crate::protocol::*;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::process::Command;

/// Ejecuta `ip` dentro del netns y devuelve su stdout; si falla, el stderr.
///
/// `args` son los argumentos que siguen a `ip` (por ejemplo
/// `["link", "add", "br0", "type", "bridge"]`). El error incluye la orden
/// completa y el texto de stderr para facilitar el diagnóstico.
pub(super) fn ip(args: &[&str]) -> Result<String> {
    let out = Command::new("ip")
        .args(args)
        .output()
        .context("ejecutando ip")?;
    if !out.status.success() {
        bail!(
            "ip {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// `true` si existe un enlace con ese nombre en el netns del laboratorio.
///
/// Usa `ip link show <name>`; cualquier fallo al lanzar el comando se trata
/// como «no existe» en lugar de propagar el error.
pub(super) fn link_exists(name: &str) -> bool {
    Command::new("ip")
        .args(["link", "show", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Ejecuta una orden dentro del netns de `pid` y devuelve su stdout.
///
/// `nsenter -t <pid> -n -- ip ...` entra al network namespace del proceso
/// `pid` sin cambiar el nuestro. Se usa para inspeccionar o configurar
/// routers netns anidados. Falla si el comando no termina con éxito.
pub(super) fn nsenter_ip(pid: u32, args: &[&str]) -> Result<String> {
    let pid_s = pid.to_string();
    let out = Command::new("nsenter")
        .args(["-t", &pid_s, "-n", "--", "ip"])
        .args(args)
        .output()
        .context("ejecutando nsenter ip")?;
    if !out.status.success() {
        bail!(
            "ip {} (netns {}): {}",
            args.join(" "),
            pid,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Ejecuta un programa dentro del netns de `pid` y falla si devuelve error.
///
/// Genérico para cualquier orden (no solo `ip`), por ejemplo `iptables`.
/// El argv se pasa directamente sin involucrar una shell.
pub(super) fn nsenter_run(pid: u32, args: &[&str]) -> Result<()> {
    let pid_s = pid.to_string();
    let out = Command::new("nsenter")
        .args(["-t", &pid_s, "-n", "--"])
        .args(args)
        .output()
        .context("ejecutando nsenter")?;
    if !out.status.success() {
        bail!(
            "{} (netns {}): {}",
            args.join(" "),
            pid,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Ejecuta un script `sh -c` dentro del netns de `pid`.
///
/// Útil para operaciones simples como escribir en `/proc/sys/...`, donde
/// lanzar un proceso adicional costaría más que usar la shell.
pub(super) fn nsenter_sh(pid: u32, script: &str) -> Result<()> {
    nsenter_run(pid, &["sh", "-c", script])
}

/// Lista las interfaces del netns actual marcando los taps conocidos.
///
/// Consulta `ip -j addr show` y `ip -j -s -d link show` (JSON y con
/// estadísticas/maestro) y delega el parseo en [`parse_ifaces`]. Los taps
/// de las VMs se identifican por nombre para etiquetarlos como `tap`.
pub(super) fn collect_ifaces(vms: &HashMap<String, VmRuntime>) -> Result<Vec<Iface>> {
    let addr_raw = ip(&["-j", "addr", "show"])?;
    let link_raw = ip(&["-j", "-s", "-d", "link", "show"])?;
    let tap_names: Vec<&str> = vms
        .values()
        .flat_map(|v| v.nics.iter().map(|n| n.tap.as_str()))
        .collect();
    parse_ifaces(&addr_raw, &link_raw, &tap_names)
}

/// Parsea la salida de `ip -j neigh show` y devuelve un mapa
/// MAC (minúsculas) → IPs vecinas observadas, omitiendo link-local y
/// entradas fallidas o incompletas.
///
/// Se usa para asociar en la UI las IPs vistas en la tabla vecina con las
/// MAC de las VMs. Si el JSON es inválido devuelve un mapa vacío en lugar de
/// error: la tabla de vecinos es información auxiliar.
pub(super) fn parse_neighbor_ips(raw: &str) -> HashMap<String, Vec<String>> {
    // `let Ok(...) = ... else { ... }` es una forma idiomática de salir pronto
    // si la conversión de JSON falla.
    let Ok(arr) = serde_json::from_str::<Value>(raw) else {
        return HashMap::new();
    };
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Some(items) = arr.as_array() else {
        return map;
    };
    for item in items {
        let state = item["state"].as_str().unwrap_or("");
        if matches!(state, "FAILED" | "INCOMPLETE") {
            continue;
        }
        let mac = item["lladdr"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let dst = item["dst"].as_str().unwrap_or_default().trim();
        // Ignoramos entradas sin MAC/IP y direcciones IPv6 link-local.
        if mac.is_empty() || dst.is_empty() || dst.to_ascii_lowercase().starts_with("fe80:") {
            continue;
        }
        let list = map.entry(mac).or_default();
        // Evitamos duplicar la misma IP si aparece en varias entradas ARP.
        if !list.iter().any(|x| x == dst) {
            list.push(dst.to_string());
        }
    }
    map
}

/// Lee las interfaces del netns de un router (`pid`) para exponer sus MAC y
/// direcciones en el estado lógico sin entrar al netns desde la UI.
pub(super) fn collect_netns_ifaces(pid: u32) -> Result<Vec<Iface>> {
    let addr_raw = nsenter_ip(pid, &["-j", "addr", "show"])?;
    let link_raw = nsenter_ip(pid, &["-j", "-s", "-d", "link", "show"])?;
    parse_ifaces(&addr_raw, &link_raw, &[])
}

/// Construye la lista de interfaces (con direcciones, estado, MAC, master y
/// contadores) a partir del JSON de `ip -j addr` e `ip -j -s -d link`.
///
/// Primero indexa los enlaces por nombre en un `HashMap` (por eso el orden
/// de salida se ordena al final) y luego añade las direcciones IPv4/IPv6 de
/// `addr`. `tap_names` es la lista de taps de VMs que deben marcarse como
/// `tap` aunque `ip` los reporte como otro tipo.
pub(super) fn parse_ifaces(
    addr_raw: &str,
    link_raw: &str,
    tap_names: &[&str],
) -> Result<Vec<Iface>> {
    let addrs: Value = serde_json::from_str(addr_raw).context("JSON de ip addr")?;
    let links: Value = serde_json::from_str(link_raw).context("JSON de ip link")?;
    let mut by_name: HashMap<String, Iface> = HashMap::new();

    if let Some(arr) = links.as_array() {
        for item in arr {
            let name = item["ifname"].as_str().unwrap_or_default().to_string();
            if name.is_empty() {
                continue;
            }
            // `flags` es un array como ["BROADCAST","UP",...].
            let flags = item["flags"].as_array().cloned().unwrap_or_default();
            let up = flags.iter().any(|f| f.as_str() == Some("UP"));
            let kind = if tap_names.contains(&name.as_str()) {
                "tap".to_string()
            } else {
                // Preferimos `info_kind` explícito (bridge, vlan, veth...);
                // si no existe, mapeamos `link_type` a un nombre legible.
                match item["linkinfo"]["info_kind"].as_str() {
                    Some(k) => k.to_string(),
                    None => match item["link_type"].as_str().unwrap_or("") {
                        "loopback" => "loopback".to_string(),
                        "ether" => "ethernet".to_string(),
                        "" => "other".to_string(),
                        other => other.to_string(),
                    },
                }
            };
            // Contadores de bytes: preferimos `stats64` (sin desbordar en 32
            // bits) y caemos a `stats` si el kernel no lo expone.
            let rx = item["stats64"]["rx"]["bytes"]
                .as_u64()
                .or_else(|| item["stats"]["rx_bytes"].as_u64())
                .unwrap_or(0);
            let tx = item["stats64"]["tx"]["bytes"]
                .as_u64()
                .or_else(|| item["stats"]["tx_bytes"].as_u64())
                .unwrap_or(0);
            by_name.insert(
                name.clone(),
                Iface {
                    name: name.clone(),
                    kind,
                    state: if up { "up".into() } else { "down".into() },
                    mac: item["address"].as_str().unwrap_or("").to_string(),
                    mtu: item["mtu"].as_u64().unwrap_or(0) as u32,
                    addresses: Vec::new(),
                    master: item["master"]
                        .as_str()
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty()),
                    rx_bytes: rx,
                    tx_bytes: tx,
                    internal: false,
                },
            );
        }
    }

    if let Some(arr) = addrs.as_array() {
        for item in arr {
            let name = item["ifname"].as_str().unwrap_or_default();
            // `get_mut` devuelve `Some(&mut Iface)` si la interfaz ya estaba
            // en el mapa; si no, ignoramos la entrada.
            if let Some(iface) = by_name.get_mut(name) {
                if let Some(ai) = item["addr_info"].as_array() {
                    for a in ai {
                        let fam = a["family"].as_str().unwrap_or("");
                        let local = a["local"].as_str().unwrap_or("");
                        let prefix = a["prefixlen"].as_u64().unwrap_or(0);
                        if !local.is_empty() && (fam == "inet" || fam == "inet6") {
                            iface.addresses.push(format!("{local}/{prefix}"));
                        }
                    }
                }
            }
        }
    }

    // `HashMap::into_values` consume el mapa; ordenamos por nombre para un
    // resultado determinista.
    let mut list: Vec<Iface> = by_name.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

/// Devuelve la MAC manual normalizada o una MAC local determinista para la
/// NIC `idx` de `vm`.
///
/// Si `opt` está vacío o es solo espacios se genera `mac_for("vm#idx")`;
/// si se indica, se valida y normaliza con [`normalize_mac`].
pub(super) fn resolve_mac(opt: Option<&str>, vm: &str, idx: usize) -> Result<String> {
    match opt.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let mac = normalize_mac(raw)?;
            Ok(mac)
        }
        None => Ok(mac_for(&format!("{vm}#{idx}"))),
    }
}

/// Normaliza una MAC a minúsculas con `:`; rechaza valores no válidos.
///
/// Requiere exactamente seis octetos hexadecimales de dos dígitos separados
/// por `:` y que la MAC sea unicast (bit menos significativo del primer
/// octeto a 0). Devuelve la cadena normalizada en minúsculas.
pub(super) fn normalize_mac(raw: &str) -> Result<String> {
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 6
        || parts
            .iter()
            .any(|p| p.len() != 2 || !p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        bail!("MAC inválida (formato xx:xx:xx:xx:xx:xx): {raw}");
    }
    let first = u8::from_str_radix(parts[0], 16).unwrap_or(0);
    // El bit 0 del primer octeto indica multicast (1) o unicast (0).
    if first & 0x01 != 0 {
        bail!("la MAC debe ser unicast (el primer octeto debe ser par): {raw}");
    }
    Ok(parts
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(":"))
}

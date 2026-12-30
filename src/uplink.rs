//! Helper privilegiado de uplink autorizado.
//!
//! Se ejecuta como root vía `sudo -n` (regla sudoers instalada por
//! `install.sh`), nunca como parte del backend. Su misión es conectar el netns
//! de un laboratorio con el host de dos formas:
//!
//! - **NAT** (`--mode nat`): veth host↔lab con subred determinista
//!   `10.213.<octeto>.0/<prefijo>` (prefijo configurable /24–/30), masquerade
//!   opcional hacia la salida por defecto del host y, opcionalmente, un
//!   servidor DHCP (dnsmasq) escuchando solo en el extremo host del veth.
//! - **Puente L2** (`--mode bridge`): macvlan en modo puente sobre una
//!   interfaz física del host, movida al netns del laboratorio. No asigna IP ni
//!   NAT: expone el laboratorio en el segmento L2 de esa interfaz.
//!
//! También limpia esos recursos al desactivar/borrar el laboratorio o al
//! desinstalar. El estado se guarda en `/run/netlab-uplink/<lab_id>.json`.

use crate::protocol::UplinkMode;
use crate::validate::{validate_id, validate_ifname};
use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

/// Directorio de estado root del helper de uplink.
const STATE_DIR: &str = "/run/netlab-uplink";
/// Nombre del extremo del uplink dentro del netns del laboratorio.
const LAB_IF: &str = "nluplink-l";
/// Prefijo IPv4 mínimo/máximo admitido para la subred del uplink NAT.
const MIN_PREFIX: u8 = 24;
const MAX_PREFIX: u8 = 30;

/// Argumentos del helper (los rellena la CLI con `uplink-helper`).
pub struct UplinkArgs {
    pub lab_pid: Option<u32>,
    pub lab_id: Option<String>,
    pub host_if: String,
    pub nat: bool,
    /// Modo L2: deja el extremo del lab sin IP ni ruta por defecto para que el
    /// supervisor lo conecte al nodo Internet (router, switch o VM).
    pub l2: bool,
    /// `nat` (veth + subred propia) o `bridge` (macvlan sobre interfaz física).
    pub mode: String,
    /// Prefijo IPv4 de la subred del uplink en modo NAT (`24`–`30`).
    pub prefix: u8,
    /// Levanta dnsmasq en el extremo host para repartir IP/DNS por DHCP.
    pub dhcp_server: bool,
    pub cleanup: bool,
}

/// Subred calculada para el uplink NAT de un laboratorio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UplinkNet {
    /// Octeto `10.213.<octet>.0` derivado del id del laboratorio.
    pub octet: u8,
    /// IPv4 del extremo host del veth (`.1`).
    pub host_ip: String,
    /// IPv4 estática del extremo del laboratorio (`.2`).
    pub lab_ip: String,
    /// Subred en notación CIDR (`10.213.<octet>.0/<prefijo>`).
    pub subnet: String,
    /// Máscara decimal de la subred.
    pub netmask: String,
    /// Primera IP del rango DHCP.
    pub dhcp_start: String,
    /// Última IP del rango DHCP.
    pub dhcp_end: String,
}

/// Punto de entrada del helper: crea el uplink o limpia el de un laboratorio.
///
/// Efectos laterales (siempre como root y tras validar el PID del supervisor):
/// crea un veth o macvlan y lo mueve al netns del lab, puede añadir reglas
/// `iptables` de NAT y puede arrancar un dnsmasq ligado solo al veth del
/// uplink. Guarda el estado en `/run/netlab-uplink/<lab_id>.json` para poder
/// limpiarlo después.
pub fn run(args: UplinkArgs) -> Result<()> {
    if unsafe { libc::geteuid() } != 0 {
        bail!("uplink-helper debe ejecutarse como root (sudo)");
    }
    if args.cleanup {
        let lab_id = args
            .lab_id
            .as_deref()
            .ok_or_else(|| anyhow!("falta --lab-id para --cleanup"))?;
        validate_id(lab_id)?;
        return cleanup(lab_id);
    }

    let pid = args.lab_pid.ok_or_else(|| anyhow!("falta --lab-pid"))?;
    let lab_id = args
        .lab_id
        .as_deref()
        .ok_or_else(|| anyhow!("falta --lab-id"))?;
    validate_id(lab_id)?;
    let mode = parse_mode(&args.mode)?;
    validate_prefix(args.prefix)?;
    validate_ifname(&args.host_if)?;
    verify_supervisor_pid(pid, lab_id)?;
    if !Path::new(&format!("/proc/{pid}/ns/net")).exists() {
        bail!("el network namespace del laboratorio (pid {pid}) no existe");
    }

    match mode {
        UplinkMode::Bridge => {
            if args.nat {
                bail!("el modo puente L2 no admite --nat");
            }
            if args.dhcp_server {
                bail!("el servidor DHCP de NetLab solo está disponible en modo NAT");
            }
            if !if_exists(&args.host_if) {
                bail!("la interfaz física {} no existe en el host", args.host_if);
            }
            if args.host_if == LAB_IF {
                bail!("no se puede usar {LAB_IF} como interfaz física de origen");
            }
            let pid_s = pid.to_string();
            run_cmd(
                "ip",
                &[
                    "link",
                    "add",
                    "link",
                    &args.host_if,
                    "name",
                    LAB_IF,
                    "type",
                    "macvlan",
                    "mode",
                    "bridge",
                ],
            )?;
            if let Err(err) = run_cmd("ip", &["link", "set", LAB_IF, "netns", &pid_s]) {
                let _ = run_allow_fail("ip", &["link", "del", LAB_IF]);
                return Err(err);
            }
            let _ = run_allow_fail(
                "nsenter",
                &["-t", &pid_s, "-n", "ip", "link", "set", LAB_IF, "up"],
            );
            let state = serde_json::json!({
                "lab_id": lab_id,
                "lab_pid": pid,
                "host_if": args.host_if,
                "mode": "bridge",
                "nat": false,
                "prefix": args.prefix,
                "dhcp_server": false,
            });
            fs::create_dir_all(STATE_DIR).ok();
            fs::write(format!("{STATE_DIR}/{lab_id}.json"), state.to_string()).ok();
            println!(
                "uplink listo (puente L2 sobre {}): {} <-> netns del lab (sin NAT; DHCP cliente/externo)",
                args.host_if, LAB_IF
            );
            return Ok(());
        }
        UplinkMode::Nat => {}
    }

    if args.prefix == 30 && args.dhcp_server {
        bail!(
            "el prefijo /30 no admite servidor DHCP del uplink (solo queda una IP útil); usa /29 o mayor"
        );
    }
    if if_exists(&args.host_if) {
        bail!(
            "ya existe la interfaz {} en el host; indica otro --host-if o elimínala antes",
            args.host_if
        );
    }
    let net = uplink_subnet(lab_id, args.prefix)?;
    let pid_s = pid.to_string();

    // 1. veth en el host y mover el extremo del laboratorio a su netns.
    run_cmd(
        "ip",
        &[
            "link",
            "add",
            &args.host_if,
            "type",
            "veth",
            "peer",
            "name",
            LAB_IF,
        ],
    )?;
    if let Err(err) = run_cmd("ip", &["link", "set", LAB_IF, "netns", &pid_s]) {
        let _ = run_allow_fail("ip", &["link", "del", &args.host_if]);
        return Err(err);
    }
    if let Err(err) = run_cmd(
        "ip",
        &[
            "addr",
            "add",
            &format!("{}/{}", net.host_ip, args.prefix),
            "dev",
            &args.host_if,
        ],
    ) {
        let _ = run_allow_fail("ip", &["link", "del", &args.host_if]);
        return Err(err);
    }
    run_cmd("ip", &["link", "set", &args.host_if, "up"])?;

    // 2. Configurar el extremo dentro del netns del laboratorio. En modo L2
    // no se asigna IP ni ruta: el supervisor mueve/esclaviza el extremo según
    // el cable del nodo Internet.
    if !args.l2 {
        run_cmd(
            "nsenter",
            &[
                "-t",
                &pid_s,
                "-n",
                "ip",
                "addr",
                "add",
                &format!("{}/{}", net.lab_ip, args.prefix),
                "dev",
                LAB_IF,
            ],
        )?;
        run_cmd(
            "nsenter",
            &["-t", &pid_s, "-n", "ip", "link", "set", LAB_IF, "up"],
        )?;
        run_allow_fail(
            "nsenter",
            &[
                "-t",
                &pid_s,
                "-n",
                "ip",
                "route",
                "replace",
                "default",
                "via",
                &net.host_ip,
            ],
        );
    }

    // 3. Guardar estado para poder limpiar después (aunque el netns muera).
    // Si se activa NAT, se fija la interfaz de salida actual del host para
    // poder retirar exactamente las mismas reglas aunque la ruta cambie.
    let nat_if = if args.nat {
        Some(default_route_if().context("no se encontró una ruta por defecto en el host")?)
    } else {
        None
    };
    fs::create_dir_all(STATE_DIR).ok();
    let state = serde_json::json!({
        "lab_id": lab_id,
        "lab_pid": pid,
        "host_if": args.host_if,
        "mode": "nat",
        "octet": net.octet,
        "host_ip": net.host_ip,
        "lab_ip": net.lab_ip,
        "subnet": net.subnet,
        "prefix": args.prefix,
        "nat": args.nat,
        "uplink_if": nat_if,
        "l2": args.l2,
        "dhcp_server": args.dhcp_server,
    });
    fs::write(format!("{STATE_DIR}/{lab_id}.json"), state.to_string()).ok();

    // 4. NAT opcional hacia la salida por defecto del host.
    if let Some(uplink_if) = nat_if.as_deref() {
        if let Err(err) = enable_nat(&net.subnet, uplink_if) {
            cleanup_nat(&net.subnet, Some(uplink_if));
            let _ = run_allow_fail("ip", &["link", "del", &args.host_if]);
            let _ = fs::remove_file(format!("{STATE_DIR}/{lab_id}.json"));
            return Err(err);
        }
    }

    // 5. Servidor DHCP opcional (dnsmasq) ligado solo al veth del uplink.
    if args.dhcp_server {
        if let Err(err) = start_dnsmasq(lab_id, &args.host_if, &net, args.prefix) {
            if args.nat {
                cleanup_nat(&net.subnet, nat_if.as_deref());
            }
            let _ = run_allow_fail("ip", &["link", "del", &args.host_if]);
            let _ = fs::remove_file(format!("{STATE_DIR}/{lab_id}.json"));
            return Err(err);
        }
    }

    let mode_text = if args.l2 {
        "L2, extremo colocado por el cable Internet"
    } else {
        "L3"
    };
    let dhcp_text = if args.dhcp_server {
        format!(
            "servidor DHCP {}–{} por {}",
            net.dhcp_start, net.dhcp_end, net.netmask
        )
    } else {
        "sin servidor DHCP".to_string()
    };
    if args.nat {
        println!(
            "uplink listo ({mode_text}): {} {}/{} <-> {LAB_IF} {}/{} (NAT a Internet activado; {dhcp_text})",
            args.host_if, net.host_ip, args.prefix, net.lab_ip, args.prefix
        );
    } else {
        println!(
            "uplink listo ({mode_text}): {} {}/{} <-> {LAB_IF} {}/{} (sin NAT: solo host↔lab; {dhcp_text})",
            args.host_if, net.host_ip, args.prefix, net.lab_ip, args.prefix
        );
    }
    Ok(())
}

/// Interpreta el nombre del modo de salida recibido por la CLI.
fn parse_mode(raw: &str) -> Result<UplinkMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nat" | "l3" => Ok(UplinkMode::Nat),
        "bridge" | "puente" => Ok(UplinkMode::Bridge),
        other => bail!("modo de uplink inválido: {other} (usa nat o bridge)"),
    }
}

/// Valida el prefijo IPv4 admitido para la subred del uplink.
pub fn validate_prefix(prefix: u8) -> Result<()> {
    if !(MIN_PREFIX..=MAX_PREFIX).contains(&prefix) {
        bail!("prefijo IPv4 inválido: /{prefix} (usa /24 a /30)");
    }
    Ok(())
}

/// Calcula la subred determinista `/prefijo` del laboratorio.
pub fn uplink_subnet(lab_id: &str, prefix: u8) -> Result<UplinkNet> {
    validate_prefix(prefix)?;
    let octet = (fnv1a(lab_id.as_bytes()) % 250) as u8 + 1;
    let base = ipv4([10, 213, octet, 0]);
    let size = 1u32 << (32 - prefix);
    let broadcast = base + size - 1;
    let last = broadcast - 1;
    let host = base + 1;
    let lab = base + 2;
    let start_off = match prefix {
        30 => 2,
        24 => 10,
        _ => 3,
    };
    let start = base + start_off.min(size.saturating_sub(2).max(1));
    let end = last.max(start);
    Ok(UplinkNet {
        octet,
        host_ip: ipv4_to_string(host),
        lab_ip: ipv4_to_string(lab),
        subnet: format!("{}/{}", ipv4_to_string(base), prefix),
        netmask: ipv4_to_string(netmask_u32(prefix)),
        dhcp_start: ipv4_to_string(start),
        dhcp_end: ipv4_to_string(end),
    })
}

fn ipv4(parts: [u8; 4]) -> u32 {
    u32::from_be_bytes(parts)
}

fn ipv4_to_string(ip: u32) -> String {
    let b = ip.to_be_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

fn netmask_u32(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

/// Activa `ip_forward` y añade las reglas de NAT/forward para `subnet`.
/// Las reglas se comprueban antes de insertarlas para no duplicarlas.
fn enable_nat(subnet: &str, uplink: &str) -> Result<()> {
    fs::write("/proc/sys/net/ipv4/ip_forward", "1\n").context("activando net.ipv4.ip_forward")?;
    if !iptables_rule_exists(&[
        "-t",
        "nat",
        "-C",
        "POSTROUTING",
        "-s",
        subnet,
        "-o",
        uplink,
        "-j",
        "MASQUERADE",
    ]) {
        run_cmd(
            "iptables",
            &[
                "-t",
                "nat",
                "-A",
                "POSTROUTING",
                "-s",
                subnet,
                "-o",
                uplink,
                "-j",
                "MASQUERADE",
            ],
        )?;
    }
    if !iptables_rule_exists(&["-C", "FORWARD", "-s", subnet, "-j", "ACCEPT"]) {
        run_cmd("iptables", &["-I", "FORWARD", "-s", subnet, "-j", "ACCEPT"])?;
    }
    if !iptables_rule_exists(&[
        "-C",
        "FORWARD",
        "-d",
        subnet,
        "-m",
        "conntrack",
        "--ctstate",
        "RELATED,ESTABLISHED",
        "-j",
        "ACCEPT",
    ]) {
        run_cmd(
            "iptables",
            &[
                "-I",
                "FORWARD",
                "-d",
                subnet,
                "-m",
                "conntrack",
                "--ctstate",
                "RELATED,ESTABLISHED",
                "-j",
                "ACCEPT",
            ],
        )?;
    }
    Ok(())
}

/// Arranca dnsmasq ligado únicamente al veth del uplink para repartir DHCP
/// (IP, puerta de enlace y DNS) a las VMs/routers del segmento del lab.
fn start_dnsmasq(lab_id: &str, host_if: &str, net: &UplinkNet, prefix: u8) -> Result<()> {
    if Command::new("dnsmasq")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| !s.success())
        .unwrap_or(true)
    {
        bail!("dnsmasq no está instalado; instálalo para usar el servidor DHCP del uplink");
    }
    fs::create_dir_all(STATE_DIR).context("creando el directorio de estado del uplink")?;
    let pid_file = format!("{STATE_DIR}/{lab_id}.dnsmasq.pid");
    let lease_file = format!("{STATE_DIR}/{lab_id}.leases");
    let _ = fs::remove_file(&pid_file);
    let _ = fs::remove_file(&lease_file);
    let size = 1u32 << (32 - prefix);
    let lease_time = if size <= 4 { "5m" } else { "12h" };
    let range = format!(
        "{},{},{},{}",
        net.dhcp_start, net.dhcp_end, net.netmask, lease_time
    );
    let out = Command::new("dnsmasq")
        .arg("--conf-file=/dev/null")
        .arg("--user=root")
        .arg("--port=0")
        .arg(format!("--pid-file={pid_file}"))
        .arg(format!("--dhcp-leasefile={lease_file}"))
        .arg(format!("--interface={host_if}"))
        .arg("--bind-interfaces")
        .arg("--dhcp-authoritative")
        .arg(format!("--dhcp-range={range}"))
        .arg(format!("--dhcp-option=option:router,{}", net.host_ip))
        .arg(format!(
            "--dhcp-option=option:dns-server,{}",
            host_dns_servers().join(",")
        ))
        .output()
        .context("ejecutando dnsmasq para el uplink")?;
    if !out.status.success() {
        let _ = fs::remove_file(&pid_file);
        bail!(
            "no se pudo iniciar el servidor DHCP del uplink: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if !Path::new(&pid_file).exists() {
        bail!("dnsmasq no dejó archivo de PID; el servidor DHCP no arrancó");
    }
    Ok(())
}

/// DNS IPv4 no locales que anunciar por DHCP (lee `/etc/resolv.conf` y usa
/// servidores públicos como respaldo). Evita anunciar 127.0.0.53 del host.
fn host_dns_servers() -> Vec<String> {
    let mut servers = Vec::new();
    if let Ok(text) = fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() != Some("nameserver") {
                continue;
            }
            let Some(raw) = parts.next() else {
                continue;
            };
            let Ok(ip) = raw.parse::<std::net::Ipv4Addr>() else {
                continue;
            };
            if ip.is_loopback() || ip.is_unspecified() || servers.contains(&ip.to_string()) {
                continue;
            }
            servers.push(ip.to_string());
            if servers.len() >= 2 {
                break;
            }
        }
    }
    if servers.is_empty() {
        servers.push("1.1.1.1".into());
        servers.push("8.8.8.8".into());
    }
    servers
}

/// Detiene el dnsmasq del uplink si estaba activo (mejor esfuerzo).
fn stop_dnsmasq(lab_id: &str) {
    let pid_file = format!("{STATE_DIR}/{lab_id}.dnsmasq.pid");
    if let Ok(text) = fs::read_to_string(&pid_file) {
        if let Ok(pid) = text.trim().parse::<i32>() {
            if pid > 1 && proc_is_dnsmasq(pid) {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                for _ in 0..20 {
                    if unsafe { libc::kill(pid, 0) } != 0 {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                if unsafe { libc::kill(pid, 0) } == 0 && proc_is_dnsmasq(pid) {
                    unsafe {
                        libc::kill(pid, libc::SIGKILL);
                    }
                }
            }
        }
    }
    let _ = fs::remove_file(&pid_file);
    let _ = fs::remove_file(format!("{STATE_DIR}/{lab_id}.leases"));
}

fn proc_is_dnsmasq(pid: i32) -> bool {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| String::from_utf8_lossy(&bytes).contains("dnsmasq"))
        .unwrap_or(false)
}

/// Elimina las reglas de NAT/forward de `subnet` (mejor esfuerzo).
fn cleanup_nat(subnet: &str, uplink_if: Option<&str>) {
    let uplink = uplink_if.map(str::to_string).or_else(default_route_if);
    if let Some(uplink) = uplink {
        let _ = run_allow_fail(
            "iptables",
            &[
                "-t",
                "nat",
                "-D",
                "POSTROUTING",
                "-s",
                subnet,
                "-o",
                &uplink,
                "-j",
                "MASQUERADE",
            ],
        );
    }
    let _ = run_allow_fail("iptables", &["-D", "FORWARD", "-s", subnet, "-j", "ACCEPT"]);
    let _ = run_allow_fail(
        "iptables",
        &[
            "-D",
            "FORWARD",
            "-d",
            subnet,
            "-m",
            "conntrack",
            "--ctstate",
            "RELATED,ESTABLISHED",
            "-j",
            "ACCEPT",
        ],
    );
}

/// Limpia el uplink de un laboratorio leyendo su estado guardado.
fn cleanup(lab_id: &str) -> Result<()> {
    let path = format!("{STATE_DIR}/{lab_id}.json");
    let state: serde_json::Value = match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
        Err(_) => {
            println!("sin estado de uplink para {lab_id}");
            return Ok(());
        }
    };
    if state["dhcp_server"].as_bool().unwrap_or(false) {
        stop_dnsmasq(lab_id);
    }
    let host_if = state["host_if"].as_str().unwrap_or("nluplink0");
    let mode = state["mode"].as_str().unwrap_or("nat");
    if mode == "bridge" {
        if let Some(pid) = state["lab_pid"].as_u64() {
            let pid_u32 = u32::try_from(pid).unwrap_or(0);
            let pid_s = pid.to_string();
            // Solo entra en el netns si el PID sigue siendo el supervisor de
            // este laboratorio (evita PIDs reciclados tras reinicios).
            if pid_u32 > 0
                && verify_supervisor_pid(pid_u32, lab_id).is_ok()
                && Path::new(&format!("/proc/{pid}/ns/net")).exists()
            {
                let _ = run_allow_fail(
                    "nsenter",
                    &["-t", &pid_s, "-n", "ip", "link", "del", LAB_IF],
                );
            }
        }
        if if_exists(LAB_IF) {
            let _ = run_allow_fail("ip", &["link", "del", LAB_IF]);
        }
    } else {
        if state["nat"].as_bool().unwrap_or(false) {
            let subnet = state["subnet"].as_str().map(str::to_string).or_else(|| {
                state["octet"]
                    .as_u64()
                    .map(|octet| format!("10.213.{octet}.0/30"))
            });
            if let Some(subnet) = subnet {
                let uplink_if = state["uplink_if"].as_str();
                cleanup_nat(&subnet, uplink_if);
            }
        }
        if if_exists(host_if) {
            let _ = run_allow_fail("ip", &["link", "del", host_if]);
        }
    }
    let _ = fs::remove_file(&path);
    println!("uplink de {lab_id} limpiado");
    Ok(())
}

/// Comprueba que el PID pertenece a un supervisor de NetLab de este laboratorio.
/// Evita que la regla sudoers del helper se pueda usar para entrar en el netns
/// de un proceso arbitrario del host.
fn verify_supervisor_pid(pid: u32, lab_id: &str) -> Result<()> {
    let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
        .with_context(|| format!("no se pudo leer /proc/{pid}/cmdline"))?;
    let args: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    let is_supervisor = args.iter().any(|a| a == "supervisor")
        && args.windows(2).any(|w| w[0] == "--lab" && w[1] == lab_id);
    if !is_supervisor {
        bail!("el PID {pid} no es el supervisor del laboratorio {lab_id}");
    }
    if let Ok(owner) =
        std::fs::metadata(format!("/proc/{pid}")).map(|m| std::os::unix::fs::MetadataExt::uid(&m))
    {
        if let Some(sudo_uid) = std::env::var("SUDO_UID")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
        {
            if owner != sudo_uid {
                bail!("el supervisor del laboratorio pertenece a otro usuario");
            }
        }
    }
    Ok(())
}

/// Hash FNV-1a de 32 bits; elige de forma estable el octeto de la subred del lab.
fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in bytes {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// `true` si existe una interfaz con ese nombre en el namespace actual.
fn if_exists(name: &str) -> bool {
    Command::new("ip")
        .args(["link", "show", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Interfaz de salida de la ruta por defecto del host, si existe.
fn default_route_if() -> Option<String> {
    let out = Command::new("ip")
        .args(["route", "show", "default"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        while let Some(part) = parts.next() {
            if part == "dev" {
                return parts.next().map(|s| s.to_string());
            }
        }
    }
    None
}

/// `true` si `iptables <args>` (normalmente `-C ...`) encuentra la regla.
fn iptables_rule_exists(args: &[&str]) -> bool {
    Command::new("iptables")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Ejecuta un comando y convierte un código de salida distinto de 0 en error.
fn run_cmd(program: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("ejecutando {program}"))?;
    if !out.status.success() {
        bail!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Ejecuta un comando ignorando errores; devuelve si terminó con éxito.
fn run_allow_fail(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::UplinkInfo;

    #[test]
    fn subred_24_30_es_determinista_y_no_solapa() {
        let a = uplink_subnet("labA", 24).expect("subred /24");
        let b = uplink_subnet("labB", 24).expect("subred /24");
        assert_ne!(
            a.octet, b.octet,
            "laboratorios distintos usan octetos distintos"
        );
        assert_eq!(a.host_ip, format!("10.213.{}.1", a.octet));
        assert_eq!(a.lab_ip, format!("10.213.{}.2", a.octet));
        assert_eq!(a.subnet, format!("10.213.{}.0/24", a.octet));
        assert_eq!(a.netmask, "255.255.255.0");
        assert_eq!(a.dhcp_start, format!("10.213.{}.10", a.octet));
        assert_eq!(a.dhcp_end, format!("10.213.{}.254", a.octet));

        let c = uplink_subnet("labA", 29).expect("subred /29");
        assert_eq!(c.subnet, format!("10.213.{}.0/29", c.octet));
        assert_eq!(c.netmask, "255.255.255.248");
        assert_eq!(c.dhcp_start, format!("10.213.{}.3", c.octet));
        assert_eq!(c.dhcp_end, format!("10.213.{}.6", c.octet));

        let d = uplink_subnet("labA", 30).expect("subred /30");
        assert_eq!(d.netmask, "255.255.255.252");
        assert_eq!(d.dhcp_start, d.lab_ip);
        assert_eq!(d.dhcp_end, d.lab_ip);

        let e = uplink_subnet("labA", 28).expect("subred /28");
        assert_eq!(e.netmask, "255.255.255.240");
        assert_eq!(e.dhcp_start, format!("10.213.{}.3", e.octet));
        assert_eq!(e.dhcp_end, format!("10.213.{}.14", e.octet));
    }

    #[test]
    fn prefijos_y_modos_invalidos_se_rechazan() {
        assert!(uplink_subnet("lab", 23).is_err());
        assert!(uplink_subnet("lab", 31).is_err());
        assert_eq!(parse_mode("nat").expect("nat"), UplinkMode::Nat);
        assert_eq!(parse_mode("bridge").expect("bridge"), UplinkMode::Bridge);
        assert!(parse_mode("otro").is_err());
        assert!(validate_prefix(24).is_ok());
        assert!(validate_prefix(30).is_ok());
        assert!(validate_prefix(16).is_err());
    }

    #[test]
    fn info_por_defecto_es_compatible() {
        let info: UplinkInfo = serde_json::from_str(
            r#"{"host_if":"nluplink0","host_ip":"10.213.1.1","lab_ip":"10.213.1.2","subnet":"10.213.1.0/30","nat":true}"#,
        )
        .expect("JSON antiguo");
        assert_eq!(info.mode, UplinkMode::Nat);
        assert_eq!(info.prefix, 24);
        assert!(info.nat);
        assert!(!info.dhcp_server);
    }
}

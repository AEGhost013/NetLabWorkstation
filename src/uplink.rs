//! Helper privilegiado de uplink autorizado.
//!
//! Se ejecuta como root vía `sudo -n` (regla sudoers instalada por
//! `install.sh`), nunca como parte del backend. Su única misión es conectar el
//! netns de un laboratorio con el host mediante un veth y, solo si el usuario
//! lo autoriza con `--nat`, añadir las reglas de masquerade/forward para la
//! subred /30 asignada al laboratorio. También limpia esos recursos al borrar
//! el laboratorio o al desinstalar.

use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Helper privilegiado de uplink (se ejecuta como root vía sudo, nunca el backend).
///
const STATE_DIR: &str = "/run/netlab-uplink";
const LAB_IF: &str = "nluplink-l";

/// Argumentos del helper (los rellena la CLI con `uplink-helper`).
pub struct UplinkArgs {
    pub lab_pid: Option<u32>,
    pub lab_id: Option<String>,
    pub host_if: String,
    pub nat: bool,
    /// Modo L2: deja el extremo del lab sin IP ni ruta por defecto para que el
    /// supervisor lo conecte al nodo Internet (router, switch o VM).
    pub l2: bool,
    pub cleanup: bool,
}

/// Punto de entrada del helper: crea el uplink o limpia el de un laboratorio.
///
/// Crea un veth entre el host (`host_if`) y el netns del laboratorio, asigna
/// un /30 determinista (`10.213.<octeto>.0/30`) y, solo si se pide `nat`,
/// añade masquerade/forward para esa subred. El estado se guarda en
/// `/run/netlab-uplink/<lab_id>.json` para poder limpiarlo después.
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
    validate_ifname(&args.host_if)?;
    verify_supervisor_pid(pid, lab_id)?;
    if !Path::new(&format!("/proc/{pid}/ns/net")).exists() {
        bail!("el network namespace del laboratorio (pid {pid}) no existe");
    }
    if if_exists(&args.host_if) {
        bail!(
            "ya existe la interfaz {} en el host; indica otro --host-if o elimínala antes",
            args.host_if
        );
    }

    let octet = (fnv1a(lab_id.as_bytes()) % 250) as u8 + 1;
    let subnet = format!("10.213.{octet}.0/30");
    let host_ip = format!("10.213.{octet}.1");
    let lab_ip = format!("10.213.{octet}.2");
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
    run_cmd("ip", &["link", "set", LAB_IF, "netns", &pid_s])?;
    run_cmd(
        "ip",
        &[
            "addr",
            "add",
            &format!("{host_ip}/30"),
            "dev",
            &args.host_if,
        ],
    )?;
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
                &format!("{lab_ip}/30"),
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
                "-t", &pid_s, "-n", "ip", "route", "replace", "default", "via", &host_ip,
            ],
        );
    }

    // 3. Guardar estado para poder limpiar después (aunque el netns muera).
    fs::create_dir_all(STATE_DIR).ok();
    let state = serde_json::json!({
        "lab_id": lab_id,
        "host_if": args.host_if,
        "octet": octet,
        "host_ip": host_ip,
        "lab_ip": lab_ip,
        "subnet": subnet,
        "nat": args.nat,
        "l2": args.l2,
    });
    fs::write(format!("{STATE_DIR}/{lab_id}.json"), state.to_string()).ok();

    // 4. NAT opcional hacia la salida por defecto del host.
    if args.nat {
        if let Err(err) = enable_nat(&subnet) {
            cleanup_nat(&subnet);
            let _ = run_allow_fail("ip", &["link", "del", &args.host_if]);
            let _ = fs::remove_file(format!("{STATE_DIR}/{lab_id}.json"));
            return Err(err);
        }
    }
    let mode = if args.l2 {
        "L2, extremo colocado por el cable Internet"
    } else {
        "L3"
    };
    if args.nat {
        println!(
            "uplink listo ({mode}): {} {host_ip}/30 <-> {LAB_IF} {lab_ip}/30 (NAT a Internet activado)",
            args.host_if
        );
    } else {
        println!(
            "uplink listo ({mode}): {} {host_ip}/30 <-> {LAB_IF} {lab_ip}/30 (sin NAT: solo host↔lab)",
            args.host_if
        );
    }
    Ok(())
}

/// Activa `ip_forward` y añade las reglas de NAT/forward para `subnet`.
/// Las reglas se comprueban antes de insertarlas para no duplicarlas.
fn enable_nat(subnet: &str) -> Result<()> {
    fs::write("/proc/sys/net/ipv4/ip_forward", "1\n").context("activando net.ipv4.ip_forward")?;
    let uplink = default_route_if().context("no se encontró una ruta por defecto en el host")?;
    if !iptables_rule_exists(&[
        "-t",
        "nat",
        "-C",
        "POSTROUTING",
        "-s",
        subnet,
        "-o",
        &uplink,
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
                &uplink,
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

/// Elimina las reglas de NAT/forward de `subnet` (mejor esfuerzo).
fn cleanup_nat(subnet: &str) {
    if let Some(uplink) = default_route_if() {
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
    let host_if = state["host_if"].as_str().unwrap_or("nluplink0");
    if state["nat"].as_bool().unwrap_or(false) {
        if let Some(octet) = state["octet"].as_u64() {
            cleanup_nat(&format!("10.213.{octet}.0/30"));
        }
    }
    if if_exists(host_if) {
        let _ = run_allow_fail("ip", &["link", "del", host_if]);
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

/// Valida el id de laboratorio recibido por el helper (sin rutas ni `..`).
fn validate_id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("id de laboratorio inválido");
    }
    Ok(())
}

/// Valida un nombre de interfaz Linux (máx. 15 caracteres, sin `-` inicial).
fn validate_ifname(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 15
        || name.starts_with('-')
        || name == "lo"
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de interfaz inválido: {name}");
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

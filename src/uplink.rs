//! Helper privilegiado de uplink autorizado.
//!
//! Se ejecuta como root vía `sudo -n` (regla sudoers instalada por
//! `install.sh`), nunca como parte del backend. Su única misión es conectar el
//! netns de un laboratorio con el host mediante un veth y, solo si el usuario
//! lo autoriza con `--nat`, añadir las reglas de masquerade/forward para la
//! subred /30 asignada al laboratorio. También limpia esos recursos al borrar
//! el laboratorio o al desinstalar.
//!
//! Seguridad y conceptos para principiantes:
//! - Este código solo se ejecuta como root (comprobado con `geteuid`); el
//!   backend nunca modifica `ip`/`iptables` del host directamente.
//! - La regla sudoers limita a `sudo -n <binario> uplink-helper`; aun así el
//!   helper valida `lab_id`, `host_if` y que el PID sea realmente el supervisor
//!   del laboratorio indicado (`verify_supervisor_pid`).
//! - El estado creado se persiste como JSON en `/run/netlab-uplink/<lab_id>.json`
//!   para poder limpiarlo aunque el namespace ya no exista.
//! - `Result<T>` + `?` propaga errores; `bail!` devuelve un error inmediato y
//!   `Context` añade mensajes explicativos.

use crate::validate::{validate_id, validate_ifname};
use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Directorio donde el helper guarda un JSON de estado por laboratorio.
const STATE_DIR: &str = "/run/netlab-uplink";
/// Nombre fijo del extremo del veth dentro del netns del laboratorio.
const LAB_IF: &str = "nluplink-l";

/// Argumentos del helper (los rellena la CLI con `uplink-helper`).
///
/// Las opciones corresponden a los flags `--lab-pid`, `--lab-id`, `--host-if`,
/// `--nat`, `--l2` y `--cleanup`; los campos son `Option` cuando el flag es
/// opcional y se validan en [`run`].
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
///
/// Efectos laterales en el host: crea un veth (`host_if`) con IP y lo levanta,
/// mueve el otro extremo (`LAB_IF`) al netns del PID del supervisor, y en modo
/// L3 configura IP/ruta por defecto dentro del lab. Con `--nat` activa
/// `ip_forward` y añade reglas `iptables`; si algo falla durante el NAT, revierte
/// las reglas y borra la interfaz y el estado. No devuelve texto: los mensajes
/// de resumen se imprimen por stdout para que los muestre el backend.
///
/// Errores: no es root, faltan argumentos, validación fallida, PID que no es el
/// supervisor del lab, interfaz del host ya existente o fallo de un comando
/// (`ip`, `nsenter`, `iptables`).
pub fn run(args: UplinkArgs) -> Result<()> {
    // `geteuid` es una llamada libc; se envuelve en `unsafe` porque el
    // compilador no puede comprobar sus garantías. Debe ser root real/efectivo.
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

    // El octeto se deriva del id con FNV-1a para que el mismo laboratorio
    // reciba siempre la misma /30 (el backend usa la misma fórmula en
    // `manager::uplink_octet`). Se limita a 1..=250 para evitar redes raras.
    let octet = (fnv1a(lab_id.as_bytes()) % 250) as u8 + 1;
    let subnet = format!("10.213.{octet}.0/30");
    let host_ip = format!("10.213.{octet}.1");
    let lab_ip = format!("10.213.{octet}.2");
    let pid_s = pid.to_string();

    // 1. veth en el host y mover el extremo del laboratorio a su netns.
    // `ip link add ... type veth peer name ...` crea un par de interfaces
    // conectadas; luego se mete el extremo `LAB_IF` en el netns del PID.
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
    // `nsenter -t <pid> -n` ejecuta el comando dentro del network namespace
    // de ese proceso, que es donde vive la red del laboratorio.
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
    // Los errores de creación/escritura se ignoran a propósito (`.ok()`): es
    // información auxiliar y no debe tumbar un uplink ya creado.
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
    // Si falla a mitad, se intenta revertir todo (reglas, interfaz, estado)
    // antes de devolver el error para no dejar restos.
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
///
/// Escribe en `/proc/sys/net/ipv4/ip_forward` (efecto global del host),
/// detecta la interfaz de salida de la ruta por defecto y añade:
/// - `POSTROUTING -s <subnet> -o <uplink> -j MASQUERADE` (traduce la IP del lab
///   a la del host al salir),
/// - `FORWARD -s <subnet> -j ACCEPT` y la vuelta solo para conexiones
///   establecidas/relacionadas (`conntrack`).
///
/// Devuelve error si falla la escritura de `ip_forward`, no hay ruta por
/// defecto o falla `iptables`; el llamador revierte con [`cleanup_nat`].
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
///
/// Cada `iptables -D` se ejecuta con [`run_allow_fail`]: si la regla ya no
/// existe o falta la interfaz de salida, se ignora y se continúa con las demás.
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
///
/// Lee `/run/netlab-uplink/<lab_id>.json`; si no hay estado no es un error
/// (imprime aviso y devuelve `Ok`). Si el JSON estaba corrupto se trata como
/// `Null` y se usan valores por defecto (`nluplink0`, sin NAT) para al menos
/// intentar borrar la interfaz. Elimina reglas NAT, la interfaz del host y el
/// archivo de estado.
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
///
/// Lee `/proc/<pid>/cmdline` (argumentos separados por bytes NUL), exige el
/// subcomando `supervisor` y la pareja `--lab <lab_id>`, y si `SUDO_UID` está
/// definido comprueba que el dueño de `/proc/<pid>` coincide con el usuario que
/// invocó `sudo`. Devuelve error si algo no encaja.
fn verify_supervisor_pid(pid: u32, lab_id: &str) -> Result<()> {
    let cmdline = fs::read(format!("/proc/{pid}/cmdline"))
        .with_context(|| format!("no se pudo leer /proc/{pid}/cmdline"))?;
    // cmdline es una lista de argumentos terminados en `\0`; se convierte a
    // Vec<String> perdiendo de forma tolerante bytes inválidos.
    let args: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    // `windows(2)` recorre pares consecutivos para detectar `--lab <id>`.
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
///
/// `wrapping_mul`/`wrapping_add` permiten el desbordamiento modular de 32 bits
/// sin que Rust entre en pánico en modo debug. Debe coincidir con la
/// implementación de `manager::uplink_octet`.
fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in bytes {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// `true` si existe una interfaz con ese nombre en el namespace actual.
///
/// Pregunta a `ip link show <name>` y usa el código de salida; cualquier error
/// al lanzar el comando se trata como «no existe».
fn if_exists(name: &str) -> bool {
    Command::new("ip")
        .args(["link", "show", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Interfaz de salida de la ruta por defecto del host, si existe.
///
/// Parsea líneas tipo `default via 192.168.1.1 dev eth0 ...` y devuelve el
/// token que sigue a `dev`. Devuelve `None` si no hay ruta por defecto o falla
/// el comando (`Option` indica que la ausencia es un caso esperado).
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
///
/// Se silencian stdin/stdout/stderr porque `-C` solo interesa por su código de
/// salida (0 = la regla existe).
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
///
/// Captura la salida (`output`) para incluir el `stderr` en el mensaje de error.
/// Los argumentos se pasan directamente a `execve`, sin shell, por lo que no
/// hay interpretación de metacaracteres.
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
///
/// Silencia toda la salida y no falla si el binario no se puede lanzar; se usa
/// en limpiezas y rutas «mejor esfuerzo» donde un fallo no debe abortar.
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

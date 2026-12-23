//! Supervisor de un laboratorio: vive dentro de `unshare -Urnm` y es el único
//! proceso que toca la red y las VMs de ese laboratorio.
//!
//! Responsabilidades:
//! - Crear y borrar bridges, veth, VLAN y taps dentro del netns.
//! - Lanzar QEMU directamente (sin libvirt) con un tap por NIC, KVM/TCG,
//!   serial multiplexado, QMP (snapshots, apagado) y VNC sobre sockets Unix.
//! - Atender el socket de control (`control.sock`) con peticiones JSON por
//!   línea, una conexión por hilo, serializando el estado con un mutex.
//! - Servir las terminales (shell del lab y serial de VMs) por sockets Unix
//!   que el backend reenvía a la UI vía WebSocket.
//! - Auditar las acciones relevantes y morir con el backend (PDEATHSIG y un
//!   watcher sobre `--parent-pid`).
//!
//! Conceptos de Rust usados aquí:
//! - `Arc<Mutex<Sup>>`: `Arc` permite compartir el estado entre hilos con
//!   contabilidad de referencias, y `Mutex` garantiza acceso exclusivo para
//!   que dos peticiones no modifiquen la red al mismo tiempo. `lock()`
//!   devuelve un `Result`; si un hilo anterior entró en pánico con el lock
//!   tomado, usamos `into_inner()` para seguir con el estado recuperado.
//! - `Result<Value>`: los manejadores devuelven `Ok(valor)` o `Err(error)`;
//!   el `?` dentro de ellos propaga el fallo sin escribir `match` manuales.

mod l2;
mod logical;
mod logical_model;
mod netns;
mod qemu;
mod routers;
mod terminal;
mod uplink;
mod vms;

#[cfg(test)]
mod tests;

use crate::protocol::*;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use netns::{collect_ifaces, ip, link_exists};
use qemu::SerialHub;
use terminal::spawn_shell_listener;

/// Máximo de eventos de auditoría que se conservan en memoria (los más
/// antiguos se descartan al superar este límite).
const MAX_EVENTS: usize = 120;
/// Tamaño del búfer circular por VM para la salida de la consola serial.
const SERIAL_RING: usize = 64 * 1024;
/// Número máximo de NICs virtuales que admite una VM.
const MAX_NICS: usize = 8;

/// Espera máxima a que el invitado se apague por ACPI (`system_powerdown`)
/// tras sincronizar su disco, antes de recurrir a SIGTERM.
const VM_ACPI_SHUTDOWN_WAIT: Duration = Duration::from_secs(12);
/// Espera tras SIGTERM antes de matar QEMU con SIGKILL.
const VM_TERM_WAIT: Duration = Duration::from_secs(4);

/// Punto de entrada del supervisor de un laboratorio.
///
/// Se ejecuta bajo `unshare -Urnm`, por lo que ya está dentro de un user
/// namespace y un network namespace propios. Todo lo que haga aquí (bridges,
/// veth, VLAN, taps, QEMU) queda confinado al laboratorio.
///
/// # Parámetros
/// - `lab_id`: identificador del laboratorio para estado y auditoría.
/// - `socket`: ruta del socket Unix de control donde se atienden los RPC.
/// - `dir`: directorio de trabajo del laboratorio (sockets, discos, logs).
/// - `parent_pid`: PID del backend; si es `> 0`, un hilo vigila que siga vivo
///   y apaga el laboratorio cuando desaparece. Con `0` se desactiva la
///   vigilancia.
///
/// # Errores y efectos laterales
/// Crea el directorio, monta sysfs, levanta `lo` y el bridge base `lab0`,
/// crea el socket de control y lanza el listener del shell. Falla si no puede
/// crear el directorio o enlazar el socket. El bucle de aceptación de
/// conexiones atiende cada una en un hilo nuevo.
pub fn run(lab_id: String, socket: PathBuf, dir: PathBuf, parent_pid: u32) -> Result<()> {
    fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;

    // Remontamos sysfs dentro del mount namespace para que /sys/class/net
    // muestre únicamente las interfaces de este laboratorio.
    let _ = Command::new("mount")
        .args(["-t", "sysfs", "sysfs", "/sys"])
        .status();

    // Necesario para que las pilas locales del netns funcionen.
    let _ = ip(&["link", "set", "lo", "up"]);

    // Bridge base del laboratorio: si ya existe no se recrea.
    if !link_exists("lab0") {
        let _ = ip(&["link", "add", "lab0", "type", "bridge"]);
        let _ = ip(&["link", "set", "lab0", "up"]);
    }

    // Recreamos el socket de control desde cero para evitar restos antiguos.
    let _ = fs::remove_file(&socket);
    if let Some(parent) = socket.parent() {
        fs::create_dir_all(parent)?;
    }
    let listener = UnixListener::bind(&socket)
        .with_context(|| format!("creando socket {}", socket.display()))?;

    // PID visible para el helper root de uplink (nsenter) y para diagnóstico.
    let _ = fs::write(
        dir.join("supervisor.pid"),
        format!("{}\n", std::process::id()),
    );

    // Terminal interactiva dentro del netns del laboratorio.
    spawn_shell_listener(dir.join("shell.sock"), dir.clone());

    // Estado compartido entre el hilo principal y los hilos de conexión.
    let sup = Arc::new(Mutex::new(Sup {
        lab_id,
        dir,
        vms: HashMap::new(),
        events: VecDeque::new(),
        user_bridges: Vec::new(),
        veths: Vec::new(),
        vlans: Vec::new(),
        logical: LogicalConfig::default(),
        routers: HashMap::new(),
    }));
    {
        if let Ok(mut s) = sup.lock() {
            // Registramos el bridge base y el nodo lógico de Internet.
            s.ensure_bridge_node("lab0");
            s.ensure_bridge_node_for("lab0", 8, true);
            s.ensure_internet_node();
        }
    }

    // Vigila al backend: si muere (incluso con SIGKILL), este supervisor
    // detiene sus VMs y sale para liberar el netns.
    if parent_pid > 0 {
        let watcher = Arc::clone(&sup);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(250));
            // `kill(pid, 0)` no envía señal: solo comprueba si el proceso
            // existe. EPERM también indica que existe (de otro usuario).
            let alive = unsafe { libc::kill(parent_pid as i32, 0) } == 0
                || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
            if !alive {
                if let Ok(mut state) = watcher.lock() {
                    state.stop_all();
                }
                std::process::exit(0);
            }
        });
    }

    tracing::info!("supervisor listo en {}", socket.display());

    for stream in listener.incoming() {
        match stream {
            // Se atiende en un hilo por conexión; los QEMU se lanzan con
            // PR_SET_PDEATHSIG para morir si el supervisor muere.
            Ok(stream) => {
                let sup = Arc::clone(&sup);
                std::thread::spawn(move || handle_conn(sup, stream));
            }
            Err(err) => tracing::warn!("accept: {err}"),
        }
    }
    Ok(())
}

/// Atiende una conexión RPC: lee una línea JSON, ejecuta la petición bajo el
/// mutex del supervisor, registra la acción en auditoría (salvo consultas y
/// `shutdown`) y responde con una línea JSON.
///
/// Protocolo: una petición [`Request`] por línea; se responde con una
/// [`RpcResponse`]. La conexión se cierra al terminar de atenderla.
fn handle_conn(sup: Arc<Mutex<Sup>>, stream: UnixStream) {
    // `try_clone` duplica el descriptor: uno se usa para leer con `BufReader`
    // y el original sigue disponible para escribir la respuesta.
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    // Si ni siquiera se puede leer una línea, no hay nada que responder.
    if reader.read_line(&mut line).is_err() {
        return;
    }
    // `serde_json::from_str` convierte el texto JSON en `Request`; si el JSON
    // no encaja con el tipo, devolvemos un error de protocolo al cliente.
    let req: Request = match serde_json::from_str(line.trim()) {
        Ok(r) => r,
        Err(err) => {
            let _ = write_response(
                &stream,
                RpcResponse::err(format!("petición inválida: {err}")),
            );
            return;
        }
    };

    // Bloque corto con el mutex: ejecutamos la petición y soltamos el lock
    // antes de tocar disco/red de auditoría o responder.
    let (action, result, shutdown) = {
        let mut s = match sup.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        dispatch(&mut s, req)
    };

    // Las consultas de solo lectura y `shutdown`/`record` no generan un
    // evento duplicado; el resto queda en la auditoría con un resumen corto.
    if !matches!(
        action.as_str(),
        "state" | "ping" | "config" | "record" | "shutdown" | "list-snapshots"
    ) {
        let detail = match &result {
            Ok(v) => {
                let text = v.to_string();
                if text.len() > 240 {
                    format!("{}…", &text[..240])
                } else {
                    text
                }
            }
            Err(err) => format!("error: {err}"),
        };
        let mut s = match sup.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        s.record(action.clone(), result.is_ok(), detail);
    }

    // Traducimos el `Result` interno a la respuesta JSON del protocolo.
    let response = match result {
        Ok(data) => RpcResponse::ok(Some(data)),
        Err(err) => RpcResponse::err(err.to_string()),
    };
    let _ = write_response(&stream, response);

    // El apagado se atiende después de responder para que el cliente reciba
    // confirmación; se paran las VMs y se sale del proceso supervisor.
    if shutdown {
        let mut s = match sup.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        s.stop_all();
        std::thread::sleep(Duration::from_millis(80));
        std::process::exit(0);
    }
}

/// Serializa `response` como una línea JSON y la envía por el socket.
///
/// Escribe el JSON seguido de `\n` (delimitador de mensaje) y hace `flush`
/// para asegurar que sale por el socket. Devuelve el error de E/S si falla.
fn write_response(mut stream: &UnixStream, response: RpcResponse) -> std::io::Result<()> {
    let mut payload = serde_json::to_vec(&response).unwrap_or_default();
    payload.push(b'\n');
    stream.write_all(&payload)?;
    stream.flush()
}

/// Ejecuta una [`Request`] sobre el estado del laboratorio y devuelve
/// `(acción de auditoría, resultado, si debe apagarse el supervisor)`.
///
/// Cada rama del `match` delega en el método del dominio correspondiente
/// (L2, VMs, lógica, routers o uplink) y etiqueta la acción con un texto
/// estable para la auditoría. El `bool` final solo es `true` en `Shutdown`.
fn dispatch(s: &mut Sup, req: Request) -> (String, Result<Value>, bool) {
    match req {
        Request::Ping => (
            "ping".into(),
            Ok(json!({ "pong": true, "lab": s.lab_id })),
            false,
        ),
        Request::State => ("state".into(), s.state_value(), false),
        Request::Shutdown => ("shutdown".into(), Ok(json!({ "bye": true })), true),
        Request::AddBridge { name } => {
            let action = format!("bridge:{name}");
            (action, s.add_bridge(&name), false)
        }
        Request::DelBridge { name } => {
            let action = format!("del-bridge:{name}");
            (action, s.del_bridge(&name), false)
        }
        Request::AddVeth { name, peer } => {
            let action = format!("veth:{name}<->{peer}");
            (action, s.add_veth(&name, &peer), false)
        }
        Request::AddVlan { parent, id, name } => {
            let action = format!("vlan:{parent}:{id}");
            (action, s.add_vlan(&parent, id, name.as_deref()), false)
        }
        Request::DelLink { name } => {
            let action = format!("del-link:{name}");
            (action, s.del_link(&name), false)
        }
        Request::AddVm { spec, reuse_disk } => {
            let action = format!("vm-add:{}", spec.name);
            (action, s.add_vm(spec, reuse_disk), false)
        }
        Request::StartVm { name } => {
            let action = format!("vm-start:{name}");
            (action, s.start_vm(&name), false)
        }
        Request::StopVm { name, force } => {
            let action = format!("vm-stop:{name}");
            (action, s.stop_vm(&name, force), false)
        }
        Request::DelVm { name, keep_disk } => {
            let action = format!("vm-del:{name}");
            (action, s.del_vm(&name, keep_disk), false)
        }
        Request::AttachVm { name, bridge, nic } => {
            let action = format!("vm-attach:{name}#{nic}->{bridge}");
            (action, s.attach_vm(&name, &bridge, nic), false)
        }
        Request::SetVmIso { name, iso } => {
            let action = format!("vm-iso:{name}");
            (action, s.set_vm_iso(&name, iso), false)
        }
        Request::SnapshotVm { name, snapshot } => {
            let action = format!("vm-snapshot:{name}:{snapshot}");
            (action, s.snapshot_vm(&name, &snapshot), false)
        }
        Request::RestoreVm { name, snapshot } => {
            let action = format!("vm-restore:{name}:{snapshot}");
            (action, s.restore_vm(&name, &snapshot), false)
        }
        Request::DelSnapshot { name, snapshot } => {
            let action = format!("vm-del-snapshot:{name}:{snapshot}");
            (action, s.del_snapshot(&name, &snapshot), false)
        }
        Request::ListSnapshots { name } => {
            ("list-snapshots".into(), s.list_snapshots(&name), false)
        }
        Request::CreateNode { spec } => {
            let action = format!("node-add:{}", spec.name);
            (action, s.create_node(spec), false)
        }
        Request::DeleteNode { id } => {
            let action = format!("node-del:{id}");
            (action, s.delete_node(&id), false)
        }
        Request::ConnectCable { a, b } => {
            let action = format!("cable:{}:{}<->{}:{}", a.node, a.port, b.node, b.port);
            (action, s.connect_cable(a, b), false)
        }
        Request::DisconnectCable { id } => {
            let action = format!("cable-del:{id}");
            (action, s.disconnect_cable(&id), false)
        }
        Request::SetPositions { view, positions } => {
            ("layout".into(), s.set_positions(&view, positions), false)
        }
        Request::ConfigureRouter {
            name,
            config,
            ports,
        } => {
            let action = format!("router-config:{name}");
            (action, s.configure_router(&name, config, ports), false)
        }
        Request::SetMaster { iface, master } => {
            let action = format!(
                "iface-master:{iface}->{}",
                master.clone().unwrap_or_default()
            );
            (action, s.set_master(&iface, master.as_deref()), false)
        }
        Request::AddNodePort { node } => {
            let action = format!("node-port-add:{node}");
            (action, s.add_node_port(&node), false)
        }
        Request::DelNodePort { node, port } => {
            let action = format!("node-port-del:{node}:{port}");
            (action, s.del_node_port(&node, &port), false)
        }
        Request::SetUplinkInfo { info } => ("uplink-info".into(), s.set_uplink_info(info), false),
        Request::RestoreLogical { logical } => {
            ("logical-restore".into(), s.restore_logical(logical), false)
        }
        Request::Config => ("config".into(), Ok(s.config_value()), false),
        Request::Record { action, ok, detail } => {
            s.record(format!("ext:{action}"), ok, detail);
            ("record".into(), Ok(json!({ "recorded": true })), false)
        }
    }
}

/// Estado mutable del laboratorio, protegido por un mutex en el supervisor.
///
/// Se guarda la configuración declarada (bridges de usuario, veths, VLANs,
/// topología lógica) y los recursos en ejecución (VMs y routers netns).
struct Sup {
    /// Identificador del laboratorio al que pertenece este supervisor.
    lab_id: String,
    /// Directorio de trabajo (sockets, discos, logs de QEMU).
    dir: PathBuf,
    vms: HashMap<String, VmRuntime>,
    /// Cola de eventos de auditoría, más recientes primero (ver [`Self::record`]).
    events: VecDeque<AuditEvent>,
    /// Bridges creados por el usuario (no los auxiliares internos).
    user_bridges: Vec<String>,
    veths: Vec<VethSpec>,
    vlans: Vec<VlanSpec>,
    /// Topología lógica (nodos, puertos, cables, Internet/uplink).
    logical: LogicalConfig,
    routers: HashMap<String, RouterRuntime>,
}

/// Proceso persistente y socket de shell de un router `netns`.
///
/// El proceso es `unshare -n -- sleep infinity`: mantiene vivo el netns
/// anidado del router mientras exista. `pid` identifica ese netns para
/// `nsenter` y `shell_sock` sirve su terminal interactiva.
struct RouterRuntime {
    child: Child,
    pid: u32,
    shell_sock: PathBuf,
}

/// NIC de una VM dentro del netns: tap creado y MAC asignada.
struct NicRuntime {
    tap: String,
    mac: String,
}

/// Recursos en ejecución de una VM (discos, sockets, proceso QEMU y hub serial).
struct VmRuntime {
    spec: VmSpec,
    nics: Vec<NicRuntime>,
    disk: PathBuf,
    serial: PathBuf,
    qemu_log: PathBuf,
    vnc_sock: PathBuf,
    qmp_sock: PathBuf,
    seed_iso: Option<PathBuf>,
    /// Proceso QEMU mientras está en marcha (`None` si está apagada).
    child: Option<Child>,
    /// PID de QEMU en ejecución, usado para atender el serial/VNC.
    pid: Option<u32>,
    /// Último error de arranque o parada, si lo hubo.
    error: Option<String>,
    /// Hub de consola serial compartido con la UI/terminal.
    hub: Option<SerialHub>,
}

/// Nombre determinista del tap de una VM/NIC (máx. 15 chars, prefijo `nla`).
///
/// La longitud máxima la impone el kernel para nombres de interfaz.
/// Determinista porque se recalcula a partir del nombre de la VM.
pub(super) fn tap_name(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes());
    format!("nl{:08x}", h)
}

/// MAC local determinista (`52:54:00:...`) derivada de `vm`.
///
/// Usa el prefijo localmente administrado `52:54:00` (QEMU/KVM) y evita
/// direcciones aleatorias para que el estado sea reproducible.
pub(super) fn mac_for(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes()).to_be_bytes();
    format!("52:54:00:{:02x}:{:02x}:{:02x}", h[1], h[2], h[3])
}

/// Hash FNV-1a de 32 bits usado para taps, MACs y nombres estables.
///
/// No es criptográfico: solo busca nombres cortos y reproducibles.
pub(super) fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in bytes {
        hash ^= *b as u32;
        // `wrapping_mul` evita el pánico por desbordamiento en debug.
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// Últimos `max` bytes de un archivo como texto (vacío si no se puede leer).
///
/// Útil para incluir el final de un log (por ejemplo de QEMU) en un error.
/// La conversión es tolerante a bytes no UTF-8 (`from_utf8_lossy`).
pub(super) fn tail_file(path: &Path, max: usize) -> String {
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    // `saturating_sub` evita underflow si el archivo es más corto que `max`.
    let start = data.len().saturating_sub(max);
    String::from_utf8_lossy(&data[start..]).to_string()
}

impl Sup {
    /// Añade un evento de auditoría, descartando los más antiguos.
    ///
    /// Inserta al principio (`push_front`) y recorta por atrás hasta respetar
    /// [`MAX_EVENTS`], de modo que la cola nunca crece sin límite.
    pub(super) fn record(&mut self, action: String, ok: bool, detail: String) {
        self.events.push_front(AuditEvent {
            ts: now_secs(),
            action,
            ok,
            detail,
        });
        while self.events.len() > MAX_EVENTS {
            self.events.pop_back();
        }
    }

    /// Topología lógica actual (bridges de usuario, veth, VLAN y VMs).
    ///
    /// Sincroniza cada VM con su asignación real de NICs y ordena la lista
    /// por nombre para que la exportación sea estable.
    pub(super) fn config_value(&self) -> Value {
        let mut vms: Vec<VmSpec> = self.vms.values().map(|rt| self.sync_spec(rt)).collect();
        vms.sort_by(|a, b| a.name.cmp(&b.name));
        let config = LabConfig {
            bridges: self.user_bridges.clone(),
            veths: self.veths.clone(),
            vlans: self.vlans.clone(),
            vms,
            logical: self.config_logical(),
        };
        serde_json::to_value(config).unwrap_or(Value::Null)
    }

    /// Combina `rt.spec` con la asignación real de NICs (bridge + MAC) para
    /// que la exportación refleje el estado vigente.
    ///
    /// Los bridges auxiliares se omiten en la configuración persistida:
    /// se recrean al reproducir los cables lógicos.
    pub(super) fn sync_spec(&self, rt: &VmRuntime) -> VmSpec {
        let mut spec = rt.spec.clone();
        // Los bridges auxiliares se recrean al reproducir los cables lógicos;
        // en la configuración persistida las NICs afectadas salen sin bridge.
        let aux: HashSet<String> = self
            .logical
            .cables
            .iter()
            .filter_map(|c| c.aux_bridge.clone())
            .collect();
        spec.nics = rt
            .nics
            .iter()
            .enumerate()
            .map(|(i, nic)| NicSpec {
                bridge: rt
                    .spec
                    .nics
                    .get(i)
                    .map(|n| {
                        if aux.contains(&n.bridge) {
                            String::new()
                        } else {
                            n.bridge.clone()
                        }
                    })
                    .unwrap_or_else(|| spec.bridge.clone()),
                mac: Some(nic.mac.clone()),
            })
            .collect();
        if let Some(first) = spec.nics.first() {
            spec.bridge = first.bridge.clone();
            spec.mac = first.mac.clone();
        }
        spec
    }

    /// Construye el snapshot completo del estado del laboratorio para la UI.
    ///
    /// Refresca el estado de las VMs (procesos QEMU vivos/muertos), consulta
    /// las interfaces reales con `ip -j`, arma bridges y VMs ordenadas y
    /// calcula el estado lógico. Marca como `internal` los bridges auxiliares
    /// de cables y etiqueta `nluplink-l` como uplink.
    pub(super) fn state_value(&mut self) -> Result<Value> {
        self.refresh_vms();
        let interfaces = collect_ifaces(&self.vms)?;
        let bridges = interfaces
            .iter()
            .filter(|i| i.kind == "bridge")
            .map(|i| BridgeInfo {
                name: i.name.clone(),
                state: i.state.clone(),
                // Puertos físicos/lógicos esclavizados a este bridge.
                ports: interfaces
                    .iter()
                    .filter(|x| x.master.as_deref() == Some(i.name.as_str()))
                    .map(|x| x.name.clone())
                    .collect(),
                internal: false,
            })
            .collect::<Vec<_>>();
        let mut vms: Vec<VmInfo> = self.vms.values().map(|rt| rt.info()).collect();
        vms.sort_by(|a, b| a.name.cmp(&b.name));

        let mut interfaces = interfaces;
        let mut bridges = bridges;
        let logical = self.state_logical(&interfaces);
        // Los bridges auxiliares no se muestran como switches de usuario.
        let aux: HashSet<String> = logical
            .cables
            .iter()
            .filter_map(|c| c.aux_bridge.clone())
            .collect();
        for i in &mut interfaces {
            i.internal = aux.contains(&i.name);
            if i.name == "nluplink-l" {
                i.kind = "uplink".into();
            }
        }
        for b in &mut bridges {
            b.internal = aux.contains(&b.name);
        }
        let state = LabState {
            lab_id: self.lab_id.clone(),
            interfaces,
            bridges,
            vms,
            logical,
            events: self.events.iter().cloned().collect(),
            generated_at: now_secs(),
        };
        Ok(serde_json::to_value(state)?)
    }
}

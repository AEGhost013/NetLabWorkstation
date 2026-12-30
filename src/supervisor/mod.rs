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

const MAX_EVENTS: usize = 120;
const SERIAL_RING: usize = 64 * 1024;
const MAX_NICS: usize = 8;
const MAX_SHARED_FOLDERS: usize = 16;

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
pub fn run(lab_id: String, socket: PathBuf, dir: PathBuf, parent_pid: u32) -> Result<()> {
    fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;

    // Remontamos sysfs dentro del mount namespace para que /sys/class/net
    // muestre únicamente las interfaces de este laboratorio.
    let _ = Command::new("mount")
        .args(["-t", "sysfs", "sysfs", "/sys"])
        .status();

    let _ = ip(&["link", "set", "lo", "up"]);

    if !link_exists("lab0") {
        let _ = ip(&["link", "add", "lab0", "type", "bridge"]);
        let _ = ip(&["link", "set", "lab0", "up"]);
    }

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
        uplink_dhcp: None,
        shaping_errors: HashMap::new(),
    }));
    {
        if let Ok(mut s) = sup.lock() {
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
fn handle_conn(sup: Arc<Mutex<Sup>>, stream: UnixStream) {
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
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

    let (action, result, shutdown) = {
        let mut s = match sup.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        dispatch(&mut s, req)
    };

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

    let response = match result {
        Ok(data) => RpcResponse::ok(Some(data)),
        Err(err) => RpcResponse::err(err.to_string()),
    };
    let _ = write_response(&stream, response);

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
fn write_response(mut stream: &UnixStream, response: RpcResponse) -> std::io::Result<()> {
    let mut payload = serde_json::to_vec(&response).unwrap_or_default();
    payload.push(b'\n');
    stream.write_all(&payload)?;
    stream.flush()
}

/// Ejecuta una [`Request`] sobre el estado del laboratorio y devuelve
/// `(acción de auditoría, resultado, si debe apagarse el supervisor)`.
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
        Request::SetVmSharedFolders { name, folders } => {
            let action = format!("vm-shared-folders:{name}");
            (action, s.set_vm_shared_folders(&name, folders), false)
        }
        Request::SetVmConfig { name, config } => {
            let action = format!("vm-config:{name}");
            (action, s.set_vm_config(&name, config), false)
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
        Request::SetNodeAppearance { node, color, icon } => {
            let action = format!("node-appearance:{node}");
            (action, s.set_node_appearance(&node, &color, &icon), false)
        }
        Request::RenameNode { node, name } => {
            let action = format!("node-rename:{node}");
            (action, s.rename_node(&node, &name), false)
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
        Request::SetRealisticPlan { plan, force } => (
            "realistic-plan".into(),
            s.set_realistic_plan(plan, force),
            false,
        ),
        Request::SetPortConnector {
            node,
            port,
            connector,
        } => {
            let action = format!("port-connector:{node}:{port}");
            (action, s.set_port_connector(&node, &port, connector), false)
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
        Request::ClearUplink => ("uplink-clear".into(), s.clear_uplink(), false),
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
struct Sup {
    lab_id: String,
    dir: PathBuf,
    vms: HashMap<String, VmRuntime>,
    events: VecDeque<AuditEvent>,
    user_bridges: Vec<String>,
    veths: Vec<VethSpec>,
    vlans: Vec<VlanSpec>,
    logical: LogicalConfig,
    routers: HashMap<String, RouterRuntime>,
    /// Cliente DHCP del router del uplink (si está activo), para matarlo al
    /// reaplicar o desactivar el uplink.
    uplink_dhcp: Option<Child>,
    /// Último error de `tc` por extremo (`cable_id:iface`), visible en el estado.
    shaping_errors: HashMap<String, String>,
}

/// Proceso persistente y socket de shell de un router `netns`.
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
    child: Option<Child>,
    pid: Option<u32>,
    error: Option<String>,
    hub: Option<SerialHub>,
}

/// Nombre determinista del tap de una VM/NIC (máx. 15 chars, prefijo `nla`).
pub(super) fn tap_name(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes());
    format!("nl{:08x}", h)
}

/// MAC local determinista (`52:54:00:...`) derivada de `vm`.
pub(super) fn mac_for(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes()).to_be_bytes();
    format!("52:54:00:{:02x}:{:02x}:{:02x}", h[1], h[2], h[3])
}

/// Hash FNV-1a de 32 bits usado para taps, MACs y nombres estables.
pub(super) fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in bytes {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// Últimos `max` bytes de un archivo como texto (vacío si no se puede leer).
pub(super) fn tail_file(path: &Path, max: usize) -> String {
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    let start = data.len().saturating_sub(max);
    String::from_utf8_lossy(&data[start..]).to_string()
}

impl Sup {
    /// Añade un evento de auditoría, descartando los más antiguos.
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

    pub(super) fn state_value(&mut self) -> Result<Value> {
        self.refresh_vms();
        let interfaces = collect_ifaces(&self.vms)?;
        let bridges = interfaces
            .iter()
            .filter(|i| i.kind == "bridge")
            .map(|i| BridgeInfo {
                name: i.name.clone(),
                state: i.state.clone(),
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
            lab_type: LabType::HighLevel,
            interfaces,
            bridges,
            vms,
            logical,
            simulations: self.simulations_snapshot(),
            events: self.events.iter().cloned().collect(),
            generated_at: now_secs(),
        };
        Ok(serde_json::to_value(state)?)
    }
}

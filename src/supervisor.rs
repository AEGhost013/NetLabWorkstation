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

use crate::protocol::*;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_EVENTS: usize = 120;
const SERIAL_RING: usize = 64 * 1024;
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

impl Sup {
    /// Añade un evento de auditoría, descartando los más antiguos.
    fn record(&mut self, action: String, ok: bool, detail: String) {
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
    fn config_value(&self) -> Value {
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
    fn sync_spec(&self, rt: &VmRuntime) -> VmSpec {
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

    /// Crea un bridge de usuario dentro del netns.
    fn add_bridge(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if link_exists(name) {
            bail!("la interfaz {name} ya existe en el laboratorio");
        }
        ip(&["link", "add", name, "type", "bridge"])?;
        ip(&["link", "set", name, "up"])?;
        self.user_bridges.push(name.to_string());
        if name != "lab0" {
            self.ensure_bridge_node(name);
        }
        Ok(json!({ "name": name }))
    }

    /// Borra un bridge de usuario si no tiene puertos activos.
    fn del_bridge(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("el bridge {name} no existe");
        }
        let ifaces = collect_ifaces(&self.vms)?;
        let ports: Vec<&str> = ifaces
            .iter()
            .filter(|i| i.master.as_deref() == Some(name))
            .map(|i| i.name.as_str())
            .collect();
        if !ports.is_empty() {
            bail!(
                "el bridge {name} tiene puertos activos: {}",
                ports.join(", ")
            );
        }
        let node_id = format!("br:{name}");
        let has_cables = self
            .logical
            .cables
            .iter()
            .any(|c| c.a.node == node_id || c.b.node == node_id);
        if has_cables {
            bail!("el bridge {name} tiene cables lógicos; desconéctalos primero");
        }
        ip(&["link", "del", name])?;
        self.user_bridges.retain(|b| b != name);
        self.logical.nodes.retain(|n| n.id != node_id);
        Ok(json!({ "name": name }))
    }

    /// Crea un par veth con ambos extremos levantados.
    fn add_veth(&mut self, name: &str, peer: &str) -> Result<Value> {
        validate_ifname(name)?;
        validate_ifname(peer)?;
        if name == peer {
            bail!("los extremos del veth deben ser distintos");
        }
        if link_exists(name) || link_exists(peer) {
            bail!("uno de los extremos ya existe");
        }
        ip(&["link", "add", name, "type", "veth", "peer", "name", peer])?;
        ip(&["link", "set", name, "up"])?;
        ip(&["link", "set", peer, "up"])?;
        self.veths.push(VethSpec {
            name: name.to_string(),
            peer: peer.to_string(),
        });
        Ok(json!({ "name": name, "peer": peer }))
    }

    /// Crea una VLAN 802.1Q sobre `parent` (nombre explícito o `parent.id`).
    fn add_vlan(&mut self, parent: &str, id: u16, name: Option<&str>) -> Result<Value> {
        if id == 0 || id > 4094 {
            bail!("el VLAN ID debe estar entre 1 y 4094");
        }
        if !link_exists(parent) {
            bail!("la interfaz padre {parent} no existe");
        }
        let vlan_name = name
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{parent}.{id}"));
        validate_ifname(&vlan_name)?;
        if link_exists(&vlan_name) {
            bail!("la interfaz {vlan_name} ya existe");
        }
        let id_s = id.to_string();
        ip(&[
            "link", "add", "link", parent, "name", &vlan_name, "type", "vlan", "id", &id_s,
        ])?;
        ip(&["link", "set", &vlan_name, "up"])?;
        self.vlans.push(VlanSpec {
            parent: parent.to_string(),
            id,
            name: name.map(|s| s.to_string()),
        });
        Ok(json!({ "name": vlan_name, "parent": parent, "vlan_id": id }))
    }

    /// Borra una interfaz y la olvida si era extremo de veth o VLAN.
    fn del_link(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("la interfaz {name} no existe");
        }
        let used_by_cable = self.logical.cables.iter().any(|c| {
            c.if_a.as_deref() == Some(name)
                || c.if_b.as_deref() == Some(name)
                || self
                    .logical
                    .nodes
                    .iter()
                    .any(|n| n.ports.iter().any(|p| p.ifname.as_deref() == Some(name)))
        });
        if used_by_cable {
            bail!("la interfaz {name} pertenece a un cable lógico; desconéctalo primero");
        }
        ip(&["link", "del", name])?;
        self.veths.retain(|v| v.name != name && v.peer != name);
        self.vlans.retain(|v| {
            let vlan_name = v
                .name
                .clone()
                .unwrap_or_else(|| format!("{}.{}", v.parent, v.id));
            vlan_name != name
        });
        Ok(json!({ "name": name }))
    }

    /// Valida y registra una VM: normaliza NICs/MACs, crea el disco qcow2 y el
    /// seed de cloud-init si procede, pero no la arranca.
    fn add_vm(&mut self, spec: VmSpec, reuse_disk: bool) -> Result<Value> {
        validate_vm_name(&spec.name)?;
        if self.vms.contains_key(&spec.name) {
            bail!("ya existe una VM llamada {}", spec.name);
        }
        if spec.memory_mb < 128 || spec.memory_mb > 65536 {
            bail!("memoria fuera de rango (128 MiB – 64 GiB)");
        }
        if spec.cpus == 0 || spec.cpus > 64 {
            bail!("CPUs fuera de rango (1 – 64)");
        }
        if spec.disk_gb == 0 || spec.disk_gb > 512 {
            bail!("disco fuera de rango (1 – 512 GiB)");
        }

        // Normaliza las NICs: `bridge`/`mac` (compat) son la NIC 0.
        let mut normalized = spec;
        if normalized.role.trim().is_empty() {
            normalized.role = "equipment".into();
        }
        if normalized.subtype.trim().is_empty() {
            normalized.subtype = "pc".into();
        }
        if normalized.offline {
            // VM aislada: sin NICs ni taps; QEMU arranca con `-nic none`.
            normalized.nics.clear();
            normalized.bridge.clear();
            normalized.mac = None;
        } else {
            if normalized.nics.is_empty() {
                normalized.nics.push(NicSpec {
                    bridge: normalized.bridge.trim().to_string(),
                    mac: normalized.mac.take(),
                });
            }
            if normalized.nics.len() > MAX_NICS {
                bail!("máximo {MAX_NICS} NICs por VM");
            }
            let mut used_macs = HashSet::new();
            for (i, nic) in normalized.nics.iter_mut().enumerate() {
                nic.bridge = nic.bridge.trim().to_string();
                if !nic.bridge.is_empty() && !link_exists(&nic.bridge) {
                    bail!("el bridge {} no existe", nic.bridge);
                }
                let mac = resolve_mac(nic.mac.as_deref(), &normalized.name, i)?;
                if !used_macs.insert(mac.clone()) {
                    bail!("MAC duplicada en la VM: {mac}");
                }
                nic.mac = Some(mac);
            }
            normalized.bridge = normalized.nics[0].bridge.clone();
            normalized.mac = normalized.nics[0].mac.clone();
        }

        let iso = match normalized
            .iso
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(path) => {
                let p = Path::new(path);
                if !p.is_file() {
                    bail!("la ISO no existe o no es un archivo: {path}");
                }
                Some(
                    p.canonicalize()
                        .with_context(|| format!("resolviendo ISO {path}"))?
                        .to_string_lossy()
                        .to_string(),
                )
            }
            None => None,
        };
        normalized.iso = iso;

        normalized.disk_image = normalized
            .disk_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        if let Some(ci) = normalized.cloud_init.as_mut() {
            normalize_cloud_init(ci)?;
        }

        let vm_dir = self.dir.join("vms").join(&normalized.name);
        fs::create_dir_all(&vm_dir)?;
        let disk = vm_dir.join("disk.qcow2");
        if disk.exists() && !reuse_disk {
            bail!(
                "ya existe un disco previo en {}; elimínalo o elige otro nombre de VM",
                disk.display()
            );
        }
        if !disk.exists() {
            if let Some(image) = normalized.disk_image.clone() {
                let src = PathBuf::from(&image);
                if !src.is_file() {
                    bail!("la imagen qcow2 no existe o no es un archivo: {image}");
                }
                validate_qcow2(&src)?;
                let canon = src
                    .canonicalize()
                    .with_context(|| format!("resolviendo imagen qcow2 {image}"))?;
                copy_qcow2_image(&canon, &disk)
                    .with_context(|| format!("copiando la imagen qcow2 {image}"))?;
                normalized.disk_image = Some(canon.to_string_lossy().to_string());
            } else {
                let size = format!("{}G", normalized.disk_gb);
                let out = Command::new("qemu-img")
                    .args(["create", "-f", "qcow2"])
                    .arg(&disk)
                    .arg(&size)
                    .output()
                    .context("ejecutando qemu-img")?;
                if !out.status.success() {
                    bail!(
                        "qemu-img falló: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    );
                }
            }
        }

        let mut nics = Vec::new();
        for (i, nic) in normalized.nics.iter().enumerate() {
            let tap = tap_name(&format!("{}#{}", normalized.name, i));
            if self
                .vms
                .values()
                .any(|v| v.nics.iter().any(|n| n.tap == tap))
            {
                bail!(
                    "colisión de nombre de tap para {}; usa otro nombre",
                    normalized.name
                );
            }
            nics.push(NicRuntime {
                tap,
                mac: nic.mac.clone().unwrap_or_default(),
            });
        }

        let seed_iso = match normalized.cloud_init.as_ref() {
            Some(ci) => Some(build_cloud_init(&vm_dir, ci, &normalized.name)?),
            None => None,
        };

        let runtime = VmRuntime {
            spec: normalized.clone(),
            nics,
            disk,
            serial: vm_dir.join("serial.log"),
            qemu_log: vm_dir.join("qemu.log"),
            vnc_sock: vm_dir.join("vnc.sock"),
            qmp_sock: vm_dir.join("qmp.sock"),
            seed_iso,
            child: None,
            pid: None,
            error: None,
            hub: None,
        };
        let reg_name = normalized.name.clone();
        let reg_role = normalized.role.clone();
        let reg_subtype = normalized.subtype.clone();
        let reg_nics: Vec<(usize, String)> = normalized
            .nics
            .iter()
            .enumerate()
            .map(|(i, n)| (i, n.bridge.clone()))
            .collect();
        self.vms.insert(normalized.name, runtime);
        self.register_vm_node(&reg_name, &reg_role, &reg_subtype, reg_nics.len());
        // Una VM creada con bridges en sus NICs debe reflejarse como cables
        // lógicos desde el primer momento (y no solo tras reiniciar).
        for (nic, bridge) in reg_nics {
            if bridge.is_empty() {
                continue;
            }
            if let Err(err) = self.attach_vm_logical(&reg_name, nic, &bridge) {
                let _ = self.del_vm(&reg_name, true);
                return Err(err);
            }
        }
        let info = self
            .vms
            .get(&reg_name)
            .map(|rt| rt.info())
            .ok_or_else(|| anyhow!("la VM {reg_name} no quedó registrada"))?;
        Ok(serde_json::to_value(info)?)
    }

    /// Arranca una VM: crea sus taps, genera la línea de QEMU, abre QMP/VNC y
    /// lanza el proceso. Si ya estaba en ejecución no hace nada.
    fn start_vm(&mut self, name: &str) -> Result<Value> {
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if let Some(child) = rt.child.as_mut() {
            if child.try_wait()?.is_none() {
                return Ok(json!({ "name": name, "state": "running" }));
            }
            rt.child = None;
            rt.pid = None;
        }
        for (i, _nic) in rt.nics.iter().enumerate() {
            let bridge = rt
                .spec
                .nics
                .get(i)
                .map(|n| n.bridge.clone())
                .unwrap_or_default();
            if !bridge.is_empty() && !link_exists(&bridge) {
                bail!("el bridge {bridge} no existe o fue eliminado");
            }
        }
        if !rt.disk.exists() {
            bail!("falta el disco de la VM: {}", rt.disk.display());
        }

        // Recreamos los taps para evitar restos de ejecuciones anteriores.
        let taps: Vec<String> = rt.nics.iter().map(|n| n.tap.clone()).collect();
        let cleanup_taps = |taps: &[String]| {
            for t in taps {
                let _ = ip(&["link", "del", t]);
            }
        };
        for (i, nic) in rt.nics.iter().enumerate() {
            let bridge = rt.spec.nics[i].bridge.clone();
            let _ = ip(&["link", "del", &nic.tap]);
            let mut res = ip(&["tuntap", "add", "dev", &nic.tap, "mode", "tap"]);
            if res.is_ok() && !bridge.is_empty() {
                res = ip(&["link", "set", &nic.tap, "master", &bridge]);
            }
            if res.is_ok() {
                res = ip(&["link", "set", &nic.tap, "up"]);
            }
            if let Err(err) = res {
                cleanup_taps(&taps);
                bail!("no se pudo crear el tap {}: {err}", nic.tap);
            }
        }

        // Hub de consola serial interactiva: QEMU se conecta como cliente al
        // socket que escucha el supervisor; los clientes web se conectan a
        // term.sock y reciben el historial + salida en vivo.
        let vm_dir = self.dir.join("vms").join(name);
        let hub = match SerialHub::start(&vm_dir, &rt.serial) {
            Ok(h) => h,
            Err(err) => {
                cleanup_taps(&taps);
                bail!("no se pudo iniciar la consola serial: {err}");
            }
        };
        let serial_sock = vm_dir.join("qemu-serial.sock");
        rt.hub = Some(hub);

        if let Some(ci) = rt.spec.cloud_init.clone() {
            if rt.seed_iso.as_ref().map(|p| !p.exists()).unwrap_or(true) {
                match build_cloud_init(&vm_dir, &ci, name) {
                    Ok(path) => rt.seed_iso = Some(path),
                    Err(err) => {
                        cleanup_taps(&taps);
                        if let Some(h) = rt.hub.take() {
                            h.stop();
                        }
                        bail!("cloud-init: {err}");
                    }
                }
            }
        }

        let _ = fs::remove_file(&rt.vnc_sock);
        let _ = fs::remove_file(&rt.qmp_sock);

        let mut cmd = Command::new("qemu-system-x86_64");
        cmd.arg("-name")
            .arg(&rt.spec.name)
            .args(["-machine", "q35,accel=kvm:tcg"])
            .args(["-m", &rt.spec.memory_mb.to_string()])
            .args(["-smp", &rt.spec.cpus.to_string()])
            .args([
                "-drive",
                &format!(
                    "file={},if=virtio,format=qcow2,cache=writeback",
                    rt.disk.display()
                ),
            ]);

        for (i, nic) in rt.nics.iter().enumerate() {
            cmd.args([
                "-netdev",
                &format!("tap,id=net{i},ifname={},script=no,downscript=no", nic.tap),
            ]);
            cmd.args([
                "-device",
                &format!("virtio-net-pci,netdev=net{i},mac={}", nic.mac),
            ]);
        }

        // Consola gráfica por VNC sobre socket Unix (solo accesible a través
        // del proxy WebSocket autenticado del backend) y monitor QMP.
        cmd.arg("-vnc")
            .arg(format!("unix:{}", rt.vnc_sock.display()))
            .args(["-vga", "std"])
            .arg("-qmp")
            .arg(format!("unix:{},server=on,wait=off", rt.qmp_sock.display()))
            .arg("-chardev")
            .arg(format!(
                "socket,id=ser0,path={},reconnect-ms=1000",
                serial_sock.display()
            ))
            .args(["-serial", "chardev:ser0"])
            .args(["-monitor", "none"])
            .args(["-display", "none"])
            .args(["-no-user-config"]);

        let alpine_tiny = rt
            .spec
            .cloud_init
            .as_ref()
            .and_then(|ci| ci.profile.as_deref())
            == Some("alpine-tiny");
        if rt.spec.offline || rt.nics.is_empty() {
            cmd.args(["-nic", "none"]);
        }

        if let Some(seed) = &rt.seed_iso {
            if rt.spec.cloud_init.is_some() && seed.exists() {
                if alpine_tiny && rt.spec.iso.is_none() {
                    // Tiny Cloud lee el seed desde el CD-ROM `cidata` igual que
                    // la guía oficial de Alpine Cloud.
                    cmd.arg("-cdrom").arg(seed);
                } else {
                    cmd.args([
                        "-drive",
                        &format!("file={},format=raw,if=virtio,readonly=on", seed.display()),
                    ]);
                }
            }
        }

        if let Some(iso) = &rt.spec.iso {
            cmd.arg("-cdrom").arg(iso);
            cmd.args(["-boot", "order=d"]);
        } else {
            cmd.args(["-boot", "order=c"]);
        }

        let qemu_log = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&rt.qemu_log)
            .with_context(|| format!("abriendo {}", rt.qemu_log.display()))?;
        let err_log = qemu_log.try_clone()?;
        cmd.stdin(Stdio::null())
            .stdout(Stdio::from(qemu_log))
            .stderr(Stdio::from(err_log));

        // Si el supervisor muere, QEMU muere con él y el netns puede liberarse.
        // PR_SET_PDEATHSIG está ligado al hilo que hace fork(), así que el
        // spawn se ejecuta siempre desde un hilo lanzador persistente.
        match spawn_qemu(cmd) {
            Ok(mut child) => {
                std::thread::sleep(Duration::from_millis(350));
                if let Some(status) = child.try_wait()? {
                    cleanup_taps(&taps);
                    if let Some(h) = rt.hub.take() {
                        h.stop();
                    }
                    let tail = tail_file(&rt.qemu_log, 1200);
                    rt.error = Some(format!("QEMU terminó al arrancar ({status}): {tail}"));
                    bail!("QEMU no pudo arrancar: {tail}");
                }
                rt.pid = Some(child.id());
                rt.child = Some(child);
                rt.error = None;
                Ok(json!({ "name": name, "state": "running", "pid": rt.pid }))
            }
            Err(err) => {
                cleanup_taps(&taps);
                if let Some(h) = rt.hub.take() {
                    h.stop();
                }
                bail!("no se pudo ejecutar qemu-system-x86_64: {err}");
            }
        }
    }

    fn stop_vm(&mut self, name: &str, force: bool) -> Result<Value> {
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        rt.stop_process(force);
        Ok(json!({ "name": name, "state": "stopped" }))
    }

    fn del_vm(&mut self, name: &str, keep_disk: bool) -> Result<Value> {
        if !self.vms.contains_key(name) {
            bail!("la VM {name} no existe");
        }
        let node_id = format!("vm:{name}");
        let cables: Vec<String> = self
            .logical
            .cables
            .iter()
            .filter(|c| c.a.node == node_id || c.b.node == node_id)
            .map(|c| c.id.clone())
            .collect();
        for cid in cables {
            let _ = self.disconnect_cable(&cid);
        }
        self.stop_vm(name, true)?;
        let _ = self.vms.remove(name);
        self.logical.nodes.retain(|n| n.id != node_id);
        if !keep_disk {
            let vm_dir = self.dir.join("vms").join(name);
            let _ = fs::remove_dir_all(vm_dir);
        }
        Ok(json!({ "name": name, "kept_disk": keep_disk }))
    }

    fn attach_vm(&mut self, name: &str, bridge: &str, nic: usize) -> Result<Value> {
        validate_ifname(bridge)?;
        if !link_exists(bridge) {
            bail!("el bridge {bridge} no existe");
        }
        let nic_count = self
            .vms
            .get(name)
            .map(|rt| rt.nics.len())
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if nic >= nic_count {
            bail!("la VM {name} no tiene NIC #{nic}");
        }
        if self
            .logical
            .nodes
            .iter()
            .any(|n| n.id == format!("vm:{name}"))
        {
            return self.attach_vm_logical(name, nic, bridge);
        }
        self.vm_set_nic_bridge(name, nic, Some(bridge))?;
        Ok(json!({ "name": name, "bridge": bridge, "nic": nic }))
    }

    /// Extremo lógico correspondiente a la NIC `nic` de una VM.
    fn vm_endpoint(&self, name: &str, nic: usize) -> Option<CableEndpoint> {
        let node_id = format!("vm:{name}");
        let node = self.logical.nodes.iter().find(|n| n.id == node_id)?;
        let port = node.ports.iter().find(|p| p.nic == Some(nic))?;
        Some(CableEndpoint {
            node: node_id,
            port: port.id.clone(),
        })
    }

    /// Conecta una NIC de VM a un bridge actualizando el cable lógico.
    fn attach_vm_logical(&mut self, name: &str, nic: usize, bridge: &str) -> Result<Value> {
        validate_ifname(bridge)?;
        if !link_exists(bridge) {
            bail!("el bridge {bridge} no existe");
        }
        let Some(ep) = self.vm_endpoint(name, nic) else {
            self.vm_set_nic_bridge(name, nic, Some(bridge))?;
            return Ok(json!({ "name": name, "bridge": bridge, "nic": nic }));
        };
        if let Some(existing) = self.cable_on_port(&ep) {
            self.disconnect_cable(&existing.id)?;
        }
        let br_node = format!("br:{bridge}");
        if self.logical.nodes.iter().any(|n| n.id == br_node) {
            let port = self
                .alloc_free_port(&br_node)
                .ok_or_else(|| anyhow!("el switch {bridge} no tiene puertos libres"))?;
            let b = CableEndpoint {
                node: br_node,
                port,
            };
            self.connect_cable(ep, b)?;
        } else {
            self.vm_set_nic_bridge(name, nic, Some(bridge))?;
            if let Some(p) = self
                .logical
                .nodes
                .iter_mut()
                .find(|n| n.id == ep.node)
                .and_then(|n| n.ports.iter_mut().find(|p| p.id == ep.port))
            {
                p.ifname = self
                    .vms
                    .get(name)
                    .and_then(|rt| rt.nics.get(nic))
                    .map(|n| n.tap.clone());
            }
        }
        Ok(json!({ "name": name, "bridge": bridge, "nic": nic }))
    }

    /// Desconecta una NIC de VM de su cable/bridge manteniendo el tap.
    fn detach_vm_logical(&mut self, name: &str, nic: usize) -> Result<Value> {
        if let Some(ep) = self.vm_endpoint(name, nic) {
            if let Some(existing) = self.cable_on_port(&ep) {
                self.disconnect_cable(&existing.id)?;
            }
        }
        self.vm_set_nic_bridge(name, nic, None)?;
        if let Some(ep) = self.vm_endpoint(name, nic) {
            self.set_port_ifname(&ep.node, &ep.port, None);
        }
        Ok(json!({ "name": name, "nic": nic, "bridge": "" }))
    }

    fn set_vm_iso(&mut self, name: &str, iso: Option<String>) -> Result<Value> {
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if rt.is_running() {
            bail!("detén la VM antes de cambiar la ISO");
        }
        let iso = match iso.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(path) => {
                let p = Path::new(path);
                if !p.is_file() {
                    bail!("la ISO no existe: {path}");
                }
                Some(p.canonicalize()?.to_string_lossy().to_string())
            }
            None => None,
        };
        rt.spec.iso = iso;
        Ok(json!({ "name": name, "iso": rt.spec.iso }))
    }

    /* ---------------- instantáneas (QMP / qemu-img) ---------------- */

    fn snapshot_vm(&mut self, name: &str, snapshot: &str) -> Result<Value> {
        validate_snapshot_name(snapshot)?;
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if rt.is_running() {
            qmp_hmp(&rt.qmp_sock, &format!("savevm {snapshot}"))?;
        } else {
            let out = Command::new("qemu-img")
                .args(["snapshot", "-c", snapshot])
                .arg(&rt.disk)
                .output()
                .context("ejecutando qemu-img snapshot")?;
            if !out.status.success() {
                bail!(
                    "qemu-img snapshot falló: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
        }
        Ok(json!({ "name": name, "snapshot": snapshot, "created": true }))
    }

    fn restore_vm(&mut self, name: &str, snapshot: &str) -> Result<Value> {
        validate_snapshot_name(snapshot)?;
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if !rt.is_running() {
            bail!("inicia la VM para restaurar una instantánea");
        }
        qmp_hmp(&rt.qmp_sock, &format!("loadvm {snapshot}"))?;
        Ok(json!({ "name": name, "snapshot": snapshot, "restored": true }))
    }

    fn del_snapshot(&mut self, name: &str, snapshot: &str) -> Result<Value> {
        validate_snapshot_name(snapshot)?;
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if rt.is_running() {
            qmp_hmp(&rt.qmp_sock, &format!("delvm {snapshot}"))?;
        } else {
            let out = Command::new("qemu-img")
                .args(["snapshot", "-d", snapshot])
                .arg(&rt.disk)
                .output()
                .context("ejecutando qemu-img snapshot")?;
            if !out.status.success() {
                bail!(
                    "qemu-img snapshot falló: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
        }
        Ok(json!({ "name": name, "snapshot": snapshot, "deleted": true }))
    }

    fn list_snapshots(&mut self, name: &str) -> Result<Value> {
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        let snapshots = if rt.is_running() {
            let text = qmp_hmp(&rt.qmp_sock, "info snapshots")?;
            parse_hmp_snapshots(&text)
        } else {
            list_snapshots_file(&rt.disk).unwrap_or_default()
        };
        Ok(json!({ "name": name, "snapshots": snapshots }))
    }

    /* ---------------- topología lógica y routers netns ---------------- */

    /// Posición automática para un nodo nuevo dentro del lienzo lógico.
    fn auto_pos(&self) -> (f64, f64) {
        let i = self.logical.nodes.len();
        let col = i % 4;
        let row = i / 4;
        (130.0 + col as f64 * 185.0, 120.0 + row as f64 * 150.0)
    }

    /// Crea (si falta) el nodo lógico «Internet» del laboratorio.
    fn ensure_internet_node(&mut self) {
        if self
            .logical
            .nodes
            .iter()
            .any(|n| n.backend == NodeBackend::Uplink)
        {
            return;
        }
        self.logical.nodes.push(LogicalNode {
            id: "inet:internet".into(),
            name: "Internet".into(),
            kind: NodeKind::Internet,
            backend: NodeBackend::Uplink,
            subtype: "uplink".into(),
            ref_name: "internet".into(),
            x: 700.0,
            y: 110.0,
            ports: vec![LogicalPort {
                id: "uplink".into(),
                name: "uplink".into(),
                nic: None,
                ifname: Some(UPLINK_IF.into()),
                ipv4: self
                    .logical
                    .uplink
                    .as_ref()
                    .map(|u| format!("{}/30", u.lab_ip)),
                ..Default::default()
            }],
            router: None,
            status: "inactive".into(),
            error: None,
        });
    }

    /// Crea (si falta) el nodo lógico de un bridge y le asigna puertos.
    fn ensure_bridge_node(&mut self, name: &str) {
        self.ensure_bridge_node_for(name, 8, true);
    }

    /// Asegura el nodo lógico de un bridge con `count` puertos.
    fn ensure_bridge_node_for(&mut self, name: &str, count: u32, reset_ports: bool) {
        let id = format!("br:{name}");
        if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
            if reset_ports && n.ports.is_empty() {
                n.ports = logical_ports(count.max(1), false);
            }
            return;
        }
        let (x, y) = self.auto_pos();
        self.logical.nodes.push(LogicalNode {
            id,
            name: name.to_string(),
            kind: NodeKind::Switch,
            backend: NodeBackend::Bridge,
            subtype: "bridge".into(),
            ref_name: name.to_string(),
            x,
            y,
            ports: logical_ports(count.max(1), false),
            router: None,
            status: "up".into(),
            error: None,
        });
    }

    /// Registra el nodo lógico de una VM existente (rol equipo/router/switch).
    fn register_vm_node(&mut self, name: &str, role: &str, subtype: &str, nic_count: usize) {
        let id = format!("vm:{name}");
        if self.logical.nodes.iter().any(|n| n.id == id) {
            return;
        }
        let (x, y) = self.auto_pos();
        let (kind, sub) = match role {
            "router_vm" => (NodeKind::Router, "vm"),
            "switch_vm" => (NodeKind::Switch, "vm"),
            _ => (
                NodeKind::Equipment,
                if subtype.is_empty() { "pc" } else { subtype },
            ),
        };
        let mut ports = logical_ports(nic_count as u32, true);
        ports.truncate(nic_count);
        self.logical.nodes.push(LogicalNode {
            id,
            name: name.to_string(),
            kind,
            backend: NodeBackend::Vm,
            subtype: if subtype.is_empty() {
                sub.to_string()
            } else {
                subtype.to_string()
            },
            ref_name: name.to_string(),
            x,
            y,
            ports,
            router: None,
            status: "stopped".into(),
            error: None,
        });
    }

    /// Busca una copia de un nodo lógico por id.
    fn node_clone(&self, id: &str) -> Option<LogicalNode> {
        self.logical.nodes.iter().find(|n| n.id == id).cloned()
    }

    fn node_index(&self, id: &str) -> Option<usize> {
        self.logical.nodes.iter().position(|n| n.id == id)
    }

    fn port_clone(&self, node_id: &str, port_id: &str) -> Option<LogicalPort> {
        self.logical
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .and_then(|n| n.ports.iter().find(|p| p.id == port_id))
            .cloned()
    }

    fn set_port_ifname(&mut self, node_id: &str, port_id: &str, ifname: Option<String>) {
        if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == node_id) {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == port_id) {
                p.ifname = ifname;
            }
        }
    }

    /// Id de cable determinista para un par de extremos.
    fn cable_id_for(a: &CableEndpoint, b: &CableEndpoint) -> String {
        let key = format!("{}:{}|{}:{}", a.node, a.port, b.node, b.port);
        format!("c{:08x}", fnv1a(key.as_bytes()))
    }

    fn cable_on_port(&self, ep: &CableEndpoint) -> Option<LogicalCable> {
        self.logical
            .cables
            .iter()
            .find(|c| c.a == *ep || c.b == *ep)
            .cloned()
    }

    /// Primer puerto libre (sin cable) de un nodo.
    fn free_port_id(&self, node_id: &str) -> Option<String> {
        let node = self.logical.nodes.iter().find(|n| n.id == node_id)?;
        node.ports.iter().find_map(|p| {
            let ep = CableEndpoint {
                node: node_id.to_string(),
                port: p.id.clone(),
            };
            if self.cable_on_port(&ep).is_none() {
                Some(p.id.clone())
            } else {
                None
            }
        })
    }

    /// Crea un bridge auxiliar interno (no aparece como switch de usuario).
    fn add_aux_bridge(&mut self, name: &str) -> Result<()> {
        validate_ifname(name)?;
        if link_exists(name) {
            bail!("ya existe una interfaz {name}");
        }
        ip(&["link", "add", name, "type", "bridge"])?;
        ip(&["link", "set", name, "up"])?;
        Ok(())
    }

    /// Guarda la asignación de bridge de una NIC de VM (y mueve el tap vivo).
    fn vm_set_nic_bridge(&mut self, name: &str, nic: usize, bridge: Option<&str>) -> Result<()> {
        let bridge = bridge.unwrap_or("").trim().to_string();
        if !bridge.is_empty() && !link_exists(&bridge) {
            bail!("el bridge {bridge} no existe");
        }
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if nic >= rt.nics.len() {
            bail!("la VM {name} no tiene NIC #{nic}");
        }
        let tap = rt.nics[nic].tap.clone();
        if link_exists(&tap) {
            if bridge.is_empty() {
                let _ = ip(&["link", "set", &tap, "nomaster"]);
            } else {
                ip(&["link", "set", &tap, "master", &bridge])?;
                ip(&["link", "set", &tap, "up"])?;
            }
        }
        if let Some(n) = rt.spec.nics.get_mut(nic) {
            n.bridge = bridge.clone();
        }
        if nic == 0 {
            rt.spec.bridge = bridge;
        }
        Ok(())
    }

    /// Crea un nodo lógico y su primitiva de backend.
    fn create_node(&mut self, req: NodeCreateRequest) -> Result<Value> {
        let name = req.name.trim().to_string();
        validate_logical_name(&name)?;
        if self.logical.nodes.iter().any(|n| n.name == name) {
            bail!("ya existe un nodo lógico llamado {name}");
        }
        let kind = req.kind;
        let backend = req.backend;
        let valid = matches!(
            (kind, backend),
            (NodeKind::Equipment, NodeBackend::Vm)
                | (NodeKind::Router, NodeBackend::Vm)
                | (NodeKind::Router, NodeBackend::Netns)
                | (NodeKind::Switch, NodeBackend::Bridge)
                | (NodeKind::Switch, NodeBackend::Vm)
                | (NodeKind::Internet, NodeBackend::Uplink)
        );
        if !valid {
            bail!("combinación de tipo y backend no válida para el nodo");
        }
        if kind == NodeKind::Internet
            && self
                .logical
                .nodes
                .iter()
                .any(|n| n.kind == NodeKind::Internet)
        {
            bail!("ya existe un nodo de salida a Internet en este laboratorio");
        }
        let (ax, ay) = self.auto_pos();
        let x = req.x.unwrap_or(ax);
        let y = req.y.unwrap_or(ay);
        let subtype = req.subtype.trim().to_string();

        match backend {
            NodeBackend::Vm => {
                let ports = if req.ports == 0 {
                    match kind {
                        NodeKind::Router => 2,
                        NodeKind::Switch => 4,
                        _ => 1,
                    }
                } else {
                    req.ports
                };
                if ports == 0 || ports > MAX_NICS as u32 {
                    bail!("el número de puertos de una VM debe estar entre 1 y {MAX_NICS}");
                }
                let base = req.vm.unwrap_or(VmSpec {
                    name: name.clone(),
                    memory_mb: 512,
                    cpus: 1,
                    disk_gb: 8,
                    iso: None,
                    bridge: String::new(),
                    mac: None,
                    nics: Vec::new(),
                    cloud_init: None,
                    disk_image: None,
                    offline: false,
                    role: String::new(),
                    subtype: String::new(),
                });
                let role = match kind {
                    NodeKind::Router => "router_vm",
                    NodeKind::Switch => "switch_vm",
                    _ => "equipment",
                };
                let mut vm = base;
                vm.name = name.clone();
                vm.role = role.to_string();
                vm.subtype = if subtype.is_empty() {
                    match kind {
                        NodeKind::Router => "vm".into(),
                        NodeKind::Switch => "vm".into(),
                        _ => "pc".into(),
                    }
                } else {
                    subtype.clone()
                };
                vm.bridge = String::new();
                vm.mac = None;
                vm.offline = false;
                vm.nics = (0..ports)
                    .map(|_| NicSpec {
                        bridge: String::new(),
                        mac: None,
                    })
                    .collect();
                let iso = vm.iso.clone();
                self.add_vm(vm, false)?;
                let id = format!("vm:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.x = x;
                    n.y = y;
                    n.kind = kind;
                    n.subtype = if subtype.is_empty() {
                        n.subtype.clone()
                    } else {
                        subtype.clone()
                    };
                }
                self.logical
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .map(|n| serde_json::to_value(n).unwrap_or(Value::Null))
                    .ok_or_else(|| anyhow!("no se pudo registrar el nodo {name}"))
                    .map(|v| {
                        if let Some(iso) = iso {
                            let mut obj = v;
                            if let Some(m) = obj.as_object_mut() {
                                m.insert("iso".into(), Value::String(iso));
                            }
                            obj
                        } else {
                            v
                        }
                    })
            }
            NodeBackend::Bridge => {
                let ports = if req.ports == 0 { 8 } else { req.ports };
                if ports == 0 || ports > 32 {
                    bail!("el número de puertos de un bridge debe estar entre 1 y 32");
                }
                self.add_bridge(&name)?;
                let id = format!("br:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.kind = NodeKind::Switch;
                    n.backend = NodeBackend::Bridge;
                    n.subtype = if subtype.is_empty() {
                        "bridge".into()
                    } else {
                        subtype.clone()
                    };
                    n.x = x;
                    n.y = y;
                    n.ports = logical_ports(ports, false);
                }
                Ok(json!({ "id": id, "name": name, "kind": "switch", "backend": "bridge" }))
            }
            NodeBackend::Netns => {
                let ports = if req.ports == 0 { 2 } else { req.ports };
                if ports == 0 || ports > 8 {
                    bail!("el número de puertos de un router netns debe estar entre 1 y 8");
                }
                self.create_netns_router(&name, ports, x, y, &subtype)?;
                Ok(
                    json!({ "id": format!("rt:{name}"), "name": name, "kind": "router", "backend": "netns" }),
                )
            }
            NodeBackend::Uplink => {
                let node = LogicalNode {
                    id: "inet:internet".into(),
                    name: name.clone(),
                    kind: NodeKind::Internet,
                    backend: NodeBackend::Uplink,
                    subtype: if subtype.is_empty() {
                        "uplink".into()
                    } else {
                        subtype
                    },
                    ref_name: "internet".into(),
                    x,
                    y,
                    ports: vec![LogicalPort {
                        id: "uplink".into(),
                        name: "uplink".into(),
                        nic: None,
                        ifname: Some("nluplink-l".into()),
                        ipv4: self
                            .logical
                            .uplink
                            .as_ref()
                            .map(|u| format!("{}/30", u.lab_ip)),
                        ..Default::default()
                    }],
                    router: None,
                    status: "active".into(),
                    error: None,
                };
                self.logical.nodes.push(node.clone());
                Ok(serde_json::to_value(node)?)
            }
        }
    }

    /// Arranca un proceso portador en un netns anidado y registra su nodo.
    fn create_netns_router(
        &mut self,
        name: &str,
        ports: u32,
        x: f64,
        y: f64,
        subtype: &str,
    ) -> Result<()> {
        validate_logical_name(name)?;
        let dir = self.dir.join("routers").join(name);
        fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;
        let log_path = dir.join("router.log");
        let log = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&log_path)
            .with_context(|| format!("abriendo {}", log_path.display()))?;
        let err_log = log.try_clone()?;
        let mut cmd = Command::new("unshare");
        cmd.args(["-n", "--", "sleep", "infinity"])
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err_log));
        let mut child = spawn_qemu(cmd).context("lanzando netns del router")?;
        std::thread::sleep(Duration::from_millis(180));
        if let Some(status) = child.try_wait()? {
            let tail = tail_file(&log_path, 800);
            bail!("no se pudo crear el netns del router ({status}): {tail}");
        }
        let pid = child.id();
        if let Err(err) = nsenter_ip(pid, &["link", "set", "lo", "up"]) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("no se pudo inicializar el netns del router: {err}");
        }
        let shell_sock = dir.join("shell.sock");
        spawn_router_shell_listener(shell_sock.clone(), self.dir.clone(), pid);
        let id = format!("rt:{name}");
        let node = LogicalNode {
            id,
            name: name.to_string(),
            kind: NodeKind::Router,
            backend: NodeBackend::Netns,
            subtype: if subtype.is_empty() {
                "netns".into()
            } else {
                subtype.to_string()
            },
            ref_name: name.to_string(),
            x,
            y,
            ports: logical_ports(ports, false),
            router: Some(RouterConfig {
                forwarding: true,
                nat: false,
                default_gateway: None,
                wan_port: None,
            }),
            status: "running".into(),
            error: None,
        };
        self.routers.insert(
            name.to_string(),
            RouterRuntime {
                child,
                pid,
                shell_sock,
            },
        );
        self.logical.nodes.push(node);
        Ok(())
    }

    /// Borra un nodo lógico, sus cables y su primitiva.
    fn delete_node(&mut self, id: &str) -> Result<Value> {
        let node = self
            .node_clone(id)
            .ok_or_else(|| anyhow!("nodo no encontrado"))?;
        if node.backend == NodeBackend::Bridge && node.ref_name == "lab0" {
            bail!("no se puede eliminar el bridge base lab0");
        }
        let cables: Vec<String> = self
            .logical
            .cables
            .iter()
            .filter(|c| c.a.node == id || c.b.node == id)
            .map(|c| c.id.clone())
            .collect();
        for cid in cables {
            self.disconnect_cable(&cid)?;
        }
        match node.backend {
            NodeBackend::Vm => {
                self.del_vm(&node.ref_name, false)?;
            }
            NodeBackend::Bridge => {
                if node.ref_name == "lab0" {
                    bail!("no se puede eliminar el bridge base lab0");
                }
                self.del_bridge(&node.ref_name)?;
            }
            NodeBackend::Netns => {
                if let Some(mut rt) = self.routers.remove(&node.ref_name) {
                    let _ = rt.child.kill();
                    let _ = rt.child.wait();
                    let _ = fs::remove_file(&rt.shell_sock);
                }
                let _ = fs::remove_dir_all(self.dir.join("routers").join(&node.ref_name));
                self.logical.nodes.retain(|n| n.id != id);
            }
            NodeBackend::Uplink => {
                self.logical.nodes.retain(|n| n.id != id);
                self.logical.uplink = None;
            }
        }
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Guarda posiciones de la vista lógica o de la vista de detalle.
    fn set_positions(&mut self, view: &str, positions: HashMap<String, Position>) -> Result<Value> {
        match view {
            "logical" => {
                for n in &mut self.logical.nodes {
                    if let Some(p) = positions.get(&n.id) {
                        n.x = p.x;
                        n.y = p.y;
                    }
                }
            }
            "hood" => {
                self.logical.hood_positions = positions;
            }
            other => bail!("vista de posiciones inválida: {other}"),
        }
        Ok(json!({ "ok": true }))
    }

    /// Configura un router netns: IPs por puerto, forwarding, gateway y NAT.
    fn configure_router(
        &mut self,
        name: &str,
        config: RouterConfig,
        ports: Vec<RouterPortConfig>,
    ) -> Result<Value> {
        let idx = self
            .logical
            .nodes
            .iter()
            .position(|n| n.backend == NodeBackend::Netns && (n.ref_name == name || n.id == name))
            .ok_or_else(|| anyhow!("router netns no encontrado"))?;
        let ref_name = self.logical.nodes[idx].ref_name.clone();
        for pc in &ports {
            let ip = pc.ipv4.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if let Some(ip) = ip {
                if ip.contains(char::is_whitespace) || ip.len() > 48 {
                    bail!("dirección IPv4 inválida para el puerto {}", pc.id);
                }
            }
        }
        for pc in &ports {
            if let Some(p) = self.logical.nodes[idx]
                .ports
                .iter_mut()
                .find(|p| p.id == pc.id)
            {
                p.ipv4 = pc
                    .ipv4
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
            }
        }
        if let Some(gw) = config.default_gateway.as_deref() {
            if gw.contains(char::is_whitespace) || gw.len() > 64 {
                bail!("gateway inválido");
            }
        }
        self.logical.nodes[idx].router = Some(config);
        self.sync_router_node(&ref_name)?;
        Ok(serde_json::to_value(&self.logical.nodes[idx])?)
    }

    /// Aplica la configuración vigente de un router dentro de su netns.
    fn sync_router_node(&mut self, name: &str) -> Result<()> {
        let node = self
            .logical
            .nodes
            .iter()
            .find(|n| n.backend == NodeBackend::Netns && n.ref_name == name)
            .cloned()
            .ok_or_else(|| anyhow!("router netns no encontrado"))?;
        let pid = self
            .routers
            .get(name)
            .map(|r| r.pid)
            .ok_or_else(|| anyhow!("el router {name} no está en ejecución"))?;
        for p in &node.ports {
            let Some(ifname) = p.ifname.as_deref() else {
                continue;
            };
            let _ = nsenter_ip(pid, &["addr", "flush", "dev", ifname]);
            if let Some(ipv4) = p.ipv4.as_deref().filter(|s| !s.is_empty()) {
                nsenter_ip(pid, &["addr", "add", ipv4, "dev", ifname])
                    .with_context(|| format!("asignando {ipv4} a {ifname}"))?;
            }
            let _ = nsenter_ip(pid, &["link", "set", ifname, "up"]);
        }
        let cfg = node.router.clone().unwrap_or_default();
        let fwd = if cfg.forwarding { "1" } else { "0" };
        let _ = nsenter_sh(pid, &format!("echo {fwd} > /proc/sys/net/ipv4/ip_forward"));
        if let Some(gw) = cfg
            .default_gateway
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = nsenter_ip(pid, &["route", "replace", "default", "via", gw]);
        } else {
            let _ = nsenter_ip(pid, &["route", "del", "default"]);
        }
        let wan = cfg
            .wan_port
            .as_deref()
            .and_then(|pid_port| node.ports.iter().find(|p| p.id == pid_port))
            .and_then(|p| p.ifname.clone());
        let _ = nsenter_run(pid, &["iptables", "-t", "nat", "-F", "POSTROUTING"]);
        if cfg.nat {
            if let Some(wan) = wan {
                nsenter_run(
                    pid,
                    &[
                        "iptables",
                        "-t",
                        "nat",
                        "-A",
                        "POSTROUTING",
                        "-o",
                        &wan,
                        "-j",
                        "MASQUERADE",
                    ],
                )
                .context("configurando NAT en el router (¿falta iptables?)")?;
                let _ = nsenter_run(pid, &["iptables", "-P", "FORWARD", "ACCEPT"]);
            }
        }
        Ok(())
    }

    /// Registra los datos del uplink L2 autorizado y coloca su extremo según
    /// el cable del nodo Internet (bridge, VM o router netns).
    fn set_uplink_info(&mut self, info: UplinkInfo) -> Result<Value> {
        if info.host_if.is_empty()
            || info.host_if.len() > 15
            || info.host_if.chars().any(char::is_whitespace)
        {
            bail!("interfaz host del uplink inválida");
        }
        for value in [&info.host_ip, &info.lab_ip, &info.subnet] {
            if value.is_empty() || value.len() > 32 || value.chars().any(char::is_whitespace) {
                bail!("datos de red del uplink inválidos");
            }
        }
        self.logical.uplink = Some(info.clone());
        if let Some(n) = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::Internet)
        {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == "uplink") {
                p.ifname = Some(UPLINK_IF.into());
                p.ipv4 = Some(format!("{}/30", info.lab_ip));
            }
        }
        self.apply_uplink_cable()?;
        Ok(json!({ "ok": true }))
    }

    /// Coloca la interfaz `nluplink-l` en el extremo del cable Internet.
    fn apply_uplink_cable(&mut self) -> Result<()> {
        if !link_exists(UPLINK_IF) {
            return Ok(());
        }
        let Some(cable) =
            self.logical
                .cables
                .iter()
                .find(|c| {
                    self.logical.nodes.iter().any(|n| {
                        n.kind == NodeKind::Internet && (n.id == c.a.node || n.id == c.b.node)
                    })
                })
                .cloned()
        else {
            return Ok(());
        };
        let inet_id = self
            .logical
            .nodes
            .iter()
            .find(|n| {
                n.kind == NodeKind::Internet && (n.id == cable.a.node || n.id == cable.b.node)
            })
            .map(|n| n.id.clone());
        let Some(inet_id) = inet_id else {
            return Ok(());
        };
        let other_ep = if cable.a.node == inet_id {
            &cable.b
        } else {
            &cable.a
        };
        match cable.kind.as_str() {
            "uplink_bridge" => {
                let Some(bridge) = self.node_clone(&other_ep.node).map(|n| n.ref_name) else {
                    bail!("el bridge del cable Internet no existe");
                };
                if !link_exists(&bridge) {
                    bail!("el bridge {bridge} del cable Internet no existe");
                }
                ip(&["link", "set", UPLINK_IF, "master", &bridge])?;
                ip(&["link", "set", UPLINK_IF, "up"])?;
            }
            "uplink_vm" => {
                let Some(aux) = cable.aux_bridge.clone() else {
                    bail!("falta el bridge auxiliar del cable Internet");
                };
                if !link_exists(&aux) {
                    bail!("el bridge auxiliar {aux} del cable Internet no existe");
                }
                ip(&["link", "set", UPLINK_IF, "master", &aux])?;
                ip(&["link", "set", UPLINK_IF, "up"])?;
            }
            "uplink_router" => {
                let Some(other) = self.node_clone(&other_ep.node) else {
                    bail!("el router del cable Internet no existe");
                };
                let pid = self.router_pid(&other.ref_name)?;
                ip(&["link", "set", UPLINK_IF, "netns", &pid.to_string()])?;
                nsenter_ip(pid, &["link", "set", UPLINK_IF, "up"])?;
                let info = self
                    .logical
                    .uplink
                    .clone()
                    .ok_or_else(|| anyhow!("faltan datos del uplink autorizado"))?;
                let cidr = format!("{}/30", info.lab_ip);
                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                let _ = nsenter_ip(pid, &["addr", "add", &cidr, "dev", UPLINK_IF]);
                let _ = nsenter_ip(pid, &["route", "replace", "default", "via", &info.host_ip]);
                if let Some(idx) = self.node_index(&other.id) {
                    if let Some(p) = self.logical.nodes[idx]
                        .ports
                        .iter_mut()
                        .find(|p| p.id == other_ep.port)
                    {
                        p.ipv4 = Some(cidr);
                        p.ifname = Some(UPLINK_IF.into());
                    }
                    let rt = self.logical.nodes[idx]
                        .router
                        .get_or_insert_with(RouterConfig::default);
                    rt.wan_port = Some(other_ep.port.clone());
                    rt.default_gateway = Some(info.host_ip);
                    let _ = self.sync_router_node(&other.ref_name);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Esclaviza o libera una interfaz del netns desde la vista de detalle.
    fn set_master(&mut self, iface: &str, master: Option<&str>) -> Result<Value> {
        validate_ifname(iface)?;
        if !link_exists(iface) {
            bail!("la interfaz {iface} no existe");
        }
        if let Some(br) = master {
            validate_ifname(br)?;
            if !link_exists(br) {
                bail!("el bridge {br} no existe");
            }
        }
        // Tap de una VM: se traduce a conectar/desconectar su puerto lógico.
        let vm_owner = self.vms.values().find_map(|rt| {
            rt.nics
                .iter()
                .position(|n| n.tap == iface)
                .map(|nic| (rt.spec.name.clone(), nic))
        });
        if let Some((vm, nic)) = vm_owner {
            return match master {
                Some(br)
                    if self
                        .logical
                        .nodes
                        .iter()
                        .any(|n| n.id == format!("br:{br}")) =>
                {
                    self.attach_vm_logical(&vm, nic, br)
                }
                Some(br) => {
                    self.detach_vm_logical(&vm, nic)?;
                    self.vm_set_nic_bridge(&vm, nic, Some(br))?;
                    Ok(json!({ "iface": iface, "master": master }))
                }
                None => self.detach_vm_logical(&vm, nic),
            };
        }
        match master {
            Some(br) => {
                ip(&["link", "set", iface, "master", br])?;
                ip(&["link", "set", iface, "up"])?;
            }
            None => {
                let _ = ip(&["link", "set", iface, "nomaster"]);
            }
        }
        self.sync_manual_veth_cable(iface, master);
        Ok(json!({ "iface": iface, "master": master }))
    }

    /// Sincroniza cables lógicos de un veth suelto cuando ambos extremos
    /// quedan esclavizados a bridges de usuario.
    fn sync_manual_veth_cable(&mut self, iface: &str, master: Option<&str>) {
        // Si el extremo se libera, quita el cable lógico asociado sin borrar el veth.
        if master.is_none() {
            let peer = self
                .veths
                .iter()
                .find(|v| v.name == iface || v.peer == iface)
                .map(|v| {
                    if v.name == iface {
                        v.peer.clone()
                    } else {
                        v.name.clone()
                    }
                });
            let affected: Vec<String> = self
                .logical
                .cables
                .iter()
                .filter(|c| {
                    c.kind == "bridge_bridge"
                        && (c.if_a.as_deref() == Some(iface)
                            || c.if_b.as_deref() == Some(iface)
                            || peer.as_deref().is_some_and(|p| {
                                c.if_a.as_deref() == Some(p) || c.if_b.as_deref() == Some(p)
                            }))
                })
                .map(|c| c.id.clone())
                .collect();
            for cid in affected {
                if let Some(c) = self.logical.cables.iter().find(|c| c.id == cid).cloned() {
                    let a = c.a.clone();
                    let b = c.b.clone();
                    self.logical.cables.retain(|x| x.id != cid);
                    self.set_port_ifname(&a.node, &a.port, None);
                    self.set_port_ifname(&b.node, &b.port, None);
                }
            }
            return;
        }
        let Some(peer) = self
            .veths
            .iter()
            .find(|v| v.name == iface || v.peer == iface)
            .map(|v| {
                if v.name == iface {
                    v.peer.clone()
                } else {
                    v.name.clone()
                }
            })
        else {
            return;
        };
        let Some(bridge_a) = master else { return };
        let peer_bridge = std::process::Command::new("ip")
            .args(["-o", "link", "show", &peer])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .and_then(|text| {
                text.split("master ")
                    .nth(1)?
                    .split_whitespace()
                    .next()
                    .map(str::to_string)
            });
        let Some(bridge_b) = peer_bridge else { return };
        // Ambos extremos en el mismo bridge no forman un cable entre switches.
        if bridge_a == bridge_b.as_str() {
            return;
        }
        if !self
            .logical
            .nodes
            .iter()
            .any(|n| n.id == format!("br:{bridge_a}"))
            || !self
                .logical
                .nodes
                .iter()
                .any(|n| n.id == format!("br:{bridge_b}"))
        {
            return;
        }
        if self.logical.cables.iter().any(|c| {
            c.kind == "bridge_bridge"
                && (c.if_a.as_deref() == Some(iface)
                    || c.if_b.as_deref() == Some(peer.as_str())
                    || c.if_a.as_deref() == Some(peer.as_str())
                    || c.if_b.as_deref() == Some(iface))
        }) {
            return;
        }
        let node_a = format!("br:{bridge_a}");
        let node_b = format!("br:{bridge_b}");
        let Some(port_a) = self.alloc_free_port(&node_a) else {
            return;
        };
        let Some(port_b) = self.alloc_free_port(&node_b) else {
            return;
        };
        let a = CableEndpoint {
            node: node_a,
            port: port_a,
        };
        let b = CableEndpoint {
            node: node_b,
            port: port_b,
        };
        let id = Self::cable_id_for(&a, &b);
        let (if_a, if_b) = (iface.to_string(), peer);
        self.set_port_ifname(&a.node, &a.port, Some(if_a.clone()));
        self.set_port_ifname(&b.node, &b.port, Some(if_b.clone()));
        self.logical.cables.push(LogicalCable {
            id,
            a,
            b,
            kind: "bridge_bridge".into(),
            aux_bridge: None,
            if_a: Some(if_a),
            if_b: Some(if_b),
        });
    }

    /// Crea un cable lógico entre dos puertos y materializa las primitivas.
    fn connect_cable(&mut self, a: CableEndpoint, b: CableEndpoint) -> Result<Value> {
        let a_node = self
            .node_clone(&a.node)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {}", a.node))?;
        let b_node = self
            .node_clone(&b.node)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {}", b.node))?;
        if a.node == b.node {
            bail!("no se puede conectar un nodo consigo mismo");
        }
        // Normaliza el orden de backends para reducir combinaciones.
        let rank = |be: NodeBackend| match be {
            NodeBackend::Vm => 0,
            NodeBackend::Bridge => 1,
            NodeBackend::Netns => 2,
            NodeBackend::Uplink => 3,
        };
        if rank(a_node.backend) > rank(b_node.backend) {
            return self.connect_cable(b, a);
        }
        let mut a = a;
        let mut b = b;
        // Permite soltar sobre un nodo switch con puerto "auto"/vacío.
        if a.port.is_empty() || a.port == "auto" || a.port == "new" {
            a.port = self
                .alloc_free_port(&a.node)
                .ok_or_else(|| anyhow!("el nodo {} no tiene puertos libres", a_node.name))?;
        }
        if b.port.is_empty() || b.port == "auto" || b.port == "new" {
            b.port = self
                .alloc_free_port(&b.node)
                .ok_or_else(|| anyhow!("el nodo {} no tiene puertos libres", b_node.name))?;
        }
        let Some(a_port) = self.port_clone(&a.node, &a.port) else {
            bail!("el puerto {} no existe en {}", a.port, a_node.name);
        };
        let Some(b_port) = self.port_clone(&b.node, &b.port) else {
            bail!("el puerto {} no existe en {}", b.port, b_node.name);
        };
        if let Some(existing) = self.cable_on_port(&a) {
            if existing.a == b || existing.b == b {
                return Ok(serde_json::to_value(existing)?);
            }
            bail!("el puerto {}:{} ya está conectado", a_node.name, a.port);
        }
        if let Some(existing) = self.cable_on_port(&b) {
            if existing.a == a || existing.b == a {
                return Ok(serde_json::to_value(existing)?);
            }
            bail!("el puerto {}:{} ya está conectado", b_node.name, b.port);
        }
        let internet = [&a_node, &b_node]
            .into_iter()
            .find(|n| n.backend == NodeBackend::Uplink);
        if let Some(inet) = internet {
            if self
                .logical
                .cables
                .iter()
                .any(|c| c.a.node == inet.id || c.b.node == inet.id)
            {
                bail!("el nodo Internet ya está conectado; desconecta su cable primero");
            }
        }
        let id = Self::cable_id_for(&a, &b);
        let mut cable = LogicalCable {
            id: id.clone(),
            a: a.clone(),
            b: b.clone(),
            kind: String::new(),
            aux_bridge: None,
            if_a: None,
            if_b: None,
        };
        let tap_of = |vm: &str, nic: usize, sup: &Sup| -> String {
            sup.vms
                .get(vm)
                .and_then(|rt| rt.nics.get(nic))
                .map(|n| n.tap.clone())
                .unwrap_or_else(|| tap_name(&format!("{vm}#{nic}")))
        };
        let outcome: Result<()> = (|| {
            match (a_node.backend, b_node.backend) {
                (NodeBackend::Vm, NodeBackend::Vm) => {
                    let nic_a = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let nic_b = b_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let aux = format!(
                        "nlaux{:08x}",
                        fnv1a(format!("{id}:{}:{}", a_node.id, b_node.id).as_bytes())
                    );
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic_a, Some(&aux))?;
                    self.vm_set_nic_bridge(&b_node.ref_name, nic_b, Some(&aux))?;
                    let tap_a = tap_of(&a_node.ref_name, nic_a, self);
                    let tap_b = tap_of(&b_node.ref_name, nic_b, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap_a.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(tap_b.clone()));
                    cable.kind = "vm_vm".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(tap_a);
                    cable.if_b = Some(tap_b);
                }
                (NodeBackend::Vm, NodeBackend::Bridge) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    if !link_exists(&b_node.ref_name) {
                        bail!("el bridge {} no existe", b_node.ref_name);
                    }
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&b_node.ref_name))?;
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(tap.clone()));
                    cable.kind = "vm_bridge".into();
                    cable.if_a = Some(tap);
                }
                (NodeBackend::Vm, NodeBackend::Netns) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let pid = self.router_pid(&b_node.ref_name)?;
                    let aux = format!(
                        "nlaux{:08x}",
                        fnv1a(format!("{id}:{}{}", a_node.id, b_node.id).as_bytes())
                    );
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&aux))?;
                    let (va, vb) = veth_names_for(&id, "vr");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let move_res = ip(&["link", "set", &vb, "netns", &pid.to_string()])
                        .and_then(|_| nsenter_ip(pid, &["link", "set", &vb, "up"]))
                        .and_then(|_| ip(&["link", "set", &va, "master", &aux]))
                        .and_then(|_| ip(&["link", "set", &va, "up"]));
                    if let Err(err) = move_res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando VM con router netns: {err}");
                    }
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "vm_router".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    if self.routers.contains_key(&b_node.ref_name) {
                        let _ = self.sync_router_node(&b_node.ref_name);
                    }
                }
                (NodeBackend::Vm, NodeBackend::Uplink) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let aux = format!(
                        "nlaux{:08x}",
                        fnv1a(format!("{id}:{}upl", a_node.id).as_bytes())
                    );
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&aux))?;
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "master", &aux])?;
                        ip(&["link", "set", UPLINK_IF, "up"])?;
                    }
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_vm".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(tap);
                    cable.if_b = Some(UPLINK_IF.into());
                }
                (NodeBackend::Bridge, NodeBackend::Bridge) => {
                    if !link_exists(&a_node.ref_name) || !link_exists(&b_node.ref_name) {
                        bail!("uno de los bridges del cable no existe");
                    }
                    let (va, vb) = veth_names_for(&id, "bb");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &va, "master", &a_node.ref_name])
                        .and_then(|_| ip(&["link", "set", &va, "up"]))
                        .and_then(|_| ip(&["link", "set", &vb, "master", &b_node.ref_name]))
                        .and_then(|_| ip(&["link", "set", &vb, "up"]));
                    if let Err(err) = res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando bridges con veth: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "bridge_bridge".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                }
                (NodeBackend::Bridge, NodeBackend::Netns) => {
                    if !link_exists(&a_node.ref_name) {
                        bail!("el bridge {} no existe", a_node.ref_name);
                    }
                    let pid = self.router_pid(&b_node.ref_name)?;
                    let (va, vb) = veth_names_for(&id, "br");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &vb, "netns", &pid.to_string()])
                        .and_then(|_| nsenter_ip(pid, &["link", "set", &vb, "up"]))
                        .and_then(|_| ip(&["link", "set", &va, "master", &a_node.ref_name]))
                        .and_then(|_| ip(&["link", "set", &va, "up"]));
                    if let Err(err) = res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando bridge con router netns: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "bridge_router".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    if self.routers.contains_key(&b_node.ref_name) {
                        let _ = self.sync_router_node(&b_node.ref_name);
                    }
                }
                (NodeBackend::Bridge, NodeBackend::Uplink) => {
                    if !link_exists(&a_node.ref_name) {
                        bail!("el bridge {} no existe", a_node.ref_name);
                    }
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "master", &a_node.ref_name])?;
                        ip(&["link", "set", UPLINK_IF, "up"])?;
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(UPLINK_IF.into()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_bridge".into();
                    cable.if_b = Some(UPLINK_IF.into());
                }
                (NodeBackend::Netns, NodeBackend::Netns) => {
                    let pid_a = self.router_pid(&a_node.ref_name)?;
                    let pid_b = self.router_pid(&b_node.ref_name)?;
                    let (va, vb) = veth_names_for(&id, "rr");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &va, "netns", &pid_a.to_string()])
                        .and_then(|_| ip(&["link", "set", &vb, "netns", &pid_b.to_string()]))
                        .and_then(|_| nsenter_ip(pid_a, &["link", "set", &va, "up"]))
                        .and_then(|_| nsenter_ip(pid_b, &["link", "set", &vb, "up"]));
                    if let Err(err) = res {
                        let _ = nsenter_ip(pid_a, &["link", "del", &va]);
                        bail!("conectando routers netns: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "router_router".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    let _ = self.sync_router_node(&a_node.ref_name);
                    let _ = self.sync_router_node(&b_node.ref_name);
                }
                (NodeBackend::Netns, NodeBackend::Uplink) => {
                    let pid = self.router_pid(&a_node.ref_name)?;
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "netns", &pid.to_string()])?;
                        nsenter_ip(pid, &["link", "set", UPLINK_IF, "up"])?;
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(UPLINK_IF.into()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_router".into();
                    cable.if_a = Some(UPLINK_IF.into());
                    cable.if_b = Some(UPLINK_IF.into());
                    if let Some(idx) = self.node_index(&a.node) {
                        let info = self.logical.uplink.clone();
                        if let Some(rt) = self.logical.nodes[idx].router.as_mut() {
                            rt.wan_port = Some(a.port.clone());
                            if let Some(info) = info.as_ref() {
                                rt.default_gateway = Some(info.host_ip.clone());
                            }
                        }
                        if let Some(info) = info {
                            let cidr = format!("{}/30", info.lab_ip);
                            if let Some(p) = self.logical.nodes[idx]
                                .ports
                                .iter_mut()
                                .find(|p| p.id == a.port)
                            {
                                p.ipv4 = Some(cidr.clone());
                            }
                            if link_exists(UPLINK_IF) {
                                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                                let _ = nsenter_ip(pid, &["addr", "add", &cidr, "dev", UPLINK_IF]);
                                let _ = nsenter_ip(
                                    pid,
                                    &["route", "replace", "default", "via", &info.host_ip],
                                );
                            }
                        }
                    }
                    if self.routers.contains_key(&a_node.ref_name) {
                        let _ = self.sync_router_node(&a_node.ref_name);
                    }
                }
                _ => bail!("combinación de backends no soportada para cablear"),
            }
            Ok(())
        })();
        if let Err(err) = outcome {
            // Limpieza best-effort de lo que se haya podido crear.
            if let Some(aux) = cable.aux_bridge.as_deref() {
                if link_exists(aux) {
                    let _ = ip(&["link", "del", aux]);
                }
            }
            if let Some(node_idx) = self.node_index(&a.node) {
                if self.logical.nodes[node_idx].backend == NodeBackend::Vm {
                    if let Some(nic) = a_port.nic {
                        let _ = self.vm_set_nic_bridge(&a_node.ref_name, nic, None);
                    }
                }
            }
            if let Some(node_idx) = self.node_index(&b.node) {
                if self.logical.nodes[node_idx].backend == NodeBackend::Vm {
                    if let Some(nic) = b_port.nic {
                        let _ = self.vm_set_nic_bridge(&b_node.ref_name, nic, None);
                    }
                }
            }
            return Err(err);
        }
        self.logical.cables.push(cable.clone());
        Ok(serde_json::to_value(cable)?)
    }

    fn router_pid(&self, name: &str) -> Result<u32> {
        self.routers
            .get(name)
            .map(|r| r.pid)
            .ok_or_else(|| anyhow!("el router netns {name} no está en ejecución"))
    }

    /// Desconecta un cable, deshaciendo sus primitivas y liberando los puertos.
    fn disconnect_cable(&mut self, id: &str) -> Result<Value> {
        let cable = self
            .logical
            .cables
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("cable no encontrado"))?;
        let a_node = self
            .node_clone(&cable.a.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let b_node = self
            .node_clone(&cable.b.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let a_port = self.port_clone(&cable.a.node, &cable.a.port);
        let b_port = self.port_clone(&cable.b.node, &cable.b.port);

        // 1. Liberar NICs de VM (desengancha el tap aunque la VM esté viva).
        for (node, port) in [(&a_node, &a_port), (&b_node, &b_port)] {
            if node.backend == NodeBackend::Vm {
                if let Some(nic) = port.as_ref().and_then(|p| p.nic) {
                    let _ = self.vm_set_nic_bridge(&node.ref_name, nic, None);
                }
            }
        }
        // 2. Interfaz del extremo Uplink (si no está dentro de un router netns).
        if (a_node.backend == NodeBackend::Uplink || b_node.backend == NodeBackend::Uplink)
            && cable.kind != "uplink_router"
            && link_exists(UPLINK_IF)
        {
            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
        }
        // 3. Extremos Netns: borrar veth/interfaz o devolver el uplink al lab.
        for (node, port) in [(&a_node, &a_port), (&b_node, &b_port)] {
            if node.backend == NodeBackend::Netns {
                let Some(ifname) = port.as_ref().and_then(|p| p.ifname.clone()) else {
                    continue;
                };
                if let Ok(pid) = self.router_pid(&node.ref_name) {
                    if cable.kind == "uplink_router" && ifname == UPLINK_IF {
                        let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "down"]);
                        let sup_pid = std::process::id().to_string();
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "netns", &sup_pid]);
                        if link_exists(UPLINK_IF) {
                            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
                            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
                        }
                        if let Some(idx) = self.logical.nodes.iter().position(|n| n.id == node.id) {
                            if let Some(rt) = self.logical.nodes[idx].router.as_mut() {
                                if rt.wan_port.as_deref() == Some(cable.a.port.as_str())
                                    || rt.wan_port.as_deref() == Some(cable.b.port.as_str())
                                {
                                    rt.wan_port = None;
                                    if rt.default_gateway.is_some() {
                                        rt.default_gateway = None;
                                    }
                                }
                            }
                            if let Some(p) = self.logical.nodes[idx]
                                .ports
                                .iter_mut()
                                .find(|p| p.id == port.as_ref().unwrap().id)
                            {
                                p.ipv4 = None;
                            }
                        }
                    } else {
                        let _ = nsenter_ip(pid, &["link", "del", &ifname]);
                    }
                }
            }
        }
        // 4. Veth directo entre bridges: borrar un extremo elimina el par.
        if cable.kind == "bridge_bridge" {
            if let Some(n) = cable.if_a.as_deref().or(cable.if_b.as_deref()) {
                if link_exists(n) {
                    let _ = ip(&["link", "del", n]);
                }
            }
        }
        // 5. Bridge auxiliar: al borrarlo se liberan taps/veth restantes.
        if let Some(aux) = cable.aux_bridge.as_deref() {
            if link_exists(aux) {
                let _ = ip(&["link", "del", aux]);
            }
        }
        // 6. Limpiar referencias de puertos y quitar el cable.
        for ep in [&cable.a, &cable.b] {
            self.set_port_ifname(&ep.node, &ep.port, None);
        }
        self.logical.cables.retain(|c| c.id != id);
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Reserva un puerto libre; en un switch-bridge dinámico crea uno nuevo
    /// (`pN`) si todos los existentes están conectados.
    fn alloc_free_port(&mut self, node_id: &str) -> Option<String> {
        if let Some(id) = self.free_port_id(node_id) {
            return Some(id);
        }
        let node = self.logical.nodes.iter_mut().find(|n| n.id == node_id)?;
        match node.backend {
            NodeBackend::Bridge | NodeBackend::Netns => {}
            _ => return None,
        }
        if node.backend == NodeBackend::Netns && node.ports.len() >= 8 {
            return None;
        }
        let mut n = node.ports.len() + 1;
        loop {
            let id = format!("p{n}");
            if !node.ports.iter().any(|p| p.id == id) {
                node.ports.push(LogicalPort {
                    id: id.clone(),
                    name: format!("Puerto {n}"),
                    nic: None,
                    ifname: None,
                    ipv4: None,
                    ..Default::default()
                });
                return Some(id);
            }
            n += 1;
        }
    }

    /// Copia de la topología lógica persistible (sin refrescar estado vivo).
    ///
    /// La autorización del uplink no se persiste: al reiniciar el backend debe
    /// reautorizarse explícitamente vía el helper root. El nodo Internet, su
    /// cable y el resto de la topología sí se conservan.
    fn config_logical(&self) -> LogicalConfig {
        let mut cfg = self.logical.clone();
        cfg.uplink = None;
        for node in &mut cfg.nodes {
            if node.backend == NodeBackend::Uplink {
                for port in &mut node.ports {
                    port.ipv4 = None;
                }
            }
            // Los campos de telemetría (MAC/IP observadas) no se persisten.
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
            }
        }
        cfg.nodes.sort_by(|a, b| a.id.cmp(&b.id));
        cfg.cables.sort_by(|a, b| a.id.cmp(&b.id));
        cfg
    }

    /// Topología lógica con estados/errores refrescados desde los backends.
    /// También rellena `mac` y `addresses` de los puertos con lo observado en
    /// el netns del lab y en el netns de cada router.
    fn state_logical(&mut self, interfaces: &[Iface]) -> LogicalConfig {
        let ifaces_by_name: HashMap<&str, &Iface> =
            interfaces.iter().map(|i| (i.name.as_str(), i)).collect();
        // Vecinos ARP/NDP del netns del lab y de cada router: permiten mostrar
        // la IP de una VM (por su MAC) cuando ya hubo tráfico en su L2.
        let mut neighbor_ips: HashMap<String, Vec<String>> = ip(&["-j", "neigh", "show"])
            .ok()
            .map(|raw| parse_neighbor_ips(&raw))
            .unwrap_or_default();
        let mut router_ifaces: HashMap<String, HashMap<String, Iface>> = HashMap::new();
        for (name, rt) in &self.routers {
            if let Ok(list) = collect_netns_ifaces(rt.pid) {
                router_ifaces.insert(
                    name.clone(),
                    list.into_iter().map(|i| (i.name.clone(), i)).collect(),
                );
            }
            if let Ok(raw) = nsenter_ip(rt.pid, &["-j", "neigh", "show"]) {
                for (mac, ips) in parse_neighbor_ips(&raw) {
                    let entry = neighbor_ips.entry(mac).or_default();
                    for ip in ips {
                        if !entry.contains(&ip) {
                            entry.push(ip);
                        }
                    }
                }
            }
        }
        let mut cfg = self.logical.clone();
        for node in &mut cfg.nodes {
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
            }
            match node.backend {
                NodeBackend::Vm => {
                    if let Some(rt) = self.vms.get_mut(&node.ref_name) {
                        let running = rt.is_running();
                        node.status = if rt.error.is_some() {
                            "error".into()
                        } else if running {
                            "running".into()
                        } else {
                            "stopped".into()
                        };
                        node.error = rt.error.clone();
                        for port in &mut node.ports {
                            if let Some(nic) = port.nic {
                                if let Some(n) = rt.nics.get(nic) {
                                    port.ifname = Some(n.tap.clone());
                                    port.mac = Some(n.mac.clone());
                                }
                            }
                        }
                    } else {
                        node.status = "missing".into();
                        node.error = Some("la VM no existe".into());
                    }
                }
                NodeBackend::Netns => {
                    if let Some(rt) = self.routers.get_mut(&node.ref_name) {
                        match rt.child.try_wait() {
                            Ok(Some(st)) => {
                                node.status = "error".into();
                                node.error = Some(format!("el proceso del router terminó ({st})"));
                            }
                            Ok(None) => {
                                node.status = "running".into();
                                node.error = None;
                            }
                            Err(err) => {
                                node.status = "error".into();
                                node.error = Some(err.to_string());
                            }
                        }
                    } else {
                        node.status = "stopped".into();
                    }
                }
                NodeBackend::Bridge => {
                    node.status = if link_exists(&node.ref_name) {
                        "up".into()
                    } else {
                        "missing".into()
                    };
                }
                NodeBackend::Uplink => {
                    node.status = if self.logical.uplink.is_some() {
                        "active".into()
                    } else {
                        "inactive".into()
                    };
                }
            }
            // Telemetría de interfaces del netns del laboratorio (bridges,
            // taps, veth del switch y extremo del uplink).
            let netns = (node.backend == NodeBackend::Netns)
                .then(|| router_ifaces.get(&node.ref_name))
                .flatten();
            for port in &mut node.ports {
                if let Some(ifname) = port.ifname.as_deref() {
                    let live = netns
                        .and_then(|map| map.get(ifname))
                        .or_else(|| ifaces_by_name.get(ifname).copied());
                    if let Some(iface) = live {
                        if port.mac.is_none() && !iface.mac.is_empty() {
                            port.mac = Some(iface.mac.clone());
                        }
                        if port.addresses.is_empty() {
                            port.addresses = iface.addresses.clone();
                        }
                    }
                }
                if node.backend == NodeBackend::Vm {
                    if let Some(mac) = port.mac.as_deref() {
                        if let Some(ips) = neighbor_ips.get(&mac.to_ascii_lowercase()) {
                            for ip in ips {
                                if !port.addresses.contains(ip) {
                                    port.addresses.push(ip.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        cfg
    }

    /// Restaura la topología lógica desde `lab.json` o la sintetiza a partir
    /// de la topología L2 cuando el laboratorio guardado no la tenía.
    fn restore_logical(&mut self, cfg: LogicalConfig) -> Result<Value> {
        if cfg.nodes.is_empty() && cfg.cables.is_empty() && cfg.uplink.is_none() {
            return self.synthesize_logical();
        }
        // El uplink requiere reautorización tras reiniciar el backend.
        self.logical.uplink = None;
        for node in &cfg.nodes {
            if self.logical.nodes.iter().any(|n| n.id == node.id) {
                let existing_idx = self
                    .logical
                    .nodes
                    .iter()
                    .position(|n| n.id == node.id)
                    .unwrap_or(0);
                let mut merged = node.clone();
                // Conserva la referencia real del backend ya creado.
                merged.ref_name = self.logical.nodes[existing_idx].ref_name.clone();
                if merged.backend == NodeBackend::Uplink {
                    merged.status = "inactive".into();
                    for port in &mut merged.ports {
                        port.ipv4 = None;
                    }
                }
                if merged.backend == NodeBackend::Vm {
                    // Estado/ifnames reales de los taps.
                    if let Some(rt) = self.vms.get(&merged.ref_name) {
                        for p in &mut merged.ports {
                            if let Some(nic) = p.nic {
                                if let Some(n) = rt.nics.get(nic) {
                                    p.ifname = Some(n.tap.clone());
                                }
                            }
                        }
                    }
                }
                self.logical.nodes[existing_idx] = merged;
                continue;
            }
            match node.backend {
                NodeBackend::Netns => {
                    let ports = node.ports.len().max(1) as u32;
                    self.create_netns_router(&node.ref_name, ports, node.x, node.y, &node.subtype)?;
                    if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == node.id) {
                        let mut merged = node.clone();
                        merged.ref_name = node.ref_name.clone();
                        merged.status = n.status.clone();
                        *n = merged;
                    } else if let Some(n) = self.logical.nodes.last_mut() {
                        let mut merged = node.clone();
                        merged.status = n.status.clone();
                        *n = merged;
                    }
                }
                NodeBackend::Uplink => {
                    let mut ports = node.ports.clone();
                    for port in &mut ports {
                        port.ipv4 = None;
                    }
                    self.logical.nodes.push(LogicalNode {
                        ports,
                        router: None,
                        status: "inactive".into(),
                        error: None,
                        ..node.clone()
                    });
                }
                NodeBackend::Vm => {
                    // Una VM ausente en este punto se registra como nodo huérfano.
                    self.logical.nodes.push(node.clone());
                }
                NodeBackend::Bridge => {
                    if link_exists(&node.ref_name) {
                        self.logical.nodes.push(node.clone());
                    }
                }
            }
        }
        self.logical.hood_positions = cfg.hood_positions;
        for cable in &cfg.cables {
            if self.logical.cables.iter().any(|c| c.id == cable.id) {
                continue;
            }
            self.connect_cable(cable.a.clone(), cable.b.clone())?;
        }
        // Aplica la configuración de cada router netns después de cablear
        // (los puertos ya tienen interfaz asignada).
        let routers: Vec<(String, RouterConfig, Vec<RouterPortConfig>)> = self
            .logical
            .nodes
            .iter()
            .filter(|n| n.backend == NodeBackend::Netns)
            .map(|n| {
                (
                    n.ref_name.clone(),
                    n.router.clone().unwrap_or(RouterConfig {
                        forwarding: true,
                        ..RouterConfig::default()
                    }),
                    n.ports
                        .iter()
                        .map(|p| RouterPortConfig {
                            id: p.id.clone(),
                            ipv4: p.ipv4.clone(),
                        })
                        .collect(),
                )
            })
            .collect();
        for (name, config, ports) in routers {
            self.configure_router(&name, config, ports)?;
        }
        Ok(
            json!({ "restored": true, "nodes": self.logical.nodes.len(), "cables": self.logical.cables.len() }),
        )
    }

    /// Sintetiza nodos/cables lógicos a partir de las NICs ya conectadas a
    /// bridges (migración de laboratorios guardados sin campo `logical`).
    fn synthesize_logical(&mut self) -> Result<Value> {
        let vm_names: Vec<String> = self.vms.keys().cloned().collect();
        for name in vm_names {
            let (role, subtype) = match self.vms.get(&name) {
                Some(rt) => (rt.spec.role.clone(), rt.spec.subtype.clone()),
                None => continue,
            };
            let nic_count = self.vms.get(&name).map(|r| r.nics.len()).unwrap_or(0);
            self.register_vm_node(&name, &role, &subtype, nic_count);
        }
        let bridges: Vec<String> = self.user_bridges.clone();
        for b in &bridges {
            self.ensure_bridge_node(b);
        }
        for name in self.vms.keys().cloned().collect::<Vec<_>>() {
            let nics: Vec<(usize, String)> = match self.vms.get(&name) {
                Some(rt) => rt
                    .spec
                    .nics
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (i, n.bridge.clone()))
                    .collect(),
                None => continue,
            };
            let node_id = format!("vm:{name}");
            for (i, bridge) in nics {
                if bridge.is_empty() {
                    continue;
                }
                let br_node = format!("br:{bridge}");
                if !self.logical.nodes.iter().any(|n| n.id == br_node) {
                    continue;
                }
                let port = self
                    .logical
                    .nodes
                    .iter()
                    .find(|n| n.id == node_id)
                    .and_then(|n| n.ports.iter().find(|p| p.nic == Some(i)))
                    .map(|p| p.id.clone());
                let Some(port) = port else { continue };
                let a = CableEndpoint {
                    node: node_id.clone(),
                    port,
                };
                if self.cable_on_port(&a).is_some() {
                    continue;
                }
                let Some(br_port) = self.alloc_free_port(&br_node) else {
                    continue;
                };
                let b = CableEndpoint {
                    node: br_node,
                    port: br_port,
                };
                if let Err(err) = self.connect_cable(a, b) {
                    tracing::warn!("sintetizando cable de VM {name}: {err}");
                }
            }
        }
        Ok(
            json!({ "synthesized": true, "nodes": self.logical.nodes.len(), "cables": self.logical.cables.len() }),
        )
    }

    /// Añade un puerto/NIC lógico a un switch-bridge, router netns o VM detenida.
    fn add_node_port(&mut self, node_id: &str) -> Result<Value> {
        let node = self
            .node_clone(node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
        match node.backend {
            NodeBackend::Bridge => {
                let port = self
                    .alloc_free_port(node_id)
                    .ok_or_else(|| anyhow!("el nodo {} no puede añadir más puertos", node.name))?;
                Ok(json!({ "node": node_id, "port": port }))
            }
            NodeBackend::Netns => {
                if node.ports.len() >= 8 {
                    bail!("el router {} ya tiene el máximo de 8 puertos", node.name);
                }
                let mut n = node.ports.len() + 1;
                let port_id = loop {
                    let id = format!("p{n}");
                    if !node.ports.iter().any(|p| p.id == id) {
                        break id;
                    }
                    n += 1;
                };
                let idx = self
                    .node_index(node_id)
                    .ok_or_else(|| anyhow!("nodo lógico no encontrado"))?;
                self.logical.nodes[idx].ports.push(LogicalPort {
                    id: port_id.clone(),
                    name: format!("Puerto {n}"),
                    nic: None,
                    ifname: None,
                    ipv4: None,
                    ..Default::default()
                });
                Ok(json!({ "node": node_id, "port": port_id }))
            }
            NodeBackend::Vm => {
                let vm_name = node.ref_name.clone();
                let idx = self
                    .node_index(node_id)
                    .ok_or_else(|| anyhow!("nodo lógico no encontrado"))?;
                let existing_nics = self
                    .vms
                    .get(&vm_name)
                    .map(|rt| rt.nics.len())
                    .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                if existing_nics >= MAX_NICS {
                    bail!("máximo {MAX_NICS} NICs por VM");
                }
                let nic_index = existing_nics;
                let tap = tap_name(&format!("{vm_name}#{nic_index}"));
                if self
                    .vms
                    .values()
                    .any(|v| v.nics.iter().any(|n| n.tap == tap))
                {
                    bail!("colisión de nombre de tap para {vm_name}");
                }
                let (export, port_id, tap) = {
                    let rt = self
                        .vms
                        .get_mut(&vm_name)
                        .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                    if rt.is_running() {
                        bail!("detén la VM {vm_name} antes de añadir una NIC");
                    }
                    let mac = resolve_mac(None, &vm_name, nic_index)?;
                    rt.spec.nics.push(NicSpec {
                        bridge: String::new(),
                        mac: Some(mac.clone()),
                    });
                    rt.nics.push(NicRuntime {
                        tap: tap.clone(),
                        mac,
                    });
                    if let Some(first) = rt.spec.nics.first() {
                        rt.spec.bridge = first.bridge.clone();
                        rt.spec.mac = first.mac.clone();
                    }
                    let export = serde_json::to_value(rt.info())?;
                    (export, format!("nic{nic_index}"), tap)
                };
                self.logical.nodes[idx].ports.push(LogicalPort {
                    id: port_id.clone(),
                    name: format!("NIC {}", idx_nic_label(&port_id)),
                    nic: Some(idx_nic_index(&port_id).unwrap_or(0)),
                    ifname: Some(tap),
                    ipv4: None,
                    ..Default::default()
                });
                Ok(json!({ "node": node_id, "port": port_id, "vm": export }))
            }
            NodeBackend::Uplink => bail!("el nodo Internet no permite puertos adicionales"),
        }
    }

    /// Quita un puerto/NIC lógico liberado (sin cables).
    fn del_node_port(&mut self, node_id: &str, port_id: &str) -> Result<Value> {
        let node = self
            .node_clone(node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
        let Some(port) = node.ports.iter().find(|p| p.id == port_id).cloned() else {
            bail!("el puerto {port_id} no existe en {}", node.name);
        };
        let ep = CableEndpoint {
            node: node_id.to_string(),
            port: port_id.to_string(),
        };
        if self.cable_on_port(&ep).is_some() {
            bail!(
                "el puerto {}:{} tiene un cable conectado",
                node.name,
                port_id
            );
        }
        match node.backend {
            NodeBackend::Bridge => {
                if node.ports.len() <= 1 {
                    bail!("el switch debe conservar al menos un puerto");
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Netns => {
                if node.ports.len() <= 1 {
                    bail!("el router debe conservar al menos un puerto");
                }
                if port.ifname.is_some() && self.routers.contains_key(&node.ref_name) {
                    if let Some(rt) = self.logical.nodes.iter_mut().find(|n| n.id == node_id) {
                        if rt.router.as_ref().and_then(|r| r.wan_port.as_deref()) == Some(port_id) {
                            bail!("el puerto {} es el WAN del router", port_id);
                        }
                    }
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Vm => {
                let vm_name = node.ref_name.clone();
                let Some(nic) = port.nic else {
                    bail!("el puerto {port_id} no corresponde a una NIC");
                };
                let Some(max_nic) = node.ports.iter().filter_map(|p| p.nic).max() else {
                    bail!("la VM no tiene NICs");
                };
                if nic != max_nic || node.ports.len() <= 1 {
                    bail!("solo se puede quitar la última NIC y la VM debe conservar al menos una");
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                {
                    let rt = self
                        .vms
                        .get_mut(&vm_name)
                        .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                    if rt.is_running() {
                        bail!("detén la VM {vm_name} antes de quitar una NIC");
                    }
                    rt.spec.nics.pop();
                    rt.nics.pop();
                    if let Some(first) = rt.spec.nics.first() {
                        rt.spec.bridge = first.bridge.clone();
                        rt.spec.mac = first.mac.clone();
                    }
                }
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Uplink => bail!("el nodo Internet no permite quitar su puerto"),
        }
        Ok(json!({ "node": node_id, "port": port_id, "deleted": true }))
    }

    fn refresh_vms(&mut self) {
        let names: Vec<String> = self.vms.keys().cloned().collect();
        for name in names {
            let rt = match self.vms.get_mut(&name) {
                Some(r) => r,
                None => continue,
            };
            let mut exited = false;
            let mut status = None;
            if let Some(child) = rt.child.as_mut() {
                if let Ok(Some(st)) = child.try_wait() {
                    exited = true;
                    status = Some(st);
                }
            }
            if exited {
                rt.child = None;
                rt.pid = None;
                rt.cleanup_runtime();
                if let Some(st) = status {
                    if !st.success() {
                        let tail = tail_file(&rt.qemu_log, 500);
                        if !tail.is_empty() {
                            rt.error = Some(format!("QEMU terminó ({st}): {tail}"));
                        }
                    }
                }
            }
        }
    }

    /// Espera a que salgan las VMs indicadas hasta `timeout`, recogiendo las
    /// que ya terminaron y limpiando sus recursos. Devuelve `true` si todas
    /// salieron.
    fn wait_vms_exit(&mut self, names: &[String], timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let mut alive = false;
            for name in names {
                let Some(rt) = self.vms.get_mut(name) else {
                    continue;
                };
                let exited = match rt.child.as_mut() {
                    Some(child) => matches!(child.try_wait(), Ok(Some(_))),
                    None => continue,
                };
                if exited {
                    rt.child = None;
                    rt.pid = None;
                    rt.cleanup_runtime();
                } else {
                    alive = true;
                }
            }
            if !alive {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Apaga todas las VMs de forma ordenada: primero pide ACPI powerdown a
    /// todas, espera a que el invitado sincronice y salga, y solo entonces
    /// recurre a SIGTERM/SIGKILL para las que no respondan. Libera después
    /// los routers netns.
    fn stop_all(&mut self) {
        let names: Vec<String> = self.vms.keys().cloned().collect();
        for name in &names {
            if let Some(rt) = self.vms.get(name) {
                if rt.child.is_some() {
                    let _ = rt.request_guest_powerdown();
                }
            }
        }
        if !self.wait_vms_exit(&names, VM_ACPI_SHUTDOWN_WAIT) {
            for name in &names {
                if let Some(rt) = self.vms.get(name) {
                    if rt.child.is_some() {
                        if let Some(pid) = rt.pid {
                            unsafe {
                                libc::kill(pid as i32, libc::SIGTERM);
                            }
                        }
                    }
                }
            }
            if !self.wait_vms_exit(&names, VM_TERM_WAIT) {
                for name in &names {
                    if let Some(rt) = self.vms.get_mut(name) {
                        if let Some(mut child) = rt.child.take() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                    }
                }
            }
        }
        for name in &names {
            if let Some(rt) = self.vms.get_mut(name) {
                if let Some(mut child) = rt.child.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                rt.pid = None;
                rt.cleanup_runtime();
            }
        }
        for (_, mut rt) in self.routers.drain() {
            let _ = rt.child.kill();
            let _ = rt.child.wait();
            let _ = fs::remove_file(&rt.shell_sock);
        }
    }

    fn state_value(&mut self) -> Result<Value> {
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

impl VmRuntime {
    /// `true` si el proceso QEMU sigue vivo; si terminó, limpia `child`/`pid`.
    fn is_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => {
                    self.child = None;
                    self.pid = None;
                    false
                }
                Err(_) => false,
            }
        } else {
            false
        }
    }

    /// Borra taps, detiene el hub serial y elimina sockets VNC/QMP.
    fn cleanup_runtime(&mut self) {
        for nic in &self.nics {
            let _ = ip(&["link", "del", &nic.tap]);
        }
        if let Some(h) = self.hub.take() {
            h.stop();
        }
        let _ = fs::remove_file(&self.vnc_sock);
        let _ = fs::remove_file(&self.qmp_sock);
    }

    /// Espera a que QEMU termine hasta `timeout`; devuelve `true` si salió.
    fn wait_child(child: &mut Child, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                _ => return false,
            }
        }
    }

    /// Pide al invitado un apagado ordenado por ACPI (QMP `system_powerdown`).
    /// El invitado sincroniza archivos y configuración antes de apagarse.
    /// Devuelve `true` si la petición se envió.
    fn request_guest_powerdown(&self) -> bool {
        if !self.qmp_sock.exists() {
            return false;
        }
        qmp_command(&self.qmp_sock, "system_powerdown", None).is_ok()
    }

    /// Detiene QEMU. Sin `force` intenta primero un apagado ordenado por ACPI
    /// (el invitado sincroniza archivos y configuraciones), luego SIGTERM y
    /// por último SIGKILL; con `force` mata directamente. Limpia los recursos
    /// de red y sockets al terminar.
    fn stop_process(&mut self, force: bool) {
        if let Some(mut child) = self.child.take() {
            if force {
                let _ = child.kill();
                let _ = child.wait();
            } else if child.try_wait().ok().flatten().is_none() {
                let pid = child.id() as i32;
                let mut exited = self.request_guest_powerdown()
                    && VmRuntime::wait_child(&mut child, VM_ACPI_SHUTDOWN_WAIT);
                if !exited {
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                    exited = VmRuntime::wait_child(&mut child, VM_TERM_WAIT);
                }
                if !exited {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
        self.pid = None;
        self.cleanup_runtime();
    }

    /// Proyecta el estado de la VM al tipo [`VmInfo`] que consume la UI.
    fn info(&self) -> VmInfo {
        let running = self.child.as_ref().map(|_| true).unwrap_or(false);
        let state = if self.error.is_some() {
            "error"
        } else if running {
            "running"
        } else {
            "stopped"
        };
        let nics: Vec<NicInfo> = self
            .nics
            .iter()
            .enumerate()
            .map(|(i, n)| NicInfo {
                index: i,
                bridge: self
                    .spec
                    .nics
                    .get(i)
                    .map(|s| s.bridge.clone())
                    .unwrap_or_default(),
                tap: n.tap.clone(),
                mac: n.mac.clone(),
            })
            .collect();
        let first = nics.first();
        VmInfo {
            name: self.spec.name.clone(),
            state: state.into(),
            bridge: first.map(|n| n.bridge.clone()).unwrap_or_default(),
            tap: first.map(|n| n.tap.clone()).unwrap_or_default(),
            mac: first.map(|n| n.mac.clone()).unwrap_or_default(),
            memory_mb: self.spec.memory_mb,
            cpus: self.spec.cpus,
            disk_gb: self.spec.disk_gb,
            disk: self.disk.display().to_string(),
            iso: self.spec.iso.clone(),
            serial_log: self.serial.display().to_string(),
            pid: self.pid,
            error: self.error.clone(),
            nics,
            cloud_init: self.spec.cloud_init.is_some(),
            cloud_init_profile: self
                .spec
                .cloud_init
                .as_ref()
                .and_then(|ci| ci.profile.clone()),
            disk_image: self.spec.disk_image.clone(),
            offline: self.spec.offline,
            vnc: running && self.vnc_sock.exists(),
            role: self.spec.role.clone(),
            subtype: self.spec.subtype.clone(),
        }
    }
}

/* ---------------- lanzador persistente de QEMU ---------------- */

/// Tarea que lanza un QEMU y devuelve el resultado por un canal.
type SpawnJob = Box<dyn FnOnce() + Send>;

/// Hilo persistente único desde el que se lanzan todos los QEMU. Existe para
/// que `PR_SET_PDEATHSIG` apunte a un hilo que vive tanto como el supervisor
/// (y no al hilo efímero que atendió una petición RPC).
fn qemu_spawner() -> &'static mpsc::Sender<SpawnJob> {
    static SPAWNER: std::sync::OnceLock<mpsc::Sender<SpawnJob>> = std::sync::OnceLock::new();
    SPAWNER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SpawnJob>();
        let _ = std::thread::Builder::new()
            .name("qemu-spawner".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            });
        tx
    })
}

/// Lanza QEMU desde el hilo lanzador persistente con PR_SET_PDEATHSIG.
/// Así el proceso hijo queda ligado a un hilo que vive tanto como el
/// supervisor, y no al hilo efímero que atendió la petición RPC.
fn spawn_qemu(mut cmd: Command) -> std::io::Result<Child> {
    let (tx, rx) = mpsc::channel::<std::io::Result<Child>>();
    let job: SpawnJob = Box::new(move || {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let res = cmd.spawn();
        let _ = tx.send(res);
    });
    qemu_spawner()
        .send(job)
        .map_err(|_| std::io::Error::other("hilo lanzador de QEMU no disponible"))?;
    rx.recv()
        .map_err(|_| std::io::Error::other("el hilo lanzador de QEMU no respondió"))?
}

/* ---------------- utilidades del laboratorio ---------------- */

/// Ejecuta `ip` dentro del netns y devuelve su stdout; si falla, el stderr.
fn ip(args: &[&str]) -> Result<String> {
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
fn link_exists(name: &str) -> bool {
    Command::new("ip")
        .args(["link", "show", name])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Extremo dentro del netns del laboratorio del enlace L2 autorizado.
const UPLINK_IF: &str = "nluplink-l";

/// Valida un nombre de nodo lógico (1–24 chars, seguro como ruta y sin `..`).
fn validate_logical_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 24 {
        bail!("el nombre del nodo debe tener entre 1 y 24 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de nodo inválido: {name}");
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        bail!("nombre de nodo inválido: {name}");
    }
    Ok(())
}

/// Extrae el índice `N` de un id de puerto `nicN` (o 0 si no aplica).
fn idx_nic_index(port_id: &str) -> Option<usize> {
    port_id.strip_prefix("nic")?.parse::<usize>().ok()
}

/// Etiqueta 1-based para mostrar la NIC `nicN` como `N+1`.
fn idx_nic_label(port_id: &str) -> usize {
    idx_nic_index(port_id).map(|n| n + 1).unwrap_or(1)
}

/// Genera `count` puertos lógicos; con `nic_based` se numeran como `nicN`,
/// si no como `p1..pN`. Los puertos de VM llevan `nic = Some(i)`.
fn logical_ports(count: u32, nic_based: bool) -> Vec<LogicalPort> {
    (0..count)
        .map(|i| {
            let (id, name, nic) = if nic_based {
                (
                    format!("nic{i}"),
                    format!("NIC {}", i + 1),
                    Some(i as usize),
                )
            } else {
                (format!("p{}", i + 1), format!("Puerto {}", i + 1), None)
            };
            LogicalPort {
                id,
                name,
                nic,
                ifname: None,
                ipv4: None,
                ..Default::default()
            }
        })
        .collect()
}

/// Nombres deterministas (máx. 15 chars) para un par veth identificado por
/// `id` y `prefix`.
fn veth_names_for(id: &str, prefix: &str) -> (String, String) {
    let a = fnv1a(format!("{prefix}:{id}:a").as_bytes());
    let b = fnv1a(format!("{prefix}:{id}:b").as_bytes());
    (
        format!("nl{prefix}{:06x}", a % 0x1000000),
        format!("nl{prefix}{:06x}", b % 0x1000000),
    )
}

/// Ejecuta una orden dentro del netns de `pid` y devuelve su stdout.
fn nsenter_ip(pid: u32, args: &[&str]) -> Result<String> {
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
fn nsenter_run(pid: u32, args: &[&str]) -> Result<()> {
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
fn nsenter_sh(pid: u32, script: &str) -> Result<()> {
    nsenter_run(pid, &["sh", "-c", script])
}

/// Lista las interfaces del netns actual marcando los taps conocidos.
fn collect_ifaces(vms: &HashMap<String, VmRuntime>) -> Result<Vec<Iface>> {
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
fn parse_neighbor_ips(raw: &str) -> HashMap<String, Vec<String>> {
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
        if mac.is_empty() || dst.is_empty() || dst.to_ascii_lowercase().starts_with("fe80:") {
            continue;
        }
        let list = map.entry(mac).or_default();
        if !list.iter().any(|x| x == dst) {
            list.push(dst.to_string());
        }
    }
    map
}

/// Lee las interfaces del netns de un router (`pid`) para exponer sus MAC y
/// direcciones en el estado lógico sin entrar al netns desde la UI.
fn collect_netns_ifaces(pid: u32) -> Result<Vec<Iface>> {
    let addr_raw = nsenter_ip(pid, &["-j", "addr", "show"])?;
    let link_raw = nsenter_ip(pid, &["-j", "-s", "-d", "link", "show"])?;
    parse_ifaces(&addr_raw, &link_raw, &[])
}

/// Construye la lista de interfaces (con direcciones, estado, MAC, master y
/// contadores) a partir del JSON de `ip -j addr` e `ip -j -s -d link`.
fn parse_ifaces(addr_raw: &str, link_raw: &str, tap_names: &[&str]) -> Result<Vec<Iface>> {
    let addrs: Value = serde_json::from_str(addr_raw).context("JSON de ip addr")?;
    let links: Value = serde_json::from_str(link_raw).context("JSON de ip link")?;
    let mut by_name: HashMap<String, Iface> = HashMap::new();

    if let Some(arr) = links.as_array() {
        for item in arr {
            let name = item["ifname"].as_str().unwrap_or_default().to_string();
            if name.is_empty() {
                continue;
            }
            let flags = item["flags"].as_array().cloned().unwrap_or_default();
            let up = flags.iter().any(|f| f.as_str() == Some("UP"));
            let kind = if tap_names.contains(&name.as_str()) {
                "tap".to_string()
            } else {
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

    let mut list: Vec<Iface> = by_name.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

/// Valida un nombre de interfaz Linux dentro del laboratorio (1–15 chars).
fn validate_ifname(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 15 {
        bail!("el nombre de interfaz debe tener entre 1 y 15 caracteres");
    }
    if name == "lo" {
        bail!("no puedes usar 'lo'");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de interfaz inválido: {name}");
    }
    if name.starts_with('-') || name.starts_with('.') {
        bail!("nombre de interfaz inválido: {name}");
    }
    Ok(())
}

/// Valida el nombre de una VM (seguro como componente de ruta).
fn validate_vm_name(name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.len() > 24 {
        bail!("el nombre de la VM debe tener entre 1 y 24 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de VM inválido (usa letras, números, -, _ o .)");
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        bail!("nombre de VM inválido: {name}");
    }
    Ok(())
}

/// Valida el nombre de una instantánea de VM (`[A-Za-z0-9_-]`, 1–32 chars).
fn validate_snapshot_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 32 {
        bail!("el nombre de la instantánea debe tener entre 1 y 32 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de instantánea inválido (letras, números, -, _ o .)");
    }
    if name.starts_with('-') || name.starts_with('.') {
        bail!("nombre de instantánea inválido: {name}");
    }
    Ok(())
}

/// Devuelve la MAC manual normalizada o una MAC local determinista para la
/// NIC `idx` de `vm`.
fn resolve_mac(opt: Option<&str>, vm: &str, idx: usize) -> Result<String> {
    match opt.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let mac = normalize_mac(raw)?;
            Ok(mac)
        }
        None => Ok(mac_for(&format!("{vm}#{idx}"))),
    }
}

/// Normaliza una MAC a minúsculas con `:`; rechaza valores no válidos.
fn normalize_mac(raw: &str) -> Result<String> {
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 6
        || parts
            .iter()
            .any(|p| p.len() != 2 || !p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        bail!("MAC inválida (formato xx:xx:xx:xx:xx:xx): {raw}");
    }
    let first = u8::from_str_radix(parts[0], 16).unwrap_or(0);
    if first & 0x01 != 0 {
        bail!("la MAC debe ser unicast (el primer octeto debe ser par): {raw}");
    }
    Ok(parts
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(":"))
}

/// Valida y normaliza los campos de cloud-init (usuario, contraseña, SSH key).
fn normalize_cloud_init(ci: &mut CloudInit) -> Result<()> {
    let user = ci.user.trim().to_string();
    if user.is_empty() {
        ci.user = default_ci_user();
    } else {
        ci.user = user;
    }
    let u = &ci.user;
    let mut chars = u.chars();
    let first_ok = chars
        .next()
        .map(|c| c.is_ascii_lowercase() || c == '_')
        .unwrap_or(false);
    if !first_ok
        || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        || u.len() > 32
    {
        bail!("usuario cloud-init inválido (minúsculas, números, _ o -; empieza por letra o _)");
    }
    if let Some(pw) = ci.password.as_mut() {
        if pw.is_empty() {
            ci.password = None;
        } else {
            if pw.len() > 128 || pw.chars().any(|c| c.is_control()) {
                bail!("contraseña cloud-init inválida");
            }
        }
    }
    if let Some(key) = ci.ssh_key.as_mut() {
        *key = key.trim().to_string();
        if key.is_empty() {
            ci.ssh_key = None;
        } else if key.len() > 4096 || key.chars().any(|c| c.is_control()) {
            bail!("clave SSH cloud-init inválida (una sola línea, sin caracteres de control)");
        }
    }
    let profile = ci
        .profile
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    ci.profile = match profile.as_str() {
        "" | "cloud-init" | "cloudinit" | "generic" => None,
        "alpine" | "alpine-tiny" | "tiny" => Some("alpine-tiny".into()),
        other => bail!("perfil cloud-init desconocido: {other}"),
    };
    if ci.profile.as_deref() == Some("alpine-tiny") && ci.password.is_none() {
        bail!("Alpine Tiny Cloud necesita una contraseña para root y alpine");
    }
    Ok(())
}

/// Comprueba la firma qcow2 (`QFI\xfb`) de un archivo regular antes de usarlo
/// como disco base; no modifica el archivo.
fn validate_qcow2(path: &Path) -> Result<()> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("abriendo {}", path.display()))?;
    let mut magic = [0u8; 4];
    std::io::Read::read_exact(&mut file, &mut magic)
        .with_context(|| format!("leyendo cabecera de {}", path.display()))?;
    if &magic != b"QFI\xfb" {
        bail!("el archivo no es un disco qcow2 válido: {}", path.display());
    }
    Ok(())
}

/// Convierte la imagen qcow2 `src` en el disco `dst` de la VM (qcow2 plano y
/// autocontenido) de forma atómica mediante un temporal. El original no se toca.
fn copy_qcow2_image(src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_extension("qcow2.import");
    let _ = fs::remove_file(&tmp);
    let out = Command::new("qemu-img")
        .args(["convert", "-O", "qcow2"])
        .arg(src)
        .arg(&tmp)
        .output()
        .context("ejecutando qemu-img convert")?;
    if !out.status.success() {
        let _ = fs::remove_file(&tmp);
        bail!(
            "qemu-img convert falló: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    fs::rename(&tmp, dst).with_context(|| format!("renombrando {}", dst.display()))?;
    Ok(())
}

/// Escapa `s` como literal de cadena JSON (con comillas) para YAML/cloud-init.
fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Genera un hash SHA-512 crypt (`$6$...`) para `password` usando `openssl
/// passwd -6`; la contraseña se pasa por `stdin` para no exponerla en la línea
/// de comandos. Requiere `openssl` en PATH.
fn sha512_crypt_hash(password: &str, tag: &str) -> Result<String> {
    use std::io::Write as _;
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let salt = format!(
        "{:016x}",
        fnv1a(format!("{tag}:{password}:{nanos}:{}", std::process::id()).as_bytes())
    );
    let mut child = Command::new("openssl")
        .args(["passwd", "-6", "-salt", &salt, "-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("ejecutando openssl (necesario para Alpine Tiny Cloud)")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(password.as_bytes())
            .context("enviando contraseña a openssl")?;
    }
    let out = child
        .wait_with_output()
        .context("esperando a openssl passwd")?;
    let hash = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || !hash.starts_with("$6$") || hash.len() < 20 {
        bail!(
            "openssl passwd -6 falló generando el hash de contraseña: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(hash)
}

/// Genera el seed ISO de cloud-init (user-data + meta-data) con `xorriso` y
/// devuelve su ruta. Requiere `xorriso` y, para Alpine Tiny Cloud, `openssl`.
fn build_cloud_init(vm_dir: &Path, ci: &CloudInit, vm: &str) -> Result<PathBuf> {
    let dir = vm_dir.join("cloud-init");
    fs::create_dir_all(&dir)?;
    let alpine_tiny = ci.profile.as_deref() == Some("alpine-tiny");
    let mut user_data = String::new();
    if alpine_tiny {
        // Tiny Cloud (Alpine Cloud `tiny`) no implementa `chpasswd`: solo
        // aplica `users[].hashed_passwd` con `lock_passwd: false`. Generamos
        // hashes SHA-512 crypt y los inyectamos para root y alpine.
        let pw = ci
            .password
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("Alpine Tiny Cloud necesita una contraseña")?;
        let hash = sha512_crypt_hash(pw, vm)?;
        user_data.push_str("#cloud-config\n");
        user_data.push_str("users:\n");
        for user in ["root", "alpine"] {
            user_data.push_str(&format!("  - name: {user}\n"));
            user_data.push_str(&format!("    hashed_passwd: {}\n", json_str(&hash)));
            user_data.push_str("    lock_passwd: false\n");
        }
        user_data.push_str("ssh_pwauth: true\n");
    } else {
        let pw = ci.password.as_deref().filter(|s| !s.is_empty());
        user_data.push_str("#cloud-config\n");
        user_data.push_str(&format!("hostname: {}\n", json_str(vm)));
        user_data.push_str("manage_etc_hosts: true\n");
        user_data.push_str("ssh_pwauth: true\n");
        let user = ci.user.trim();
        if user == "root" {
            // cloud-init bloquea el login de root por SSH por defecto.
            user_data.push_str("disable_root: false\n");
        }
        user_data.push_str("users:\n");
        user_data.push_str(&format!("  - name: {}\n", json_str(user)));
        user_data.push_str("    shell: /bin/bash\n");
        user_data.push_str("    lock_passwd: false\n");
        user_data.push_str("    sudo: ALL=(ALL) NOPASSWD:ALL\n");
        // Emitimos siempre el hash SHA-512 (`hashed_passwd`) en lugar de
        // `plain_text_passwd`: funciona en cloud-init estándar (Debian/Ubuntu)
        // y también en implementaciones mínimas que solo aplican hashes.
        // `plain_text_passwd` lo ignoran algunas imágenes (p. ej. Tiny Cloud).
        if let Some(pw) = pw {
            let hash = sha512_crypt_hash(pw, vm)?;
            user_data.push_str(&format!("    hashed_passwd: {}\n", json_str(&hash)));
        }
        if let Some(key) = ci
            .ssh_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            user_data.push_str("    ssh_authorized_keys:\n");
            user_data.push_str(&format!("      - {}\n", json_str(key)));
        }
    }
    fs::write(dir.join("user-data"), &user_data)?;
    let meta = format!(
        "instance-id: netlab-{vm}\nlocal-hostname: {}\n",
        json_str(vm)
    );
    fs::write(dir.join("meta-data"), meta)?;

    let iso = dir.join("seed.iso");
    let _ = fs::remove_file(&iso);
    let out = Command::new("xorriso")
        .args(["-as", "mkisofs", "-output"])
        .arg(&iso)
        .args(["-volid", "cidata", "-joliet", "-rock", "-quiet"])
        .arg(dir.join("user-data"))
        .arg(dir.join("meta-data"))
        .output()
        .context("ejecutando xorriso (necesario para cloud-init)")?;
    if !out.status.success() {
        bail!(
            "xorriso falló generando el seed de cloud-init: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(iso)
}

/* ---------------- QMP (instantáneas en caliente) ---------------- */

/// Conecta al socket QMP y consume el saludo (`qmp_capabilities`).
fn qmp_connect(path: &Path) -> Result<BufReader<UnixStream>> {
    let stream = UnixStream::connect(path)
        .with_context(|| format!("conectando a QMP {}", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    stream.set_write_timeout(Some(Duration::from_secs(6)))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).context("leyendo saludo QMP")?;
    let mut w = reader.get_ref().try_clone()?;
    w.write_all(b"{\"execute\":\"qmp_capabilities\"}\n")?;
    w.flush()?;
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            bail!("QMP cerró la conexión");
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(trimmed).context("respuesta QMP inválida")?;
        if let Some(err) = v.get("error") {
            bail!("QMP: {}", qmp_error_text(err));
        }
        if v.get("return").is_some() {
            return Ok(reader);
        }
    }
}

/// Extrae el mensaje de un objeto de error QMP (`{"desc": ...}`).
fn qmp_error_text(err: &Value) -> String {
    err.get("desc")
        .and_then(|d| d.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| err.to_string())
}

/// Envía un comando QMP y espera la respuesta correspondiente, saltando
/// eventos asíncronos. Devuelve `return` o el error QMP como `anyhow::Error`.
fn qmp_command(path: &Path, execute: &str, args: Option<Value>) -> Result<Value> {
    let mut reader = qmp_connect(path)?;
    let mut w = reader.get_ref().try_clone()?;
    let mut cmd = json!({ "execute": execute });
    if let Some(a) = args {
        cmd["arguments"] = a;
    }
    let mut payload = serde_json::to_vec(&cmd)?;
    payload.push(b'\n');
    w.write_all(&payload)?;
    w.flush()?;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            bail!("QMP cerró la conexión sin responder a {execute}");
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(trimmed).context("respuesta QMP inválida")?;
        if let Some(err) = v.get("error") {
            bail!("QMP: {}", qmp_error_text(err));
        }
        if let Some(ret) = v.get("return") {
            return Ok(ret.clone());
        }
        // eventos asíncronos: seguir leyendo hasta la respuesta
    }
}

/// Detecta el prefijo de error de una respuesta HMP (`Error: ...`).
fn hmp_error(text: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Error")
            || t.starts_with("error")
            || t.starts_with("Could not")
            || t.starts_with("No snapshot")
            || t.starts_with("Snapshot")
            || t.contains("does not exist")
            || t.contains("not found")
            || t.contains("not supported")
        {
            return Some(t.to_string());
        }
    }
    None
}

/// Ejecuta un comando HMP a través de QMP (`human-monitor-command`).
fn qmp_hmp(path: &Path, command: &str) -> Result<String> {
    let value = qmp_command(
        path,
        "human-monitor-command",
        Some(json!({ "command-line": command })),
    )?;
    let text = value.as_str().unwrap_or("").to_string();
    if let Some(err) = hmp_error(&text) {
        bail!("{err}");
    }
    Ok(text)
}

/// Extrae los nombres de instantánea de la salida de `info snapshots` (HMP).
fn parse_hmp_snapshots(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let tag = parts[1];
        // Solo filas de datos: `--  TAG  ...` o `ID  TAG  ...` con ID numérico.
        if !(parts[0] == "--" || parts[0].chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        if tag == "TAG" || tag.chars().all(|c| c == '-') {
            continue;
        }
        if validate_snapshot_name(tag).is_ok() {
            out.push(tag.to_string());
        }
    }
    out
}

/// Lista instantáneas leyendo el qcow2 con `qemu-img` (funciona en frío, con
/// la VM apagada).
fn list_snapshots_file(disk: &Path) -> Result<Vec<String>> {
    let out = Command::new("qemu-img")
        .args(["info", "--output=json"])
        .arg(disk)
        .output()
        .context("ejecutando qemu-img info")?;
    if !out.status.success() {
        bail!(
            "qemu-img info falló: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let value: Value = serde_json::from_slice(&out.stdout).context("JSON de qemu-img")?;
    let mut out = Vec::new();
    if let Some(arr) = value["snapshots"].as_array() {
        for s in arr {
            if let Some(name) = s["name"].as_str() {
                out.push(name.to_string());
            }
        }
    }
    Ok(out)
}

/// Nombre determinista del tap de una VM/NIC (máx. 15 chars, prefijo `nla`).
fn tap_name(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes());
    format!("nl{:08x}", h)
}

/// MAC local determinista (`52:54:00:...`) derivada de `vm`.
fn mac_for(vm: &str) -> String {
    let h = fnv1a(vm.as_bytes()).to_be_bytes();
    format!("52:54:00:{:02x}:{:02x}:{:02x}", h[1], h[2], h[3])
}

/// Hash FNV-1a de 32 bits usado para taps, MACs y nombres estables.
fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for b in bytes {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    hash
}

/// Últimos `max` bytes de un archivo como texto (vacío si no se puede leer).
fn tail_file(path: &Path, max: usize) -> String {
    let data = match fs::read(path) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    let start = data.len().saturating_sub(max);
    String::from_utf8_lossy(&data[start..]).to_string()
}

/* ---------------- terminal interactiva del laboratorio (PTY) ---------------- */

/// Crea el socket Unix del shell del laboratorio y lo atiende en un hilo aparte.
fn spawn_shell_listener(path: PathBuf, dir: PathBuf) {
    std::thread::spawn(move || {
        let _ = fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(err) => {
                tracing::warn!("shell.sock: {err}");
                return;
            }
        };
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    let dir = dir.clone();
                    std::thread::spawn(move || handle_shell_conn(stream, dir));
                }
                Err(_) => break,
            }
        }
    });
}

/// Crea el socket Unix del shell de un router netns y lo atiende en un hilo.
fn spawn_router_shell_listener(path: PathBuf, dir: PathBuf, pid: u32) {
    std::thread::spawn(move || {
        let _ = fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(err) => {
                tracing::warn!("router shell.sock ({}): {err}", path.display());
                return;
            }
        };
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    let dir = dir.clone();
                    std::thread::spawn(move || handle_router_shell_conn(stream, dir, pid));
                }
                Err(_) => break,
            }
        }
    });
}

/// Atiende el shell de un router: abre una PTY con `nsenter -t pid -n bash`.
fn handle_router_shell_conn(stream: UnixStream, dir: PathBuf, pid: u32) {
    {
        let mut w = &stream;
        let _ = w.write_all(
            b"Shell interactiva dentro del netns del router.\r\nEscribe 'exit' para cerrar.\r\n\r\n",
        );
    }
    let env = crate::pty::shell_env("router:\\w\\$ ");
    let pid_s = pid.to_string();
    let args = [
        "-t",
        pid_s.as_str(),
        "-n",
        "--",
        "bash",
        "--noprofile",
        "--norc",
        "-i",
    ];
    let pty = match crate::pty::spawn_shell("nsenter", &args, &env, Some(&dir)) {
        Ok(p) => p,
        Err(err) => {
            let mut w = &stream;
            let _ =
                w.write_all(format!("No se pudo iniciar bash del router: {err}\r\n").as_bytes());
            return;
        }
    };
    let child_pid = pty.child.id() as i32;
    let mut m_read = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut m_write = pty.master;
    let mut s_read = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let s_write = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let ctrl = stream;
    let ctrl1 = ctrl.try_clone().ok();
    let ctrl2 = ctrl.try_clone().ok();
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match m_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut w = &s_write;
                    if w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Some(c) = ctrl1 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match s_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if m_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        unsafe {
            libc::kill(child_pid, libc::SIGHUP);
        }
        if let Some(c) = ctrl2 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });
    let mut child = pty.child;
    let _ = child.wait();
    let _ = ctrl.shutdown(Shutdown::Both);
    let _ = t1.join();
    let _ = t2.join();
}

/// Atiende una conexión al socket del shell: abre una PTY con `bash` dentro
/// del netns y reenvía bytes en ambos sentidos hasta que el cliente cierra.
fn handle_shell_conn(stream: UnixStream, dir: PathBuf) {
    {
        let mut w = &stream;
        let _ = w.write_all(
            b"Shell interactivo dentro del laboratorio (netns aislado).\r\nEscribe 'exit' para cerrar.\r\n\r\n",
        );
    }
    let env = crate::pty::shell_env("lab:\\w\\$ ");
    let pty =
        match crate::pty::spawn_shell("bash", &["--noprofile", "--norc", "-i"], &env, Some(&dir)) {
            Ok(p) => p,
            Err(err) => {
                let mut w = &stream;
                let _ = w.write_all(format!("No se pudo iniciar bash: {err}\r\n").as_bytes());
                return;
            }
        };
    let pid = pty.child.id() as i32;
    let mut m_read = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut m_write = pty.master;
    let mut s_read = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let s_write = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let ctrl = stream;
    let ctrl1 = ctrl.try_clone().ok();
    let ctrl2 = ctrl.try_clone().ok();

    // PTY master -> cliente
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match m_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut w = &s_write;
                    if w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Some(c) = ctrl1 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });

    // Cliente -> PTY master
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match s_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if m_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        unsafe {
            libc::kill(pid, libc::SIGHUP);
        }
        if let Some(c) = ctrl2 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });

    let mut child = pty.child;
    let _ = child.wait();
    let _ = ctrl.shutdown(Shutdown::Both);
    let _ = t1.join();
    let _ = t2.join();
}

/* ---------------- consola serial interactiva por VM ---------------- */

/// Estado compartido del hub serial: buffer circular, clientes de terminal y
/// si la conexión con QEMU está activa.
struct HubInner {
    buf: VecDeque<u8>,
    clients: Vec<(u64, mpsc::Sender<Vec<u8>>)>,
    qemu: Option<UnixStream>,
    qemu_gen: u64,
    next_client: u64,
    closed: bool,
}

/// Multiplexa la salida serial de una VM entre el log, el buffer y las
/// terminales conectadas; también acepta entrada de las terminales hacia QEMU.
struct SerialHub {
    inner: Arc<Mutex<HubInner>>,
    serial_sock: PathBuf,
    term_sock: PathBuf,
}

/// Bloquea el hub aunque el mutex esté envenenado.
fn lock_hub(inner: &Arc<Mutex<HubInner>>) -> std::sync::MutexGuard<'_, HubInner> {
    match inner.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

impl SerialHub {
    fn start(vm_dir: &Path, serial_log: &Path) -> Result<Self> {
        fs::create_dir_all(vm_dir)?;
        let _ = fs::write(serial_log, b"");
        let serial_sock = vm_dir.join("qemu-serial.sock");
        let term_sock = vm_dir.join("term.sock");
        let _ = fs::remove_file(&serial_sock);
        let _ = fs::remove_file(&term_sock);
        let serial_listener = UnixListener::bind(&serial_sock)
            .with_context(|| format!("enlazando {}", serial_sock.display()))?;
        let term_listener = UnixListener::bind(&term_sock)
            .with_context(|| format!("enlazando {}", term_sock.display()))?;

        let inner = Arc::new(Mutex::new(HubInner {
            buf: VecDeque::new(),
            clients: Vec::new(),
            qemu: None,
            qemu_gen: 0,
            next_client: 0,
            closed: false,
        }));

        let inner_q = Arc::clone(&inner);
        let log = serial_log.to_path_buf();
        std::thread::spawn(move || serial_qemu_accept(serial_listener, inner_q, log));

        let inner_t = Arc::clone(&inner);
        std::thread::spawn(move || serial_term_accept(term_listener, inner_t));

        Ok(Self {
            inner,
            serial_sock,
            term_sock,
        })
    }

    /// Cierra el hub y sus terminales (mejor esfuerzo).
    fn stop(&self) {
        {
            let mut g = lock_hub(&self.inner);
            g.closed = true;
            g.qemu = None;
            g.clients.clear();
            g.buf.clear();
        }
        let _ = UnixStream::connect(&self.serial_sock);
        let _ = UnixStream::connect(&self.term_sock);
        let _ = fs::remove_file(&self.serial_sock);
        let _ = fs::remove_file(&self.term_sock);
    }
}

/// Acepta la conexión de QEMU al socket serial y lanza el lector que reparte
/// su salida.
fn serial_qemu_accept(listener: UnixListener, inner: Arc<Mutex<HubInner>>, log: PathBuf) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { break };
        let gen_id = {
            let mut g = lock_hub(&inner);
            if g.closed {
                break;
            }
            let writer = match stream.try_clone() {
                Ok(s) => s,
                Err(_) => continue,
            };
            g.qemu_gen = g.qemu_gen.wrapping_add(1);
            let gen = g.qemu_gen;
            g.qemu = Some(writer);
            gen
        };
        let inner_r = Arc::clone(&inner);
        let log = log.clone();
        std::thread::spawn(move || serial_qemu_reader(stream, inner_r, log, gen_id));
    }
}

/// Lee la salida serial de QEMU, la añade al buffer circular y al log, y la
/// difunde a las terminales conectadas.
fn serial_qemu_reader(
    mut stream: UnixStream,
    inner: Arc<Mutex<HubInner>>,
    log: PathBuf,
    gen_id: u64,
) {
    let mut logf = OpenOptions::new().create(true).append(true).open(&log).ok();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let chunk = buf[..n].to_vec();
                if let Some(f) = logf.as_mut() {
                    let _ = f.write_all(&chunk);
                    let _ = f.flush();
                }
                let mut g = lock_hub(&inner);
                if g.closed {
                    break;
                }
                for b in &chunk {
                    g.buf.push_back(*b);
                }
                while g.buf.len() > SERIAL_RING {
                    g.buf.pop_front();
                }
                g.clients.retain(|(_, tx)| tx.send(chunk.clone()).is_ok());
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let mut g = lock_hub(&inner);
    if g.qemu_gen == gen_id {
        g.qemu = None;
        g.clients.clear();
    }
}

/// Acepta conexiones de terminales al serial: envía lo ya buffereado y las
/// registra para recibir lo siguiente.
fn serial_term_accept(listener: UnixListener, inner: Arc<Mutex<HubInner>>) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { break };
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let id = {
            let mut g = lock_hub(&inner);
            if g.closed {
                break;
            }
            g.next_client = g.next_client.wrapping_add(1);
            let id = g.next_client;
            let snapshot: Vec<u8> = g.buf.iter().cloned().collect();
            if !snapshot.is_empty() {
                let mut w = &stream;
                if w.write_all(&snapshot).is_err() {
                    continue;
                }
            }
            g.clients.push((id, tx));
            id
        };
        let (Ok(ctrl), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
            let mut g = lock_hub(&inner);
            g.clients.retain(|(cid, _)| *cid != id);
            continue;
        };

        // Salida del hub -> cliente
        std::thread::spawn(move || {
            for chunk in rx {
                let mut w = &stream;
                if w.write_all(&chunk).is_err() {
                    break;
                }
            }
            let _ = ctrl.shutdown(Shutdown::Both);
        });

        // Entrada del cliente -> QEMU
        let inner_r = Arc::clone(&inner);
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let qemu = {
                            let g = lock_hub(&inner_r);
                            if g.closed {
                                break;
                            }
                            g.qemu.as_ref().and_then(|q| q.try_clone().ok())
                        };
                        if let Some(mut q) = qemu {
                            let _ = q.write_all(&buf[..n]);
                            let _ = q.flush();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let mut g = lock_hub(&inner_r);
            g.clients.retain(|(cid, _)| *cid != id);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_vecinos_arp_sin_duplicados_ni_fallidos() {
        let raw = r#"[
            {"dst":"192.168.50.10","dev":"p1","lladdr":"52:54:00:AA:BB:01","state":"STALE"},
            {"dst":"192.168.50.10","dev":"p1","lladdr":"52:54:00:aa:bb:01","state":"REACHABLE"},
            {"dst":"fe80::1","dev":"p1","lladdr":"52:54:00:aa:bb:02","state":"REACHABLE"},
            {"dst":"192.168.50.20","dev":"p1","lladdr":"52:54:00:aa:bb:03","state":"FAILED"},
            {"dst":"192.168.50.30","dev":"p1","state":"STALE"}
        ]"#;
        let map = parse_neighbor_ips(raw);
        assert_eq!(map.len(), 1);
        assert_eq!(
            map.get("52:54:00:aa:bb:01").map(Vec::as_slice),
            Some(&["192.168.50.10".to_string()][..])
        );
        assert!(parse_neighbor_ips("no-json").is_empty());
    }

    #[test]
    fn alpine_tiny_cloud_init_genera_seed_sin_red() {
        let dir = std::env::temp_dir().join(format!("netlab-ci-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ci = CloudInit {
            user: "alpine".into(),
            password: Some("tupassword".into()),
            ssh_key: None,
            profile: Some("alpine-tiny".into()),
        };
        let iso = build_cloud_init(&dir, &ci, "alpine-vm").unwrap();
        assert!(iso.is_file());
        let user_data = fs::read_to_string(dir.join("cloud-init/user-data")).unwrap();
        assert!(user_data.contains("users:"));
        assert!(user_data.contains("name: root"));
        assert!(user_data.contains("name: alpine"));
        assert!(user_data.contains("hashed_passwd: \"$6$"));
        assert!(user_data.contains("lock_passwd: false"));
        assert!(!user_data.contains("chpasswd:"));
        assert!(user_data.contains("ssh_pwauth: true"));
        let meta = fs::read_to_string(dir.join("cloud-init/meta-data")).unwrap();
        assert!(meta.contains("local-hostname: \"alpine-vm\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normaliza_perfil_y_exige_password_en_alpine_tiny() {
        let mut ok = CloudInit {
            user: "alpine".into(),
            password: Some("secreto".into()),
            ssh_key: None,
            profile: Some("ALPINE".into()),
        };
        normalize_cloud_init(&mut ok).unwrap();
        assert_eq!(ok.profile.as_deref(), Some("alpine-tiny"));

        let mut bad = CloudInit {
            user: "alpine".into(),
            password: None,
            ssh_key: None,
            profile: Some("alpine-tiny".into()),
        };
        assert!(normalize_cloud_init(&mut bad).is_err());

        let mut unknown = CloudInit {
            user: "netlab".into(),
            password: None,
            ssh_key: None,
            profile: Some("otro".into()),
        };
        assert!(normalize_cloud_init(&mut unknown).is_err());
    }

    #[test]
    fn valida_firma_qcow2() {
        let dir = std::env::temp_dir().join(format!("netlab-qcow-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.qcow2");
        let bad = dir.join("bad.qcow2");
        fs::write(&good, b"QFI\xfbresto").unwrap();
        fs::write(&bad, b"no-es-qcow2").unwrap();
        assert!(validate_qcow2(&good).is_ok());
        assert!(validate_qcow2(&bad).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}

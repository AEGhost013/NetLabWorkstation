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
    }));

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
        Request::AddVm { spec } => {
            let action = format!("vm-add:{}", spec.name);
            (action, s.add_vm(spec), false)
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
        };
        serde_json::to_value(config).unwrap_or(Value::Null)
    }

    /// Combina `rt.spec` con la asignación real de NICs (bridge + MAC) para
    /// que la exportación refleje el estado vigente.
    fn sync_spec(&self, rt: &VmRuntime) -> VmSpec {
        let mut spec = rt.spec.clone();
        spec.nics = rt
            .nics
            .iter()
            .enumerate()
            .map(|(i, nic)| NicSpec {
                bridge: rt
                    .spec
                    .nics
                    .get(i)
                    .map(|n| n.bridge.clone())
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
        ip(&["link", "del", name])?;
        self.user_bridges.retain(|b| b != name);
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
    fn add_vm(&mut self, spec: VmSpec) -> Result<Value> {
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
        if normalized.nics.is_empty() {
            let bridge = normalized.bridge.trim().to_string();
            if bridge.is_empty() {
                bail!("indica al menos un bridge para la VM");
            }
            normalized.nics.push(NicSpec {
                bridge,
                mac: normalized.mac.take(),
            });
        }
        if normalized.nics.len() > MAX_NICS {
            bail!("máximo {MAX_NICS} NICs por VM");
        }
        let mut used_macs = HashSet::new();
        for (i, nic) in normalized.nics.iter_mut().enumerate() {
            if !link_exists(&nic.bridge) {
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

        if let Some(ci) = normalized.cloud_init.as_mut() {
            normalize_cloud_init(ci)?;
        }

        let vm_dir = self.dir.join("vms").join(&normalized.name);
        fs::create_dir_all(&vm_dir)?;
        let disk = vm_dir.join("disk.qcow2");
        if !disk.exists() {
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
        let info = runtime.info();
        self.vms.insert(normalized.name, runtime);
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
            if bridge.is_empty() || !link_exists(&bridge) {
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
            if let Err(err) = ip(&["tuntap", "add", "dev", &nic.tap, "mode", "tap"])
                .and_then(|_| ip(&["link", "set", &nic.tap, "master", &bridge]))
                .and_then(|_| ip(&["link", "set", &nic.tap, "up"]))
            {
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

        if let Some(seed) = &rt.seed_iso {
            if rt.spec.cloud_init.is_some() && seed.exists() {
                cmd.args([
                    "-drive",
                    &format!("file={},format=raw,if=virtio,readonly=on", seed.display()),
                ]);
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
        self.stop_vm(name, true)?;
        let _ = self.vms.remove(name);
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
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        if nic >= rt.nics.len() {
            bail!("la VM {name} no tiene NIC #{nic}");
        }
        let tap = rt.nics[nic].tap.clone();
        if link_exists(&tap) {
            ip(&["link", "set", &tap, "master", bridge])?;
            ip(&["link", "set", &tap, "up"])?;
        }
        if let Some(n) = rt.spec.nics.get_mut(nic) {
            n.bridge = bridge.to_string();
        }
        if nic == 0 {
            rt.spec.bridge = bridge.to_string();
        }
        Ok(json!({ "name": name, "bridge": bridge, "nic": nic }))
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

    fn stop_all(&mut self) {
        let names: Vec<String> = self.vms.keys().cloned().collect();
        for name in names {
            let _ = self.stop_vm(&name, true);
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
            })
            .collect::<Vec<_>>();
        let mut vms: Vec<VmInfo> = self.vms.values().map(|rt| rt.info()).collect();
        vms.sort_by(|a, b| a.name.cmp(&b.name));

        let state = LabState {
            lab_id: self.lab_id.clone(),
            interfaces,
            bridges,
            vms,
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

    /// Detiene QEMU (SIGTERM o SIGKILL directo) esperando hasta 6 s y limpia
    /// los recursos de red y sockets.
    fn stop_process(&mut self, force: bool) {
        if let Some(mut child) = self.child.take() {
            let pid = child.id() as i32;
            if force {
                let _ = child.kill();
            } else {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
            }
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(120));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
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
            vnc: running && self.vnc_sock.exists(),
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

/// Construye la lista de interfaces del netns (con direcciones, estado, MAC,
/// master y contadores) marcando los taps como `kind = "tap"`.
fn collect_ifaces(vms: &HashMap<String, VmRuntime>) -> Result<Vec<Iface>> {
    let addr_raw = ip(&["-j", "addr", "show"])?;
    let link_raw = ip(&["-j", "-s", "-d", "link", "show"])?;
    let addrs: Value = serde_json::from_str(&addr_raw).context("JSON de ip addr")?;
    let links: Value = serde_json::from_str(&link_raw).context("JSON de ip link")?;

    let tap_names: Vec<&str> = vms
        .values()
        .flat_map(|v| v.nics.iter().map(|n| n.tap.as_str()))
        .collect();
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
    Ok(())
}

/// Escapa `s` como literal de cadena JSON (con comillas) para YAML/cloud-init.
fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Genera el seed ISO de cloud-init (user-data + meta-data) con `xorriso` y
/// devuelve su ruta. Requiere `xorriso` en PATH.
fn build_cloud_init(vm_dir: &Path, ci: &CloudInit, vm: &str) -> Result<PathBuf> {
    let dir = vm_dir.join("cloud-init");
    fs::create_dir_all(&dir)?;
    let mut user_data = String::new();
    user_data.push_str("#cloud-config\n");
    user_data.push_str(&format!("hostname: {}\n", json_str(vm)));
    user_data.push_str("manage_etc_hosts: true\n");
    user_data.push_str("ssh_pwauth: true\n");
    user_data.push_str("users:\n");
    user_data.push_str(&format!("  - name: {}\n", json_str(&ci.user)));
    user_data.push_str("    shell: /bin/bash\n");
    user_data.push_str("    lock_passwd: false\n");
    user_data.push_str("    sudo: ALL=(ALL) NOPASSWD:ALL\n");
    if let Some(pw) = ci.password.as_deref().filter(|s| !s.is_empty()) {
        user_data.push_str(&format!("    plain_text_passwd: {}\n", json_str(pw)));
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

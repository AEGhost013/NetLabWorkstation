//! Ciclo de vida de VMs: alta, arranque, parada, NICs, ISO y snapshots.
//!
//! Aquí viven los métodos de [`Sup`] que manipulan el mapa `self.vms`:
//! - `add_vm`: valida la especificación, normaliza NICs/MACs, crea disco y
//!   seed de cloud-init sin arrancar.
//! - `start_vm` / `stop_vm` / `del_vm`: crean/limpian taps, sockets y el
//!   proceso QEMU (el lanzamiento real y los helpers de bajo nivel están en
//!   `qemu.rs`).
//! - `attach_vm` / `vm_set_nic_bridge`: mueven el tap vivo entre bridges.
//! - `snapshot_vm`, `restore_vm`, `del_snapshot`, `list_snapshots`: por QMP con
//!   la VM encendida, o con `qemu-img` con la VM apagada.
//! - `stop_all` y `wait_vms_exit`: apagado ordenado de todas las VMs.
//!
//! Para quien empieza con Rust: `&mut self` da acceso mutable al supervisor
//! (y por tanto a `self.vms`); `Result<Value>` devuelve un JSON de respuesta o
//! un error; `?` propaga el error y `bail!` devuelve uno nuevo con mensaje.
//! Los préstamos (`borrow`) no pueden solaparse: por eso a veces se clona un
//! dato (`clone()`) antes de volver a tomar `&mut self`.

use super::netns::*;
use super::qemu::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

impl Sup {
    /// Valida y registra una VM: normaliza NICs/MACs, crea el disco qcow2 y el
    /// seed de cloud-init si procede, pero no la arranca.
    ///
    /// `reuse_disk` permite registrar una VM sobre un `disk.qcow2` existente;
    /// sin él se rechaza para no sobrescribir discos previos. Efectos laterales:
    /// crea directorios/archivos en `vms/<nombre>/`, ejecuta `qemu-img` y
    /// `xorriso` si hace falta, y registra la VM en `self.vms` y en la topología
    /// lógica (deshaciéndolo si falla un cable lógico).
    pub(super) fn add_vm(&mut self, spec: VmSpec, reuse_disk: bool) -> Result<Value> {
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
                // Si la NIC no trae MAC, `resolve_mac` deriva una determinista
                // a partir del nombre e índice; el HashSet rechaza duplicados.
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
        // Disco base: si se indicó una imagen qcow2 la validamos y copiamos
        // (plana/autocontenida); si no, creamos un disco vacío del tamaño dado.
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

        // Nombres de tap (interfaz TAP real que usará QEMU). Comprobamos que
        // ningún otra VM ya tenga asignado el mismo nombre para evitar choques.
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

        // Construimos el runtime en memoria (aún sin proceso QEMU ni hub).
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
    ///
    /// Revalida que los bridges sigan existiendo y el disco esté presente. En
    /// caso de fallo tras crear recursos (taps, hub serial) los limpia antes
    /// de devolver el error, para no dejar basura en el netns.
    pub(super) fn start_vm(&mut self, name: &str) -> Result<Value> {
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
        // Un tap es una interfaz virtual que conecta el netdev de QEMU con un
        // bridge dentro del netns del laboratorio (`ip link set ... master`).
        // El closure `cleanup_taps` se usa en todas las rutas de error.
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

        // Construimos la línea de comandos de QEMU. Cada bloque añade el
        // equivalente a un flag: máquina/CPU/memoria, disco virtio, una pareja
        // -netdev/-device por NIC, VNC, QMP, serial y consola no gráfica.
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
        // La consola serial de QEMU es un `chardev` socket que se conecta como
        // cliente a `qemu-serial.sock` (lo escucha nuestro SerialHub) y
        // reconecta cada segundo si se cae. `-display none` evita ventana.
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

        // Adjuntamos el seed ISO de cloud-init: normalmente como disco virtio
        // de solo lectura; en Alpine Tiny Cloud sin ISO de instalación, como
        // CD-ROM `cidata` (así lo espera su imagen oficial).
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

        // stdout y stderr de QEMU van al mismo `qemu.log` (descriptor clonado);
        // stdin es nulo porque QEMU no lee del supervisor.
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
                // Pequeña espera para detectar fallos inmediatos de arranque
                // (argumentos inválidos, KVM no disponible, etc.). Si QEMU ya
                // salió, devolvemos error con el final de su log.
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

    /// Para una VM (`force` salta el apagado ordenado) y libera sus recursos.
    /// No falla si la VM no está en marcha: `stop_process` es idempotente.
    pub(super) fn stop_vm(&mut self, name: &str, force: bool) -> Result<Value> {
        let rt = self
            .vms
            .get_mut(name)
            .ok_or_else(|| anyhow!("la VM {name} no existe"))?;
        rt.stop_process(force);
        Ok(json!({ "name": name, "state": "stopped" }))
    }

    /// Elimina una VM: desconecta sus cables lógicos, la para a la fuerza y la
    /// quita del mapa. Si `keep_disk` es `false`, borra también `vms/<nombre>/`
    /// (disco, logs, cloud-init, sockets).
    pub(super) fn del_vm(&mut self, name: &str, keep_disk: bool) -> Result<Value> {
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

    /// Conecta la NIC `nic` de una VM al bridge indicado.
    ///
    /// Si la VM ya es un nodo lógico, delega en `attach_vm_logical` (crea un
    /// cable lógico); si no, actualiza directamente el bridge de la NIC.
    pub(super) fn attach_vm(&mut self, name: &str, bridge: &str, nic: usize) -> Result<Value> {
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

    /// Cambia (o quita, con `None`) la ISO adjunta a una VM apagada. La ruta se
    /// canonicaliza y se valida que exista; con la VM encendida devuelve error.
    pub(super) fn set_vm_iso(&mut self, name: &str, iso: Option<String>) -> Result<Value> {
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

    /// Crea una instantánea con nombre. Con la VM encendida usa QMP/HMP
    /// (`savevm`, incluye estado de memoria/CPU); apagada usa
    /// `qemu-img snapshot -c` sobre el qcow2.
    pub(super) fn snapshot_vm(&mut self, name: &str, snapshot: &str) -> Result<Value> {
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

    /// Restaura una instantánea en caliente (`loadvm` por QMP). Requiere la VM
    /// encendida porque restaura también el estado de ejecución.
    pub(super) fn restore_vm(&mut self, name: &str, snapshot: &str) -> Result<Value> {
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

    /// Borra una instantánea: `delvm` por QMP en caliente o `qemu-img snapshot -d`
    /// en frío.
    pub(super) fn del_snapshot(&mut self, name: &str, snapshot: &str) -> Result<Value> {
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

    /// Lista las instantáneas de la VM: `info snapshots` por HMP si está
    /// encendida, o leyendo el qcow2 con `qemu-img info` si está apagada.
    pub(super) fn list_snapshots(&mut self, name: &str) -> Result<Value> {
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

    /// Guarda la asignación de bridge de una NIC de VM (y mueve el tap vivo).
    pub(super) fn vm_set_nic_bridge(
        &mut self,
        name: &str,
        nic: usize,
        bridge: Option<&str>,
    ) -> Result<()> {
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
        // Si el tap existe (VM encendida), movemos su master en el netns; con
        // `nomaster` lo sacamos del bridge. Después actualizamos la spec para
        // que el cambio persista en el próximo arranque.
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

    /// Sondea todas las VMs para detectar procesos que hayan terminado por su
    /// cuenta (apagado desde el invitado, crash) y limpia sus recursos. Si
    /// QEMU salió con error, guarda el final de `qemu.log` en `rt.error`.
    pub(super) fn refresh_vms(&mut self) {
        // Clonamos los nombres para no tener préstamos inmutables y mutables
        // de `self.vms` a la vez mientras iteramos.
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
    pub(super) fn wait_vms_exit(&mut self, names: &[String], timeout: Duration) -> bool {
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
    pub(super) fn stop_all(&mut self) {
        let names: Vec<String> = self.vms.keys().cloned().collect();
        // Fase 1: pedir apagado ordenado (ACPI) a cada VM viva a la vez, para
        // que todas tengan el mismo margen de tiempo.

        for name in &names {
            if let Some(rt) = self.vms.get(name) {
                if rt.child.is_some() {
                    let _ = rt.request_guest_powerdown();
                }
            }
        }
        // Fase 2: las que no salieron por ACPI reciben SIGTERM...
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
            // Fase 3: y si aún quedan, SIGKILL directo.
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
        // Barrido final: garantiza que no queda ningún Child vivo y limpia
        // taps/hub/sockets pendientes.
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
        // `drain()` vacía el mapa de routers netns recuperando cada valor.
        for (_, mut rt) in self.routers.drain() {
            let _ = rt.child.kill();
            let _ = rt.child.wait();
            let _ = fs::remove_file(&rt.shell_sock);
        }
    }
}

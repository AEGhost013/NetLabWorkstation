use crate::protocol::*;
use crate::settings::{self, IsoListing, Settings};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::Mutex;

pub struct LabManager {
    home: PathBuf,
    labs: Mutex<HashMap<String, LabEntry>>,
    settings: Mutex<Settings>,
}

#[derive(Debug, Clone)]
pub struct LabRuntime {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    pub supervisor_pid: u32,
}

struct LabEntry {
    name: String,
    dir: PathBuf,
    socket: PathBuf,
    child: Child,
    created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologySnapshot {
    pub name: String,
    pub saved_at: u64,
    pub lab_id: String,
    pub lab_name: String,
    pub config: LabConfig,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopologySnapshotSummary {
    pub name: String,
    pub saved_at: u64,
    pub bridges: usize,
    pub vms: usize,
}

impl LabManager {
    pub fn new(home: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(home.join("labs"))
            .with_context(|| format!("creando {}", home.display()))?;
        std::fs::create_dir_all(home.join("topology-snapshots")).ok();
        let loaded = settings::load(&home);
        Ok(Self {
            home,
            labs: Mutex::new(HashMap::new()),
            settings: Mutex::new(loaded),
        })
    }

    pub fn home_path(&self) -> &Path {
        &self.home
    }

    /* ---------------- ajustes / ISOs ---------------- */

    pub async fn settings(&self) -> Settings {
        self.settings.lock().await.clone()
    }

    pub async fn set_iso_dir(&self, raw: Option<String>) -> Result<Settings> {
        let mut guard = self.settings.lock().await;
        let new_dir = match raw {
            Some(value) if !value.trim().is_empty() => {
                let canon = settings::validate_iso_dir(&value)?;
                Some(canon.to_string_lossy().to_string())
            }
            _ => None,
        };
        let mut next = guard.clone();
        next.iso_dir = new_dir;
        settings::save(&self.home, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    pub async fn iso_listing(&self) -> IsoListing {
        let guard = self.settings.lock().await;
        settings::listing(&guard)
    }

    pub async fn remember_iso(&self, path: &str) {
        let mut guard = self.settings.lock().await;
        let mut next = guard.clone();
        settings::remember_iso(&mut next, path);
        if settings::save(&self.home, &next).is_ok() {
            *guard = next;
        }
    }

    /* ---------------- laboratorios ---------------- */

    pub async fn list(&self) -> Vec<LabSummary> {
        let mut labs = self.labs.lock().await;
        let mut out: Vec<LabSummary> = labs
            .iter_mut()
            .map(|(id, entry)| LabSummary {
                id: id.clone(),
                name: entry.name.clone(),
                alive: entry.child.try_wait().ok().flatten().is_none(),
                created_at: entry.created_at,
            })
            .collect();
        out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        out
    }

    pub async fn lab_name(&self, lab_id: &str) -> Option<String> {
        self.labs.lock().await.get(lab_id).map(|e| e.name.clone())
    }

    pub async fn create(&self, name: &str) -> Result<LabSummary> {
        let name = name.trim();
        if name.is_empty() || name.len() > 48 {
            bail!("el nombre del laboratorio debe tener entre 1 y 48 caracteres");
        }
        if name.chars().any(|c| c.is_control()) {
            bail!("nombre de laboratorio inválido");
        }
        let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let dir = self.home.join("labs").join(&id);
        std::fs::create_dir_all(dir.join("vms"))?;
        let socket = dir.join("control.sock");
        let log_path = dir.join("supervisor.log");
        let log = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&log_path)?;

        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        let mut cmd = Command::new("unshare");
        cmd.args(["-Urnm", "--fork", "--kill-child"])
            .arg(&exe)
            .args(["supervisor", "--lab", &id, "--socket"])
            .arg(&socket)
            .arg("--dir")
            .arg(&dir)
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));

        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                // Si el backend muere, el supervisor (y con él QEMU) muere.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .with_context(|| "no se pudo ejecutar `unshare` (¿está instalado?)")?;

        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match rpc(&socket, &Request::Ping, Duration::from_millis(800)).await {
                Ok(_) => break,
                Err(err) => {
                    if let Some(status) = child.try_wait()? {
                        let tail = read_tail(&log_path, 2000);
                        bail!("el supervisor terminó al arrancar ({status}): {tail}");
                    }
                    if Instant::now() > deadline {
                        let _ = child.kill();
                        let tail = read_tail(&log_path, 2000);
                        bail!("el supervisor no respondió: {err}. Log: {tail}");
                    }
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
            }
        }

        let summary = LabSummary {
            id: id.clone(),
            name: name.to_string(),
            alive: true,
            created_at: now_secs(),
        };
        self.labs.lock().await.insert(
            id.clone(),
            LabEntry {
                name: name.to_string(),
                dir,
                socket,
                child,
                created_at: summary.created_at,
            },
        );
        Ok(summary)
    }

    pub async fn request(
        &self,
        lab_id: &str,
        request: Request,
        timeout: Duration,
    ) -> Result<serde_json::Value> {
        let socket = {
            let mut labs = self.labs.lock().await;
            let entry: &mut LabEntry = labs
                .get_mut(lab_id)
                .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
            if entry.child.try_wait().ok().flatten().is_some() {
                bail!("el supervisor del laboratorio no está en ejecución");
            }
            entry.socket.clone()
        };
        rpc(&socket, &request, timeout).await
    }

    pub async fn state(&self, lab_id: &str) -> Result<LabState> {
        let value = self
            .request(lab_id, Request::State, Duration::from_secs(10))
            .await?;
        Ok(serde_json::from_value(value).context("estado del laboratorio inválido")?)
    }

    pub async fn delete(&self, lab_id: &str) -> Result<()> {
        let entry = self.labs.lock().await.remove(lab_id);
        let Some(mut entry) = entry else {
            bail!("laboratorio no encontrado");
        };
        let _ = rpc(
            &entry.socket,
            &Request::Shutdown,
            Duration::from_secs(4),
        )
        .await;
        if entry.child.try_wait().ok().flatten().is_none() {
            let _ = entry.child.kill();
        }
        let _ = entry.child.wait();
        // Limpia el posible uplink del lab (mejor esfuerzo; requiere sudo configurado).
        self.cleanup_uplink(lab_id).await;
        let _ = std::fs::remove_dir_all(&entry.dir);
        let _ = entry;
        Ok(())
    }

    pub async fn lab_dir(&self, lab_id: &str) -> Result<PathBuf> {
        let labs = self.labs.lock().await;
        labs.get(lab_id)
            .map(|e| e.dir.clone())
            .ok_or_else(|| anyhow!("laboratorio no encontrado"))
    }

    /// Datos de ejecución del laboratorio para integraciones/plugins.
    pub async fn lab_runtime(&self, lab_id: &str) -> Result<LabRuntime> {
        let (name, dir) = {
            let mut labs = self.labs.lock().await;
            let entry: &mut LabEntry = labs
                .get_mut(lab_id)
                .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
            if entry.child.try_wait().ok().flatten().is_some() {
                bail!("el supervisor del laboratorio no está en ejecución");
            }
            (entry.name.clone(), entry.dir.clone())
        };
        let pid_text = std::fs::read_to_string(dir.join("supervisor.pid"))
            .with_context(|| "leyendo supervisor.pid del laboratorio")?;
        let supervisor_pid: u32 = pid_text
            .trim()
            .parse()
            .map_err(|_| anyhow!("supervisor.pid inválido en el laboratorio"))?;
        Ok(LabRuntime {
            id: lab_id.to_string(),
            name,
            dir,
            supervisor_pid,
        })
    }

    pub async fn serial_tail(&self, lab_id: &str, vm: &str, max: usize) -> Result<String> {
        if !safe_component(vm) {
            bail!("nombre de VM inválido");
        }
        let dir = self.lab_dir(lab_id).await?;
        let path = dir.join("vms").join(vm).join("serial.log");
        read_tail_result(&path, max)
    }

    /* ---------------- export / import ---------------- */

    pub async fn export_lab(&self, lab_id: &str) -> Result<serde_json::Value> {
        let name = self
            .lab_name(lab_id)
            .await
            .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
        let config = self
            .request(lab_id, Request::Config, Duration::from_secs(10))
            .await?;
        Ok(serde_json::json!({
            "format": "netlab-lab",
            "version": 1,
            "exported_at": now_secs(),
            "name": name,
            "config": config,
        }))
    }

    /// Crea un laboratorio nuevo reproduciendo una topología exportada.
    /// Devuelve el resumen y avisos de elementos que no se pudieron recrear.
    pub async fn create_from_config(
        &self,
        name: &str,
        config: &LabConfig,
    ) -> Result<(LabSummary, Vec<String>)> {
        let summary = self.create(name).await?;
        let mut warnings: Vec<String> = Vec::new();
        let action_timeout = Duration::from_secs(20);
        let replay: Result<()> = async {
            for bridge in &config.bridges {
                if bridge == "lab0" {
                    continue;
                }
                self.request(
                    &summary.id,
                    Request::AddBridge {
                        name: bridge.clone(),
                    },
                    action_timeout,
                )
                .await
                .with_context(|| format!("creando bridge {bridge}"))?;
            }
            for veth in &config.veths {
                self.request(
                    &summary.id,
                    Request::AddVeth {
                        name: veth.name.clone(),
                        peer: veth.peer.clone(),
                    },
                    action_timeout,
                )
                .await
                .with_context(|| format!("creando veth {}<->{}", veth.name, veth.peer))?;
            }
            for vlan in &config.vlans {
                self.request(
                    &summary.id,
                    Request::AddVlan {
                        parent: vlan.parent.clone(),
                        id: vlan.id,
                        name: vlan.name.clone(),
                    },
                    action_timeout,
                )
                .await
                .with_context(|| format!("creando VLAN {}.{}", vlan.parent, vlan.id))?;
            }
            Ok(())
        }
        .await;

        if let Err(err) = replay {
            let _ = self.delete(&summary.id).await;
            return Err(err);
        }

        for vm in &config.vms {
            let mut spec = vm.clone();
            if let Some(iso) = spec.iso.clone() {
                if !Path::new(&iso).is_file() {
                    warnings.push(format!(
                        "VM {}: la ISO {iso} no existe; se creó sin ISO",
                        spec.name
                    ));
                    spec.iso = None;
                }
            }
            if let Err(err) = self
                .request(&summary.id, Request::AddVm { spec: spec.clone() }, action_timeout)
                .await
            {
                warnings.push(format!("VM {}: {err}", spec.name));
            }
        }
        Ok((summary, warnings))
    }

    /* ---------------- instantáneas de topología ---------------- */

    fn topology_dir(&self, lab_id: &str) -> PathBuf {
        self.home.join("topology-snapshots").join(lab_id)
    }

    pub async fn save_topology(
        &self,
        lab_id: &str,
        name: &str,
    ) -> Result<TopologySnapshotSummary> {
        validate_snapshot_name(name)?;
        let lab_name = self
            .lab_name(lab_id)
            .await
            .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
        let value = self
            .request(lab_id, Request::Config, Duration::from_secs(10))
            .await?;
        let config: LabConfig =
            serde_json::from_value(value).context("configuración del laboratorio inválida")?;
        let snap = TopologySnapshot {
            name: name.to_string(),
            saved_at: now_secs(),
            lab_id: lab_id.to_string(),
            lab_name,
            config,
        };
        let dir = self.topology_dir(lab_id);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec_pretty(&snap)?)
            .with_context(|| format!("escribiendo {}", path.display()))?;
        Ok(summary_of(&snap))
    }

    pub async fn list_topology(&self, lab_id: &str) -> Vec<TopologySnapshotSummary> {
        let dir = self.topology_dir(lab_id);
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return out;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(snap) = serde_json::from_slice::<TopologySnapshot>(&bytes) {
                    out.push(summary_of(&snap));
                }
            }
        }
        out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        out
    }

    pub async fn restore_topology(
        &self,
        lab_id: &str,
        name: &str,
    ) -> Result<(LabSummary, Vec<String>)> {
        validate_snapshot_name(name)?;
        let path = self.topology_dir(lab_id).join(format!("{name}.json"));
        let bytes = std::fs::read(&path)
            .with_context(|| format!("no existe la instantánea {name}"))?;
        let snap: TopologySnapshot =
            serde_json::from_slice(&bytes).context("instantánea de topología inválida")?;
        let new_name = format!("{} (restaurado)", snap.lab_name);
        self.create_from_config(&new_name, &snap.config).await
    }

    /* ---------------- uplink autorizado ---------------- */

    pub async fn uplink(
        &self,
        lab_id: &str,
        nat: bool,
        host_if: Option<String>,
    ) -> Result<String> {
        let dir = self.lab_dir(lab_id).await?;
        let pid: u32 = std::fs::read_to_string(dir.join("supervisor.pid"))
            .context("el supervisor del laboratorio no está listo")?
            .trim()
            .parse()
            .context("PID del supervisor inválido")?;
        let host_if = host_if
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "nluplink0".to_string());
        if host_if.len() > 15
            || !host_if
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || host_if.starts_with('-')
        {
            bail!("nombre de interfaz host inválido");
        }
        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        let mut args: Vec<String> = vec![
            "-n".into(),
            exe.to_string_lossy().to_string(),
            "uplink-helper".into(),
            "--lab-pid".into(),
            pid.to_string(),
            "--lab-id".into(),
            lab_id.to_string(),
            "--host-if".into(),
            host_if,
        ];
        if nat {
            args.push("--nat".into());
        }
        let out = tokio::task::spawn_blocking(move || Command::new("sudo").args(&args).output())
            .await
            .context("ejecutando el helper de uplink")?
            .context("no se pudo ejecutar sudo para el helper de uplink")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            bail!(format!(
                "uplink no autorizado o falló: {detail}. Instala el helper con sudo ./install.sh (regla sudoers) o ejecuta el helper como root."
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    async fn cleanup_uplink(&self, lab_id: &str) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = exe.to_string_lossy().to_string();
        let lab = lab_id.to_string();
        let _ = tokio::task::spawn_blocking(move || {
            Command::new("sudo")
                .args([
                    "-n",
                    &exe,
                    "uplink-helper",
                    "--cleanup",
                    "--lab-id",
                    &lab,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        })
        .await;
    }

    pub async fn shutdown_all(&self) {
        let mut labs = self.labs.lock().await;
        for (_, entry) in labs.iter_mut() {
            let _ = rpc(
                &entry.socket,
                &Request::Shutdown,
                Duration::from_secs(2),
            )
            .await;
            if entry.child.try_wait().ok().flatten().is_none() {
                let _ = entry.child.kill();
            }
            let _ = entry.child.wait();
        }
        labs.clear();
    }
}

impl Drop for LabManager {
    fn drop(&mut self) {
        let labs = self.labs.get_mut();
        for (_, entry) in labs.iter_mut() {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
        }
    }
}

fn summary_of(snap: &TopologySnapshot) -> TopologySnapshotSummary {
    TopologySnapshotSummary {
        name: snap.name.clone(),
        saved_at: snap.saved_at,
        bridges: snap.config.bridges.len() + 1,
        vms: snap.config.vms.len(),
    }
}

fn validate_snapshot_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 32 {
        bail!("el nombre de la instantánea debe tener entre 1 y 32 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("nombre de instantánea inválido (letras, números, - o _)");
    }
    Ok(())
}

async fn rpc(
    socket: &Path,
    request: &Request,
    timeout: Duration,
) -> Result<serde_json::Value> {
    let socket = socket.to_path_buf();
    let request = request.clone();
    let fut = async move {
        let stream = UnixStream::connect(&socket)
            .await
            .with_context(|| format!("conectando a {}", socket.display()))?;
        let mut stream = stream;
        let mut payload = serde_json::to_vec(&request)?;
        payload.push(b'\n');
        stream.write_all(&payload).await?;
        stream.flush().await?;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        if line.trim().is_empty() {
            bail!("el supervisor cerró la conexión sin responder");
        }
        let response: RpcResponse = serde_json::from_str(line.trim()).context("respuesta inválida del supervisor")?;
        if !response.ok {
            bail!(response.error.unwrap_or_else(|| "error desconocido".into()));
        }
        Ok(response.data.unwrap_or(serde_json::Value::Null))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow!("tiempo de espera agotado hablando con el supervisor"))?
}

fn read_tail(path: &Path, max: usize) -> String {
    read_tail_result(path, max).unwrap_or_default()
}

fn read_tail_result(path: &Path, max: usize) -> Result<String> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("abriendo {}", path.display()))?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && !value.contains('/')
        && !value.contains("..")
        && value != "."
        && value != ".."
}

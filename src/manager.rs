//! Ciclo de vida de los laboratorios: creación, RPC al supervisor, ajustes,
//! exportación/importación, instantáneas de topología y uplink autorizado.
//!
//! Cada laboratorio es un proceso supervisor lanzado con `unshare -Urnm` que
//! vive en su propio user+net namespace. El backend no toca la red del host:
//! solo habla con el supervisor por un socket Unix (`control.sock`) usando
//! JSON por línea, y para el uplink invoca el helper privilegiado vía sudo.
//!
//! Los laboratorios se autoguardan en `<home>/labs/<id>/lab.json` tras cada
//! cambio de topología; al arrancar el backend se restauran automáticamente
//! (red y VMs, con los discos existentes y las VMs detenidas).

use crate::protocol::*;
use crate::resources::ResourceLibrary;
use crate::settings::{self, IsoListing, Settings};
use crate::validate::{valid_id, valid_vm_name, validate_lab_name, validate_snapshot_name};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::Mutex;

/// Estado del backend: laboratorios activos y preferencias del usuario.
pub struct LabManager {
    home: PathBuf,
    labs: Mutex<HashMap<String, LabEntry>>,
    settings: Mutex<Settings>,
    persist: Mutex<()>,
    resources: ResourceLibrary,
}

/// Archivo de autoguardado dentro del directorio de cada laboratorio.
const LAB_RECORD_FILE: &str = "lab.json";
/// Versión del formato de `lab.json` que entiende este backend.
const LAB_RECORD_VERSION: u32 = 2;

/// Datos de ejecución de un laboratorio que necesitan los plugins.
#[derive(Debug, Clone)]
pub struct LabRuntime {
    pub id: String,
    pub name: String,
    pub dir: PathBuf,
    pub supervisor_pid: u32,
}

/// Laboratorio activo: metadatos, socket RPC y proceso supervisor.
struct LabEntry {
    name: String,
    lab_type: LabType,
    dir: PathBuf,
    socket: PathBuf,
    child: Child,
    created_at: u64,
}

fn default_record_version() -> u32 {
    LAB_RECORD_VERSION
}

/// Representación persistida de un laboratorio (`lab.json`). Guarda solo la
/// topología lógica y metadatos; los discos qcow2 y snapshots viven aparte.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LabRecord {
    #[serde(default = "default_record_version")]
    version: u32,
    id: String,
    name: String,
    #[serde(default)]
    lab_type: LabType,
    #[serde(default)]
    created_at: u64,
    #[serde(default)]
    saved_at: u64,
    #[serde(default)]
    config: LabConfig,
}

/// Instantánea persistida de la topología lógica de un laboratorio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologySnapshot {
    pub name: String,
    pub saved_at: u64,
    pub lab_id: String,
    pub lab_name: String,
    #[serde(default)]
    pub lab_type: LabType,
    pub config: LabConfig,
}

/// Resumen de una instantánea para listarla en la UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologySnapshotSummary {
    pub name: String,
    pub saved_at: u64,
    pub bridges: usize,
    pub vms: usize,
}

impl LabManager {
    /// Prepara el directorio de estado (labs e instantáneas) y carga los ajustes.
    pub fn new(home: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(home.join("labs"))
            .with_context(|| format!("creando {}", home.display()))?;
        std::fs::create_dir_all(home.join("topology-snapshots")).ok();
        let resources = ResourceLibrary::new(&home)?;
        let mut loaded = settings::load(&home);
        let library_isos = resources
            .isos_dir()
            .canonicalize()
            .unwrap_or_else(|_| resources.isos_dir());
        if loaded.iso_dir.is_none() {
            loaded.iso_dir = Some(library_isos.to_string_lossy().to_string());
            let _ = settings::save(&home, &loaded);
        }
        Ok(Self {
            home,
            labs: Mutex::new(HashMap::new()),
            settings: Mutex::new(loaded),
            persist: Mutex::new(()),
            resources,
        })
    }

    /// Directorio de estado (`<home>`), usado por plugins y ajustes.
    pub fn home_path(&self) -> &Path {
        &self.home
    }

    /// Biblioteca local de recursos (`<home>/recursos`) para el explorador.
    pub fn resources(&self) -> ResourceLibrary {
        self.resources.clone()
    }

    /* ---------------- ajustes / ISOs ---------------- */

    /// Copia actual de los ajustes persistentes.
    pub async fn settings(&self) -> Settings {
        self.settings.lock().await.clone()
    }

    /// Actualiza de forma atómica los ajustes indicados y los persiste.
    ///
    /// `iso_dir`: `None` deja el valor actual; `Some(None)` lo limpia y
    /// `Some(Some(ruta))` lo valida y lo sustituye. `theme` y `accent` solo se
    /// validan y cambian si se pasan; el acento vacío restablece el del tema.
    pub async fn update_settings(
        &self,
        iso_dir: Option<Option<String>>,
        theme: Option<String>,
        accent: Option<String>,
    ) -> Result<Settings> {
        let new_dir = match iso_dir {
            Some(Some(value)) if !value.trim().is_empty() => {
                let canon = settings::validate_iso_dir(&value)?;
                Some(Some(canon.to_string_lossy().to_string()))
            }
            Some(_) => Some(None),
            None => None,
        };
        let new_theme = theme.as_deref().map(settings::validate_theme).transpose()?;
        let new_accent = accent
            .as_deref()
            .map(settings::validate_accent)
            .transpose()?;
        let mut guard = self.settings.lock().await;
        let mut next = guard.clone();
        next.cable_colors = settings::load(&self.home).cable_colors;
        if let Some(dir) = new_dir {
            next.iso_dir = dir;
        }
        if let Some(theme) = new_theme {
            next.theme = theme;
        }
        if let Some(accent) = new_accent {
            next.accent = accent;
        }
        settings::save(&self.home, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Cambia (o limpia, con `None`/vacío) el directorio de ISOs y lo persiste.
    pub async fn set_iso_dir(&self, raw: Option<String>) -> Result<Settings> {
        self.update_settings(Some(raw), None, None).await
    }

    /// Listado de ISOs del directorio configurado, las recientes y los
    /// recursos de la biblioteca (`isos/` y `discos/`) para los desplegables.
    pub async fn iso_listing(&self) -> IsoListing {
        let guard = self.settings.lock().await;
        let mut listing = settings::listing(&guard);
        let library_isos = self.resources.isos_dir();
        for entry in settings::scan_dir(&library_isos) {
            if !listing.isos.iter().any(|e| e.path == entry.path) {
                listing.isos.push(entry);
            }
        }
        let library_discos = library_isos.with_file_name("discos");
        for entry in settings::scan_images_dir(&library_discos) {
            if !listing.images.iter().any(|e| e.path == entry.path) {
                listing.images.push(entry);
            }
        }
        listing.isos.sort_by_key(|e| e.name.to_lowercase());
        listing.images.sort_by_key(|e| e.name.to_lowercase());
        listing
    }

    /// Devuelve el directorio de ISOs configurado; si no hay ninguno, crea
    /// `<home>/isos` y lo persiste como ajuste. Lo usan las subidas desde la
    /// UI, que corren con el usuario del servicio y no pueden leer el home del
    /// usuario si este no le da permiso de travesía.
    pub async fn ensure_iso_dir(&self) -> Result<PathBuf> {
        {
            let guard = self.settings.lock().await;
            if let Some(dir) = guard.iso_dir.as_deref() {
                return settings::validate_iso_dir(dir);
            }
        }
        let dir = self.resources.isos_dir();
        std::fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;
        let canon = dir
            .canonicalize()
            .with_context(|| format!("resolviendo {}", dir.display()))?;
        self.set_iso_dir(Some(canon.to_string_lossy().to_string()))
            .await?;
        Ok(canon)
    }

    /// Añade una ISO al principio de las recientes y guarda los ajustes.
    pub async fn remember_iso(&self, path: &str) {
        let mut guard = self.settings.lock().await;
        let mut next = guard.clone();
        settings::remember_iso(&mut next, path);
        next.cable_colors = settings::load(&self.home).cable_colors;
        if settings::save(&self.home, &next).is_ok() {
            *guard = next;
        }
    }

    /* ---------------- laboratorios ---------------- */

    /// Lista los laboratorios ordenados por fecha de creación.
    pub async fn list(&self) -> Vec<LabSummary> {
        let mut labs = self.labs.lock().await;
        let mut out: Vec<LabSummary> = labs
            .iter_mut()
            .map(|(id, entry)| LabSummary {
                id: id.clone(),
                name: entry.name.clone(),
                lab_type: entry.lab_type,
                alive: entry.child.try_wait().ok().flatten().is_none(),
                created_at: entry.created_at,
            })
            .collect();
        out.sort_by_key(|a| a.created_at);
        out
    }

    /// Nombre del laboratorio, si existe.
    pub async fn lab_name(&self, lab_id: &str) -> Option<String> {
        self.labs.lock().await.get(lab_id).map(|e| e.name.clone())
    }

    /// Tipo del laboratorio guardado en memoria, si existe.
    pub async fn lab_type(&self, lab_id: &str) -> Option<LabType> {
        self.labs.lock().await.get(lab_id).map(|e| e.lab_type)
    }

    /// Crea un laboratorio nuevo: valida el nombre, prepara su directorio y
    /// arranca un supervisor dentro de `unshare -Urnm`, esperando a que
    /// responda al `Ping` inicial.
    /// Crea un laboratorio del tipo indicado (por defecto `high_level`).
    pub async fn create_with_type(&self, name: &str, lab_type: LabType) -> Result<LabSummary> {
        validate_lab_name(name)?;
        let name = name.trim();
        let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let dir = self.home.join("labs").join(&id);
        std::fs::create_dir_all(dir.join("vms"))?;
        let socket = dir.join("control.sock");
        let log_path = dir.join("supervisor.log");
        let child = match spawn_supervisor(&id, &dir, &socket, &log_path).await {
            Ok(child) => child,
            Err(err) => {
                // No dejes una carpeta de laboratorio vacía si no llegó a arrancar.
                let _ = std::fs::remove_dir_all(&dir);
                return Err(err);
            }
        };

        let summary = LabSummary {
            id: id.clone(),
            name: name.to_string(),
            lab_type,
            alive: true,
            created_at: now_secs(),
        };
        self.labs.lock().await.insert(
            id.clone(),
            LabEntry {
                name: name.to_string(),
                lab_type,
                dir,
                socket,
                child,
                created_at: summary.created_at,
            },
        );
        self.autosave_lab(&id).await;
        Ok(summary)
    }

    /// Envía una petición RPC al supervisor del laboratorio y espera su respuesta.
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
        let result = rpc(&socket, &request, timeout).await;
        if result.is_ok() && changes_topology(&request) {
            self.autosave_lab(lab_id).await;
        }
        result
    }

    /// Estado completo del laboratorio (interfaces, bridges, VMs, auditoría).
    pub async fn state(&self, lab_id: &str) -> Result<LabState> {
        let value = self
            .request(lab_id, Request::State, Duration::from_secs(10))
            .await?;
        let mut state: LabState =
            serde_json::from_value(value).context("estado del laboratorio inválido")?;
        if let Some(lab_type) = self.lab_type(lab_id).await {
            state.lab_type = lab_type;
        }
        Ok(state)
    }

    /// Apaga el supervisor, limpia el uplink si lo hubiera y borra el
    /// directorio del laboratorio (incluidos discos y salidas de plugins).
    pub async fn delete(&self, lab_id: &str) -> Result<()> {
        let entry = self.labs.lock().await.remove(lab_id);
        let Some(mut entry) = entry else {
            bail!("laboratorio no encontrado");
        };
        let _ = rpc(&entry.socket, &Request::Shutdown, Duration::from_secs(4)).await;
        if entry.child.try_wait().ok().flatten().is_none() {
            let _ = entry.child.kill();
        }
        let _ = entry.child.wait();
        // Limpia el posible uplink del lab (mejor esfuerzo; requiere sudo configurado).
        self.cleanup_uplink(lab_id).await;
        let _ = std::fs::remove_dir_all(&entry.dir);
        Ok(())
    }

    /// Directorio de estado del laboratorio, si está activo.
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

    /// Últimos `max` bytes del log serial de una VM.
    pub async fn serial_tail(&self, lab_id: &str, vm: &str, max: usize) -> Result<String> {
        if !valid_vm_name(vm) {
            bail!("nombre de VM inválido");
        }
        let dir = self.lab_dir(lab_id).await?;
        let path = dir.join("vms").join(vm).join("serial.log");
        read_tail_result(&path, max)
    }

    /// Envía bytes tal cual a la consola serial de una VM en ejecución y
    /// devuelve cuántos bytes se escribieron en el socket `term.sock`.
    ///
    /// La entrada no se registra en la auditoría del laboratorio (igual que la
    /// escritura desde la terminal interactiva). Límite: 8192 bytes.
    pub async fn serial_send(&self, lab_id: &str, vm: &str, data: &str) -> Result<usize> {
        if !valid_vm_name(vm) {
            bail!("nombre de VM inválido");
        }
        if data.is_empty() {
            bail!("la entrada serial está vacía");
        }
        if data.len() > 8_192 {
            bail!("entrada serial demasiado larga (máximo 8192 bytes)");
        }
        let dir = self.lab_dir(lab_id).await?;
        let sock = dir.join("vms").join(vm).join("term.sock");
        let mut stream = tokio::time::timeout(Duration::from_secs(2), UnixStream::connect(&sock))
            .await
            .map_err(|_| anyhow!("tiempo agotado conectando a la consola serial de «{vm}»"))?
            .with_context(|| format!("la consola serial de «{vm}» no está disponible"))?;
        tokio::time::timeout(Duration::from_secs(2), stream.write_all(data.as_bytes()))
            .await
            .map_err(|_| anyhow!("tiempo agotado escribiendo en la consola serial de «{vm}»"))?
            .context("escribiendo en la consola serial")?;
        let _ = stream.flush().await;
        let _ = stream.shutdown().await;
        Ok(data.len())
    }

    /* ---------------- export / import ---------------- */

    /// Exporta la topología lógica del laboratorio como JSON autodescriptivo.
    pub async fn export_lab(&self, lab_id: &str) -> Result<serde_json::Value> {
        let name = self
            .lab_name(lab_id)
            .await
            .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
        let lab_type = self.lab_type(lab_id).await.unwrap_or_default();
        let config = self
            .request(lab_id, Request::Config, Duration::from_secs(10))
            .await?;
        Ok(serde_json::json!({
            "format": "netlab-lab",
            "version": 2,
            "exported_at": now_secs(),
            "name": name,
            "lab_type": lab_type.key(),
            "config": config,
        }))
    }

    /// Crea un laboratorio nuevo reproduciendo una topología exportada.
    /// Devuelve el resumen y avisos de elementos que no se pudieron recrear.
    /// Crea un laboratorio del tipo indicado reproduciendo una topología exportada.
    pub async fn create_from_config_with_type(
        &self,
        name: &str,
        config: &LabConfig,
        lab_type: LabType,
    ) -> Result<(LabSummary, Vec<String>)> {
        let summary = self.create_with_type(name, lab_type).await?;
        let Some(socket) = self
            .labs
            .lock()
            .await
            .get(&summary.id)
            .map(|entry| entry.socket.clone())
        else {
            bail!("laboratorio no encontrado");
        };
        match apply_config_to_socket(&socket, config).await {
            Ok(warnings) => {
                self.autosave_lab(&summary.id).await;
                Ok((summary, warnings))
            }
            Err(err) => {
                let _ = self.delete(&summary.id).await;
                Err(err)
            }
        }
    }

    /* ---------------- autoguardado y restauración ---------------- */

    /// Escribe `lab.json` tras un cambio de topología; los fallos solo se
    /// registran en el log para no romper la operación solicitada.
    async fn autosave_lab(&self, lab_id: &str) {
        if let Err(err) = self.try_autosave_lab(lab_id).await {
            tracing::warn!("no se pudo autoguardar el laboratorio {lab_id}: {err:#}");
        }
    }

    async fn try_autosave_lab(&self, lab_id: &str) -> Result<()> {
        let _guard = self.persist.lock().await;
        let (name, lab_type, dir, created_at, socket) = {
            let mut labs = self.labs.lock().await;
            let entry = labs
                .get_mut(lab_id)
                .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
            if entry.child.try_wait().ok().flatten().is_some() {
                bail!("el supervisor del laboratorio no está en ejecución");
            }
            (
                entry.name.clone(),
                entry.lab_type,
                entry.dir.clone(),
                entry.created_at,
                entry.socket.clone(),
            )
        };
        // RPC directo (no `self.request`) para no crear recursión async.
        let value = rpc(&socket, &Request::Config, Duration::from_secs(10)).await?;
        let config: LabConfig =
            serde_json::from_value(value).context("configuración del laboratorio inválida")?;
        let record = LabRecord {
            version: LAB_RECORD_VERSION,
            id: lab_id.to_string(),
            name,
            lab_type,
            created_at,
            saved_at: now_secs(),
            config,
        };
        write_lab_record(&dir, &record)
    }

    /// Restaura los laboratorios guardados en `<home>/labs/*/lab.json`.
    ///
    /// Se llama una vez al arrancar el backend. Cada laboratorio recupera su
    /// mismo id, nombre, topología L2 y VMs (con los discos qcow2 existentes),
    /// pero las VMs se restauran detenidas. Un laboratorio que falle no impide
    /// restaurar los demás ni borra su `lab.json` para reintentar más adelante.
    pub async fn restore_saved(&self) {
        let labs_dir = self.home.join("labs");
        let Ok(entries) = std::fs::read_dir(&labs_dir) else {
            return;
        };
        let mut pending: Vec<(PathBuf, LabRecord)> = Vec::new();
        for dir in entries.flatten().map(|e| e.path()) {
            if !dir.is_dir() {
                continue;
            }
            let path = dir.join(LAB_RECORD_FILE);
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            match serde_json::from_slice::<LabRecord>(&bytes) {
                Ok(record) => pending.push((dir, record)),
                Err(err) => tracing::warn!("lab.json inválido en {}: {err}", dir.display()),
            }
        }
        pending.sort_by(|(_, a), (_, b)| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut restored = 0usize;
        for (dir, record) in pending {
            match self.restore_one(&dir, &record).await {
                Ok(warnings) => {
                    restored += 1;
                    for warning in warnings {
                        tracing::warn!("laboratorio {}: {warning}", record.id);
                    }
                }
                Err(err) => {
                    tracing::warn!("no se pudo restaurar el laboratorio {}: {err:#}", record.id);
                }
            }
        }
        if restored > 0 {
            tracing::info!("{restored} laboratorio(s) restaurado(s) desde disco");
        }
    }

    async fn restore_one(&self, dir: &Path, record: &LabRecord) -> Result<Vec<String>> {
        if record.version > LAB_RECORD_VERSION {
            bail!(
                "lab.json con versión {} no soportada (máx. {LAB_RECORD_VERSION})",
                record.version
            );
        }
        if !valid_id(&record.id) {
            bail!("id de laboratorio inválido en lab.json");
        }
        let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if dir_name != record.id {
            bail!("el id de lab.json no coincide con la carpeta {dir_name}");
        }
        let name = record.name.trim();
        if name.is_empty() || name.len() > 48 || name.chars().any(|c| c.is_control()) {
            bail!("nombre de laboratorio inválido en lab.json");
        }
        if self.labs.lock().await.contains_key(&record.id) {
            bail!("el laboratorio ya está cargado");
        }
        // Limpia un posible uplink huérfano de una ejecución anterior antes de
        // arrancar el supervisor nuevo (el uplink debe reautorizarse).
        self.cleanup_uplink(&record.id).await;
        let socket = dir.join("control.sock");
        let log_path = dir.join("supervisor.log");
        let child = spawn_supervisor(&record.id, dir, &socket, &log_path).await?;
        self.labs.lock().await.insert(
            record.id.clone(),
            LabEntry {
                name: name.to_string(),
                lab_type: record.lab_type,
                dir: dir.to_path_buf(),
                socket: socket.clone(),
                child,
                created_at: record.created_at,
            },
        );

        // Se reproduce con RPC directo (no `self.request`) para no reescribir
        // `lab.json` a medias si la restauración falla.
        match apply_config_to_socket(&socket, &record.config).await {
            Ok(warnings) => {
                if !warnings.is_empty() {
                    let detail = warnings.join("; ");
                    let _ = rpc(
                        &socket,
                        &Request::Record {
                            action: "restaurar".into(),
                            ok: false,
                            detail,
                        },
                        Duration::from_secs(3),
                    )
                    .await;
                }
                Ok(warnings)
            }
            Err(err) => {
                let entry = self.labs.lock().await.remove(&record.id);
                if let Some(mut entry) = entry {
                    let _ = rpc(&entry.socket, &Request::Shutdown, Duration::from_secs(2)).await;
                    if entry.child.try_wait().ok().flatten().is_none() {
                        let _ = entry.child.kill();
                    }
                    let _ = entry.child.wait();
                }
                Err(err)
            }
        }
    }

    /* ---------------- instantáneas de topología ---------------- */

    fn topology_dir(&self, lab_id: &str) -> PathBuf {
        self.home.join("topology-snapshots").join(lab_id)
    }

    pub async fn save_topology(&self, lab_id: &str, name: &str) -> Result<TopologySnapshotSummary> {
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
        let lab_type = self.lab_type(lab_id).await.unwrap_or_default();
        let snap = TopologySnapshot {
            name: name.to_string(),
            saved_at: now_secs(),
            lab_id: lab_id.to_string(),
            lab_name,
            lab_type,
            config,
        };
        let dir = self.topology_dir(lab_id);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec_pretty(&snap)?)
            .with_context(|| format!("escribiendo {}", path.display()))?;
        Ok(summary_of(&snap))
    }

    /// Lista las instantáneas de topología guardadas para un laboratorio,
    /// de la más reciente a la más antigua.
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
        out.sort_by_key(|snap| std::cmp::Reverse(snap.saved_at));
        out
    }

    /// Crea un laboratorio nuevo a partir de una instantánea de topología.
    pub async fn restore_topology(
        &self,
        lab_id: &str,
        name: &str,
    ) -> Result<(LabSummary, Vec<String>)> {
        validate_snapshot_name(name)?;
        let path = self.topology_dir(lab_id).join(format!("{name}.json"));
        let bytes =
            std::fs::read(&path).with_context(|| format!("no existe la instantánea {name}"))?;
        let snap: TopologySnapshot =
            serde_json::from_slice(&bytes).context("instantánea de topología inválida")?;
        let new_name = format!("{} (restaurado)", snap.lab_name);
        self.create_from_config_with_type(&new_name, &snap.config, snap.lab_type)
            .await
    }

    /* ---------------- uplink autorizado ---------------- */

    /// Autoriza o actualiza el uplink ejecutando el helper root vía `sudo -n`.
    ///
    /// Si ya existía un uplink para el laboratorio se retira primero (tanto en
    /// el supervisor como en el host) para poder reaplicar cambios de modo,
    /// prefijo, NAT o DHCP sin dejar interfaces huérfanas. Devuelve la salida
    /// del helper con el resumen de lo creado.
    pub async fn uplink(&self, lab_id: &str, req: UplinkRequest) -> Result<String> {
        let dir = self.lab_dir(lab_id).await?;
        let pid: u32 = std::fs::read_to_string(dir.join("supervisor.pid"))
            .context("el supervisor del laboratorio no está listo")?
            .trim()
            .parse()
            .context("PID del supervisor inválido")?;
        let mode = req.mode.unwrap_or(UplinkMode::Nat);
        // Las peticiones nuevas (`mode` presente) siempre conectan el extremo
        // del lab mediante el nodo Internet/cable. Sin `mode` se conserva el
        // flujo L3 histórico cuando `l2` no está activo.
        let legacy_l3 = req.mode.is_none() && !req.l2.unwrap_or(false);
        let cable = !legacy_l3;
        let prefix = req.prefix.unwrap_or(default_uplink_prefix());
        crate::uplink::validate_prefix(prefix)?;
        let nat = match mode {
            UplinkMode::Nat => req.nat.unwrap_or(true),
            UplinkMode::Bridge => req.nat.unwrap_or(false),
        };
        let raw_host_if = req
            .host_if
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if mode == UplinkMode::Bridge {
            if raw_host_if.is_none() {
                bail!("el modo puente L2 requiere indicar una interfaz física del host");
            }
            if nat {
                bail!("el modo puente L2 no admite NAT; usa el modo NAT al host");
            }
            if req.dhcp_server {
                bail!(
                    "el servidor DHCP de NetLab solo está disponible en modo NAT; en modo puente usa el DHCP de la red física"
                );
            }
        } else {
            if req.dhcp_server && prefix == 30 {
                bail!("el prefijo /30 no admite servidor DHCP del uplink; usa /29 o mayor");
            }
            if req.dhcp_client && !req.dhcp_server {
                bail!(
                    "el router no puede pedir DHCP si el servidor DHCP de NetLab está desactivado en modo NAT"
                );
            }
        }
        let host_if = raw_host_if.unwrap_or("nluplink0").to_string();
        crate::validate::validate_ifname(&host_if)
            .map_err(|_| anyhow!("nombre de interfaz host inválido: {host_if}"))?;

        // Retira el uplink anterior antes de reaplicar (mejor esfuerzo).
        let _ = self
            .request(lab_id, Request::ClearUplink, Duration::from_secs(8))
            .await;
        let _ = self.run_cleanup_uplink(lab_id).await;

        let host_if_value = host_if.clone();
        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        let mode_arg = match mode {
            UplinkMode::Nat => "nat",
            UplinkMode::Bridge => "bridge",
        };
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
            "--mode".into(),
            mode_arg.into(),
            "--prefix".into(),
            prefix.to_string(),
        ];
        if nat {
            args.push("--nat".into());
        }
        if req.dhcp_server {
            args.push("--dhcp-server".into());
        }
        if cable && mode == UplinkMode::Nat {
            args.push("--l2".into());
        }
        let out = tokio::task::spawn_blocking(move || Command::new("sudo").args(&args).output())
            .await
            .context("ejecutando el helper de uplink")?
            .context("no se pudo ejecutar sudo para el helper de uplink")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            if detail.contains("password is required")
                || detail.contains("contraseña")
                || detail.contains("not allowed to execute")
            {
                bail!(
                    "uplink no autorizado: {detail}. Ejecuta sudo ./install.sh desde la misma cuenta que abre la aplicación; la regla sudoers debe corresponder a ese usuario y al binario instalado en /usr/local/bin/netlab-workstation."
                );
            }
            bail!(format!("falló el helper de uplink: {detail}"));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if cable {
            let (host_ip, lab_ip, subnet) = match mode {
                UplinkMode::Nat => {
                    let net = crate::uplink::uplink_subnet(lab_id, prefix)?;
                    (net.host_ip, net.lab_ip, net.subnet)
                }
                UplinkMode::Bridge => (String::new(), String::new(), String::new()),
            };
            let info = UplinkInfo {
                host_if: host_if_value,
                host_ip,
                lab_ip,
                subnet,
                nat,
                mode,
                prefix,
                dhcp_server: req.dhcp_server,
                dhcp_client: req.dhcp_client || mode == UplinkMode::Bridge,
            };
            if let Err(err) = self
                .request(
                    lab_id,
                    Request::SetUplinkInfo { info },
                    Duration::from_secs(8),
                )
                .await
            {
                let _ = self.run_cleanup_uplink(lab_id).await;
                return Err(err).context("aplicando el uplink al laboratorio");
            }
        }
        Ok(detail)
    }

    /// Desactiva el uplink: limpia la configuración del supervisor y ejecuta
    /// el helper de limpieza en el host para retirar veth/macvlan, NAT y DHCP.
    pub async fn disable_uplink(&self, lab_id: &str) -> Result<String> {
        let _ = self.lab_dir(lab_id).await?;
        let _ = self
            .request(lab_id, Request::ClearUplink, Duration::from_secs(8))
            .await;
        self.run_cleanup_uplink(lab_id).await
    }

    /// Ejecuta `uplink-helper --cleanup` y devuelve su salida o el error real.
    async fn run_cleanup_uplink(&self, lab_id: &str) -> Result<String> {
        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        let exe = exe.to_string_lossy().to_string();
        let lab = lab_id.to_string();
        let out = tokio::task::spawn_blocking(move || {
            Command::new("sudo")
                .args(["-n", &exe, "uplink-helper", "--cleanup", "--lab-id", &lab])
                .stdin(Stdio::null())
                .output()
        })
        .await
        .context("ejecutando la limpieza del uplink")?
        .context("no se pudo ejecutar sudo para limpiar el uplink")?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            bail!(
                "no se pudo desactivar el uplink: {detail}. Instala el helper con sudo ./install.sh (regla sudoers) o ejecuta el helper como root."
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// Limpia el uplink de un laboratorio si existe (mejor esfuerzo, sin fallar).
    async fn cleanup_uplink(&self, lab_id: &str) {
        let _ = self.run_cleanup_uplink(lab_id).await;
    }

    /// Apaga ordenadamente todos los supervisores (al detener el backend).
    /// Primero pide el cierre a cada uno y espera a que sus VMs terminen de
    /// sincronizar y apagarse (ACPI) antes de forzar el proceso.
    pub async fn shutdown_all(&self) {
        let ids: Vec<String> = {
            let mut labs = self.labs.lock().await;
            for entry in labs.values() {
                let _ = rpc(&entry.socket, &Request::Shutdown, Duration::from_secs(2)).await;
            }
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            for entry in labs.values_mut() {
                loop {
                    if entry.child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        let _ = entry.child.kill();
                        let _ = entry.child.wait();
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            let ids = labs.keys().cloned().collect();
            labs.clear();
            ids
        };
        for id in ids {
            self.cleanup_uplink(&id).await;
        }
    }
}

impl Drop for LabManager {
    /// Red de seguridad: mata los supervisores que sigan vivos al soltar el gestor.
    fn drop(&mut self) {
        let labs = self.labs.get_mut();
        for entry in labs.values_mut() {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
        }
    }
}

/// Lanza el supervisor de un laboratorio bajo `unshare -Urnm` y espera a que
/// responda al `Ping` (hasta 8 s). Si no arranca, devuelve el final del log.
async fn spawn_supervisor(id: &str, dir: &Path, socket: &Path, log_path: &Path) -> Result<Child> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(log_path)?;

    // Un supervisor huérfano de un backend anterior puede seguir escuchando en
    // este socket (caída con SIGKILL). Se desenlaza antes de lanzar el nuevo
    // para que el `Ping` de arranque no lo confunda con el proceso recién creado.
    let _ = std::fs::remove_file(socket);

    let exe = std::env::current_exe().context("resolviendo el binario actual")?;
    let mut cmd = Command::new("unshare");
    cmd.args(["-Urnm", "--fork", "--kill-child"])
        .arg(&exe)
        .args(["supervisor", "--lab", id, "--socket"])
        .arg(socket)
        .arg("--dir")
        .arg(dir)
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));

    let parent_pid = std::process::id() as i32;
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(move || {
            // Si el backend muere, el supervisor (y con él QEMU) muere. Si el
            // padre ya desapareció antes del `prctl`, no dejes un huérfano vivo.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            if libc::getppid() != parent_pid {
                libc::_exit(1);
            }
            Ok(())
        });
    }

    let mut child = cmd
        .spawn()
        .with_context(|| "no se pudo ejecutar `unshare` (¿está instalado?)")?;

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match rpc(socket, &Request::Ping, Duration::from_millis(800)).await {
            Ok(_) => return Ok(child),
            Err(err) => {
                if let Some(status) = child.try_wait()? {
                    let _ = std::fs::remove_file(socket);
                    let tail = read_tail(log_path, 2000);
                    bail!("{}", supervisor_start_error(&status.to_string(), &tail));
                }
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(socket);
                    let tail = read_tail(log_path, 2000);
                    bail!(
                        "el supervisor no respondió a tiempo ({err}). {}",
                        if tail.is_empty() {
                            "Revisa el log del laboratorio.".to_string()
                        } else {
                            format!("Log: {tail}")
                        }
                    );
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        }
    }
}

/// Traduce el fallo de arranque del supervisor a una explicación accionable
/// en español, conservando el final del log para diagnóstico.
fn supervisor_start_error(status: &str, tail: &str) -> String {
    let lower = tail.to_lowercase();
    let hint = if lower.contains("operation not permitted")
        || lower.contains("unshare failed")
        || lower.contains("user namespaces")
    {
        "el kernel no permite crear user/network namespaces para este usuario; \
         comprueba `unshare -Urnm true` y los límites de user namespaces"
    } else if lower.contains("permission denied") {
        "permiso denegado al crear el netns o sus interfaces; revisa `/dev/net/tun` y los permisos"
    } else if lower.contains("not found") || lower.contains("no such file") {
        "falta un binario necesario (`unshare` o `ip`); instala util-linux e iproute2"
    } else {
        "revisa el log del laboratorio para más detalle"
    };
    if tail.trim().is_empty() {
        format!("el supervisor terminó al arrancar ({status}): {hint}")
    } else {
        format!("el supervisor terminó al arrancar ({status}): {hint}. Log: {tail}")
    }
}

/// `true` si la petición modifica la topología que se guarda en `lab.json`.
fn changes_topology(req: &Request) -> bool {
    matches!(
        req,
        Request::AddBridge { .. }
            | Request::DelBridge { .. }
            | Request::AddVeth { .. }
            | Request::AddVlan { .. }
            | Request::DelLink { .. }
            | Request::AddVm { .. }
            | Request::DelVm { .. }
            | Request::AttachVm { .. }
            | Request::SetVmIso { .. }
            | Request::SetVmSharedFolders { .. }
            | Request::SetVmConfig { .. }
            | Request::CreateNode { .. }
            | Request::DeleteNode { .. }
            | Request::SetNodeAppearance { .. }
            | Request::RenameNode { .. }
            | Request::ConnectCable { .. }
            | Request::DisconnectCable { .. }
            | Request::SetPositions { .. }
            | Request::SetRealisticPlan { .. }
            | Request::SetPortConnector { .. }
            | Request::ConfigureRouter { .. }
            | Request::SetMaster { .. }
            | Request::SetUplinkInfo { .. }
            | Request::ClearUplink
            | Request::RestoreLogical { .. }
    )
}

/// Recrea la configuración lógica de un laboratorio mediante RPC directo al
/// supervisor: bridges de usuario (omite `lab0`), veth, VLAN y VMs.
///
/// Devuelve avisos no fatales (ISO ausente o VM que no se pudo añadir); los
/// errores de red (bridges/veth/VLAN) sí abortan para no dejar una topología
/// parcial inconsistente.
async fn apply_config_to_socket(socket: &Path, config: &LabConfig) -> Result<Vec<String>> {
    let timeout = Duration::from_secs(20);
    for bridge in &config.bridges {
        if bridge == "lab0" {
            continue;
        }
        rpc(
            socket,
            &Request::AddBridge {
                name: bridge.clone(),
            },
            timeout,
        )
        .await
        .with_context(|| format!("creando bridge {bridge}"))?;
    }
    for veth in &config.veths {
        rpc(
            socket,
            &Request::AddVeth {
                name: veth.name.clone(),
                peer: veth.peer.clone(),
            },
            timeout,
        )
        .await
        .with_context(|| format!("creando veth {}<->{}", veth.name, veth.peer))?;
    }
    for vlan in &config.vlans {
        rpc(
            socket,
            &Request::AddVlan {
                parent: vlan.parent.clone(),
                id: vlan.id,
                name: vlan.name.clone(),
            },
            timeout,
        )
        .await
        .with_context(|| format!("creando VLAN {}.{}", vlan.parent, vlan.id))?;
    }

    let mut warnings = Vec::new();
    // Con topología lógica persistida (v2), las NICs se reconectan al
    // reproducir los cables; se crean sin bridge para no duplicar primitivas.
    let restore_logical_cables = !config.logical.nodes.is_empty();
    for vm in &config.vms {
        let mut spec = vm.clone();
        if restore_logical_cables {
            spec.bridge.clear();
            for nic in &mut spec.nics {
                nic.bridge.clear();
            }
        }
        if let Some(iso) = spec.iso.clone() {
            if !Path::new(&iso).is_file() {
                warnings.push(format!(
                    "VM {}: la ISO {iso} no existe; se omitió",
                    spec.name
                ));
                spec.iso = None;
            }
        }
        let mut kept_folders = Vec::with_capacity(spec.shared_folders.len());
        for folder in std::mem::take(&mut spec.shared_folders) {
            if Path::new(&folder.path).is_dir() {
                kept_folders.push(folder);
            } else {
                warnings.push(format!(
                    "VM {}: la carpeta compartida {} ({}) no existe; se omitió",
                    spec.name, folder.name, folder.path
                ));
            }
        }
        spec.shared_folders = kept_folders;
        if let Err(err) = rpc(
            socket,
            &Request::AddVm {
                spec: spec.clone(),
                reuse_disk: true,
            },
            timeout,
        )
        .await
        {
            warnings.push(format!("VM {}: {err}", spec.name));
        }
    }
    // Restaura nodos lógicos, cables, layout y routers netns. Un laboratorio
    // exportado con la versión 1 (sin `logical`) se sintetiza desde las NICs.
    rpc(
        socket,
        &Request::RestoreLogical {
            logical: config.logical.clone(),
        },
        timeout,
    )
    .await
    .context("restaurando topología lógica")?;
    Ok(warnings)
}

/// Escribe `lab.json` de forma atómica (tmp + rename) con permisos 0600.
fn write_lab_record(dir: &Path, record: &LabRecord) -> Result<()> {
    let path = dir.join(LAB_RECORD_FILE);
    let tmp = dir.join("lab.json.tmp");
    let bytes = serde_json::to_vec_pretty(record)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("creando {}", tmp.display()))?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.sync_all().ok();
    drop(file);
    std::fs::rename(&tmp, &path)
        .with_context(|| format!("renombrando {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}

fn summary_of(snap: &TopologySnapshot) -> TopologySnapshotSummary {
    TopologySnapshotSummary {
        name: snap.name.clone(),
        saved_at: snap.saved_at,
        bridges: snap.config.bridges.len() + 1,
        vms: snap.config.vms.len(),
    }
}

/// Petición RPC de una línea por el socket Unix del supervisor, con timeout
/// total (conexión + envío + respuesta).
async fn rpc(socket: &Path, request: &Request, timeout: Duration) -> Result<serde_json::Value> {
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
        let response: RpcResponse =
            serde_json::from_str(line.trim()).context("respuesta inválida del supervisor")?;
        if !response.ok {
            bail!(response.error.unwrap_or_else(|| "error desconocido".into()));
        }
        Ok(response.data.unwrap_or(serde_json::Value::Null))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow!("tiempo de espera agotado hablando con el supervisor"))?
}

/// Como [`read_tail_result`], pero devuelve cadena vacía si el archivo falla.
fn read_tail(path: &Path, max: usize) -> String {
    read_tail_result(path, max).unwrap_or_default()
}

/// Lee los últimos `max` bytes de `path` (puede cortar un carácter UTF-8;
/// se sustituye por U+FFFD con `from_utf8_lossy`).
fn read_tail_result(path: &Path, max: usize) -> Result<String> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("abriendo {}", path.display()))?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topology_changes_trigger_autosave() {
        let spec = VmSpec {
            name: "vm1".into(),
            memory_mb: 128,
            cpus: 1,
            disk_gb: 1,
            iso: None,
            bridge: "lab0".into(),
            mac: None,
            nics: Vec::new(),
            cloud_init: None,
            disk_image: None,
            offline: false,
            role: String::new(),
            subtype: String::new(),
            shared_folders: Vec::new(),
        };
        for req in [
            Request::AddBridge { name: "b".into() },
            Request::DelBridge { name: "b".into() },
            Request::AddVeth {
                name: "a".into(),
                peer: "b".into(),
            },
            Request::AddVlan {
                parent: "lab0".into(),
                id: 10,
                name: None,
            },
            Request::DelLink { name: "a".into() },
            Request::AddVm {
                spec: spec.clone(),
                reuse_disk: false,
            },
            Request::DelVm {
                name: "vm1".into(),
                keep_disk: false,
            },
            Request::AttachVm {
                name: "vm1".into(),
                bridge: "lab0".into(),
                nic: 0,
            },
            Request::SetVmIso {
                name: "vm1".into(),
                iso: None,
            },
            Request::SetVmSharedFolders {
                name: "vm1".into(),
                folders: Vec::new(),
            },
            Request::SetVmConfig {
                name: "vm1".into(),
                config: VmConfigUpdate {
                    memory_mb: Some(256),
                    cpus: Some(2),
                    disk_gb: None,
                },
            },
        ] {
            assert!(changes_topology(&req), "{req:?} debe autoguardar");
        }
        for req in [
            Request::Ping,
            Request::State,
            Request::Config,
            Request::StartVm { name: "vm1".into() },
            Request::StopVm {
                name: "vm1".into(),
                force: false,
            },
            Request::SnapshotVm {
                name: "vm1".into(),
                snapshot: "s".into(),
            },
        ] {
            assert!(!changes_topology(&req), "{req:?} no modifica la topología");
        }
    }

    #[test]
    fn lab_record_roundtrip_and_defaults() {
        let record = LabRecord {
            version: LAB_RECORD_VERSION,
            id: "abc123".into(),
            name: "Lab".into(),
            lab_type: LabType::LowLevel,
            created_at: 42,
            saved_at: 43,
            config: LabConfig {
                bridges: vec!["sw1".into()],
                ..LabConfig::default()
            },
        };
        let text = serde_json::to_string(&record).unwrap();
        let back: LabRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(back.id, "abc123");
        assert_eq!(back.version, LAB_RECORD_VERSION);
        assert_eq!(back.lab_type, LabType::LowLevel);
        assert_eq!(back.config.bridges, vec!["sw1".to_string()]);
        // Los lab.json antiguos sin `lab_type` se abren como alto nivel.
        let legacy: LabRecord =
            serde_json::from_str(r#"{"version":2,"id":"old","name":"Antiguo","config":{}}"#)
                .unwrap();
        assert_eq!(legacy.lab_type, LabType::HighLevel);
        // Campos opcionales ausentes de versiones futuras/antiguas no rompen.
        let minimal: LabRecord = serde_json::from_str(r#"{"id":"x","name":"Y"}"#).unwrap();
        assert_eq!(minimal.version, LAB_RECORD_VERSION);
        assert!(minimal.config.vms.is_empty());
    }

    #[test]
    fn error_de_arranque_explica_namespaces_y_conserva_log() {
        let msg = supervisor_start_error(
            "exit status: 1",
            "unshare: unshare failed: Operation not permitted",
        );
        assert!(msg.contains("namespaces"));
        assert!(msg.contains("Operation not permitted"));
        let msg = supervisor_start_error("exit status: 127", "");
        assert!(msg.contains("revisa el log"));
    }
}

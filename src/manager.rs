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
//!
//! Notas para quien empiece con Rust:
//! - `Result<T>` es `Ok(valor)` o `Err(error)`; el operador `?` propaga el
//!   error hacia arriba sin escribir `match` en cada línea.
//! - `Mutex` de Tokio protege datos mutables compartidos entre tareas; se
//!   bloquea con `.lock().await` y el `guard` se suelta solo al salir del scope.
//! - `anyhow` añade contexto legible a los errores (`.context("...")` / `.with_context`).

use crate::protocol::*;
use crate::settings::{self, IsoListing, Settings};
use crate::validate::{valid_id, valid_vm_name, validate_snapshot_name};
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
///
/// Es el dueño de los supervisores vivos y de los ajustes persistentes; las
/// rutas HTTP y MCP lo comparten envuelto en `Arc`. Cada `Mutex` es
/// independiente para no retener el de laboratorios mientras se guarda en
/// disco: `persist` serializa las escrituras de `lab.json` una a una.
pub struct LabManager {
    /// Directorio de estado (`<home>`): labs, ISOs, instantáneas y ajustes.
    home: PathBuf,
    /// Laboratorios activos indexados por id; cada valor incluye el proceso
    /// supervisor hijo y la ruta de su socket Unix.
    labs: Mutex<HashMap<String, LabEntry>>,
    /// Copia en memoria de `<home>/settings.json`.
    settings: Mutex<Settings>,
    /// Candado vacío que impide autoguardados concurrentes (evita que dos
    /// `rename` se pisen o que se lea una configuración a medias).
    persist: Mutex<()>,
}

/// Archivo de autoguardado dentro del directorio de cada laboratorio.
const LAB_RECORD_FILE: &str = "lab.json";
/// Versión del formato de `lab.json` que entiende este backend.
const LAB_RECORD_VERSION: u32 = 2;

/// Datos de ejecución de un laboratorio que necesitan los plugins.
///
/// Se pasa a los ejecutables de plugin como contexto (JSON por stdin y
/// variables `NETLAB_*`); el PID permite inspeccionar el netns del supervisor.
#[derive(Debug, Clone)]
pub struct LabRuntime {
    /// Identificador corto y seguro del laboratorio.
    pub id: String,
    /// Nombre visible elegido por el usuario.
    pub name: String,
    /// Directorio del laboratorio (`<home>/labs/<id>`).
    pub dir: PathBuf,
    /// PID del proceso supervisor leído de `supervisor.pid`.
    pub supervisor_pid: u32,
}

/// Laboratorio activo: metadatos, socket RPC y proceso supervisor.
///
/// `child` es el proceso `unshare` que a su vez lanza al supervisor; se usa
/// `try_wait()` para saber si sigue vivo sin bloquear. Cuando se suelta el
/// `LabManager` (o se elimina la entrada), el `Drop` del gestor lo mata.
struct LabEntry {
    name: String,
    dir: PathBuf,
    socket: PathBuf,
    child: Child,
    created_at: u64,
}

/// Valor por defecto de `version` al deserializar `lab.json` antiguo que no
/// la incluía (evita fallar por un campo ausente).
fn default_record_version() -> u32 {
    LAB_RECORD_VERSION
}

/// Representación persistida de un laboratorio (`lab.json`). Guarda solo la
/// topología lógica y metadatos; los discos qcow2 y snapshots viven aparte.
///
/// `#[serde(default)]` permite que archivos de versiones antiguas sin esos
/// campos se lean sin error usando el valor por defecto del tipo.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LabRecord {
    /// Versión del formato; si es mayor que `LAB_RECORD_VERSION` no se carga.
    #[serde(default = "default_record_version")]
    version: u32,
    /// Id del laboratorio; debe coincidir con el nombre de su carpeta.
    id: String,
    /// Nombre visible.
    name: String,
    /// Marca de tiempo (segundos Unix) de creación.
    #[serde(default)]
    created_at: u64,
    /// Marca de tiempo del último autoguardado.
    #[serde(default)]
    saved_at: u64,
    /// Topología lógica (bridges, veth, VLAN, VMs, routers, cables...).
    #[serde(default)]
    config: LabConfig,
}

/// Instantánea persistida de la topología lógica de un laboratorio.
///
/// Se guarda como `<home>/topology-snapshots/<lab_id>/<name>.json`; `lab_id`
/// y `lab_name` recuerdan de qué laboratorio salió al restaurarla en otro.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologySnapshot {
    pub name: String,
    pub saved_at: u64,
    pub lab_id: String,
    pub lab_name: String,
    pub config: LabConfig,
}

/// Resumen de una instantánea para listarla en la UI.
///
/// `bridges` cuenta el bridge implícito `lab0` además de los de `config`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopologySnapshotSummary {
    pub name: String,
    pub saved_at: u64,
    pub bridges: usize,
    pub vms: usize,
}

impl LabManager {
    /// Prepara el directorio de estado (labs e instantáneas) y carga los ajustes.
    ///
    /// Crea `<home>/labs` (obligatorio) y `<home>/topology-snapshots` (mejor
    /// esfuerzo); lee `<home>/settings.json` si existe. No lanza ningún
    /// supervisor todavía: los laboratorios se restauran aparte con
    /// [`LabManager::restore_saved`].
    pub fn new(home: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(home.join("labs"))
            .with_context(|| format!("creando {}", home.display()))?;
        std::fs::create_dir_all(home.join("topology-snapshots")).ok();
        let loaded = settings::load(&home);
        Ok(Self {
            home,
            labs: Mutex::new(HashMap::new()),
            settings: Mutex::new(loaded),
            persist: Mutex::new(()),
        })
    }

    /// Directorio de estado (`<home>`), usado por plugins y ajustes.
    pub fn home_path(&self) -> &Path {
        &self.home
    }

    /* ---------------- ajustes / ISOs ---------------- */

    /// Copia actual de los ajustes persistentes.
    pub async fn settings(&self) -> Settings {
        self.settings.lock().await.clone()
    }

    /// Cambia (o limpia, con `None`/vacío) el directorio de ISOs y lo persiste.
    ///
    /// Valida y canonicaliza la ruta antes de guardarla; si la ruta no existe o
    /// no es un directorio de ISOs válido devuelve error y no toca los ajustes.
    /// Persiste primero y solo actualiza la copia en memoria si el guardado fue
    /// bien, para que memoria y disco no diverjan.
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

    /// Cambia (o limpia) el acento visual del frontend nativo y lo persiste.
    ///
    /// Acepta `neutral` o, con `None`/vacío, vuelve a `neutral`. Cualquier otro
    /// valor debe estar en [`settings::UI_ACCENTS`]; si no, devuelve error sin
    /// tocar los ajustes.
    pub async fn set_ui_accent(&self, raw: Option<String>) -> Result<Settings> {
        let mut guard = self.settings.lock().await;
        let accent = match raw {
            Some(value) if !value.trim().is_empty() => Some(settings::validate_ui_accent(&value)?),
            _ => Some("neutral".to_string()),
        };
        let mut next = guard.clone();
        next.ui_accent = accent;
        settings::save(&self.home, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Listado de ISOs del directorio configurado y de las recientes.
    ///
    /// Es una lectura local de ficheros; no lanza procesos ni modifica estado.
    pub async fn iso_listing(&self) -> IsoListing {
        let guard = self.settings.lock().await;
        settings::listing(&guard)
    }

    /// Devuelve el directorio de ISOs configurado; si no hay ninguno, crea
    /// `<home>/isos` y lo persiste como ajuste. Lo usan las subidas desde la
    /// UI, que corren con el usuario del servicio y no pueden leer el home del
    /// usuario si este no le da permiso de travesía.
    ///
    /// Suelta el candado antes de volver a llamar a `set_iso_dir` (que lo
    /// vuelve a adquirir): el bloque `{ ... }` delimita la vida del `guard` y
    /// evita un autobloqueo del `Mutex`.
    pub async fn ensure_iso_dir(&self) -> Result<PathBuf> {
        {
            let guard = self.settings.lock().await;
            if let Some(dir) = guard.iso_dir.as_deref() {
                return settings::validate_iso_dir(dir);
            }
        }
        let dir = self.home.join("isos");
        std::fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;
        let canon = dir
            .canonicalize()
            .with_context(|| format!("resolviendo {}", dir.display()))?;
        self.set_iso_dir(Some(canon.to_string_lossy().to_string()))
            .await?;
        Ok(canon)
    }

    /// Añade una ISO al principio de las recientes y guarda los ajustes.
    ///
    /// Si falla el guardado en disco se ignora silenciosamente y se conserva la
    /// lista anterior en memoria (acción no crítica para la UI).
    pub async fn remember_iso(&self, path: &str) {
        let mut guard = self.settings.lock().await;
        let mut next = guard.clone();
        settings::remember_iso(&mut next, path);
        if settings::save(&self.home, &next).is_ok() {
            *guard = next;
        }
    }

    /* ---------------- laboratorios ---------------- */

    /// Lista los laboratorios ordenados por fecha de creación.
    ///
    /// `alive` se calcula en vivo con `try_wait()`: si el supervisor murió, la
    /// entrada sigue en el mapa pero aparece como no viva. `try_wait()` no
    /// bloquea; `.ok().flatten().is_none()` significa «aún no ha terminado».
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
        out.sort_by_key(|a| a.created_at);
        out
    }

    /// Nombre del laboratorio, si existe.
    pub async fn lab_name(&self, lab_id: &str) -> Option<String> {
        self.labs.lock().await.get(lab_id).map(|e| e.name.clone())
    }

    /// Crea un laboratorio nuevo: valida el nombre, prepara su directorio y
    /// arranca un supervisor dentro de `unshare -Urnm`, esperando a que
    /// responda al `Ping` inicial.
    ///
    /// Efectos laterales: crea `<home>/labs/<id>/vms`, lanza un proceso hijo y
    /// escribe el primer `lab.json`. Devuelve error si el nombre es inválido o
    /// el supervisor no arranca; en ese caso no deja entrada en `labs`.
    pub async fn create(&self, name: &str) -> Result<LabSummary> {
        let name = name.trim();
        if name.is_empty() || name.len() > 48 {
            bail!("el nombre del laboratorio debe tener entre 1 y 48 caracteres");
        }
        if name.chars().any(|c| c.is_control()) {
            bail!("nombre de laboratorio inválido");
        }
        // Id corto aleatorio (8 hex) para rutas y argumentos; el nombre visible
        // es independiente y puede repetirse.
        let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let dir = self.home.join("labs").join(&id);
        std::fs::create_dir_all(dir.join("vms"))?;
        let socket = dir.join("control.sock");
        let log_path = dir.join("supervisor.log");
        let child = spawn_supervisor(&id, &dir, &socket, &log_path).await?;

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
        self.autosave_lab(&id).await;
        Ok(summary)
    }

    /// Envía una petición RPC al supervisor del laboratorio y espera su respuesta.
    ///
    /// Antes de hablar por el socket comprueba que el supervisor sigue vivo y
    /// copia la ruta del socket; el candado de `labs` se suelta en el bloque
    /// interno para no bloquear otras peticiones durante la espera. Si el RPC
    /// tuvo éxito y la petición cambia la topología, dispara el autoguardado.
    /// Devuelve el campo `data` de la respuesta o el error del supervisor.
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
    ///
    /// Pide `State` por RPC y deserializa el JSON en [`LabState`].
    pub async fn state(&self, lab_id: &str) -> Result<LabState> {
        let value = self
            .request(lab_id, Request::State, Duration::from_secs(10))
            .await?;
        serde_json::from_value(value).context("estado del laboratorio inválido")
    }

    /// Apaga el supervisor, limpia el uplink si lo hubiera y borra el
    /// directorio del laboratorio (incluidos discos y salidas de plugins).
    ///
    /// Es destructivo e irreversible: elimina `<home>/labs/<id>` completo. Si
    /// el supervisor no sale con `Shutdown`, se fuerza con `kill()` y se espera
    /// con `wait()` para no dejar procesos zombies. La limpieza de uplink y el
    /// borrado de directorio son «mejor esfuerzo» (no abortan si fallan).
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
    ///
    /// Comprueba que el supervisor sigue vivo y lee su PID del archivo
    /// `supervisor.pid` que este escribió en el directorio del laboratorio.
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
    ///
    /// Valida el nombre de la VM para impedir traversal (`../`) antes de
    /// construir la ruta; si el archivo no existe devuelve error con contexto.
    pub async fn serial_tail(&self, lab_id: &str, vm: &str, max: usize) -> Result<String> {
        if !valid_vm_name(vm) {
            bail!("nombre de VM inválido");
        }
        let dir = self.lab_dir(lab_id).await?;
        let path = dir.join("vms").join(vm).join("serial.log");
        read_tail_result(&path, max)
    }

    /* ---------------- export / import ---------------- */

    /// Exporta la topología lógica del laboratorio como JSON autodescriptivo.
    ///
    /// El resultado incluye `format`, `version`, fecha y el `config` devuelto
    /// por el supervisor; sirve para [`LabManager::create_from_config`].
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
            "version": 2,
            "exported_at": now_secs(),
            "name": name,
            "config": config,
        }))
    }

    /// Crea un laboratorio nuevo reproduciendo una topología exportada.
    /// Devuelve el resumen y avisos de elementos que no se pudieron recrear.
    ///
    /// Si aplicar la configuración falla a medias, borra el laboratorio recién
    /// creado para no dejar uno vacío o inconsistente y propaga el error.
    pub async fn create_from_config(
        &self,
        name: &str,
        config: &LabConfig,
    ) -> Result<(LabSummary, Vec<String>)> {
        let summary = self.create(name).await?;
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

    /// Serializa las escrituras de `lab.json`: toma `persist` para que dos
    /// autoguardados no se ejecuten a la vez, lee la configuración viva por
    /// RPC (`Config`) y la escribe de forma atómica con [`write_lab_record`].
    /// `_guard` se mantiene vivo hasta el final de la función.
    async fn try_autosave_lab(&self, lab_id: &str) -> Result<()> {
        let _guard = self.persist.lock().await;
        let (name, dir, created_at, socket) = {
            let mut labs = self.labs.lock().await;
            let entry = labs
                .get_mut(lab_id)
                .ok_or_else(|| anyhow!("laboratorio no encontrado"))?;
            if entry.child.try_wait().ok().flatten().is_some() {
                bail!("el supervisor del laboratorio no está en ejecución");
            }
            (
                entry.name.clone(),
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
        // Primero se leen y validan todos los lab.json sin arrancar nada; así
        // un archivo corrupto no impide procesar el resto.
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
        // Orden estable por fecha de creación (y por id como desempate) para
        // restaurar siempre en el mismo orden y facilitar la depuración.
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

    /// Restaura un único laboratorio a partir de su `LabRecord`.
    ///
    /// Valida versión, id (debe coincidir con la carpeta para evitar traversal
    /// o suplantación), nombre y que no esté ya cargado; limpia cualquier
    /// uplink huérfano, arranca el supervisor y reproduce la configuración con
    /// RPC directo (no vía `self.request`) para no reescribir `lab.json` si
    /// algo falla a medias. Devuelve avisos no fatales; si la reproducción
    /// falla apaga el supervisor y retira la entrada.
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

    /// Ruta `<home>/topology-snapshots/<lab_id>` donde se guardan las
    /// instantáneas de un laboratorio. Quien llama debe haber validado `lab_id`.
    fn topology_dir(&self, lab_id: &str) -> PathBuf {
        self.home.join("topology-snapshots").join(lab_id)
    }

    /// Guarda una instantánea de la topología lógica actual del laboratorio.
    ///
    /// Valida el nombre (sin traversal), pide `Config` al supervisor, escribe
    /// `<dir>/<name>.json` (sobrescribe si ya existía ese nombre) y devuelve su
    /// resumen. Errores de RPC o de disco se propagan.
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
    ///
    /// Lee la instantánea de `lab_id`, la reproduce en un laboratorio nuevo
    /// llamado `<nombre original> (restaurado)` y devuelve resumen y avisos.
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
        self.create_from_config(&new_name, &snap.config).await
    }

    /* ---------------- uplink autorizado ---------------- */

    /// Autoriza un uplink ejecutando el helper root vía `sudo -n`.
    /// Devuelve la salida del helper (resumen de interfaces creadas).
    ///
    /// Seguridad: `sudo -n` es no interactivo (falla si no hay regla sudoers);
    /// se invoca la ruta absoluta del binario actual con el subcomando
    /// `uplink-helper`, y el nombre de interfaz del host se valida (máx. 15
    /// caracteres, alfanumérico/`-`/`_`, sin empezar por `-`) para evitar
    /// inyección de opciones en `ip`. En modo L2, tras crear el veth, se
    /// informa al supervisor con `SetUplinkInfo`; si eso falla se limpia el
    /// uplink recién creado.
    ///
    /// El nombre de interfaz por defecto es `nluplink0` si no se indica uno.
    pub async fn uplink(
        &self,
        lab_id: &str,
        nat: bool,
        host_if: Option<String>,
        l2: bool,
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
        let host_if_value = host_if.clone();
        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        // `sudo -n <binario actual> uplink-helper ...`: la regla sudoers solo
        // autoriza ese binario y subcomando, no una shell genérica.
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
        if l2 {
            args.push("--l2".into());
        }
        // `Command::output` es bloqueante; se ejecuta en un hilo aparte del
        // pool de Tokio (`spawn_blocking`) para no congelar el runtime async.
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
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if l2 {
            let octet = uplink_octet(lab_id);
            let info = UplinkInfo {
                host_if: host_if_value,
                host_ip: format!("10.213.{octet}.1"),
                lab_ip: format!("10.213.{octet}.2"),
                subnet: format!("10.213.{octet}.0/30"),
                nat,
            };
            if let Err(err) = self
                .request(
                    lab_id,
                    Request::SetUplinkInfo { info },
                    Duration::from_secs(8),
                )
                .await
            {
                self.cleanup_uplink(lab_id).await;
                return Err(err).context("aplicando el uplink L2 al laboratorio");
            }
        }
        Ok(detail)
    }

    /// Limpia el uplink de un laboratorio si existe (mejor esfuerzo, sin fallar).
    ///
    /// Repite el mismo patrón que [`LabManager::uplink`]: `sudo -n` con la ruta
    /// absoluta del binario y `uplink-helper --cleanup --lab-id <id>`. Ignora
    /// cualquier error (por ejemplo si sudoers no está instalado) y silencia
    /// la salida para no ensuciar los logs del backend.
    async fn cleanup_uplink(&self, lab_id: &str) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = exe.to_string_lossy().to_string();
        let lab = lab_id.to_string();
        let _ = tokio::task::spawn_blocking(move || {
            Command::new("sudo")
                .args(["-n", &exe, "uplink-helper", "--cleanup", "--lab-id", &lab])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        })
        .await;
    }

    /// Apaga ordenadamente todos los supervisores (al detener el backend).
    /// Primero pide el cierre a cada uno y espera a que sus VMs terminen de
    /// sincronizar y apagarse (ACPI) antes de forzar el proceso.
    pub async fn shutdown_all(&self) {
        // Se retiene el candado de `labs` durante el apagado para que no se
        // atiendan peticiones nuevas a laboratorios que están muriendo; se
        // recolectan ids y se suelta antes de limpiar uplinks (sudo puede
        // tardar) para no bloquear el mutex durante la espera.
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
///
/// `unshare -Urnm --fork --kill-child` crea un user+net+mount namespace
/// aislado; el supervisor hereda el namespace y solo él toca la red del lab.
/// La salida estándar y de errores del supervisor va a `log_path` (se trunca
/// en cada arranque). `PR_SET_PDEATHSIG` en `pre_exec` hace que el supervisor
/// reciba `SIGTERM` si el backend muere. El bucle de `Ping` reintenta hasta
/// que el socket responde o vence el plazo; si el hijo terminó antes, aborta
/// con el final del log.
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

    // `pre_exec` ejecuta código en el hijo justo después de `fork` y antes de
    // `exec`; es `unsafe` porque no puede asignar memoria ni usar locks allí.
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
        match rpc(socket, &Request::Ping, Duration::from_millis(800)).await {
            Ok(_) => return Ok(child),
            Err(err) => {
                if let Some(status) = child.try_wait()? {
                    let tail = read_tail(log_path, 2000);
                    bail!("el supervisor terminó al arrancar ({status}): {tail}");
                }
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let tail = read_tail(log_path, 2000);
                    bail!("el supervisor no respondió: {err}. Log: {tail}");
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        }
    }
}

/// Subred determinista /30 asignada al uplink de un laboratorio (coincide con
/// la fórmula del helper root en `uplink.rs`).
fn uplink_octet(lab_id: &str) -> u8 {
    let mut hash: u32 = 0x811c9dc5;
    for b in lab_id.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x01000193);
    }
    (hash % 250) as u8 + 1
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
            | Request::CreateNode { .. }
            | Request::DeleteNode { .. }
            | Request::ConnectCable { .. }
            | Request::DisconnectCable { .. }
            | Request::SetPositions { .. }
            | Request::ConfigureRouter { .. }
            | Request::SetMaster { .. }
            | Request::SetUplinkInfo { .. }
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

    // Los avisos son no fatales: se devuelven al llamador para mostrarlos en
    // la UI sin abortar la restauración (p. ej. una ISO que ya no existe).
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
///
/// Se escribe primero en `lab.json.tmp`, se fuerza el volcado a disco con
/// `sync_all` y se renombra: así un corte a mitad de escritura nunca deja un
/// `lab.json` truncado. El modo 0600 limita la lectura al usuario del servicio.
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

/// Convierte una instantánea completa en el resumen ligero que lista la UI.
/// Suma 1 a los bridges porque `config.bridges` no incluye el `lab0` implícito.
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
///
/// Protocolo: se conecta al socket Unix, serializa `Request` como una línea
/// JSON terminada en `\n`, lee una línea de respuesta (`RpcResponse`) y
/// devuelve `data` si `ok` es true o el `error` en caso contrario. El timeout
/// cubre toda la operación mediante `tokio::time::timeout`; si vence, se
/// cancela el futuro y se devuelve un error legible. Se clonan socket y
/// petición porque el futuro debe ser `'static` para el timeout.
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

        // El supervisor responde una sola línea JSON; `read_line` devuelve 0
        // bytes si cerró la conexión antes de contestar.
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
        assert_eq!(back.config.bridges, vec!["sw1".to_string()]);
        // Campos opcionales ausentes de versiones futuras/antiguas no rompen.
        let minimal: LabRecord = serde_json::from_str(r#"{"id":"x","name":"Y"}"#).unwrap();
        assert_eq!(minimal.version, LAB_RECORD_VERSION);
        assert!(minimal.config.vms.is_empty());
    }
}

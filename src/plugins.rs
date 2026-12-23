//! Plugins de integración: ejecutan herramientas del host (Wireshark, etc.)
//! con el contexto de un laboratorio.
//!
//! Cada plugin es un directorio con `plugin.json` y un ejecutable. El backend
//! lo lanza como proceso hijo (nunca a través de un shell), le pasa el contexto
//! por variables de entorno y JSON en stdin, y guarda la salida y el estado de
//! la ejecución como un "job" consultable desde la UI.
//!
//! Los plugins corren FUERA del aislamiento del laboratorio, con los permisos
//! del usuario del servicio; por eso solo se cargan desde directorios locales
//! controlados por el usuario y su ejecución exige token y CSRF como el resto
//! de la API.
//!
//! # Descubrimiento
//!
//! Los directorios se buscan en este orden: `NETLAB_PLUGINS_DIR` (lista
//! separada por `:`, que sustituye a los demás si está definida),
//! `<home>/plugins` y `plugins/` del directorio de trabajo. Dentro de cada uno
//! se consideran subdirectorios con un `plugin.json`; si dos plugins comparten
//! `id`, gana el primero encontrado.
//!
//! # Ciclo de vida de una ejecución
//!
//! `start_job` valida plugin, acción y objetivo, lanza el ejecutable como
//! líder de una sesión nueva, le pasa el contexto por stdin (JSON) y por
//! variables `NETLAB_*`, y devuelve el job en estado `running`. Dos hilos
//! lectores acumulan stdout/stderr (64 KiB por flujo, con marca de truncado) y
//! un hilo worker vigila el proceso: aplica el timeout y la cancelación
//! enviando SIGTERM al grupo y SIGKILL 1,5 s después si no ha terminado.
//!
//! # Conceptos de Rust usados aquí
//!
//! - `Result<T, E>` + `?` propagan errores; con `anyhow` el tipo de error es
//!   dinámico y los mensajes llevan contexto legible en español.
//! - `Arc<Mutex<JobRecord>>` (`SharedJob`) permite que el hilo worker y los
//!   dos hilos lectores compartan y actualicen el estado del mismo job. Cada
//!   acceso bloquea el mutex brevemente y lo suelta al salir del ámbito.
//! - Los `std::thread::spawn` desacoplan la espera del proceso y la lectura de
//!   la salida para no bloquear el hilo que atiende la petición HTTP.

use crate::protocol::LabState;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Máximo de bytes que se conservan por cada flujo (stdout y stderr).
const MAX_OUTPUT: usize = 64 * 1024;
/// Número máximo de jobs guardados en memoria; al superarlo se descartan los
/// terminados más antiguos.
const MAX_JOBS: usize = 60;
/// Tiempo de gracia entre SIGTERM y SIGKILL al cancelar o agotar el timeout.
const KILL_GRACE: Duration = Duration::from_millis(1500);
/// Tipos de objetivo válidos que un plugin puede declarar en `targets`.
const ALLOWED_TARGETS: [&str; 4] = ["lab", "interface", "vm", "bridge"];
/// Timeout por defecto (en segundos) si la acción no define `timeout_secs`.
const DEFAULT_TIMEOUT_SECS: u64 = 30;

/// Contexto que el backend pasa a cada ejecución de plugin: identidad del
/// laboratorio, su directorio, el PID del supervisor (para `nsenter`) y su
/// estado completo.
#[derive(Debug, Clone)]
pub struct JobContext {
    pub lab_id: String,
    pub lab_name: String,
    pub lab_dir: PathBuf,
    pub supervisor_pid: u32,
    pub state: LabState,
}

/// Acción declarada en `plugin.json` (se muestra como botón en la UI).
/// `#[serde(default)]` permite omitir campos opcionales en el JSON; los
/// valores por defecto salen de `default_timeout`/`default_targets`.
#[derive(Debug, Clone, Deserialize)]
struct ActionManifest {
    id: String,
    label: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
}

/// Contenido de `plugin.json` tal como se deserializa del disco.
#[derive(Debug, Clone, Deserialize)]
struct Manifest {
    id: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    description: String,
    entry: String,
    #[serde(default = "default_targets")]
    targets: Vec<String>,
    #[serde(default)]
    actions: Vec<ActionManifest>,
    #[serde(default)]
    requires: Vec<String>,
}

/// Valor por defecto de `targets` si el manifiesto lo omite: solo `lab`.
fn default_targets() -> Vec<String> {
    vec!["lab".to_string()]
}

/// Valor por defecto de `timeout_secs` si la acción no lo indica.
fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

/// Acción de plugin tal como la expone la API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginActionInfo {
    pub id: String,
    pub label: String,
    pub description: String,
    pub timeout_secs: u64,
}

/// Resultado de comprobar un comando requerido en `PATH`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequirementInfo {
    pub name: String,
    pub found: bool,
}

/// Plugin descubierto y validado, con sus problemas de disponibilidad.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub targets: Vec<String>,
    pub actions: Vec<PluginActionInfo>,
    pub requirements: Vec<RequirementInfo>,
    pub available: bool,
    pub problems: Vec<String>,
}

/// Plugin cargado del disco: información pública, ruta del ejecutable y
/// manifiesto (solo presente si el JSON era válido).
#[derive(Debug, Clone)]
struct LoadedPlugin {
    info: PluginInfo,
    dir: PathBuf,
    entry: PathBuf,
    manifest: Option<Manifest>,
}

/// Ejecución de una acción de plugin, serializable tal cual para la API/UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginJob {
    pub id: String,
    pub plugin_id: String,
    pub action: String,
    pub lab_id: String,
    pub target_kind: String,
    pub target_name: String,
    pub state: String,
    pub exit_code: Option<i32>,
    pub pid: u32,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub error: Option<String>,
}

/// Job compartido entre el hilo worker (espera y cierre) y los lectores.
/// `cancel` lo activa la API para pedir la terminación; `timed_out` lo fija el
/// worker cuando vence el plazo. Ambos se leen bajo el mismo mutex del job.
struct JobRecord {
    job: PluginJob,
    cancel: bool,
    timed_out: bool,
}

/// Alias del puntero compartido al registro de un job. `Arc` permite varios
/// dueños y `Mutex` protege la lectura/escritura concurrente.
type SharedJob = Arc<Mutex<JobRecord>>;

/// Gestiona el descubrimiento de plugins y las ejecuciones en memoria.
pub struct PluginManager {
    /// Directorios ya resueltos y sin duplicados donde buscar plugins.
    dirs: Vec<PathBuf>,
    /// Directorio de estado del usuario (`NETLAB_HOME`), expuesto a plugins.
    home: PathBuf,
    /// Jobs vivos y terminados (acotados por `prune_jobs`), indexados por id.
    jobs: Mutex<HashMap<String, SharedJob>>,
}

impl PluginManager {
    /// Crea el gestor resolviendo los directorios de plugins para `home`.
    pub fn new(home: &Path) -> Self {
        Self {
            dirs: plugin_dirs(home),
            home: home.to_path_buf(),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    /// Directorios de plugins activos (para diagnóstico/UI).
    pub fn dirs(&self) -> Vec<String> {
        self.dirs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    }

    /// Lista los plugins disponibles y no disponibles, ordenados por nombre.
    pub fn list(&self) -> Vec<PluginInfo> {
        self.load_all().into_iter().map(|p| p.info).collect()
    }

    /// Recorre los directorios, carga cada plugin y deduplica por `id`.
    /// Si un mismo id aparece en varios directorios, gana el primero según el
    /// orden de `self.dirs`; dentro de un directorio se procesan las entradas
    /// ordenadas por nombre para que el resultado sea determinista.
    fn load_all(&self) -> Vec<LoadedPlugin> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for dir in &self.dirs {
            // Si el directorio no existe o no se puede leer, simplemente se omite.
            let Ok(read) = fs::read_dir(dir) else {
                continue;
            };
            let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let pdir = entry.path();
                if !pdir.is_dir() {
                    continue;
                }
                // Solo son plugins los subdirectorios que contienen plugin.json.
                if !pdir.join("plugin.json").is_file() {
                    continue;
                }
                let fallback_id = entry.file_name().to_string_lossy().to_string();
                let loaded = load_one(&pdir, &fallback_id);
                // `HashSet::insert` devuelve false si el id ya existía.
                if seen.insert(loaded.info.id.clone()) {
                    out.push(loaded);
                }
            }
        }
        out.sort_by_key(|a| a.info.name.to_lowercase());
        out
    }

    fn find(&self, plugin_id: &str) -> Result<LoadedPlugin> {
        self.load_all()
            .into_iter()
            .find(|p| p.info.id == plugin_id)
            .ok_or_else(|| anyhow!("plugin no encontrado: {plugin_id}"))
    }

    /// Valida plugin, acción, objetivo y disponibilidad; lanza el proceso y
    /// devuelve el job ya en estado `running`. Los errores de validación se
    /// convierten en 400/404 en la capa HTTP.
    ///
    /// Efectos laterales: crea el proceso hijo en su propia sesión, hilos para
    /// escribir stdin/leer stdout/stderr y un hilo worker que lo vigila.
    pub fn start_job(
        &self,
        plugin_id: &str,
        action_id: &str,
        target_kind: &str,
        target_name: &str,
        ctx: &JobContext,
    ) -> Result<PluginJob> {
        let loaded = self.find(plugin_id)?;
        // Si el JSON no llegó a parsearse no hay manifiesto con acciones.
        let manifest = loaded
            .manifest
            .clone()
            .ok_or_else(|| anyhow!("plugin no disponible: {}", loaded.info.problems.join("; ")))?;
        if !loaded.info.available {
            let problems: Vec<&str> = loaded.info.problems.iter().map(|s| s.as_str()).collect();
            bail!("plugin no disponible: {}", problems.join("; "));
        }
        if action_id.is_empty() {
            bail!("acción requerida");
        }
        let action = manifest
            .actions
            .iter()
            .find(|a| a.id == action_id)
            .ok_or_else(|| anyhow!("acción desconocida del plugin: {action_id}"))?;
        if !manifest.targets.iter().any(|t| t == target_kind) {
            bail!(
                "el plugin {} no admite el objetivo «{target_kind}»",
                manifest.id
            );
        }

        let now = now_ms();
        let job_id = uuid::Uuid::new_v4().simple().to_string();
        let timeout_secs = action.timeout_secs;

        // El ejecutable se lanza directamente (sin shell) con stdin/stdout/stderr
        // por tubería y el contexto también en variables de entorno.
        let mut cmd = Command::new(&loaded.entry);
        cmd.current_dir(&loaded.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("NETLAB_HOME", &self.home)
            .env("NETLAB_PLUGIN_DIR", &loaded.dir)
            .env("NETLAB_PLUGIN_ID", &manifest.id)
            .env("NETLAB_PLUGIN_NAME", &manifest.name)
            .env("NETLAB_PLUGIN_ACTION", &action.id)
            .env("NETLAB_LAB_ID", &ctx.lab_id)
            .env("NETLAB_LAB_NAME", &ctx.lab_name)
            .env("NETLAB_LAB_DIR", &ctx.lab_dir)
            .env("NETLAB_SUPERVISOR_PID", ctx.supervisor_pid.to_string())
            .env(
                "NETLAB_NETNS",
                format!("/proc/{}/ns/net", ctx.supervisor_pid),
            )
            .env("NETLAB_TARGET_KIND", target_kind)
            .env("NETLAB_TARGET_NAME", target_name);

        // Sesión propia para poder terminar el plugin y sus hijos (tcpdump,
        // Wireshark...) con un único kill(-pid). Sin PDEATHSIG: el spawn ocurre
        // en un hilo efímero y mataría al plugin inmediatamente.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "no se pudo ejecutar el plugin {} ({})",
                manifest.id,
                loaded.entry.display()
            )
        })?;
        let pid = child.id();
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("plugin sin stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("plugin sin stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("plugin sin stderr"))?;

        let context = json!({
            "plugin": {
                "id": manifest.id,
                "name": manifest.name,
                "version": manifest.version,
                "dir": loaded.dir,
            },
            "action": action.id,
            "home": self.home,
            "target": { "kind": target_kind, "name": target_name },
            "lab": {
                "id": ctx.lab_id,
                "name": ctx.lab_name,
                "state_dir": ctx.lab_dir,
                "supervisor_pid": ctx.supervisor_pid,
                "netns": format!("/proc/{}/ns/net", ctx.supervisor_pid),
            },
            "state": ctx.state,
        });
        let context_bytes = serde_json::to_vec_pretty(&context)?;
        // Escribir stdin en un hilo aparte evita bloquear si el plugin no lee
        // todo el JSON de inmediato y la tubería se llena.
        std::thread::spawn(move || {
            let _ = stdin.write_all(&context_bytes);
            let _ = stdin.write_all(b"\n");
        });

        let job = PluginJob {
            id: job_id.clone(),
            plugin_id: manifest.id.clone(),
            action: action.id.clone(),
            lab_id: ctx.lab_id.clone(),
            target_kind: target_kind.to_string(),
            target_name: target_name.to_string(),
            state: "running".to_string(),
            exit_code: None,
            pid,
            started_at: now,
            finished_at: None,
            duration_ms: None,
            stdout: String::new(),
            stderr: String::new(),
            truncated: false,
            error: None,
        };
        let shared: SharedJob = Arc::new(Mutex::new(JobRecord {
            job: job.clone(),
            cancel: false,
            timed_out: false,
        }));

        {
            // `unwrap_or_else(|e| e.into_inner())` recupera el dato aunque el
            // mutex esté envenenado por un pánico previo, para no tumbar la API.
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.insert(job_id.clone(), Arc::clone(&shared));
            prune_jobs(&mut jobs);
        }

        // Un hilo lector por flujo: así bloquearse leyendo stdout no impide
        // drenar stderr ni viceversa. Cada uno comparte el mismo job.
        let out_job = Arc::clone(&shared);
        let out_reader = std::thread::spawn(move || read_stream(stdout, out_job, true));
        let err_job = Arc::clone(&shared);
        let err_reader = std::thread::spawn(move || read_stream(stderr, err_job, false));

        // El worker es el único dueño de `Child`; el job devuelto ya está en
        // estado `running` mientras el worker espera al proceso.
        let worker = JobWorker {
            job: Arc::clone(&shared),
            child,
            pid,
            timeout_secs,
            readers: vec![out_reader, err_reader],
        };
        std::thread::spawn(move || worker.run());

        Ok(job)
    }

    /// Copia del estado actual de un job, si sigue en memoria.
    pub fn get_job(&self, job_id: &str) -> Option<PluginJob> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(job_id).map(|j| lock_job(j).job.clone())
    }

    /// Jobs en memoria (opcionalmente filtrados por laboratorio), del más
    /// reciente al más antiguo.
    pub fn list_jobs(&self, lab_id: Option<&str>) -> Vec<PluginJob> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<PluginJob> = jobs
            .values()
            .filter_map(|j| {
                let job = lock_job(j).job.clone();
                if lab_id.map(|id| job.lab_id == id).unwrap_or(true) {
                    Some(job)
                } else {
                    None
                }
            })
            .collect();
        out.sort_by_key(|job| std::cmp::Reverse(job.started_at));
        out
    }

    /// Solicita la cancelación de un job en curso (SIGTERM al grupo; el worker
    /// escala a SIGKILL y marca el estado `cancelled`). Si ya terminó, no hace nada.
    pub fn cancel_job(&self, job_id: &str) -> Result<PluginJob> {
        // Bloqueo breve para copiar el job; se suelta al terminar la expresión.
        let shared = {
            let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.get(job_id).cloned()
        };
        let Some(shared) = shared else {
            bail!("ejecución no encontrada: {job_id}");
        };
        {
            let mut rec = lock_job(&shared);
            if rec.job.state == "running" {
                // Marca la intención y pide término; el worker confirmará el
                // estado final tras esperar al proceso.
                rec.cancel = true;
                kill_group(rec.job.pid, libc::SIGTERM);
            }
            Ok(rec.job.clone())
        }
    }

    /// Cancela las ejecuciones en curso de un laboratorio (p. ej. al borrarlo).
    pub fn cancel_lab(&self, lab_id: &str) {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        for shared in jobs.values() {
            let mut rec = lock_job(shared);
            if rec.job.state == "running" && rec.job.lab_id == lab_id {
                rec.cancel = true;
                kill_group(rec.job.pid, libc::SIGTERM);
            }
        }
    }

    /// Termina todas las ejecuciones al apagar el backend.
    pub fn shutdown_all(&self) {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        for shared in jobs.values() {
            let mut rec = lock_job(shared);
            if rec.job.state == "running" {
                rec.cancel = true;
                kill_group(rec.job.pid, libc::SIGKILL);
            }
        }
    }
}

/// Hilo que espera al proceso del plugin, aplica timeout/cancelación y
/// actualiza el estado final del job.
struct JobWorker {
    job: SharedJob,
    child: Child,
    pid: u32,
    timeout_secs: u64,
    readers: Vec<std::thread::JoinHandle<()>>,
}

impl JobWorker {
    /// Bucle de espera: sondea `try_wait` y, si hay cancelación o timeout,
    /// envía SIGTERM al grupo y SIGKILL tras `KILL_GRACE`. Antes de marcar el
    /// job como terminado espera a que los lectores drenen stdout/stderr.
    fn run(mut self) {
        let started = Instant::now();
        // `timeout_secs == 0` significa sin límite de tiempo.
        let deadline = if self.timeout_secs > 0 {
            Some(started + Duration::from_secs(self.timeout_secs))
        } else {
            None
        };
        let mut term_at: Option<Instant> = None;
        let mut kill_at: Option<Instant> = None;
        let mut timed_out = false;
        let mut wait_error: Option<String> = None;
        let mut exit_status = None;

        // Sondeo periódico (50 ms) en lugar de un `wait()` bloqueante para
        // poder atender cancelaciones y timeouts mientras el proceso corre.
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    exit_status = Some(status);
                    break;
                }
                Ok(None) => {}
                Err(err) => {
                    wait_error = Some(format!("esperando al plugin: {err}"));
                    break;
                }
            }

            let cancel = lock_job(&self.job).cancel;
            let expired = deadline.map(|d| Instant::now() >= d).unwrap_or(false);
            if cancel || expired {
                // Prioridad a la cancelación explícita sobre el timeout si
                // ambos coinciden.
                if expired && !cancel {
                    timed_out = true;
                }
                if term_at.is_none() {
                    // Primer aviso: SIGTERM al grupo de procesos.
                    kill_group(self.pid, libc::SIGTERM);
                    term_at = Some(Instant::now());
                } else if kill_at.is_none()
                    && term_at.map(|t| t.elapsed() >= KILL_GRACE).unwrap_or(false)
                {
                    // Si no muere dentro del margen, se fuerza con SIGKILL.
                    kill_group(self.pid, libc::SIGKILL);
                    kill_at = Some(Instant::now());
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        // Si `try_wait` falló puede quedar un hijo vivo: se mata y se cose.
        if exit_status.is_none() && wait_error.is_some() {
            kill_group(self.pid, libc::SIGKILL);
            let _ = self.child.wait();
        }
        // Drenar stdout/stderr antes de marcar el job como terminado para que
        // la UI vea la salida completa en el momento en que cambia el estado.
        for reader in self.readers {
            let _ = reader.join();
        }

        let finished = now_ms();
        // Se recalcula el estado final una sola vez bajo el mutex del job.
        let mut rec = lock_job(&self.job);
        rec.timed_out = timed_out;
        rec.job.finished_at = Some(finished);
        rec.job.duration_ms = Some(finished.saturating_sub(rec.job.started_at));
        if let Some(status) = exit_status {
            rec.job.exit_code = status.code();
            if rec.cancel {
                rec.job.state = "cancelled".to_string();
                rec.job.error = Some("ejecución cancelada".to_string());
            } else if rec.timed_out {
                rec.job.state = "timeout".to_string();
                rec.job.error = Some(format!("tiempo límite agotado ({} s)", self.timeout_secs));
            } else if status.success() {
                rec.job.state = "succeeded".to_string();
            } else {
                rec.job.state = "failed".to_string();
                let detail = match status.code() {
                    Some(code) => format!("el plugin terminó con código {code}"),
                    None => format!(
                        "el plugin terminó por la señal {}",
                        status.signal().unwrap_or(0)
                    ),
                };
                rec.job.error = Some(detail);
            }
        } else {
            rec.job.state = "failed".to_string();
            rec.job.error = wait_error.or_else(|| Some("no se pudo esperar al plugin".to_string()));
        }
    }
}

/// Acumula la salida de un flujo del plugin en el job hasta el límite.
/// Lee por bloques y convierte a texto tolerante a UTF-8 inválido para no
/// cortar la lectura si el programa emite bytes binarios.
/// `is_stdout` indica a qué campo del job se añade el bloque.
fn read_stream<R: Read>(mut reader: R, job: SharedJob, is_stdout: bool) {
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let chunk = String::from_utf8_lossy(&buf[..n]).to_string();
                // El mutex solo se bloquea para añadir el bloque al job.
                let mut rec = lock_job(&job);
                append_limited(&mut rec.job, &chunk, is_stdout);
            }
            // `Interrupted` (EINTR) no es fin de flujo: se reintenta la lectura.
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

/// Añade `chunk` al flujo indicado sin superar `MAX_OUTPUT` bytes por flujo y
/// sin partir caracteres UTF-8; si descarta algo marca `job.truncated`.
/// El límite global (`MAX_OUTPUT * 2`, uno por flujo) da un tope duro al
/// tamaño del job aunque lleguen datos sin parar; el plugin sigue ejecutándose,
/// solo se descarta la salida sobrante.
fn append_limited(job: &mut PluginJob, chunk: &str, is_stdout: bool) {
    if job.stdout.len() + job.stderr.len() >= MAX_OUTPUT * 2 {
        if !chunk.is_empty() {
            job.truncated = true;
        }
        return;
    }
    let target = if is_stdout {
        &mut job.stdout
    } else {
        &mut job.stderr
    };
    if target.len() >= MAX_OUTPUT {
        if !chunk.is_empty() {
            job.truncated = true;
        }
        return;
    }
    let room = MAX_OUTPUT - target.len();
    if chunk.len() <= room {
        target.push_str(chunk);
        return;
    }
    // Retrocede hasta un límite de carácter válido para no partir un UTF-8
    // multibyte (en Rust un `&str` no puede contener bytes sueltos inválidos).
    let mut cut = room;
    while cut > 0 && !chunk.is_char_boundary(cut) {
        cut -= 1;
    }
    target.push_str(&chunk[..cut]);
    job.truncated = true;
}

/// Bloquea un job aunque el mutex esté envenenado por un pánico previo.
/// Evita que un fallo en un hilo deje el job inaccesible para el resto.
fn lock_job(job: &SharedJob) -> std::sync::MutexGuard<'_, JobRecord> {
    job.lock().unwrap_or_else(|e| e.into_inner())
}

/// Envía `signal` al grupo de procesos liderado por `pid` (el plugin).
fn kill_group(pid: u32, signal: i32) {
    if pid == 0 {
        return;
    }
    // El plugin es líder de su propia sesión/grupo (setsid), así que -pid
    // alcanza tanto al intérprete como a sus hijos.
    unsafe {
        libc::kill(-(pid as i32), signal);
    }
}

/// Si hay más de `MAX_JOBS`, descarta los terminados más antiguos. Los jobs
/// en curso nunca se eliminan.
fn prune_jobs(jobs: &mut HashMap<String, SharedJob>) {
    if jobs.len() <= MAX_JOBS {
        return;
    }
    let mut finished: Vec<(u64, String)> = jobs
        .iter()
        .filter_map(|(id, shared)| {
            let rec = lock_job(shared);
            if rec.job.finished_at.is_some() {
                Some((rec.job.started_at, id.clone()))
            } else {
                None
            }
        })
        .collect();
    finished.sort();
    let remove = jobs.len().saturating_sub(MAX_JOBS);
    for (_, id) in finished.into_iter().take(remove) {
        jobs.remove(&id);
    }
}

/// Resuelve los directorios de plugins activos, sin duplicados (comparando
/// rutas canónicas cuando sea posible).
/// Orden: `NETLAB_PLUGINS_DIR` (separada por `:`) sustituye a todo; si no
/// existe, `<home>/plugins` y luego `plugins/` del directorio actual.
fn plugin_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // `push` compara rutas canónicas (resueltas) cuando existen para no añadir
    // dos veces el mismo directorio vía enlaces simbólicos o rutas relativas.
    let mut push = |path: PathBuf| {
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !dirs
            .iter()
            .any(|p: &PathBuf| fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == key)
        {
            dirs.push(path);
        }
    };
    if let Ok(raw) = std::env::var("NETLAB_PLUGINS_DIR") {
        for part in raw.split(':').map(str::trim).filter(|s| !s.is_empty()) {
            push(PathBuf::from(part));
        }
    } else {
        push(home.join("plugins"));
        if let Ok(cwd) = std::env::current_dir() {
            push(cwd.join("plugins"));
        }
    }
    dirs
}

/// Carga y valida un plugin desde `dir`. Nunca falla: los errores se acumulan
/// en `problems` y `available` queda en `false`.
///
/// Si `plugin.json` no se puede leer o parsear, devuelve un plugin no
/// disponible usando `fallback_id` (el nombre del directorio) como id.
fn load_one(dir: &Path, fallback_id: &str) -> LoadedPlugin {
    let manifest_path = dir.join("plugin.json");
    // `and_then` encadena lectura y parseo JSON; cualquier error cae en `Err`.
    let manifest = match fs::read_to_string(&manifest_path)
        .map_err(anyhow::Error::from)
        .and_then(|text| serde_json::from_str::<Manifest>(&text).map_err(anyhow::Error::from))
    {
        Ok(m) => m,
        Err(err) => {
            return LoadedPlugin {
                info: PluginInfo {
                    id: fallback_id.to_string(),
                    name: fallback_id.to_string(),
                    version: String::new(),
                    description: String::new(),
                    targets: Vec::new(),
                    actions: Vec::new(),
                    requirements: Vec::new(),
                    available: false,
                    problems: vec![format!("plugin.json inválido: {err}")],
                },
                dir: dir.to_path_buf(),
                entry: dir.to_path_buf(),
                manifest: None,
            };
        }
    };

    let mut problems: Vec<String> = Vec::new();
    let id = if valid_id(&manifest.id) {
        manifest.id.clone()
    } else {
        problems.push(format!(
            "id inválido «{}» (usa letras, números, . _ -; máx. 32)",
            manifest.id
        ));
        fallback_id.to_string()
    };
    if manifest.name.trim().is_empty() || manifest.name.len() > 64 {
        problems.push("name debe tener entre 1 y 64 caracteres".to_string());
    }
    if manifest.description.chars().count() > 500 {
        problems.push("description demasiado larga (máx. 500)".to_string());
    }

    // Objetivos permitidos: se descartan los desconocidos y se avisa de ellos.
    let mut targets = Vec::new();
    for t in &manifest.targets {
        if !ALLOWED_TARGETS.contains(&t.as_str()) {
            problems.push(format!("objetivo no soportado: «{t}»"));
        } else if !targets.contains(t) {
            targets.push(t.clone());
        }
    }
    if targets.is_empty() {
        problems.push("targets debe incluir al menos un objetivo válido".to_string());
    }

    // Acciones: ids válidos y únicos; si no se declara ninguna, se ofrece «run».
    let mut actions: Vec<PluginActionInfo> = Vec::new();
    let mut action_ids = HashSet::new();
    for a in &manifest.actions {
        if !valid_id(&a.id) {
            problems.push(format!("id de acción inválido: «{}»", a.id));
            continue;
        }
        if !action_ids.insert(a.id.clone()) {
            problems.push(format!("acción duplicada: «{}»", a.id));
            continue;
        }
        if a.label.trim().is_empty() {
            problems.push(format!("la acción «{}» no tiene etiqueta", a.id));
            continue;
        }
        actions.push(PluginActionInfo {
            id: a.id.clone(),
            label: a.label.clone(),
            description: a.description.clone(),
            timeout_secs: a.timeout_secs,
        });
    }
    if manifest.actions.is_empty() {
        actions.push(PluginActionInfo {
            id: "run".to_string(),
            label: "Ejecutar".to_string(),
            description: String::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        });
    }

    // `entry` debe ser una ruta relativa normal (sin `..` ni absoluta) dentro
    // del directorio del plugin y apuntar a un archivo ejecutable.
    let entry_rel = Path::new(&manifest.entry);
    let safe_entry = !manifest.entry.is_empty()
        && entry_rel
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    let entry = if safe_entry {
        dir.join(entry_rel)
    } else {
        problems.push("entry debe ser una ruta relativa dentro del plugin".to_string());
        dir.to_path_buf()
    };
    if safe_entry {
        match fs::metadata(&entry) {
            Ok(meta) if !meta.is_file() => {
                problems.push(format!("entry no es un archivo: {}", manifest.entry));
            }
            Ok(meta) => {
                if meta.permissions().mode() & 0o111 == 0 {
                    problems.push(format!("entry no es ejecutable: {}", manifest.entry));
                }
            }
            Err(_) => problems.push(format!("no existe el entry: {}", manifest.entry)),
        }
    }

    // `requires`: cada comando debe existir y ser ejecutable en `PATH`.
    let mut requirements = Vec::new();
    for name in &manifest.requires {
        if !valid_command(name) {
            problems.push(format!("requisito inválido: «{name}»"));
            continue;
        }
        let found = find_in_path(name);
        if !found {
            problems.push(format!("falta el requisito «{name}» en PATH"));
        }
        requirements.push(RequirementInfo {
            name: name.clone(),
            found,
        });
    }

    // La disponibilidad del plugin depende solo de lo declarado en el
    // manifiesto; comprobaciones adicionales (DISPLAY, Wireshark...) las hace
    // el propio ejecutable en tiempo de ejecución.
    // `problems.is_empty()` decide si el plugin se puede ejecutar.
    let info = PluginInfo {
        id,
        name: manifest.name.trim().to_string(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        targets,
        actions,
        requirements,
        available: problems.is_empty(),
        problems,
    };
    LoadedPlugin {
        info,
        dir: dir.to_path_buf(),
        entry,
        manifest: Some(manifest),
    }
}

/// Ids de plugin/acción: 1–32 caracteres `[A-Za-z0-9._-]`.
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Nombres de comando requeridos: 1–64 caracteres `[A-Za-z0-9._+-]`.
fn valid_command(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// Busca un archivo ejecutable llamado `name` en los directorios de `PATH`.
/// Comprueba que sea archivo regular con algún bit de ejecución (`0o111`);
/// no sigue la resolución de nombres de shell, así que `name` ya debe venir
/// validado por `valid_command`.
fn find_in_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if let Ok(meta) = fs::metadata(&candidate) {
            if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
                return true;
            }
        }
    }
    false
}

/// Milisegundos desde la época Unix (0 si el reloj está antes de 1970).
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_job() -> PluginJob {
        PluginJob {
            id: "job".into(),
            plugin_id: "p".into(),
            action: "a".into(),
            lab_id: "lab".into(),
            target_kind: "lab".into(),
            target_name: String::new(),
            state: "running".into(),
            exit_code: None,
            pid: 0,
            started_at: 0,
            finished_at: None,
            duration_ms: None,
            stdout: String::new(),
            stderr: String::new(),
            truncated: false,
            error: None,
        }
    }

    #[test]
    fn output_is_limited_per_stream_without_splitting_utf8() {
        let mut job = sample_job();
        let big = "x".repeat(MAX_OUTPUT + 100);
        append_limited(&mut job, &big, true);
        assert_eq!(job.stdout.len(), MAX_OUTPUT);
        assert!(job.truncated);
        // El otro flujo conserva su propio cupo.
        append_limited(&mut job, "hola", false);
        assert_eq!(job.stderr, "hola");

        // Un carácter multibyte en el borde no debe partirse.
        let mut job = sample_job();
        append_limited(&mut job, &"a".repeat(MAX_OUTPUT - 1), true);
        append_limited(&mut job, "ñ", true);
        assert_eq!(job.stdout.len(), MAX_OUTPUT - 1);
        assert!(job.truncated);
        assert!(std::str::from_utf8(job.stdout.as_bytes()).is_ok());
    }

    #[test]
    fn ids_and_commands_are_validated() {
        assert!(valid_id("wireshark-2_lab.v1"));
        assert!(!valid_id(""));
        assert!(!valid_id("con espacio"));
        assert!(!valid_id(&"a".repeat(33)));
        assert!(valid_command("python3"));
        assert!(valid_command("g++"));
        assert!(!valid_command("mal comando"));
    }

    fn temp_plugin_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("netlab-plugin-unit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir temporal");
        dir
    }

    #[test]
    fn valid_manifest_loads_and_bad_manifest_is_reported() {
        let dir = temp_plugin_dir("ok");
        fs::write(
            dir.join("plugin.json"),
            r#"{ "id": "demo", "name": "Demo", "entry": "run", "targets": ["lab"],
                 "actions": [{ "id": "go", "label": "Ir", "timeout_secs": 0 }] }"#,
        )
        .unwrap();
        let entry = dir.join("run");
        fs::write(&entry, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
        let loaded = load_one(&dir, "fallback");
        assert!(
            loaded.info.available,
            "problemas: {:?}",
            loaded.info.problems
        );
        assert_eq!(loaded.info.id, "demo");
        assert_eq!(loaded.info.actions[0].timeout_secs, 0);
        assert_eq!(loaded.entry, entry);

        // `entry` con `..` se rechaza aunque el archivo exista fuera.
        fs::write(
            dir.join("plugin.json"),
            r#"{ "id": "demo", "name": "Demo", "entry": "../run", "targets": ["lab"] }"#,
        )
        .unwrap();
        let loaded = load_one(&dir, "fallback");
        assert!(!loaded.info.available);
        assert!(loaded
            .info
            .problems
            .iter()
            .any(|p| p.contains("ruta relativa dentro del plugin")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_json_is_listed_as_unavailable() {
        let dir = temp_plugin_dir("bad");
        fs::write(dir.join("plugin.json"), "{ no es json }").unwrap();
        let loaded = load_one(&dir, "roto");
        assert!(!loaded.info.available);
        assert_eq!(loaded.info.id, "roto");
        assert!(loaded.manifest.is_none());
        assert!(loaded.info.problems[0].contains("plugin.json inválido"));
        let _ = fs::remove_dir_all(&dir);
    }
}

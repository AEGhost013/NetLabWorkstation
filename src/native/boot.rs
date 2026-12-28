//! Arranque en segundo plano y pantalla de carga del frontend nativo.
//!
//! El hilo de arranque ejecuta un runtime Tokio propio y realiza los pasos
//! reales antes de habilitar la interfaz: comprueba el entorno, conecta con un
//! `serve` existente o inicia el backend embebido, autentica la sesión y carga
//! el listado inicial de laboratorios. Mientras tanto la ventana muestra una
//! pantalla de carga con el progreso y, si algo falla, ofrece reintentar, ver
//! el diagnóstico del preflight o cerrar. El backend embebido queda en este
//! hilo hasta que la aplicación envía [`BootCommand::Shutdown`].

use crate::client::{ApiClient, PreflightResponse};
use crate::native::app::Msg;
use crate::protocol::LabSummary;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{error::TryRecvError, UnboundedReceiver};

/// Pasos visibles de la pantalla de carga.
pub(in crate::native) const BOOT_STEP_COUNT: usize = 4;

/// Estado visual de un paso de arranque.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::native) enum BootStepStatus {
    Pending,
    Running,
    Done,
    Failed,
}

/// Un paso de la pantalla de carga.
#[derive(Clone, Debug)]
pub(in crate::native) struct BootStep {
    pub title: &'static str,
    pub status: BootStepStatus,
    pub detail: String,
}

/// Estado local de la pantalla de carga.
pub(in crate::native) struct BootUi {
    pub steps: [BootStep; BOOT_STEP_COUNT],
    /// `true` cuando el backend ya está listo y la interfaz normal puede usarse.
    pub booted: bool,
    /// Paso que falló, si el arranque quedó detenido.
    pub failed_step: Option<usize>,
    /// Mensaje accionable del último fallo.
    pub error: Option<String>,
    /// Si se está mostrando la tabla de diagnóstico del preflight.
    pub show_diagnostics: bool,
    /// Instante en el que se completó el arranque, para el fundido de salida.
    pub ready_at: Option<Instant>,
}

impl BootUi {
    /// Estado inicial: los ajustes locales ya se cargaron de forma síncrona.
    pub(in crate::native) fn new() -> Self {
        Self {
            steps: [
                BootStep {
                    title: "Ajustes locales y tema",
                    status: BootStepStatus::Done,
                    detail: "settings.json y preferencias de apariencia cargados".into(),
                },
                BootStep {
                    title: "Entorno y backend",
                    status: BootStepStatus::Running,
                    detail: "Preparando la comprobación del entorno…".into(),
                },
                BootStep {
                    title: "Sesión y laboratorios",
                    status: BootStepStatus::Pending,
                    detail: "Pendiente de conectar con el backend".into(),
                },
                BootStep {
                    title: "Interfaz lista",
                    status: BootStepStatus::Pending,
                    detail: "Pendiente de completar los pasos anteriores".into(),
                },
            ],
            booted: false,
            failed_step: None,
            error: None,
            show_diagnostics: false,
            ready_at: None,
        }
    }

    /// Actualiza un paso concreto; ignora índices fuera de rango.
    pub(in crate::native) fn set_step(
        &mut self,
        index: usize,
        status: BootStepStatus,
        detail: impl Into<String>,
    ) {
        if let Some(step) = self.steps.get_mut(index) {
            step.status = status;
            step.detail = detail.into();
        }
    }

    /// Marca un paso como fallido y guarda el mensaje para la pantalla de carga.
    pub(in crate::native) fn fail(&mut self, step: usize, message: impl Into<String>) {
        let message = message.into();
        self.set_step(step, BootStepStatus::Failed, message.clone());
        self.failed_step = Some(step);
        self.error = Some(message);
    }

    /// Deja la pantalla lista para un nuevo intento de arranque.
    pub(in crate::native) fn reset_for_retry(&mut self) {
        *self = Self::new();
    }

    /// `true` si hay un fallo activo que requiere decisión del usuario.
    pub(in crate::native) fn is_failed(&self) -> bool {
        self.error.is_some()
    }
}

/// Eventos que el hilo de arranque envía al hilo de dibujo.
pub(in crate::native) enum BootEvent {
    Step {
        index: usize,
        status: BootStepStatus,
        detail: String,
    },
    Preflight(Result<PreflightResponse, String>),
    Ready(Box<BootReady>),
    Failed {
        step: usize,
        message: String,
    },
}

/// Datos entregados a la interfaz cuando el arranque termina correctamente.
pub(in crate::native) struct BootReady {
    pub client: ApiClient,
    pub labs: Vec<LabSummary>,
}

/// Órdenes que la interfaz envía al hilo de arranque.
#[derive(Clone, Copy, Debug)]
pub(in crate::native) enum BootCommand {
    Retry,
    Shutdown,
}

type EmbeddedBackend = (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
    std::sync::Arc<crate::manager::LabManager>,
);

struct BootSession {
    client: ApiClient,
    active_port: u16,
    labs: Vec<LabSummary>,
    embedded: Option<EmbeddedBackend>,
}

enum AttemptOutcome {
    Ready(Box<BootSession>),
    Failed { step: usize, message: String },
    Shutdown,
}

/// Lanza el hilo de arranque con su propio runtime Tokio.
pub(in crate::native) fn spawn_boot_worker(
    home: PathBuf,
    port: u16,
    connect_only: bool,
    tx: Sender<Msg>,
    cmd_rx: UnboundedReceiver<BootCommand>,
) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new()
        .name("netlab-boot".into())
        .spawn(move || {
            // El servidor embebido y las llamadas HTTP bloqueantes del cliente
            // comparten este runtime: hacen falta al menos dos hilos para que
            // el servidor pueda responder mientras el arranque consulta health.
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("netlab-boot-rt")
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    let _ = tx.send(Msg::Boot(BootEvent::Failed {
                        step: 1,
                        message: format!("no se pudo iniciar el runtime de arranque: {err}"),
                    }));
                    return;
                }
            };
            rt.block_on(boot_loop(home, port, connect_only, tx, cmd_rx));
        })
        .map_err(|err| format!("no se pudo crear el hilo de arranque: {err}"))
}

async fn boot_loop(
    home: PathBuf,
    port: u16,
    connect_only: bool,
    tx: Sender<Msg>,
    mut cmd_rx: UnboundedReceiver<BootCommand>,
) {
    loop {
        match attempt(&home, port, connect_only, &tx, &mut cmd_rx).await {
            AttemptOutcome::Shutdown => return,
            AttemptOutcome::Failed { step, message } => {
                let _ = tx.send(Msg::Boot(BootEvent::Failed { step, message }));
                match cmd_rx.recv().await {
                    Some(BootCommand::Retry) => continue,
                    Some(BootCommand::Shutdown) | None => return,
                }
            }
            AttemptOutcome::Ready(session) => {
                let BootSession {
                    client,
                    active_port,
                    labs,
                    embedded,
                } = *session;
                let _ = tx.send(Msg::Boot(BootEvent::Ready(Box::new(BootReady {
                    client,
                    labs,
                }))));
                loop {
                    match cmd_rx.recv().await {
                        Some(BootCommand::Shutdown) | None => break,
                        Some(BootCommand::Retry) => {}
                    }
                }
                let embedded_was_started = embedded.is_some();
                stop_embedded(embedded).await;
                if embedded_was_started {
                    ApiClient::remove_backend_port(&home, active_port);
                }
                return;
            }
        }
    }
}

/// Ejecuta un intento completo y garantiza la limpieza del backend parcial.
async fn attempt(
    home: &Path,
    port: u16,
    connect_only: bool,
    tx: &Sender<Msg>,
    cmd_rx: &mut UnboundedReceiver<BootCommand>,
) -> AttemptOutcome {
    let mut embedded: Option<EmbeddedBackend> = None;
    match attempt_inner(home, port, connect_only, tx, cmd_rx, &mut embedded).await {
        Ok((client, active_port, labs)) => AttemptOutcome::Ready(Box::new(BootSession {
            client,
            active_port,
            labs,
            embedded: embedded.take(),
        })),
        Err(outcome) => {
            stop_embedded(embedded.take()).await;
            outcome
        }
    }
}

async fn attempt_inner(
    home: &Path,
    port: u16,
    connect_only: bool,
    tx: &Sender<Msg>,
    cmd_rx: &mut UnboundedReceiver<BootCommand>,
    embedded: &mut Option<EmbeddedBackend>,
) -> Result<(ApiClient, u16, Vec<LabSummary>), AttemptOutcome> {
    if shutdown_requested(cmd_rx) {
        return Err(AttemptOutcome::Shutdown);
    }
    emit_step(
        tx,
        1,
        BootStepStatus::Running,
        "Ejecutando comprobaciones del entorno (namespaces, KVM, QEMU)…",
    );
    let checks = run_preflight().await?;
    let preflight = PreflightResponse {
        all_required_ok: checks.iter().filter(|c| c.required).all(|c| c.ok),
        checks,
    };
    let _ = tx.send(Msg::Boot(BootEvent::Preflight(Ok(preflight.clone()))));
    if !preflight.all_required_ok {
        let failed: Vec<String> = preflight
            .checks
            .iter()
            .filter(|c| c.required && !c.ok)
            .map(|c| format!("{} ({})", c.name, c.detail))
            .collect();
        return Err(AttemptOutcome::Failed {
            step: 1,
            message: format!(
                "Faltan requisitos obligatorios del entorno: {}. Corrige el entorno o pulsa «Ver diagnóstico preflight».",
                failed.join("; ")
            ),
        });
    }
    let warnings: Vec<String> = preflight
        .checks
        .iter()
        .filter(|c| !c.required && !c.ok)
        .map(|c| c.name.clone())
        .collect();
    if shutdown_requested(cmd_rx) {
        return Err(AttemptOutcome::Shutdown);
    }
    emit_step(
        tx,
        1,
        BootStepStatus::Running,
        "Conectando con el backend local o iniciando una instancia embebida…",
    );

    let token_path = home.join("session.token");
    let mut base = format!("http://127.0.0.1:{port}");
    let mut existing = ApiClient::health_at(&base).is_ok();
    let mut port_note: Option<String> = None;
    if existing {
        if let Err(err) = ApiClient::verify_access(&base, &token_path) {
            if connect_only {
                return Err(AttemptOutcome::Failed {
                    step: 1,
                    message: format!(
                        "El backend en {base} no acepta el token de {}: {err}. \
                         Usa el mismo --home que el `serve` (o arranca `serve` con este home).",
                        home.display()
                    ),
                });
            }
            let new_port = free_port().map_err(|err| AttemptOutcome::Failed {
                step: 1,
                message: format!("{err}"),
            })?;
            port_note = Some(format!(
                "El puerto {port} pertenece a otro home o token; usando {new_port} para el backend embebido…"
            ));
            base = format!("http://127.0.0.1:{new_port}");
            existing = false;
        }
    }

    if !existing {
        if connect_only {
            return Err(AttemptOutcome::Failed {
                step: 1,
                message: format!(
                    "No hay ningún backend escuchando en {base}; arranca `serve` o quita --connect-only."
                ),
            });
        }
        let mut chosen_port: u16 = base
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(port);
        if !port_available(chosen_port) {
            let new_port = free_port().map_err(|err| AttemptOutcome::Failed {
                step: 1,
                message: format!("{err}"),
            })?;
            port_note = Some(format!(
                "El puerto {chosen_port} está ocupado por otro proceso; usando {new_port} para el backend embebido…"
            ));
            chosen_port = new_port;
            base = format!("http://127.0.0.1:{chosen_port}");
        }
        if let Some(note) = port_note {
            emit_step(tx, 1, BootStepStatus::Running, note);
        }
        let manager =
            std::sync::Arc::new(crate::manager::LabManager::new(home.to_path_buf()).map_err(
                |err| AttemptOutcome::Failed {
                    step: 1,
                    message: format!(
                        "No se pudo preparar el gestor de laboratorios en {}: {err}",
                        home.display()
                    ),
                },
            )?);
        if shutdown_requested(cmd_rx) {
            manager.shutdown_all().await;
            return Err(AttemptOutcome::Shutdown);
        }
        manager.restore_saved().await;
        if shutdown_requested(cmd_rx) {
            manager.shutdown_all().await;
            return Err(AttemptOutcome::Shutdown);
        }
        let idle_secs: u64 = std::env::var("NETLAB_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12 * 3600);
        let auth = match crate::auth::Auth::new(home, Duration::from_secs(idle_secs)) {
            Ok(auth) => std::sync::Arc::new(auth),
            Err(err) => {
                manager.shutdown_all().await;
                return Err(AttemptOutcome::Failed {
                    step: 1,
                    message: format!("No se pudo preparar la autenticación local: {err}"),
                });
            }
        };
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let mut handle = tokio::spawn(crate::server::run_until(
            std::sync::Arc::clone(&manager),
            auth,
            chosen_port,
            async move {
                let _ = shutdown_rx.await;
            },
        ));
        let mut ready = false;
        let mut server_finished = false;
        let mut server_error: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            tokio::select! {
                res = &mut handle => {
                    server_finished = true;
                    server_error = Some(match res {
                        Ok(Ok(())) => "el backend embebido terminó antes de arrancar".to_string(),
                        Ok(Err(err)) => format!("no se pudo arrancar el backend embebido en {base}: {err}"),
                        Err(join) => format!("la tarea del backend embebido falló: {join}"),
                    });
                    break;
                }
                _ = tokio::time::sleep(Duration::from_millis(60)) => {
                    if ApiClient::health_at(&base).is_ok() {
                        ready = true;
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        server_error = Some(format!("el backend embebido no respondió a tiempo en {base}"));
                        break;
                    }
                    if shutdown_requested(cmd_rx) {
                        let _ = shutdown_tx.send(());
                        let _ = tokio::time::timeout(Duration::from_secs(2), &mut handle).await;
                        manager.shutdown_all().await;
                        return Err(AttemptOutcome::Shutdown);
                    }
                }
            }
        }
        if ready {
            *embedded = Some((shutdown_tx, handle, manager));
        } else {
            let _ = shutdown_tx.send(());
            if !server_finished {
                let _ = tokio::time::timeout(Duration::from_secs(2), &mut handle).await;
            }
            manager.shutdown_all().await;
            return Err(AttemptOutcome::Failed {
                step: 1,
                message: server_error
                    .unwrap_or_else(|| format!("no se pudo iniciar el backend embebido en {base}")),
            });
        }
    }

    let active_port: u16 = base
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(port);
    let mut backend_detail = if existing {
        format!("Conectado al backend existente en {base}")
    } else {
        format!("Backend embebido listo en {base}")
    };
    if !warnings.is_empty() {
        backend_detail.push_str(&format!(" · Avisos: {}", warnings.join(", ")));
    }
    emit_step(tx, 1, BootStepStatus::Done, backend_detail);
    if shutdown_requested(cmd_rx) {
        return Err(AttemptOutcome::Shutdown);
    }
    emit_step(
        tx,
        2,
        BootStepStatus::Running,
        "Leyendo el token de sesión y cargando los laboratorios…",
    );
    let client =
        ApiClient::new(base.clone(), token_path).map_err(|err| AttemptOutcome::Failed {
            step: 2,
            message: format!("No se pudo autenticar la sesión local: {err}"),
        })?;
    let labs = client.list_labs().map_err(|err| AttemptOutcome::Failed {
        step: 2,
        message: format!(
            "No se pudo autenticar la sesión o cargar los laboratorios en {base}: {err}"
        ),
    })?;
    if shutdown_requested(cmd_rx) {
        return Err(AttemptOutcome::Shutdown);
    }
    ApiClient::write_backend_port(home, active_port);
    emit_step(
        tx,
        2,
        BootStepStatus::Done,
        format!(
            "Sesión autenticada · {} laboratorio(s) disponible(s)",
            labs.len()
        ),
    );
    emit_step(tx, 3, BootStepStatus::Done, "Abriendo la interfaz…");
    Ok((client, active_port, labs))
}

async fn run_preflight() -> Result<Vec<crate::preflight::Check>, AttemptOutcome> {
    match tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(crate::preflight::run_checks),
    )
    .await
    {
        Ok(Ok(checks)) => Ok(checks),
        Ok(Err(join)) => Err(AttemptOutcome::Failed {
            step: 1,
            message: format!("El preflight falló de forma inesperada: {join}"),
        }),
        Err(_) => Err(AttemptOutcome::Failed {
            step: 1,
            message: "El preflight tardó más de 20 s. Revisa el entorno y pulsa «Reintentar»."
                .to_string(),
        }),
    }
}

fn emit_step(tx: &Sender<Msg>, index: usize, status: BootStepStatus, detail: impl Into<String>) {
    let _ = tx.send(Msg::Boot(BootEvent::Step {
        index,
        status,
        detail: detail.into(),
    }));
}

fn shutdown_requested(cmd_rx: &mut UnboundedReceiver<BootCommand>) -> bool {
    matches!(
        cmd_rx.try_recv(),
        Ok(BootCommand::Shutdown) | Err(TryRecvError::Disconnected)
    )
}

/// Busca un puerto libre en `127.0.0.1` para el backend embebido.
fn free_port() -> anyhow::Result<u16> {
    use anyhow::Context;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .context("no se pudo reservar un puerto libre en loopback")?;
    let port = listener
        .local_addr()
        .context("no se pudo leer el puerto reservado")?
        .port();
    drop(listener);
    Ok(port)
}

/// Indica si `127.0.0.1:port` se puede escuchar en este momento.
fn port_available(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Apaga de forma ordenada el backend embebido (si lo hay) y todos sus
/// laboratorios, con un límite de tiempo antes de abortar la tarea.
async fn stop_embedded(embedded: Option<EmbeddedBackend>) {
    let Some((shutdown_tx, mut handle, manager)) = embedded else {
        return;
    };
    let _ = shutdown_tx.send(());
    match tokio::time::timeout(Duration::from_secs(8), &mut handle).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(err))) => tracing::warn!("backend embebido terminó con error: {err}"),
        Ok(Err(join)) => tracing::warn!("tarea del backend embebido: {join}"),
        Err(_) => {
            tracing::warn!("el backend embebido tardó en cerrarse; se aborta");
            handle.abort();
        }
    }
    manager.shutdown_all().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estado_inicial_muestra_ajustes_listos_y_resto_pendiente() {
        let boot = BootUi::new();
        assert_eq!(boot.steps[0].status, BootStepStatus::Done);
        assert_eq!(boot.steps[1].status, BootStepStatus::Running);
        assert_eq!(boot.steps[2].status, BootStepStatus::Pending);
        assert_eq!(boot.steps[3].status, BootStepStatus::Pending);
        assert!(!boot.booted);
        assert!(!boot.is_failed());
    }

    #[test]
    fn fallo_y_reintento_actualizan_los_pasos() {
        let mut boot = BootUi::new();
        boot.fail(1, "falta unshare");
        assert!(boot.is_failed());
        assert_eq!(boot.failed_step, Some(1));
        assert_eq!(boot.steps[1].status, BootStepStatus::Failed);
        assert_eq!(boot.steps[1].detail, "falta unshare");
        boot.reset_for_retry();
        assert!(!boot.is_failed());
        assert_eq!(boot.steps[1].status, BootStepStatus::Running);
    }

    #[test]
    fn indices_fuera_de_rango_no_panican() {
        let mut boot = BootUi::new();
        boot.set_step(99, BootStepStatus::Done, "ignorado");
        assert_eq!(boot.steps.len(), BOOT_STEP_COUNT);
    }
}

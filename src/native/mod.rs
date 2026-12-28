//! Frontend nativo alternativo de NetLab Workstation (egui/eframe).
//!
//! `netlab-workstation gui` abre una ventana de escritorio que habla con la
//! API local. Por defecto arranca un backend Axum embebido en el mismo proceso
//! (salvo que ya haya uno sano en el puerto indicado, en cuyo caso se conecta a
//! él); con `--connect-only` exige un `serve` previo.
//! Al cerrar la ventana se apaga de forma ordenada el backend embebido.

mod api;
mod app;
mod dialogs;
mod term_emu;
mod terminal;
mod topology;
mod views;
mod vnc;
mod window_layout;
mod windows;

use anyhow::{anyhow, bail, Context};
use app::NativeApp;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

type EmbeddedBackend = (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
    Arc<crate::manager::LabManager>,
);

/// Busca un puerto libre en `127.0.0.1` para el backend embebido.
fn free_port() -> anyhow::Result<u16> {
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

/// Arranca el backend (si hace falta) y abre la ventana nativa hasta cerrarla.
pub async fn run(home: PathBuf, port: u16, connect_only: bool) -> anyhow::Result<()> {
    let token_path = home.join("session.token");
    let mut base = format!("http://127.0.0.1:{port}");
    let health_ok = api::ApiClient::health_at(&base).is_ok();

    // Puede haber un backend sano en el puerto que pertenezca a otro `--home`
    // (por ejemplo el servicio del sistema con usuario `netlab`). Antes de
    // conectarnos comprobamos que su token coincida con el de este home.
    let mut existing = health_ok;
    if existing {
        match api::ApiClient::verify_access(&base, &token_path) {
            Ok(()) => {
                println!("Conectando al backend existente en {base}");
            }
            Err(err) => {
                if connect_only {
                    bail!(
                        "el backend en {base} no acepta el token de {}: {err}. \
                         Usa el mismo --home que el `serve` (o arranca `serve` con este home).",
                        home.display()
                    );
                }
                let new_port = free_port()?;
                let new_base = format!("http://127.0.0.1:{new_port}");
                println!(
                    "El backend en {base} pertenece a otro home o token ({err});\
\n  arrancando backend embebido en {new_base}"
                );
                base = new_base;
                existing = false;
            }
        }
    }

    let mut embedded: Option<EmbeddedBackend> = None;

    if !existing {
        if connect_only {
            bail!("no hay ningún backend escuchando en {base}; arranca `serve` o quita --connect-only");
        }
        let mut chosen_port: u16 = base
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(port);
        if !port_available(chosen_port) {
            let new_port = free_port()?;
            println!(
                "El puerto {chosen_port} está ocupado por otro proceso; usando {new_port} para el backend embebido"
            );
            chosen_port = new_port;
            base = format!("http://127.0.0.1:{chosen_port}");
        }
        let manager = Arc::new(crate::manager::LabManager::new(home.clone())?);
        manager.restore_saved().await;
        let idle_secs: u64 = std::env::var("NETLAB_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12 * 3600);
        let auth = Arc::new(crate::auth::Auth::new(
            &home,
            Duration::from_secs(idle_secs),
        )?);
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let mut handle = tokio::spawn(crate::server::run_until(
            Arc::clone(&manager),
            auth,
            chosen_port,
            async move {
                let _ = shutdown_rx.await;
            },
        ));
        let base_wait = base.clone();
        let ready = tokio::select! {
            res = &mut handle => {
                match res {
                    Ok(Ok(())) => Err(anyhow!("el backend embebido terminó antes de arrancar")),
                    Ok(Err(err)) => Err(err.context(format!("no se pudo arrancar el backend embebido en {base}"))),
                    Err(join) => Err(anyhow!("tarea del backend embebido falló: {join}")),
                }
            }
            ok = async {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                loop {
                    if api::ApiClient::health_at(&base_wait).is_ok() {
                        break true;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        break false;
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
            } => {
                if ok {
                    Ok(())
                } else {
                    Err(anyhow!("el backend embebido no respondió a tiempo en {base}"))
                }
            }
        };
        if let Err(err) = ready {
            // Si el backend no llegó a estar listo, no dejes supervisores
            // restaurados ni tareas vivas antes de devolver el error.
            let _ = shutdown_tx.send(());
            manager.shutdown_all().await;
            return Err(err);
        }
        embedded = Some((shutdown_tx, handle, manager));
    }

    let active_port: u16 = base
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .unwrap_or(port);
    let client = match api::ApiClient::new(base.clone(), home.join("session.token")) {
        Ok(client) => client,
        Err(err) => {
            stop_embedded(embedded).await;
            return Err(anyhow!("{err}"));
        }
    };
    api::ApiClient::write_backend_port(&home, active_port);
    let home_for_app = home.clone();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([920.0, 620.0])
            .with_decorations(false)
            .with_title("NetLab Workstation"),
        ..Default::default()
    };
    let gui_result = eframe::run_native(
        "NetLab Workstation",
        options,
        Box::new(move |cc| Ok(Box::new(NativeApp::new(cc, client, home_for_app)))),
    );

    let embedded_was_started = embedded.is_some();
    stop_embedded(embedded).await;

    if embedded_was_started {
        api::ApiClient::remove_backend_port(&home, active_port);
    }
    gui_result
        .map_err(|err| anyhow!("error de la interfaz nativa: {err}"))
        .with_context(|| "ejecutando eframe")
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

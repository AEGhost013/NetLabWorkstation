//! Frontend nativo alternativo de NetLab Workstation (egui/eframe).
//!
//! `netlab-workstation gui` abre una ventana de escritorio que habla con la
//! misma API local que la UI web. Por defecto arranca un backend Axum embebido
//! en el mismo proceso (salvo que ya haya uno sano en el puerto indicado, en
//! cuyo caso se conecta a él); con `--connect-only` exige un `serve` previo.
//! Al cerrar la ventana se apaga de forma ordenada el backend embebido.
//!
//! Para quien empieza en Rust: este módulo arranca dos cosas en el mismo
//! proceso. Por un lado un servidor HTTP (Axum sobre el runtime asíncrono
//! Tokio) y por otro la ventana de escritorio (`eframe::run_native`, que es
//! síncrona y bloquea el hilo principal hasta que se cierra la ventana). El
//! backend embebido se lanza como una tarea de Tokio (`tokio::spawn`) que
//! sigue viva en segundo plano mientras la ventana dibuja; al salir se envía
//! una señal de apagado (`oneshot`) y se espera a que termine con un límite de
//! tiempo. El frontend no llama a `LabManager` directamente: usa
//! [`api::ApiClient`] por HTTP igual que la UI web.

mod api;
mod app;
mod dialogs;
mod term_emu;
mod terminal;
mod theme;
mod topology;
mod views;
mod vnc;

use anyhow::{anyhow, bail, Context};
use app::NativeApp;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Datos necesarios para apagar el backend embebido al cerrar la ventana:
/// el canal de apagado (`Sender` de `oneshot`), la tarea de Tokio que ejecuta
/// el servidor y el `LabManager` compartido para parar los laboratorios.
type EmbeddedBackend = (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
    Arc<crate::manager::LabManager>,
);

/// Busca un puerto libre en `127.0.0.1` para el backend embebido.
///
/// Reserva un puerto 0 (el sistema operativo elige uno libre), lee el número
/// asignado y suelta el listener para que el servidor pueda usarlo después.
/// Es una ventana de tiempo pequeña, suficiente en un uso local.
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
///
/// Prueba a abrir un listener TCP; si funciona lo cierra al salir y devuelve
/// `true`. No sirve para saber si hay un servidor HTTP sano, solo si el
/// puerto está libre.
fn port_available(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Arranca el backend (si hace falta) y abre la ventana nativa hasta cerrarla.
///
/// - `home`: directorio de estado (`labs/`, `session.token`, etc.).
/// - `port`: puerto preferido en loopback para el backend.
/// - `connect_only`: si es `true`, falla cuando no hay un backend sano que
///   acepte el token de `home`, en vez de lanzar uno embebido.
///
/// Devuelve el resultado de la interfaz; si se creó un backend embebido, al
/// terminar la ventana se le pide que se apague y se esperan/paran sus labs.
/// Es `async` porque la gestión del backend usa Tokio; la ventana en sí
/// (eframe) bloquea el hilo actual mientras está abierta.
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
        // Restaura los labs guardados en disco (autoguardado previo).
        manager.restore_saved().await;
        let idle_secs: u64 = std::env::var("NETLAB_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12 * 3600);
        let auth = Arc::new(crate::auth::Auth::new(
            &home,
            Duration::from_secs(idle_secs),
        )?);
        // Canal oneshot para pedir el apagado del servidor: `shutdown_tx` se
        // guarda y `shutdown_rx` se entrega al servidor como "future" que se
        // completa cuando se envía la señal.
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        // `tokio::spawn` lanza el servidor como tarea asíncrona y devuelve un
        // `JoinHandle` para poder esperar su resultado o abortarlo más tarde.
        let mut handle = tokio::spawn(crate::server::run_until(
            Arc::clone(&manager),
            auth,
            chosen_port,
            async move {
                let _ = shutdown_rx.await;
            },
        ));
        let base_wait = base.clone();
        // `select!` espera a que termine cualquiera de las dos ramas: o el
        // servidor cae antes de tiempo, o sondeamos `/health` hasta 10 s.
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
        ready?;
        embedded = Some((shutdown_tx, handle, manager));
    }

    // `eframe::run_native` crea la ventana y llama al closure una sola vez
    // para construir el estado de la app (`NativeApp`). El closure devuelve
    // `Box<dyn App>`; `move` se queda con `client` y `home_for_app` porque la
    // app debe poseerlos durante toda la vida de la ventana.
    let client = api::ApiClient::new(base.clone(), home.join("session.token"))
        .map_err(|e| anyhow!("{e}"))?;
    let home_for_app = home.clone();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([920.0, 620.0])
            .with_title("NetLab Workstation"),
        ..Default::default()
    };
    let gui_result = eframe::run_native(
        "NetLab Workstation",
        options,
        Box::new(move |cc| Ok(Box::new(NativeApp::new(cc, client, home_for_app)))),
    );

    // Al cerrarse la ventana, si arrancamos un backend embebido, se le envía
    // la señal de apagado y se espera hasta 8 s a que termine; si tarda
    // demasiado se aborta la tarea. Finalmente se paran los labs del manager.
    if let Some((shutdown_tx, mut handle, manager)) = embedded {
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

    gui_result
        .map_err(|err| anyhow!("error de la interfaz nativa: {err}"))
        .with_context(|| "ejecutando eframe")
}

//! Frontend nativo alternativo de NetLab Workstation (egui/eframe).
//!
//! `netlab-workstation gui` abre una ventana de escritorio que habla con la
//! API local. Por defecto arranca un backend Axum embebido en el mismo proceso
//! (salvo que ya haya uno sano en el puerto indicado, en cuyo caso se conecta a
//! él); con `--connect-only` exige un `serve` previo.
//! Al cerrar la ventana se apaga de forma ordenada el backend embebido.

mod api;
mod app;
mod boot;
mod dialogs;
pub mod scene3d;
mod term_emu;
mod terminal;
mod topology;
mod views;
mod vnc;
mod window_layout;
mod windows;

use anyhow::{anyhow, Context};
use app::NativeApp;
use boot::{spawn_boot_worker, BootCommand};
use std::path::PathBuf;
use std::sync::mpsc::channel;

/// Arranca el backend en segundo plano y abre la ventana nativa con la
/// pantalla de carga hasta que la API y el listado inicial están listos.
pub async fn run(home: PathBuf, port: u16, connect_only: bool) -> anyhow::Result<()> {
    let (tx, rx) = channel();
    let (boot_cmd, boot_rx) = tokio::sync::mpsc::unbounded_channel();
    let home_for_worker = home.clone();
    let boot_thread = spawn_boot_worker(home_for_worker, port, connect_only, tx.clone(), boot_rx)
        .map_err(|err| anyhow!("{err}"))?;
    let initial_client = crate::client::ApiClient::new_lazy(
        format!("http://127.0.0.1:{port}"),
        home.join("session.token"),
    );
    let home_for_app = home.clone();
    let boot_cmd_for_app = boot_cmd.clone();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([920.0, 620.0])
            .with_maximized(true)
            .with_decorations(false)
            .with_title("NetLab Workstation"),
        ..Default::default()
    };
    let gui_result = eframe::run_native(
        "NetLab Workstation",
        options,
        Box::new(move |cc| {
            Ok(Box::new(NativeApp::new(
                cc,
                initial_client,
                home_for_app,
                tx,
                rx,
                boot_cmd_for_app,
            )))
        }),
    );

    let _ = boot_cmd.send(BootCommand::Shutdown);
    if boot_thread.join().is_err() {
        tracing::warn!("el hilo de arranque terminó de forma inesperada");
    }
    gui_result
        .map_err(|err| anyhow!("error de la interfaz nativa: {err}"))
        .with_context(|| "ejecutando eframe")
}

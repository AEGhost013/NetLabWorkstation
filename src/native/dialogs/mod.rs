//! Diálogos modales del frontend nativo: alta de laboratorio/VM/nodo lógico,
//! configuración de router netns, uplink, primitivas L2, instantáneas, ISO y
//! confirmación de acciones destructivas.

mod confirm;
mod forms;
mod lab;
mod network;
mod node;
mod vm;

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_dialogs(&mut self, ctx: &egui::Context) {
        self.dialog_new_lab(ctx);
        self.dialog_new_vm(ctx);
        self.dialog_new_node(ctx);
        self.dialog_router(ctx);
        self.dialog_uplink(ctx);
        self.dialog_l2(ctx);
        self.dialog_snapshots(ctx);
        self.dialog_iso(ctx);
        self.dialog_confirm(ctx);
    }
}

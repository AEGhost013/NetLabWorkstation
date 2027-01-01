//! Diálogos modales del frontend nativo: alta de laboratorio/VM/nodo lógico,
//! configuración de router netns, uplink, primitivas L2, instantáneas, ISO y
//! confirmación de acciones destructivas.

mod confirm;
mod forms;
mod lab;
mod network;
mod node;
mod realistic;
mod resources;
mod topology;
mod vm;

use crate::native::app::*;
use eframe::egui;

/// `true` si el usuario pulsó Escape en este frame (cierre uniforme de diálogos).
pub(super) fn escape_pressed(ui: &egui::Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Escape))
}

/// Pie estándar de diálogo con acción principal habilitada.
pub(super) fn dialog_actions(ui: &mut egui::Ui, action: &str) -> (bool, bool) {
    dialog_actions_enabled(ui, action, true, "")
}

/// Pie estándar de diálogo: acción principal a la derecha y Cancelar a su
/// izquierda. Devuelve `(cancelar, confirmar)`. La acción principal puede
/// deshabilitarse mostrando `disabled_hint` al pasar el cursor.
pub(super) fn dialog_actions_enabled(
    ui: &mut egui::Ui,
    action: &str,
    enabled: bool,
    disabled_hint: &str,
) -> (bool, bool) {
    let mut cancel = false;
    let mut confirm = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if primary_button_enabled(ui, action, enabled, disabled_hint).clicked() {
            confirm = true;
        }
        if ui.button("Cancelar").clicked() {
            cancel = true;
        }
    });
    (cancel, confirm)
}

impl NativeApp {
    pub(super) fn show_dialogs(&mut self, ctx: &egui::Context) {
        self.dialog_new_lab(ctx);
        self.dialog_new_vm(ctx);
        self.dialog_new_node(ctx);
        self.dialog_node_appearance(ctx);
        self.dialog_router(ctx);
        self.dialog_uplink(ctx);
        self.dialog_l2(ctx);
        self.dialog_snapshots(ctx);
        self.dialog_topo_snapshots(ctx);
        self.dialog_iso(ctx);
        self.dialog_vm_config(ctx);
        self.dialog_shared_folders(ctx);
        self.dialog_resources(ctx);
        self.dialog_realistic(ctx);
        self.dialog_confirm(ctx);
    }
}

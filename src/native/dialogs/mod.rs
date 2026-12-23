//! Diálogos modales del frontend nativo: alta de laboratorio/VM/nodo lógico,
//! configuración de router netns, uplink, primitivas L2, instantáneas, ISO y
//! confirmación de acciones destructivas.
//!
//! Cada submódulo amplía `NativeApp` con un método `dialog_*` que se llama en
//! cada fotograma desde [`show_dialogs`]. Los formularios viven en
//! `NativeApp` y los submódulos solo pintan la ventana y lanzan la acción; la
//! construcción/validación pura de la petición está en `forms.rs`.

mod confirm;
mod forms;
mod lab;
mod network;
mod node;
mod vm;

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja todos los diálogos modales activos del frontend nativo.
    ///
    /// Se invoca una vez por fotograma; cada método comprueba si su diálogo
    /// debe mostrarse y, en caso contrario, retorna sin efecto. El orden
    /// determina el apilado de ventanas (los diálogos de confirmación quedan
    /// encima).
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

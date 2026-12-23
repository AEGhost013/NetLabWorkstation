//! Panel lateral derecho de detalles de la máquina virtual seleccionada.
//!
//! Reutiliza el inspector completo de VM de «Bajo el capó» (recursos, disco,
//! red, acciones de ciclo de vida, NICs y backup qcow2) como contenido del
//! panel global, de modo que la VM seleccionada desde Resumen, Máquinas,
//! Topología o Bajo el capó se gestiona siempre en el mismo sitio.

use crate::native::app::*;
use crate::protocol::LabState;
use eframe::egui;

impl NativeApp {
    /// Dibuja el contenido detallado de la VM `name` dentro del panel derecho.
    pub(in crate::native) fn vm_details_panel(
        &mut self,
        ui: &mut egui::Ui,
        lab: &LabState,
        name: &str,
    ) {
        self.hood_inspect_vm(ui, lab, name);
    }
}

//! Vistas del frontend nativo: Bajo el capó, Máquinas, Red, Terminal, Auditoría,
//! Plugins y Ajustes. Cada vista clona el estado necesario antes de dibujar para poder
//! lanzar acciones asíncronas sin mantener préstamos sobre `self`.

mod audit;
mod hood;
mod machines;
mod network;
mod plugins;
mod realistic;
mod resources;
mod settings;
mod terminal;

pub(in crate::native) use resources::is_protected_resource_path;

use crate::native::app::*;
use eframe::egui;

/// Estado de carga uniforme cuando todavía no ha llegado el `LabState`.
pub(super) fn loading_lab(ui: &mut egui::Ui) {
    ui.add_space(SPACE_LG);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new("Cargando laboratorio…").color(palette().muted));
    });
}

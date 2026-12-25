//! Vista de ajustes del frontend nativo.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Configuración y comprobaciones del entorno; no mezcla archivos de laboratorio.
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Ajustes");
            ui.separator();

            ui.heading("Preflight del entorno");
            if ui.button("Ejecutar comprobaciones").clicked() {
                self.refresh_preflight();
            }
            if let Some(res) = &self.preflight.clone() {
                ui.label(
                    egui::RichText::new(if res.all_required_ok {
                        "Todos los requisitos obligatorios están OK"
                    } else {
                        "Faltan requisitos obligatorios"
                    })
                    .color(if res.all_required_ok { OK_COLOR } else { ERR_COLOR }),
                );
                egui::Grid::new("settings-preflight-grid")
                    .striped(true)
                    .num_columns(4)
                    .show(ui, |ui| {
                        ui.strong("Estado");
                        ui.strong("Comprobación");
                        ui.strong("Obligatoria");
                        ui.strong("Detalle");
                        ui.end_row();
                        for check in &res.checks {
                            ui.label(
                                egui::RichText::new(if check.ok { "OK" } else { "FALLO" })
                                    .color(if check.ok { OK_COLOR } else if check.required { ERR_COLOR } else { WARN_COLOR }),
                            );
                            ui.label(&check.name);
                            ui.label(if check.required { "sí" } else { "no" });
                            ui.label(egui::RichText::new(&check.detail).small());
                            ui.end_row();
                        }
                    });
            } else {
                ui.label(egui::RichText::new("Comprobando requisitos…").color(MUTED));
            }

            ui.separator();
            ui.heading("Rutas y daemon");
            egui::Grid::new("settings-location-grid")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.strong("Workspace");
                    ui.label(self.home.display().to_string());
                    ui.end_row();
                    ui.strong("Daemon local");
                    ui.label("http://127.0.0.1:8787");
                    ui.end_row();
                });

            ui.separator();
            ui.heading("Opciones por defecto");
            ui.label("QEMU y red usan las opciones compatibles con el laboratorio activo; no hay opciones globales adicionales configuradas.");
        });
    }
}

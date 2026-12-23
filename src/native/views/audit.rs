//! Vista de auditoría del laboratorio.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    pub(in crate::native) fn view_audit(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.heading("Auditoría del laboratorio");
            ui.label(
                egui::RichText::new(format!("{} eventos", lab.events.len()))
                    .color(MUTED)
                    .small(),
            );
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("audit-grid")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    ui.strong("Hora");
                    ui.strong("Acción");
                    ui.strong("Resultado");
                    ui.strong("Detalle");
                    ui.end_row();
                    for ev in lab.events.iter().rev() {
                        ui.label(fmt_time(ev.ts));
                        ui.label(&ev.action);
                        ui.label(
                            egui::RichText::new(if ev.ok { "OK" } else { "ERROR" })
                                .color(if ev.ok { OK_COLOR } else { ERR_COLOR }),
                        );
                        ui.label(&ev.detail);
                        ui.end_row();
                    }
                });
        });
    }
}

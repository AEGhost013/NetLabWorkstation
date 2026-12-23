//! Vista de auditoría del laboratorio.
//!
//! Muestra en una tabla el registro de eventos (`lab.events`) que el backend
//! devuelve para el laboratorio activo: hora, acción, si tuvo éxito y detalle.
//! Los eventos se muestran del más reciente al más antiguo.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Auditoría»: cabecera con el número de eventos y una
    /// tabla desplazable con todos ellos en orden inverso.
    ///
    /// Si todavía no hay laboratorio seleccionado (`lab_state` es `None`) no
    /// pinta nada y devuelve el control. El método no modifica estado del
    /// backend; solo lee la copia clonada del laboratorio.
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
        // `ScrollArea` permite desplazarse si hay muchos eventos.
        egui::ScrollArea::vertical().show(ui, |ui| {
            // `Grid` coloca las celdas en filas; cada `ui.end_row()` cierra la
            // fila actual. `.num_columns(4)` fija el ancho de la tabla.
            egui::Grid::new("audit-grid")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    ui.strong("Hora");
                    ui.strong("Acción");
                    ui.strong("Resultado");
                    ui.strong("Detalle");
                    ui.end_row();
                    // `.rev()` invierte la iteración: el evento más nuevo primero.
                    for ev in lab.events.iter().rev() {
                        ui.label(fmt_time(ev.ts));
                        ui.label(&ev.action);
                        // `RichText` permite dar color y estilo al texto; aquí
                        // verde para éxito y rojo para error.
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

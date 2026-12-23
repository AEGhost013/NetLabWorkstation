//! Vista de auditoría del laboratorio.
//!
//! Muestra en una tabla el registro de eventos (`lab.events`) que el backend
//! devuelve para el laboratorio activo: hora, acción, si tuvo éxito y detalle.
//! Los eventos se muestran del más reciente al más antiguo y se pueden filtrar
//! localmente por acción, resultado o detalle.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Auditoría».
    pub(in crate::native) fn view_audit(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        theme::page_header(
            ui,
            "Auditoría del laboratorio",
            "Registro cronológico de acciones y resultados del backend",
            |ui| {
                theme::badge(ui, &format!("{} eventos", lab.events.len()), INFO_COLOR);
            },
        );
        let filter = self.audit_filter.trim().to_lowercase();
        ui.horizontal(|ui| {
            theme::search_box(
                ui,
                "audit-filter",
                &mut self.audit_filter,
                "acciones o detalle",
                280.0,
            );
            if !self.audit_filter.is_empty() && ui.small_button("Limpiar").clicked() {
                self.audit_filter.clear();
            }
        });
        ui.add_space(6.0);
        if lab.events.is_empty() {
            theme::empty_state(
                ui,
                "◷",
                "Todavía no hay eventos",
                "Las acciones sobre el laboratorio (crear recursos, arrancar VMs, cambiar red…) aparecerán aquí.",
            );
            return;
        }
        let events: Vec<_> = lab
            .events
            .iter()
            .rev()
            .filter(|ev| {
                filter.is_empty()
                    || ev.action.to_lowercase().contains(&filter)
                    || ev.detail.to_lowercase().contains(&filter)
                    || (if ev.ok { "ok" } else { "error" }).contains(&filter)
            })
            .collect();
        if events.is_empty() {
            theme::empty_state(
                ui,
                "◷",
                "Ningún evento coincide con el filtro",
                "Prueba con otro texto o limpia la búsqueda.",
            );
            return;
        }
        ui.label(
            egui::RichText::new(format!(
                "Mostrando {} de {} eventos",
                events.len(),
                lab.events.len()
            ))
            .color(FAINT)
            .size(11.5),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("audit-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::card(ui, |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt("audit-hscroll")
                        .show(ui, |ui| {
                            egui::Grid::new("audit-grid")
                                .striped(true)
                                .num_columns(4)
                                .spacing(egui::vec2(18.0, 7.0))
                                .show(ui, |ui| {
                                    for header in ["Hora", "Acción", "Resultado", "Detalle"] {
                                        ui.label(
                                            egui::RichText::new(header)
                                                .strong()
                                                .color(MUTED)
                                                .size(12.0),
                                        );
                                    }
                                    ui.end_row();
                                    for ev in events {
                                        ui.label(
                                            egui::RichText::new(fmt_time(ev.ts))
                                                .monospace()
                                                .color(MUTED)
                                                .size(12.0),
                                        );
                                        ui.label(egui::RichText::new(&ev.action).color(TEXT));
                                        theme::badge(
                                            ui,
                                            if ev.ok { "OK" } else { "ERROR" },
                                            if ev.ok { OK_COLOR } else { ERR_COLOR },
                                        );
                                        ui.label(
                                            egui::RichText::new(&ev.detail).color(MUTED).size(12.5),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                });
            });
    }
}

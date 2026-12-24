//! Pantalla de bienvenida y acceso a laboratorios existentes.

use super::*;
use crate::protocol::LabSummary;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_welcome(&mut self, ui: &mut egui::Ui) {
        self.refresh_welcome_summaries();
        egui::ScrollArea::vertical()
            .id_salt("welcome-scroll")
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.heading("Bienvenido a NetLab Workstation");
                    ui.label(
                        egui::RichText::new("Crea y administra laboratorios de red aislados.")
                            .color(MUTED),
                    );
                    ui.add_space(18.0);
                });

                let width = ui.available_width().min(1000.0);
                let height = ui.available_height();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width * 0.62, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.heading("Empezar");
                            ui.horizontal_wrapped(|ui| {
                                if ui.button("+ Nuevo laboratorio").clicked() {
                                    self.new_lab_name.clear();
                                    self.show_new_lab = true;
                                }
                                if ui.button("Importar laboratorio JSON").clicked() {
                                    self.view = View::Resources;
                                }
                            });
                            ui.label(
                                egui::RichText::new(
                                    "La importación y exportación de archivos está disponible en Recursos.",
                                )
                                .small()
                                .color(MUTED),
                            );
                            if let Some(lab_id) = self.current_lab.clone() {
                                ui.separator();
                                ui.heading("Zona peligrosa");
                                if ui.button("Eliminar laboratorio activo…").clicked() {
                                    self.confirm_action(ConfirmAction::DeleteLab { id: lab_id });
                                }
                            }
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.heading("Tus laboratorios");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.welcome_filter)
                                                .desired_width(220.0)
                                                .hint_text("Buscar laboratorio"),
                                        );
                                    },
                                );
                            });
                            ui.separator();

                            let query = self.welcome_filter.trim().to_lowercase();
                            let labs: Vec<LabSummary> = self
                                .labs
                                .iter()
                                .filter(|lab| {
                                    query.is_empty()
                                        || lab.name.to_lowercase().contains(&query)
                                        || lab.id.to_lowercase().contains(&query)
                                })
                                .cloned()
                                .collect();
                            egui::ScrollArea::vertical()
                                .id_salt("welcome-labs")
                                .max_height(360.0)
                                .show(ui, |ui| {
                                    if labs.is_empty() {
                                        ui.label(if self.labs.is_empty() {
                                            "Todavía no hay laboratorios."
                                        } else {
                                            "No hay laboratorios que coincidan con la búsqueda."
                                        });
                                    }
                                    for lab in labs {
                                        let active = self.current_lab.as_deref() == Some(&lab.id);
                                        egui::Frame::group(ui.style()).show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let color = if lab.alive { OK_COLOR } else { MUTED };
                                                ui.label(
                                                    egui::RichText::new(if lab.alive {
                                                        egui_phosphor::regular::CHECK_CIRCLE
                                                    } else {
                                                        egui_phosphor::regular::CIRCLE
                                                    })
                                                    .color(color),
                                                );
                                                ui.vertical(|ui| {
                                                    ui.strong(&lab.name);
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                        "Creado {} · {}{}",
                                                            fmt_time(lab.created_at),
                                                            if lab.alive {
                                                            "en ejecución"
                                                            } else {
                                                                "detenido"
                                                        },
                                                        if active { " · abierto" } else { "" }
                                                    ))
                                                        .small()
                                                        .color(MUTED),
                                                    );
                                                    if let Some((vms, bridges)) =
                                                        self.lab_card_summaries.get(&lab.id)
                                                    {
                                                        ui.label(format!(
                                                            "{vms} VM(s) · {bridges} bridge(s)"
                                                        ));
                                                    } else if let Some(error) =
                                                        self.lab_card_errors.get(&lab.id)
                                                    {
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "Resumen no disponible: {error}"
                                                            ))
                                                            .small()
                                                            .color(WARN_COLOR),
                                                        );
                                                        if ui.small_button("Reintentar").clicked() {
                                                            self.lab_card_errors.remove(&lab.id);
                                                            self.refresh_welcome_summaries();
                                                        }
                                                    } else if lab.alive {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                "Cargando inventario…",
                                                            )
                                                            .small()
                                                            .color(MUTED),
                                                        );
                                                    } else {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                "Abre el laboratorio para cargar su inventario.",
                                                            )
                                                            .small()
                                                            .color(MUTED),
                                                        );
                                                    }
                                                });
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui.button("Abrir").clicked() {
                                                            self.select_lab(lab.id.clone());
                                                        }
                                                        if ui
                                                            .small_button("Eliminar")
                                                            .on_hover_text(
                                                                "Eliminar este laboratorio",
                                                            )
                                                            .clicked()
                                                        {
                                                            self.confirm_action(
                                                                ConfirmAction::DeleteLab {
                                                                    id: lab.id.clone(),
                                                                },
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    }
                                });
                        },
                    );
                    ui.add_space(width * 0.02);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width * 0.36, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| self.show_environment_health(ui),
                    );
                });
            });
    }

    fn show_environment_health(&mut self, ui: &mut egui::Ui) {
        ui.heading("Salud del entorno");
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (label, color) = if let Some(error) = &self.connection_error {
                    ui.label(
                        egui::RichText::new(error)
                            .small()
                            .color(egui::Color32::from_rgb(248, 113, 113)),
                    );
                    ("Sin conexión", egui::Color32::from_rgb(248, 113, 113))
                } else if !self.api_connected && self.labs_inflight {
                    ("Conectando…", WARN_COLOR)
                } else if !self.api_connected {
                    ("Sin conexión", egui::Color32::from_rgb(248, 113, 113))
                } else {
                    ("Conectado", OK_COLOR)
                };
                ui.label(egui::RichText::new("●").color(color));
                ui.strong(label);
            });
            if self.api_connected {
                ui.label(
                    egui::RichText::new("Servicio local disponible")
                        .small()
                        .color(MUTED),
                );
            }
        });

        if let Some(preflight) = &self.preflight {
            egui::Grid::new("welcome-health-grid")
                .num_columns(2)
                .spacing(egui::vec2(8.0, 6.0))
                .show(ui, |ui| {
                    for (index, check) in preflight.checks.iter().enumerate() {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width().max(180.0));
                            ui.horizontal(|ui| {
                                let (badge, color) = if check.ok {
                                    ("OK", OK_COLOR)
                                } else if check.required {
                                    ("FALLO", ERR_COLOR)
                                } else {
                                    ("WARN", WARN_COLOR)
                                };
                                ui.label(egui::RichText::new(badge).small().strong().color(color));
                                ui.vertical(|ui| {
                                    ui.strong(&check.name);
                                    ui.label(
                                        egui::RichText::new(&check.detail).small().color(MUTED),
                                    );
                                });
                            });
                        });
                        if index % 2 == 1 {
                            ui.end_row();
                        }
                    }
                    if preflight.checks.len() % 2 == 1 {
                        ui.end_row();
                    }
                });
        } else {
            ui.label(egui::RichText::new("Comprobando requisitos…").color(MUTED));
        }
        ui.add_space(8.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong("Workspace");
            ui.label(self.home.display().to_string());
        });
        if ui.small_button("Actualizar comprobaciones").clicked() {
            self.refresh_preflight();
        }
    }
}

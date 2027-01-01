//! Pantalla de bienvenida y acceso a laboratorios existentes.

use super::*;
use crate::protocol::LabSummary;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_welcome(&mut self, ui: &mut egui::Ui) {
        self.refresh_welcome_summaries();
        let opening = !self.welcome_visible_last_frame;
        self.welcome_visible_last_frame = true;
        let filter_changed = self.welcome_filter != self.welcome_labs_filter_seen;
        if opening || filter_changed {
            self.welcome_labs_reset_scroll = true;
            self.welcome_labs_filter_seen = self.welcome_filter.clone();
        }
        let reset_scroll = self.welcome_labs_reset_scroll;
        self.welcome_labs_reset_scroll = false;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("welcome-scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| self.show_welcome_content(ui));
    }

    fn show_welcome_content(&mut self, ui: &mut egui::Ui) {
        let width = (ui.available_width() - SPACE_LG * 2.0).clamp(320.0, 1200.0);
        let pad = ((ui.available_width() - width) * 0.5).max(SPACE_SM);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(SPACE_MD);
                ui.vertical_centered(|ui| {
                    ui.heading("Bienvenido a NetLab Workstation");
                    ui.label(
                        egui::RichText::new(
                            "Crea y administra laboratorios de red aislados con namespaces y QEMU/KVM.",
                        )
                        .color(palette().muted),
                    );
                });
                ui.add_space(SPACE_LG);

                if width < 760.0 {
                    self.show_start_column(ui, width);
                    ui.add_space(SPACE_LG);
                    self.show_environment_health(ui, width);
                } else {
                    let left_width = width * 0.62;
                    let right_width = (width * 0.34).max(280.0);
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(left_width);
                            self.show_start_column(ui, left_width);
                        });
                        ui.add_space(width * 0.04);
                        ui.vertical(|ui| {
                            ui.set_width(right_width);
                            self.show_environment_health(ui, right_width);
                        });
                    });
                }
            });
        });
    }

    fn show_start_column(&mut self, ui: &mut egui::Ui, column_width: f32) {
        ui.heading("Empezar");
        ui.horizontal_wrapped(|ui| {
            if primary_button(
                ui,
                &format!("{}  Nuevo laboratorio", egui_phosphor::regular::PLUS),
            )
            .on_hover_text("Crear un laboratorio aislado nuevo (Ctrl+N)")
            .clicked()
            {
                self.open_new_lab_dialog();
            }
            if ui
                .button(format!(
                    "{}  Importar laboratorio JSON",
                    egui_phosphor::regular::FOLDER_OPEN
                ))
                .on_hover_text("Abrir Recursos para importar una topología JSON de la biblioteca")
                .clicked()
            {
                self.view = View::Resources;
            }
            if ui
                .button(format!("{}  Recursos", egui_phosphor::regular::FOLDER_OPEN))
                .on_hover_text("Explorar ISOs, discos qcow2 y topologías JSON")
                .clicked()
            {
                self.view = View::Resources;
            }
        });
        ui.label(
            egui::RichText::new(
                "Sube archivos a la biblioteca, suéltalos en Recursos o importa una topología JSON como laboratorio.",
            )
            .small()
            .color(palette().muted),
        );
        if let Some(lab_id) = self.current_lab.clone() {
            ui.add_space(SPACE_SM);
            ui.separator();
            ui.heading("Zona peligrosa");
            ui.label(
                egui::RichText::new("Se detendrán las VMs y se borrarán discos e instantáneas.")
                    .small()
                    .color(palette().muted),
            );
            if danger_button(ui, "Eliminar laboratorio activo…").clicked() {
                self.confirm_action(ConfirmAction::DeleteLab { id: lab_id });
            }
        }
        ui.add_space(SPACE_LG);

        ui.horizontal(|ui| {
            ui.heading("Tus laboratorios");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let search_width = (ui.available_width() - SPACE_MD).clamp(140.0, 220.0);
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.welcome_filter)
                        .desired_width(search_width)
                        .hint_text("Buscar laboratorio"),
                );
                if self.focus_welcome_filter {
                    search.request_focus();
                    self.focus_welcome_filter = false;
                }
                search.on_hover_text("Buscar laboratorio por nombre o id (Ctrl+F)");
            });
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
                    || lab_type_label(lab.lab_type).to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        self.show_labs_list(ui, &labs, column_width);
    }

    fn show_labs_list(&mut self, ui: &mut egui::Ui, labs: &[LabSummary], column_width: f32) {
        if labs.is_empty() {
            let has_any_lab = !self.labs.is_empty();
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                let icon = if has_any_lab {
                    egui_phosphor::regular::MAGNIFYING_GLASS
                } else {
                    egui_phosphor::regular::FOLDER_OPEN
                };
                ui.label(egui::RichText::new(icon).size(28.0).color(palette().muted));
                ui.strong(if has_any_lab {
                    "Ningún laboratorio coincide con la búsqueda"
                } else {
                    "Todavía no hay laboratorios"
                });
                ui.label(
                    egui::RichText::new(if has_any_lab {
                        "Prueba con otro nombre o limpia el filtro."
                    } else {
                        "Crea tu primer laboratorio aislado para empezar."
                    })
                    .small()
                    .color(palette().muted),
                );
                if !has_any_lab {
                    ui.add_space(SPACE_SM);
                    if primary_button(
                        ui,
                        &format!("{}  Crear primer laboratorio", egui_phosphor::regular::PLUS),
                    )
                    .clicked()
                    {
                        self.open_new_lab_dialog();
                    }
                }
            });
            ui.add_space(SPACE_LG);
        }
        for lab in labs {
            ui.push_id(("welcome-lab", &lab.id), |ui| {
                self.show_lab_card(ui, lab, column_width);
            });
        }
    }

    fn show_lab_card(&mut self, ui: &mut egui::Ui, lab: &LabSummary, column_width: f32) {
        let active = self.current_lab.as_deref() == Some(&lab.id);
        egui::Frame::new()
            .fill(palette().panel_fill)
            .stroke(egui::Stroke::new(1.0, palette().border))
            .corner_radius(egui::CornerRadius::same(RADIUS_SM))
            .inner_margin(egui::Margin::same(SPACE_SM as i8))
            .show(ui, |ui| {
                ui.set_min_width((column_width - SPACE_LG).max(200.0));
                ui.horizontal(|ui| {
                    let color = if lab.alive {
                        palette().running
                    } else {
                        palette().muted
                    };
                    ui.label(
                        egui::RichText::new(if lab.alive {
                            egui_phosphor::regular::CHECK_CIRCLE
                        } else {
                            egui_phosphor::regular::CIRCLE
                        })
                        .color(color),
                    );
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&lab.name);
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {}",
                                    lab_type_icon(lab.lab_type),
                                    lab_type_label(lab.lab_type)
                                ))
                                .small()
                                .color(palette().muted),
                            );
                        });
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
                            .color(palette().muted),
                        );
                        if let Some((vms, bridges)) = self.lab_card_summaries.get(&lab.id) {
                            ui.label(
                                egui::RichText::new(format!("{vms} VM(s) · {bridges} bridge(s)"))
                                    .small(),
                            );
                        } else if let Some(error) = self.lab_card_errors.get(&lab.id) {
                            ui.label(
                                egui::RichText::new(format!("Resumen no disponible: {error}"))
                                    .small()
                                    .color(palette().warn),
                            );
                            if ui.small_button("Reintentar").clicked() {
                                self.lab_card_errors.remove(&lab.id);
                                self.refresh_welcome_summaries();
                            }
                        } else if lab.alive {
                            ui.label(
                                egui::RichText::new("Cargando inventario…")
                                    .small()
                                    .color(palette().muted),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Abre el laboratorio para cargar su inventario.",
                                )
                                .small()
                                .color(palette().muted),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(format!("{} Eliminar", egui_phosphor::regular::TRASH))
                            .on_hover_text("Eliminar este laboratorio")
                            .clicked()
                        {
                            self.confirm_action(ConfirmAction::DeleteLab { id: lab.id.clone() });
                        }
                        if ui
                            .button(format!("{} Abrir", egui_phosphor::regular::ARROW_RIGHT))
                            .on_hover_text(if active {
                                "Ir a la topología de este laboratorio"
                            } else {
                                "Abrir este laboratorio"
                            })
                            .clicked()
                        {
                            self.select_lab(lab.id.clone());
                        }
                    });
                });
            });
        ui.add_space(SPACE_SM);
    }

    fn show_environment_health(&mut self, ui: &mut egui::Ui, column_width: f32) {
        ui.heading("Salud del entorno");
        let status_frame = egui::Frame::new()
            .fill(palette().panel_fill)
            .stroke(egui::Stroke::new(1.0, palette().border))
            .corner_radius(egui::CornerRadius::same(RADIUS_SM))
            .inner_margin(egui::Margin::same(SPACE_SM as i8));
        status_frame.show(ui, |ui| {
            ui.set_min_width((column_width - SPACE_LG).max(220.0));
            ui.horizontal(|ui| {
                let (label, color, icon) = if self.connection_error.is_some() {
                    (
                        "Sin conexión",
                        palette().err,
                        egui_phosphor::regular::X_CIRCLE,
                    )
                } else if !self.api_connected && self.labs_inflight {
                    (
                        "Conectando…",
                        palette().warn,
                        egui_phosphor::regular::CIRCLE,
                    )
                } else if !self.api_connected {
                    (
                        "Sin conexión",
                        palette().err,
                        egui_phosphor::regular::X_CIRCLE,
                    )
                } else {
                    (
                        "Conectado",
                        palette().running,
                        egui_phosphor::regular::CHECK_CIRCLE,
                    )
                };
                ui.label(egui::RichText::new(icon).color(color));
                ui.strong(label);
            });
            if let Some(error) = &self.connection_error {
                ui.label(egui::RichText::new(error).small().color(palette().err));
            } else if self.api_connected {
                ui.label(
                    egui::RichText::new("Servicio local disponible")
                        .small()
                        .color(palette().muted),
                );
            }
        });

        if let Some(preflight) = &self.preflight {
            ui.add_space(SPACE_SM);
            // Dos columnas con margen interno de 6 px por tarjeta y separación
            // SPACE_SM: el ancho debe caber exactamente sin recortar la derecha.
            let col_width = ((column_width - SPACE_SM - 24.0) / 2.0).max(120.0);
            egui::Grid::new("welcome-health-grid")
                .num_columns(2)
                .spacing(egui::vec2(SPACE_SM, SPACE_SM))
                .show(ui, |ui| {
                    for (index, check) in preflight.checks.iter().enumerate() {
                        ui.push_id(("welcome-health", index), |ui| {
                            let (icon, badge, color) = if check.ok {
                                (
                                    egui_phosphor::regular::CHECK_CIRCLE,
                                    "OK",
                                    palette().running,
                                )
                            } else if check.required {
                                (egui_phosphor::regular::X_CIRCLE, "FALLO", palette().err)
                            } else {
                                (egui_phosphor::regular::WARNING, "WARN", palette().warn)
                            };
                            egui::Frame::new()
                                .fill(palette().panel_fill)
                                .stroke(egui::Stroke::new(1.0, palette().border))
                                .corner_radius(egui::CornerRadius::same(RADIUS_SM))
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    ui.set_width(col_width);
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(icon).color(color));
                                        ui.label(
                                            egui::RichText::new(badge)
                                                .strong()
                                                .small()
                                                .color(color),
                                        );
                                        ui.vertical(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&check.name)
                                                        .strong()
                                                        .small(),
                                                )
                                                .truncate(),
                                            );
                                            ui.label(
                                                egui::RichText::new(&check.detail)
                                                    .small()
                                                    .color(palette().muted),
                                            );
                                        });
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
            ui.add_space(SPACE_SM);
            ui.label(egui::RichText::new("Comprobando requisitos…").color(palette().muted));
        }
        ui.add_space(SPACE_SM);
        egui::Frame::new()
            .fill(palette().panel_fill)
            .stroke(egui::Stroke::new(1.0, palette().border))
            .corner_radius(egui::CornerRadius::same(RADIUS_SM))
            .inner_margin(egui::Margin::same(SPACE_SM as i8))
            .show(ui, |ui| {
                ui.set_min_width((column_width - SPACE_LG).max(220.0));
                ui.strong("Workspace");
                ui.label(
                    egui::RichText::new(self.home.display().to_string())
                        .small()
                        .color(palette().muted),
                );
            });
        ui.add_space(SPACE_SM);
        if ui
            .button(format!(
                "{}  Actualizar comprobaciones",
                egui_phosphor::regular::ARROWS_CLOCKWISE
            ))
            .clicked()
        {
            self.refresh_preflight();
        }
    }
}

//! Vista de ajustes del frontend nativo.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Configuración y comprobaciones del entorno; no mezcla archivos de laboratorio.
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Ajustes");
            ui.separator();

            ui.heading("Apariencia");
            let resolved = self.resolved_theme(ui.ctx());
            ui.label(
                egui::RichText::new(format!("Tema activo: {}", resolved.name)).strong(),
            );
            egui::ComboBox::from_id_salt("settings-theme")
                .selected_text(resolved.name.clone())
                .width(280.0)
                .show_ui(ui, |ui| {
                    let catalog = theme_catalog(&self.custom_themes);
                    for (id, name) in catalog {
                        let selected = self.theme_id == id;
                        if ui.selectable_label(selected, name).clicked() {
                            let ctx = ui.ctx().clone();
                            self.choose_theme(&id, &ctx);
                        }
                    }
                });
            if resolved.system {
                ui.label(
                    egui::RichText::new(
                        "Sigue automáticamente el modo claro u oscuro del sistema operativo.",
                    )
                    .small()
                    .color(palette().muted),
                );
            }
            if resolved.missing {
                ui.label(
                    egui::RichText::new(format!(
                        "El tema guardado «{}» no existe; se está usando el tema oscuro.",
                        self.theme_id
                    ))
                    .small()
                    .color(palette().err),
                );
            }

            ui.add_space(SPACE_SM);
            let mut accent_color =
                accent_from_setting(&self.theme_accent).unwrap_or(resolved.palette.accent);
            ui.horizontal(|ui| {
                ui.label("Color de acento:");
                let mut rgb = [
                    accent_color.r(),
                    accent_color.g(),
                    accent_color.b(),
                ];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    let ctx = ui.ctx().clone();
                    let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                    self.choose_accent(&hex, &ctx);
                    accent_color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                }
                ui.label(
                    egui::RichText::new(if self.theme_accent.is_empty() {
                        format!(
                            "Predeterminado del tema ({})",
                            color_to_hex(resolved.palette.accent)
                        )
                    } else {
                        self.theme_accent.clone()
                    })
                    .monospace(),
                );
                if !self.theme_accent.is_empty()
                    && ui.button("Usar acento del tema").clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.reset_accent(&ctx);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Preajustes:").small().color(palette().muted));
                for (hex, label) in [
                    ("#38BDF8", "Cian"),
                    ("#2563EB", "Azul"),
                    ("#16A34A", "Verde"),
                    ("#9333EA", "Violeta"),
                    ("#DB2777", "Rosa"),
                    ("#EA580C", "Naranja"),
                    ("#CA8A04", "Ámbar"),
                    ("#DC2626", "Rojo"),
                ] {
                    let swatch = parse_hex_color(hex).unwrap_or(accent_color);
                    let selected = self.theme_accent.eq_ignore_ascii_case(hex);
                    let response = ui.add(
                        egui::Button::new("")
                            .fill(swatch)
                            .min_size(egui::vec2(20.0, 20.0))
                            .stroke(if selected {
                                egui::Stroke::new(2.0, palette().text)
                            } else {
                                egui::Stroke::new(1.0, palette().border)
                            }),
                    );
                    if response.on_hover_text(label).clicked() {
                        let ctx = ui.ctx().clone();
                        self.choose_accent(hex, &ctx);
                    }
                }
            });

            ui.add_space(SPACE_MD);
            ui.heading("Colores por tipo de cable");
            ui.label(
                egui::RichText::new(
                    "Se aplican a los enlaces en la topología y en el plano 2D realista.",
                )
                .small()
                .color(palette().muted),
            );
            for medium in crate::protocol::CableMedium::ALL {
                ui.horizontal(|ui| {
                    ui.label(crate::realistic::cable_spec(medium).label);
                    let mut color = self.cable_color(medium);
                    if ui.color_edit_button_srgba(&mut color).changed() {
                        self.set_cable_color(medium, color);
                    }
                });
            }
            if ui.button("Restaurar colores por defecto").clicked() {
                self.reset_cable_colors();
            }

            ui.add_space(SPACE_SM);
            ui.label(
                egui::RichText::new("Vista previa")
                    .small()
                    .color(palette().muted),
            );
            ui.horizontal_wrapped(|ui| {
                let previews = [
                    (
                        "Cabecera",
                        resolved.palette.header_fill,
                        resolved.palette.header_text,
                    ),
                    (
                        "Ribbon",
                        resolved.palette.ribbon_fill,
                        resolved.palette.text,
                    ),
                    (
                        "Panel",
                        resolved.palette.panel_fill,
                        resolved.palette.text,
                    ),
                    (
                        "Lienzo",
                        resolved.palette.canvas_deep,
                        resolved.palette.empty_text,
                    ),
                    (
                        "Estado",
                        resolved.palette.status_fill,
                        resolved.palette.header_text,
                    ),
                    (
                        "Acento",
                        resolved.palette.accent,
                        resolved.palette.header_text,
                    ),
                ];
                for (label, fill, text) in previews {
                    egui::Frame::new()
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.0, resolved.palette.border))
                        .corner_radius(egui::CornerRadius::same(RADIUS_SM))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(label).small().color(text));
                        });
                }
            });

            ui.add_space(SPACE_SM);
            ui.label(format!(
                "Temas personalizados: {} cargados desde {}",
                self.custom_themes.len(),
                custom_themes_dir(&self.home).display()
            ));
            if ui.button("Recargar temas personalizados").clicked() {
                self.reload_custom_themes();
            }
            for error in self.custom_theme_errors.clone() {
                ui.label(
                    egui::RichText::new(format!("Aviso: {error}"))
                        .small()
                        .color(palette().err),
                );
            }
            ui.label(
                egui::RichText::new(
                    "Añade archivos JSON en <home>/temas con «id», «name», «dark» (o «base») y «colors» con códigos #RRGGBB.",
                )
                .small()
                .color(palette().muted),
            );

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
                    .color(if res.all_required_ok { palette().accent } else { palette().err }),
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
                                    .color(if check.ok { palette().accent } else if check.required { palette().err } else { palette().warn }),
                            );
                            ui.label(&check.name);
                            ui.label(if check.required { "sí" } else { "no" });
                            ui.label(egui::RichText::new(&check.detail).small());
                            ui.end_row();
                        }
                    });
            } else {
                ui.label(egui::RichText::new("Comprobando requisitos…").color(palette().muted));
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

//! Indicadores globales de conexión y estado del laboratorio.

use super::*;
use eframe::egui;
use egui::containers::menu::MenuButton;
use egui::Popup;

/// Ancho reservado a los controles fijos de la derecha (tema, zoom, versión y
/// carpeta) para que la ayuda contextual nunca se solape con ellos.
const STATUS_RIGHT_RESERVED: f32 = 430.0;

/// Convierte un porcentaje de zoom escrito por el usuario en un factor válido.
///
/// Acepta coma o punto decimal y porcentajes entre 25 % y 400 %.
pub(in crate::native) fn parse_zoom_percent(raw: &str) -> Option<f32> {
    let cleaned = raw.trim().trim_end_matches('%').trim().replace(',', ".");
    let value: f32 = cleaned.parse().ok()?;
    if !value.is_finite() || !(25.0..=400.0).contains(&value) {
        return None;
    }
    Some(value / 100.0)
}

impl NativeApp {
    /// Dibuja la barra de estado reservando un bloque fijo a la derecha y
    /// truncando la ayuda contextual en el espacio restante.
    pub(super) fn show_status_bar(&mut self, ui: &mut egui::Ui) {
        self.status_hint = help::latest_hint(ui.ctx());
        let zoom = self.active_canvas_zoom();
        let total_width = ui.available_width();
        let right_width = STATUS_RIGHT_RESERVED.min(total_width * 0.55);
        let left_width = (total_width - right_width - 12.0).max(80.0);
        let row_height = ui.available_height().max(18.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_width, row_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(left_width);
                    self.show_status_left(ui);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.show_status_right(ui, zoom);
            });
        });
    }

    fn show_status_left(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.x = 6.0;
        let connected = self.api_connected;
        ui.label(
            egui::RichText::new(egui_phosphor::regular::PLUG).color(if connected {
                palette().status_connected_icon
            } else if self.connection_error.is_some() {
                palette().status_error_icon
            } else {
                palette().warn
            }),
        );
        ui.label(
            egui::RichText::new(if connected {
                "Conectado"
            } else if self.connection_error.is_some() || !self.labs_inflight {
                "Sin conexión"
            } else {
                "Conectando…"
            })
            .color(palette().header_text),
        );
        if let Some(lab) = &self.lab_state {
            let running = lab.vms.iter().filter(|vm| vm.state == "running").count();
            ui.separator();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(
                    egui::RichText::new(lab_type_icon(lab.lab_type)).color(palette().header_text),
                );
                ui.label(
                    egui::RichText::new(lab_type_label(lab.lab_type))
                        .monospace()
                        .color(palette().header_text),
                );
            });
            ui.separator();
            ui.label(
                egui::RichText::new(format!("VMs: {running}/{}", lab.vms.len()))
                    .monospace()
                    .color(palette().header_text),
            );
            ui.separator();
            ui.label(
                egui::RichText::new(format!("Bridges: {}", lab.bridges.len()))
                    .monospace()
                    .color(palette().header_text),
            );
        }
        ui.separator();
        if self.help_mode {
            ui.label(egui::RichText::new(egui_phosphor::regular::QUESTION).color(palette().warn));
            ui.label(
                egui::RichText::new("¿Qué es esto? · Esc para salir")
                    .small()
                    .color(palette().header_text),
            );
        } else if let Some(hint) = &self.status_hint {
            ui.label(
                egui::RichText::new(egui_phosphor::regular::INFO)
                    .small()
                    .color(palette().header_muted),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(hint)
                        .small()
                        .color(palette().header_text),
                )
                .truncate(),
            )
            .on_hover_text(hint);
        }
    }

    fn show_status_right(&mut self, ui: &mut egui::Ui, zoom: f32) {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(
            egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                .small()
                .color(palette().header_muted),
        );
        ui.separator();
        let resolved = self.resolved_theme(ui.ctx());
        let theme_button = egui::Button::new(
            egui::RichText::new(format!(
                "{}  {}",
                egui_phosphor::regular::PALETTE,
                shorten_label(&resolved.name, 18)
            ))
            .small()
            .color(palette().header_text),
        )
        .frame(false);
        let (theme_response, _) =
            MenuButton::from_button(theme_button).ui(ui, |ui| self.theme_menu_items(ui));
        help::note(
            ui,
            &theme_response,
            "Elegir el tema de la interfaz (integrados y personalizados)",
        );
        ui.separator();
        self.show_zoom_controls(ui, zoom);
        ui.separator();
        let home_text = self.home.display().to_string();
        ui.label(
            egui::RichText::new(shorten_label(&home_text, 26))
                .small()
                .color(palette().header_muted),
        )
        .on_hover_text(home_text);
    }

    /// Controles de zoom del lienzo activo (`-`, porcentaje clicable con
    /// presets y entrada exacta, `+` y `Ajustar`).
    fn show_zoom_controls(&mut self, ui: &mut egui::Ui, zoom: f32) {
        let fit = ui
            .small_button(egui_phosphor::regular::CROSSHAIR)
            .on_hover_text("Ajustar: restablece 100 % y centra el lienzo (Ctrl+0)");
        if fit.clicked() {
            self.set_active_zoom(1.0, true);
        }
        let plus = ui
            .small_button(egui_phosphor::regular::PLUS)
            .on_hover_text("Acercar (Ctrl++)");
        if plus.clicked() {
            self.set_active_zoom((zoom * 1.15).min(4.0), false);
        }
        let label = ui
            .add(
                egui::Button::new(
                    egui::RichText::new(format!("{:>3.0}%", zoom * 100.0))
                        .monospace()
                        .color(palette().header_text),
                )
                .frame(false),
            )
            .on_hover_text("Haz clic para elegir un porcentaje de zoom exacto");
        let minus = ui
            .small_button(egui_phosphor::regular::MINUS)
            .on_hover_text("Alejar (Ctrl+-)");
        if minus.clicked() {
            self.set_active_zoom((zoom * 0.85).max(0.25), false);
        }
        ui.label(
            egui::RichText::new("Zoom:")
                .small()
                .color(palette().header_text),
        );
        if label.clicked() {
            self.zoom_input = format!("{:.0}", zoom * 100.0);
        }
        let mut chosen: Option<(f32, bool)> = None;
        Popup::from_toggle_button_response(&label)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(190.0);
                ui.label(egui::RichText::new("Zoom del lienzo").strong());
                ui.horizontal_wrapped(|ui| {
                    for percent in [25u32, 50, 75, 100, 150, 200] {
                        if ui.button(format!("{percent}%")).clicked() {
                            chosen = Some((percent as f32 / 100.0, false));
                            ui.close();
                        }
                    }
                    if ui
                        .button("Ajustar")
                        .on_hover_text("Restablece el 100 % y centra el lienzo")
                        .clicked()
                    {
                        chosen = Some((1.0, true));
                        ui.close();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Porcentaje:");
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.zoom_input)
                            .desired_width(64.0)
                            .hint_text("100"),
                    );
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Aplicar").clicked() || enter {
                        match parse_zoom_percent(&self.zoom_input) {
                            Some(value) => {
                                chosen = Some((value, false));
                                ui.close();
                            }
                            None => {
                                self.toast(
                                    "Introduce un porcentaje de zoom entre 25 % y 400 %",
                                    true,
                                );
                            }
                        }
                    }
                });
            });
        if let Some((value, reset_pan)) = chosen {
            self.set_active_zoom(value, reset_pan);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_zoom_percent;

    #[test]
    fn porcentaje_de_zoom_acepta_coma_punto_y_rango() {
        assert_eq!(parse_zoom_percent("100"), Some(1.0));
        assert_eq!(parse_zoom_percent(" 150 % "), Some(1.5));
        assert_eq!(parse_zoom_percent("75,5"), Some(0.755));
        assert_eq!(parse_zoom_percent("24"), None);
        assert_eq!(parse_zoom_percent("401"), None);
        assert_eq!(parse_zoom_percent("abc"), None);
    }
}

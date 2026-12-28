//! Indicadores globales de conexión y estado del laboratorio.

use super::*;
use eframe::egui;
use egui::containers::menu::MenuButton;

impl NativeApp {
    pub(super) fn show_status_bar(&mut self, ui: &mut egui::Ui) {
        self.status_hint = help::latest_hint(ui.ctx());
        let zoom = if self.bottom_drawer_visible && self.drawer_tab == DrawerTab::Hood {
            self.hood_zoom
        } else {
            self.topo_zoom
        };
        ui.horizontal(|ui| {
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
                        egui::RichText::new(lab_type_icon(lab.lab_type))
                            .color(palette().header_text),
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
                ui.separator();
                ui.label(
                    egui::RichText::new(format!(
                        "Interfaces veth: {}",
                        lab.interfaces
                            .iter()
                            .filter(|iface| iface.kind == "veth")
                            .count()
                    ))
                    .monospace()
                    .color(palette().header_text),
                );
            }
            if self.help_mode {
                ui.separator();
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::QUESTION)
                        .color(palette().warn),
                );
                ui.label(
                    egui::RichText::new(
                        "Modo ¿Qué es esto?: haz clic en un botón o panel para ver su descripción (Esc para salir)",
                    )
                    .color(palette().header_text),
                );
            } else if let Some(hint) = &self.status_hint {
                ui.separator();
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::INFO)
                        .color(palette().header_muted),
                );
                ui.label(
                    egui::RichText::new(hint)
                        .small()
                        .color(palette().header_text),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                        shorten_label(&resolved.name, 22)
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
                ui.label(
                    egui::RichText::new(format!("Zoom: {:>3.0}%", zoom * 100.0))
                        .monospace()
                        .color(palette().header_text),
                );
                ui.separator();
                let home_text = self.home.display().to_string();
                ui.label(
                    egui::RichText::new(shorten_label(&home_text, 42))
                        .small()
                        .color(palette().header_muted),
                )
                .on_hover_text(home_text);
            });
        });
    }
}

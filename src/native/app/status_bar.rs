//! Indicadores globales de conexión y estado del laboratorio.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_status_bar(&self, ui: &mut egui::Ui) {
        let zoom = if self.bottom_drawer_visible && self.drawer_tab == DrawerTab::Hood {
            self.hood_zoom
        } else {
            self.topo_zoom
        };
        ui.horizontal(|ui| {
            let connected = self.api_connected;
            ui.label(
                egui::RichText::new(egui_phosphor::regular::PLUG).color(if connected {
                    egui::Color32::from_rgb(125, 211, 252)
                } else if self.connection_error.is_some() {
                    egui::Color32::from_rgb(254, 202, 202)
                } else {
                    WARN_COLOR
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
                .color(HEADER_TEXT),
            );
            if let Some(lab) = &self.lab_state {
                let running = lab.vms.iter().filter(|vm| vm.state == "running").count();
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("VMs: {running}/{}", lab.vms.len()))
                        .monospace()
                        .color(HEADER_TEXT),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Bridges: {}", lab.bridges.len()))
                        .monospace()
                        .color(HEADER_TEXT),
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
                    .color(HEADER_TEXT),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .small()
                        .color(HEADER_MUTED),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Zoom: {:>3.0}%", zoom * 100.0))
                        .monospace()
                        .color(HEADER_TEXT),
                );
                ui.separator();
                let home_text = self.home.display().to_string();
                ui.label(
                    egui::RichText::new(shorten_label(&home_text, 42))
                        .small()
                        .color(HEADER_MUTED),
                )
                .on_hover_text(home_text);
            });
        });
    }
}

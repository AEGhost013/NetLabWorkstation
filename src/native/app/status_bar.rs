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
                    OK_COLOR
                } else if self.connection_error.is_some() {
                    ERR_COLOR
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
                .color(egui::Color32::WHITE),
            );
            if let Some(lab) = &self.lab_state {
                let running = lab.vms.iter().filter(|vm| vm.state == "running").count();
                ui.separator();
                ui.label(format!("VMs: {running}/{}", lab.vms.len()));
                ui.separator();
                ui.label(format!("Bridges: {}", lab.bridges.len()));
                ui.separator();
                ui.label(format!(
                    "Interfaces veth: {}",
                    lab.interfaces
                        .iter()
                        .filter(|iface| iface.kind == "veth")
                        .count()
                ));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .small()
                        .color(egui::Color32::WHITE),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Zoom: {:.0}%", zoom * 100.0))
                        .small()
                        .color(egui::Color32::WHITE),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(self.home.display().to_string())
                        .small()
                        .color(egui::Color32::WHITE),
                );
            });
        });
    }
}

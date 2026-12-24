//! Explorador del laboratorio actualmente abierto.

use super::*;
use crate::protocol::NodeBackend;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_explorer_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("explorer")
            .resizable(true)
            .default_size(250.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL_FILL)
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(36, 43, 56)))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                let Some(lab) = self.lab_state.clone() else {
                    ui.label(egui::RichText::new("Cargando laboratorio…").color(MUTED));
                    return;
                };
                let name = self
                    .current_lab
                    .as_ref()
                    .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                    .map(|lab| lab.name.clone())
                    .unwrap_or_else(|| lab.lab_id.clone());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.strong(name);
                        ui.label(
                            egui::RichText::new(format!(
                                "{} VM(s) · {} bridge(s)",
                                lab.vms.len(),
                                lab.bridges.len()
                            ))
                            .small()
                            .color(MUTED),
                        );
                    });
                    if ui.small_button("Cambiar").clicked() {
                        self.view = View::Welcome;
                    }
                });
                ui.separator();
                ui.collapsing(format!("NODOS ({})", lab.logical.nodes.len()), |ui| {
                    if lab.logical.nodes.is_empty() {
                        ui.label(egui::RichText::new("Sin nodos lógicos").color(MUTED));
                    }
                    for node in &lab.logical.nodes {
                        let running = node.backend == NodeBackend::Vm
                            && lab
                                .vms
                                .iter()
                                .any(|vm| vm.name == node.ref_name && vm.state == "running");
                        let status = if running {
                            "RUNNING"
                        } else if node.backend == NodeBackend::Vm {
                            "OFF"
                        } else {
                            &node.status
                        };
                        let color = if running || status.eq_ignore_ascii_case("up") {
                            RUNNING_COLOR
                        } else {
                            MUTED
                        };
                        let icon = match node.kind {
                            crate::protocol::NodeKind::Equipment => egui_phosphor::regular::DESKTOP,
                            crate::protocol::NodeKind::Router => {
                                egui_phosphor::regular::SHARE_NETWORK
                            }
                            crate::protocol::NodeKind::Switch => egui_phosphor::regular::BRIDGE,
                            crate::protocol::NodeKind::Internet => egui_phosphor::regular::CLOUD,
                        };
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(icon).color(color));
                            if ui
                                .selectable_label(
                                    self.selected_node.as_deref() == Some(&node.id),
                                    &node.name,
                                )
                                .clicked()
                            {
                                if self.selected_node.as_deref() == Some(&node.id) {
                                    self.selected_node = None;
                                    self.port_pick = None;
                                } else {
                                    self.selected_node = Some(node.id.clone());
                                    self.selected_cable = None;
                                    self.hood_selected = None;
                                }
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {}",
                                    kind_label(node.kind),
                                    status
                                ))
                                .small()
                                .color(color),
                            );
                        });
                    }
                });
                ui.separator();
                ui.collapsing(
                    format!("ENLACES VETH ({})", lab.logical.cables.len()),
                    |ui| {
                        if lab.logical.cables.is_empty() {
                            ui.label(egui::RichText::new("Sin enlaces").color(MUTED));
                        }
                        for cable in &lab.logical.cables {
                            let endpoint_name = |node_id: &str, port_id: &str| {
                                lab.logical
                                    .nodes
                                    .iter()
                                    .find(|node| node.id == node_id)
                                    .map(|node| format!("{} · {}", node.name, port_id))
                                    .unwrap_or_else(|| format!("{node_id} · {port_id}"))
                            };
                            let label = format!(
                                "{} {} {}",
                                egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                                endpoint_name(&cable.a.node, &cable.a.port),
                                endpoint_name(&cable.b.node, &cable.b.port)
                            );
                            if ui
                                .selectable_label(
                                    self.selected_cable.as_deref() == Some(&cable.id),
                                    label,
                                )
                                .clicked()
                            {
                                if self.selected_cable.as_deref() == Some(&cable.id) {
                                    self.selected_cable = None;
                                    self.port_pick = None;
                                } else {
                                    self.selected_cable = Some(cable.id.clone());
                                    self.selected_node = None;
                                    self.hood_selected = None;
                                }
                            }
                        }
                    },
                );
            });
    }
}

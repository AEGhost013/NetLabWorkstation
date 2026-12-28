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
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                let Some(lab) = self.lab_state.clone() else {
                    ui.label(egui::RichText::new("Cargando laboratorio…").color(palette().muted));
                    return;
                };
                let lab_type = lab.lab_type;
                let capabilities = lab_capabilities(lab_type);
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
                                "{} {}",
                                lab_type_icon(lab_type),
                                lab_type_label(lab_type)
                            ))
                            .small()
                            .color(palette().muted),
                        );
                        let inventory =
                            if capabilities.raw_primitives && !capabilities.commercial_equipment {
                                format!(
                                    "{} VM QEMU · {} bridge(s) · {} interfaz(es)",
                                    lab.vms.len(),
                                    lab.bridges.len(),
                                    lab.interfaces.len()
                                )
                            } else {
                                format!("{} VM(s) · {} bridge(s)", lab.vms.len(), lab.bridges.len())
                            };
                        ui.label(
                            egui::RichText::new(inventory)
                                .small()
                                .color(palette().muted),
                        );
                    });
                    let change = ui.small_button("Cambiar");
                    help::note(ui, &change, "Volver al inicio para cambiar de laboratorio");
                    if help::clicked(
                        ui,
                        &change,
                        "Cambiar de laboratorio",
                        "Volver al inicio para cambiar de laboratorio",
                        "Cierra la vista del laboratorio actual y vuelve a la pantalla de inicio para elegir o crear otro.",
                    ) {
                        self.view = View::Welcome;
                    }
                });
                ui.separator();
                ui.collapsing(
                    format!("{} ({})", nodes_heading(lab_type), lab.logical.nodes.len()),
                    |ui| {
                        if lab.logical.nodes.is_empty() {
                            let empty = if capabilities.commercial_equipment {
                                "Sin equipos"
                            } else {
                                "Sin VMs, bridges ni netns"
                            };
                            ui.label(egui::RichText::new(empty).color(palette().muted));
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
                            let visual = NodeVisual::from_node(node);
                            let color = if let Some(color) = visual.custom_color {
                                color
                            } else if running || status.eq_ignore_ascii_case("up") {
                                palette().running
                            } else {
                                palette().muted
                            };
                            let icon = visual.glyph(node.kind);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(icon).color(color));
                                let row = ui.selectable_label(
                                    self.selected_node.as_deref() == Some(&node.id),
                                    &node.name,
                                );
                                let short = format!("Seleccionar el nodo «{}» en el inspector", node.name);
                                help::note(ui, &row, &short);
                                let details = format!(
                                    "{short}. Vuelve a pulsarlo para deseleccionarlo. El inspector muestra sus datos y acciones."
                                );
                                if help::clicked(ui, &row, &node.name, &short, &details) {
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
                                        node_type_label(lab_type, node.kind, node.backend),
                                        status
                                    ))
                                    .small()
                                    .color(color),
                                );
                            });
                        }
                    },
                );
                ui.separator();
                ui.collapsing(
                    format!("{} ({})", links_heading(lab_type), lab.logical.cables.len()),
                    |ui| {
                        if lab.logical.cables.is_empty() {
                            ui.label(egui::RichText::new("Sin enlaces").color(palette().muted));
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
                            let row = ui.selectable_label(
                                self.selected_cable.as_deref() == Some(&cable.id),
                                label,
                            );
                            let short = "Seleccionar este enlace en el inspector";
                            help::note(ui, &row, short);
                            if help::clicked(
                                ui,
                                &row,
                                "Enlace",
                                short,
                                "Muestra el tipo, las interfaces y las acciones del enlace seleccionado.",
                            ) {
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

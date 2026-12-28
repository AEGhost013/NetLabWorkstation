//! Inspector contextual del nodo, enlace o laboratorio.

use super::*;
use crate::protocol::LabState;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_inspector_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(310.0)
            .frame(
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                if self.selected_node.is_some() || self.selected_cable.is_some() {
                    ui.horizontal(|ui| {
                        if ui.button("← Resumen del lab").clicked() {
                            self.selected_node = None;
                            self.selected_cable = None;
                            self.hood_selected = None;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("✕ Deseleccionar").clicked() {
                                self.selected_node = None;
                                self.selected_cable = None;
                                self.hood_selected = None;
                                self.port_pick = None;
                            }
                        });
                    });
                    ui.separator();
                }
                egui::ScrollArea::vertical()
                    .id_salt("inspector-scroll")
                    .show(ui, |ui| {
                        let Some(lab) = self.lab_state.clone() else {
                            ui.label(
                                egui::RichText::new("Cargando laboratorio…").color(palette().muted),
                            );
                            return;
                        };
                        let show_hood = self.bottom_drawer_visible
                            && self.drawer_tab == DrawerTab::Hood
                            && (self.hood_selected.is_some()
                                || (self.selected_node.is_none() && self.selected_cable.is_none()));
                        if show_hood {
                            self.hood_inspector(ui, &lab);
                        } else if self.selected_node.is_some() || self.selected_cable.is_some() {
                            self.topology_inspector(ui, &lab);
                        } else {
                            self.show_lab_summary(ui, &lab);
                        }
                    });
            });
    }

    fn show_lab_summary(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let name = self
            .current_lab
            .as_ref()
            .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
            .map(|lab| lab.name.clone())
            .unwrap_or_else(|| lab.lab_id.clone());
        let lab_type = lab.lab_type;
        let capabilities = lab_capabilities(lab_type);
        ui.heading("Laboratorio");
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
        let inventory = if capabilities.raw_primitives && !capabilities.commercial_equipment {
            format!(
                "{} VM QEMU · {} bridge(s) · {} interfaz(es) · {} netns",
                lab.vms.len(),
                lab.bridges.len(),
                lab.interfaces.len(),
                lab.logical
                    .nodes
                    .iter()
                    .filter(|node| node.backend == crate::protocol::NodeBackend::Netns)
                    .count()
            )
        } else {
            format!(
                "{} VM(s) · {} bridge(s) · {} interfaz(es)",
                lab.vms.len(),
                lab.bridges.len(),
                lab.interfaces.len()
            )
        };
        ui.label(inventory);
        if capabilities.realistic_tools {
            ui.label(
                egui::RichText::new(realistic_tools_notice())
                    .small()
                    .color(palette().muted),
            );
        }
        ui.separator();
        ui.strong(nodes_title(lab_type));
        if lab.logical.nodes.is_empty() {
            let empty = if capabilities.commercial_equipment {
                "Todavía no hay equipos."
            } else {
                "Todavía no hay VMs, bridges ni netns."
            };
            ui.label(egui::RichText::new(empty).color(palette().muted));
        }
        for node in &lab.logical.nodes {
            let selected = self.selected_node.as_deref() == Some(&node.id);
            let width = ui.available_width();
            if ui
                .add_sized(
                    [width, 26.0],
                    egui::Button::selectable(selected, &node.name),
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
        }
        ui.separator();
        ui.strong(
            if capabilities.raw_primitives && !capabilities.commercial_equipment {
                "Veth y enlaces"
            } else {
                "Enlaces"
            },
        );
        for cable in &lab.logical.cables {
            let label = format!(
                "{} {} {}",
                egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                cable.a.node,
                cable.b.node
            );
            let width = ui.available_width();
            if ui
                .add_sized(
                    [width, 26.0],
                    egui::Button::selectable(
                        self.selected_cable.as_deref() == Some(&cable.id),
                        label,
                    ),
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
    }
}

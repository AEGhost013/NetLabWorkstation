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
                    .fill(PANEL_FILL)
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(36, 43, 56)))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("inspector-scroll")
                    .show(ui, |ui| {
                        let Some(lab) = self.lab_state.clone() else {
                            ui.label(egui::RichText::new("Cargando laboratorio…").color(MUTED));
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
        ui.heading("Laboratorio");
        ui.strong(name);
        ui.label(format!(
            "{} VM(s) · {} bridge(s) · {} interfaz(es)",
            lab.vms.len(),
            lab.bridges.len(),
            lab.interfaces.len()
        ));
        ui.separator();
        ui.strong("Nodos");
        if lab.logical.nodes.is_empty() {
            ui.label(egui::RichText::new("Todavía no hay nodos.").color(MUTED));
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
                self.selected_node = Some(node.id.clone());
                self.selected_cable = None;
                self.hood_selected = None;
            }
        }
        ui.separator();
        ui.strong("Enlaces");
        for cable in &lab.logical.cables {
            let label = format!("{} ↔ {}", cable.a.node, cable.b.node);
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
                self.selected_cable = Some(cable.id.clone());
                self.selected_node = None;
                self.hood_selected = None;
            }
        }
    }
}

//! Pestañas de documento y ribbon contextual.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_document_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for view in View::DOCUMENTS {
                let enabled =
                    matches!(view, View::Welcome | View::Resources) || self.current_lab.is_some();
                let label = if view == View::Topology {
                    self.current_lab
                        .as_ref()
                        .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                        .map(|lab| format!("Topología: {}", lab.name))
                        .unwrap_or_else(|| "Topología".to_string())
                } else {
                    view.label().to_string()
                };
                if ui
                    .add_enabled(enabled, egui::Button::selectable(self.view == view, label))
                    .clicked()
                {
                    self.view = view;
                }
            }
            if matches!(self.view, View::Plugins | View::Settings) {
                ui.separator();
                ui.label(
                    egui::RichText::new(self.view.label())
                        .color(WARN_COLOR)
                        .small(),
                );
                if ui.small_button("Volver al espacio de trabajo").clicked() {
                    self.view = if self.current_lab.is_some() {
                        View::Topology
                    } else {
                        View::Welcome
                    };
                }
            }
        });
    }

    pub(super) fn show_ribbon(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for tab in RibbonTab::ALL {
                if ui
                    .selectable_label(self.ribbon_tab == tab, tab.label())
                    .clicked()
                {
                    self.ribbon_tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = if self.ribbon_collapsed {
                    "Expandir"
                } else {
                    "Contraer"
                };
                if ui.small_button(text).clicked() {
                    self.ribbon_collapsed = !self.ribbon_collapsed;
                }
            });
        });
        if self.ribbon_collapsed {
            return;
        }
        ui.separator();
        ui.horizontal(|ui| match self.ribbon_tab {
            RibbonTab::Home => self.ribbon_home(ui),
            RibbonTab::Topology => self.ribbon_topology(ui),
            RibbonTab::Simulation => self.ribbon_simulation(ui),
            RibbonTab::Diagnostics => self.ribbon_diagnostics(ui),
            RibbonTab::View => self.ribbon_view(ui),
        });
    }

    fn ribbon_home(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Laboratorio", |ui| {
            if ui.button("Nuevo laboratorio").clicked() {
                self.new_lab_name.clear();
                self.show_new_lab = true;
            }
            if ui.button("Importar JSON").clicked() {
                self.view = View::Resources;
            }
        });
        ui.separator();
        Self::ribbon_group(ui, "Dispositivos y enlaces", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Nueva VM").clicked() {
                    self.open_vm_form();
                }
                if ui.button("Nuevo nodo").clicked() {
                    self.open_node_form();
                }
            });
        });
        ui.separator();
        Self::ribbon_group(ui, "Espacio de trabajo", |ui| {
            if ui.button("Inicio").clicked() {
                self.view = View::Welcome;
            }
            if ui
                .add_enabled(self.current_lab.is_some(), egui::Button::new("Máquinas"))
                .clicked()
            {
                self.view = View::Machines;
            }
        });
    }

    fn ribbon_topology(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Dispositivos y enlaces", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Nuevo nodo").clicked() {
                    self.open_node_form();
                }
                if ui.button("Nuevo bridge").clicked() {
                    self.bridge_name.clear();
                    self.show_new_bridge = true;
                }
                if ui.button("Nuevo veth").clicked() {
                    self.link_name.clear();
                    self.link_peer.clear();
                    self.show_new_link = true;
                }
                if ui.button("Nueva VLAN").clicked() {
                    self.vlan_parent = self
                        .lab_state
                        .as_ref()
                        .and_then(|lab| lab.interfaces.first())
                        .map(|iface| iface.name.clone())
                        .unwrap_or_default();
                    self.vlan_id = 10;
                    self.show_new_vlan = true;
                }
            });
        });
        ui.separator();
        Self::ribbon_group(ui, "Lienzo", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Topología").clicked() {
                    self.view = View::Topology;
                }
                if ui.button("Recursos").clicked() {
                    self.view = View::Resources;
                }
            });
        });
    }

    fn ribbon_simulation(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Simulación", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Iniciar todas").clicked() {
                    self.run_all_vms("start");
                }
                if ui.button("Detener todas").clicked() {
                    self.run_all_vms("stop");
                }
                if ui.button("Máquinas").clicked() {
                    self.view = View::Machines;
                }
            });
        });
        ui.separator();
        Self::ribbon_group(ui, "Terminal", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Abrir terminal").clicked() {
                    self.drawer_tab = DrawerTab::Terminal;
                    self.bottom_drawer_visible = true;
                    let ctx = ui.ctx().clone();
                    self.open_lab_shell(&ctx);
                }
            });
        });
    }

    fn ribbon_diagnostics(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Herramientas", |ui| {
            if ui.button("Preflight").clicked() {
                self.refresh_preflight();
                self.view = View::Settings;
            }
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ui.button("Auditoría").clicked() {
                    self.drawer_tab = DrawerTab::Audit;
                    self.bottom_drawer_visible = true;
                }
                if ui.button("Bajo el capó").clicked() {
                    self.drawer_tab = DrawerTab::Hood;
                    self.bottom_drawer_visible = true;
                }
            });
        });
        ui.separator();
        Self::ribbon_group(ui, "Extensiones", |ui| {
            if ui.button("Plugins").clicked() {
                self.view = View::Plugins;
            }
        });
    }

    fn ribbon_view(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Espacio de trabajo", |ui| {
            ui.checkbox(&mut self.explorer_visible, "Explorador");
            ui.checkbox(&mut self.inspector_visible, "Inspector");
            ui.checkbox(&mut self.bottom_drawer_visible, "Cajón inferior");
        });
        ui.separator();
        Self::ribbon_group(ui, "Presentación", |ui| {
            let text = if self.ribbon_collapsed {
                "Expandir ribbon"
            } else {
                "Colapsar ribbon"
            };
            if ui.button(text).clicked() {
                self.ribbon_collapsed = !self.ribbon_collapsed;
            }
            if ui.button("Inicio").clicked() {
                self.view = View::Welcome;
            }
        });
    }

    fn ribbon_group(ui: &mut egui::Ui, title: &str, add_controls: impl FnOnce(&mut egui::Ui)) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| add_controls(ui));
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(title).small().color(MUTED));
            });
        });
    }

    fn lab_ready(&self) -> bool {
        self.current_lab.is_some() && self.lab_state.is_some()
    }
}

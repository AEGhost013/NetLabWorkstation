//! Cajón inferior con herramientas simultáneas al espacio de trabajo.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_bottom_drawer(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("bottom_drawer")
            .resizable(true)
            .default_size(180.0)
            .min_size(90.0)
            .frame(
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for tab in DrawerTab::ALL {
                        if ui
                            .selectable_label(self.drawer_tab == tab, tab.label())
                            .clicked()
                        {
                            self.drawer_tab = tab;
                            if tab == DrawerTab::Hood {
                                self.selected_node = None;
                                self.selected_cable = None;
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Cerrar").clicked() {
                            self.bottom_drawer_visible = false;
                        }
                    });
                });
                ui.separator();
                match self.drawer_tab {
                    DrawerTab::Terminal => self.view_terminal(ui),
                    DrawerTab::Audit => self.view_audit(ui),
                    DrawerTab::Hood => self.view_hood(ui),
                    DrawerTab::Budget => self.realistic_budget_panel(ui),
                }
            });
    }
}

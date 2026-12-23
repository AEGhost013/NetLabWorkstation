//! Barra de menús y comandos globales.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_menu_bar(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Archivo", |ui| {
            if ui.button("Inicio\tCtrl+H").clicked() {
                self.view = View::Welcome;
                ui.close();
            }
            if ui.button("Nuevo laboratorio…\tCtrl+N").clicked() {
                self.new_lab_name.clear();
                self.show_new_lab = true;
                ui.close();
            }
            if ui.button("Importar laboratorio…").clicked() {
                self.view = View::Resources;
                ui.close();
            }
            if ui
                .add_enabled(
                    self.current_lab.is_some(),
                    egui::Button::new("Exportar laboratorio…"),
                )
                .clicked()
            {
                self.view = View::Resources;
                ui.close();
            }
            ui.separator();
            if ui.button("Salir").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                ui.close();
            }
        });
        ui.menu_button("Edición", |ui| {
            if ui.button("Preferencias / Ajustes…\tCtrl+,").clicked() {
                self.view = View::Settings;
                ui.close();
            }
        });
        ui.menu_button("Ver", |ui| {
            ui.checkbox(
                &mut self.explorer_visible,
                "Explorador del laboratorio\tCtrl+B",
            );
            ui.checkbox(&mut self.inspector_visible, "Inspector\tCtrl+I");
            ui.checkbox(&mut self.bottom_drawer_visible, "Cajón inferior\tCtrl+J");
            let mut collapsed = self.ribbon_collapsed;
            if ui
                .checkbox(&mut collapsed, "Colapsar ribbon\tCtrl+F1")
                .changed()
            {
                self.ribbon_collapsed = collapsed;
            }
        });
        ui.menu_button("Laboratorio", |ui| {
            ui.add_enabled_ui(self.current_lab.is_some(), |ui| {
                if ui.button("Iniciar todas las VMs\tF5").clicked() {
                    self.run_all_vms("start");
                    ui.close();
                }
                if ui.button("Detener todas las VMs\tShift+F5").clicked() {
                    self.run_all_vms("stop");
                    ui.close();
                }
                ui.separator();
                if ui.button("Refrescar estado").clicked() {
                    self.refresh_labs();
                    self.refresh_state();
                    ui.close();
                }
                if ui.button("Validar entorno").clicked() {
                    self.refresh_preflight();
                    ui.close();
                }
            });
        });
        ui.menu_button("Herramientas", |ui| {
            ui.add_enabled_ui(self.current_lab.is_some(), |ui| {
                if ui.button("Terminal").clicked() {
                    self.drawer_tab = DrawerTab::Terminal;
                    self.bottom_drawer_visible = true;
                    ui.close();
                }
                if ui.button("Auditoría").clicked() {
                    self.drawer_tab = DrawerTab::Audit;
                    self.bottom_drawer_visible = true;
                    ui.close();
                }
                if ui.button("Bajo el capó").clicked() {
                    self.drawer_tab = DrawerTab::Hood;
                    self.bottom_drawer_visible = true;
                    ui.close();
                }
            });
            if ui.button("Gestor de plugins…").clicked() {
                self.view = View::Plugins;
                ui.close();
            }
        });
        ui.menu_button("Ayuda", |ui| {
            if ui.button("Atajos de teclado").clicked() {
                self.show_shortcuts = true;
                ui.close();
            }
            if ui.button("Acerca de").clicked() {
                self.show_about = true;
                ui.close();
            }
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let active = self
                .current_lab
                .as_ref()
                .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                .map(|lab| lab.name.as_str())
                .unwrap_or("Sin laboratorio activo");
            ui.label(egui::RichText::new(active).small().color(MUTED));
        });
    }
}

//! Barra de título azul y menús «Archivo» / «Ayuda» de la cabecera Office 2013.

use super::*;
use eframe::egui;
use egui::containers::menu::MenuButton;

impl NativeApp {
    /// Fila superior de la cabecera: acciones rápidas, título y estado de conexión.
    pub(super) fn show_title_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(SPACE_XS);
        if header_icon_button(ui, egui_phosphor::regular::HOUSE, "Inicio (Ctrl+H)") {
            self.view = View::Welcome;
        }
        if header_icon_button(
            ui,
            egui_phosphor::regular::PLUS,
            "Nuevo laboratorio (Ctrl+N)",
        ) {
            self.new_lab_name.clear();
            self.show_new_lab = true;
        }
        if header_icon_button(
            ui,
            egui_phosphor::regular::ARROWS_CLOCKWISE,
            "Refrescar laboratorios y estado",
        ) {
            self.refresh_labs();
            self.refresh_state();
        }
        ui.add_space(SPACE_SM);

        ui.label(
            egui::RichText::new("NetLab Workstation")
                .strong()
                .size(14.0)
                .color(HEADER_TEXT),
        );
        let active_lab = self
            .current_lab
            .as_ref()
            .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
            .map(|lab| lab.name.clone());
        if let Some(name) = active_lab {
            ui.label(
                egui::RichText::new(format!("— {}", shorten_label(&name, 36)))
                    .size(13.0)
                    .color(HEADER_MUTED),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(SPACE_SM);
            let (text, color) = if self.api_connected {
                ("Conectado", RUNNING_COLOR)
            } else if self.connection_error.is_some() || !self.labs_inflight {
                ("Sin conexión", ERR_COLOR)
            } else {
                ("Conectando…", WARN_COLOR)
            };
            ui.label(egui::RichText::new(text).small().color(HEADER_MUTED));
            ui.label(
                egui::RichText::new(egui_phosphor::regular::PLUG)
                    .small()
                    .color(color),
            );
        });
    }

    /// Pestaña «Archivo» (estilo backstage simplificado) en la fila de pestañas.
    pub(super) fn show_file_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new("Archivo")
                .strong()
                .size(13.0)
                .color(HEADER_TEXT),
        )
        .fill(HEADER_DARK)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADIUS_SM));
        MenuButton::from_button(button).ui(ui, |ui| {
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
                .on_disabled_hover_text("Abre un laboratorio para poder exportarlo")
                .clicked()
            {
                self.open_resource_export_dialog();
                ui.close();
            }
            ui.separator();
            if ui.button("Recursos…\tCtrl+R").clicked() {
                self.view = View::Resources;
                ui.close();
            }
            ui.separator();
            if ui.button("Preferencias / Ajustes…\tCtrl+,").clicked() {
                self.view = View::Settings;
                ui.close();
            }
            ui.separator();
            if ui.button("Salir").clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                ui.close();
            }
        });
    }

    /// Menú «Ayuda» alineado a la derecha de las pestañas del ribbon.
    pub(super) fn show_help_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new(format!("{}  Ayuda", egui_phosphor::regular::QUESTION))
                .size(12.0)
                .color(HEADER_TEXT),
        )
        .frame(false);
        MenuButton::from_button(button).ui(ui, |ui| {
            if ui.button("Atajos de teclado").clicked() {
                self.show_shortcuts = true;
                ui.close();
            }
            if ui.button("Acerca de NetLab Workstation").clicked() {
                self.show_about = true;
                ui.close();
            }
        });
    }
}

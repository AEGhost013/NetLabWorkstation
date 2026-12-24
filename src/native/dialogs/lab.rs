//! Alta de laboratorio.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_new_lab(&mut self, ctx: &egui::Context) {
        if !self.show_new_lab {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut name = self.new_lab_name.clone();
        egui::Window::new("Nuevo laboratorio")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Nombre del laboratorio");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .desired_width(320.0)
                        .hint_text("Prácticas de enrutamiento"),
                );
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.add_space(SPACE_SM);
                let can_create = !name.trim().is_empty();
                ui.horizontal(|ui| {
                    let create = ui
                        .add_enabled(can_create, egui::Button::new("Crear").fill(PRIMARY_BUTTON))
                        .on_disabled_hover_text("Escribe un nombre para el laboratorio");
                    if create.clicked() {
                        submit = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
            });
        self.new_lab_name = name.clone();
        if submit && !name.trim().is_empty() {
            let n = name.trim().to_string();
            self.spawn_action("Crear laboratorio", move |c| {
                let lab = c.create_lab(&n)?;
                Ok(format!("{} · {}", lab.name, lab.id))
            });
            self.refresh_labs();
            self.show_new_lab = false;
            self.new_lab_name.clear();
        } else if !open || cancel {
            self.show_new_lab = false;
        }
    }
}

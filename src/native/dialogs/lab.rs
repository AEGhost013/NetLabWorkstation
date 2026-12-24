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
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(!name.trim().is_empty(), egui::Button::new("Crear"))
                        .clicked()
                    {
                        submit = true;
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
        } else if !open {
            self.show_new_lab = false;
        }
    }
}

//! Diálogo común de confirmación de acciones destructivas.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_confirm(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.confirm.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut confirm = false;
        let action_label = dialog.action_label();
        egui::Window::new(&dialog.title)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(&dialog.text);
                if dialog.ask_keep_disk {
                    ui.add_space(SPACE_XS);
                    ui.checkbox(&mut dialog.keep_disk, "Conservar disco qcow2");
                }
                ui.add_space(SPACE_MD);
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, action_label).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                });
            });
        if confirm {
            self.confirm = Some(dialog);
            self.execute_confirm();
        } else if open && !cancel {
            self.confirm = Some(dialog);
        }
    }
}

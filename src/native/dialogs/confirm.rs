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
        egui::Window::new(&dialog.title)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(&dialog.text);
                if dialog.ask_keep_disk {
                    ui.checkbox(&mut dialog.keep_disk, "Conservar disco qcow2");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Confirmar").clicked() {
                        confirm = true;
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

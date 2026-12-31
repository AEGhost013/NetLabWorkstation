//! Diálogo común de confirmación de acciones destructivas.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(in crate::native) fn dialog_confirm(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.confirm.take() else {
            return;
        };
        let mut cancel = false;
        let mut confirm = false;
        let action_label = dialog.action_label();
        let modal = egui::Modal::new(egui::Id::unique("confirm-dialog")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading(&dialog.title);
            ui.add_space(SPACE_SM);
            ui.label(&dialog.text);
            if dialog.ask_keep_disk {
                ui.add_space(SPACE_XS);
                ui.checkbox(&mut dialog.keep_disk, "Conservar disco qcow2");
            }
            ui.add_space(SPACE_MD);
            if escape_pressed(ui) {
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
        } else if !modal.should_close() && !cancel {
            self.confirm = Some(dialog);
        }
    }
}

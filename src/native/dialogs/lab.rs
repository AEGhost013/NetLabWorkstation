//! Alta de laboratorio.

use super::*;
use eframe::egui;

impl NativeApp {
    /// Zona superior del diálogo nuevo laboratorio: foco inicial y Escape.
    pub(super) fn dialog_new_lab(&mut self, ctx: &egui::Context) {
        if !self.show_new_lab {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut name = self.new_lab_name.clone();
        let name_id = egui::Id::unique("new-lab-name");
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
                        .id(name_id)
                        .desired_width(320.0)
                        .hint_text("Prácticas de enrutamiento"),
                );
                if !response.has_focus() && ui.memory(|m| m.focused().is_none()) {
                    response.request_focus();
                }
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.add_space(SPACE_SM);
                let validation = crate::validate::validate_lab_name(&name);
                let can_create = validation.is_ok();
                if name.trim().is_empty() {
                    ui.label(
                        egui::RichText::new("Escribe un nombre para poder crear el laboratorio.")
                            .small()
                            .color(palette().muted),
                    );
                } else if let Err(err) = &validation {
                    ui.label(
                        egui::RichText::new(format!("Nombre inválido: {err}."))
                            .small()
                            .color(palette().err),
                    );
                }
                let hint = validation
                    .as_ref()
                    .err()
                    .map(|err| err.to_string())
                    .unwrap_or_default();
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, "Crear", can_create, &hint);
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.new_lab_name = name.clone();
        if submit && crate::validate::validate_lab_name(&name).is_ok() {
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

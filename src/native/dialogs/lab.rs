//! Alta de laboratorio.
//!
//! Ventana modal con un único campo (nombre). Al confirmar se lanza la acción
//! `create_lab` en segundo plano y se refresca la lista de laboratorios.

use super::*;
use eframe::egui;

impl NativeApp {
    /// Pinta el diálogo «Nuevo laboratorio» si `show_new_lab` está activo.
    ///
    /// El nombre se edita en una copia local (`name`) y solo se guarda en
    /// `self.new_lab_name` al final, para no prestar `self` dentro del cierre
    /// de egui. Acepta Enter en el campo o el botón «Crear» (deshabilitado si
    /// está vacío).
    pub(super) fn dialog_new_lab(&mut self, ctx: &egui::Context) {
        if !self.show_new_lab {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        // Copia local del texto en edición; se sincroniza al final del método.
        let mut name = self.new_lab_name.clone();
        egui::Window::new("Nuevo laboratorio")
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
                // Enter dentro del campo de texto equivale a pulsar «Crear».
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
            // `spawn_action` ejecuta la petición HTTP en un hilo y muestra el
            // resultado; el cierre debe ser `'static`, por eso `n` se mueve.
            self.spawn_action("Crear laboratorio", move |c| {
                let lab = c.create_lab(&n)?;
                Ok(format!("{} · {}", lab.name, lab.id))
            });
            self.refresh_labs();
            self.show_new_lab = false;
            self.new_lab_name.clear();
        } else if !open {
            // Cerrar la ventana con la X descarta el formulario sin crear nada.
            self.show_new_lab = false;
        }
    }
}

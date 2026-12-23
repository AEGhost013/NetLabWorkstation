//! Diálogo común de confirmación de acciones destructivas.
//!
//! `NativeApp::confirm` guarda la petición pendiente (`ConfirmAction`) con su
//! título, texto y opción de conservar el disco qcow2. Este diálogo es el
//! único punto desde el que se invoca `execute_confirm`.

use super::*;
use eframe::egui;

impl NativeApp {
    /// Muestra el diálogo de confirmación pendiente, si lo hay.
    ///
    /// Se extrae la petición con `.take()` para poder prestar `&mut self`
    /// dentro del cierre de egui sin chocar con el préstamo del campo
    /// `confirm`. La petición se devuelve al campo mientras la ventana siga
    /// abierta; al confirmar se llama a `execute_confirm` y al cancelar/cerrar
    /// se descarta.
    pub(super) fn dialog_confirm(&mut self, ctx: &egui::Context) {
        // `let ... else` desempaqueta el `Option`: si es `None` no hay nada
        // que mostrar y se sale sin dibujar ventana.
        let Some(mut dialog) = self.confirm.take() else {
            return;
        };
        // Banderas locales que el cierre de egui rellena; se leen después del
        // `show` para no mutar `self` mientras está prestado por la ventana.
        let mut open = true;
        let mut cancel = false;
        let mut confirm = false;
        theme::modal(&dialog.title)
            .default_width(400.0)
            .open(&mut open)
            .show(ctx, |ui| {
                theme::error_banner(ui, &dialog.text);
                if dialog.ask_keep_disk {
                    // Solo se ofrece conservar el disco cuando la acción
                    // borraría una VM/instantánea con qcow2 asociado.
                    ui.add_space(6.0);
                    ui.checkbox(&mut dialog.keep_disk, "Conservar disco qcow2");
                }
                let (c, ok) = theme::dialog_buttons(ui, "Confirmar", true, true);
                cancel |= c;
                confirm |= ok;
            });
        if confirm {
            // Devolvemos la petición antes de ejecutar para que
            // `execute_confirm` pueda leer `self.confirm` y limpiarlo.
            self.confirm = Some(dialog);
            self.execute_confirm();
        } else if open && !cancel {
            // La ventana sigue abierta y no se ha pulsado Cancelar: se
            // conserva la petición para el siguiente fotograma.
            self.confirm = Some(dialog);
        }
        // Si `cancel` o `!open` se deja `self.confirm` en `None` (descartado).
    }
}

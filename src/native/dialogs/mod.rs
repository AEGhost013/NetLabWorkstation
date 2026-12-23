//! Diálogos modales del frontend nativo: alta de laboratorio/VM/nodo lógico,
//! configuración de router netns, uplink, primitivas L2, instantáneas, ISO y
//! confirmación de acciones destructivas.
//!
//! Cada submódulo amplía `NativeApp` con un método `dialog_*` que se llama en
//! cada fotograma desde [`show_dialogs`]. Los formularios viven en
//! `NativeApp` y los submódulos solo pintan la ventana y lanzan la acción; la
//! construcción/validación pura de la petición está en `forms.rs`.

mod confirm;
mod forms;
mod lab;
mod network;
mod node;
mod vm;

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja todos los diálogos modales activos del frontend nativo.
    ///
    /// Se invoca una vez por fotograma; cada método comprueba si su diálogo
    /// debe mostrarse y, en caso contrario, retorna sin efecto. El orden
    /// determina el apilado de ventanas (los diálogos de confirmación quedan
    /// encima).
    pub(super) fn show_dialogs(&mut self, ctx: &egui::Context) {
        self.dialog_new_lab(ctx);
        self.dialog_new_vm(ctx);
        self.dialog_new_node(ctx);
        self.dialog_router(ctx);
        self.dialog_uplink(ctx);
        self.dialog_l2(ctx);
        self.dialog_snapshots(ctx);
        self.dialog_iso(ctx);
        self.dialog_confirm(ctx);
        self.dialog_shortcuts(ctx);
    }

    /// Modal de ayuda con los atajos de teclado y el mapa de vistas.
    pub(super) fn dialog_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts {
            return;
        }
        let mut open = true;
        theme::modal("Atajos de teclado")
            .default_width(430.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new("Navegación y acciones rápidas")
                        .strong()
                        .color(theme::TEXT),
                );
                ui.add_space(4.0);
                for (keys, desc) in [
                    ("Ctrl+1…0", "Abrir o enfocar una vista en pestaña"),
                    ("Ctrl+Alt+1/2", "Alternar vista de alto nivel / detallada"),
                    ("Ctrl+W", "Cerrar la pestaña activa"),
                    ("Ctrl+Alt+D", "Mostrar u ocultar el panel de detalles"),
                    ("Ctrl+R", "Refrescar laboratorios y estado"),
                    ("Ctrl+N", "Nuevo laboratorio"),
                    ("Ctrl+,", "Abrir Ajustes"),
                    ("F1", "Mostrar u ocultar esta ayuda"),
                    ("Esc", "Cerrar diálogos"),
                ] {
                    ui.horizontal(|ui| {
                        theme::badge(ui, keys, accent_color());
                        ui.label(egui::RichText::new(desc).color(MUTED));
                    });
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                theme::section_title(ui, "Vistas");
                ui.add_space(2.0);
                for view in View::ALL {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{}  {}", view.icon(), view.label()))
                                .strong()
                                .color(TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            theme::badge(ui, &format!("Ctrl+{}", view.shortcut()), accent_color());
                        });
                    });
                    ui.label(
                        egui::RichText::new(view.description())
                            .color(FAINT)
                            .size(11.5),
                    );
                }
            });
        if !open {
            self.show_shortcuts = false;
        }
    }
}

//! Vista de terminal del cajón: shells del laboratorio, host y routers netns.
//!
//! Las consolas seriales de VMs y las pantallas VNC se abren como ventanas
//! flotantes/nativas desde el menú «Ventanas» o desde las vistas de máquinas,
//! Bajo el capó y topología.

use crate::native::app::*;
use crate::native::terminal::draw_terminal_session;
use crate::protocol::*;
use eframe::egui;

impl NativeApp {
    pub(in crate::native) fn view_terminal(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            super::loading_lab(ui);
            return;
        };
        let ctx = ui.ctx().clone();
        ui.heading("Terminales");
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Shell del laboratorio").clicked() {
                self.open_lab_shell(&ctx);
            }
            ui.separator();
            ui.checkbox(
                &mut self.host_confirm,
                "Confirmo abrir shell del HOST (fuera del aislamiento)",
            );
            if ui
                .add_enabled(self.host_confirm, egui::Button::new("Shell del host"))
                .clicked()
            {
                self.open_host_shell(&ctx);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let routers: Vec<String> = lab
                .logical
                .nodes
                .iter()
                .filter(|n| n.backend == NodeBackend::Netns)
                .map(|n| n.ref_name.clone())
                .collect();
            if !routers.is_empty() {
                ui.label("Routers netns:");
                for router in routers {
                    if ui.button(format!("Shell {router}")).clicked() {
                        self.open_router_shell(&ctx, &router);
                    }
                }
            }
        });
        ui.label(
            egui::RichText::new(
                "Las consolas seriales y las pantallas VNC de las VMs (incluidos \
                 routers y switches virtualizados) se abren como ventanas desde \
                 «Ventanas» o desde Máquinas, Bajo el capó y Topología.",
            )
            .color(palette().muted)
            .small(),
        );
        ui.separator();

        let Some(term) = self.terminal.as_ref() else {
            ui.label(
                egui::RichText::new(
                    "Abre un shell del laboratorio, del host o de un router. La pantalla \
                     emula VT/ANSI básico (colores, cursor, pantalla alternativa) y el \
                     teclado se envía al PTY.",
                )
                .color(palette().muted),
            );
            return;
        };
        let close = draw_terminal_session(ui, term, true);
        if close {
            self.close_terminal();
        }
    }
}

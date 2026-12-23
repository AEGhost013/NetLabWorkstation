//! Vista de terminal: shell del lab/host, routers y serial de VMs.

use crate::native::app::*;
use crate::protocol::*;
use eframe::egui::{self, Color32};

impl NativeApp {
    pub(in crate::native) fn view_terminal(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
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
            let running: Vec<String> = lab
                .vms
                .iter()
                .filter(|v| v.state == "running")
                .map(|v| v.name.clone())
                .collect();
            if !running.is_empty() {
                ui.separator();
                ui.label("Serial de VMs:");
                for vm in running {
                    if ui.button(format!("Serial {vm}")).clicked() {
                        self.open_vm_serial_ws(&ctx, &vm);
                    }
                }
            }
        });
        ui.separator();

        let Some(term_info) = self.terminal.as_ref().map(|t| {
            (
                t.title.clone(),
                t.alive.load(std::sync::atomic::Ordering::Relaxed),
                t.output.lock().map(|s| s.clone()).unwrap_or_default(),
            )
        }) else {
            ui.label(
                egui::RichText::new(
                    "Abre un shell o una consola serial. El texto se muestra sin secuencias ANSI \
                     y la entrada se envía por línea (Enter). Para pantalla VNC usa la UI web.",
                )
                .color(MUTED),
            );
            return;
        };
        let (title, alive, output) = term_info;
        ui.horizontal(|ui| {
            ui.strong(&title);
            ui.label(
                egui::RichText::new(if alive {
                    "• conectada"
                } else {
                    "○ cerrada"
                })
                .color(if alive { OK_COLOR } else { MUTED }),
            );
            if ui.small_button("Limpiar").clicked() {
                if let Some(term) = &self.terminal {
                    if let Ok(mut guard) = term.output.lock() {
                        guard.clear();
                    }
                }
            }
            if ui.small_button("Cerrar").clicked() {
                self.close_terminal();
            }
        });
        let footer_height = 66.0;
        let term_height = (ui.available_height() - footer_height).max(160.0);
        egui::Frame::group(ui.style())
            .fill(Color32::from_rgb(4, 8, 16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("terminal-output")
                    .max_height(term_height)
                    .min_scrolled_height(term_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(output).monospace())
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.term_input)
                    .desired_width((ui.available_width() - 260.0).max(150.0))
                    .hint_text("Escribe y pulsa Enter…"),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.submit_terminal_input();
                response.request_focus();
            }
            if ui.button("Enviar").clicked() {
                self.submit_terminal_input();
            }
            if ui.button("Ctrl+C").clicked() {
                self.send_terminal("\x03");
            }
            if ui.button("Tab").clicked() {
                self.send_terminal("\t");
            }
        });
        if !alive {
            ui.label(
                egui::RichText::new("La sesión WebSocket está cerrada.")
                    .color(MUTED)
                    .small(),
            );
        }
    }
}

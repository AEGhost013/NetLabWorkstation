//! Composición de la ventana principal y atajos globales.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_shell(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.handle_shortcuts(ctx);

        // Cabecera azul tipo Office 2013: barra de título + pestañas del ribbon.
        egui::Panel::top("office-header")
            .frame(
                egui::Frame::new()
                    .fill(HEADER_FILL)
                    .stroke(egui::Stroke::new(1.0, HEADER_DARK))
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.set_min_height(TITLE_BAR_HEIGHT);
                    self.show_title_bar(ui);
                });
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.set_min_height(TAB_HEIGHT);
                    self.show_ribbon_tabs(ui);
                });
            });

        // Cuerpo del ribbon (se oculta al contraerlo con Ctrl+F1 o el botón).
        if !self.ribbon_collapsed {
            egui::Panel::top("ribbon")
                .frame(
                    egui::Frame::new()
                        .fill(RIBBON_FILL)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .inner_margin(egui::Margin::symmetric(8, 6)),
                )
                .show(ui, |ui| self.show_ribbon_body(ui));
        }

        // Pestañas de documento: Lógica, Máquinas, Red y Recursos del lab.
        egui::Panel::top("document-tabs")
            .frame(
                egui::Frame::new()
                    .fill(MENU_FILL)
                    .stroke(egui::Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::symmetric(6, 3)),
            )
            .show(ui, |ui| {
                self.show_document_tabs(ui);
            });

        let workspace = self.view != View::Welcome && self.current_lab.is_some();
        egui::Panel::bottom("status-bar")
            .frame(
                egui::Frame::new()
                    .fill(STATUS_FILL)
                    .stroke(egui::Stroke::new(1.0, STATUS_FILL))
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.show_status_bar(ui));
        if workspace && self.bottom_drawer_visible {
            self.show_bottom_drawer(ui);
        }
        // El explorador de recursos ocupa todo el ancho: los paneles laterales
        // del laboratorio (explorador e inspector) solo aplican al workspace.
        let lab_side_panels = workspace && self.view != View::Resources;
        if lab_side_panels && self.explorer_visible {
            self.show_explorer_panel(ui);
        }
        if lab_side_panels && self.inspector_visible {
            self.show_inspector_panel(ui);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(CANVAS_FILL)
                    .stroke(egui::Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| match self.view {
                View::Welcome => self.show_welcome(ui),
                View::Topology => self.view_topology(ui),
                View::Machines => self.view_machines(ui),
                View::Network => self.view_network(ui),
                View::Resources => self.view_resource_explorer(ui),
                View::Settings => self.view_settings(ui),
                View::Plugins => self.view_plugins(ui),
            });

        self.show_help_windows(ctx);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let pressed = ctx.input_mut(|input| {
            let ctrl = egui::Modifiers::CTRL;
            [
                input.consume_key(ctrl, egui::Key::H),
                input.consume_key(ctrl, egui::Key::N),
                input.consume_key(ctrl, egui::Key::B),
                input.consume_key(ctrl, egui::Key::I),
                input.consume_key(ctrl, egui::Key::J),
                input.consume_key(ctrl, egui::Key::F1),
                input.consume_key(ctrl, egui::Key::Comma),
                input.consume_key(ctrl, egui::Key::R),
                input.consume_key(egui::Modifiers::SHIFT, egui::Key::F5),
                input.consume_key(egui::Modifiers::NONE, egui::Key::F5),
            ]
        });
        if pressed[0] {
            self.view = View::Welcome;
        }
        if pressed[1] {
            self.new_lab_name.clear();
            self.show_new_lab = true;
        }
        if pressed[2] {
            self.explorer_visible = !self.explorer_visible;
        }
        if pressed[3] {
            self.inspector_visible = !self.inspector_visible;
        }
        if pressed[4] {
            self.bottom_drawer_visible = !self.bottom_drawer_visible;
        }
        if pressed[5] {
            self.ribbon_collapsed = !self.ribbon_collapsed;
        }
        if pressed[6] {
            self.view = View::Settings;
        }
        if pressed[7] {
            self.view = View::Resources;
        }
        if pressed[8] {
            self.run_all_vms("stop");
        } else if pressed[9] {
            self.run_all_vms("start");
        }
    }

    fn show_help_windows(&mut self, ctx: &egui::Context) {
        if self.show_shortcuts {
            egui::Window::new("Atajos de teclado")
                .movable(true)
                .collapsible(false)
                .open(&mut self.show_shortcuts)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcut-grid")
                        .num_columns(2)
                        .spacing([20.0, 6.0])
                        .show(ui, |ui| {
                            for (key, label) in [
                                ("Ctrl+H", "Pantalla de inicio"),
                                ("Ctrl+N", "Nuevo laboratorio"),
                                ("Ctrl+B", "Mostrar/ocultar explorador"),
                                ("Ctrl+I", "Mostrar/ocultar inspector"),
                                ("Ctrl+J", "Mostrar/ocultar cajón inferior"),
                                ("Ctrl+F1", "Colapsar/expandir ribbon"),
                                ("Ctrl+,", "Ajustes"),
                                ("Ctrl+R", "Recursos"),
                                ("F5", "Iniciar todas las VMs"),
                                ("Shift+F5", "Detener todas las VMs"),
                            ] {
                                ui.monospace(key);
                                ui.label(label);
                                ui.end_row();
                            }
                        });
                });
        }
        if self.show_about {
            egui::Window::new("Acerca de NetLab Workstation")
                .movable(true)
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_about)
                .show(ctx, |ui| {
                    ui.heading("NetLab Workstation");
                    ui.label(format!(
                        "v{} · interfaz nativa egui",
                        env!("CARGO_PKG_VERSION")
                    ));
                    ui.label("Laboratorios de red aislados con namespaces y QEMU/KVM.");
                });
        }
    }
}

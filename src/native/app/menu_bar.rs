//! Barra de título azul y menús «Archivo» / «Ayuda» de la cabecera Office 2013.

use super::*;
use crate::native::window_layout::{LayoutTemplate, WindowKind, WindowMode};
use eframe::egui;
use egui::containers::menu::MenuButton;

impl NativeApp {
    /// Fila superior de la cabecera: acciones rápidas, título, estado de conexión
    /// y botones de la ventana (minimizar, maximizar/restaurar y cerrar). La fila
    /// vacía sirve de asa para arrastrar la ventana y el doble clic maximiza.
    pub(super) fn show_title_bar(&mut self, ui: &mut egui::Ui) {
        let drag_rect = egui::Rect::from_min_size(
            ui.cursor().min,
            egui::vec2(ui.available_width(), TITLE_BAR_HEIGHT),
        );
        let drag = ui.interact(
            drag_rect,
            ui.scope_id().with("title-bar-drag"),
            egui::Sense::click_and_drag(),
        );
        if drag.double_clicked() {
            toggle_maximized(ui.ctx());
        }
        if drag.drag_started_by(egui::PointerButton::Primary) {
            let resizing = ui.ctx().pointer_latest_pos().is_some_and(|pos| {
                window_resize_direction(pos, ui.ctx().content_rect(), WINDOW_RESIZE_BORDER)
                    .is_some()
            });
            if !resizing {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }

        ui.add_space(SPACE_XS);
        if header_icon_button(ui, egui_phosphor::regular::HOUSE, "Inicio (Ctrl+H)") {
            self.view = View::Welcome;
        }
        if header_icon_button(
            ui,
            egui_phosphor::regular::PLUS,
            "Nuevo laboratorio (Ctrl+N)",
        ) {
            self.open_new_lab_dialog();
        }
        if header_icon_button(
            ui,
            egui_phosphor::regular::ARROWS_CLOCKWISE,
            "Refrescar laboratorios y estado",
        ) {
            self.refresh_labs();
            self.refresh_state();
        }
        ui.add_space(SPACE_SM);

        ui.label(
            egui::RichText::new("NetLab Workstation")
                .strong()
                .size(14.0)
                .color(palette().header_text),
        );
        let active_lab = self
            .current_lab
            .as_ref()
            .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
            .map(|lab| lab.name.clone());
        if let Some(name) = active_lab {
            ui.label(
                egui::RichText::new(format!("— {}", shorten_label(&name, 36)))
                    .size(13.0)
                    .color(palette().header_muted),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(SPACE_SM);
            let ctx = ui.ctx().clone();
            show_window_controls(ui, &ctx);
            ui.add_space(SPACE_SM);
            let (text, color) = if self.api_connected {
                ("Conectado", palette().running)
            } else if self.connection_error.is_some() || !self.labs_inflight {
                ("Sin conexión", palette().err)
            } else {
                ("Conectando…", palette().warn)
            };
            ui.label(
                egui::RichText::new(text)
                    .small()
                    .color(palette().header_muted),
            );
            ui.label(
                egui::RichText::new(egui_phosphor::regular::PLUG)
                    .small()
                    .color(color),
            );
        });
    }

    /// Pestaña «Archivo» (estilo backstage simplificado) en la fila de pestañas.
    pub(super) fn show_file_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new("Archivo")
                .strong()
                .size(13.0)
                .color(palette().header_text),
        )
        .fill(palette().header_dark)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADIUS_SM));
        let (menu_response, _) =
            MenuButton::from_button(button).ui(ui, |ui| self.file_menu_items(ui));
        help::note(
            ui,
            &menu_response,
            "Menú Archivo: inicio, nuevo laboratorio, importar/exportar y ajustes",
        );
    }

    /// Menú «Ver»: tema de la interfaz, color de acento y visibilidad de paneles.
    pub(super) fn show_view_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new("Ver")
                .strong()
                .size(13.0)
                .color(palette().header_text),
        )
        .fill(palette().header_dark)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADIUS_SM));
        let (menu_response, _) =
            MenuButton::from_button(button).ui(ui, |ui| self.view_menu_items(ui));
        help::note(
            ui,
            &menu_response,
            "Menú Ver: tema, visibilidad de paneles y apariencia",
        );
    }

    /// Entradas del catálogo de temas (integrados + personalizados) para los
    /// menús «Ver > Tema» y el selector rápido de la barra de estado.
    pub(super) fn theme_menu_items(&mut self, ui: &mut egui::Ui) {
        let catalog = theme_catalog(&self.custom_themes);
        let current = self.theme_id.clone();
        let resolved = self.resolved_theme(ui.ctx());
        for (id, name) in catalog {
            let selected = id == current;
            if ui.selectable_label(selected, name).clicked() {
                let ctx = ui.ctx().clone();
                self.choose_theme(&id, &ctx);
                ui.close();
            }
        }
        if resolved.missing {
            ui.label(
                egui::RichText::new(format!(
                    "El tema guardado «{}» no existe; se usa el oscuro.",
                    current
                ))
                .small()
                .color(palette().err),
            );
        }
        ui.separator();
        if ui.button("Color de acento en Ajustes…").clicked() {
            self.view = View::Settings;
            ui.close();
        }
    }

    /// Menú «Ventanas» junto a Archivo: abrir consolas/pantallas de todos los
    /// equipos, gestionar ventanas abiertas, modo y disposiciones.
    pub(super) fn show_windows_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new("Ventanas")
                .strong()
                .size(13.0)
                .color(palette().header_text),
        )
        .fill(palette().header_dark)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(RADIUS_SM));
        let ctx = ui.ctx().clone();
        let lab_open = self.current_lab.is_some();
        let vms: Vec<(String, bool, bool)> = self
            .lab_state
            .as_ref()
            .map(|state| {
                state
                    .vms
                    .iter()
                    .map(|vm| (vm.name.clone(), vm.state == "running", vm.vnc))
                    .collect()
            })
            .unwrap_or_default();
        let open_windows: Vec<(String, String, bool)> = self
            .windows
            .iter()
            .map(|win| {
                (
                    win.key.clone(),
                    win.title.clone(),
                    win.kind == WindowKind::Vnc,
                )
            })
            .collect();
        let mode = self.window_prefs.mode;
        let saved_layout = !self.window_prefs.saved_layout.is_empty();
        let has_windows = !self.windows.is_empty();

        let (menu_response, _) = MenuButton::from_button(button).ui(ui, |ui| {
            ui.menu_button(
                format!(
                    "{}  Abrir ventanas de equipos",
                    egui_phosphor::regular::APP_WINDOW
                ),
                |ui| {
                    if !lab_open {
                        ui.label("Abre un laboratorio para listar sus equipos");
                    } else if vms.is_empty() {
                        ui.label("El laboratorio no tiene VMs ni equipos virtualizados");
                    } else {
                        for (name, running, vnc) in &vms {
                            let state = if *running { "en marcha" } else { "detenida" };
                            ui.menu_button(format!("{name} · {state}"), |ui| {
                                if ui
                                    .add_enabled(*running, egui::Button::new("Consola serial"))
                                    .clicked()
                                {
                                    self.open_terminal_window(&ctx, WindowKind::Serial, name);
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(
                                        *running && *vnc,
                                        egui::Button::new("Pantalla VNC"),
                                    )
                                    .clicked()
                                {
                                    self.open_terminal_window(&ctx, WindowKind::Vnc, name);
                                    ui.close();
                                }
                                if !*running {
                                    ui.label("Inicia la VM para abrir sus ventanas");
                                } else if !*vnc {
                                    ui.label("Esta VM no tiene salida VNC configurada");
                                }
                            });
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                lab_open,
                                egui::Button::new("Abrir todas las consolas seriales en marcha"),
                            )
                            .clicked()
                        {
                            self.open_running_vm_windows(&ctx, WindowKind::Serial);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                lab_open,
                                egui::Button::new("Abrir todas las pantallas VNC en marcha"),
                            )
                            .clicked()
                        {
                            self.open_running_vm_windows(&ctx, WindowKind::Vnc);
                            ui.close();
                        }
                    }
                },
            );
            ui.separator();
            if open_windows.is_empty() {
                ui.add_enabled(false, egui::Button::new("No hay ventanas abiertas"));
            } else {
                ui.label(
                    egui::RichText::new(format!("Ventanas abiertas ({})", open_windows.len()))
                        .small()
                        .color(palette().muted),
                );
                for (key, title, is_vnc) in &open_windows {
                    ui.horizontal(|ui| {
                        let icon = if *is_vnc {
                            egui_phosphor::regular::MONITOR
                        } else {
                            egui_phosphor::regular::TERMINAL_WINDOW
                        };
                        if ui.button(format!("{icon}  {title}")).clicked() {
                            self.focus_window(key, &ctx);
                            ui.close();
                        }
                        if ui.small_button("Cerrar").clicked() {
                            self.close_window(key);
                        }
                    });
                }
                if ui.button("Cerrar todas las ventanas").clicked() {
                    self.close_all_windows();
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                egui::RichText::new("Modo de ventana")
                    .small()
                    .color(palette().muted),
            );
            for option in [WindowMode::Floating, WindowMode::Native] {
                if ui
                    .selectable_label(mode == option, option.label())
                    .clicked()
                {
                    self.set_window_mode(option);
                    ui.close();
                }
            }
            ui.separator();
            ui.menu_button(
                format!("{}  Disposición", egui_phosphor::regular::LAYOUT),
                |ui| {
                    for template in LayoutTemplate::ALL {
                        if ui
                            .add_enabled(has_windows, egui::Button::new(template.label()))
                            .clicked()
                        {
                            self.apply_layout_template(&ctx, template);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            has_windows,
                            egui::Button::new("Guardar disposición actual…"),
                        )
                        .clicked()
                    {
                        self.save_window_layout();
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            has_windows && saved_layout,
                            egui::Button::new("Aplicar disposición guardada"),
                        )
                        .on_disabled_hover_text(if saved_layout {
                            "Abre ventanas para aplicar la disposición guardada"
                        } else {
                            "Guarda una disposición con «Guardar disposición actual»"
                        })
                        .clicked()
                    {
                        self.apply_saved_window_layout(&ctx);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_windows, egui::Button::new("Restablecer en cascada"))
                        .clicked()
                    {
                        self.reset_window_layout(&ctx);
                        ui.close();
                    }
                },
            );
        });
        help::note(
            ui,
            &menu_response,
            "Menú Ventanas: abrir consolas/VNC, disposición y modo de ventanas",
        );
    }

    /// Menú «Ayuda» alineado a la derecha de las pestañas del ribbon.
    pub(super) fn show_help_menu(&mut self, ui: &mut egui::Ui) {
        let button = egui::Button::new(
            egui::RichText::new(format!("{}  Ayuda", egui_phosphor::regular::QUESTION))
                .size(12.0)
                .color(palette().header_text),
        )
        .frame(false);
        let (menu_response, _) =
            MenuButton::from_button(button).ui(ui, |ui| self.help_menu_items(ui));
        help::note(
            ui,
            &menu_response,
            "Menú Ayuda: ¿Qué es esto?, manual de usuario, atajos y acerca de",
        );
    }

    fn file_menu_items(&mut self, ui: &mut egui::Ui) {
        let items: [(&str, &str); 7] = [
            ("Inicio\tCtrl+H", "Volver a la pantalla de inicio"),
            (
                "Nuevo laboratorio…\tCtrl+N",
                "Crear un laboratorio aislado nuevo",
            ),
            (
                "Importar laboratorio…",
                "Abrir Recursos para importar una topología JSON",
            ),
            (
                "Exportar laboratorio…",
                "Guardar la topología activa en la biblioteca",
            ),
            ("Recursos…\tCtrl+R", "Abrir el explorador de recursos"),
            (
                "Preferencias / Ajustes…\tCtrl+,",
                "Abrir las preferencias y el preflight",
            ),
            ("Salir", "Cerrar NetLab Workstation"),
        ];
        for (label, short) in items {
            let enabled = label != "Exportar laboratorio…" || self.current_lab.is_some();
            let response = ui.add_enabled(enabled, egui::Button::new(label));
            help::note(ui, &response, short);
            if enabled {
                let title = label
                    .split('\t')
                    .next()
                    .unwrap_or(label)
                    .trim_end_matches('…');
                let details = help::detail_for(title, short);
                if help::clicked(ui, &response, title, short, &details) {
                    self.run_file_menu_action(label, ui);
                    ui.close();
                }
            }
        }
        ui.separator();
    }

    fn run_file_menu_action(&mut self, label: &str, ui: &mut egui::Ui) {
        match label {
            "Inicio\tCtrl+H" => self.view = View::Welcome,
            "Nuevo laboratorio…\tCtrl+N" => self.open_new_lab_dialog(),
            "Importar laboratorio…" => self.view = View::Resources,
            "Exportar laboratorio…" => self.open_resource_export_dialog(),
            "Recursos…\tCtrl+R" => self.view = View::Resources,
            "Preferencias / Ajustes…\tCtrl+," => self.view = View::Settings,
            "Salir" => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }

    fn view_menu_items(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(format!("{}  Tema", egui_phosphor::regular::PALETTE), |ui| {
            self.theme_menu_items(ui);
        });
        ui.separator();
        let toggle_items = [
            ("Explorador\tCtrl+B", self.explorer_visible),
            ("Inspector\tCtrl+I", self.inspector_visible),
            ("Cajón inferior\tCtrl+J", self.bottom_drawer_visible),
            ("Mostrar ribbon\tCtrl+F1", !self.ribbon_collapsed),
        ];
        for (label, active) in toggle_items {
            let short = match label {
                "Explorador\tCtrl+B" => "Mostrar u ocultar el explorador",
                "Inspector\tCtrl+I" => "Mostrar u ocultar el inspector contextual",
                "Cajón inferior\tCtrl+J" => "Mostrar u ocultar el cajón inferior",
                _ => "Mostrar u ocultar el cuerpo del ribbon",
            };
            let response = ui.selectable_label(active, label);
            help::note(ui, &response, short);
            let details = help::detail_for(label, short);
            if help::clicked(ui, &response, label, short, &details) {
                match label {
                    "Explorador\tCtrl+B" => self.explorer_visible = !self.explorer_visible,
                    "Inspector\tCtrl+I" => self.inspector_visible = !self.inspector_visible,
                    "Cajón inferior\tCtrl+J" => {
                        self.bottom_drawer_visible = !self.bottom_drawer_visible
                    }
                    _ => self.ribbon_collapsed = !self.ribbon_collapsed,
                }
                ui.close();
            }
        }
        ui.separator();
        let response = ui.button("Ajustes de apariencia…");
        help::note(ui, &response, "Abrir los ajustes de apariencia");
        let details = help::detail_for("Ajustes de apariencia…", "Abrir los ajustes de apariencia");
        if help::clicked(
            ui,
            &response,
            "Ajustes de apariencia…",
            "Abrir los ajustes de apariencia",
            &details,
        ) {
            self.view = View::Settings;
            ui.close();
        }
    }

    fn help_menu_items(&mut self, ui: &mut egui::Ui) {
        let entries: [(&str, &str); 4] = [
            (
                "¿Qué es esto?\tShift+F1",
                "Activa el modo de ayuda interactiva y muestra la explicación de lo que pulses",
            ),
            (
                "Manual de usuario",
                "Abre el manual integrado con README y documentación técnica navegable",
            ),
            (
                "Atajos de teclado",
                "Muestra el listado completo de atajos globales",
            ),
            (
                "Acerca de NetLab Workstation",
                "Muestra la versión, el motor egui y el propósito de la aplicación",
            ),
        ];
        for (label, short) in entries {
            let response = ui.button(label);
            help::note(ui, &response, short);
            let title = label.split('\t').next().unwrap_or(label);
            let details = help::detail_for(title, short);
            if help::clicked(ui, &response, title, short, &details) {
                match label {
                    "¿Qué es esto?\tShift+F1" => {
                        self.help_mode = !self.help_mode;
                        self.help_popup = None;
                        help::sync_mode(ui.ctx(), self.help_mode);
                    }
                    "Manual de usuario" => self.show_manual = true,
                    "Atajos de teclado" => self.show_shortcuts = true,
                    _ => self.show_about = true,
                }
                ui.close();
            }
        }
    }
}

/// Botones minimizar, maximizar/restaurar y cerrar en el extremo derecho de la
/// cabecera azul (el orden visual queda: minimizar, maximizar, cerrar).
fn show_window_controls(ui: &mut egui::Ui, ctx: &egui::Context) {
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    ui.spacing_mut().item_spacing.x = 2.0;
    if window_control_button(ui, egui_phosphor::regular::X, "Cerrar", true) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    let (icon, tooltip) = if maximized {
        (egui_phosphor::regular::COPY, "Restaurar")
    } else {
        (egui_phosphor::regular::SQUARE, "Maximizar")
    };
    if window_control_button(ui, icon, tooltip, false) {
        toggle_maximized(ctx);
    }
    if window_control_button(ui, egui_phosphor::regular::MINUS, "Minimizar", false) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
}

fn toggle_maximized(ctx: &egui::Context) {
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
}

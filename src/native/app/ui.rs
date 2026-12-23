//! Bucle de dibujo eframe, barra de menús, pestañas, panel de detalles, barra
//! de estado, toasts y atajos.
//!
//! `eframe::App::ui` se ejecuta en cada fotograma del hilo principal. Dentro
//! se atienden los mensajes de los hilos de fondo, se programa el polling y se
//! construyen los paneles de egui de forma inmediata (egui es un modo
//! "inmediato": no se guardan widgets, se dibujan y se consulta su estado en
//! la misma llamada). Los clics devuelven `true` en `.clicked()` y ahí se
//! cambia el estado o se lanza la acción.
//!
//! La disposición general es: barra de menús estándar (Archivo, Editar, Ver,
//! Laboratorio, Ayuda), barra de pestañas del área de trabajo, panel lateral
//! derecho de detalles, panel central con la pestaña activa (o la bienvenida
//! con proyectos recientes si no hay laboratorio abierto), barra de estado
//! inferior y capas flotantes para diálogos y toasts. Los colores y widgets
//! salen de [`crate::native::theme`].

use super::*;
use crate::protocol::LabSummary;
use eframe::egui;
use std::time::{Duration, Instant};

/// Aplica el tema oscuro refinado con el acento neutro por defecto.
pub(super) fn install_style(ctx: &egui::Context) {
    crate::native::theme::install(ctx, Accent::Neutral);
}

/// Fondo de panel lateral/barra superior con separación interna cómoda.
fn bar_frame(fill: egui::Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
        .inner_margin(egui::Margin::symmetric(12, 6))
}

/// Entrada de menú estándar con atajo opcional a la derecha.
fn menu_action(ui: &mut egui::Ui, label: &str, shortcut: Option<&str>, enabled: bool) -> bool {
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    ui.add_enabled(enabled, button).clicked()
}

/// Entrada de menú con marca de selección (radio o casilla).
fn menu_check(ui: &mut egui::Ui, label: &str, selected: bool, shortcut: Option<&str>) -> bool {
    let mut button = egui::Button::new(label).selected(selected);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    ui.add(button).clicked()
}

/// Dibuja una pestaña del área de trabajo. Devuelve `(activar, cerrar)`.
///
/// Se pinta a mano para controlar el resaltado activo, la barra de acento
/// inferior y la zona de cierre «×» sin depender del estilo de botones.
fn tab_item(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    selected: bool,
    closable: bool,
) -> (bool, bool) {
    let text_width = (label.chars().count() as f32 * 7.2).clamp(40.0, 190.0);
    let width = 12.0 + 14.0 + 6.0 + text_width + if closable { 24.0 } else { 6.0 } + 10.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.max.x - 14.0, rect.center().y),
        egui::vec2(18.0, 18.0),
    );
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let hover_close = closable && pointer.map(|p| close_rect.contains(p)).unwrap_or(false);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let accent = accent_color();
        let bg = if selected {
            SURFACE
        } else if response.hovered() {
            SURFACE_2
        } else {
            egui::Color32::TRANSPARENT
        };
        painter.rect_filled(rect, egui::CornerRadius::same(7), bg);
        if selected {
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(7),
                egui::Stroke::new(1.0, BORDER_SOFT),
                egui::StrokeKind::Inside,
            );
            let underline = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + 7.0, rect.max.y - 2.0),
                egui::pos2(rect.max.x - 7.0, rect.max.y),
            );
            painter.rect_filled(underline, egui::CornerRadius::same(1), accent);
        }
        painter.text(
            egui::pos2(rect.min.x + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            icon,
            egui::FontId::proportional(12.5),
            if selected { accent } else { FAINT },
        );
        painter.text(
            egui::pos2(rect.min.x + 32.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.0),
            if selected { TEXT } else { MUTED },
        );
        if closable {
            if hover_close {
                painter.circle_filled(close_rect.center(), 8.5, SURFACE_2);
            }
            painter.text(
                close_rect.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                egui::FontId::proportional(13.0),
                if hover_close { TEXT } else { FAINT },
            );
        }
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() {
        (!hover_close, hover_close)
    } else {
        (false, false)
    }
}

impl eframe::App for NativeApp {
    /// Un fotograma de la interfaz: procesa mensajes, programa el polling,
    /// atiende atajos y dibuja la ventana completa.
    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }
        // Si llegó o cambió el acento persistido, se reaplica el estilo.
        if self.accent_dirty {
            crate::native::theme::install(&ctx, self.accent);
            self.accent_dirty = false;
        }
        self.handle_shortcuts(&ctx);

        let now = Instant::now();
        if now.duration_since(self.last_labs_poll) > Duration::from_secs(5) {
            self.last_labs_poll = now;
            self.refresh_labs();
        }
        if self.current_lab.is_some()
            && now.duration_since(self.last_state_poll) > Duration::from_secs(2)
        {
            self.last_state_poll = now;
            self.refresh_state();
        }
        self.ensure_view_data();
        self.toasts
            .retain(|t| t.at.elapsed() < Duration::from_secs(5));

        self.menu_bar(root_ui);
        self.tab_bar(root_ui);
        self.status_bar(root_ui);
        self.details_panel(root_ui);
        self.central(root_ui);

        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);

        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.state_inflight || self.labs_inflight || self.jobs_inflight {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.view == View::Topology || self.view == View::Hood || self.view == View::Plugins {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.view == View::Overview && !self.tabs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if let Some(term) = &self.terminal {
            if term.alive.load(std::sync::atomic::Ordering::Relaxed) {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
    }
}

impl NativeApp {
    /// Indica si hay algún diálogo modal abierto (bloquea atajos de vista).
    fn has_modal(&self) -> bool {
        self.show_new_lab
            || self.show_vm_form
            || self.show_node_form
            || self.router_form.is_some()
            || self.show_uplink
            || self.show_new_bridge
            || self.show_new_link
            || self.show_new_vlan
            || self.snapshot_vm.is_some()
            || self.iso_edit_vm.is_some()
            || self.confirm.is_some()
            || self.show_shortcuts
    }

    /// Atiende los atajos globales: `Ctrl+1…0` abre/enfoca una vista,
    /// `Ctrl+Alt+1/2` cambia el nivel de detalle, `Ctrl+W` cierra la pestaña
    /// activa, `Ctrl+Alt+D` alterna el panel de detalles, `Ctrl+R` refresca,
    /// `Ctrl+N` abre nuevo laboratorio, `Ctrl+,` abre Ajustes y `F1` la ayuda.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let keys = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
            egui::Key::Num0,
        ];
        let mut pick: Option<View> = None;
        let mut refresh = false;
        let mut new_lab = false;
        let mut help = false;
        let mut level: Option<DetailLevel> = None;
        let mut close_tab = false;
        let mut toggle_details = false;
        let mut open_settings = false;
        let modal = self.has_modal();
        let alt_ctrl = egui::Modifiers::COMMAND.plus(egui::Modifiers::ALT);
        ctx.input_mut(|i| {
            for (idx, key) in keys.iter().enumerate() {
                if i.consume_key(egui::Modifiers::COMMAND, *key) {
                    pick = View::ALL.get(idx).copied();
                }
            }
            if i.consume_key(egui::Modifiers::COMMAND, egui::Key::R) {
                refresh = true;
            }
            if i.consume_key(egui::Modifiers::COMMAND, egui::Key::N) {
                new_lab = true;
            }
            if i.consume_key(egui::Modifiers::COMMAND, egui::Key::W) {
                close_tab = true;
            }
            if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma) {
                open_settings = true;
            }
            if i.consume_key(alt_ctrl, egui::Key::Num1) {
                level = Some(DetailLevel::HighLevel);
            }
            if i.consume_key(alt_ctrl, egui::Key::Num2) {
                level = Some(DetailLevel::Detailed);
            }
            if i.consume_key(alt_ctrl, egui::Key::D) {
                toggle_details = true;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::F1) {
                help = true;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) && self.show_shortcuts {
                help = true;
            }
        });
        if help {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if modal {
            return;
        }
        if let Some(level) = level {
            self.set_detail_level(level);
        }
        if let Some(view) = pick {
            if self.current_lab.is_some() {
                self.open_tab(view);
            }
        }
        if close_tab {
            let active = self.view;
            self.close_tab(active);
        }
        if toggle_details {
            self.show_details_panel = !self.show_details_panel;
        }
        if open_settings && self.current_lab.is_some() {
            self.open_settings(SettingsCategory::Appearance);
        }
        if refresh {
            self.refresh_labs();
            self.refresh_state();
        }
        if new_lab {
            self.new_lab_name.clear();
            self.show_new_lab = true;
        }
    }

    /// Barra de menús estándar: Archivo, Editar, Ver, Laboratorio y Ayuda.
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("menubar")
            .frame(bar_frame(PANEL))
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    // --- Archivo ---
                    ui.menu_button("Archivo", |ui| {
                        ui.set_min_width(250.0);
                        if menu_action(ui, "Nuevo laboratorio…", Some("Ctrl+N"), true) {
                            ui.close();
                            self.new_lab_name.clear();
                            self.show_new_lab = true;
                        }
                        ui.add_enabled_ui(!self.labs.is_empty(), |ui| {
                            ui.menu_button("Abrir laboratorio", |ui| {
                                ui.set_min_width(220.0);
                                let labs = self.labs.clone();
                                for lab in labs {
                                    let current =
                                        self.current_lab.as_deref() == Some(lab.id.as_str());
                                    let label = format!(
                                        "{} {}  ·  {}",
                                        if current { "●" } else { "○" },
                                        lab.name,
                                        if lab.alive { "en marcha" } else { "detenido" }
                                    );
                                    if ui.add(egui::Button::new(label).selected(current)).clicked()
                                    {
                                        ui.close();
                                        self.select_lab(lab.id);
                                    }
                                }
                            });
                        });
                        let has_lab = self.current_lab.is_some();
                        if menu_action(ui, "Cerrar laboratorio", None, has_lab) {
                            ui.close();
                            self.close_current_lab();
                        }
                        ui.separator();
                        if menu_action(ui, "Importar laboratorio…", None, has_lab) {
                            ui.close();
                            self.open_settings(SettingsCategory::Transfer);
                        }
                        if menu_action(ui, "Exportar laboratorio…", None, has_lab) {
                            ui.close();
                            self.open_settings(SettingsCategory::Transfer);
                        }
                        ui.separator();
                        if menu_action(ui, "Salir", None, true) {
                            ui.close();
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });

                    // --- Editar ---
                    ui.menu_button("Editar", |ui| {
                        ui.set_min_width(250.0);
                        let has_lab = self.current_lab.is_some();
                        if menu_action(ui, "Nueva máquina virtual…", None, has_lab) {
                            ui.close();
                            self.open_vm_form();
                        }
                        if menu_action(ui, "Nuevo nodo lógico…", None, has_lab) {
                            ui.close();
                            self.open_node_form();
                        }
                        ui.separator();
                        if menu_action(ui, "Refrescar", Some("Ctrl+R"), true) {
                            ui.close();
                            self.refresh_labs();
                            self.refresh_state();
                        }
                        if menu_action(ui, "Ajustes…", Some("Ctrl+,"), has_lab) {
                            ui.close();
                            self.open_settings(SettingsCategory::Appearance);
                        }
                    });

                    // --- Ver ---
                    ui.menu_button("Ver", |ui| {
                        ui.set_min_width(280.0);
                        let level = self.detail_level;
                        if menu_check(
                            ui,
                            "Vista de alto nivel",
                            level == DetailLevel::HighLevel,
                            Some("Ctrl+Alt+1"),
                        ) {
                            ui.close();
                            self.set_detail_level(DetailLevel::HighLevel);
                        }
                        if menu_check(
                            ui,
                            "Vista detallada",
                            level == DetailLevel::Detailed,
                            Some("Ctrl+Alt+2"),
                        ) {
                            ui.close();
                            self.set_detail_level(DetailLevel::Detailed);
                        }
                        ui.separator();
                        if !self.current_lab.is_some() {
                            ui.add_enabled(
                                false,
                                egui::Button::new("Abre un laboratorio para ver pestañas"),
                            );
                        } else {
                            for view in View::ALL.iter().copied().filter(|v| v.available_in(level))
                            {
                                let opened = self.tabs.contains(&view);
                                let active = opened && self.view == view;
                                let label = format!(
                                    "{} {}  {}",
                                    if opened { "✓" } else { " " },
                                    view.icon(),
                                    view.label()
                                );
                                if ui
                                    .add(
                                        egui::Button::new(label)
                                            .selected(active)
                                            .shortcut_text(format!("Ctrl+{}", view.shortcut())),
                                    )
                                    .clicked()
                                {
                                    ui.close();
                                    self.open_tab(view);
                                }
                            }
                            if level == DetailLevel::HighLevel {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new("VISTAS DETALLADAS")
                                        .size(10.0)
                                        .strong()
                                        .color(FAINT),
                                );
                                for view in
                                    View::ALL.iter().copied().filter(|v| !v.available_in(level))
                                {
                                    let opened = self.tabs.contains(&view);
                                    let label = format!(
                                        "{} {}  {}",
                                        if opened { "✓" } else { " " },
                                        view.icon(),
                                        view.label()
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(label)
                                                .selected(opened && self.view == view)
                                                .shortcut_text(format!("Ctrl+{}", view.shortcut())),
                                        )
                                        .clicked()
                                    {
                                        ui.close();
                                        self.set_detail_level(DetailLevel::Detailed);
                                        self.open_tab(view);
                                    }
                                }
                            }
                            ui.separator();
                            if menu_action(
                                ui,
                                "Cerrar pestaña activa",
                                Some("Ctrl+W"),
                                !self.tabs.is_empty(),
                            ) {
                                ui.close();
                                let active = self.view;
                                self.close_tab(active);
                            }
                        }
                        ui.separator();
                        if menu_check(
                            ui,
                            "Panel de detalles de VM",
                            self.show_details_panel,
                            Some("Ctrl+Alt+D"),
                        ) {
                            self.show_details_panel = !self.show_details_panel;
                        }
                    });

                    // --- Laboratorio ---
                    ui.menu_button("Laboratorio", |ui| {
                        ui.set_min_width(230.0);
                        let has_lab = self.current_lab.is_some();
                        if menu_action(ui, "Resumen", Some("Ctrl+1"), has_lab) {
                            ui.close();
                            self.open_tab(View::Overview);
                        }
                        if menu_action(ui, "Máquinas", Some("Ctrl+4"), has_lab) {
                            ui.close();
                            self.open_tab(View::Machines);
                        }
                        if menu_action(ui, "Red", Some("Ctrl+5"), has_lab) {
                            ui.close();
                            self.open_tab(View::Network);
                        }
                        ui.separator();
                        if menu_action(ui, "Topología", Some("Ctrl+2"), has_lab) {
                            ui.close();
                            self.open_tab(View::Topology);
                        }
                        if menu_action(ui, "Bajo el capó", Some("Ctrl+3"), has_lab) {
                            ui.close();
                            self.open_tab(View::Hood);
                        }
                        if menu_action(ui, "Terminal", Some("Ctrl+6"), has_lab) {
                            ui.close();
                            self.open_tab(View::Terminal);
                        }
                        ui.separator();
                        if menu_action(ui, "Recursos", Some("Ctrl+7"), has_lab) {
                            ui.close();
                            self.open_tab(View::Resources);
                        }
                        if menu_action(ui, "Auditoría", Some("Ctrl+8"), has_lab) {
                            ui.close();
                            self.open_tab(View::Audit);
                        }
                        if menu_action(ui, "Plugins", Some("Ctrl+9"), has_lab) {
                            ui.close();
                            self.open_tab(View::Plugins);
                        }
                    });

                    // --- Ayuda ---
                    ui.menu_button("Ayuda", |ui| {
                        ui.set_min_width(220.0);
                        if menu_action(ui, "Atajos de teclado", Some("F1"), true) {
                            ui.close();
                            self.show_shortcuts = !self.show_shortcuts;
                        }
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "NetLab Workstation · v{}",
                                env!("CARGO_PKG_VERSION")
                            ))
                            .color(FAINT)
                            .size(11.0),
                        );
                    });
                });
            });
    }

    /// Barra de pestañas del área de trabajo y selector del proyecto activo.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        egui::Panel::top("tabbar")
            .frame(bar_frame(PANEL))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let lab = self.labs.iter().find(|l| l.id == lab_id).cloned();
                    let (dot, color, name) = match &lab {
                        Some(l) => (
                            if l.alive { "●" } else { "○" },
                            if l.alive { OK_COLOR } else { MUTED },
                            l.name.clone(),
                        ),
                        None => ("○", MUTED, lab_id.clone()),
                    };
                    ui.label(egui::RichText::new(dot).color(color).size(11.0));
                    ui.label(egui::RichText::new(name).strong().color(TEXT).size(13.0));
                    ui.separator();

                    let mut select: Option<View> = None;
                    let mut close: Option<View> = None;
                    let tabs = self.tabs.clone();
                    for view in &tabs {
                        let selected = self.view == *view && !self.tabs.is_empty();
                        let (activate, closed) =
                            tab_item(ui, view.icon(), view.label(), selected, true);
                        if activate {
                            select = Some(*view);
                        }
                        if closed {
                            close = Some(*view);
                        }
                    }
                    if let Some(view) = select {
                        self.view = view;
                    }
                    if let Some(view) = close {
                        self.close_tab(view);
                    }

                    ui.menu_button("＋", |ui| {
                        ui.set_min_width(230.0);
                        ui.label(
                            egui::RichText::new("ABRIR PESTAÑA")
                                .size(10.0)
                                .strong()
                                .color(FAINT),
                        );
                        let level = self.detail_level;
                        for view in View::ALL.iter().copied().filter(|v| v.available_in(level)) {
                            let opened = self.tabs.contains(&view);
                            let label = format!(
                                "{} {}  {}",
                                if opened { "✓" } else { " " },
                                view.icon(),
                                view.label()
                            );
                            if ui
                                .add(egui::Button::new(label).selected(opened && self.view == view))
                                .clicked()
                            {
                                ui.close();
                                self.open_tab(view);
                            }
                        }
                    })
                    .response
                    .on_hover_text("Abrir otra vista como pestaña");

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(self.detail_level.label())
                                .size(11.0)
                                .color(FAINT),
                        );
                    });
                });
            });
    }

    /// Panel lateral derecho: detalles de la VM seleccionada o inspector
    /// contextual de Topología / Bajo el capó.
    fn details_panel(&mut self, ui: &mut egui::Ui) {
        if !self.show_details_panel || self.current_lab.is_none() || self.tabs.is_empty() {
            return;
        }
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        let selected_vm = self
            .selected_vm
            .as_deref()
            .filter(|name| lab.vms.iter().any(|v| v.name == *name))
            .map(str::to_string);
        let contextual = matches!(self.view, View::Topology | View::Hood);
        if selected_vm.is_none() && !contextual {
            return;
        }
        egui::Panel::right("details-panel")
            .resizable(true)
            .default_size(340.0)
            .min_size(280.0)
            .max_size(520.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("details-panel-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(vm_name) = selected_vm {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Detalles de la VM")
                                        .size(15.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("✕")
                                            .on_hover_text("Cerrar detalles (deseleccionar VM)")
                                            .clicked()
                                        {
                                            self.selected_vm = None;
                                            self.hood_selected = None;
                                        }
                                    },
                                );
                            });
                            ui.add_space(2.0);
                            ui.separator();
                            ui.add_space(4.0);
                            self.vm_details_panel(ui, &lab, &vm_name);
                        } else {
                            match self.view {
                                View::Topology => self.topology_inspector(ui, &lab),
                                View::Hood => self.hood_inspector(ui, &lab),
                                _ => {}
                            }
                        }
                    });
            });
    }

    /// Barra de estado inferior: conexión, laboratorio activo y ayuda de atajos.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                    .inner_margin(egui::Margin::symmetric(14, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let connected = self.connection_error.is_none();
                    theme::status_dot(
                        ui,
                        if connected { OK_COLOR } else { ERR_COLOR },
                        if connected {
                            "Conectado"
                        } else {
                            "Sin conexión"
                        },
                    );
                    if let Some(err) = &self.connection_error {
                        ui.label(egui::RichText::new(err).color(ERR_COLOR).size(11.5));
                    } else {
                        ui.label(
                            egui::RichText::new(self.client.base())
                                .color(FAINT)
                                .size(11.5),
                        );
                    }
                    ui.separator();
                    if let Some(lab) = &self.lab_state {
                        let running = lab.vms.iter().filter(|v| v.state == "running").count();
                        ui.label(
                            egui::RichText::new(format!(
                                "{} VM(s) · {} en marcha · {} bridge(s)",
                                lab.vms.len(),
                                running,
                                lab.bridges.len()
                            ))
                            .color(MUTED)
                            .size(11.5),
                        );
                    } else if self.current_lab.is_some() {
                        ui.label(
                            egui::RichText::new("Cargando estado…")
                                .color(MUTED)
                                .size(11.5),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("Ningún proyecto abierto")
                                .color(FAINT)
                                .size(11.5),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(
                                "F1 atajos · Ctrl+Alt+1/2 nivel · Ctrl+W cerrar pestaña",
                            )
                            .color(FAINT)
                            .size(11.0),
                        );
                    });
                });
            });
    }

    /// Panel central: bienvenida, área de trabajo vacía, carga o pestaña activa.
    fn central(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                if self.current_lab.is_none() {
                    self.welcome(ui);
                    return;
                }
                if self.tabs.is_empty() {
                    self.workspace_empty(ui);
                    return;
                }
                if self.view == View::Resources {
                    self.view_resources(ui);
                    return;
                }
                if self.lab_state.is_none() {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("Cargando laboratorio…").color(MUTED));
                        });
                    });
                    return;
                }
                match self.view {
                    View::Overview => self.view_overview(ui),
                    View::Topology => self.view_topology(ui),
                    View::Hood => self.view_hood(ui),
                    View::Machines => self.view_machines(ui),
                    View::Network => self.view_network(ui),
                    View::Resources => {}
                    View::Terminal => self.view_terminal(ui),
                    View::Audit => self.view_audit(ui),
                    View::Plugins => self.view_plugins(ui),
                    View::Settings => self.view_settings(ui),
                }
            });
    }

    /// Área de trabajo vacía (laboratorio abierto pero sin pestañas).
    fn workspace_empty(&mut self, ui: &mut egui::Ui) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.0);
            theme::card(ui, |ui| {
                ui.add_space(18.0);
                ui.label(egui::RichText::new("◫").size(34.0).color(FAINT));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("El área de trabajo está vacía")
                        .size(19.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Abre una vista como pestaña desde el menú «Ver», con el botón ＋ de la barra de pestañas o empieza por el resumen del proyecto.",
                    )
                    .color(MUTED),
                );
                ui.add_space(12.0);
                let mut open_overview = false;
                let mut open_machines = false;
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "⌂ Abrir resumen", true).clicked() {
                        open_overview = true;
                    }
                    if theme::secondary_button(ui, "▣ Ir a máquinas", true).clicked() {
                        open_machines = true;
                    }
                });
                ui.add_space(18.0);
                if open_overview {
                    self.open_tab(View::Overview);
                } else if open_machines {
                    self.open_tab(View::Machines);
                }
            });
        });
    }

    /// Pantalla de bienvenida cuando no hay laboratorio activo: acceso a crear
    /// un proyecto y lista de proyectos recientes (ordenados por fecha).
    fn welcome(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("welcome-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(26.0);
                let max_w = 900.0;
                let side = ((ui.available_width() - max_w) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_max_width(max_w);
                        // Hero compacto.
                        ui.horizontal(|ui| {
                            let (mark, _) = ui.allocate_exact_size(
                                egui::vec2(46.0, 46.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                mark,
                                egui::CornerRadius::same(13),
                                accent_color(),
                            );
                            ui.painter().text(
                                mark.center(),
                                egui::Align2::CENTER_CENTER,
                                "N",
                                egui::FontId::proportional(24.0),
                                egui::Color32::from_rgb(12, 16, 22),
                            );
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "Tu laboratorio, completamente aislado",
                                    )
                                    .size(24.0)
                                    .strong()
                                    .color(TEXT),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Crea o retoma un proyecto: cada uno corre en su propio user+net namespace, con bridges, VLAN y VMs QEMU/KVM directas.",
                                    )
                                    .size(13.5)
                                    .color(MUTED),
                                );
                            });
                        });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if theme::primary_button(ui, "＋ Nuevo proyecto", true).clicked() {
                                self.new_lab_name.clear();
                                self.show_new_lab = true;
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} proyecto(s) guardado(s) · {}",
                                    self.labs.len(),
                                    self.home.display()
                                ))
                                .color(FAINT)
                                .size(11.5),
                            );
                        });
                        ui.add_space(20.0);

                        // Proyectos recientes.
                        theme::section_title(ui, "Proyectos recientes");
                        ui.add_space(6.0);
                        let mut recent = self.labs.clone();
                        recent.sort_by_key(|a| std::cmp::Reverse(a.created_at));
                        if recent.is_empty() {
                            theme::card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("◇").size(22.0).color(FAINT));
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new("Aún no hay proyectos")
                                                .strong()
                                                .color(TEXT),
                                        );
                                        ui.label(
                                            egui::RichText::new(
                                                "Crea tu primer laboratorio para empezar a añadir máquinas virtuales y conectar redes.",
                                            )
                                            .color(MUTED)
                                            .size(12.5),
                                        );
                                    });
                                });
                            });
                        } else {
                            let list: Vec<LabSummary> = recent.into_iter().take(6).collect();
                            let mut open: Option<String> = None;
                            for lab in &list {
                                theme::selectable_card(ui, false, |ui| {
                                    ui.horizontal(|ui| {
                                        let (dot, color) = if lab.alive {
                                            ("●", OK_COLOR)
                                        } else {
                                            ("○", MUTED)
                                        };
                                        ui.label(
                                            egui::RichText::new(dot).color(color).size(12.0),
                                        );
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new(&lab.name)
                                                    .strong()
                                                    .size(14.5)
                                                    .color(TEXT),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} · {} · creado {}",
                                                    lab.id,
                                                    if lab.alive {
                                                        "en marcha"
                                                    } else {
                                                        "detenido"
                                                    },
                                                    fmt_gps_time(lab.created_at)
                                                ))
                                                .color(FAINT)
                                                .size(11.5),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if theme::secondary_button(
                                                    ui,
                                                    "Abrir →",
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    open = Some(lab.id.clone());
                                                }
                                            },
                                        );
                                    });
                                });
                                ui.add_space(6.0);
                            }
                            if let Some(id) = open {
                                self.select_lab(id);
                                return;
                            }
                        }
                        ui.add_space(18.0);

                        // Flujo de trabajo resumido.
                        theme::section_title(ui, "Qué puedes hacer");
                        ui.add_space(6.0);
                        ui.columns(3, |cols| {
                            let cards = [
                                (
                                    "◈",
                                    "Diseñar la red",
                                    "Nodos lógicos, cables, bridges, VLAN y routers netns en un lienzo interactivo.",
                                ),
                                (
                                    "▣",
                                    "Gestionar VMs",
                                    "Arranca VMs QEMU/KVM con ISO, cloud-init, instantáneas, consola serial o VNC.",
                                ),
                                (
                                    "⇄",
                                    "Observar y depurar",
                                    "Inspecciona interfaces, tráfico, auditoría y ejecuciones de plugins en tiempo real.",
                                ),
                            ];
                            for (col, (icon, title, text)) in cols.iter_mut().zip(cards) {
                                col.allocate_ui_with_layout(
                                    egui::vec2(col.available_width(), 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        theme::card(ui, |ui| {
                                            ui.set_min_height(120.0);
                                            ui.label(
                                                egui::RichText::new(icon)
                                                    .size(20.0)
                                                    .color(accent_color()),
                                            );
                                            ui.add_space(2.0);
                                            ui.label(
                                                egui::RichText::new(title)
                                                    .strong()
                                                    .size(14.5)
                                                    .color(TEXT),
                                            );
                                            ui.add_space(2.0);
                                            ui.label(
                                                egui::RichText::new(text)
                                                    .color(MUTED)
                                                    .size(12.5),
                                            );
                                        });
                                    },
                                );
                            }
                        });
                        ui.add_space(26.0);
                    });
                });
            });
    }

    /// Dibuja los toasts en una capa flotante abajo a la derecha.
    fn show_toasts(&mut self, ctx: &egui::Context) {
        let toasts: Vec<(String, bool)> = self
            .toasts
            .iter()
            .map(|t| (t.text.clone(), t.error))
            .collect();
        if toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -40.0))
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                for (text, error) in toasts {
                    let color = if error { ERR_COLOR } else { OK_COLOR };
                    let icon = if error { "⚠" } else { "✓" };
                    egui::Frame::new()
                        .fill(SURFACE)
                        .stroke(egui::Stroke::new(1.0, mix(BORDER, color, 0.6)))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .shadow(egui::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(130),
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(icon).color(color).strong());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(text).color(TEXT).size(13.0),
                                    )
                                    .wrap(),
                                );
                            });
                        });
                }
            });
    }

    /// Abre el formulario de nueva VM usando como bridge por defecto el
    /// primero del laboratorio actual (o `lab0` si aún no se conoce).
    pub(in crate::native) fn open_vm_form(&mut self) {
        let bridge = self
            .lab_state
            .as_ref()
            .and_then(|s| s.bridges.first())
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "lab0".into());
        self.open_vm_form_on(&bridge);
    }

    /// Abre el formulario de nueva VM precargado con el bridge indicado y
    /// pide la lista de ISOs en segundo plano.
    pub(in crate::native) fn open_vm_form_on(&mut self, bridge: &str) {
        self.vm_form = VmForm::new(bridge);
        self.vm_form_error = None;
        self.show_vm_form = true;
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    /// Abre el formulario de nuevo nodo lógico con valores por defecto y
    /// recarga las ISOs disponibles.
    pub(in crate::native) fn open_node_form(&mut self) {
        self.node_form = NodeForm::default();
        self.node_form_error = None;
        self.show_node_form = true;
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    /// Abre el formulario de router de un nodo existente, cargando su
    /// configuración actual. Los `let ... else` salen sin hacer nada si no
    /// hay estado del lab o el nodo ya no existe.
    pub(in crate::native) fn open_router_form(&mut self, node_id: &str) {
        let Some(lab) = &self.lab_state else { return };
        let Some(node) = lab.logical.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let cfg = node.router.clone().unwrap_or_default();
        self.router_form = Some(RouterForm {
            node_ref: node.ref_name.clone(),
            forwarding: cfg.forwarding,
            nat: cfg.nat,
            default_gateway: cfg.default_gateway.unwrap_or_default(),
            wan_port: cfg.wan_port.unwrap_or_default(),
            ports: node
                .ports
                .iter()
                .map(|p| (p.id.clone(), p.ipv4.clone().unwrap_or_default()))
                .collect(),
        });
    }

    /// Abre el editor de ISO de una VM con el valor actual (si lo hay) y
    /// recarga la lista de ISOs.
    pub(in crate::native) fn open_iso_editor(&mut self, vm_name: &str, current: Option<&str>) {
        self.iso_edit_vm = Some(vm_name.to_string());
        self.iso_edit_value = current.unwrap_or("").to_string();
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    /// Abre el diálogo de instantáneas de una VM y pide su lista al backend.
    pub(in crate::native) fn open_snapshots(&mut self, vm_name: &str) {
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        let vm = vm_name.to_string();
        self.snapshot_vm = Some(vm.clone());
        self.snapshot_list = None;
        self.snapshot_new.clear();
        self.spawn_task(move |c| {
            let vm2 = vm.clone();
            let result = c.snapshots(&lab_id, &vm2);
            Msg::Snapshots { vm, result }
        });
    }
}

//! Bucle de dibujo eframe, navegación, barra de estado, toasts y atajos.
//!
//! `eframe::App::ui` se ejecuta en cada fotograma del hilo principal. Dentro
//! se atienden los mensajes de los hilos de fondo, se programa el polling y se
//! construyen los paneles de egui de forma inmediata (egui es un modo
//! "inmediato": no se guardan widgets, se dibujan y se consulta su estado en
//! la misma llamada). Los clics devuelven `true` en `.clicked()` y ahí se
//! cambia el estado o se lanza la acción.
//!
//! La disposición general es: barra superior (marca, laboratorio activo y
//! acciones rápidas), barra lateral (laboratorios + navegación agrupada +
//! resumen), panel central con la vista activa, barra de estado inferior y
//! capas flotantes para diálogos y toasts. Los colores y widgets salen de
//! [`crate::native::theme`].

use super::*;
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
        .inner_margin(egui::Margin::symmetric(14, 8))
}

/// Botón de navegación lateral con icono, etiqueta y atajo, resaltado si está
/// seleccionado o bajo el puntero. Devuelve `true` si se hizo clic.
fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool, shortcut: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let painter = ui.painter();
    let accent = accent_color();
    let bg = if selected {
        accent_soft()
    } else if response.hovered() {
        SURFACE_2
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(rect, egui::CornerRadius::same(7), bg);
    if selected {
        let bar = egui::Rect::from_min_size(
            rect.min + egui::vec2(0.0, 6.0),
            egui::vec2(3.0, rect.height() - 12.0),
        );
        painter.rect_filled(bar, egui::CornerRadius::same(2), accent);
    }
    painter.text(
        egui::pos2(rect.min.x + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        icon,
        egui::FontId::proportional(13.5),
        if selected { accent } else { MUTED },
    );
    painter.text(
        egui::pos2(rect.min.x + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.5),
        TEXT,
    );
    painter.text(
        egui::pos2(rect.max.x - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        shortcut,
        egui::FontId::monospace(10.5),
        FAINT,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// Cabecera pequeña en mayúsculas para secciones de la barra lateral.
fn sidebar_caption(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(10.5)
            .strong()
            .color(FAINT),
    );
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

        self.top_bar(root_ui);
        self.sidebar(root_ui);
        self.status_bar(root_ui);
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

    /// Atiende los atajos globales: `Ctrl+1…9` cambia de vista, `Ctrl+R`
    /// refresca, `Ctrl+N` abre nuevo laboratorio y `F1` muestra la ayuda.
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
        ];
        let mut pick: Option<View> = None;
        let mut refresh = false;
        let mut new_lab = false;
        let mut help = false;
        let modal = self.has_modal();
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
        if let Some(view) = pick {
            self.view = view;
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

    /// Barra superior: marca, laboratorio activo y acciones rápidas.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("topbar")
            .frame(bar_frame(PANEL))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Marca: cuadrado redondeado con la inicial y nombre.
                    let (mark, _) = ui.allocate_exact_size(
                        egui::vec2(28.0, 28.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(mark, egui::CornerRadius::same(8), accent_color());
                    let fg = if accent_color().r() as u32
                        + accent_color().g() as u32
                        + accent_color().b() as u32
                        > 460
                    {
                        egui::Color32::from_rgb(12, 16, 22)
                    } else {
                        egui::Color32::from_rgb(245, 248, 252)
                    };
                    ui.painter().text(
                        mark.center(),
                        egui::Align2::CENTER_CENTER,
                        "N",
                        egui::FontId::proportional(16.0),
                        fg,
                    );
                    ui.label(egui::RichText::new("NetLab Workstation").strong().size(16.0).color(TEXT));
                    ui.label(egui::RichText::new("v").color(FAINT).small());
                    ui.label(egui::RichText::new(env!("CARGO_PKG_VERSION")).color(FAINT).small());
                    ui.add_space(4.0);
                    ui.separator();
                    // Laboratorio activo y vista actual.
                    if let Some(lab_id) = &self.current_lab {
                        let lab_name = self
                            .labs
                            .iter()
                            .find(|l| &l.id == lab_id)
                            .map(|l| l.name.clone())
                            .unwrap_or_else(|| lab_id.clone());
                        let alive = self.labs.iter().any(|l| &l.id == lab_id && l.alive);
                        theme::status_dot(
                            ui,
                            if alive { OK_COLOR } else { MUTED },
                            &lab_name,
                        );
                    } else {
                        ui.label(egui::RichText::new("Sin laboratorio activo").color(MUTED));
                    }
                    ui.label(egui::RichText::new("›").color(FAINT));
                    ui.label(
                        egui::RichText::new(self.view.label())
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("?")
                            .on_hover_text("Atajos de teclado (F1)")
                            .clicked()
                        {
                            self.show_shortcuts = !self.show_shortcuts;
                        }
                        if self.current_lab.is_some()
                            && self.view != View::Resources
                            && self.view != View::Settings
                        {
                            if theme::primary_button(ui, "+ Nueva VM", true)
                                .on_hover_text("Crear una máquina virtual en el laboratorio activo (Ctrl+Alt+N)")
                                .clicked()
                            {
                                self.open_vm_form();
                            }
                            if theme::secondary_button(ui, "+ Nuevo nodo", true)
                                .on_hover_text("Añadir un nodo a la topología lógica")
                                .clicked()
                            {
                                self.open_node_form();
                            }
                        }
                        if ui
                            .button("⟳ Refrescar")
                            .on_hover_text("Recargar laboratorios y estado (Ctrl+R)")
                            .clicked()
                        {
                            self.refresh_labs();
                            self.refresh_state();
                        }
                    });
                });
            });
    }

    /// Barra lateral: laboratorios con filtro, navegación agrupada y resumen.
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(252.0)
            .min_size(216.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                // --- Laboratorios ---
                ui.horizontal(|ui| {
                    sidebar_caption(ui, "Laboratorios");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("+ Nuevo")
                            .on_hover_text("Crear un laboratorio (Ctrl+N)")
                            .clicked()
                        {
                            self.new_lab_name.clear();
                            self.show_new_lab = true;
                        }
                    });
                });
                theme::search_box(
                    ui,
                    "lab-filter",
                    &mut self.lab_filter,
                    "laboratorios",
                    200.0,
                );
                let filter = self.lab_filter.trim().to_lowercase();
                let labs: Vec<_> = self
                    .labs
                    .iter()
                    .filter(|l| {
                        filter.is_empty()
                            || l.name.to_lowercase().contains(&filter)
                            || l.id.to_lowercase().contains(&filter)
                    })
                    .cloned()
                    .collect();
                egui::ScrollArea::vertical()
                    .id_salt("labs-scroll")
                    .max_height(168.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if labs.is_empty() {
                            ui.label(
                                egui::RichText::new(if self.labs.is_empty() {
                                    "Sin laboratorios todavía."
                                } else {
                                    "Ningún laboratorio coincide."
                                })
                                .color(MUTED)
                                .small(),
                            );
                        }
                        for lab in &labs {
                            let selected = self.current_lab.as_deref() == Some(lab.id.as_str());
                            let (fill, stroke) = if selected {
                                (
                                    accent_soft(),
                                    egui::Stroke::new(1.0, mix(BORDER, accent_color(), 0.55)),
                                )
                            } else {
                                (
                                    egui::Color32::TRANSPARENT,
                                    egui::Stroke::new(1.0, egui::Color32::TRANSPARENT),
                                )
                            };
                            egui::Frame::new()
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(egui::CornerRadius::same(7))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (dot, color) = if lab.alive {
                                            ("●", OK_COLOR)
                                        } else {
                                            ("○", MUTED)
                                        };
                                        ui.label(egui::RichText::new(dot).color(color).size(11.0));
                                        let text =
                                            egui::RichText::new(&lab.name).color(TEXT).size(13.0);
                                        if ui
                                            .add(egui::Label::new(text).sense(egui::Sense::click()))
                                            .on_hover_text(format!(
                                                "{} · {}",
                                                lab.name,
                                                if lab.alive { "en marcha" } else { "detenido" }
                                            ))
                                            .clicked()
                                        {
                                            self.select_lab(lab.id.clone());
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .small_button("✕")
                                                    .on_hover_text("Eliminar laboratorio")
                                                    .clicked()
                                                {
                                                    self.confirm_action(ConfirmAction::DeleteLab {
                                                        id: lab.id.clone(),
                                                    });
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    });

                ui.add_space(4.0);
                ui.separator();
                // --- Navegación agrupada ---
                egui::ScrollArea::vertical()
                    .id_salt("nav-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (group, views) in View::groups() {
                            sidebar_caption(ui, group);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            for view in views {
                                let selected = self.view == *view;
                                if nav_item(
                                    ui,
                                    view.icon(),
                                    view.label(),
                                    selected,
                                    view.shortcut(),
                                ) {
                                    self.view = *view;
                                }
                            }
                            ui.spacing_mut().item_spacing.y = 8.0;
                            ui.add_space(2.0);
                        }
                    });

                // --- Resumen fijo abajo ---
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "v{} · egui nativo · {}",
                            env!("CARGO_PKG_VERSION"),
                            self.home.display()
                        ))
                        .color(FAINT)
                        .size(10.5),
                    );
                    if let Some(term) = &self.terminal {
                        let alive = term.alive.load(std::sync::atomic::Ordering::Relaxed);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Terminal").color(MUTED).size(11.5));
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {}",
                                    term.title,
                                    if alive { "· activa" } else { "· cerrada" }
                                ))
                                .color(if alive { OK_COLOR } else { MUTED })
                                .size(11.5),
                            );
                        });
                    }
                    if let Some(lab) = &self.lab_state {
                        let running = lab.vms.iter().filter(|v| v.state == "running").count();
                        ui.horizontal_wrapped(|ui| {
                            theme::badge(
                                ui,
                                &format!("{} VMs · {} en marcha", lab.vms.len(), running),
                                if running > 0 { OK_COLOR } else { MUTED },
                            );
                            theme::badge(ui, &format!("{} bridges", lab.bridges.len()), INFO_COLOR);
                            theme::badge(
                                ui,
                                &format!("{} interfaces", lab.interfaces.len()),
                                MUTED,
                            );
                        });
                    } else if self.current_lab.is_some() {
                        ui.label(egui::RichText::new("Cargando estado…").color(MUTED).small());
                    }
                    ui.separator();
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
                    ui.label(
                        egui::RichText::new(format!("home: {}", self.home.display()))
                            .color(FAINT)
                            .size(11.5),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("F1 atajos · Ctrl+1…9 vistas · Ctrl+R refrescar")
                                .color(FAINT)
                                .size(11.0),
                        );
                    });
                });
            });
    }

    /// Panel central: recursos, bienvenida, carga o la vista activa.
    fn central(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ui, |ui| {
                if self.view == View::Resources {
                    self.view_resources(ui);
                } else if self.current_lab.is_none() {
                    self.welcome(ui);
                } else if self.lab_state.is_none() {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("Cargando laboratorio…").color(MUTED));
                        });
                    });
                } else {
                    match self.view {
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
                }
            });
    }

    /// Pantalla de bienvenida cuando no hay laboratorio activo.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Tu laboratorio, completamente aislado")
                        .size(28.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Cada laboratorio corre en su propio user+net namespace, con bridges, \
                         VLAN y VMs QEMU/KVM directas sobre KVM.",
                    )
                    .size(14.5)
                    .color(MUTED),
                );
                ui.add_space(18.0);
                if theme::primary_button(ui, "＋ Crear mi primer laboratorio", true).clicked() {
                    self.new_lab_name.clear();
                    self.show_new_lab = true;
                }
                ui.add_space(32.0);
            });
            // Tres tarjetas explicativas del flujo de trabajo.
            ui.columns(3, |cols| {
                let cards = [
                    (
                        "◈",
                        "Topología lógica",
                        "Arrastra nodos, conecta puertos con cables y configura routers netns sin salir del lienzo.",
                    ),
                    (
                        "▣",
                        "Máquinas virtuales",
                        "Arranca VMs QEMU/KVM con ISO, cloud-init, instantáneas y consola serial o VNC.",
                    ),
                    (
                        "▤",
                        "Bajo el capó",
                        "Inspecciona bridges, veth, VLAN y taps reales dentro del netns del laboratorio.",
                    ),
                ];
                for (col, (icon, title, text)) in cols.iter_mut().zip(cards) {
                    col.allocate_ui_with_layout(
                        egui::vec2(col.available_width(), 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            theme::card(ui, |ui| {
                                ui.set_min_height(136.0);
                                ui.label(egui::RichText::new(icon).size(22.0).color(accent_color()));
                                ui.add_space(2.0);
                                ui.label(egui::RichText::new(title).strong().size(15.0).color(TEXT));
                                ui.add_space(2.0);
                                ui.label(egui::RichText::new(text).color(MUTED).size(12.5));
                            });
                        },
                    );
                }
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

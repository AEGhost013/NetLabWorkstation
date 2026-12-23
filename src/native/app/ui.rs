//! Bucle de dibujo eframe, barra lateral, toasts y acciones de apertura de formularios.
//!
//! `eframe::App::ui` se ejecuta en cada fotograma del hilo principal. Dentro
//! se atienden los mensajes de los hilos de fondo, se programa el polling y se
//! construyen los paneles de egui de forma inmediata (egui es un modo
//! "inmediato": no se guardan widgets, se dibujan y se consulta su estado en
//! la misma llamada). Los clics devuelven `true` en `.clicked()` y ahí se
//! cambia el estado o se lanza la acción.

use super::*;
use eframe::egui;
use std::time::{Duration, Instant};

/// Aplica el tema oscuro base y ajusta espaciados de widgets una sola vez al
/// arrancar la ventana.
pub(super) fn install_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(8, 13, 24);
    visuals.window_fill = egui::Color32::from_rgb(12, 20, 36);
    visuals.faint_bg_color = egui::Color32::from_rgb(15, 25, 43);
    visuals.selection.bg_fill = egui::Color32::from_rgb(30, 64, 100);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(30, 64, 100);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
}

impl eframe::App for NativeApp {
    /// Un fotograma de la interfaz: procesa mensajes, programa el polling y
    /// dibuja la ventana completa.
    ///
    /// `&mut self` da acceso de lectura/escritura al estado durante el
    /// fotograma; `root_ui` es el contenedor raíz que ofrece egui.
    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // `ctx` es un contenedor clonable (barato, comparte estado interno)
        // que permite pedir repintados desde cualquier parte.
        let ctx = root_ui.ctx().clone();
        // `try_recv` no bloquea: saca todos los mensajes ya disponibles sin
        // esperar a los hilos de fondo.
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }
        // Polling basado en tiempo: cada 5 s la lista de labs y cada 2 s el
        // estado del lab actual (las funciones de refresco ignoran la llamada
        // si ya hay una petición en curso).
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
        // `retain` conserva solo los toasts de menos de 5 segundos.
        self.toasts
            .retain(|t| t.at.elapsed() < Duration::from_secs(5));

        egui::Panel::top("topbar").show(root_ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("NetLab Workstation");
                ui.label(egui::RichText::new("frontend nativo").color(MUTED).small());
                ui.separator();
                let connected = self.connection_error.is_none();
                let (dot, color) = if connected {
                    ("•", OK_COLOR)
                } else {
                    ("•", ERR_COLOR)
                };
                ui.label(egui::RichText::new(dot).color(color));
                if let Some(err) = &self.connection_error {
                    ui.label(egui::RichText::new("sin conexión").color(ERR_COLOR));
                    ui.label(egui::RichText::new(err).color(MUTED).small());
                } else {
                    ui.label(egui::RichText::new(self.client.base()).color(MUTED).small());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refrescar").clicked() {
                        self.refresh_labs();
                        self.refresh_state();
                    }
                    if self.current_lab.is_some() {
                        if ui.button("Nueva VM").clicked() {
                            self.open_vm_form();
                        }
                        if ui.button("Nuevo nodo").clicked() {
                            self.open_node_form();
                        }
                    }
                });
            });
            ui.add_space(2.0);
        });

        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(240.0)
            .show(root_ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.strong("Laboratorios");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("+ Nuevo").clicked() {
                            self.new_lab_name.clear();
                            self.show_new_lab = true;
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(190.0)
                    .id_salt("labs-scroll")
                    .show(ui, |ui| {
                        // Se clona la lista porque el closure de egui toma
                        // prestaciones de `self` mientras se recorre; así se
                        // evita el conflicto del préstamo (borrow checker).
                        let labs = self.labs.clone();
                        if labs.is_empty() {
                            ui.label(egui::RichText::new("Sin laboratorios todavía.").color(MUTED));
                        }
                        for lab in &labs {
                            let selected = self.current_lab.as_deref() == Some(&lab.id);
                            ui.horizontal(|ui| {
                                let dot = if lab.alive { "•" } else { "○" };
                                let color = if lab.alive { OK_COLOR } else { MUTED };
                                ui.label(egui::RichText::new(dot).color(color));
                                if ui.selectable_label(selected, &lab.name).clicked() {
                                    self.select_lab(lab.id.clone());
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("✖")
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
                        }
                    });
                ui.separator();
                ui.strong("Vistas");
                for view in View::ALL {
                    let selected = self.view == view;
                    if ui.selectable_label(selected, view.label()).clicked() {
                        self.view = view;
                    }
                }
                ui.separator();
                if let Some(lab) = &self.lab_state {
                    let running = lab.vms.iter().filter(|v| v.state == "running").count();
                    ui.label(format!("VMs: {} ({} en marcha)", lab.vms.len(), running));
                    ui.label(format!("Bridges: {}", lab.bridges.len()));
                    ui.label(format!("Interfaces: {}", lab.interfaces.len()));
                } else if self.current_lab.is_some() {
                    ui.label(egui::RichText::new("Cargando estado…").color(MUTED));
                }
                if let Some(term) = &self.terminal {
                    ui.separator();
                    let alive = term.alive.load(std::sync::atomic::Ordering::Relaxed);
                    ui.label(format!(
                        "Terminal: {} {}",
                        term.title,
                        if alive { "(activa)" } else { "(cerrada)" }
                    ));
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "v{} · nativo egui",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .color(MUTED)
                        .small(),
                    );
                    ui.label(
                        egui::RichText::new(format!("home: {}", self.home.display()))
                            .color(MUTED)
                            .small(),
                    );
                });
            });

        egui::CentralPanel::default().show(root_ui, |ui| {
            // Recursos (ISOs/imágenes) no depende de un laboratorio activo.
            if self.view == View::Resources {
                self.view_resources(ui);
            } else if self.current_lab.is_none() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        // Separador vertical para centrar el mensaje de bienvenida.
                        ui.add_space(80.0);
                        ui.heading("Tu laboratorio, completamente aislado");
                        ui.label("Cada laboratorio corre en su propio user+net namespace.");
                        ui.add_space(8.0);
                        if ui.button("Crear mi primer laboratorio").clicked() {
                            self.new_lab_name.clear();
                            self.show_new_lab = true;
                        }
                    });
                });
            } else if self.lab_state.is_none() {
                ui.centered_and_justified(|ui| ui.label("Cargando laboratorio…"));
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

        // Los diálogos y toasts se dibujan como capas flotantes encima.
        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);

        // egui solo repinta ante interacciones del usuario; si hay que
        // animar o esperar resultados, se pide un repintado diferido.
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
    /// Dibuja los toasts en una capa flotante abajo a la derecha.
    ///
    /// Copia los textos a un `Vec` antes de entrar en el closure de egui para
    /// no mantener prestado `self.toasts` mientras se dibuja.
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
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
            .show(ctx, |ui| {
                for (text, error) in toasts {
                    let color = if error { ERR_COLOR } else { OK_COLOR };
                    let frame = egui::Frame::group(ui.style())
                        .stroke(egui::Stroke::new(1.0, color))
                        .fill(egui::Color32::from_rgb(10, 18, 32));
                    frame.show(ui, |ui| {
                        ui.label(egui::RichText::new(text).color(color));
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
        // Si el nodo no tiene configuración de router, se usan valores por
        // defecto (`unwrap_or_default`).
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
    ///
    /// Los `String` se clonan porque el closure del hilo se queda con una
    /// copia (`move`) y además se necesita el nombre para etiquetar el `Msg`.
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

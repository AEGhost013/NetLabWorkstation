//! Bucle de dibujo eframe y apertura de formularios.

use super::*;
use crate::protocol::LabType;
use eframe::egui;
use std::time::{Duration, Instant};

/// Duración del fundido de salida de la pantalla de carga.
const BOOT_FADE_SECS: f32 = 0.32;

/// Los avisos normales duran unos segundos; los errores permanecen más tiempo
/// para que el usuario pueda leerlos antes de desaparecer.
pub(in crate::native) fn toast_lifetime(error: bool) -> Duration {
    if error {
        Duration::from_secs(12)
    } else {
        Duration::from_secs(5)
    }
}

impl eframe::App for NativeApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.close_all_windows();
        self.flush_window_prefs();
        self.flush_appearance_blocking();
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        self.status_hint = None;
        self.handle_exit_requests(&ctx);
        help::begin_frame(&ctx);
        help::sync_mode(&ctx, self.help_mode);
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }
        self.sync_theme(&ctx);
        if !self.boot.booted {
            self.show_boot_screen(&ctx, 1.0);
            self.dialog_confirm(&ctx);
            ctx.request_repaint_after(Duration::from_millis(80));
            return;
        }
        if self.view != View::Welcome {
            self.welcome_visible_last_frame = false;
        }
        let now = Instant::now();
        let mut fade_alpha = 0.0;
        if let Some(ready_at) = self.boot.ready_at {
            let elapsed = now.duration_since(ready_at).as_secs_f32();
            let t = (elapsed / BOOT_FADE_SECS).clamp(0.0, 1.0);
            if t >= 1.0 {
                self.boot.ready_at = None;
            } else {
                fade_alpha = 1.0 - t;
            }
        }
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
        self.flush_appearance_if_due(now);
        self.handle_resource_drop(&ctx);
        self.toasts
            .retain(|toast| toast.at.elapsed() < toast_lifetime(toast.error));

        self.show_shell(root_ui, &ctx);
        if let Some(popup) = help::take_popup(&ctx) {
            self.help_popup = Some(popup);
            self.help_mode = false;
        }
        // Propaga también los cambios hechos fuera de los helpers (Esc).
        help::sync_mode(&ctx, self.help_mode);
        self.help_mode = help::is_mode(&ctx);
        self.status_hint = help::latest_hint(&ctx);
        self.show_terminal_windows(&ctx);
        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);
        self.handle_window_chrome(&ctx);
        if self.help_mode {
            ctx.set_cursor_icon(egui::CursorIcon::Help);
        }
        self.save_window_prefs_if_due(now);
        if fade_alpha > 0.0 {
            self.show_boot_screen(&ctx, fade_alpha);
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.appearance_dirty {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        if self.state_inflight
            || self.labs_inflight
            || self.jobs_inflight
            || !self.lab_card_summaries_inflight.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.view == View::Topology
            || self.view == View::Plugins
            || (self.bottom_drawer_visible && self.drawer_tab == DrawerTab::Hood)
        {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.settings_inflight
            || self.isos_inflight
            || self.plugins_inflight
            || self.resource_inflight
            || self.resource_tree_inflight
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if let Some(term) = &self.terminal {
            if term.alive.load(std::sync::atomic::Ordering::Relaxed) {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
        if self.windows.iter().any(|win| match &win.content {
            WindowContent::Serial(session) => {
                session.alive.load(std::sync::atomic::Ordering::Relaxed)
            }
            WindowContent::Vnc(vnc) => vnc.alive.load(std::sync::atomic::Ordering::Relaxed),
        }) {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}

impl NativeApp {
    /// Dibuja la pantalla de carga centrada sobre toda la ventana. Con
    /// `opacity < 1.0` se usa como fundido de salida sobre la interfaz ya lista.
    fn show_boot_screen(&mut self, ctx: &egui::Context, opacity: f32) {
        use crate::native::boot::BootStepStatus;

        let steps = self.boot.steps.clone();
        let error = self.boot.error.clone();
        let failed = self.boot.is_failed();
        let show_diagnostics = self.boot.show_diagnostics;
        let preflight = self.preflight.clone();
        let mut retry = false;
        let mut toggle_diagnostics = false;
        let mut close = false;

        let rect = ctx.content_rect();
        let background = palette().canvas_fill;
        egui::Area::new(egui::Id::unique("boot-screen"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                let full = egui::Rect::from_min_size(rect.min, rect.size());
                ui.painter().rect_filled(full, 0.0, background);
                let _ = ui.interact(
                    full,
                    egui::Id::unique("boot-screen-block"),
                    egui::Sense::click(),
                );
            });
        let card_width = (rect.width() - 48.0).clamp(360.0, 680.0);
        egui::Window::new("NetLab Workstation")
            .id(egui::Id::unique("boot-screen-window"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .frame(egui::Frame::new())
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .corner_radius(egui::CornerRadius::same(RADIUS_SM))
                    .inner_margin(egui::Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(card_width - 48.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(egui_phosphor::regular::NETWORK)
                                    .size(28.0)
                                    .color(palette().accent),
                            );
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new("NetLab Workstation")
                                        .size(22.0)
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "v{} · Laboratorios de red aislados",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .small()
                                    .color(palette().muted),
                                );
                            });
                        });
                        ui.add_space(SPACE_LG);

                                    for (index, step) in steps.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(24.0, 24.0),
                                                egui::Layout::centered_and_justified(
                                                    egui::Direction::TopDown,
                                                ),
                                                |ui| match step.status {
                                                    BootStepStatus::Running => {
                                                        ui.add(egui::Spinner::new().size(18.0));
                                                    }
                                                    BootStepStatus::Done => {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                egui_phosphor::regular::CHECK_CIRCLE,
                                                            )
                                                            .size(18.0)
                                                            .color(palette().running),
                                                        );
                                                    }
                                                    BootStepStatus::Failed => {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                egui_phosphor::regular::X_CIRCLE,
                                                            )
                                                            .size(18.0)
                                                            .color(palette().err),
                                                        );
                                                    }
                                                    BootStepStatus::Pending => {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                egui_phosphor::regular::CIRCLE,
                                                            )
                                                            .size(16.0)
                                                            .color(palette().muted),
                                                        );
                                                    }
                                                },
                                            );
                                            ui.vertical(|ui| {
                                                let title_color = match step.status {
                                                    BootStepStatus::Pending => {
                                                        palette().muted
                                                    }
                                                    BootStepStatus::Failed => palette().err,
                                                    _ => palette().text,
                                                };
                                                ui.label(
                                                    egui::RichText::new(step.title)
                                                        .strong()
                                                        .color(title_color),
                                                );
                                                ui.label(
                                                    egui::RichText::new(&step.detail)
                                                        .small()
                                                        .color(
                                                            if step.status
                                                                == BootStepStatus::Failed
                                                            {
                                                                palette().err
                                                            } else {
                                                                palette().muted
                                                            },
                                                        ),
                                                );
                                            });
                                        });
                                        if index + 1 < steps.len() {
                                            ui.add_space(SPACE_XS);
                                        }
                                    }

                                    if !failed {
                                        ui.add_space(SPACE_MD);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(
                                                    "Si el arranque tarda demasiado, puedes cerrar la ventana.",
                                                )
                                                .small()
                                                .color(palette().muted),
                                            );
                                            if ui.button("Cerrar").clicked() {
                                                close = true;
                                            }
                                        });
                                    }
                                    if failed {
                                        ui.add_space(SPACE_MD);
                                        egui::Frame::new()
                                            .fill(palette().panel_fill)
                                            .stroke(egui::Stroke::new(1.0, palette().err))
                                            .corner_radius(egui::CornerRadius::same(RADIUS_SM))
                                            .inner_margin(egui::Margin::same(12))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.strong(
                                                    "No se pudo completar el arranque",
                                                );
                                                if let Some(message) = &error {
                                                    ui.label(
                                                        egui::RichText::new(message)
                                                            .color(palette().err),
                                                    );
                                                }
                                                ui.add_space(SPACE_SM);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui.button("Reintentar").clicked() {
                                                        retry = true;
                                                    }
                                                    let diag_label = if show_diagnostics {
                                                        "Ocultar diagnóstico preflight"
                                                    } else {
                                                        "Ver diagnóstico preflight"
                                                    };
                                                    if ui.button(diag_label).clicked() {
                                                        toggle_diagnostics = true;
                                                    }
                                                    if ui.button("Cerrar").clicked() {
                                                        close = true;
                                                    }
                                                });
                                                if show_diagnostics {
                                                    ui.add_space(SPACE_SM);
                                                    if let Some(res) = &preflight {
                                                        ui.label(format!(
                                                            "Preflight: {} comprobación(es), requisitos obligatorios {}.",
                                                            res.checks.len(),
                                                            if res.all_required_ok {
                                                                "correctos"
                                                            } else {
                                                                "con fallos"
                                                            }
                                                        ));
                                                        egui::ScrollArea::vertical()
                                                            .max_height(180.0)
                                                            .show(ui, |ui| {
                                                                egui::Grid::new(
                                                                    "boot-preflight-grid",
                                                                )
                                                                .striped(true)
                                                                .num_columns(2)
                                                                .show(ui, |ui| {
                                                                    ui.strong("Estado");
                                                                    ui.strong("Comprobación y detalle");
                                                                    ui.end_row();
                                                                    for check in &res.checks {
                                                                        let (label, color) =
                                                                            if check.ok {
                                                                                (
                                                                                    "OK",
                                                                                    palette()
                                                                                        .running,
                                                                                )
                                                                            } else if check
                                                                                .required
                                                                            {
                                                                                (
                                                                                    "FALLO",
                                                                                    palette().err,
                                                                                )
                                                                            } else {
                                                                                (
                                                                                    "AVISO",
                                                                                    palette().warn,
                                                                                )
                                                                            };
                                                                        ui.label(
                                                                            egui::RichText::new(
                                                                                label,
                                                                            )
                                                                            .strong()
                                                                            .color(color),
                                                                        );
                                                                        ui.label(format!(
                                                                            "{} — {}",
                                                                            check.name,
                                                                            check.detail
                                                                        ));
                                                                        ui.end_row();
                                                                    }
                                                                });
                                                            });
                                                    } else {
                                                        ui.label(
                                                            egui::RichText::new(
                                                                "El diagnóstico del preflight aún no está disponible. Vuelve a intentarlo.",
                                                            )
                                                            .color(palette().muted),
                                                        );
                                                    }
                                                }
                                            });
                                    }
                    });
            });

        if retry {
            self.retry_boot();
        }
        if toggle_diagnostics {
            let next = !self.boot.show_diagnostics;
            self.boot.show_diagnostics = next;
            if next && self.preflight.is_none() {
                self.refresh_local_preflight();
            }
        }
        if close {
            self.confirm_action(ConfirmAction::Exit);
        }
    }

    /// Intercepta el cierre de la ventana principal para pedir confirmación.
    /// El cierre real solo se permite tras confirmar en el diálogo de salida.
    fn handle_exit_requests(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested && !self.exit_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.confirm.is_none() {
                self.confirm_action(ConfirmAction::Exit);
            }
        }
        if self.exit_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Solicita la salida de la aplicación mostrando antes la confirmación.
    pub(in crate::native) fn request_exit(&mut self) {
        if self.confirm.is_none() {
            self.confirm_action(ConfirmAction::Exit);
        }
    }

    /// Detecta el borde de la ventana principal sin decoraciones nativas y
    /// actualiza el cursor o inicia el redimensionado al pulsar en él.
    fn handle_window_chrome(&self, ctx: &egui::Context) {
        let (pointer, pressed, maximized) = ctx.input(|input| {
            (
                input.pointer.hover_pos(),
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.viewport().maximized.unwrap_or(false),
            )
        });
        if maximized {
            return;
        }
        let Some(pos) = pointer else {
            return;
        };
        // No redimensionar si el puntero está sobre una capa superior
        // (diálogo, menú, panel flotante o toast).
        if ctx
            .layer_id_at(pos)
            .is_some_and(|layer| layer != egui::LayerId::background())
        {
            return;
        }
        let Some(direction) =
            window_resize_direction(pos, ctx.content_rect(), WINDOW_RESIZE_BORDER)
        else {
            return;
        };
        use egui::ResizeDirection as Dir;
        let icon = match direction {
            Dir::North | Dir::South => egui::CursorIcon::ResizeVertical,
            Dir::East | Dir::West => egui::CursorIcon::ResizeHorizontal,
            Dir::NorthEast | Dir::SouthWest => egui::CursorIcon::ResizeNeSw,
            Dir::NorthWest | Dir::SouthEast => egui::CursorIcon::ResizeNwSe,
        };
        ctx.set_cursor_icon(icon);
        if pressed {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
    }

    /// Sube a la carpeta actual de la biblioteca los archivos soltados sobre la
    /// vista «Recursos». Cada archivo se sube en segundo plano y notifica con toast.
    fn handle_resource_drop(&mut self, ctx: &egui::Context) {
        if self.view != View::Resources {
            return;
        }
        let dropped = ctx.input(|input| input.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let dir = self.resource_current.clone();
        for file in dropped {
            let source = file.path().to_path_buf();
            if !source.is_file() {
                continue;
            }
            let label = format!("Subir {}", base_name(&source.to_string_lossy()));
            let target_dir = dir.clone();
            self.spawn_action(&label, move |client| {
                let entry = client.upload_resource_file(&target_dir, &source, false)?;
                Ok(entry.path)
            });
        }
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        let toasts: Vec<(String, bool)> = self
            .toasts
            .iter()
            .map(|toast| (toast.text.clone(), toast.error))
            .collect();
        if toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toast-stack"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
            .show(ctx, |ui| {
                for (text, error) in toasts {
                    let (color, icon) = if error {
                        (palette().err, egui_phosphor::regular::X_CIRCLE)
                    } else {
                        (palette().accent, egui_phosphor::regular::CHECK_CIRCLE)
                    };
                    let frame = egui::Frame::group(ui.style())
                        .stroke(egui::Stroke::new(1.0, color))
                        .fill(palette().panel_fill)
                        .corner_radius(egui::CornerRadius::same(RADIUS_SM));
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(icon).color(color));
                            ui.label(egui::RichText::new(text).color(palette().text));
                        });
                    });
                }
            });
    }

    /// Abre el alta de laboratorio con el nombre vacío y el tipo por defecto.
    pub(in crate::native) fn open_new_lab_dialog(&mut self) {
        self.new_lab_name.clear();
        self.new_lab_type = LabType::HighLevel;
        self.show_new_lab = true;
    }

    pub(in crate::native) fn open_vm_form(&mut self) {
        let bridge = self
            .lab_state
            .as_ref()
            .and_then(|state| state.bridges.first())
            .map(|bridge| bridge.name.clone())
            .unwrap_or_else(|| "lab0".into());
        self.open_vm_form_on(&bridge);
    }

    pub(in crate::native) fn open_vm_form_on(&mut self, bridge: &str) {
        self.vm_form = VmForm::new(bridge);
        self.vm_form_error = None;
        self.show_vm_form = true;
        self.refresh_isos();
        if self.resource_tree.is_empty() {
            self.spawn_task(|client| Msg::ResourceTree(client.resource_tree()));
        }
    }

    /// Abre el editor de configuración (RAM, vCPU y disco) de una VM.
    pub(in crate::native) fn open_vm_config_editor(&mut self, vm_name: &str) {
        let Some(vm) = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.vms.iter().find(|vm| vm.name == vm_name))
        else {
            return;
        };
        self.vm_config_edit = Some(VmConfigForm {
            vm: vm.name.clone(),
            memory_mb: vm.memory_mb,
            cpus: vm.cpus,
            disk_gb: vm.disk_gb,
        });
    }

    /// Abre el editor de carpetas compartidas de una VM existente.
    pub(in crate::native) fn open_shared_folders(&mut self, vm_name: &str) {
        let folders = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.vms.iter().find(|vm| vm.name == vm_name))
            .map(|vm| vm.shared_folders.clone())
            .unwrap_or_default();
        self.shared_edit_vm = Some(vm_name.to_string());
        self.shared_edit_folders = folders;
        self.spawn_task(|client| Msg::ResourceTree(client.resource_tree()));
    }

    pub(in crate::native) fn open_node_form(&mut self) {
        self.node_form = NodeForm::default();
        self.node_form_error = None;
        self.show_node_form = true;
        self.refresh_isos();
    }

    /// Abre el editor de color e icono de un nodo lógico existente.
    pub(in crate::native) fn open_node_appearance(&mut self, node_id: &str) {
        let Some(node) = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.logical.nodes.iter().find(|node| node.id == node_id))
        else {
            return;
        };
        self.node_appearance = Some(NodeAppearanceForm {
            node_id: node.id.clone(),
            node_name: node.name.clone(),
            kind: node.kind,
            color: node.color.clone(),
            icon: node.icon.clone(),
        });
    }

    pub(in crate::native) fn open_router_form(&mut self, node_id: &str) {
        let Some(lab) = &self.lab_state else { return };
        let Some(node) = lab.logical.nodes.iter().find(|node| node.id == node_id) else {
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
                .map(|port| (port.id.clone(), port.ipv4.clone().unwrap_or_default()))
                .collect(),
        });
    }

    pub(in crate::native) fn open_iso_editor(&mut self, vm_name: &str, current: Option<&str>) {
        self.iso_edit_vm = Some(vm_name.to_string());
        self.iso_edit_value = current.unwrap_or("").to_string();
        self.refresh_isos();
    }

    pub(in crate::native) fn open_snapshots(&mut self, vm_name: &str) {
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        let vm = vm_name.to_string();
        self.snapshot_vm = Some(vm.clone());
        self.snapshot_list = None;
        self.snapshot_new.clear();
        self.spawn_task(move |client| {
            let result = client.snapshots(&lab_id, &vm);
            Msg::Snapshots { vm, result }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::toast_lifetime;
    use std::time::Duration;

    #[test]
    fn los_errores_permanecen_mas_que_los_avisos() {
        assert!(toast_lifetime(true) > toast_lifetime(false));
        assert_eq!(toast_lifetime(false), Duration::from_secs(5));
    }
}

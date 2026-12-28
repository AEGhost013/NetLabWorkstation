//! Bucle de dibujo eframe y apertura de formularios.

use super::*;
use eframe::egui;
use std::time::{Duration, Instant};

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
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(msg);
        }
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
        self.sync_theme(&ctx);
        self.flush_appearance_if_due(now);
        self.handle_resource_drop(&ctx);
        self.toasts
            .retain(|toast| toast.at.elapsed() < toast_lifetime(toast.error));

        self.show_shell(root_ui, &ctx);
        self.show_terminal_windows(&ctx);
        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);
        self.handle_window_chrome(&ctx);
        self.save_window_prefs_if_due(now);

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

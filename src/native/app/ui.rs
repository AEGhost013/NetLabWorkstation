//! Bucle de dibujo eframe y apertura de formularios.

use super::*;
use eframe::egui;
use std::time::{Duration, Instant};

pub(super) fn install_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL_FILL;
    visuals.window_fill = PANEL_FILL;
    visuals.window_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 58, 74));
    visuals.window_corner_radius = egui::CornerRadius::same(2);
    visuals.faint_bg_color = RIBBON_FILL;
    visuals.selection.bg_fill = egui::Color32::from_rgb(30, 64, 100);
    visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(56, 189, 248));

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(2);
    }
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(30, 64, 100);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
}

impl eframe::App for NativeApp {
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
        self.toasts
            .retain(|toast| toast.at.elapsed() < Duration::from_secs(5));

        self.show_shell(root_ui, &ctx);
        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);

        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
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
        if let Some(term) = &self.terminal {
            if term.alive.load(std::sync::atomic::Ordering::Relaxed) {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
    }
}

impl NativeApp {
    fn show_toasts(&mut self, ctx: &egui::Context) {
        let toasts: Vec<(String, bool)> = self
            .toasts
            .iter()
            .map(|toast| (toast.text.clone(), toast.error))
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
        self.spawn_task(|client| Msg::Isos(client.isos()));
    }

    pub(in crate::native) fn open_node_form(&mut self) {
        self.node_form = NodeForm::default();
        self.node_form_error = None;
        self.show_node_form = true;
        self.spawn_task(|client| Msg::Isos(client.isos()));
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
        self.spawn_task(|client| Msg::Isos(client.isos()));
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

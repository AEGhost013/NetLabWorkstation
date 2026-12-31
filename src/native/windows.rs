//! Ventanas flotantes integradas y nativas para consolas seriales y VNC.
//!
//! Cada equipo virtual del laboratorio actual puede abrir su consola serial y
//! su pantalla VNC en una ventana independiente (`egui::Window` o viewport
//! nativo del SO, según [`WindowMode`]). Las ventanas se pueden colocar con
//! plantillas, guardar/aplicar una disposición personalizada y persisten en
//! `<home>/native-windows.json`. Los shells del cajón inferior siguen usando
//! `NativeApp::terminal` y no pasan por este módulo.

use crate::native::api::enc;
use crate::native::app::*;
use crate::native::terminal::{connect_terminal, draw_terminal_session};
use crate::native::vnc::{close_vnc_session, connect_vnc, draw_vnc_session};
use crate::native::window_layout::{
    arrange, cascade_slot, clamp_geometry, LayoutTemplate, WindowGeometry, WindowKind, WindowMode,
    Workspace, WINDOW_GAP, WINDOW_PREFS_FILE,
};
use eframe::egui;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Clave estable de una ventana: `serial:<lab>/<vm>` o `vnc:<lab>/<vm>`.
fn window_key(kind: WindowKind, lab: &str, vm: &str) -> String {
    format!("{}:{}/{}", kind.key_prefix(), lab, vm)
}

/// Identificador egui del viewport nativo de una ventana.
fn viewport_id(key: &str) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("netlab-terminal-window", key))
}

impl NativeApp {
    /// Rectángulo de trabajo para colocar ventanas: el área de la app para
    /// ventanas integradas o el monitor para ventanas nativas.
    pub(in crate::native) fn window_workspace(&self, ctx: &egui::Context) -> Workspace {
        if self.window_prefs.mode == WindowMode::Native {
            let monitor = ctx.input(|i| i.viewport().monitor_size);
            if let Some(size) = monitor {
                return Workspace::new(0.0, 0.0, size.x, size.y);
            }
        }
        let rect = ctx.content_rect();
        Workspace::new(rect.min.x, rect.min.y, rect.width(), rect.height())
    }

    /// Abre la ventana de consola serial o VNC de una VM. Si ya existe, la
    /// trae al frente en lugar de duplicarla. Requiere un laboratorio actual.
    pub(in crate::native) fn open_terminal_window(
        &mut self,
        ctx: &egui::Context,
        kind: WindowKind,
        vm: &str,
    ) {
        let Some(lab) = self.current_lab.clone() else {
            self.toast("Selecciona un laboratorio para abrir ventanas", true);
            return;
        };
        let key = window_key(kind, &lab, vm);
        if let Some(win) = self.windows.iter_mut().find(|win| win.key == key) {
            win.focus_requested = true;
            if let WindowContent::Serial(session) = &win.content {
                session
                    .focus_pending
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
            if self.window_prefs.mode == WindowMode::Native {
                ctx.send_viewport_cmd_to(viewport_id(&key), egui::ViewportCommand::Focus);
            }
            ctx.request_repaint();
            return;
        }

        let title = kind.title(vm);
        let content = match kind {
            WindowKind::Serial => {
                let path = format!("/ws/labs/{}/vms/{}/serial", enc(&lab), enc(vm));
                WindowContent::Serial(connect_terminal(
                    self.client.clone(),
                    ctx,
                    path,
                    title.clone(),
                ))
            }
            WindowKind::Vnc => WindowContent::Vnc(connect_vnc(
                self.client.clone(),
                ctx,
                &lab,
                vm,
                title.clone(),
            )),
        };

        let workspace = self.window_workspace(ctx);
        // La última geometría usada manda sobre una disposición guardada
        // antigua: si el usuario movió o redimensionó la ventana, se respeta.
        let saved = self
            .window_prefs
            .geometries
            .get(&key)
            .copied()
            .or_else(|| self.window_prefs.saved_layout.get(&key).copied());
        let geometry = match saved {
            Some(geometry) => clamp_geometry(geometry, workspace),
            None => {
                let (width, height) = kind.default_size();
                cascade_slot(workspace, width, height, self.windows.len())
            }
        };
        self.windows.push(TerminalWindow {
            key,
            kind,
            title,
            content,
            geometry,
            pending_geometry: true,
            focus_requested: true,
        });
        ctx.request_repaint();
    }

    /// Cierra una ventana concreta y avisa a su sesión remota.
    pub(in crate::native) fn close_window(&mut self, key: &str) {
        let Some(index) = self.windows.iter().position(|win| win.key == key) else {
            return;
        };
        let win = self.windows.remove(index);
        self.window_prefs
            .geometries
            .insert(win.key.clone(), win.geometry);
        self.window_prefs_dirty = true;
        match win.content {
            WindowContent::Serial(session) => {
                session.alive.store(false, Ordering::SeqCst);
                let _ = session.input.send(TermCmd::Close);
            }
            WindowContent::Vnc(vnc) => close_vnc_session(vnc),
        }
        self.flush_window_prefs();
    }

    /// Cierra todas las ventanas de consola/VNC (cambio de laboratorio o cierre).
    pub(in crate::native) fn close_all_windows(&mut self) {
        let windows = std::mem::take(&mut self.windows);
        if windows.is_empty() {
            self.flush_window_prefs();
            return;
        }
        for win in windows {
            self.window_prefs
                .geometries
                .insert(win.key.clone(), win.geometry);
            self.window_prefs_dirty = true;
            match win.content {
                WindowContent::Serial(session) => {
                    session.alive.store(false, Ordering::SeqCst);
                    let _ = session.input.send(TermCmd::Close);
                }
                WindowContent::Vnc(vnc) => close_vnc_session(vnc),
            }
        }
        self.flush_window_prefs();
    }

    /// Trae al frente una ventana ya abierta.
    pub(in crate::native) fn focus_window(&mut self, key: &str, ctx: &egui::Context) {
        if let Some(win) = self.windows.iter_mut().find(|win| win.key == key) {
            win.focus_requested = true;
            if let WindowContent::Serial(session) = &win.content {
                session
                    .focus_pending
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        if self.window_prefs.mode == WindowMode::Native {
            ctx.send_viewport_cmd_to(viewport_id(key), egui::ViewportCommand::Focus);
        }
        ctx.request_repaint();
    }

    /// Abre las ventanas de un tipo para todas las VMs en marcha del
    /// laboratorio actual (incluidos routers y switches virtualizados).
    pub(in crate::native) fn open_running_vm_windows(
        &mut self,
        ctx: &egui::Context,
        kind: WindowKind,
    ) {
        let vms: Vec<String> = self
            .lab_state
            .as_ref()
            .map(|state| {
                state
                    .vms
                    .iter()
                    .filter(|vm| vm.state == "running" && (kind == WindowKind::Serial || vm.vnc))
                    .map(|vm| vm.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        if vms.is_empty() {
            let message = match kind {
                WindowKind::Serial => "No hay VMs en marcha para abrir consolas seriales",
                WindowKind::Vnc => "No hay VMs en marcha con salida VNC configurada",
            };
            self.toast(message, true);
            return;
        }
        for vm in &vms {
            self.open_terminal_window(ctx, kind, vm);
        }
        let label = match kind {
            WindowKind::Serial => "consolas seriales",
            WindowKind::Vnc => "pantallas VNC",
        };
        self.toast(
            format!("{} ventanas de {} disponibles", vms.len(), label),
            false,
        );
    }

    /// Cambia entre ventanas integradas y nativas, conservando geometrías.
    pub(in crate::native) fn set_window_mode(&mut self, mode: WindowMode) {
        if self.window_prefs.mode == mode {
            return;
        }
        self.window_prefs.mode = mode;
        self.window_prefs_dirty = true;
        for win in &mut self.windows {
            win.pending_geometry = true;
            win.focus_requested = true;
        }
        self.flush_window_prefs();
        self.toast(format!("Modo de ventanas: {}", mode.label()), false);
    }

    /// Aplica una plantilla de disposición a las ventanas abiertas.
    pub(in crate::native) fn apply_layout_template(
        &mut self,
        ctx: &egui::Context,
        template: LayoutTemplate,
    ) {
        if self.windows.is_empty() {
            self.toast(
                "Abre al menos una ventana para aplicar una disposición",
                true,
            );
            return;
        }
        let workspace = self.window_workspace(ctx);
        let current: Vec<WindowGeometry> = self
            .windows
            .iter()
            .map(|win| clamp_geometry(win.geometry, workspace))
            .collect();
        let arranged = arrange(template, &current, workspace, WINDOW_GAP);
        for (win, geometry) in self.windows.iter_mut().zip(arranged) {
            win.geometry = geometry;
            win.pending_geometry = true;
        }
        self.record_window_geometries();
        self.flush_window_prefs();
        self.toast(
            format!("Disposición aplicada: {}", template.short_label()),
            false,
        );
    }

    /// Guarda la disposición actual de las ventanas abiertas.
    pub(in crate::native) fn save_window_layout(&mut self) {
        if self.windows.is_empty() {
            self.toast(
                "No hay ventanas abiertas para guardar una disposición",
                true,
            );
            return;
        }
        self.window_prefs.saved_layout = self
            .windows
            .iter()
            .map(|win| (win.key.clone(), win.geometry))
            .collect();
        self.record_window_geometries();
        self.flush_window_prefs();
        self.toast(
            format!(
                "Disposición guardada ({} ventana{})",
                self.windows.len(),
                if self.windows.len() == 1 { "" } else { "s" }
            ),
            false,
        );
    }

    /// Aplica la disposición guardada a las ventanas abiertas que coincidan.
    pub(in crate::native) fn apply_saved_window_layout(&mut self, ctx: &egui::Context) {
        if self.window_prefs.saved_layout.is_empty() {
            self.toast(
                "No hay disposición guardada; coloca las ventanas y pulsa «Guardar»",
                true,
            );
            return;
        }
        let workspace = self.window_workspace(ctx);
        let saved = self.window_prefs.saved_layout.clone();
        let mut applied = 0usize;
        for win in &mut self.windows {
            if let Some(geometry) = saved.get(&win.key).copied() {
                win.geometry = clamp_geometry(geometry, workspace);
                win.pending_geometry = true;
                win.focus_requested = true;
                applied += 1;
            }
        }
        if applied == 0 {
            self.toast(
                "La disposición guardada no coincide con las ventanas abiertas",
                true,
            );
            return;
        }
        self.record_window_geometries();
        self.flush_window_prefs();
        self.toast(
            format!("Disposición guardada aplicada ({applied} ventanas)"),
            false,
        );
    }

    /// Recoloca las ventanas en cascada con su tamaño inicial.
    pub(in crate::native) fn reset_window_layout(&mut self, ctx: &egui::Context) {
        if self.windows.is_empty() {
            self.toast("No hay ventanas abiertas", true);
            return;
        }
        let workspace = self.window_workspace(ctx);
        for (index, win) in self.windows.iter_mut().enumerate() {
            let (width, height) = win.kind.default_size();
            win.geometry = cascade_slot(workspace, width, height, index);
            win.pending_geometry = true;
        }
        self.record_window_geometries();
        self.flush_window_prefs();
        self.toast("Disposición restablecida en cascada", false);
    }

    fn record_window_geometries(&mut self) {
        for win in &self.windows {
            let changed = self
                .window_prefs
                .geometries
                .get(&win.key)
                .is_none_or(|geometry| !geometry.same_as(&win.geometry));
            if changed {
                self.window_prefs
                    .geometries
                    .insert(win.key.clone(), win.geometry);
                self.window_prefs_dirty = true;
            }
        }
    }

    /// Guarda las preferencias de ventanas si hay cambios pendientes.
    pub(in crate::native) fn flush_window_prefs(&mut self) {
        if !self.window_prefs_dirty {
            return;
        }
        if let Err(err) = self.window_prefs.save(&self.home) {
            tracing::warn!(
                "no se pudo guardar {}: {err}",
                self.home.join(WINDOW_PREFS_FILE).display()
            );
        }
        self.window_prefs_dirty = false;
        self.last_window_prefs_save = Instant::now();
    }

    /// Guarda preferencias como mucho cada dos segundos durante arrastres.
    pub(in crate::native) fn save_window_prefs_if_due(&mut self, now: Instant) {
        if self.window_prefs_dirty
            && now.duration_since(self.last_window_prefs_save) > Duration::from_secs(2)
        {
            self.flush_window_prefs();
        }
    }

    /// Dibuja todas las ventanas abiertas en el modo configurado.
    pub(in crate::native) fn show_terminal_windows(&mut self, ctx: &egui::Context) {
        if self.windows.is_empty() {
            return;
        }
        let mode = self.window_prefs.mode;
        let workspace = self.window_workspace(ctx);
        let mut windows = std::mem::take(&mut self.windows);
        let mut to_close: Vec<String> = Vec::new();

        for win in &mut windows {
            if win.pending_geometry {
                win.geometry = clamp_geometry(win.geometry, workspace);
            }
            if win.focus_requested {
                if let WindowContent::Serial(session) = &win.content {
                    session
                        .focus_pending
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            let mut close = false;
            match mode {
                WindowMode::Floating => {
                    let mut open = true;
                    let mut builder = egui::Window::new(&win.title)
                        .id(egui::Id::unique(("netlab-terminal-window", &win.key)))
                        .open(&mut open)
                        .collapsible(false)
                        .movable(true)
                        .resizable(true)
                        .default_pos(egui::pos2(win.geometry.x, win.geometry.y))
                        .default_size(egui::vec2(win.geometry.width, win.geometry.height))
                        .min_size(egui::vec2(
                            crate::native::window_layout::MIN_WINDOW_WIDTH.min(win.geometry.width),
                            crate::native::window_layout::MIN_WINDOW_HEIGHT
                                .min(win.geometry.height),
                        ));
                    if win.pending_geometry {
                        builder = builder
                            .current_pos(egui::pos2(win.geometry.x, win.geometry.y))
                            .fixed_size(egui::vec2(win.geometry.width, win.geometry.height));
                    }
                    if let Some(response) = builder.show(ctx, |ui| draw_window_body(ui, win)) {
                        let rect = response.response.rect;
                        win.geometry = WindowGeometry::new(
                            rect.min.x,
                            rect.min.y,
                            rect.width(),
                            rect.height(),
                        );
                        if win.focus_requested {
                            // Trae la ventana al frente sin quitar el foco de
                            // teclado a la terminal o pantalla VNC.
                            ctx.move_to_top(response.response.layer_id);
                        }
                        if response.inner.unwrap_or(false) {
                            close = true;
                        }
                    }
                    if !open {
                        close = true;
                    }
                }
                WindowMode::Native => {
                    let vp_id = viewport_id(&win.key);
                    let mut builder = egui::ViewportBuilder::default()
                        .with_title(&win.title)
                        .with_resizable(true)
                        .with_min_inner_size([
                            crate::native::window_layout::MIN_WINDOW_WIDTH,
                            crate::native::window_layout::MIN_WINDOW_HEIGHT,
                        ]);
                    let pending = win.pending_geometry;
                    if pending {
                        builder = builder
                            .with_position(egui::pos2(win.geometry.x, win.geometry.y))
                            .with_inner_size([win.geometry.width, win.geometry.height]);
                    }
                    let focus = win.focus_requested;
                    let (body_close, close_requested, outer, inner) =
                        ctx.show_viewport_immediate(vp_id, builder, |ui, _class| {
                            let close_requested =
                                ui.input(|input| input.viewport().close_requested());
                            let body_close = draw_window_body(ui, win);
                            let (outer, inner) = ui.input(|input| {
                                let viewport = input.viewport();
                                (viewport.outer_rect, viewport.inner_rect)
                            });
                            (body_close, close_requested, outer, inner)
                        });
                    if body_close || close_requested {
                        close = true;
                    }
                    if !pending {
                        if let Some(inner) = inner {
                            let pos = outer.map(|rect| rect.min).unwrap_or(inner.min);
                            win.geometry =
                                WindowGeometry::new(pos.x, pos.y, inner.width(), inner.height());
                        } else if let Some(outer) = outer {
                            win.geometry = WindowGeometry::new(
                                outer.min.x,
                                outer.min.y,
                                outer.width(),
                                outer.height(),
                            );
                        }
                    }
                    if focus {
                        ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Focus);
                    }
                }
            }
            win.pending_geometry = false;
            win.focus_requested = false;
            if close {
                to_close.push(win.key.clone());
            }
        }

        self.windows = windows;
        self.record_window_geometries();
        for key in to_close {
            self.close_window(&key);
        }
    }
}

fn draw_window_body(ui: &mut egui::Ui, win: &mut TerminalWindow) -> bool {
    match &mut win.content {
        WindowContent::Serial(session) => draw_terminal_session(ui, session, true),
        WindowContent::Vnc(vnc) => draw_vnc_session(ui, vnc),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clave_de_ventana_incluye_tipo_laboratorio_y_vm() {
        assert_eq!(
            window_key(WindowKind::Serial, "lab1", "vm1"),
            "serial:lab1/vm1"
        );
        assert_eq!(window_key(WindowKind::Vnc, "lab 1", "r1"), "vnc:lab 1/r1");
        assert_ne!(
            window_key(WindowKind::Serial, "lab1", "vm1"),
            window_key(WindowKind::Vnc, "lab1", "vm1")
        );
    }

    #[test]
    fn identificador_de_viewport_es_estable_por_clave() {
        assert_eq!(viewport_id("serial:lab/vm1"), viewport_id("serial:lab/vm1"));
        assert_ne!(viewport_id("serial:lab/vm1"), viewport_id("vnc:lab/vm1"));
    }
}

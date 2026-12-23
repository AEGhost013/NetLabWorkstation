//! Actualización de estado, mensajes recibidos y confirmaciones de acciones.
//!
//! Este módulo es el "cerebro" de la UI: recibe los [`Msg`] que llegan de los
//! hilos de fondo y modifica el estado de `NativeApp`. También construye los
//! diálogos de confirmación y, cuando el usuario acepta, lanza la acción real
//! en segundo plano. No dibuja nada; eso lo hace `ui`.

use super::*;
use eframe::egui;
use std::time::{Duration, Instant};

impl NativeApp {
    /// Encola un aviso temporal; `error` decide si se pinta como fallo.
    pub(in crate::native) fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    /// Limpia el estado dependiente del laboratorio activo (selecciones, zoom,
    /// arrastres, pestañas, terminal, VNC, jobs y snapshots).
    fn reset_lab_scoped_state(&mut self) {
        self.lab_state = None;
        self.selected_node = None;
        self.selected_cable = None;
        self.selected_vm = None;
        self.port_pick = None;
        self.topo_zoom = 1.0;
        self.topo_pan = egui::Vec2::ZERO;
        self.drag_node = None;
        self.drag_pos = None;
        self.hood_drag = None;
        self.hood_drag_pos = None;
        self.hood_selected = None;
        self.hood_zoom = 1.0;
        self.hood_pan = egui::Vec2::ZERO;
        self.close_terminal();
        self.close_vnc();
        self.jobs.clear();
        self.topo_snaps.clear();
        self.tabs.clear();
        self.view = View::Overview;
    }

    /// Cambia el laboratorio activo y limpia todo el estado dependiente de él.
    /// Abre el área de trabajo con la pestaña «Resumen».
    pub(in crate::native) fn select_lab(&mut self, id: String) {
        if self.current_lab.as_deref() == Some(&id) {
            return;
        }
        self.current_lab = Some(id);
        self.reset_lab_scoped_state();
        self.tabs.push(View::Overview);
        self.view = View::Overview;
        self.refresh_state();
    }

    /// Cierra el laboratorio activo y vuelve a la pantalla de bienvenida.
    pub(in crate::native) fn close_current_lab(&mut self) {
        self.current_lab = None;
        self.reset_lab_scoped_state();
    }

    /// Abre una vista como pestaña (si no lo estaba) y la activa. Si la vista
    /// pertenece al modo detallado, conmuta el nivel de detalle.
    pub(in crate::native) fn open_tab(&mut self, view: View) {
        if !view.available_in(self.detail_level) {
            self.detail_level = DetailLevel::Detailed;
        }
        if !self.tabs.contains(&view) {
            self.tabs.push(view);
        }
        self.view = view;
    }

    /// Cierra una pestaña; si era la activa, activa la vecina o deja el área
    /// de trabajo vacía.
    pub(in crate::native) fn close_tab(&mut self, view: View) {
        let Some(idx) = self.tabs.iter().position(|v| *v == view) else {
            return;
        };
        self.tabs.remove(idx);
        if self.view == view {
            self.view = self
                .tabs
                .get(idx.min(self.tabs.len().saturating_sub(1)))
                .copied()
                .unwrap_or(View::Overview);
        }
    }

    /// Cambia entre vista de alto nivel y detallada. Al volver a alto nivel se
    /// cierran las pestañas técnicas y se asegura la pestaña «Resumen».
    pub(in crate::native) fn set_detail_level(&mut self, level: DetailLevel) {
        self.detail_level = level;
        if level == DetailLevel::HighLevel {
            self.tabs.retain(|v| v.available_in(level));
            if !self.tabs.contains(&self.view) {
                self.view = View::Overview;
                if !self.tabs.is_empty() && !self.tabs.contains(&View::Overview) {
                    self.tabs.insert(0, View::Overview);
                } else if self.tabs.is_empty() && self.current_lab.is_some() {
                    self.tabs.push(View::Overview);
                }
            }
        }
    }

    /// Abre la vista de ajustes en una categoría concreta.
    pub(in crate::native) fn open_settings(&mut self, category: SettingsCategory) {
        self.settings_category = category;
        self.open_tab(View::Settings);
    }

    /// Aplica a `NativeApp` un mensaje recibido de un hilo de fondo.
    ///
    /// `match msg` agota todas las variantes de `Msg` (`Result` se abre en
    /// `Ok`/`Err` con patrones como `Msg::Labs(Ok(labs))`), de modo que el
    /// compilador avisa si se añade un mensaje sin tratar. Cada rama limpia
    /// su bandera `*_inflight` y actualiza solo la parte de estado que
    /// corresponde; los errores de red se suelen mostrar como toast o en
    /// `connection_error`.
    pub(in crate::native) fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Labs(Ok(labs)) => {
                self.labs_inflight = false;
                self.connection_error = None;
                self.labs = labs;
                // Si el laboratorio activo ya no existe (se borró), se cierra
                // y se vuelve a la bienvenida. No se abre ninguno solo: al
                // arrancar el área de trabajo debe quedar vacía.
                let still_there = self
                    .current_lab
                    .as_ref()
                    .map(|id| self.labs.iter().any(|l| &l.id == id))
                    .unwrap_or(false);
                if !still_there && self.current_lab.is_some() {
                    self.close_current_lab();
                }
            }
            Msg::Labs(Err(err)) => {
                self.labs_inflight = false;
                self.connection_error = Some(err);
            }
            Msg::State { lab_id, result } => {
                self.state_inflight = false;
                // Descarta respuestas de un laboratorio distinto al actual:
                // pudo pedirse antes de cambiar de selección.
                if self.current_lab.as_deref() != Some(&lab_id) {
                    return;
                }
                // No pisar una posición local mientras se arrastra: la
                // respuesta pudo pedirse antes de empezar el arrastre.
                if self.drag_node.is_some() || self.hood_drag.is_some() {
                    return;
                }
                match result {
                    Ok(state) => {
                        self.connection_error = None;
                        if let Some(sel) = &self.selected_node {
                            if !state.logical.nodes.iter().any(|n| &n.id == sel) {
                                self.selected_node = None;
                            }
                        }
                        if let Some(sel) = &self.selected_cable {
                            if !state.logical.cables.iter().any(|c| &c.id == sel) {
                                self.selected_cable = None;
                            }
                        }
                        if self.hood_drag.is_none() {
                            self.hood_positions = state.logical.hood_positions.clone();
                        }
                        if let Some(vm) = &self.selected_vm {
                            if !state.vms.iter().any(|v| &v.name == vm) {
                                self.selected_vm = None;
                            }
                        }
                        if let Some((kind, name)) = &self.hood_selected {
                            let exists = match kind.as_str() {
                                "vm" => state.vms.iter().any(|v| &v.name == name),
                                "bridge" => state.bridges.iter().any(|b| &b.name == name),
                                "iface" => state.interfaces.iter().any(|i| &i.name == name),
                                _ => false,
                            };
                            if !exists {
                                self.hood_selected = None;
                            }
                        }
                        self.last_state_poll = Instant::now();
                        self.lab_state = Some(*state);
                    }
                    Err(err) => {
                        self.connection_error = Some(err);
                    }
                }
            }
            // Cada `Msg::Action` trae la etiqueta de la acción y su resultado;
            // si tuvo éxito además refresca las vistas que podrían cambiar.
            Msg::Action { label, result } => match result {
                Ok(detail) => {
                    if !label.is_empty() {
                        let text = if detail.is_empty() {
                            format!("{label}: hecho")
                        } else {
                            format!("{label}: {detail}")
                        };
                        self.toast(text, false);
                    }
                    self.refresh_labs();
                    self.refresh_state();
                    if self.view == View::Plugins {
                        self.refresh_jobs();
                    }
                    if self.view == View::Settings {
                        self.refresh_topo_snaps();
                    }
                    if self.view == View::Resources {
                        self.spawn_task(|c| Msg::Isos(c.isos()));
                    }
                }
                Err(err) => self.toast(format!("{label}: {err}"), true),
            },
            Msg::Settings(Ok(s)) => {
                self.iso_dir_edit = s.iso_dir.clone().unwrap_or_default();
                // El backend es la fuente de verdad del acento persistido.
                let accent = Accent::from_id(s.ui_accent.as_deref().unwrap_or("neutral"));
                if accent != self.accent {
                    self.accent = accent;
                    self.accent_dirty = true;
                }
                self.settings = Some(s);
            }
            Msg::Settings(Err(err)) => self.toast(format!("Ajustes: {err}"), true),
            Msg::Isos(Ok(list)) => self.isos = Some(list),
            Msg::Isos(Err(err)) => self.toast(format!("ISOs: {err}"), true),
            Msg::Preflight(Ok(res)) => self.preflight = Some(res),
            Msg::Preflight(Err(err)) => self.toast(format!("Preflight: {err}"), true),
            Msg::TopoSnaps(Ok(list)) => self.topo_snaps = list,
            Msg::TopoSnaps(Err(err)) => {
                self.toast(format!("Instantáneas de topología: {err}"), true)
            }
            Msg::Plugins(Ok(res)) => {
                for plugin in &res.plugins {
                    // `entry(...).or_insert_with(...)` inserta el valor por
                    // defecto solo la primera vez que aparece ese plugin, sin
                    // sobrescribir la selección previa del usuario.
                    self.plugin_targets
                        .entry(plugin.id.clone())
                        .or_insert_with(|| ("lab".to_string(), String::new()));
                }
                self.plugins = Some(res);
            }
            Msg::Plugins(Err(err)) => self.toast(format!("Plugins: {err}"), true),
            Msg::Jobs(Ok(jobs)) => {
                self.jobs_inflight = false;
                self.last_jobs_poll = Instant::now();
                self.jobs = jobs;
            }
            Msg::Jobs(Err(err)) => {
                self.jobs_inflight = false;
                self.connection_error = Some(err);
            }
            Msg::Snapshots { vm, result } => {
                // Solo aplica la lista si el diálogo sigue abierto para esa VM.
                if self.snapshot_vm.as_deref() == Some(&vm) {
                    match result {
                        Ok(list) => self.snapshot_list = Some(list),
                        Err(err) => {
                            self.snapshot_list = Some(Vec::new());
                            self.toast(format!("Instantáneas de {vm}: {err}"), true);
                        }
                    }
                }
            }
            Msg::Export(Ok(path)) => self.toast(format!("Laboratorio exportado en {path}"), false),
            Msg::Export(Err(err)) => self.toast(format!("Exportar: {err}"), true),
            Msg::Import(Ok(text)) => {
                self.toast(text, false);
                self.refresh_labs();
            }
            Msg::Import(Err(err)) => self.toast(format!("Importar: {err}"), true),
        }
    }

    /// Carga bajo demanda los datos de la vista activa (plugins, recursos o
    /// ajustes) cuando falta información o ha pasado suficiente tiempo desde
    /// el último sondeo. Se llama en cada fotograma desde `ui`.
    pub(in crate::native) fn ensure_view_data(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        match self.view {
            View::Plugins => {
                if self.plugins.is_none() {
                    self.refresh_plugins();
                }
                if self.current_lab.is_some()
                    && self.last_jobs_poll.elapsed() > Duration::from_millis(1200)
                {
                    self.refresh_jobs();
                }
            }
            View::Resources => {
                if self.settings.is_none() {
                    self.refresh_settings();
                } else if self.isos.is_none() {
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
            }
            View::Settings if self.settings.is_none() => {
                self.refresh_settings();
                self.refresh_topo_snaps();
            }
            _ => {}
        }
    }

    /// Abre el diálogo de confirmación correspondiente a una acción
    /// destructiva o sensible, con título y texto adaptados a la entidad.
    pub(in crate::native) fn confirm_action(&mut self, action: ConfirmAction) {
        // Se usa `match &action` (préstamo) para leer los datos sin consumir
        // la acción, que luego se guarda entera en el diálogo.
        let (title, text, ask_keep_disk) = match &action {
            ConfirmAction::DeleteLab { id } => (
                "Eliminar laboratorio",
                format!("Se detendrán sus VMs y se borrará el laboratorio «{id}» con sus discos e instantáneas. Esta acción no se puede deshacer."),
                false,
            ),
            ConfirmAction::DeleteVm { name, .. } => (
                "Eliminar máquina virtual",
                format!("Se detendrá y eliminará la VM «{name}». Puedes conservar su disco qcow2."),
                true,
            ),
            ConfirmAction::DeleteNode { name, .. } => (
                "Eliminar nodo lógico",
                format!("Se eliminará el nodo «{name}», sus cables y su primitiva real (VM, bridge o router)."),
                false,
            ),
            ConfirmAction::DeleteBridge { name, .. } => (
                "Eliminar bridge",
                format!("Se eliminará el bridge «{name}» del netns del laboratorio."),
                false,
            ),
            ConfirmAction::DeleteLink { name, .. } => (
                "Eliminar enlace veth",
                format!("Se eliminará el enlace veth «{name}» y su extremo peer."),
                false,
            ),
            ConfirmAction::DisconnectCable { cable, .. } => (
                "Desconectar cable",
                format!("Se desconectará el cable lógico «{cable}» y se borrarán sus primitivas auxiliares."),
                false,
            ),
            ConfirmAction::RestoreSnapshot { vm, snap, .. } => (
                "Restaurar instantánea",
                format!("Se restaurará la instantánea «{snap}» de «{vm}». El estado actual de la VM se perderá."),
                false,
            ),
            ConfirmAction::DeleteSnapshot { vm, snap, .. } => (
                "Borrar instantánea",
                format!("Se borrará la instantánea «{snap}» de «{vm}»."),
                false,
            ),
        };
        self.confirm = Some(ConfirmDialog {
            title: title.to_string(),
            text,
            action,
            keep_disk: false,
            ask_keep_disk,
        });
    }

    /// Ejecuta la acción del diálogo de confirmación abierto y lo cierra.
    ///
    /// `take()` saca el `Option<ConfirmDialog>` dejando `None`, de modo que si
    /// no había diálogo sale sin hacer nada y, si lo había, no puede
    /// ejecutarse dos veces. Los datos se mueven a closures `move` que corren
    /// en hilos; por eso se clonan los `String` que se necesitan en más de un
    /// closure o después.
    pub(in crate::native) fn execute_confirm(&mut self) {
        let Some(dialog) = self.confirm.take() else {
            return;
        };
        match dialog.action {
            ConfirmAction::DeleteLab { id } => {
                self.spawn_action("Eliminar laboratorio", move |c| {
                    c.delete_lab(&id)?;
                    Ok(String::new())
                });
            }
            ConfirmAction::DeleteVm { lab, name } => {
                let keep = dialog.keep_disk;
                self.spawn_action("Eliminar VM", move |c| {
                    c.delete_vm(&lab, &name, keep)?;
                    Ok(name)
                });
            }
            ConfirmAction::DeleteNode { lab, node, name } => {
                self.spawn_action("Eliminar nodo", move |c| {
                    c.delete_node(&lab, &node)?;
                    Ok(name)
                });
            }
            ConfirmAction::DeleteBridge { lab, name } => {
                self.spawn_action("Eliminar bridge", move |c| {
                    c.delete_bridge(&lab, &name)?;
                    Ok(name)
                });
            }
            ConfirmAction::DeleteLink { lab, name } => {
                self.spawn_action("Eliminar veth", move |c| {
                    c.delete_link(&lab, &name)?;
                    Ok(name)
                });
            }
            ConfirmAction::DisconnectCable { lab, cable } => {
                self.spawn_action("Desconectar cable", move |c| {
                    c.disconnect_cable(&lab, &cable)?;
                    Ok(String::new())
                });
            }
            ConfirmAction::RestoreSnapshot { lab, vm, snap } => {
                self.spawn_action("Restaurar instantánea", move |c| {
                    c.restore_snapshot(&lab, &vm, &snap)?;
                    Ok(format!("{vm} · {snap}"))
                });
            }
            ConfirmAction::DeleteSnapshot { lab, vm, snap } => {
                // Se clonan `vm` y `lab` porque el primer closure se los queda
                // (`move`) y después se usan para refrescar la lista.
                let vm2 = vm.clone();
                let lab2 = lab.clone();
                self.spawn_action("Borrar instantánea", move |c| {
                    c.delete_snapshot(&lab, &vm, &snap)?;
                    Ok(format!("{vm} · {snap}"))
                });
                if self.snapshot_vm.as_deref() == Some(&vm2) {
                    let vm3 = vm2.clone();
                    self.spawn_task(move |c| Msg::Snapshots {
                        vm: vm3.clone(),
                        result: c.snapshots(&lab2, &vm3),
                    });
                }
            }
        }
    }
}

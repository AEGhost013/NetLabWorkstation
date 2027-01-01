//! Actualización de estado, mensajes recibidos y confirmaciones de acciones.

use super::*;
use eframe::egui;
use std::collections::HashSet;
use std::time::{Duration, Instant};

impl NativeApp {
    pub(in crate::native) fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    pub(in crate::native) fn select_lab(&mut self, id: String) {
        if self.current_lab.as_deref() == Some(&id) {
            self.view = View::Topology;
            self.ribbon_tab = RibbonTab::Topology;
            return;
        }
        self.current_lab = Some(id);
        self.view = View::Topology;
        self.ribbon_tab = RibbonTab::Topology;
        self.lab_state = None;
        self.selected_node = None;
        self.selected_cable = None;
        self.port_pick = None;
        self.node_appearance = None;
        self.node_rename = None;
        self.topo_zoom = 1.0;
        self.topo_pan = egui::Vec2::ZERO;
        self.realistic_view_3d = false;
        self.realistic_camera = crate::native::scene3d::Camera3D::default();
        self.realistic_camera_preset = crate::native::scene3d::CameraPreset::Isometric;
        self.realistic_camera_key = None;
        self.drag_node = None;
        self.drag_connect = None;
        self.hood_drag = None;
        self.hood_selected = None;
        self.hood_zoom = 1.0;
        self.hood_pan = egui::Vec2::ZERO;
        self.close_terminal();
        self.close_all_windows();
        self.jobs.clear();
        self.topo_snaps.clear();
        self.refresh_state();
    }

    /// Procesa eventos del hilo de arranque: progreso, preflight, listo o fallo.
    pub(in crate::native) fn handle_boot_event(&mut self, event: crate::native::boot::BootEvent) {
        use crate::native::boot::{BootEvent, BootStepStatus};
        match event {
            BootEvent::Step {
                index,
                status,
                detail,
            } => self.boot.set_step(index, status, detail),
            BootEvent::Preflight(Ok(res)) => self.preflight = Some(res),
            BootEvent::Preflight(Err(err)) => {
                self.toast(format!("Preflight: {err}"), true);
            }
            BootEvent::Ready(ready) => {
                self.client = ready.client;
                self.labs = ready.labs;
                self.boot
                    .set_step(3, BootStepStatus::Done, "Interfaz lista");
                self.boot.booted = true;
                self.boot.failed_step = None;
                self.boot.error = None;
                self.boot.ready_at = Some(Instant::now());
                self.api_connected = true;
                self.connection_error = None;
                self.last_labs_poll = Instant::now();
                self.refresh_welcome_summaries();
                self.refresh_settings();
            }
            BootEvent::Failed { step, message } => {
                self.boot.fail(step, message.clone());
                self.api_connected = false;
                self.connection_error = Some(message);
            }
        }
    }

    pub(in crate::native) fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Boot(event) => self.handle_boot_event(event),
            Msg::Labs(Ok(labs)) => {
                self.labs_inflight = false;
                self.connection_error = None;
                self.api_connected = true;
                self.labs = labs;
                let lab_ids: HashSet<String> = self.labs.iter().map(|lab| lab.id.clone()).collect();
                self.lab_card_summaries
                    .retain(|lab_id, _| lab_ids.contains(lab_id));
                self.lab_card_errors
                    .retain(|lab_id, _| lab_ids.contains(lab_id));
                self.lab_card_summaries_inflight
                    .retain(|lab_id| lab_ids.contains(lab_id));
                self.refresh_welcome_summaries();
                if let Some(current_id) = &self.current_lab {
                    if !self.labs.iter().any(|lab| &lab.id == current_id) {
                        self.current_lab = None;
                        self.lab_state = None;
                        self.view = View::Welcome;
                        self.close_terminal();
                        self.close_all_windows();
                    }
                }
            }
            Msg::Labs(Err(err)) => {
                self.labs_inflight = false;
                self.api_connected = false;
                self.connection_error = Some(err);
            }
            Msg::LabCardSummary { lab_id, result } => {
                self.lab_card_summaries_inflight.remove(&lab_id);
                if !self.labs.iter().any(|lab| lab.id == lab_id) {
                    return;
                }
                match result {
                    Ok(summary) => {
                        self.lab_card_errors.remove(&lab_id);
                        self.lab_card_summaries.insert(lab_id, summary);
                    }
                    Err(err) => {
                        self.lab_card_errors.insert(lab_id, err);
                    }
                }
            }
            Msg::State { lab_id, result } => {
                self.state_inflight = false;
                if self.current_lab.as_deref() != Some(&lab_id) {
                    return;
                }
                match result {
                    Ok(state) => {
                        self.connection_error = None;
                        self.api_connected = true;
                        self.lab_card_summaries
                            .insert(lab_id.clone(), (state.vms.len(), state.bridges.len()));
                        self.lab_card_errors.remove(&lab_id);
                        if let Some(sel) = &self.selected_node {
                            if !state.logical.nodes.iter().any(|n| &n.id == sel) {
                                self.selected_node = None;
                                self.node_rename = None;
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
                        self.api_connected = false;
                        self.connection_error = Some(err);
                    }
                }
            }
            Msg::Action { label, result } => match result {
                Ok(detail) => {
                    if label == "Conectar cable" {
                        self.pending_cable_medium = None;
                    }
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
                    if matches!(self.view, View::Settings | View::Resources) || self.show_topo_snaps
                    {
                        self.refresh_topo_snaps();
                        self.refresh_isos();
                    }
                    if self.view == View::Resources {
                        self.refresh_resources();
                    }
                }
                Err(err) => {
                    let batch_vm_action = matches!(
                        label.as_str(),
                        "Iniciar todas las VMs" | "Detener todas las VMs"
                    );
                    self.toast(
                        if label.is_empty() {
                            err.clone()
                        } else {
                            format!("{label}: {err}")
                        },
                        true,
                    );
                    if batch_vm_action || label.is_empty() {
                        self.refresh_state();
                    }
                }
            },
            Msg::Settings(Ok(s)) => {
                self.settings_inflight = false;
                self.iso_dir_edit = s.iso_dir.clone().unwrap_or_default();
                if !self.appearance_touched {
                    self.theme_id = s.theme.clone();
                    self.theme_accent = s.accent.clone();
                }
                self.settings = Some(s);
            }
            Msg::Settings(Err(err)) => {
                self.settings_inflight = false;
                self.toast(format!("Ajustes: {err}"), true);
            }
            Msg::Appearance(Ok(_)) => {}
            Msg::Appearance(Err(err)) => self.toast(format!("Apariencia: {err}"), true),
            Msg::Isos(Ok(list)) => {
                self.isos_inflight = false;
                self.isos = Some(list);
            }
            Msg::Isos(Err(err)) => {
                self.isos_inflight = false;
                self.toast(format!("ISOs: {err}"), true);
            }
            Msg::Preflight(Ok(res)) => self.preflight = Some(res),
            Msg::Preflight(Err(err)) => self.toast(format!("Preflight: {err}"), true),
            Msg::TopoSnaps(Ok(list)) => self.topo_snaps = list,
            Msg::TopoSnaps(Err(err)) => {
                self.toast(format!("Instantáneas de topología: {err}"), true)
            }
            Msg::Plugins(Ok(res)) => {
                self.plugins_inflight = false;
                for plugin in &res.plugins {
                    self.plugin_targets
                        .entry(plugin.id.clone())
                        .or_insert_with(|| ("lab".to_string(), String::new()));
                }
                self.plugins = Some(res);
            }
            Msg::Plugins(Err(err)) => {
                self.plugins_inflight = false;
                self.toast(format!("Plugins: {err}"), true);
            }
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
            Msg::ResourceList { path, result } => {
                if self.resource_current != path {
                    return;
                }
                self.resource_inflight = false;
                match result {
                    Ok(listing) => {
                        self.resource_error = None;
                        if let Some(sel) = &self.resource_selected {
                            let exists = listing.entries.iter().any(|e| &e.path == sel);
                            if !exists {
                                self.resource_selected = None;
                            }
                        }
                        self.resource_listing = Some(listing);
                    }
                    Err(err) => {
                        self.resource_error = Some(err);
                        self.resource_listing = None;
                    }
                }
            }
            Msg::ResourceTree(Ok(tree)) => {
                self.resource_tree_inflight = false;
                self.resource_tree = tree;
            }
            Msg::ResourceTree(Err(err)) => {
                self.resource_tree_inflight = false;
                self.toast(format!("Árbol de recursos: {err}"), true);
            }
        }
    }

    pub(in crate::native) fn ensure_view_data(&mut self) {
        match self.view {
            View::Plugins => {
                if self.plugins.is_none()
                    && !self.plugins_inflight
                    && self.last_plugins_poll.elapsed() > Duration::from_secs(5)
                {
                    self.refresh_plugins();
                }
                if self.current_lab.is_some()
                    && self.last_jobs_poll.elapsed() > Duration::from_millis(1200)
                {
                    self.refresh_jobs();
                }
            }
            View::Resources | View::Settings
                if self.settings.is_none()
                    && !self.settings_inflight
                    && self.last_settings_poll.elapsed() > Duration::from_secs(5) =>
            {
                self.refresh_settings();
                self.refresh_topo_snaps();
            }
            _ => {}
        }
        if self.view == View::Resources && !self.resource_initialized {
            self.resource_initialized = true;
            self.refresh_resources();
        }
    }

    pub(in crate::native) fn confirm_action(&mut self, action: ConfirmAction) {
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
            ConfirmAction::DisableUplink { .. } => (
                "Desactivar uplink",
                "Se retirará la configuración de red del uplink en el laboratorio y el helper root eliminará el veth o macvlan, las reglas NAT y el servidor DHCP del host. El cable del nodo Internet se conserva para poder reautorizarlo.".to_string(),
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
            ConfirmAction::DeleteResource { name, is_dir, .. } => {
                if *is_dir {
                    (
                        "Eliminar carpeta",
                        format!(
                            "Se eliminará la carpeta «{name}» y todo su contenido de la biblioteca de recursos. Esta acción no se puede deshacer."
                        ),
                        false,
                    )
                } else {
                    (
                        "Eliminar archivo",
                        format!(
                            "Se eliminará el archivo «{name}» de la biblioteca de recursos. Esta acción no se puede deshacer."
                        ),
                        false,
                    )
                }
            }
            ConfirmAction::Exit => (
                "Cerrar NetLab Workstation",
                "Se cerrará la aplicación y se cerrarán las ventanas de consolas abiertas. ¿Quieres salir?".to_string(),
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
            ConfirmAction::DisableUplink { lab } => {
                self.spawn_action("Desactivar uplink", move |c| {
                    let res = c.disable_uplink(&lab)?;
                    Ok(res
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or("uplink desactivado")
                        .to_string())
                });
            }
            ConfirmAction::RestoreSnapshot { lab, vm, snap } => {
                self.spawn_action("Restaurar instantánea", move |c| {
                    c.restore_snapshot(&lab, &vm, &snap)?;
                    Ok(format!("{vm} · {snap}"))
                });
            }
            ConfirmAction::DeleteSnapshot { lab, vm, snap } => {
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
            ConfirmAction::DeleteResource { path, is_dir, .. } => {
                let label = if is_dir {
                    "Eliminar carpeta"
                } else {
                    "Eliminar archivo"
                };
                self.spawn_action(label, move |c| {
                    c.resource_delete(&path)?;
                    let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                    Ok(name)
                });
            }
            ConfirmAction::Exit => {
                self.exit_confirmed = true;
            }
        }
    }
}

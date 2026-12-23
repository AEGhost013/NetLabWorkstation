//! Estado y bucle principal del frontend nativo (egui/eframe).
//!
//! La UI no bloquea el hilo de dibujo: cada llamada HTTP se ejecuta en un hilo
//! y devuelve un [`Msg`] por canal. El estado local se refresca por polling
//! cada 2 s (estado del lab) y cada 1,2 s (jobs de plugins si la vista está
//! activa). Las acciones destructivas pasan siempre por un diálogo de
//! confirmación.

use crate::native::api::*;
use crate::protocol::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Topology,
    Machines,
    Network,
    Terminal,
    Audit,
    Plugins,
    Settings,
}

impl View {
    pub(super) fn label(self) -> &'static str {
        match self {
            View::Topology => "Topología",
            View::Machines => "Máquinas",
            View::Network => "Red",
            View::Terminal => "Terminal",
            View::Audit => "Auditoría",
            View::Plugins => "Plugins",
            View::Settings => "Ajustes",
        }
    }

    pub(super) const ALL: [View; 7] = [
        View::Topology,
        View::Machines,
        View::Network,
        View::Terminal,
        View::Audit,
        View::Plugins,
        View::Settings,
    ];
}

pub(super) enum Msg {
    Labs(Result<Vec<LabSummary>, String>),
    State {
        lab_id: String,
        result: Result<Box<LabState>, String>,
    },
    Action {
        label: String,
        result: Result<String, String>,
    },
    Settings(Result<SettingsResponse, String>),
    Isos(Result<crate::settings::IsoListing, String>),
    Preflight(Result<PreflightResponse, String>),
    TopoSnaps(Result<Vec<crate::manager::TopologySnapshotSummary>, String>),
    Plugins(Result<PluginsResponse, String>),
    Jobs(Result<Vec<crate::plugins::PluginJob>, String>),
    Snapshots {
        vm: String,
        result: Result<Vec<String>, String>,
    },
    Export(Result<String, String>),
    Import(Result<String, String>),
}

pub(super) struct Toast {
    pub(super) text: String,
    pub(super) error: bool,
    pub(super) at: Instant,
}

#[derive(Clone)]
pub(super) struct VmForm {
    pub(super) name: String,
    pub(super) memory_mb: u32,
    pub(super) cpus: u32,
    pub(super) disk_gb: u32,
    pub(super) iso: String,
    pub(super) disk_image: String,
    pub(super) offline: bool,
    pub(super) nics: Vec<(String, String)>,
    pub(super) cloud_init: bool,
    pub(super) ci_profile: String,
    pub(super) ci_user: String,
    pub(super) ci_password: String,
    pub(super) ci_ssh_key: String,
}

impl VmForm {
    pub(super) fn new(default_bridge: &str) -> Self {
        Self {
            name: String::new(),
            memory_mb: 512,
            cpus: 1,
            disk_gb: 8,
            iso: String::new(),
            disk_image: String::new(),
            offline: false,
            nics: vec![(default_bridge.to_string(), String::new())],
            cloud_init: false,
            ci_profile: "cloud-init".into(),
            ci_user: "root".into(),
            ci_password: String::new(),
            ci_ssh_key: String::new(),
        }
    }
}

#[derive(Clone)]
pub(super) struct NodeForm {
    pub(super) kind: String,
    pub(super) backend: String,
    pub(super) subtype: String,
    pub(super) name: String,
    pub(super) ports: u32,
    pub(super) memory_mb: u32,
    pub(super) cpus: u32,
    pub(super) disk_gb: u32,
    pub(super) iso: String,
    pub(super) disk_image: String,
    pub(super) ci_user: String,
    pub(super) ci_password: String,
    pub(super) ci_ssh_key: String,
}

impl Default for NodeForm {
    fn default() -> Self {
        Self {
            kind: "equipment".into(),
            backend: "vm".into(),
            subtype: "pc".into(),
            name: String::new(),
            ports: 1,
            memory_mb: 512,
            cpus: 1,
            disk_gb: 8,
            iso: String::new(),
            disk_image: String::new(),
            ci_user: "root".into(),
            ci_password: String::new(),
            ci_ssh_key: String::new(),
        }
    }
}

#[derive(Clone)]
pub(super) struct RouterForm {
    pub(super) node_ref: String,
    pub(super) forwarding: bool,
    pub(super) nat: bool,
    pub(super) default_gateway: String,
    pub(super) wan_port: String,
    pub(super) ports: Vec<(String, String)>,
}

#[derive(Clone)]
pub(super) struct UplinkForm {
    pub(super) nat: bool,
    pub(super) l2: bool,
    pub(super) host_if: String,
}

pub(super) enum ConfirmAction {
    DeleteLab {
        id: String,
    },
    DeleteVm {
        lab: String,
        name: String,
    },
    DeleteNode {
        lab: String,
        node: String,
        name: String,
    },
    DeleteBridge {
        lab: String,
        name: String,
    },
    DeleteLink {
        lab: String,
        name: String,
    },
    DisconnectCable {
        lab: String,
        cable: String,
    },
    RestoreSnapshot {
        lab: String,
        vm: String,
        snap: String,
    },
    DeleteSnapshot {
        lab: String,
        vm: String,
        snap: String,
    },
}

pub(super) struct ConfirmDialog {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) action: ConfirmAction,
    pub(super) keep_disk: bool,
    pub(super) ask_keep_disk: bool,
}

pub(super) enum TermCmd {
    Data(String),
    Close,
}

pub(super) struct TerminalSession {
    pub(super) title: String,
    pub(super) output: Arc<Mutex<String>>,
    pub(super) input: Sender<TermCmd>,
    pub(super) alive: Arc<AtomicBool>,
}

pub(super) struct NativeApp {
    pub(super) client: ApiClient,
    pub(super) home: PathBuf,
    pub(super) tx: Sender<Msg>,
    pub(super) rx: Receiver<Msg>,
    pub(super) labs: Vec<LabSummary>,
    pub(super) current_lab: Option<String>,
    pub(super) lab_state: Option<LabState>,
    pub(super) view: View,
    pub(super) selected_node: Option<String>,
    pub(super) selected_cable: Option<String>,
    pub(super) port_pick: Option<CableEndpoint>,
    pub(super) toasts: Vec<Toast>,
    pub(super) connection_error: Option<String>,
    pub(super) labs_inflight: bool,
    pub(super) state_inflight: bool,
    pub(super) jobs_inflight: bool,
    pub(super) last_labs_poll: Instant,
    pub(super) last_state_poll: Instant,
    pub(super) last_jobs_poll: Instant,
    pub(super) last_plugins_poll: Instant,
    // topología
    pub(super) topo_zoom: f32,
    pub(super) topo_pan: egui::Vec2,
    pub(super) drag_node: Option<(String, egui::Vec2)>,
    pub(super) drag_moved: bool,
    // vistas / ajustes
    pub(super) settings: Option<SettingsResponse>,
    pub(super) isos: Option<crate::settings::IsoListing>,
    pub(super) preflight: Option<PreflightResponse>,
    pub(super) topo_snaps: Vec<crate::manager::TopologySnapshotSummary>,
    pub(super) plugins: Option<PluginsResponse>,
    pub(super) jobs: Vec<crate::plugins::PluginJob>,
    pub(super) plugin_targets: HashMap<String, (String, String)>,
    pub(super) iso_dir_edit: String,
    pub(super) export_path: String,
    pub(super) import_path: String,
    pub(super) import_name: String,
    pub(super) topo_snap_name: String,
    pub(super) host_confirm: bool,
    pub(super) vm_attach_bridge: HashMap<String, String>,
    pub(super) master_edit: HashMap<String, String>,
    // terminal
    pub(super) terminal: Option<TerminalSession>,
    pub(super) term_input: String,
    // diálogos
    pub(super) show_new_lab: bool,
    pub(super) new_lab_name: String,
    pub(super) show_vm_form: bool,
    pub(super) vm_form: VmForm,
    pub(super) vm_form_error: Option<String>,
    pub(super) show_node_form: bool,
    pub(super) node_form: NodeForm,
    pub(super) node_form_error: Option<String>,
    pub(super) router_form: Option<RouterForm>,
    pub(super) show_uplink: bool,
    pub(super) uplink_form: UplinkForm,
    pub(super) show_new_bridge: bool,
    pub(super) bridge_name: String,
    pub(super) show_new_link: bool,
    pub(super) link_name: String,
    pub(super) link_peer: String,
    pub(super) show_new_vlan: bool,
    pub(super) vlan_parent: String,
    pub(super) vlan_id: u32,
    pub(super) snapshot_vm: Option<String>,
    pub(super) snapshot_list: Option<Vec<String>>,
    pub(super) snapshot_new: String,
    pub(super) iso_edit_vm: Option<String>,
    pub(super) iso_edit_value: String,
    pub(super) confirm: Option<ConfirmDialog>,
}

impl NativeApp {
    pub(super) fn new(cc: &eframe::CreationContext<'_>, client: ApiClient, home: PathBuf) -> Self {
        install_style(&cc.egui_ctx);
        let (tx, rx) = channel();
        let mut app = Self {
            client,
            home,
            tx,
            rx,
            labs: Vec::new(),
            current_lab: None,
            lab_state: None,
            view: View::Topology,
            selected_node: None,
            selected_cable: None,
            port_pick: None,
            toasts: Vec::new(),
            connection_error: None,
            labs_inflight: false,
            state_inflight: false,
            jobs_inflight: false,
            last_labs_poll: Instant::now(),
            last_state_poll: Instant::now(),
            last_jobs_poll: Instant::now(),
            last_plugins_poll: Instant::now(),
            topo_zoom: 1.0,
            topo_pan: egui::Vec2::ZERO,
            drag_node: None,
            drag_moved: false,
            settings: None,
            isos: None,
            preflight: None,
            topo_snaps: Vec::new(),
            plugins: None,
            jobs: Vec::new(),
            plugin_targets: HashMap::new(),
            iso_dir_edit: String::new(),
            export_path: String::new(),
            import_path: String::new(),
            import_name: String::new(),
            topo_snap_name: String::new(),
            host_confirm: false,
            vm_attach_bridge: HashMap::new(),
            master_edit: HashMap::new(),
            terminal: None,
            term_input: String::new(),
            show_new_lab: false,
            new_lab_name: String::new(),
            show_vm_form: false,
            vm_form: VmForm::new("lab0"),
            vm_form_error: None,
            show_node_form: false,
            node_form: NodeForm::default(),
            node_form_error: None,
            router_form: None,
            show_uplink: false,
            uplink_form: UplinkForm {
                nat: false,
                l2: false,
                host_if: String::new(),
            },
            show_new_bridge: false,
            bridge_name: String::new(),
            show_new_link: false,
            link_name: String::new(),
            link_peer: String::new(),
            show_new_vlan: false,
            vlan_parent: String::new(),
            vlan_id: 10,
            snapshot_vm: None,
            snapshot_list: None,
            snapshot_new: String::new(),
            iso_edit_vm: None,
            iso_edit_value: String::new(),
            confirm: None,
        };
        app.refresh_labs();
        app
    }

    /* ---------------- tareas en segundo plano ---------------- */

    pub(super) fn spawn_task<F>(&self, f: F)
    where
        F: FnOnce(ApiClient) -> Msg + Send + 'static,
    {
        let client = self.client.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f(client));
        });
    }

    pub(super) fn spawn_action<F>(&self, label: &str, f: F)
    where
        F: FnOnce(ApiClient) -> Result<String, String> + Send + 'static,
    {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            let result = f(client);
            let _ = tx.send(Msg::Action { label, result });
        });
    }

    pub(super) fn refresh_labs(&mut self) {
        if self.labs_inflight {
            return;
        }
        self.labs_inflight = true;
        self.spawn_task(|c| Msg::Labs(c.list_labs()));
    }

    pub(super) fn refresh_state(&mut self) {
        if self.state_inflight || self.drag_node.is_some() {
            return;
        }
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        self.state_inflight = true;
        self.spawn_task(move |c| {
            let result = c.lab_state(&id).map(Box::new);
            Msg::State { lab_id: id, result }
        });
    }

    pub(super) fn refresh_jobs(&mut self) {
        if self.jobs_inflight {
            return;
        }
        let Some(id) = self.current_lab.clone() else {
            self.jobs.clear();
            return;
        };
        self.jobs_inflight = true;
        self.spawn_task(move |c| Msg::Jobs(c.plugin_jobs(&id)));
    }

    pub(super) fn refresh_plugins(&mut self) {
        self.last_plugins_poll = Instant::now();
        self.spawn_task(|c| Msg::Plugins(c.plugins()));
    }

    pub(super) fn refresh_settings(&mut self) {
        self.spawn_task(|c| Msg::Settings(c.settings()));
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(super) fn refresh_preflight(&mut self) {
        self.spawn_task(|c| Msg::Preflight(c.preflight()));
    }

    pub(super) fn refresh_topo_snaps(&mut self) {
        let Some(id) = self.current_lab.clone() else {
            self.topo_snaps.clear();
            return;
        };
        self.spawn_task(move |c| Msg::TopoSnaps(c.topology_snapshots(&id)));
    }

    pub(super) fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    pub(super) fn select_lab(&mut self, id: String) {
        if self.current_lab.as_deref() == Some(&id) {
            return;
        }
        self.current_lab = Some(id);
        self.lab_state = None;
        self.selected_node = None;
        self.selected_cable = None;
        self.port_pick = None;
        self.topo_zoom = 1.0;
        self.topo_pan = egui::Vec2::ZERO;
        self.drag_node = None;
        self.terminal = None;
        self.jobs.clear();
        self.topo_snaps.clear();
        self.refresh_state();
    }

    pub(super) fn handle_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Labs(Ok(labs)) => {
                self.labs_inflight = false;
                self.connection_error = None;
                self.labs = labs;
                let still_there = self
                    .current_lab
                    .as_ref()
                    .map(|id| self.labs.iter().any(|l| &l.id == id))
                    .unwrap_or(false);
                if !still_there {
                    self.current_lab = None;
                    self.lab_state = None;
                    if let Some(first) = self.labs.first() {
                        let id = first.id.clone();
                        self.select_lab(id);
                    }
                }
            }
            Msg::Labs(Err(err)) => {
                self.labs_inflight = false;
                self.connection_error = Some(err);
            }
            Msg::State { lab_id, result } => {
                self.state_inflight = false;
                if self.current_lab.as_deref() != Some(&lab_id) {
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
                        self.last_state_poll = Instant::now();
                        self.lab_state = Some(*state);
                    }
                    Err(err) => {
                        self.connection_error = Some(err);
                    }
                }
            }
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
                }
                Err(err) => self.toast(format!("{label}: {err}"), true),
            },
            Msg::Settings(Ok(s)) => {
                self.iso_dir_edit = s.iso_dir.clone().unwrap_or_default();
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

    pub(super) fn ensure_view_data(&mut self) {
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
            View::Settings if self.settings.is_none() => {
                self.refresh_settings();
                self.refresh_topo_snaps();
            }
            _ => {}
        }
    }

    pub(super) fn confirm_action(&mut self, action: ConfirmAction) {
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

    pub(super) fn execute_confirm(&mut self) {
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

pub(super) const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
pub(super) const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
pub(super) const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
pub(super) const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);

pub(super) fn state_label(raw: &str) -> &str {
    match raw.to_lowercase().as_str() {
        "running" => "en marcha",
        "stopped" => "detenida",
        "starting" => "arrancando",
        "stopping" => "deteniéndose",
        "paused" => "pausada",
        "error" => "error",
        "missing" => "no encontrada",
        "up" => "activa",
        "down" => "caída",
        "active" => "activo",
        "inactive" => "inactivo",
        _ => {
            if raw.is_empty() {
                "—"
            } else {
                raw
            }
        }
    }
}

pub(super) fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Equipment => "Equipo",
        NodeKind::Router => "Router",
        NodeKind::Switch => "Switch",
        NodeKind::Internet => "Internet",
    }
}

pub(super) fn backend_label(backend: NodeBackend) -> &'static str {
    match backend {
        NodeBackend::Vm => "VM QEMU/KVM",
        NodeBackend::Netns => "Netns Linux",
        NodeBackend::Bridge => "Bridge Linux",
        NodeBackend::Uplink => "Uplink autorizado",
    }
}

pub(super) fn base_name(path: &str) -> String {
    if path.trim().is_empty() {
        return "—".into();
    }
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

pub(super) fn fmt_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / 1_048_576.0)
    } else {
        format!("{:.2} GiB", n as f64 / 1_073_741_824.0)
    }
}

pub(super) fn fmt_time(ts: u64) -> String {
    if ts == 0 {
        return "—".into();
    }
    unsafe {
        let t = ts as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return ts.to_string();
        }
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

pub(super) fn fmt_gps_time(ts: u64) -> String {
    if ts == 0 {
        return "—".into();
    }
    unsafe {
        let t = ts as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return ts.to_string();
        }
        format!(
            "{:02}/{:02} {:02}:{:02}:{:02}",
            tm.tm_mday,
            tm.tm_mon + 1,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

fn install_style(ctx: &egui::Context) {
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
            if self.current_lab.is_none() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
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
                    View::Machines => self.view_machines(ui),
                    View::Network => self.view_network(ui),
                    View::Terminal => self.view_terminal(ui),
                    View::Audit => self.view_audit(ui),
                    View::Plugins => self.view_plugins(ui),
                    View::Settings => self.view_settings(ui),
                }
            }
        });

        self.show_dialogs(&ctx);
        self.show_toasts(&ctx);

        if !self.toasts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.state_inflight || self.labs_inflight || self.jobs_inflight {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.view == View::Topology || self.view == View::Plugins {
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

    pub(super) fn open_vm_form(&mut self) {
        let bridge = self
            .lab_state
            .as_ref()
            .and_then(|s| s.bridges.first())
            .map(|b| b.name.clone())
            .unwrap_or_else(|| "lab0".into());
        self.vm_form = VmForm::new(&bridge);
        self.vm_form_error = None;
        self.show_vm_form = true;
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(super) fn open_node_form(&mut self) {
        self.node_form = NodeForm::default();
        self.node_form_error = None;
        self.show_node_form = true;
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(super) fn open_router_form(&mut self, node_id: &str) {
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

    pub(super) fn open_iso_editor(&mut self, vm_name: &str, current: Option<&str>) {
        self.iso_edit_vm = Some(vm_name.to_string());
        self.iso_edit_value = current.unwrap_or("").to_string();
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(super) fn open_snapshots(&mut self, vm_name: &str) {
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

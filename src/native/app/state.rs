//! Estado local, tipos de mensajes y formularios del frontend nativo.

use super::help::HelpPopup;
use super::theme::ThemeDefinition;
use crate::native::api::*;
use crate::native::boot::{BootCommand, BootEvent, BootUi};
use crate::native::window_layout::{WindowGeometry, WindowKind, WindowPrefs};
use crate::protocol::*;
use crate::resources::{ResourceListing, ResourceNode};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::native) enum View {
    Welcome,
    Topology,
    Machines,
    Network,
    Resources,
    Budget,
    Plugins,
    Settings,
}

impl View {
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            View::Welcome => "Inicio",
            View::Topology => "Topología",
            View::Machines => "Máquinas",
            View::Network => "Red",
            View::Resources => "Recursos",
            View::Budget => "Presupuesto",
            View::Plugins => "Plugins",
            View::Settings => "Ajustes",
        }
    }

    pub(in crate::native) const DOCUMENTS: [View; 6] = [
        View::Welcome,
        View::Topology,
        View::Machines,
        View::Network,
        View::Resources,
        View::Budget,
    ];

    /// Documentos accesibles según haya o no un laboratorio abierto y si el
    /// laboratorio actual es de tipo realista (solo entonces aparece Presupuesto).
    pub(in crate::native) fn available_documents(has_lab: bool, is_realistic: bool) -> Vec<Self> {
        Self::DOCUMENTS
            .into_iter()
            .filter(|view| view.is_available(has_lab, is_realistic))
            .collect()
    }

    /// Si la vista puede mostrarse con el contexto actual.
    pub(in crate::native) fn is_available(self, has_lab: bool, is_realistic: bool) -> bool {
        match self {
            View::Welcome | View::Resources => true,
            View::Budget => has_lab && is_realistic,
            _ => has_lab,
        }
    }

    /// `true` en las vistas que usan el espacio de trabajo del laboratorio y,
    /// por tanto, sus paneles laterales (explorador e inspector).
    pub(in crate::native) fn uses_lab_workspace(self) -> bool {
        matches!(
            self,
            View::Topology | View::Machines | View::Network | View::Budget
        )
    }

    /// `true` en las vistas con ribbon contextual propio que sustituye a las
    /// pestañas del laboratorio.
    pub(in crate::native) fn has_contextual_ribbon(self) -> bool {
        matches!(self, View::Resources | View::Settings | View::Plugins)
    }

    /// `true` en las vistas temporales abiertas desde herramientas, que
    /// muestran solo su pestaña de documento y el botón de volver.
    pub(in crate::native) fn is_temporary(self) -> bool {
        matches!(self, View::Settings | View::Plugins)
    }

    /// Vista de documento a partir de su número de atajo `Ctrl+1..5`.
    pub(in crate::native) fn from_document_number(number: usize) -> Option<Self> {
        Self::DOCUMENTS.get(number.checked_sub(1)?).copied()
    }

    /// Número de atajo `1..5` de una vista de documento, si es una de ellas.
    pub(in crate::native) fn document_number(self) -> Option<usize> {
        Self::DOCUMENTS
            .iter()
            .position(|view| *view == self)
            .map(|index| index + 1)
    }

    /// Documento siguiente o anterior dentro de las pestañas disponibles.
    pub(in crate::native) fn cycle_document(
        current: Self,
        has_lab: bool,
        is_realistic: bool,
        backwards: bool,
    ) -> Option<Self> {
        let docs = Self::available_documents(has_lab, is_realistic);
        if docs.len() < 2 {
            return None;
        }
        let index = docs.iter().position(|view| *view == current);
        let next = match (index, backwards) {
            (Some(0), true) | (None, true) => docs.len() - 1,
            (Some(index), true) => index - 1,
            (Some(index), false) => (index + 1) % docs.len(),
            (None, false) => 0,
        };
        Some(docs[next])
    }
}

/// Herramienta activa del plano realista (barra unificada del ribbon).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(in crate::native) enum RealisticTool {
    #[default]
    Select,
    Cable,
    Wall,
    Door,
    Tray,
    Emi,
    PowerLine,
}

impl RealisticTool {
    pub(in crate::native) const ALL: [Self; 7] = [
        Self::Select,
        Self::Cable,
        Self::Wall,
        Self::Door,
        Self::Tray,
        Self::Emi,
        Self::PowerLine,
    ];

    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Select => "Seleccionar/Mover",
            Self::Cable => "Dibujar cable",
            Self::Wall => "Dibujar pared",
            Self::Door => "Colocar puerta/paso",
            Self::Tray => "Dibujar bandeja",
            Self::Emi => "Dibujar interferencia EMI",
            Self::PowerLine => "Dibujar línea eléctrica",
        }
    }

    pub(in crate::native) fn icon(self) -> &'static str {
        match self {
            Self::Select => egui_phosphor::regular::CURSOR,
            Self::Cable => egui_phosphor::regular::PLUG,
            Self::Wall => egui_phosphor::regular::WALL,
            Self::Door => egui_phosphor::regular::DOOR_OPEN,
            Self::Tray => egui_phosphor::regular::LADDER,
            Self::Emi => egui_phosphor::regular::BROADCAST,
            Self::PowerLine => egui_phosphor::regular::LIGHTNING,
        }
    }

    pub(in crate::native) fn hint(self) -> &'static str {
        match self {
            Self::Select => "Seleccionar, mover equipos y editar puntos de ruta (V)",
            Self::Cable => "Elegir dos puertos en el lienzo para cablearlos (C)",
            Self::Wall => "Arrastra en el plano para dibujar una pared (W)",
            Self::Door => "Arrastra para colocar una puerta o paso (D)",
            Self::Tray => "Arrastra para dibujar una bandeja de cables (B)",
            Self::Emi => "Arrastra desde el centro para marcar una zona de interferencia EMI (E)",
            Self::PowerLine => "Arrastra para dibujar una línea eléctrica (L)",
        }
    }

    pub(in crate::native) fn wall_kind(self) -> Option<PlanWallKind> {
        match self {
            Self::Wall => Some(PlanWallKind::Wall),
            Self::Door => Some(PlanWallKind::Door),
            Self::Tray => Some(PlanWallKind::CableTray),
            Self::PowerLine => Some(PlanWallKind::PowerLine),
            _ => None,
        }
    }
}

/// Objetivo del menú contextual de la topología lógica.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::native) enum TopologyContextTarget {
    Canvas,
    Node(String),
    Cable(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum RibbonTab {
    Home,
    Topology,
    Simulation,
    Diagnostics,
    View,
}

impl RibbonTab {
    pub(in crate::native) const ALL: [Self; 5] = [
        Self::Home,
        Self::Topology,
        Self::Simulation,
        Self::Diagnostics,
        Self::View,
    ];

    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Home => "Inicio",
            Self::Topology => "Topología",
            Self::Simulation => "Simulación",
            Self::Diagnostics => "Diagnóstico",
            Self::View => "Vista",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum ResourceSort {
    Name,
    Size,
    Modified,
}

impl ResourceSort {
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Name => "Nombre",
            Self::Size => "Tamaño",
            Self::Modified => "Modificado",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum DrawerTab {
    Terminal,
    Audit,
    Hood,
}

impl DrawerTab {
    pub(in crate::native) const ALL: [Self; 3] = [Self::Terminal, Self::Audit, Self::Hood];

    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Terminal => "Terminal",
            Self::Audit => "Auditoría",
            Self::Hood => "Bajo el capó",
        }
    }
}

pub(in crate::native) enum Msg {
    Boot(BootEvent),
    Labs(Result<Vec<LabSummary>, String>),
    LabCardSummary {
        lab_id: String,
        result: Result<(usize, usize), String>,
    },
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
    Appearance(Result<serde_json::Value, String>),
    Preflight(Result<PreflightResponse, String>),
    TopoSnaps(Result<Vec<crate::manager::TopologySnapshotSummary>, String>),
    Plugins(Result<PluginsResponse, String>),
    Jobs(Result<Vec<crate::plugins::PluginJob>, String>),
    Snapshots {
        vm: String,
        result: Result<Vec<String>, String>,
    },
    ResourceList {
        path: String,
        result: Result<ResourceListing, String>,
    },
    ResourceTree(Result<Vec<ResourceNode>, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum ResourceTransferMode {
    Move,
    Copy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum ResourceVmAction {
    AssignIso,
    InstallDisk,
}

pub(in crate::native) struct ResourceNewFolderDialog {
    pub(in crate::native) parent: String,
    pub(in crate::native) name: String,
}

pub(in crate::native) struct ResourceTransferDialog {
    pub(in crate::native) from: String,
    pub(in crate::native) mode: ResourceTransferMode,
    pub(in crate::native) dest: String,
}

pub(in crate::native) struct ResourceUploadDialog {
    pub(in crate::native) dir: String,
    pub(in crate::native) path: String,
    pub(in crate::native) overwrite: bool,
}

pub(in crate::native) struct ResourceDownloadDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) target: String,
}

pub(in crate::native) struct ResourceExportDialog {
    pub(in crate::native) lab_id: String,
    pub(in crate::native) path: String,
    pub(in crate::native) overwrite: bool,
}

pub(in crate::native) struct ResourceImportDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) name: String,
}

pub(in crate::native) struct ResourceVmDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) action: ResourceVmAction,
    pub(in crate::native) vm: String,
}

pub(in crate::native) struct Toast {
    pub(in crate::native) text: String,
    pub(in crate::native) error: bool,
    pub(in crate::native) at: Instant,
}

#[derive(Clone)]
pub(in crate::native) struct VmForm {
    pub(in crate::native) name: String,
    pub(in crate::native) memory_mb: u32,
    pub(in crate::native) cpus: u32,
    pub(in crate::native) disk_gb: u32,
    pub(in crate::native) iso: String,
    pub(in crate::native) disk_image: String,
    pub(in crate::native) offline: bool,
    pub(in crate::native) nics: Vec<(String, String)>,
    pub(in crate::native) cloud_init: bool,
    pub(in crate::native) ci_profile: String,
    pub(in crate::native) ci_user: String,
    pub(in crate::native) ci_password: String,
    pub(in crate::native) ci_ssh_key: String,
    pub(in crate::native) shared_folders: Vec<crate::protocol::SharedFolder>,
}

impl VmForm {
    pub(in crate::native) fn new(default_bridge: &str) -> Self {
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
            shared_folders: Vec::new(),
        }
    }
}

/// Formulario de edición de recursos de una VM existente (RAM, vCPU y disco).
#[derive(Clone)]
pub(in crate::native) struct VmConfigForm {
    pub(in crate::native) vm: String,
    pub(in crate::native) memory_mb: u32,
    pub(in crate::native) cpus: u32,
    pub(in crate::native) disk_gb: u32,
}

#[derive(Clone)]
pub(in crate::native) struct NodeForm {
    pub(in crate::native) kind: String,
    pub(in crate::native) backend: String,
    pub(in crate::native) subtype: String,
    pub(in crate::native) color: String,
    pub(in crate::native) icon: String,
    pub(in crate::native) name: String,
    pub(in crate::native) ports: u32,
    pub(in crate::native) memory_mb: u32,
    pub(in crate::native) cpus: u32,
    pub(in crate::native) disk_gb: u32,
    pub(in crate::native) iso: String,
    pub(in crate::native) disk_image: String,
    pub(in crate::native) ci_user: String,
    pub(in crate::native) ci_password: String,
    pub(in crate::native) ci_ssh_key: String,
}

impl Default for NodeForm {
    fn default() -> Self {
        Self {
            kind: "equipment".into(),
            backend: "vm".into(),
            subtype: "pc".into(),
            color: String::new(),
            icon: String::new(),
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

/// Formulario de apariencia (color e icono) de un nodo lógico existente.
#[derive(Clone)]
pub(in crate::native) struct NodeAppearanceForm {
    pub(in crate::native) node_id: String,
    pub(in crate::native) node_name: String,
    pub(in crate::native) kind: NodeKind,
    pub(in crate::native) color: String,
    pub(in crate::native) icon: String,
}

/// Estado de edición in-place del nombre del nodo en el inspector.
#[derive(Clone)]
pub(in crate::native) struct NodeRenameForm {
    pub(in crate::native) node_id: String,
    pub(in crate::native) value: String,
    pub(in crate::native) focus_requested: bool,
}

#[derive(Clone)]
pub(in crate::native) struct RouterForm {
    pub(in crate::native) node_ref: String,
    pub(in crate::native) forwarding: bool,
    pub(in crate::native) nat: bool,
    pub(in crate::native) default_gateway: String,
    pub(in crate::native) wan_port: String,
    pub(in crate::native) ports: Vec<(String, String)>,
}

/// Formulario del uplink autorizado (modo, subred y DHCP).
#[derive(Clone)]
pub(in crate::native) struct UplinkForm {
    pub(in crate::native) mode: UplinkMode,
    pub(in crate::native) nat: bool,
    pub(in crate::native) host_if: String,
    pub(in crate::native) prefix: u8,
    pub(in crate::native) dhcp_server: bool,
    pub(in crate::native) dhcp_client: bool,
}

impl Default for UplinkForm {
    fn default() -> Self {
        Self {
            mode: UplinkMode::Nat,
            nat: true,
            host_if: String::new(),
            prefix: default_uplink_prefix(),
            dhcp_server: true,
            dhcp_client: true,
        }
    }
}

impl UplinkForm {
    /// Rellena el formulario con el uplink vigente o con los valores por
    /// defecto del modo NAT si el laboratorio aún no tiene uplink.
    pub(in crate::native) fn from_info(info: Option<&UplinkInfo>) -> Self {
        match info {
            Some(info) => Self {
                mode: info.mode,
                nat: info.mode == UplinkMode::Nat && info.nat,
                host_if: info.host_if.clone(),
                prefix: info.prefix,
                dhcp_server: info.dhcp_server,
                dhcp_client: info.dhcp_client || info.mode == UplinkMode::Bridge,
            },
            None => Self::default(),
        }
    }
}

/// Editor de la instalación física (medio, holgura y puntos de ruta) de un
/// cable del laboratorio realista.
#[derive(Clone)]
pub(in crate::native) struct CableRouteForm {
    pub(in crate::native) cable_id: String,
    pub(in crate::native) cable_name: String,
    pub(in crate::native) medium: CableMedium,
    pub(in crate::native) slack_m: f64,
    pub(in crate::native) waypoints: Vec<PlanPoint>,
    pub(in crate::native) custom: Option<CustomCableSpec>,
    pub(in crate::native) force: bool,
}

/// Diálogo de exportación del presupuesto a la biblioteca de recursos.
#[derive(Clone)]
pub(in crate::native) struct BudgetExportDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) format: String,
    pub(in crate::native) overwrite: bool,
}

/// Diálogo de exportación aislada del plano realista (`planos/*.svg|json`).
#[derive(Clone)]
pub(in crate::native) struct PlanExportDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) format: String,
    pub(in crate::native) overwrite: bool,
}

/// Diálogo de importación de un plano JSON de la biblioteca.
#[derive(Clone)]
pub(in crate::native) struct PlanImportDialog {
    pub(in crate::native) path: String,
    pub(in crate::native) force: bool,
}

pub(in crate::native) enum ConfirmAction {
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
    DisableUplink {
        lab: String,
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
    DeleteResource {
        path: String,
        name: String,
        is_dir: bool,
    },
    Exit,
}

pub(in crate::native) struct ConfirmDialog {
    pub(in crate::native) title: String,
    pub(in crate::native) text: String,
    pub(in crate::native) action: ConfirmAction,
    pub(in crate::native) keep_disk: bool,
    pub(in crate::native) ask_keep_disk: bool,
}

impl ConfirmDialog {
    /// Verbo concreto de la acción para el botón primario (no un «Confirmar» genérico).
    pub(in crate::native) fn action_label(&self) -> &'static str {
        match self.action {
            ConfirmAction::DeleteLab { .. } => "Eliminar laboratorio",
            ConfirmAction::DeleteVm { .. } => "Eliminar VM",
            ConfirmAction::DeleteNode { .. } => "Eliminar nodo",
            ConfirmAction::DeleteBridge { .. } => "Eliminar bridge",
            ConfirmAction::DeleteLink { .. } => "Eliminar veth",
            ConfirmAction::DisableUplink { .. } => "Desactivar uplink",
            ConfirmAction::DisconnectCable { .. } => "Desconectar cable",
            ConfirmAction::RestoreSnapshot { .. } => "Restaurar instantánea",
            ConfirmAction::DeleteSnapshot { .. } => "Borrar instantánea",
            ConfirmAction::DeleteResource { is_dir, .. } => {
                if is_dir {
                    "Eliminar carpeta"
                } else {
                    "Eliminar archivo"
                }
            }
            ConfirmAction::Exit => "Cerrar programa",
        }
    }
}

pub(in crate::native) enum TermCmd {
    Data(String),
    /// Cambia el tamaño (columnas, filas) de la terminal y avisa al PTY.
    Resize {
        cols: u16,
        rows: u16,
    },
    Close,
}

/// Rango de selección de texto `(fila, columna)` en la rejilla de la terminal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::native) struct TermSelection {
    pub(in crate::native) anchor: (usize, usize),
    pub(in crate::native) head: (usize, usize),
}

pub(in crate::native) struct TerminalSession {
    pub(in crate::native) title: String,
    pub(in crate::native) screen: Arc<Mutex<crate::native::term_emu::TermEmu>>,
    pub(in crate::native) input: Sender<TermCmd>,
    pub(in crate::native) alive: Arc<AtomicBool>,
    /// Pide el foco de teclado en el primer dibujo de la sesión.
    pub(in crate::native) focus_pending: AtomicBool,
    /// Hay una petición de pegado pendiente de recibir `Event::Paste`.
    pub(in crate::native) paste_pending: AtomicBool,
    /// Selección activa con el ratón sobre la rejilla de la terminal.
    pub(in crate::native) selection: Mutex<Option<TermSelection>>,
}

/// Contenido vivo de una ventana de terminal remoto (serial o VNC).
pub(in crate::native) enum WindowContent {
    Serial(TerminalSession),
    Vnc(crate::native::vnc::VncSession),
}

/// Ventana flotante o nativa de una consola serial o pantalla VNC.
pub(in crate::native) struct TerminalWindow {
    /// Clave estable `tipo:lab/vm` usada también en el archivo de preferencias.
    pub(in crate::native) key: String,
    pub(in crate::native) kind: WindowKind,
    pub(in crate::native) title: String,
    pub(in crate::native) content: WindowContent,
    pub(in crate::native) geometry: WindowGeometry,
    /// Aplica la geometría en el siguiente dibujo (apertura, plantilla o cambio de modo).
    pub(in crate::native) pending_geometry: bool,
    pub(in crate::native) focus_requested: bool,
}

pub(in crate::native) struct NativeApp {
    pub(in crate::native) client: ApiClient,
    pub(in crate::native) home: PathBuf,
    pub(in crate::native) tx: Sender<Msg>,
    pub(in crate::native) rx: Receiver<Msg>,
    pub(in crate::native) boot: BootUi,
    pub(in crate::native) boot_cmd: tokio::sync::mpsc::UnboundedSender<BootCommand>,
    pub(in crate::native) labs: Vec<LabSummary>,
    pub(in crate::native) lab_card_summaries: HashMap<String, (usize, usize)>,
    pub(in crate::native) lab_card_errors: HashMap<String, String>,
    pub(in crate::native) lab_card_summaries_inflight: HashSet<String>,
    pub(in crate::native) current_lab: Option<String>,
    pub(in crate::native) lab_state: Option<LabState>,
    pub(in crate::native) view: View,
    pub(in crate::native) ribbon_tab: RibbonTab,
    pub(in crate::native) drawer_tab: DrawerTab,
    pub(in crate::native) welcome_filter: String,
    pub(in crate::native) welcome_labs_filter_seen: String,
    pub(in crate::native) welcome_labs_reset_scroll: bool,
    pub(in crate::native) welcome_visible_last_frame: bool,
    pub(in crate::native) explorer_visible: bool,
    pub(in crate::native) inspector_visible: bool,
    pub(in crate::native) bottom_drawer_visible: bool,
    pub(in crate::native) ribbon_collapsed: bool,
    pub(in crate::native) show_shortcuts: bool,
    pub(in crate::native) show_about: bool,
    // ayuda contextual, manual integrado y fichas de cables
    pub(in crate::native) status_hint: Option<String>,
    pub(in crate::native) zoom_input: String,
    pub(in crate::native) help_mode: bool,
    pub(in crate::native) help_popup: Option<HelpPopup>,
    pub(in crate::native) show_manual: bool,
    pub(in crate::native) manual_doc: usize,
    pub(in crate::native) manual_filter: String,
    pub(in crate::native) cable_info: Option<CableMedium>,
    // laboratorio realista: catálogo, editor del plano, rutas y presupuesto
    pub(in crate::native) show_cable_catalog: bool,
    pub(in crate::native) pending_cable_medium: Option<CableMedium>,
    pub(in crate::native) realistic_tool: RealisticTool,
    pub(in crate::native) realistic_draw_start: Option<PlanPoint>,
    pub(in crate::native) realistic_plan_editor: Option<RealisticPlan>,
    pub(in crate::native) realistic_plan_force: bool,
    pub(in crate::native) realistic_plan_undo: Vec<RealisticPlan>,
    pub(in crate::native) realistic_plan_redo: Vec<RealisticPlan>,
    pub(in crate::native) realistic_editor_last: Option<RealisticPlan>,
    // visor 3D del plano realista (cámara orbital, picking y zoom compartido)
    pub(in crate::native) realistic_view_3d: bool,
    pub(in crate::native) realistic_camera: crate::native::scene3d::Camera3D,
    pub(in crate::native) realistic_camera_preset: crate::native::scene3d::CameraPreset,
    pub(in crate::native) realistic_camera_key: Option<String>,
    pub(in crate::native) cable_route_form: Option<CableRouteForm>,
    pub(in crate::native) budget_export: Option<BudgetExportDialog>,
    pub(in crate::native) plan_export: Option<PlanExportDialog>,
    pub(in crate::native) plan_import: Option<PlanImportDialog>,
    pub(in crate::native) selected_node: Option<String>,
    pub(in crate::native) selected_cable: Option<String>,
    pub(in crate::native) topology_context: Option<TopologyContextTarget>,
    pub(in crate::native) port_pick: Option<CableEndpoint>,
    pub(in crate::native) toasts: Vec<Toast>,
    pub(in crate::native) connection_error: Option<String>,
    pub(in crate::native) api_connected: bool,
    pub(in crate::native) labs_inflight: bool,
    pub(in crate::native) state_inflight: bool,
    pub(in crate::native) jobs_inflight: bool,
    pub(in crate::native) settings_inflight: bool,
    pub(in crate::native) isos_inflight: bool,
    pub(in crate::native) plugins_inflight: bool,
    pub(in crate::native) last_labs_poll: Instant,
    pub(in crate::native) last_state_poll: Instant,
    pub(in crate::native) last_jobs_poll: Instant,
    pub(in crate::native) last_plugins_poll: Instant,
    pub(in crate::native) last_settings_poll: Instant,
    // topología
    pub(in crate::native) topo_zoom: f32,
    pub(in crate::native) topo_pan: egui::Vec2,
    pub(in crate::native) drag_node: Option<(String, egui::Vec2)>,
    pub(in crate::native) drag_moved: bool,
    pub(in crate::native) drag_connect: Option<String>,
    pub(in crate::native) drag_waypoint: Option<(String, usize)>,
    pub(in crate::native) drag_waypoint_moved: bool,
    // vista «Bajo el capó»
    pub(in crate::native) hood_positions: HashMap<String, Position>,
    pub(in crate::native) hood_zoom: f32,
    pub(in crate::native) hood_pan: egui::Vec2,
    pub(in crate::native) hood_drag: Option<(String, egui::Vec2)>,
    pub(in crate::native) hood_drag_moved: bool,
    pub(in crate::native) hood_selected: Option<(String, String)>,
    // apariencia (tema y acento)
    pub(in crate::native) theme_id: String,
    pub(in crate::native) theme_accent: String,
    pub(in crate::native) cable_colors: HashMap<CableMedium, [u8; 4]>,
    pub(in crate::native) custom_themes: Vec<ThemeDefinition>,
    pub(in crate::native) custom_theme_errors: Vec<String>,
    pub(in crate::native) applied_theme_key: Option<String>,
    pub(in crate::native) appearance_dirty: bool,
    /// `true` tras cambiar la apariencia en esta sesión; evita que una
    /// respuesta antigua de `GET /api/settings` pise la elección local.
    pub(in crate::native) appearance_touched: bool,
    pub(in crate::native) last_appearance_change: Instant,
    // vistas / ajustes
    pub(in crate::native) settings: Option<SettingsResponse>,
    pub(in crate::native) isos: Option<crate::settings::IsoListing>,
    pub(in crate::native) preflight: Option<PreflightResponse>,
    pub(in crate::native) topo_snaps: Vec<crate::manager::TopologySnapshotSummary>,
    pub(in crate::native) plugins: Option<PluginsResponse>,
    pub(in crate::native) jobs: Vec<crate::plugins::PluginJob>,
    pub(in crate::native) plugin_targets: HashMap<String, (String, String)>,
    pub(in crate::native) iso_dir_edit: String,
    // explorador de recursos
    pub(in crate::native) resource_listing: Option<ResourceListing>,
    pub(in crate::native) resource_tree: Vec<ResourceNode>,
    pub(in crate::native) resource_current: String,
    pub(in crate::native) resource_selected: Option<String>,
    pub(in crate::native) resource_search: String,
    pub(in crate::native) resource_sort: ResourceSort,
    pub(in crate::native) resource_sort_asc: bool,
    pub(in crate::native) resource_inflight: bool,
    pub(in crate::native) resource_tree_inflight: bool,
    pub(in crate::native) resource_initialized: bool,
    pub(in crate::native) focus_resource_search: bool,
    pub(in crate::native) focus_welcome_filter: bool,
    pub(in crate::native) resource_error: Option<String>,
    pub(in crate::native) resource_expanded: HashSet<String>,
    pub(in crate::native) resource_new_folder: Option<ResourceNewFolderDialog>,
    pub(in crate::native) resource_rename: Option<(String, String)>,
    pub(in crate::native) resource_transfer: Option<ResourceTransferDialog>,
    pub(in crate::native) resource_upload: Option<ResourceUploadDialog>,
    pub(in crate::native) resource_download: Option<ResourceDownloadDialog>,
    pub(in crate::native) resource_export: Option<ResourceExportDialog>,
    pub(in crate::native) resource_import: Option<ResourceImportDialog>,
    pub(in crate::native) resource_vm: Option<ResourceVmDialog>,
    pub(in crate::native) disk_upload_paths: HashMap<String, String>,
    pub(in crate::native) disk_download_paths: HashMap<String, String>,
    pub(in crate::native) topo_snap_name: String,
    pub(in crate::native) show_topo_snaps: bool,
    pub(in crate::native) host_confirm: bool,
    pub(in crate::native) vm_attach_bridge: HashMap<String, String>,
    pub(in crate::native) master_edit: HashMap<String, String>,
    // terminal del cajón y ventanas de consola serial / VNC
    pub(in crate::native) terminal: Option<TerminalSession>,
    pub(in crate::native) windows: Vec<TerminalWindow>,
    pub(in crate::native) window_prefs: WindowPrefs,
    pub(in crate::native) window_prefs_dirty: bool,
    pub(in crate::native) last_window_prefs_save: Instant,
    // diálogos
    pub(in crate::native) show_new_lab: bool,
    pub(in crate::native) new_lab_name: String,
    pub(in crate::native) new_lab_type: LabType,
    pub(in crate::native) show_vm_form: bool,
    pub(in crate::native) vm_form: VmForm,
    pub(in crate::native) vm_form_error: Option<String>,
    pub(in crate::native) show_node_form: bool,
    pub(in crate::native) node_form: NodeForm,
    pub(in crate::native) node_form_error: Option<String>,
    pub(in crate::native) node_appearance: Option<NodeAppearanceForm>,
    pub(in crate::native) node_rename: Option<NodeRenameForm>,
    pub(in crate::native) router_form: Option<RouterForm>,
    pub(in crate::native) show_uplink: bool,
    pub(in crate::native) uplink_form: UplinkForm,
    pub(in crate::native) show_new_bridge: bool,
    pub(in crate::native) bridge_name: String,
    pub(in crate::native) show_new_link: bool,
    pub(in crate::native) link_name: String,
    pub(in crate::native) link_peer: String,
    pub(in crate::native) show_new_vlan: bool,
    pub(in crate::native) vlan_parent: String,
    pub(in crate::native) vlan_id: u32,
    pub(in crate::native) snapshot_vm: Option<String>,
    pub(in crate::native) snapshot_list: Option<Vec<String>>,
    pub(in crate::native) snapshot_new: String,
    pub(in crate::native) iso_edit_vm: Option<String>,
    pub(in crate::native) iso_edit_value: String,
    pub(in crate::native) shared_edit_vm: Option<String>,
    pub(in crate::native) shared_edit_folders: Vec<crate::protocol::SharedFolder>,
    pub(in crate::native) vm_config_edit: Option<VmConfigForm>,
    pub(in crate::native) confirm: Option<ConfirmDialog>,
    pub(in crate::native) exit_confirmed: bool,
}

impl NativeApp {
    pub(in crate::native) fn new(
        cc: &eframe::CreationContext<'_>,
        client: ApiClient,
        home: PathBuf,
        tx: Sender<Msg>,
        rx: Receiver<Msg>,
        boot_cmd: tokio::sync::mpsc::UnboundedSender<BootCommand>,
    ) -> Self {
        super::theme::install_fonts(&cc.egui_ctx);
        let (custom_themes, custom_theme_errors) = super::theme::load_custom_themes(&home);
        let local_settings = crate::settings::load(&home);
        let window_prefs = WindowPrefs::load(&home);
        Self {
            client,
            home,
            tx,
            rx,
            boot: BootUi::new(),
            boot_cmd,
            labs: Vec::new(),
            lab_card_summaries: HashMap::new(),
            lab_card_errors: HashMap::new(),
            lab_card_summaries_inflight: HashSet::new(),
            current_lab: None,
            lab_state: None,
            view: View::Welcome,
            ribbon_tab: RibbonTab::Home,
            drawer_tab: DrawerTab::Terminal,
            welcome_filter: String::new(),
            welcome_labs_filter_seen: String::new(),
            welcome_labs_reset_scroll: true,
            welcome_visible_last_frame: false,
            explorer_visible: true,
            inspector_visible: true,
            bottom_drawer_visible: false,
            ribbon_collapsed: false,
            show_shortcuts: false,
            show_about: false,
            status_hint: None,
            zoom_input: "100".into(),
            help_mode: false,
            help_popup: None,
            show_manual: false,
            manual_doc: 0,
            manual_filter: String::new(),
            cable_info: None,
            show_cable_catalog: false,
            pending_cable_medium: None,
            realistic_tool: RealisticTool::Select,
            realistic_draw_start: None,
            realistic_plan_editor: None,
            realistic_plan_force: false,
            realistic_plan_undo: Vec::new(),
            realistic_plan_redo: Vec::new(),
            realistic_editor_last: None,
            realistic_view_3d: false,
            realistic_camera: crate::native::scene3d::Camera3D::default(),
            realistic_camera_preset: crate::native::scene3d::CameraPreset::Isometric,
            realistic_camera_key: None,
            cable_route_form: None,
            budget_export: None,
            plan_export: None,
            plan_import: None,
            selected_node: None,
            selected_cable: None,
            topology_context: None,
            port_pick: None,
            toasts: Vec::new(),
            connection_error: None,
            api_connected: false,
            labs_inflight: false,
            state_inflight: false,
            jobs_inflight: false,
            settings_inflight: false,
            isos_inflight: false,
            plugins_inflight: false,
            last_labs_poll: Instant::now(),
            last_state_poll: Instant::now(),
            last_jobs_poll: Instant::now(),
            last_plugins_poll: Instant::now()
                .checked_sub(Duration::from_secs(10))
                .unwrap_or_else(Instant::now),
            last_settings_poll: Instant::now(),
            topo_zoom: 1.0,
            topo_pan: egui::Vec2::ZERO,
            drag_node: None,
            drag_moved: false,
            drag_connect: None,
            drag_waypoint: None,
            drag_waypoint_moved: false,
            hood_positions: HashMap::new(),
            hood_zoom: 1.0,
            hood_pan: egui::Vec2::ZERO,
            hood_drag: None,
            hood_drag_moved: false,
            hood_selected: None,
            theme_id: local_settings.theme,
            theme_accent: local_settings.accent,
            cable_colors: local_settings.cable_colors,
            custom_themes,
            custom_theme_errors,
            applied_theme_key: None,
            appearance_dirty: false,
            appearance_touched: false,
            last_appearance_change: Instant::now(),
            settings: None,
            isos: None,
            preflight: None,
            topo_snaps: Vec::new(),
            plugins: None,
            jobs: Vec::new(),
            plugin_targets: HashMap::new(),
            iso_dir_edit: String::new(),
            resource_listing: None,
            resource_tree: Vec::new(),
            resource_current: String::new(),
            resource_selected: None,
            resource_search: String::new(),
            resource_sort: ResourceSort::Name,
            resource_sort_asc: true,
            resource_inflight: false,
            resource_tree_inflight: false,
            resource_initialized: false,
            focus_resource_search: false,
            focus_welcome_filter: false,
            resource_error: None,
            resource_expanded: HashSet::new(),
            resource_new_folder: None,
            resource_rename: None,
            resource_transfer: None,
            resource_upload: None,
            resource_download: None,
            resource_export: None,
            resource_import: None,
            resource_vm: None,
            disk_upload_paths: HashMap::new(),
            disk_download_paths: HashMap::new(),
            topo_snap_name: String::new(),
            show_topo_snaps: false,
            host_confirm: false,
            vm_attach_bridge: HashMap::new(),
            master_edit: HashMap::new(),
            terminal: None,
            windows: Vec::new(),
            window_prefs,
            window_prefs_dirty: false,
            last_window_prefs_save: Instant::now(),
            show_new_lab: false,
            new_lab_name: String::new(),
            new_lab_type: LabType::HighLevel,
            show_vm_form: false,
            vm_form: VmForm::new("lab0"),
            vm_form_error: None,
            show_node_form: false,
            node_form: NodeForm::default(),
            node_form_error: None,
            node_appearance: None,
            node_rename: None,
            router_form: None,
            show_uplink: false,
            uplink_form: UplinkForm::default(),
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
            shared_edit_vm: None,
            shared_edit_folders: Vec::new(),
            vm_config_edit: None,
            confirm: None,
            exit_confirmed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DrawerTab, RibbonTab, View};

    #[test]
    fn herramientas_del_plano_realista_cubren_todos_los_elementos() {
        use super::{PlanWallKind, RealisticTool};
        assert_eq!(RealisticTool::Wall.wall_kind(), Some(PlanWallKind::Wall));
        assert_eq!(RealisticTool::Door.wall_kind(), Some(PlanWallKind::Door));
        assert_eq!(
            RealisticTool::Tray.wall_kind(),
            Some(PlanWallKind::CableTray)
        );
        assert_eq!(
            RealisticTool::PowerLine.wall_kind(),
            Some(PlanWallKind::PowerLine)
        );
        assert_eq!(RealisticTool::Select.wall_kind(), None);
        assert_eq!(RealisticTool::Cable.wall_kind(), None);
        assert_eq!(RealisticTool::Emi.wall_kind(), None);
        for tool in RealisticTool::ALL {
            assert!(!tool.label().is_empty());
            assert!(!tool.icon().is_empty());
            assert!(!tool.hint().is_empty());
        }
    }

    #[test]
    fn documentos_principales_y_herramientas_temporales_estan_separados() {
        assert_eq!(
            View::DOCUMENTS.map(View::label),
            [
                "Inicio",
                "Topología",
                "Máquinas",
                "Red",
                "Recursos",
                "Presupuesto"
            ]
        );
        assert!(!View::DOCUMENTS.contains(&View::Plugins));
        assert!(!View::DOCUMENTS.contains(&View::Settings));
    }

    #[test]
    fn las_confirmaciones_usan_verbos_concretos() {
        use super::{ConfirmAction, ConfirmDialog};
        let dialog = |action| ConfirmDialog {
            title: String::new(),
            text: String::new(),
            action,
            keep_disk: false,
            ask_keep_disk: false,
        };
        assert_eq!(
            dialog(ConfirmAction::DeleteVm {
                lab: "l".into(),
                name: "v".into()
            })
            .action_label(),
            "Eliminar VM"
        );
        assert_eq!(
            dialog(ConfirmAction::RestoreSnapshot {
                lab: "l".into(),
                vm: "v".into(),
                snap: "s".into()
            })
            .action_label(),
            "Restaurar instantánea"
        );
        assert_eq!(
            dialog(ConfirmAction::DisconnectCable {
                lab: "l".into(),
                cable: "c".into()
            })
            .action_label(),
            "Desconectar cable"
        );
    }

    #[test]
    fn ribbon_y_cajon_exponen_sus_pestanas_en_orden() {
        assert_eq!(
            RibbonTab::ALL.map(RibbonTab::label),
            ["Inicio", "Topología", "Simulación", "Diagnóstico", "Vista"]
        );
        assert_eq!(
            DrawerTab::ALL.map(DrawerTab::label),
            ["Terminal", "Auditoría", "Bajo el capó"]
        );
    }

    #[test]
    fn vistas_adaptan_paneles_y_ribbon_al_contexto() {
        use super::View;
        for view in [View::Topology, View::Machines, View::Network, View::Budget] {
            assert!(
                view.uses_lab_workspace(),
                "{view:?} debe usar paneles del lab"
            );
            assert!(
                !view.has_contextual_ribbon(),
                "{view:?} usa el ribbon del lab"
            );
        }
        for view in [View::Resources, View::Settings, View::Plugins] {
            assert!(
                !view.uses_lab_workspace(),
                "{view:?} no debe mostrar paneles del lab"
            );
            assert!(
                view.has_contextual_ribbon(),
                "{view:?} debe mostrar ribbon contextual"
            );
        }
        assert!(!View::Welcome.uses_lab_workspace());
        assert!(!View::Welcome.has_contextual_ribbon());
        assert!(View::Settings.is_temporary() && View::Plugins.is_temporary());
        assert!(!View::Resources.is_temporary());
    }

    #[test]
    fn documentos_numerados_y_disponibles_segun_laboratorio() {
        use super::View;
        assert_eq!(View::from_document_number(1), Some(View::Welcome));
        assert_eq!(View::from_document_number(5), Some(View::Resources));
        assert_eq!(View::from_document_number(6), Some(View::Budget));
        assert_eq!(View::from_document_number(0), None);
        assert_eq!(View::from_document_number(7), None);
        assert_eq!(View::Resources.document_number(), Some(5));
        assert_eq!(View::Budget.document_number(), Some(6));
        assert_eq!(View::Plugins.document_number(), None);
        assert!(View::Welcome.is_available(false, false));
        assert!(View::Resources.is_available(false, false));
        assert!(!View::Topology.is_available(false, false));
        assert!(View::Topology.is_available(true, false));
        assert!(!View::Budget.is_available(true, false));
        assert!(View::Budget.is_available(true, true));
        assert_eq!(
            View::available_documents(false, false),
            vec![View::Welcome, View::Resources]
        );
        assert_eq!(
            View::available_documents(true, false),
            vec![
                View::Welcome,
                View::Topology,
                View::Machines,
                View::Network,
                View::Resources
            ]
        );
        assert!(View::available_documents(true, true).contains(&View::Budget));
    }

    #[test]
    fn ciclo_de_documentos_respeta_disponibilidad() {
        use super::View;
        assert_eq!(
            View::cycle_document(View::Welcome, true, false, false),
            Some(View::Topology)
        );
        assert_eq!(
            View::cycle_document(View::Welcome, true, false, true),
            Some(View::Resources)
        );
        assert_eq!(
            View::cycle_document(View::Welcome, true, true, true),
            Some(View::Budget)
        );
        assert_eq!(
            View::cycle_document(View::Resources, false, false, false),
            Some(View::Welcome)
        );
        assert_eq!(
            View::cycle_document(View::Topology, false, false, false),
            Some(View::Welcome)
        );
        assert_eq!(
            View::cycle_document(View::Topology, true, false, false),
            Some(View::Machines)
        );
        assert_eq!(
            View::cycle_document(View::Welcome, false, false, true),
            Some(View::Resources)
        );
    }
}

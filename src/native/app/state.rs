//! Estado local, tipos de mensajes y formularios del frontend nativo.
//!
//! Para quien empieza en Rust: en una app egui/eframe el estado vive en una
//! única estructura (`NativeApp`) que se presta como `&mut self` en cada
//! fotograma. Como las peticiones HTTP no deben bloquear el dibujo, se lanzan
//! en hilos que envían un [`Msg`] por un canal (`std::sync::mpsc`), y el hilo
//! de la interfaz los recoge con `try_recv` y llama a `handle_msg`. Los campos
//! `*_inflight` evitan lanzar dos peticiones iguales a la vez.
//!
//! Este archivo define los tipos compartidos por `tasks`, `update` y `ui`:
//! vistas, mensajes, formularios, acciones que requieren confirmación y el
//! propio estado de la aplicación.

use crate::native::api::*;
use crate::native::theme::Accent;
use crate::protocol::*;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Nivel de detalle de la interfaz.
///
/// En **alto nivel** solo se ofrecen las vistas esenciales (resumen, máquinas,
/// red, recursos y ajustes); en **detallado** se añaden las herramientas
/// técnicas de diagnóstico (topología, «Bajo el capó», terminal, auditoría y
/// plugins). Se conmuta desde el menú «Ver» o con `Ctrl+Alt+1/2`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::native) enum DetailLevel {
    HighLevel,
    Detailed,
}

impl DetailLevel {
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            DetailLevel::HighLevel => "Alto nivel",
            DetailLevel::Detailed => "Detallado",
        }
    }
}

/// Categorías de la vista de ajustes. Evita un único panel largo separando
/// apariencia, entorno, transferencia, instantáneas y acciones peligrosas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::native) enum SettingsCategory {
    Appearance,
    Environment,
    Transfer,
    Snapshots,
    Danger,
}

impl SettingsCategory {
    pub(in crate::native) const ALL: [SettingsCategory; 5] = [
        SettingsCategory::Appearance,
        SettingsCategory::Environment,
        SettingsCategory::Transfer,
        SettingsCategory::Snapshots,
        SettingsCategory::Danger,
    ];

    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            SettingsCategory::Appearance => "Apariencia",
            SettingsCategory::Environment => "Entorno",
            SettingsCategory::Transfer => "Importar / exportar",
            SettingsCategory::Snapshots => "Instantáneas",
            SettingsCategory::Danger => "Zona peligrosa",
        }
    }

    pub(in crate::native) fn icon(self) -> &'static str {
        match self {
            SettingsCategory::Appearance => "◐",
            SettingsCategory::Environment => "⚙",
            SettingsCategory::Transfer => "⇅",
            SettingsCategory::Snapshots => "◷",
            SettingsCategory::Danger => "⚠",
        }
    }

    pub(in crate::native) fn description(self) -> &'static str {
        match self {
            SettingsCategory::Appearance => "Color de acento y vista previa del tema",
            SettingsCategory::Environment => "Preflight de unshare, KVM, QEMU y permisos",
            SettingsCategory::Transfer => "Exportar o importar la configuración del laboratorio",
            SettingsCategory::Snapshots => "Copias guardadas de la topología del laboratorio",
            SettingsCategory::Danger => "Eliminar el laboratorio activo y sus datos",
        }
    }
}

/// Vistas principales que se pueden mostrar como pestañas del área de trabajo.
///
/// `Copy` permite pasarlas por valor sin mover ni clonar; `PartialEq` se usa
/// para resaltar la vista activa en la barra de pestañas y el menú «Ver».
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::native) enum View {
    Overview,
    Topology,
    Hood,
    Machines,
    Network,
    Resources,
    Terminal,
    Audit,
    Plugins,
    Settings,
}

impl View {
    /// Texto en español que se muestra en pestañas y menús para esta vista.
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            View::Overview => "Resumen",
            View::Topology => "Topología",
            View::Hood => "Bajo el capó",
            View::Machines => "Máquinas",
            View::Network => "Red",
            View::Resources => "Recursos",
            View::Terminal => "Terminal",
            View::Audit => "Auditoría",
            View::Plugins => "Plugins",
            View::Settings => "Ajustes",
        }
    }

    /// Glifo del icono mostrado junto al nombre en pestañas y menús.
    pub(in crate::native) fn icon(self) -> &'static str {
        match self {
            View::Overview => "⌂",
            View::Topology => "◈",
            View::Hood => "▤",
            View::Machines => "▣",
            View::Network => "⇄",
            View::Resources => "▥",
            View::Terminal => "▸",
            View::Audit => "◷",
            View::Plugins => "❖",
            View::Settings => "⚙",
        }
    }

    /// Número de atajo `Ctrl+<n>` que activa la vista (`Ctrl+0` para Ajustes).
    pub(in crate::native) fn shortcut(self) -> &'static str {
        match self {
            View::Overview => "1",
            View::Topology => "2",
            View::Hood => "3",
            View::Machines => "4",
            View::Network => "5",
            View::Terminal => "6",
            View::Resources => "7",
            View::Audit => "8",
            View::Plugins => "9",
            View::Settings => "0",
        }
    }

    /// Descripción corta usada en el diálogo de atajos y el menú «Ver».
    pub(in crate::native) fn description(self) -> &'static str {
        match self {
            View::Overview => "Panel de alto nivel del laboratorio y accesos rápidos",
            View::Topology => "Lienzo lógico: nodos, puertos y cables",
            View::Hood => "Recursos reales dentro del netns",
            View::Machines => "Máquinas virtuales QEMU/KVM",
            View::Network => "Bridges, interfaces, VLAN y uplink",
            View::Resources => "ISOs e imágenes disponibles",
            View::Terminal => "Shell del lab, routers y consolas",
            View::Audit => "Registro de eventos del laboratorio",
            View::Plugins => "Plugins de integración y ejecuciones",
            View::Settings => "Apariencia, preflight, import/export y mantenimiento",
        }
    }

    /// Indica si la vista está disponible en el nivel de detalle indicado.
    pub(in crate::native) fn available_in(self, level: DetailLevel) -> bool {
        level == DetailLevel::Detailed
            || matches!(
                self,
                View::Overview | View::Machines | View::Network | View::Resources | View::Settings
            )
    }

    /// Lista ordenada de todas las vistas, usada para atajos y diálogos.
    pub(in crate::native) const ALL: [View; 10] = [
        View::Overview,
        View::Topology,
        View::Hood,
        View::Machines,
        View::Network,
        View::Terminal,
        View::Resources,
        View::Audit,
        View::Plugins,
        View::Settings,
    ];
}

/// Mensaje que un hilo de fondo envía al hilo de la interfaz al terminar una
/// petición HTTP.
///
/// Cada variante envuelve el `Result` de la operación: `Ok(dato)` cuando el
/// backend respondió bien y `Err(texto)` con un error legible en español.
/// Así el hilo de dibujo nunca espera la red, solo recibe el resultado ya
/// listo y actualiza el estado en `handle_msg`.
pub(in crate::native) enum Msg {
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

/// Aviso efímero que aparece abajo a la derecha durante unos segundos.
pub(in crate::native) struct Toast {
    /// Texto mostrado al usuario.
    pub(in crate::native) text: String,
    /// `true` si representa un error (color rojo); `false` si es informativo.
    pub(in crate::native) error: bool,
    /// Momento de creación, para caducar el aviso pasado un tiempo.
    pub(in crate::native) at: Instant,
}

/// Datos del formulario de creación/edición de una VM.
///
/// `Clone` permite duplicar el formulario, por ejemplo para abrir un diálogo
/// con valores por defecto o conservar una copia al editar.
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
}

impl VmForm {
    /// Crea un formulario vacío con valores razonables; la primera NIC se
    /// conecta al bridge indicado (`default_bridge`).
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
        }
    }
}

/// Datos del formulario de creación de nodos lógicos (equipo, router,
/// switch o Internet) con su backend (VM, netns, bridge o uplink).
#[derive(Clone)]
pub(in crate::native) struct NodeForm {
    pub(in crate::native) kind: String,
    pub(in crate::native) backend: String,
    pub(in crate::native) subtype: String,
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

/// Datos del formulario de configuración de un router netns (reenvío, NAT,
/// puerta de enlace y puertos).
#[derive(Clone)]
pub(in crate::native) struct RouterForm {
    pub(in crate::native) node_ref: String,
    pub(in crate::native) forwarding: bool,
    pub(in crate::native) nat: bool,
    pub(in crate::native) default_gateway: String,
    pub(in crate::native) wan_port: String,
    pub(in crate::native) ports: Vec<(String, String)>,
}

/// Datos del diálogo de uplink autorizado (NAT y L2 sobre una interfaz del
/// host).
#[derive(Clone)]
pub(in crate::native) struct UplinkForm {
    pub(in crate::native) nat: bool,
    pub(in crate::native) l2: bool,
    pub(in crate::native) host_if: String,
}

/// Operación destructiva o sensible que espera confirmación en un
/// [`ConfirmDialog`]. Distingue qué entidad se va a borrar/restaurar y guarda
/// los identificadores necesarios para ejecutarla tras aceptar.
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

/// Diálogo modal de confirmación construido a partir de una [`ConfirmAction`].
pub(in crate::native) struct ConfirmDialog {
    pub(in crate::native) title: String,
    pub(in crate::native) text: String,
    pub(in crate::native) action: ConfirmAction,
    /// Elección del usuario para conservar el disco qcow2 al borrar una VM.
    pub(in crate::native) keep_disk: bool,
    /// Si `true`, el diálogo muestra la casilla de conservar disco.
    pub(in crate::native) ask_keep_disk: bool,
}

/// Orden enviada al hilo de una terminal: datos de entrada o cierre.
pub(in crate::native) enum TermCmd {
    Data(String),
    Close,
}

/// Estado compartido de una terminal abierta.
///
/// La pantalla y la bandera `alive` están en `Arc<Mutex<...>>` /
/// `Arc<AtomicBool>` porque las comparte el hilo de la terminal con la UI.
pub(in crate::native) struct TerminalSession {
    pub(in crate::native) title: String,
    /// Emulador de pantalla protegido por mutex (acceso seguro desde dos hilos).
    pub(in crate::native) screen: Arc<Mutex<crate::native::term_emu::TermEmu>>,
    /// Canal para enviar entrada/cierre al hilo que atiende la terminal.
    pub(in crate::native) input: Sender<TermCmd>,
    /// Bandera atómica que el hilo de la terminal pone a `false` al cerrarse.
    pub(in crate::native) alive: Arc<AtomicBool>,
}

/// Estado completo de la aplicación nativa.
///
/// Se crea una sola vez al abrir la ventana y `eframe` llama a su método
/// `ui` en cada fotograma con `&mut self`. Los campos se agrupan por área:
/// conexión y polling, topología, vista «Bajo el capó», formularios y
/// diálogos, y sesiones de terminal/VNC.
pub(in crate::native) struct NativeApp {
    /// Cliente HTTP compartido para hablar con el backend.
    pub(in crate::native) client: ApiClient,
    /// Directorio de estado de este `--home`.
    pub(in crate::native) home: PathBuf,
    /// Extremo emisor del canal de mensajes desde los hilos de fondo.
    pub(in crate::native) tx: Sender<Msg>,
    /// Extremo receptor que la UI vacía en cada fotograma.
    pub(in crate::native) rx: Receiver<Msg>,
    pub(in crate::native) labs: Vec<LabSummary>,
    pub(in crate::native) current_lab: Option<String>,
    pub(in crate::native) lab_state: Option<LabState>,
    /// Vista activa (debe estar en `tabs` cuando el laboratorio está abierto).
    pub(in crate::native) view: View,
    /// Pestañas abiertas en el área de trabajo del laboratorio actual.
    pub(in crate::native) tabs: Vec<View>,
    /// Nivel de detalle global (alto nivel o detallado), conmutable en «Ver».
    pub(in crate::native) detail_level: DetailLevel,
    /// VM seleccionada para el panel lateral derecho de detalles.
    pub(in crate::native) selected_vm: Option<String>,
    /// Si está activo, el panel lateral derecho puede mostrarse.
    pub(in crate::native) show_details_panel: bool,
    /// Categoría activa dentro de la vista de ajustes.
    pub(in crate::native) settings_category: SettingsCategory,
    pub(in crate::native) selected_node: Option<String>,
    pub(in crate::native) selected_cable: Option<String>,
    pub(in crate::native) port_pick: Option<CableEndpoint>,
    pub(in crate::native) toasts: Vec<Toast>,
    pub(in crate::native) connection_error: Option<String>,
    /// Acento visual activo (se sincroniza con `settings.json`).
    pub(in crate::native) accent: Accent,
    /// `true` cuando hay que reaplicar el estilo de egui con el acento nuevo.
    pub(in crate::native) accent_dirty: bool,
    /// Si está activo, se muestra el diálogo de atajos de teclado.
    pub(in crate::native) show_shortcuts: bool,
    // Filtros de búsqueda locales de cada vista (no se persisten).
    pub(in crate::native) vm_filter: String,
    pub(in crate::native) iface_filter: String,
    pub(in crate::native) resource_filter: String,
    pub(in crate::native) audit_filter: String,
    pub(in crate::native) plugin_filter: String,
    pub(in crate::native) job_filter: String,
    // Banderas para no lanzar dos peticiones idénticas en paralelo.
    pub(in crate::native) labs_inflight: bool,
    pub(in crate::native) state_inflight: bool,
    pub(in crate::native) jobs_inflight: bool,
    // Marcas de tiempo del último sondeo de cada recurso.
    pub(in crate::native) last_labs_poll: Instant,
    pub(in crate::native) last_state_poll: Instant,
    pub(in crate::native) last_jobs_poll: Instant,
    pub(in crate::native) last_plugins_poll: Instant,
    // topología
    pub(in crate::native) topo_zoom: f32,
    pub(in crate::native) topo_pan: egui::Vec2,
    pub(in crate::native) drag_node: Option<(String, egui::Vec2)>,
    /// Última posición de mundo válida del nodo arrastrado (sobrevive a la
    /// liberación del botón, cuando el estado se vuelve a clonar del servidor).
    pub(in crate::native) drag_pos: Option<egui::Pos2>,
    pub(in crate::native) drag_moved: bool,
    // vista «Bajo el capó»
    pub(in crate::native) hood_positions: HashMap<String, Position>,
    pub(in crate::native) hood_zoom: f32,
    pub(in crate::native) hood_pan: egui::Vec2,
    pub(in crate::native) hood_drag: Option<(String, egui::Vec2)>,
    /// Última posición de mundo válida del nodo del hood arrastrado.
    pub(in crate::native) hood_drag_pos: Option<egui::Pos2>,
    pub(in crate::native) hood_drag_moved: bool,
    pub(in crate::native) hood_selected: Option<(String, String)>,
    // vistas / ajustes
    pub(in crate::native) settings: Option<SettingsResponse>,
    pub(in crate::native) isos: Option<crate::settings::IsoListing>,
    pub(in crate::native) preflight: Option<PreflightResponse>,
    pub(in crate::native) topo_snaps: Vec<crate::manager::TopologySnapshotSummary>,
    pub(in crate::native) plugins: Option<PluginsResponse>,
    pub(in crate::native) jobs: Vec<crate::plugins::PluginJob>,
    pub(in crate::native) plugin_targets: HashMap<String, (String, String)>,
    pub(in crate::native) iso_dir_edit: String,
    pub(in crate::native) iso_upload_path: String,
    pub(in crate::native) iso_upload_overwrite: bool,
    pub(in crate::native) disk_upload_paths: HashMap<String, String>,
    pub(in crate::native) disk_download_paths: HashMap<String, String>,
    pub(in crate::native) export_path: String,
    pub(in crate::native) import_path: String,
    pub(in crate::native) import_name: String,
    pub(in crate::native) topo_snap_name: String,
    pub(in crate::native) host_confirm: bool,
    pub(in crate::native) vm_attach_bridge: HashMap<String, String>,
    pub(in crate::native) master_edit: HashMap<String, String>,
    // terminal y VNC
    pub(in crate::native) vnc: Option<crate::native::vnc::VncSession>,
    pub(in crate::native) terminal: Option<TerminalSession>,
    // diálogos
    pub(in crate::native) show_new_lab: bool,
    pub(in crate::native) new_lab_name: String,
    pub(in crate::native) show_vm_form: bool,
    pub(in crate::native) vm_form: VmForm,
    pub(in crate::native) vm_form_error: Option<String>,
    pub(in crate::native) show_node_form: bool,
    pub(in crate::native) node_form: NodeForm,
    pub(in crate::native) node_form_error: Option<String>,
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
    pub(in crate::native) confirm: Option<ConfirmDialog>,
    #[cfg(test)]
    pub(in crate::native) last_canvas_rect: Option<eframe::egui::Rect>,
}

impl NativeApp {
    /// Construye la app al crear la ventana: instala el estilo visual y lanza
    /// la primera carga de laboratorios.
    pub(in crate::native) fn new(
        cc: &eframe::CreationContext<'_>,
        client: ApiClient,
        home: PathBuf,
    ) -> Self {
        super::ui::install_style(&cc.egui_ctx);
        let mut app = Self::from_client(client, home);
        app.refresh_labs();
        // Carga el acento persistido en `settings.json` al arrancar.
        app.refresh_settings();
        app
    }

    /// Construye la aplicación sin lanzar peticiones iniciales (útil en tests).
    pub(in crate::native) fn from_client(client: ApiClient, home: PathBuf) -> Self {
        // `channel` crea un par emisor/receptor no bloqueante; se clona `tx`
        // en cada hilo de fondo para poder enviar mensajes a la UI.
        let (tx, rx) = channel();
        Self {
            client,
            home,
            tx,
            rx,
            labs: Vec::new(),
            current_lab: None,
            lab_state: None,
            view: View::Overview,
            tabs: Vec::new(),
            detail_level: DetailLevel::HighLevel,
            selected_vm: None,
            show_details_panel: true,
            settings_category: SettingsCategory::Appearance,
            selected_node: None,
            selected_cable: None,
            port_pick: None,
            toasts: Vec::new(),
            connection_error: None,
            accent: Accent::Neutral,
            accent_dirty: false,
            show_shortcuts: false,
            vm_filter: String::new(),
            iface_filter: String::new(),
            resource_filter: String::new(),
            audit_filter: String::new(),
            plugin_filter: String::new(),
            job_filter: String::new(),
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
            drag_pos: None,
            drag_moved: false,
            hood_positions: HashMap::new(),
            hood_zoom: 1.0,
            hood_pan: egui::Vec2::ZERO,
            hood_drag: None,
            hood_drag_pos: None,
            hood_drag_moved: false,
            hood_selected: None,
            settings: None,
            isos: None,
            preflight: None,
            topo_snaps: Vec::new(),
            plugins: None,
            jobs: Vec::new(),
            plugin_targets: HashMap::new(),
            iso_dir_edit: String::new(),
            iso_upload_path: String::new(),
            iso_upload_overwrite: false,
            disk_upload_paths: HashMap::new(),
            disk_download_paths: HashMap::new(),
            export_path: String::new(),
            import_path: String::new(),
            import_name: String::new(),
            topo_snap_name: String::new(),
            host_confirm: false,
            vm_attach_bridge: HashMap::new(),
            master_edit: HashMap::new(),
            vnc: None,
            terminal: None,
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
            #[cfg(test)]
            last_canvas_rect: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> NativeApp {
        let client = ApiClient::new_lazy(
            "http://127.0.0.1:1",
            PathBuf::from("/tmp/opencode/netlab-test-token-inexistente"),
        );
        NativeApp::from_client(client, PathBuf::from("/tmp/opencode/netlab-test-home"))
    }

    #[test]
    fn vistas_disponibles_segun_nivel_de_detalle() {
        for view in View::ALL {
            assert!(view.available_in(DetailLevel::Detailed));
        }
        assert!(View::Overview.available_in(DetailLevel::HighLevel));
        assert!(View::Machines.available_in(DetailLevel::HighLevel));
        assert!(!View::Topology.available_in(DetailLevel::HighLevel));
        assert!(!View::Hood.available_in(DetailLevel::HighLevel));
        assert!(!View::Terminal.available_in(DetailLevel::HighLevel));
    }

    #[test]
    fn atajos_de_vista_son_unicos_y_completos() {
        let shortcuts: Vec<&str> = View::ALL.iter().map(|v| v.shortcut()).collect();
        for n in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"] {
            assert_eq!(shortcuts.iter().filter(|s| **s == n).count(), 1);
        }
    }

    #[test]
    fn al_arrancar_el_area_de_trabajo_esta_vacia() {
        let app = test_app();
        assert!(app.current_lab.is_none());
        assert!(app.tabs.is_empty());
        assert!(app.lab_state.is_none());
        assert_eq!(app.view, View::Overview);
        assert_eq!(app.detail_level, DetailLevel::HighLevel);
        assert!(app.show_details_panel);
    }

    #[test]
    fn pestanas_se_abren_cierran_y_respetan_el_nivel() {
        let mut app = test_app();
        app.tabs.push(View::Overview);
        app.view = View::Overview;
        app.open_tab(View::Topology);
        assert!(app.detail_level == DetailLevel::Detailed);
        assert_eq!(app.tabs, vec![View::Overview, View::Topology]);
        assert_eq!(app.view, View::Topology);

        app.open_tab(View::Machines);
        app.open_tab(View::Topology);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.view, View::Topology);

        app.close_tab(View::Topology);
        assert_eq!(app.view, View::Machines);
        assert!(!app.tabs.contains(&View::Topology));

        app.set_detail_level(DetailLevel::HighLevel);
        assert!(app
            .tabs
            .iter()
            .all(|v| v.available_in(DetailLevel::HighLevel)));
        assert!(app.tabs.contains(&View::Overview));
    }

    #[test]
    fn categorias_de_ajustes_no_se_repiten() {
        let labels: Vec<&str> = SettingsCategory::ALL.iter().map(|c| c.label()).collect();
        for (i, label) in labels.iter().enumerate() {
            assert!(!label.is_empty());
            assert_eq!(labels.iter().skip(i + 1).filter(|l| *l == label).count(), 0);
        }
    }
}

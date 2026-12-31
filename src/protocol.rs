//! Tipos compartidos entre backend, supervisor y UI.
//!
//! Las peticiones backend → supervisor viajan como JSON por línea sobre un
//! socket Unix (`Request`), y las respuestas son siempre `RpcResponse`. Los
//! tipos `LabState`, `VmInfo`, etc. son el contrato que consume el frontend.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Peticiones que el backend envía al supervisor de un laboratorio.
/// Cada laboratorio vive en su propio user+net namespace, así que todo lo
/// que se ejecute aquí solo puede ver las interfaces creadas por el lab.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Ping,
    State,
    Shutdown,
    AddBridge {
        name: String,
    },
    DelBridge {
        name: String,
    },
    AddVeth {
        name: String,
        peer: String,
    },
    AddVlan {
        parent: String,
        id: u16,
        name: Option<String>,
    },
    DelLink {
        name: String,
    },
    AddVm {
        spec: VmSpec,
        /// `true` solo al restaurar un laboratorio guardado: conserva el
        /// `disk.qcow2` existente en lugar de recrearlo o rechazar el alta.
        #[serde(default)]
        reuse_disk: bool,
    },
    StartVm {
        name: String,
    },
    StopVm {
        name: String,
        force: bool,
    },
    DelVm {
        name: String,
        keep_disk: bool,
    },
    AttachVm {
        name: String,
        bridge: String,
        #[serde(default)]
        nic: usize,
    },
    SetVmIso {
        name: String,
        iso: Option<String>,
    },
    /// Reemplaza las carpetas del host compartidas con la VM (virtio-9p).
    /// Si la VM está encendida se aplica al reiniciarla.
    SetVmSharedFolders {
        name: String,
        folders: Vec<SharedFolder>,
    },
    /// Actualiza RAM, vCPUs o disco de una VM detenida. El disco solo puede
    /// crecer (`qemu-img resize`); los campos omitidos conservan su valor.
    SetVmConfig {
        name: String,
        config: VmConfigUpdate,
    },
    /* ---------- instantáneas (snapshots) de VM ---------- */
    SnapshotVm {
        name: String,
        snapshot: String,
    },
    RestoreVm {
        name: String,
        snapshot: String,
    },
    DelSnapshot {
        name: String,
        snapshot: String,
    },
    ListSnapshots {
        name: String,
    },
    /// Crea un nodo lógico (y su primitiva de backend).
    CreateNode {
        spec: NodeCreateRequest,
    },
    /// Borra un nodo lógico, sus cables y su primitiva.
    DeleteNode {
        id: String,
    },
    /// Actualiza la apariencia visual (color e icono) de un nodo lógico.
    SetNodeAppearance {
        node: String,
        color: String,
        icon: String,
    },
    /// Cambia el nombre visible de un nodo lógico sin tocar su primitiva.
    RenameNode {
        node: String,
        name: String,
    },
    /// Conecta dos puertos lógicos creando el cable (tap/veth/bridge auxiliar).
    ConnectCable {
        a: CableEndpoint,
        b: CableEndpoint,
    },
    /// Desconecta y elimina un cable y sus primitivas asociadas.
    DisconnectCable {
        id: String,
    },
    /// Guarda posiciones de una vista (`logical` o `hood`) en el servidor.
    SetPositions {
        view: String,
        positions: HashMap<String, Position>,
    },
    /// Reemplaza el plano físico 2D (escala, paredes, rutas y costos) del
    /// laboratorio realista. Con `force: false` rechaza errores de validación
    /// de los cables; con `force: true` admite el plano con advertencias.
    SetRealisticPlan {
        plan: RealisticPlan,
        #[serde(default)]
        force: bool,
    },
    /// Asigna o limpia el conector físico de un puerto lógico.
    SetPortConnector {
        node: String,
        port: String,
        connector: Option<ConnectorKind>,
    },
    /// Configura un router netns (IPs de puertos, forwarding, NAT y gateway).
    ConfigureRouter {
        name: String,
        config: RouterConfig,
        ports: Vec<RouterPortConfig>,
    },
    /// Esclaviza una interfaz a un bridge o la libera (`master: null`).
    SetMaster {
        iface: String,
        master: Option<String>,
    },
    /// Añade un puerto/NIC lógica a un nodo (switch, router netns o VM detenida).
    AddNodePort {
        node: String,
    },
    /// Quita un puerto/NIC lógica liberada (sin cables).
    DelNodePort {
        node: String,
        port: String,
    },
    /// Registra los datos del uplink autorizado para el nodo Internet.
    SetUplinkInfo {
        info: UplinkInfo,
    },
    /// Desactiva el uplink: retira la configuración dinámica aplicada al
    /// router/bridge/VM y deja el cable lógico listo para reautorizarse.
    ClearUplink,
    /// Restaura la topología lógica completa (nodos, cables, posiciones y
    /// uplink) tras recrear VMs y bridges; si viene vacía, sintetiza los
    /// nodos y cables a partir de la topología L2 existente.
    RestoreLogical {
        logical: LogicalConfig,
    },
    /// Exportación: topología lógica del laboratorio.
    Config,
    /// Registra un evento externo (p. ej. uplink) en la auditoría del lab.
    Record {
        action: String,
        ok: bool,
        detail: String,
    },
}

/// Definición de un enlace veth dentro del netns del laboratorio.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VethSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub peer: String,
}

/// VLAN 802.1Q creada sobre una interfaz padre del laboratorio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlanSpec {
    pub parent: String,
    pub id: u16,
    #[serde(default)]
    pub name: Option<String>,
}

/// Topología lógica exportable de un laboratorio.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LabConfig {
    #[serde(default)]
    pub bridges: Vec<String>,
    #[serde(default)]
    pub veths: Vec<VethSpec>,
    #[serde(default)]
    pub vlans: Vec<VlanSpec>,
    #[serde(default)]
    pub vms: Vec<VmSpec>,
    #[serde(default)]
    pub logical: LogicalConfig,
}

/// NIC adicional (o principal) de una VM: bridge del laboratorio y MAC opcional.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NicSpec {
    pub bridge: String,
    #[serde(default)]
    pub mac: Option<String>,
}

/// Datos para generar el seed ISO de cloud-init (NoCloud).
///
/// `profile` selecciona el formato del `user-data`: `None` (cloud-init
/// genérico de Debian/Ubuntu) o `Some("alpine-tiny")` para Alpine Tiny Cloud
/// sin red (contraseñas de `root` y `alpine`, `ssh_pwauth`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CloudInit {
    #[serde(default = "default_ci_user")]
    pub user: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub ssh_key: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
}

/// Usuario por defecto creado por cloud-init.
pub fn default_ci_user() -> String {
    "root".to_string()
}

/// Carpeta del host compartida con una VM mediante virtio-9p.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFolder {
    /// Nombre corto único en la VM (define la etiqueta `netlab_<name>`).
    pub name: String,
    /// Ruta absoluta de la carpeta en el host.
    pub path: String,
    /// `true` (por defecto) para montar la carpeta en solo lectura.
    #[serde(default = "default_shared_read_only")]
    pub read_only: bool,
}

fn default_shared_read_only() -> bool {
    true
}

/// Etiqueta de montaje 9p (`mount_tag`) de una carpeta compartida.
pub fn shared_mount_tag(name: &str) -> String {
    format!("netlab_{name}")
}

/// Especificación de alta de una VM (la usan la API, los labs y el import).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_memory")]
    pub memory_mb: u32,
    #[serde(default = "default_cpus")]
    pub cpus: u32,
    #[serde(default = "default_disk")]
    pub disk_gb: u32,
    #[serde(default)]
    pub iso: Option<String>,
    /// Compatibilidad: bridge de la primera NIC.
    #[serde(default)]
    pub bridge: String,
    /// Compatibilidad: MAC de la primera NIC.
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub nics: Vec<NicSpec>,
    #[serde(default)]
    pub cloud_init: Option<CloudInit>,
    /// Imagen qcow2 base aportada por el usuario (p. ej. Alpine Cloud `tiny`):
    /// se copia como disco de la VM y el archivo original no se modifica.
    #[serde(default)]
    pub disk_image: Option<String>,
    /// `true` para arrancar sin NICs (`-nic none`, VM totalmente aislada).
    #[serde(default)]
    pub offline: bool,
    /// Rol lógico de la VM: `equipment`, `router_vm` o `switch_vm`.
    #[serde(default)]
    pub role: String,
    /// Subtipo visible en la UI (pc, server, cloud, vm, ...).
    #[serde(default)]
    pub subtype: String,
    /// Carpetas del host expuestas a la VM con virtio-9p.
    #[serde(default)]
    pub shared_folders: Vec<SharedFolder>,
}

fn default_memory() -> u32 {
    512
}
fn default_cpus() -> u32 {
    1
}
fn default_disk() -> u32 {
    8
}

/// Cambios parciales de configuración de una VM existente (`memory_mb`,
/// `cpus`, `disk_gb`). Los campos omitidos conservan su valor actual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct VmConfigUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_gb: Option<u32>,
}

/// Tipo de nodo en la vista lógica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    #[default]
    Equipment,
    Router,
    Switch,
    Internet,
}

/// Implementación real de un nodo lógico.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeBackend {
    #[default]
    Vm,
    Netns,
    Bridge,
    Uplink,
}

/// Medio físico o lógico de un cable para el laboratorio realista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CableMedium {
    UtpCat5e,
    #[default]
    UtpCat6,
    UtpCat6a,
    FiberMultimode,
    FiberSinglemode,
    DacTwinax,
    SerialConsole,
}

impl CableMedium {
    /// Medios en el orden del catálogo comparativo.
    pub const ALL: [CableMedium; 7] = [
        CableMedium::UtpCat5e,
        CableMedium::UtpCat6,
        CableMedium::UtpCat6a,
        CableMedium::FiberMultimode,
        CableMedium::FiberSinglemode,
        CableMedium::DacTwinax,
        CableMedium::SerialConsole,
    ];
}

/// Conector o transceptor requerido por un medio de cable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    Rj45,
    Sfp,
    SfpPlus,
    Serial,
}

impl ConnectorKind {
    /// Conectores disponibles para declarar en un puerto físico.
    pub const ALL: [ConnectorKind; 4] = [
        ConnectorKind::Rj45,
        ConnectorKind::Sfp,
        ConnectorKind::SfpPlus,
        ConnectorKind::Serial,
    ];

    /// Etiqueta legible en español.
    pub fn label(self) -> &'static str {
        match self {
            ConnectorKind::Rj45 => "RJ45",
            ConnectorKind::Sfp => "SFP",
            ConnectorKind::SfpPlus => "SFP+",
            ConnectorKind::Serial => "Serial/consola",
        }
    }
}

/// Resistencia a interferencias electromagnéticas (EMI) de un medio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EmiResistance {
    Low,
    #[default]
    Medium,
    High,
}

impl EmiResistance {
    /// Etiqueta legible en español.
    pub fn label(self) -> &'static str {
        match self {
            EmiResistance::Low => "Baja",
            EmiResistance::Medium => "Media",
            EmiResistance::High => "Alta",
        }
    }
}

/// Coordenada libre de un nodo en el lienzo SVG.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct Position {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

/// Puerto lógico de un nodo (NIC de VM, puerto de bridge o interfaz de netns).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LogicalPort {
    pub id: String,
    pub name: String,
    /// Índice de NIC cuando el backend es una VM.
    #[serde(default)]
    pub nic: Option<usize>,
    /// Interfaz real asociada (tap, veth o interfaz dentro del netns).
    #[serde(default)]
    pub ifname: Option<String>,
    /// Dirección IPv4 en notación CIDR (routers netns).
    #[serde(default)]
    pub ipv4: Option<String>,
    /// El puerto obtiene su IPv4 por DHCP (cliente lanzado por el supervisor).
    #[serde(default)]
    pub dhcp: bool,
    /// MAC de la interfaz del puerto tal como la ve el host o el netns.
    #[serde(default)]
    pub mac: Option<String>,
    /// Direcciones IP observadas en la interfaz (CIDR, IPv4/IPv6).
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Conector físico declarado para el puerto (solo laboratorio realista).
    /// `None` significa «sin declarar» y no dispara alertas de compatibilidad.
    #[serde(default)]
    pub connector: Option<ConnectorKind>,
}

/// Configuración básica de un router netns.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RouterConfig {
    #[serde(default)]
    pub forwarding: bool,
    #[serde(default)]
    pub nat: bool,
    #[serde(default)]
    pub default_gateway: Option<String>,
    /// Puerto por el que sale hacia Internet (para MASQUERADE).
    #[serde(default)]
    pub wan_port: Option<String>,
}

/// Actualización de configuración de un router netns.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RouterPortConfig {
    pub id: String,
    #[serde(default)]
    pub ipv4: Option<String>,
}

/// Nodo de la vista lógica.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogicalNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: NodeKind,
    #[serde(default)]
    pub backend: NodeBackend,
    #[serde(default)]
    pub subtype: String,
    /// Color de acento personalizado en formato `#RRGGBB` (vacío = por tipo).
    #[serde(default)]
    pub color: String,
    /// Icono personalizado del catálogo (vacío = por tipo).
    #[serde(default)]
    pub icon: String,
    /// Nombre de la primitiva: VM, bridge, router netns o `internet`.
    #[serde(default)]
    pub ref_name: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub ports: Vec<LogicalPort>,
    #[serde(default)]
    pub router: Option<RouterConfig>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
}

/// Extremo lógico de un cable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CableEndpoint {
    pub node: String,
    pub port: String,
}

/// Cable lógico y primitivas que lo materializan.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LogicalCable {
    pub id: String,
    pub a: CableEndpoint,
    pub b: CableEndpoint,
    /// `vm_bridge`, `vm_vm`, `vm_router`, `bridge_bridge`, `bridge_router`,
    /// `router_router`, `uplink_bridge`, `uplink_router` o `uplink_vm`.
    pub kind: String,
    #[serde(default)]
    pub aux_bridge: Option<String>,
    #[serde(default)]
    pub if_a: Option<String>,
    #[serde(default)]
    pub if_b: Option<String>,
}

/// Modo de salida del uplink autorizado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UplinkMode {
    /// Veth host↔laboratorio con subred propia y NAT opcional hacia el host.
    #[default]
    Nat,
    /// Macvlan sobre una interfaz física del host: L2 directo con esa red.
    Bridge,
}

/// Prefijo IPv4 por defecto de la subred de un uplink en modo NAT.
pub const fn default_uplink_prefix() -> u8 {
    24
}

/// Datos del uplink L2 autorizado (se muestran en el inspector de Internet).
///
/// En modo [`UplinkMode::Bridge`] `host_ip`, `lab_ip` y `subnet` pueden estar
/// vacíos: la dirección la proporciona la red física o el DHCP externo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UplinkInfo {
    /// Interfaz del host: veth del lado host (NAT) o interfaz física (puente).
    pub host_if: String,
    #[serde(default)]
    pub host_ip: String,
    #[serde(default)]
    pub lab_ip: String,
    #[serde(default)]
    pub subnet: String,
    #[serde(default)]
    pub nat: bool,
    #[serde(default)]
    pub mode: UplinkMode,
    #[serde(default = "default_uplink_prefix")]
    pub prefix: u8,
    /// NetLab levanta un servidor DHCP (dnsmasq) en el extremo host del uplink.
    #[serde(default)]
    pub dhcp_server: bool,
    /// El router netns conectado al nodo Internet pide su IP por DHCP.
    #[serde(default)]
    pub dhcp_client: bool,
}

impl Default for UplinkInfo {
    fn default() -> Self {
        Self {
            host_if: String::new(),
            host_ip: String::new(),
            lab_ip: String::new(),
            subnet: String::new(),
            nat: false,
            mode: UplinkMode::Nat,
            prefix: default_uplink_prefix(),
            dhcp_server: false,
            dhcp_client: false,
        }
    }
}

/// Cuerpo de `POST /api/labs/{id}/uplink`.
///
/// Los campos opcionales mantienen compatibilidad con el contrato histórico
/// (`nat`/`l2`); la UI actual envía siempre `mode`, `prefix` y los indicadores
/// de DHCP.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UplinkRequest {
    #[serde(default)]
    pub mode: Option<UplinkMode>,
    #[serde(default)]
    pub nat: Option<bool>,
    #[serde(default)]
    pub l2: Option<bool>,
    #[serde(default)]
    pub host_if: Option<String>,
    #[serde(default)]
    pub prefix: Option<u8>,
    #[serde(default)]
    pub dhcp_server: bool,
    #[serde(default)]
    pub dhcp_client: bool,
}

/// Punto del plano físico en metros (origen en la esquina superior izquierda).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct PlanPoint {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

/// Tipo de elemento constructivo del plano 2D.
///
/// Las paredes y tabiques bloquean el paso del cable; puertas y bandejas son
/// pasos permitidos (se dibujan con estilo propio y no generan alerta).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlanWallKind {
    #[default]
    Wall,
    Partition,
    Door,
    CableTray,
    PowerLine,
}

impl PlanWallKind {
    pub const ALL: [PlanWallKind; 5] = [
        PlanWallKind::Wall,
        PlanWallKind::Partition,
        PlanWallKind::Door,
        PlanWallKind::CableTray,
        PlanWallKind::PowerLine,
    ];

    /// Etiqueta legible en español.
    pub fn label(self) -> &'static str {
        match self {
            PlanWallKind::Wall => "Pared",
            PlanWallKind::Partition => "Tabique",
            PlanWallKind::Door => "Puerta (paso)",
            PlanWallKind::CableTray => "Bandeja de cables",
            PlanWallKind::PowerLine => "Línea eléctrica (potencia)",
        }
    }

    /// `true` si el elemento impide el paso del cable (pared o tabique).
    pub fn blocks_cables(self) -> bool {
        matches!(self, PlanWallKind::Wall | PlanWallKind::Partition)
    }
}

/// Segmento constructivo del plano (pared, tabique, puerta, bandeja o
/// línea eléctrica).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanWall {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub a: PlanPoint,
    #[serde(default)]
    pub b: PlanPoint,
    #[serde(default)]
    pub kind: PlanWallKind,
    /// Capacidad máxima de cables de una bandeja (`0` = sin límite).
    #[serde(default)]
    pub capacity: u32,
    /// Grosor constructivo de la pared/tabique en metros.
    #[serde(default = "default_wall_thickness")]
    pub thickness_m: f64,
    /// Altura de la pared/tabique en metros.
    #[serde(default = "default_wall_height")]
    pub height_m: f64,
}

fn default_wall_thickness() -> f64 {
    0.15
}

fn default_wall_height() -> f64 {
    2.7
}

impl Default for PlanWall {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            a: PlanPoint::default(),
            b: PlanPoint::default(),
            kind: PlanWallKind::default(),
            capacity: 0,
            thickness_m: default_wall_thickness(),
            height_m: default_wall_height(),
        }
    }
}

/// Zona circular del plano con una fuente de interferencias electromagnéticas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InterferenceZone {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub center: PlanPoint,
    #[serde(default)]
    pub radius_m: f64,
}

/// Ficha personalizada de un cable concreto, alternativa al catálogo fijo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomCableSpec {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub max_speed_mbps: u64,
    #[serde(default)]
    pub max_distance_m: f64,
    #[serde(default)]
    pub emi_resistance: EmiResistance,
    #[serde(default)]
    pub connectors: Vec<ConnectorKind>,
    #[serde(default)]
    pub cost_per_meter_eur: f64,
    #[serde(default)]
    pub connector_cost_eur: f64,
    #[serde(default)]
    pub diameter_mm: f64,
    #[serde(default)]
    pub bend_radius_mm: f64,
    #[serde(default)]
    pub weight_kg_per_m: f64,
    /// Velocidad impuesta en el netns en kbit/s (`0` la deriva de `max_speed_mbps`).
    #[serde(default)]
    pub bandwidth_kbit: u64,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default)]
    pub loss_percent: f64,
    #[serde(default)]
    pub min_connector_speed_mbps: u64,
}

impl Default for CustomCableSpec {
    fn default() -> Self {
        Self {
            label: "Cable personalizado".into(),
            max_speed_mbps: 1_000,
            max_distance_m: 100.0,
            emi_resistance: EmiResistance::Medium,
            connectors: vec![ConnectorKind::Rj45],
            cost_per_meter_eur: 0.5,
            connector_cost_eur: 2.0,
            diameter_mm: 6.0,
            bend_radius_mm: 40.0,
            weight_kg_per_m: 0.05,
            bandwidth_kbit: 1_000_000,
            delay_ms: 0.5,
            loss_percent: 0.0,
            min_connector_speed_mbps: 1_000,
        }
    }
}

/// Dimensiones físicas de un equipo en el plano (metros).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EquipmentSize {
    #[serde(default = "default_equipment_width")]
    pub width_m: f64,
    #[serde(default = "default_equipment_depth")]
    pub depth_m: f64,
    #[serde(default = "default_equipment_height")]
    pub height_m: f64,
}

fn default_equipment_width() -> f64 {
    0.44
}
fn default_equipment_depth() -> f64 {
    0.30
}
fn default_equipment_height() -> f64 {
    0.09
}

impl Default for EquipmentSize {
    fn default() -> Self {
        Self {
            width_m: default_equipment_width(),
            depth_m: default_equipment_depth(),
            height_m: default_equipment_height(),
        }
    }
}

/// Instalación física de un cable lógico en el plano realista.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CableInstall {
    #[serde(default)]
    pub medium: CableMedium,
    /// Puntos intermedios de la ruta (en metros) entre ambos equipos.
    #[serde(default)]
    pub waypoints: Vec<PlanPoint>,
    /// Holgura vertical o de rack añadida a la longitud calculada.
    #[serde(default)]
    pub slack_m: f64,
    /// Ficha personalizada opcional; si existe sustituye al catálogo fijo.
    #[serde(default)]
    pub custom: Option<CustomCableSpec>,
}

/// Plano físico 2D y costos del laboratorio realista.
///
/// Las posiciones de equipos, cables y costos se indexan por los ids de nodo
/// y cable de [`LogicalConfig`]. Todos los campos tienen valores por defecto
/// para conservar laboratorios y exportaciones anteriores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealisticPlan {
    /// Metros reales representados por cada celda de la cuadrícula.
    #[serde(default = "default_plan_scale")]
    pub scale_m_per_cell: f64,
    #[serde(default = "default_room_width")]
    pub room_width_m: f64,
    #[serde(default = "default_room_height")]
    pub room_height_m: f64,
    #[serde(default)]
    pub walls: Vec<PlanWall>,
    #[serde(default)]
    pub interference: Vec<InterferenceZone>,
    /// Posición del equipo en metros (clave = id de nodo lógico).
    #[serde(default)]
    pub equipment: HashMap<String, PlanPoint>,
    /// Medio, ruta y holgura de cada cable (clave = id de cable lógico).
    #[serde(default)]
    pub cables: HashMap<String, CableInstall>,
    /// Costo unitario editable de cada equipo en euros (clave = id de nodo).
    #[serde(default)]
    pub equipment_costs: HashMap<String, f64>,
    /// Horas de mano de obra presupuestadas.
    #[serde(default)]
    pub labor_hours: f64,
    /// Precio de la hora de mano de obra en euros.
    #[serde(default)]
    pub labor_rate_eur: f64,
    /// Descuento comercial aplicado a la suma de materiales (0–100 %).
    #[serde(default)]
    pub discount_percent: f64,
    /// Impuesto añadido sobre la base imponible (0–100 %).
    #[serde(default)]
    pub tax_percent: f64,
    /// Desperdicio o merma de cable previsto al presupuestar (0–100 %).
    #[serde(default)]
    pub cable_waste_percent: f64,
    /// Margen comercial aplicado sobre los materiales (0–100 %).
    #[serde(default)]
    pub margin_percent: f64,
    /// Huella y altura personalizadas por equipo (clave = id de nodo).
    #[serde(default)]
    pub equipment_sizes: HashMap<String, EquipmentSize>,
}

fn default_plan_scale() -> f64 {
    1.0
}

fn default_room_width() -> f64 {
    20.0
}

fn default_room_height() -> f64 {
    12.0
}

impl Default for RealisticPlan {
    fn default() -> Self {
        Self {
            scale_m_per_cell: default_plan_scale(),
            room_width_m: default_room_width(),
            room_height_m: default_room_height(),
            walls: Vec::new(),
            interference: Vec::new(),
            equipment: HashMap::new(),
            cables: HashMap::new(),
            equipment_costs: HashMap::new(),
            labor_hours: 0.0,
            labor_rate_eur: 0.0,
            discount_percent: 0.0,
            tax_percent: 0.0,
            cable_waste_percent: 0.0,
            margin_percent: 0.0,
            equipment_sizes: HashMap::new(),
        }
    }
}

/// Topología lógica persistida: nodos, cables, posiciones, uplink y plano
/// físico del laboratorio realista.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LogicalConfig {
    #[serde(default)]
    pub nodes: Vec<LogicalNode>,
    #[serde(default)]
    pub cables: Vec<LogicalCable>,
    #[serde(default)]
    pub hood_positions: HashMap<String, Position>,
    #[serde(default)]
    pub uplink: Option<UplinkInfo>,
    #[serde(default)]
    pub realistic: RealisticPlan,
}

/// Petición de alta de un nodo lógico.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NodeCreateRequest {
    pub name: String,
    #[serde(default)]
    pub kind: NodeKind,
    #[serde(default)]
    pub backend: NodeBackend,
    #[serde(default)]
    pub subtype: String,
    /// Color de acento personalizado (`#RRGGBB`); vacío usa el del tipo.
    #[serde(default)]
    pub color: String,
    /// Icono personalizado del catálogo; vacío usa el del tipo.
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub ports: u32,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    /// Parámetros de VM cuando el backend es `vm`.
    #[serde(default)]
    pub vm: Option<VmSpec>,
}

/// Respuesta del supervisor a una [`Request`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub ok: bool,
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

impl RpcResponse {
    /// Respuesta correcta con datos opcionales.
    pub fn ok(data: Option<Value>) -> Self {
        Self {
            ok: true,
            data,
            error: None,
        }
    }
    /// Respuesta de error con el mensaje para la UI.
    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

/// Estado de una interfaz de red visible dentro del netns del laboratorio.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Iface {
    pub name: String,
    pub kind: String,
    pub state: String,
    pub mac: String,
    pub mtu: u32,
    pub addresses: Vec<String>,
    pub master: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    /// `true` para bridges/interfaces auxiliares creados por cables lógicos.
    #[serde(default)]
    pub internal: bool,
}

/// Bridge del laboratorio y puertos actualmente enslazados.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeInfo {
    pub name: String,
    pub state: String,
    pub ports: Vec<String>,
    #[serde(default)]
    pub internal: bool,
}

/// NIC de una VM tal como la ve el netns (índice, bridge, tap y MAC).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NicInfo {
    pub index: usize,
    pub bridge: String,
    pub tap: String,
    pub mac: String,
}

/// Estado de una VM para la UI y los plugins.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmInfo {
    pub name: String,
    pub state: String,
    pub bridge: String,
    pub tap: String,
    pub mac: String,
    pub memory_mb: u32,
    pub cpus: u32,
    pub disk_gb: u32,
    pub disk: String,
    pub iso: Option<String>,
    pub serial_log: String,
    pub pid: Option<u32>,
    pub error: Option<String>,
    #[serde(default)]
    pub nics: Vec<NicInfo>,
    #[serde(default)]
    pub cloud_init: bool,
    /// Perfil de cloud-init activo (`alpine-tiny` o `None` para el genérico).
    #[serde(default)]
    pub cloud_init_profile: Option<String>,
    /// Imagen qcow2 base con la que se creó el disco, si la hubo.
    #[serde(default)]
    pub disk_image: Option<String>,
    /// `true` si la VM se arranca sin NICs (`-nic none`).
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub vnc: bool,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub subtype: String,
    /// Carpetas del host compartidas con la VM (se aplican al arrancarla).
    #[serde(default)]
    pub shared_folders: Vec<SharedFolder>,
}

/// Evento de auditoría del laboratorio (acciones RPC y plugins).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub ts: u64,
    pub action: String,
    pub ok: bool,
    pub detail: String,
}

/// Tipo de laboratorio: define la terminología y las herramientas de la UI.
///
/// Es opcional al deserializar para que los laboratorios y exportaciones
/// antiguos se abran como [`LabType::HighLevel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LabType {
    /// Equipos comerciales (router, switch, PC, servidor) y enlaces simples.
    #[default]
    HighLevel,
    /// Primitivas de red Linux: VMs QEMU, bridges, veth, taps, VLAN y netns.
    LowLevel,
    /// Plano físico 2D, catálogo de cables y costos del laboratorio realista.
    Realistic,
}

impl LabType {
    /// Los tres tipos en el orden de presentación.
    pub const ALL: [LabType; 3] = [LabType::HighLevel, LabType::LowLevel, LabType::Realistic];

    /// Clave estable usada en JSON y en la API (`high_level`, `low_level`, `realistic`).
    pub fn key(self) -> &'static str {
        match self {
            LabType::HighLevel => "high_level",
            LabType::LowLevel => "low_level",
            LabType::Realistic => "realistic",
        }
    }

    /// Interpreta una clave de tipo de laboratorio; ignora espacios y mayúsculas.
    pub fn parse(raw: &str) -> Option<Self> {
        let key = raw.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// `true` si la interfaz usa la capa de equipos comerciales.
    pub fn uses_commercial_equipment(self) -> bool {
        !matches!(self, LabType::LowLevel)
    }
}

/// Estado físico del enlace realista según su geometría, medio y conectores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    #[default]
    Ok,
    Degraded,
    Down,
}

impl LinkState {
    /// Etiqueta legible en español.
    pub fn label(self) -> &'static str {
        match self {
            LinkState::Ok => "Correcto",
            LinkState::Degraded => "Degradado",
            LinkState::Down => "Caído",
        }
    }
}

/// Observabilidad de la simulación `tc netem` de un extremo de cable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkSimulation {
    pub cable_id: String,
    /// Interfaz donde se aplica o debería aplicarse el qdisc.
    pub iface: String,
    #[serde(default)]
    pub state: LinkState,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default)]
    pub jitter_ms: f64,
    #[serde(default)]
    pub loss_percent: f64,
    #[serde(default)]
    pub bandwidth_kbit: u64,
    /// Línea `netem` observada en `tc qdisc show` (vacío si no hay qdisc).
    #[serde(default)]
    pub qdisc: String,
    /// `true` si se observó un qdisc netem activo en la interfaz.
    #[serde(default)]
    pub observed: bool,
    /// Último error de `tc` al aplicar/limpiar este extremo, si lo hubo.
    #[serde(default)]
    pub error: Option<String>,
}

/// Foto completa del laboratorio: interfaces, bridges, VMs y auditoría.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabState {
    pub lab_id: String,
    #[serde(default)]
    pub lab_type: LabType,
    pub interfaces: Vec<Iface>,
    pub bridges: Vec<BridgeInfo>,
    pub vms: Vec<VmInfo>,
    #[serde(default)]
    pub logical: LogicalConfig,
    /// Estado observado de los qdiscs netem por enlace realista.
    #[serde(default)]
    pub simulations: Vec<LinkSimulation>,
    pub events: Vec<AuditEvent>,
    pub generated_at: u64,
}

/// Resumen de un laboratorio para la lista lateral.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub lab_type: LabType,
    pub alive: bool,
    pub created_at: u64,
}

/// Prefijo de los mensajes de control WebSocket (`Ping`) que piden
/// redimensionar una terminal PTY. El formato es `netlab-resize:<cols>x<rows>`.
pub const RESIZE_PING_PREFIX: &str = "netlab-resize:";

/// Codifica una petición de redimensionado para enviarla como `Ping` WebSocket.
pub fn encode_resize_ping(cols: u16, rows: u16) -> Vec<u8> {
    format!("{RESIZE_PING_PREFIX}{cols}x{rows}").into_bytes()
}

/// Decodifica el payload de un `Ping` de redimensionado; `None` si no es válido.
pub fn decode_resize_ping(payload: &[u8]) -> Option<(u16, u16)> {
    let text = std::str::from_utf8(payload).ok()?;
    let rest = text.strip_prefix(RESIZE_PING_PREFIX)?;
    let (cols, rows) = rest.split_once('x')?;
    let cols: u16 = cols.parse().ok()?;
    let rows: u16 = rows.parse().ok()?;
    (cols >= 2 && rows >= 2).then_some((cols, rows))
}

/// Tipo de trama del protocolo interno backend → socket Unix del shell.
pub const SHELL_FRAME_DATA: u8 = 0;
/// Trama de redimensionado del PTY: `cols` y `rows` en big-endian.
pub const SHELL_FRAME_RESIZE: u8 = 1;
/// Tamaño máximo admitido para una trama de datos de terminal.
const SHELL_FRAME_MAX: usize = 1024 * 1024;

/// Trama de entrada de una terminal PTY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellFrame {
    Data(Vec<u8>),
    Resize { cols: u16, rows: u16 },
}

/// Codifica datos de teclado/pegado para el socket Unix del shell.
pub fn encode_shell_data(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + data.len());
    out.push(SHELL_FRAME_DATA);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    out
}

/// Codifica una petición de redimensionado del PTY para el socket Unix.
pub fn encode_shell_resize(cols: u16, rows: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(7);
    out.push(SHELL_FRAME_RESIZE);
    out.extend_from_slice(&4u32.to_be_bytes());
    out.extend_from_slice(&cols.to_be_bytes());
    out.extend_from_slice(&rows.to_be_bytes());
    out
}

/// Lee una trama del protocolo interno del shell. Devuelve `Ok(None)` ante EOF
/// limpio al principio de una trama y error ante datos truncados o inválidos.
pub fn read_shell_frame(reader: &mut impl std::io::Read) -> std::io::Result<Option<ShellFrame>> {
    use std::io::{Error, ErrorKind};
    let mut kind = [0u8; 1];
    match reader.read(&mut kind) {
        Ok(0) => return Ok(None),
        Ok(1) => {}
        Ok(_) => unreachable!(),
        Err(err) if err.kind() == ErrorKind::Interrupted => return read_shell_frame(reader),
        Err(err) => return Err(err),
    }
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > SHELL_FRAME_MAX {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "trama de shell demasiado grande",
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    match kind[0] {
        SHELL_FRAME_DATA => Ok(Some(ShellFrame::Data(payload))),
        SHELL_FRAME_RESIZE if len == 4 => {
            let cols = u16::from_be_bytes([payload[0], payload[1]]);
            let rows = u16::from_be_bytes([payload[2], payload[3]]);
            if cols < 2 || rows < 2 {
                return Err(Error::new(ErrorKind::InvalidData, "tamaño de PTY inválido"));
            }
            Ok(Some(ShellFrame::Resize { cols, rows }))
        }
        _ => Err(Error::new(
            ErrorKind::InvalidData,
            "trama de shell desconocida",
        )),
    }
}

/// Segundos desde la época Unix (0 si el reloj está antes de 1970).
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_type_parsea_claves_y_rechaza_desconocidas() {
        assert_eq!(LabType::parse("high_level"), Some(LabType::HighLevel));
        assert_eq!(LabType::parse(" LOW_LEVEL "), Some(LabType::LowLevel));
        assert_eq!(LabType::parse("realistic"), Some(LabType::Realistic));
        assert_eq!(LabType::parse(""), None);
        assert_eq!(LabType::parse("otro"), None);
        assert_eq!(LabType::default(), LabType::HighLevel);
        assert_eq!(LabType::HighLevel.key(), "high_level");
        assert!(!LabType::LowLevel.uses_commercial_equipment());
        assert!(LabType::HighLevel.uses_commercial_equipment());
    }

    #[test]
    fn lab_summary_y_state_antiguos_sin_tipo_usan_alto_nivel() {
        let summary: LabSummary =
            serde_json::from_str(r#"{"id":"a","name":"Lab","alive":true,"created_at":1}"#).unwrap();
        assert_eq!(summary.lab_type, LabType::HighLevel);
        let state: LabState = serde_json::from_str(
            r#"{"lab_id":"a","interfaces":[],"bridges":[],"vms":[],"events":[],"generated_at":1}"#,
        )
        .unwrap();
        assert_eq!(state.lab_type, LabType::HighLevel);
    }

    #[test]
    fn codifica_y_decodifica_ping_de_redimensionado() {
        let payload = encode_resize_ping(132, 41);
        assert_eq!(decode_resize_ping(&payload), Some((132, 41)));
        assert_eq!(decode_resize_ping(b"netlab-resize:1x40"), None);
        assert_eq!(decode_resize_ping(b"otra-cosa"), None);
    }

    #[test]
    fn tramas_de_shell_conservan_datos_y_tamano() {
        let mut wire = Vec::new();
        wire.extend_from_slice(&encode_shell_data(b"hola\r"));
        wire.extend_from_slice(&encode_shell_resize(100, 30));
        let mut reader = wire.as_slice();
        assert_eq!(
            read_shell_frame(&mut reader).unwrap(),
            Some(ShellFrame::Data(b"hola\r".to_vec()))
        );
        assert_eq!(
            read_shell_frame(&mut reader).unwrap(),
            Some(ShellFrame::Resize {
                cols: 100,
                rows: 30
            })
        );
        assert_eq!(read_shell_frame(&mut reader).unwrap(), None);
    }
}

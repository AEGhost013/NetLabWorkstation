//! Tipos compartidos entre backend, supervisor y UI.
//!
//! Las peticiones backend → supervisor viajan como JSON por línea sobre un
//! socket Unix (`Request`), y las respuestas son siempre `RpcResponse`. Los
//! tipos `LabState`, `VmInfo`, etc. son el contrato que consume el frontend.
//!
//! Para quien empieza con Rust: estas structs/enums son el «contrato» común;
//! `#[derive(Serialize, Deserialize)]` genera el código para convertir cada
//! tipo hacia/desde JSON automáticamente. `#[serde(default)]` permite que un
//! campo ausente en JSON tome su valor por defecto (`Default`, `0`, `false`,
//! vacío...) en lugar de provocar un error al deserializar.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Peticiones que el backend envía al supervisor de un laboratorio.
/// Cada laboratorio vive en su propio user+net namespace, así que todo lo
/// que se ejecute aquí solo puede ver las interfaces creadas por el lab.
///
/// `#[serde(tag = "op", rename_all = "snake_case")]` serializa cada variante
/// como un objeto JSON con un campo `"op"` que indica el nombre de la variante
/// (p. ej. `{"op":"add_bridge","name":"br0"}`). Los campos con `#[serde(default)]`
/// son opcionales al deserializar, lo que mantiene compatibilidad con mensajes
/// antiguos que no los incluían.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Comprueba que el supervisor está vivo y responde.
    Ping,
    /// Solicita el estado completo del laboratorio (`LabState` en `data`).
    State,
    /// Pide al supervisor apagarse de forma ordenada.
    Shutdown,
    /// Crea un bridge dentro del netns del laboratorio.
    AddBridge { name: String },
    /// Elimina un bridge del netns del laboratorio.
    DelBridge { name: String },
    /// Crea una pareja veth (`name` ↔ `peer`) dentro del netns.
    AddVeth { name: String, peer: String },
    /// Crea una VLAN 802.1Q sobre `parent` con el identificador `id`.
    AddVlan {
        parent: String,
        id: u16,
        name: Option<String>,
    },
    /// Elimina un enlace (bridge, veth, VLAN, tap...) por nombre.
    DelLink { name: String },
    /// Da de alta una VM a partir de su especificación.
    AddVm {
        spec: VmSpec,
        /// `true` solo al restaurar un laboratorio guardado: conserva el
        /// `disk.qcow2` existente en lugar de recrearlo o rechazar el alta.
        #[serde(default)]
        reuse_disk: bool,
    },
    /// Arranca una VM ya dada de alta.
    StartVm { name: String },
    /// Detiene una VM; `force` indica si se debe forzar el apagado.
    StopVm { name: String, force: bool },
    /// Elimina una VM del laboratorio.
    DelVm { name: String, keep_disk: bool },
    /// Conecta una NIC de la VM (`nic`) a un bridge del laboratorio.
    AttachVm {
        name: String,
        bridge: String,
        #[serde(default)]
        nic: usize,
    },
    /// Asigna o quita (`None`) la ISO de arranque de una VM.
    SetVmIso { name: String, iso: Option<String> },
    /* ---------- instantáneas (snapshots) de VM ---------- */
    /// Crea una instantánea con nombre de la VM indicada.
    SnapshotVm { name: String, snapshot: String },
    /// Restaura la VM al estado de una instantánea.
    RestoreVm { name: String, snapshot: String },
    /// Borra una instantánea concreta de la VM.
    DelSnapshot { name: String, snapshot: String },
    /// Lista las instantáneas existentes de una VM.
    ListSnapshots { name: String },
    /// Crea un nodo lógico (y su primitiva de backend).
    CreateNode { spec: NodeCreateRequest },
    /// Borra un nodo lógico, sus cables y su primitiva.
    DeleteNode { id: String },
    /// Conecta dos puertos lógicos creando el cable (tap/veth/bridge auxiliar).
    ConnectCable { a: CableEndpoint, b: CableEndpoint },
    /// Desconecta y elimina un cable y sus primitivas asociadas.
    DisconnectCable { id: String },
    /// Guarda posiciones de una vista (`logical` o `hood`) en el servidor.
    SetPositions {
        view: String,
        positions: HashMap<String, Position>,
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
    AddNodePort { node: String },
    /// Quita un puerto/NIC lógica liberada (sin cables).
    DelNodePort { node: String, port: String },
    /// Registra los datos del uplink autorizado para el nodo Internet.
    SetUplinkInfo { info: UplinkInfo },
    /// Restaura la topología lógica completa (nodos, cables, posiciones y
    /// uplink) tras recrear VMs y bridges; si viene vacía, sintetiza los
    /// nodos y cables a partir de la topología L2 existente.
    RestoreLogical { logical: LogicalConfig },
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
///
/// Agrupa las primitivas L2 (`bridges`, `veths`, `vlans`, `vms`) y la vista
/// lógica (`logical`); todas con valor por defecto si faltan en JSON.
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
///
/// `#[serde(default = "default_ci_user")]` en [`CloudInit`] llama a esta función
/// cuando el campo `user` no aparece en el JSON.
pub fn default_ci_user() -> String {
    "root".to_string()
}

/// Especificación de alta de una VM (la usan la API, los labs y el import).
///
/// `Option<T>` representa un valor opcional: `Some(valor)` si está presente o
/// `None` si no. Los `default_*` de abajo aportan valores cuando el JSON no
/// especifica memoria, CPUs o disco.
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

/// Tipo de nodo en la vista lógica.
///
/// `rename_all = "snake_case"` hace que en JSON se use `equipment`, `router`,
/// `switch` e `internet`; `#[default]` marca la variante para `Default`.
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
///
/// Traduce un nodo visual a lo que existe de verdad: VM QEMU, netns de router,
/// bridge Linux o el uplink del host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeBackend {
    #[default]
    Vm,
    Netns,
    Bridge,
    Uplink,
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
    /// MAC de la interfaz del puerto tal como la ve el host o el netns.
    #[serde(default)]
    pub mac: Option<String>,
    /// Direcciones IP observadas en la interfaz (CIDR, IPv4/IPv6).
    #[serde(default)]
    pub addresses: Vec<String>,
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
///
/// `#[derive(Default)]` permite construir el valor vacío (`String` vacío,
/// `Option` a `None`) al deserializar o crear valores de prueba.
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

/// Datos del uplink L2 autorizado (se muestran en el inspector de Internet).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UplinkInfo {
    pub host_if: String,
    pub host_ip: String,
    pub lab_ip: String,
    pub subnet: String,
    #[serde(default)]
    pub nat: bool,
}

/// Topología lógica persistida: nodos, cables, posiciones y uplink.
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
///
/// `data` transporta JSON arbitrario (`serde_json::Value`) cuando `ok` es
/// `true`; en caso de fallo, `error` lleva el mensaje legible para la UI.
/// Se usan constructores (`ok`/`err`) para no olvidar rellenar un campo.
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
    ///
    /// `impl Into<String>` acepta tanto `&str` como `String` sin que el
    /// llamador tenga que convertirlo antes.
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
}

/// Evento de auditoría del laboratorio (acciones RPC y plugins).
///
/// `ts` es la marca de tiempo en segundos Unix (ver [`now_secs`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub ts: u64,
    pub action: String,
    pub ok: bool,
    pub detail: String,
}

/// Foto completa del laboratorio: interfaces, bridges, VMs y auditoría.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabState {
    pub lab_id: String,
    pub interfaces: Vec<Iface>,
    pub bridges: Vec<BridgeInfo>,
    pub vms: Vec<VmInfo>,
    #[serde(default)]
    pub logical: LogicalConfig,
    pub events: Vec<AuditEvent>,
    pub generated_at: u64,
}

/// Resumen de un laboratorio para la lista lateral.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabSummary {
    pub id: String,
    pub name: String,
    pub alive: bool,
    pub created_at: u64,
}

/// Segundos desde la época Unix (0 si el reloj está antes de 1970).
///
/// `duration_since` devuelve error si la hora actual es anterior a 1970 (reloj
/// mal configurado); `.map(...).unwrap_or(0)` lo convierte en 0 sin pánico.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

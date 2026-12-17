//! Tipos compartidos entre backend, supervisor y UI.
//!
//! Las peticiones backend → supervisor viajan como JSON por línea sobre un
//! socket Unix (`Request`), y las respuestas son siempre `RpcResponse`. Los
//! tipos `LabState`, `VmInfo`, etc. son el contrato que consume el frontend.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
}

/// NIC adicional (o principal) de una VM: bridge del laboratorio y MAC opcional.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NicSpec {
    pub bridge: String,
    #[serde(default)]
    pub mac: Option<String>,
}

/// Datos para generar el seed ISO de cloud-init (NoCloud).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CloudInit {
    #[serde(default = "default_ci_user")]
    pub user: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub ssh_key: Option<String>,
}

/// Usuario por defecto creado por cloud-init.
pub fn default_ci_user() -> String {
    "netlab".to_string()
}

/// Especificación de alta de una VM (la usan la API, los labs y el import).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmSpec {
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
}

/// Bridge del laboratorio y puertos actualmente enslazados.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeInfo {
    pub name: String,
    pub state: String,
    pub ports: Vec<String>,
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
    #[serde(default)]
    pub vnc: bool,
}

/// Evento de auditoría del laboratorio (acciones RPC y plugins).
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
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

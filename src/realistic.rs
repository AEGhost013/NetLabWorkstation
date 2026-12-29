//! Catálogo de cables y medios del laboratorio realista.
//!
//! Datos puros y deterministas que alimentan la ficha comparativa, la
//! validación del plano 2D y el cálculo de costos (BOM). No toca red, procesos
//! ni archivos.

use crate::protocol::{
    CableInstall, CableMedium, ConnectorKind, CustomCableSpec, EmiResistance, LinkState, PlanPoint,
    PlanWallKind, RealisticPlan,
};

/// Ficha técnica y económica de un medio de cable.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CableSpec {
    pub medium: CableMedium,
    /// Nombre visible en el catálogo y el inspector.
    pub label: &'static str,
    /// Velocidad máxima teórica en Mbps (0 si no aplica).
    pub max_speed_mbps: u64,
    /// Texto legible de velocidad máxima.
    pub max_speed_label: &'static str,
    /// Distancia máxima recomendada en metros.
    pub max_distance_m: f64,
    /// Velocidad mínima exigida al conector/transceptor en Mbps.
    pub min_connector_speed_mbps: u64,
    /// Velocidad impuesta al enlace del netns en kbit/s.
    pub bandwidth_kbit: u64,
    /// Latencia simulada del enlace en milisegundos.
    pub delay_ms: f64,
    /// Pérdida de paquetes simulada en porcentaje.
    pub loss_percent: f64,
    /// Diámetro exterior del cable en milímetros.
    pub diameter_mm: f64,
    /// Radio de curvatura mínimo en milímetros.
    pub bend_radius_mm: f64,
    /// Peso aproximado en kilogramos por metro.
    pub weight_kg_per_m: f64,
    /// Resistencia a interferencias electromagnéticas.
    pub emi_resistance: EmiResistance,
    /// Ventajas legibles para la ficha comparativa.
    pub pros: &'static [&'static str],
    /// Desventajas o limitaciones legibles.
    pub cons: &'static [&'static str],
    /// Conectores/transceptores compatibles con el medio.
    pub connectors: &'static [ConnectorKind],
    /// Texto legible del conector o transceptor.
    pub connector_label: &'static str,
    /// Costo por metro en euros.
    pub cost_per_meter_eur: f64,
    /// Costo por conector/transceptor en cada extremo, en euros.
    pub connector_cost_eur: f64,
    /// Explicación de cómo se representa y comporta este medio en NetLab Workstation.
    pub simulator: &'static str,
    /// Reseña técnica del cable en el mundo real (uso, física y limitaciones).
    pub real_world: &'static str,
}

/// Catálogo inicial de medios recomendados, en orden de presentación.
pub const CATALOG: [CableSpec; 7] = [
    CableSpec {
        medium: CableMedium::UtpCat5e,
        label: "UTP Cat5e",
        max_speed_mbps: 1_000,
        max_speed_label: "1 Gbps",
        max_distance_m: 100.0,
        min_connector_speed_mbps: 1_000,
        bandwidth_kbit: 1_000_000,
        delay_ms: 0.5,
        loss_percent: 0.0,
        diameter_mm: 5.2,
        bend_radius_mm: 40.0,
        weight_kg_per_m: 0.045,
        emi_resistance: EmiResistance::Low,
        pros: &[
            "Económico y fácil de instalar",
            "Compatible con RJ45 estándar",
        ],
        cons: &["Limitado a 1 Gbps", "Sensible a interferencias"],
        connectors: &[ConnectorKind::Rj45],
        connector_label: "RJ45",
        cost_per_meter_eur: 0.35,
        connector_cost_eur: 1.50,
        simulator: "Se simula como un enlace Ethernet virtual entre puertos RJ45: par de interfaces veth/bridge dentro del netns, con la longitud tomada de la ruta del plano 2D (máximo 100 m), conector RJ45 obligatorio y coste por metro más dos conectores. En NetLab no hay pérdida de señal real; las alertas de distancia, paredes, EMI o conector incompatible se calculan a partir del plano y de los puertos declarados.",
        real_world: "El UTP Cat5e es un cable de cobre de 4 pares trenzados sin apantallar, con conector RJ45. Soporta hasta 1 Gbps en tramos de 100 m y es el estándar económico para cableado horizontal de oficina y aulas. Es sensible a interferencias electromagnéticas y a la diafonía, por lo que conviene separarlo de cables de potencia y no superar los 100 m.",
    },
    CableSpec {
        medium: CableMedium::UtpCat6,
        label: "UTP Cat6",
        max_speed_mbps: 1_000,
        max_speed_label: "1 Gbps (10 Gbps hasta 55 m)",
        max_distance_m: 100.0,
        min_connector_speed_mbps: 1_000,
        bandwidth_kbit: 1_000_000,
        delay_ms: 0.5,
        loss_percent: 0.0,
        diameter_mm: 6.1,
        bend_radius_mm: 40.0,
        weight_kg_per_m: 0.055,
        emi_resistance: EmiResistance::Medium,
        pros: &[
            "10 Gbps en tramos cortos",
            "Muy común en instalaciones nuevas",
        ],
        cons: &["Más rígido que Cat5e", "Requiere componentes categoría 6"],
        connectors: &[ConnectorKind::Rj45],
        connector_label: "RJ45",
        cost_per_meter_eur: 0.55,
        connector_cost_eur: 2.00,
        simulator: "Se simula como un enlace Ethernet virtual con conector RJ45 y alcance máximo de 100 m; el plano 2D mide la ruta real y añade la holgura de rack. Es compatible con puertos RJ45 y con dispositivos que negocien 1 Gbps o 10 Gbps en tramos cortos. El simulador aplica validación de distancia, EMI, paredes y compatibilidad de conector, sin modelar atenuación física.",
        real_world: "El UTP Cat6 tiene 4 pares trenzados con mejor separación y trenzado que Cat5e. Ofrece 1 Gbps hasta 100 m y 10 Gbps hasta unos 55 m; usa conectores y rosetas de categoría 6. Es habitual en instalaciones nuevas de voz y datos, aunque es más rígido y costoso de instalar que Cat5e.",
    },
    CableSpec {
        medium: CableMedium::UtpCat6a,
        label: "UTP Cat6a",
        max_speed_mbps: 10_000,
        max_speed_label: "10 Gbps",
        max_distance_m: 100.0,
        min_connector_speed_mbps: 10_000,
        bandwidth_kbit: 10_000_000,
        delay_ms: 0.4,
        loss_percent: 0.0,
        diameter_mm: 7.5,
        bend_radius_mm: 50.0,
        weight_kg_per_m: 0.075,
        emi_resistance: EmiResistance::High,
        pros: &["10 Gbps hasta 100 m", "Buena inmunidad con apantallamiento"],
        cons: &["Más caro y grueso", "Instalación más laboriosa"],
        connectors: &[ConnectorKind::Rj45],
        connector_label: "RJ45 (Cat6a apantallado)",
        cost_per_meter_eur: 0.95,
        connector_cost_eur: 3.00,
        simulator: "Se simula como enlace Ethernet de hasta 10 Gbps con conector RJ45 y alcance de 100 m. En NetLab se representa con veth/bridge dentro del netns y recibe una penalización simulada menor en zonas de interferencia EMI por su apantallamiento. La longitud y la compatibilidad del conector RJ45 se validan contra la ruta del plano.",
        real_world: "El UTP Cat6a (augmented) admite 10 Gbps en todo el tramo de 100 m. Sus pares suelen estar apantallados individualmente o en conjunto, lo que mejora la inmunidad EMI y reduce la diafonía externa. Es más grueso, caro y difícil de instalar, y requiere conectores apantallados y puesta a tierra correcta; se usa en data centers y cableado 10GBase-T.",
    },
    CableSpec {
        medium: CableMedium::FiberMultimode,
        label: "Fibra Multimodo OM3/OM4",
        max_speed_mbps: 100_000,
        max_speed_label: "10–100 Gbps",
        max_distance_m: 400.0,
        min_connector_speed_mbps: 10_000,
        bandwidth_kbit: 10_000_000,
        delay_ms: 0.2,
        loss_percent: 0.0,
        diameter_mm: 3.0,
        bend_radius_mm: 30.0,
        weight_kg_per_m: 0.02,
        emi_resistance: EmiResistance::High,
        pros: &[
            "Inmune a interferencias EMI",
            "Alta velocidad hasta cientos de metros",
        ],
        cons: &[
            "Transceptores SFP/SFP+ costosos",
            "Fibra más delicada que el cobre",
        ],
        connectors: &[ConnectorKind::Sfp, ConnectorKind::SfpPlus],
        connector_label: "SFP/SFP+ (transceptor)",
        cost_per_meter_eur: 2.20,
        connector_cost_eur: 18.00,
        simulator: "Se simula como enlace óptico virtual entre puertos SFP/SFP+ (transceptores), con alcance máximo de 400 m y alta inmunidad a interferencias. En el netns se traduce en un enlace virtual entre interfaces del laboratorio; el plano 2D calcula la longitud por la ruta y comprueba que los extremos tengan conector SFP o SFP+. No modela atenuación, OM3/OM4 ni presupuesto óptico real.",
        real_world: "La fibra multimodo OM3/OM4 tiene núcleo de 50 µm y transmite luz por reflexión total interna. Con transceptores SFP/SFP+ alcanza 10–100 Gbps según el módulo y el alcance típico de hasta 400 m (OM4). Es inmune a EMI y se usa en enlaces cortos de campus y data centers; el cable es más delicado y los transceptores son costosos.",
    },
    CableSpec {
        medium: CableMedium::FiberSinglemode,
        label: "Fibra Monomodo OS2",
        max_speed_mbps: 100_000,
        max_speed_label: "10–100 Gbps",
        max_distance_m: 10_000.0,
        min_connector_speed_mbps: 10_000,
        bandwidth_kbit: 10_000_000,
        delay_ms: 0.2,
        loss_percent: 0.0,
        diameter_mm: 3.0,
        bend_radius_mm: 30.0,
        weight_kg_per_m: 0.02,
        emi_resistance: EmiResistance::High,
        pros: &["Alcance de hasta 10 km", "Inmune a interferencias EMI"],
        cons: &[
            "Transceptores más caros",
            "Requiere cuidado en empalmes y conectores",
        ],
        connectors: &[ConnectorKind::Sfp, ConnectorKind::SfpPlus],
        connector_label: "SFP/SFP+ (transceptor monomodo)",
        cost_per_meter_eur: 0.90,
        connector_cost_eur: 35.00,
        simulator: "Se simula como enlace óptico de largo alcance entre puertos SFP/SFP+ con un máximo de 10.000 m (10 km). NetLab usa la misma abstracción de enlace virtual que en multimodo, pero con conectores SFP/SFP+ y validación de distancia a gran escala en el plano 2D. No se simulan empalmes, atenuación ni módulos concretos.",
        real_world: "La fibra monomodo OS2 tiene núcleo muy estrecho (unos 9 µm) y permite kilómetros de distancia sin repetidores: hasta 10 km a 10–100 Gbps según transceptor. Se emplea en enlaces troncales, metro y largas distancias; requiere transceptores y conectores de precisión, y los empalmes por fusión deben cuidarse.",
    },
    CableSpec {
        medium: CableMedium::DacTwinax,
        label: "DAC / Twinax",
        max_speed_mbps: 100_000,
        max_speed_label: "10–100 Gbps",
        max_distance_m: 5.0,
        min_connector_speed_mbps: 10_000,
        bandwidth_kbit: 10_000_000,
        delay_ms: 0.1,
        loss_percent: 0.0,
        diameter_mm: 7.0,
        bend_radius_mm: 45.0,
        weight_kg_per_m: 0.12,
        emi_resistance: EmiResistance::High,
        pros: &[
            "Bajo costo para enlaces cortos entre racks",
            "Baja latencia y apantallado",
        ],
        cons: &[
            "Distancia máxima muy corta (hasta 5 m)",
            "No apto para cableado horizontal",
        ],
        connectors: &[ConnectorKind::SfpPlus, ConnectorKind::Sfp],
        connector_label: "SFP+/SFP (DAC)",
        cost_per_meter_eur: 1.80,
        connector_cost_eur: 12.00,
        simulator: "Se simula como enlace directo de cobre de hasta 5 m con transceptores SFP+/SFP (DAC): en el netns es un enlace virtual entre interfaces, con validación estricta de distancia y conector. Su baja longitud máxima lo hace adecuado solo para conexiones entre racks o equipos próximos; el simulador no modela la electrónica del módulo.",
        real_world: "El cable DAC/Twinax integra dos pares de cobre apantallado con transceptores SFP/SFP+ fijos en los extremos. Ofrece 10–100 Gbps con baja latencia y bajo coste para distancias muy cortas, normalmente de 0,5 a 5 m, entre servidores y switches del mismo rack. No sirve para cableado horizontal largo y los módulos fijados limitan el tendido.",
    },
    CableSpec {
        medium: CableMedium::SerialConsole,
        label: "Serial / Consola",
        max_speed_mbps: 0,
        max_speed_label: "115,2 kbps",
        max_distance_m: 15.0,
        min_connector_speed_mbps: 1,
        bandwidth_kbit: 115,
        delay_ms: 2.0,
        loss_percent: 0.0,
        diameter_mm: 5.0,
        bend_radius_mm: 50.0,
        weight_kg_per_m: 0.06,
        emi_resistance: EmiResistance::Medium,
        pros: &[
            "Acceso a consola sin depender de IP",
            "Universal en routers y switches",
        ],
        cons: &["Muy lento para datos", "Alcance corto"],
        connectors: &[ConnectorKind::Serial],
        connector_label: "Serial/consola (DB9/RJ45)",
        cost_per_meter_eur: 0.80,
        connector_cost_eur: 4.00,
        simulator: "Se simula como enlace de consola virtual de baja velocidad (hasta 115,2 kbps) con conector serial/consola y alcance máximo de 15 m. En NetLab representa el acceso de consola a routers, switches o dispositivos sin depender de IP; se valida la distancia y el conector serial en el plano y se usa para prácticas de administración fuera de banda.",
        real_world: "El cable de consola serial (habitualmente rollover DB9/RJ45 o USB-serial) transporta una UART a 115,2 kbps o menos. Su alcance práctico es de unos 15 m y se usa para acceder a la consola de routers, switches y dispositivos embarcados sin red IP. Es lento para datos, pero imprescindible para recuperación y configuración inicial.",
    },
];

/// Devuelve la ficha técnica de un medio del catálogo.
pub fn cable_spec(medium: CableMedium) -> &'static CableSpec {
    CATALOG
        .iter()
        .find(|spec| spec.medium == medium)
        .unwrap_or(&CATALOG[1])
}

/// Velocidad máxima que admite cada tipo de conector o transceptor.
pub fn connector_max_speed_mbps(kind: ConnectorKind) -> u64 {
    match kind {
        ConnectorKind::Rj45 => 10_000,
        ConnectorKind::Sfp => 1_000,
        ConnectorKind::SfpPlus => 10_000,
        ConnectorKind::Serial => 1,
    }
}

/// Perfil físico por defecto de un tipo de equipo para el visor 3D y el plano.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct EquipmentProfile {
    /// Clave interna del subtipo.
    pub key: &'static str,
    /// Etiqueta legible en español.
    pub label: &'static str,
    /// Ancho de la huella en metros (eje X del plano).
    pub width_m: f64,
    /// Fondo de la huella en metros (eje Y del plano).
    pub depth_m: f64,
    /// Altura del volumen en metros.
    pub height_m: f64,
    /// Conector por defecto de sus puertos (si el perfil lo fija).
    pub default_connector: Option<ConnectorKind>,
    /// Unidades de rack orientativas (si aplica).
    pub rack_units: Option<u8>,
}

/// Catálogo de perfiles de equipo con huella, altura y conector por defecto.
pub const EQUIPMENT_PROFILES: [EquipmentProfile; 8] = [
    EquipmentProfile {
        key: "pc",
        label: "PC de escritorio",
        width_m: 0.20,
        depth_m: 0.45,
        height_m: 0.45,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: None,
    },
    EquipmentProfile {
        key: "server",
        label: "Servidor de torre",
        width_m: 0.22,
        depth_m: 0.50,
        height_m: 0.48,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: None,
    },
    EquipmentProfile {
        key: "cloud",
        label: "Servidor cloud",
        width_m: 0.44,
        depth_m: 0.50,
        height_m: 0.09,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: Some(2),
    },
    EquipmentProfile {
        key: "alpine",
        label: "Servidor Alpine",
        width_m: 0.44,
        depth_m: 0.40,
        height_m: 0.09,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: Some(2),
    },
    EquipmentProfile {
        key: "switch",
        label: "Switch",
        width_m: 0.44,
        depth_m: 0.25,
        height_m: 0.044,
        default_connector: None,
        rack_units: Some(1),
    },
    EquipmentProfile {
        key: "router",
        label: "Router",
        width_m: 0.44,
        depth_m: 0.30,
        height_m: 0.044,
        default_connector: None,
        rack_units: Some(1),
    },
    EquipmentProfile {
        key: "firewall",
        label: "Firewall",
        width_m: 0.44,
        depth_m: 0.30,
        height_m: 0.044,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: Some(1),
    },
    EquipmentProfile {
        key: "ap",
        label: "Punto de acceso",
        width_m: 0.20,
        depth_m: 0.20,
        height_m: 0.04,
        default_connector: Some(ConnectorKind::Rj45),
        rack_units: None,
    },
];

/// Devuelve el perfil físico correspondiente a un subtipo (con alias habituales).
pub fn equipment_profile(subtype: &str) -> &'static EquipmentProfile {
    let key = subtype.trim().to_ascii_lowercase();
    let normalized = match key.as_str() {
        "bridge" | "switch_vm" | "netns" => "switch",
        "router_vm" => "router",
        "wap" | "access_point" => "ap",
        _ => key.as_str(),
    };
    EQUIPMENT_PROFILES
        .iter()
        .find(|profile| profile.key == normalized)
        .unwrap_or(&EQUIPMENT_PROFILES[0])
}

/// Conector por defecto que un perfil aplica a los puertos nuevos de un nodo.
///
/// Los switches/routers multi-medio devuelven `None` para conservar puertos
/// sin declarar (compatibilidad con planos y exportaciones anteriores).
pub fn default_connector_for_node(
    kind: crate::protocol::NodeKind,
    subtype: &str,
) -> Option<ConnectorKind> {
    use crate::protocol::NodeKind;
    match kind {
        NodeKind::Equipment => {
            let key = subtype.trim().to_ascii_lowercase();
            let profile = equipment_profile(if key.is_empty() { "pc" } else { &key });
            profile.default_connector
        }
        NodeKind::Switch | NodeKind::Router => None,
        NodeKind::Internet => None,
    }
}

/// Huella y altura efectivas de un nodo en el plano: personalizadas si existen
/// o las del perfil de su subtipo.
#[allow(dead_code)] // lo consume el visor 3D nativo (bloque B)
pub fn effective_equipment_size(
    plan: &RealisticPlan,
    node: &crate::protocol::LogicalNode,
) -> crate::protocol::EquipmentSize {
    if let Some(size) = plan.equipment_sizes.get(&node.id) {
        return *size;
    }
    let profile = equipment_profile(if node.kind == crate::protocol::NodeKind::Switch {
        "switch"
    } else if node.kind == crate::protocol::NodeKind::Router {
        "router"
    } else {
        &node.subtype
    });
    crate::protocol::EquipmentSize {
        width_m: profile.width_m,
        depth_m: profile.depth_m,
        height_m: profile.height_m,
    }
}

/// Ficha efectiva de una instalación concreta (catálogo o personalizada).
#[derive(Debug, Clone)]
pub struct EffectiveCableSpec {
    pub label: String,
    pub max_speed_label: String,
    pub max_distance_m: f64,
    pub emi_resistance: EmiResistance,
    pub connectors: Vec<ConnectorKind>,
    pub connector_label: String,
    pub cost_per_meter_eur: f64,
    pub connector_cost_eur: f64,
    pub min_connector_speed_mbps: u64,
    pub bandwidth_kbit: u64,
    pub delay_ms: f64,
    pub loss_percent: f64,
    pub diameter_mm: f64,
    pub bend_radius_mm: f64,
    pub weight_kg_per_m: f64,
    pub custom: bool,
}

/// Resuelve los datos efectivos de un cable (catálogo o ficha propia).
pub fn effective_spec(install: &CableInstall) -> EffectiveCableSpec {
    if let Some(custom) = &install.custom {
        let speed_mbps = custom.max_speed_mbps;
        let speed_label = if speed_mbps >= 1_000 {
            format!("{} Gbps", speed_mbps as f64 / 1000.0)
        } else {
            format!("{speed_mbps} Mbps")
        };
        let connector_label = if custom.connectors.is_empty() {
            "Sin conector".to_string()
        } else {
            custom
                .connectors
                .iter()
                .map(|c| c.label())
                .collect::<Vec<_>>()
                .join("/")
        };
        return EffectiveCableSpec {
            label: custom.label.clone(),
            max_speed_label: speed_label,
            max_distance_m: custom.max_distance_m,
            emi_resistance: custom.emi_resistance,
            connectors: custom.connectors.clone(),
            connector_label,
            cost_per_meter_eur: custom.cost_per_meter_eur,
            connector_cost_eur: custom.connector_cost_eur,
            min_connector_speed_mbps: custom.min_connector_speed_mbps,
            bandwidth_kbit: if custom.bandwidth_kbit > 0 {
                custom.bandwidth_kbit
            } else {
                speed_mbps.saturating_mul(1_000)
            },
            delay_ms: custom.delay_ms,
            loss_percent: custom.loss_percent,
            diameter_mm: custom.diameter_mm,
            bend_radius_mm: custom.bend_radius_mm,
            weight_kg_per_m: custom.weight_kg_per_m,
            custom: true,
        };
    }
    let spec = cable_spec(install.medium);
    EffectiveCableSpec {
        label: spec.label.to_string(),
        max_speed_label: spec.max_speed_label.to_string(),
        max_distance_m: spec.max_distance_m,
        emi_resistance: spec.emi_resistance,
        connectors: spec.connectors.to_vec(),
        connector_label: spec.connector_label.to_string(),
        cost_per_meter_eur: spec.cost_per_meter_eur,
        connector_cost_eur: spec.connector_cost_eur,
        min_connector_speed_mbps: spec.min_connector_speed_mbps,
        bandwidth_kbit: spec.bandwidth_kbit,
        delay_ms: spec.delay_ms,
        loss_percent: spec.loss_percent,
        diameter_mm: spec.diameter_mm,
        bend_radius_mm: spec.bend_radius_mm,
        weight_kg_per_m: spec.weight_kg_per_m,
        custom: false,
    }
}

/// Formatea un importe en euros con dos decimales y coma decimal española.
pub fn format_eur(value: f64) -> String {
    format!("{value:.2}").replace('.', ",") + " €"
}

/// Formatea una longitud en metros con hasta dos decimales.
pub fn format_meters(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < f64::EPSILON {
        format!("{} m", rounded as i64)
    } else {
        format!("{rounded:.2}").replace('.', ",") + " m"
    }
}

/* ---------------- geometría, validación y presupuesto ---------------- */

/// Severidad de una alerta del plano realista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Warning,
    Error,
}

impl AlertSeverity {
    pub fn label(self) -> &'static str {
        match self {
            AlertSeverity::Warning => "Aviso",
            AlertSeverity::Error => "Error",
        }
    }
}

/// Motivo de una alerta de validación del cableado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    MissingPosition,
    ExceedsMaxDistance,
    NearInterference,
    ConnectorMismatch,
    ConnectorSpeedMismatch,
    CrossesWall,
    BendTooSharp,
    TrayOverflow,
    NearPowerLine,
}

/// Alerta concreta asociada a un cable del laboratorio realista.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CableAlert {
    pub cable_id: String,
    pub cable_label: String,
    pub severity: AlertSeverity,
    pub kind: AlertKind,
    pub message: String,
}

/// Línea agregada del presupuesto para un tipo de cable.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BomLine {
    pub medium: CableMedium,
    pub label: String,
    pub cable_count: usize,
    /// Metros físicos instalados en el plano.
    pub meters: f64,
    /// Metros presupuestados con el desperdicio configurado.
    pub billed_meters: f64,
    pub connector_count: usize,
    pub cable_cost_eur: f64,
    pub connector_cost_eur: f64,
    pub total_eur: f64,
}

/// Costo editable de un equipo del laboratorio.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BomEquipmentLine {
    pub node_id: String,
    pub name: String,
    pub cost_eur: f64,
}

/// Presupuesto (BOM) completo calculado a partir del plano y la topología.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Bom {
    pub lines: Vec<BomLine>,
    pub equipment: Vec<BomEquipmentLine>,
    pub cable_count: usize,
    pub connector_count: usize,
    pub cable_total_eur: f64,
    pub connector_total_eur: f64,
    pub equipment_total_eur: f64,
    /// Desperdicio de cable aplicado al presupuesto (0–100 %).
    pub cable_waste_percent: f64,
    /// Margen comercial aplicado sobre los materiales (0–100 %).
    pub margin_percent: f64,
    pub margin_eur: f64,
    /// Suma de cables, conectores, equipos y margen antes de descuento y mano de obra.
    pub materials_total_eur: f64,
    pub labor_hours: f64,
    pub labor_rate_eur: f64,
    pub labor_cost_eur: f64,
    pub discount_percent: f64,
    pub discount_eur: f64,
    pub tax_percent: f64,
    pub tax_base_eur: f64,
    pub tax_eur: f64,
    /// Total final con descuento, mano de obra e impuestos.
    pub total_eur: f64,
}

fn finite(value: f64) -> bool {
    value.is_finite()
}

fn label_ok(value: &str, max: usize) -> bool {
    value.len() <= max && !value.chars().any(|c| c.is_control())
}

/// Valida un plano realista antes de persistirlo.
///
/// Comprueba límites de escala, dimensiones de la sala, coordenadas dentro
/// de la sala, longitudes de holgura, radios de interferencia y costos no
/// negativos. Devuelve un mensaje en español listo para la API (400).
pub fn validate_plan(plan: &RealisticPlan) -> Result<(), String> {
    if !finite(plan.scale_m_per_cell) || !(0.05..=20.0).contains(&plan.scale_m_per_cell) {
        return Err("la escala debe estar entre 0,05 y 20 metros por celda".into());
    }
    if !finite(plan.room_width_m)
        || !finite(plan.room_height_m)
        || !(1.0..=500.0).contains(&plan.room_width_m)
        || !(1.0..=500.0).contains(&plan.room_height_m)
    {
        return Err("las dimensiones de la sala deben estar entre 1 y 500 metros".into());
    }
    let room_w = plan.room_width_m;
    let room_h = plan.room_height_m;
    let in_room = |p: &PlanPoint| {
        finite(p.x) && finite(p.y) && (0.0..=room_w).contains(&p.x) && (0.0..=room_h).contains(&p.y)
    };
    if plan.walls.len() > 256 {
        return Err("el plano admite como máximo 256 paredes o elementos".into());
    }
    let mut wall_ids = std::collections::HashSet::new();
    for wall in &plan.walls {
        if wall.id.trim().is_empty() || wall.id.len() > 64 || !wall_ids.insert(wall.id.as_str()) {
            return Err("id de pared vacío, duplicado o demasiado largo".into());
        }
        if !label_ok(&wall.label, 80) {
            return Err(format!("etiqueta de pared inválida en «{}»", wall.id));
        }
        if !in_room(&wall.a) || !in_room(&wall.b) {
            return Err(format!("la pared «{}» queda fuera de la sala", wall.label));
        }
        if (wall.a.x - wall.b.x).abs() < 1e-6 && (wall.a.y - wall.b.y).abs() < 1e-6 {
            return Err(format!("la pared «{}» no tiene longitud", wall.label));
        }
        if wall.capacity > 100_000 {
            return Err(format!(
                "la capacidad de la bandeja «{}» es demasiado grande",
                wall.label
            ));
        }
        if !finite(wall.thickness_m) || !(0.0..=5.0).contains(&wall.thickness_m) {
            return Err(format!(
                "el grosor de la pared «{}» debe estar entre 0 y 5 metros",
                wall.label
            ));
        }
        if !finite(wall.height_m) || !(0.01..=100.0).contains(&wall.height_m) {
            return Err(format!(
                "la altura de la pared «{}» debe estar entre 0,01 y 100 metros",
                wall.label
            ));
        }
    }
    if plan.interference.len() > 64 {
        return Err("el plano admite como máximo 64 zonas de interferencia".into());
    }
    let mut zone_ids = std::collections::HashSet::new();
    for zone in &plan.interference {
        if zone.id.trim().is_empty() || zone.id.len() > 64 || !zone_ids.insert(zone.id.as_str()) {
            return Err("id de zona de interferencia vacío, duplicado o demasiado largo".into());
        }
        if !label_ok(&zone.label, 80) {
            return Err(format!("etiqueta de zona inválida en «{}»", zone.id));
        }
        if !in_room(&zone.center) {
            return Err(format!("la zona «{}» queda fuera de la sala", zone.label));
        }
        if !finite(zone.radius_m) || !(0.1..=500.0).contains(&zone.radius_m) {
            return Err(format!("radio inválido en la zona «{}»", zone.label));
        }
    }
    if plan.equipment.len() > 512 {
        return Err("el plano admite como máximo 512 equipos".into());
    }
    for (node, point) in &plan.equipment {
        if node.is_empty() || node.len() > 128 || !in_room(point) {
            return Err(format!("posición de equipo inválida para «{node}»"));
        }
    }
    if plan.cables.len() > 1024 {
        return Err("el plano admite como máximo 1024 cables".into());
    }
    for (cable, install) in &plan.cables {
        if cable.is_empty() || cable.len() > 128 {
            return Err("id de cable inválido en el plano".into());
        }
        if !finite(install.slack_m) || !(0.0..=100.0).contains(&install.slack_m) {
            return Err(format!(
                "la holgura del cable «{cable}» debe estar entre 0 y 100 metros"
            ));
        }
        if install.waypoints.len() > 64 {
            return Err(format!(
                "el cable «{cable}» admite como máximo 64 puntos de ruta"
            ));
        }
        for point in &install.waypoints {
            if !in_room(point) {
                return Err(format!(
                    "un punto de ruta del cable «{cable}» queda fuera de la sala"
                ));
            }
        }
        if let Some(custom) = &install.custom {
            validate_custom_cable(cable, custom)?;
        }
    }
    if plan.equipment_sizes.len() > 512 {
        return Err("el plano admite como máximo 512 dimensiones de equipo".into());
    }
    for (node, size) in &plan.equipment_sizes {
        if node.is_empty() || node.len() > 128 {
            return Err("id de equipo inválido en las dimensiones".into());
        }
        if !finite(size.width_m)
            || !finite(size.depth_m)
            || !finite(size.height_m)
            || !(0.05..=20.0).contains(&size.width_m)
            || !(0.05..=20.0).contains(&size.depth_m)
            || !(0.05..=5.0).contains(&size.height_m)
        {
            return Err(format!(
                "dimensiones inválidas para el equipo «{node}» (ancho/fondo 0,05–20 m, altura 0,05–5 m)"
            ));
        }
    }
    if plan.equipment_costs.len() > 512 {
        return Err("el plano admite como máximo 512 costos de equipo".into());
    }
    for (node, cost) in &plan.equipment_costs {
        if node.is_empty() || node.len() > 128 {
            return Err("id de equipo inválido en los costos".into());
        }
        if !finite(*cost) || !(0.0..=10_000_000.0).contains(cost) {
            return Err(format!(
                "el costo del equipo «{node}» debe estar entre 0 y 10.000.000 euros"
            ));
        }
    }
    if !finite(plan.labor_hours) || !(0.0..=1_000_000.0).contains(&plan.labor_hours) {
        return Err("las horas de mano de obra deben estar entre 0 y 1.000.000".into());
    }
    if !finite(plan.labor_rate_eur) || !(0.0..=1_000_000.0).contains(&plan.labor_rate_eur) {
        return Err("el precio por hora debe estar entre 0 y 1.000.000 euros".into());
    }
    if !finite(plan.discount_percent) || !(0.0..=100.0).contains(&plan.discount_percent) {
        return Err("el descuento debe estar entre 0 y 100 %".into());
    }
    if !finite(plan.tax_percent) || !(0.0..=100.0).contains(&plan.tax_percent) {
        return Err("el impuesto debe estar entre 0 y 100 %".into());
    }
    if !finite(plan.cable_waste_percent) || !(0.0..=100.0).contains(&plan.cable_waste_percent) {
        return Err("el desperdicio de cable debe estar entre 0 y 100 %".into());
    }
    if !finite(plan.margin_percent) || !(0.0..=100.0).contains(&plan.margin_percent) {
        return Err("el margen comercial debe estar entre 0 y 100 %".into());
    }
    Ok(())
}

fn validate_custom_cable(id: &str, custom: &CustomCableSpec) -> Result<(), String> {
    if custom.label.trim().is_empty() || !label_ok(&custom.label, 80) {
        return Err(format!(
            "la etiqueta del cable personalizado «{id}» es inválida"
        ));
    }
    if !finite(custom.max_distance_m) || !(0.1..=100_000.0).contains(&custom.max_distance_m) {
        return Err(format!(
            "el alcance del cable personalizado «{id}» debe estar entre 0,1 y 100.000 m"
        ));
    }
    if custom.max_speed_mbps > 1_000_000 {
        return Err(format!(
            "la velocidad del cable personalizado «{id}» es demasiado alta"
        ));
    }
    if custom.connectors.is_empty() || custom.connectors.len() > 4 {
        return Err(format!(
            "el cable personalizado «{id}» debe declarar entre 1 y 4 conectores"
        ));
    }
    if !finite(custom.cost_per_meter_eur)
        || !finite(custom.connector_cost_eur)
        || !(0.0..=1_000_000.0).contains(&custom.cost_per_meter_eur)
        || !(0.0..=1_000_000.0).contains(&custom.connector_cost_eur)
    {
        return Err(format!(
            "los costes del cable personalizado «{id}» deben ser no negativos"
        ));
    }
    if !finite(custom.diameter_mm)
        || !finite(custom.bend_radius_mm)
        || !finite(custom.weight_kg_per_m)
        || !(0.1..=100.0).contains(&custom.diameter_mm)
        || !(0.0..=10_000.0).contains(&custom.bend_radius_mm)
        || !(0.0..=100.0).contains(&custom.weight_kg_per_m)
    {
        return Err(format!(
            "dimensiones o peso inválidos en el cable personalizado «{id}»"
        ));
    }
    if !finite(custom.delay_ms)
        || !finite(custom.loss_percent)
        || !(0.0..=60_000.0).contains(&custom.delay_ms)
        || !(0.0..=100.0).contains(&custom.loss_percent)
        || custom.bandwidth_kbit > 1_000_000_000
    {
        return Err(format!(
            "parámetros de simulación inválidos en el cable personalizado «{id}»"
        ));
    }
    Ok(())
}

/// Puntos de la ruta física de un cable: extremo A, waypoints y extremo B.
///
/// Devuelve `None` si falta la posición de alguno de los equipos extremos.
pub fn cable_route(
    plan: &RealisticPlan,
    cable: &crate::protocol::LogicalCable,
    install: &CableInstall,
) -> Option<Vec<PlanPoint>> {
    let a = *plan.equipment.get(&cable.a.node)?;
    let b = *plan.equipment.get(&cable.b.node)?;
    let mut points = Vec::with_capacity(install.waypoints.len() + 2);
    points.push(a);
    points.extend(install.waypoints.iter().copied());
    points.push(b);
    Some(points)
}

/// Longitud en metros de una polilínea más la holgura vertical/de rack.
pub fn route_length_m(points: &[PlanPoint], slack_m: f64) -> f64 {
    let mut length = 0.0;
    for pair in points.windows(2) {
        length += (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
    }
    length + slack_m.max(0.0)
}

/// `true` si dos segmentos se cortan o se tocan.
pub fn segments_intersect(a: PlanPoint, b: PlanPoint, c: PlanPoint, d: PlanPoint) -> bool {
    fn cross(o: PlanPoint, a: PlanPoint, b: PlanPoint) -> f64 {
        (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
    }
    fn on_segment(a: PlanPoint, b: PlanPoint, p: PlanPoint) -> bool {
        p.x >= a.x.min(b.x) - 1e-9
            && p.x <= a.x.max(b.x) + 1e-9
            && p.y >= a.y.min(b.y) - 1e-9
            && p.y <= a.y.max(b.y) + 1e-9
    }
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    let eps = 1e-9;
    if ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
    {
        return true;
    }
    (d1.abs() <= eps && on_segment(c, d, a))
        || (d2.abs() <= eps && on_segment(c, d, b))
        || (d3.abs() <= eps && on_segment(a, b, c))
        || (d4.abs() <= eps && on_segment(a, b, d))
}

fn point_segment_distance(p: PlanPoint, a: PlanPoint, b: PlanPoint) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= f64::EPSILON {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    let proj = PlanPoint {
        x: a.x + t * dx,
        y: a.y + t * dy,
    };
    (p.x - proj.x).hypot(p.y - proj.y)
}

/// Paredes o tabiques que corta una ruta (devuelve `(id, etiqueta)`).
pub fn route_wall_crossings(plan: &RealisticPlan, points: &[PlanPoint]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for wall in &plan.walls {
        if !wall.kind.blocks_cables() {
            continue;
        }
        let hit = points
            .windows(2)
            .any(|seg| segments_intersect(seg[0], seg[1], wall.a, wall.b));
        if hit {
            out.push((wall.id.clone(), wall.label.clone()));
        }
    }
    out
}

/// Zonas de interferencia cuya área toca la ruta (devuelve `(id, etiqueta)`).
pub fn route_interference_zones(
    plan: &RealisticPlan,
    points: &[PlanPoint],
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for zone in &plan.interference {
        let hit = points
            .windows(2)
            .any(|seg| point_segment_distance(zone.center, seg[0], seg[1]) <= zone.radius_m + 1e-9);
        if hit {
            out.push((zone.id.clone(), zone.label.clone()));
        }
    }
    out
}

fn cable_label(
    logical: &crate::protocol::LogicalConfig,
    cable: &crate::protocol::LogicalCable,
) -> String {
    let name = |id: &str| -> String {
        logical
            .nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    format!(
        "{}:{} ↔ {}:{}",
        name(&cable.a.node),
        cable.a.port,
        name(&cable.b.node),
        cable.b.port
    )
}

fn segment_distance(a: PlanPoint, b: PlanPoint, c: PlanPoint, d: PlanPoint) -> f64 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    [
        point_segment_distance(a, c, d),
        point_segment_distance(b, c, d),
    ]
    .into_iter()
    .chain([
        point_segment_distance(c, a, b),
        point_segment_distance(d, a, b),
    ])
    .fold(f64::INFINITY, f64::min)
}

/// Medio recomendado por defecto según los conectores declarados en los puertos.
///
/// Devuelve `None` si ambos extremos declaran conectores que ningún medio del
/// catálogo puede unir. Sin conectores declarados usa UTP Cat6.
pub fn default_medium_for_connectors(
    a: Option<ConnectorKind>,
    b: Option<ConnectorKind>,
) -> Option<CableMedium> {
    if a.is_none() && b.is_none() {
        return Some(CableMedium::UtpCat6);
    }
    let order = [
        CableMedium::UtpCat6,
        CableMedium::UtpCat6a,
        CableMedium::UtpCat5e,
        CableMedium::FiberMultimode,
        CableMedium::FiberSinglemode,
        CableMedium::DacTwinax,
        CableMedium::SerialConsole,
    ];
    order.into_iter().find(|medium| {
        let connectors = cable_spec(*medium).connectors;
        a.is_none_or(|c| connectors.contains(&c)) && b.is_none_or(|c| connectors.contains(&c))
    })
}

/// Radio efectivo del codo formado por tres puntos consecutivos de la ruta.
///
/// Aproxima el radio de curvatura máximo que cabe en los dos tramos adyacentes
/// (sin contar holgura); `None` si los tramos son rectos o degenerados.
fn corner_radius_m(prev: PlanPoint, cur: PlanPoint, next: PlanPoint) -> Option<f64> {
    let v1 = PlanPoint {
        x: prev.x - cur.x,
        y: prev.y - cur.y,
    };
    let v2 = PlanPoint {
        x: next.x - cur.x,
        y: next.y - cur.y,
    };
    let l1 = v1.x.hypot(v1.y);
    let l2 = v2.x.hypot(v2.y);
    if l1 < 1e-6 || l2 < 1e-6 {
        return None;
    }
    let cos = ((v1.x * v2.x + v1.y * v2.y) / (l1 * l2)).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let turn = std::f64::consts::PI - angle;
    if turn <= 1e-4 || (std::f64::consts::PI - turn) <= 1e-4 {
        return None;
    }
    let tangent = l1.min(l2) / 2.0;
    Some(tangent / (turn / 2.0).tan())
}

/// Valida en vivo todos los cables del laboratorio realista.
///
/// Genera alertas por distancia máxima excedida, cruce de paredes/tabiques,
/// proximidad a zonas de interferencia, conectores o velocidades de
/// transceptor incompatibles, codos más cerrados que el radio de curvatura,
/// saturación de bandejas y proximidad a líneas eléctricas. Un cable sin
/// posición de algún extremo produce un aviso y no se evalúa geométricamente.
pub fn validate_realistic(logical: &crate::protocol::LogicalConfig) -> Vec<CableAlert> {
    let plan = &logical.realistic;
    let mut alerts = Vec::new();
    let routes: std::collections::HashMap<String, Vec<PlanPoint>> = logical
        .cables
        .iter()
        .filter_map(|cable| {
            let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
            cable_route(plan, cable, &install).map(|route| (cable.id.clone(), route))
        })
        .collect();
    let mut tray_alerts: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();

    for cable in &logical.cables {
        let label = cable_label(logical, cable);
        let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
        let spec = effective_spec(&install);
        let Some(route) = cable_route(plan, cable, &install) else {
            alerts.push(CableAlert {
                cable_id: cable.id.clone(),
                cable_label: label,
                severity: AlertSeverity::Warning,
                kind: AlertKind::MissingPosition,
                message: "Falta la posición de un equipo en el plano; no se puede medir la ruta."
                    .into(),
            });
            continue;
        };
        let length = route_length_m(&route, install.slack_m);
        if length > spec.max_distance_m + 1e-9 {
            alerts.push(CableAlert {
                cable_id: cable.id.clone(),
                cable_label: label.clone(),
                severity: AlertSeverity::Error,
                kind: AlertKind::ExceedsMaxDistance,
                message: format!(
                    "{} supera la distancia máxima de {} para {} (máx. {}).",
                    format_meters(length),
                    format_meters(spec.max_distance_m),
                    spec.label,
                    format_meters(spec.max_distance_m)
                ),
            });
        }
        for (_, wall_label) in route_wall_crossings(plan, &route) {
            alerts.push(CableAlert {
                cable_id: cable.id.clone(),
                cable_label: label.clone(),
                severity: AlertSeverity::Error,
                kind: AlertKind::CrossesWall,
                message: format!(
                    "La ruta cruza «{wall_label}»; añade una puerta, bandeja o puntos de ruta alternativos."
                ),
            });
        }
        if spec.emi_resistance != EmiResistance::High {
            for (_, zone_label) in route_interference_zones(plan, &route) {
                alerts.push(CableAlert {
                    cable_id: cable.id.clone(),
                    cable_label: label.clone(),
                    severity: AlertSeverity::Warning,
                    kind: AlertKind::NearInterference,
                    message: format!(
                        "La ruta pasa junto a la fuente de interferencias «{zone_label}» y {} tiene resistencia EMI {}.",
                        spec.label,
                        spec.emi_resistance.label().to_lowercase()
                    ),
                });
            }
            for wall in &plan.walls {
                if wall.kind != PlanWallKind::PowerLine {
                    continue;
                }
                let near = route
                    .windows(2)
                    .any(|seg| segment_distance(seg[0], seg[1], wall.a, wall.b) <= 0.2 + 1e-9);
                if near {
                    alerts.push(CableAlert {
                        cable_id: cable.id.clone(),
                        cable_label: label.clone(),
                        severity: AlertSeverity::Warning,
                        kind: AlertKind::NearPowerLine,
                        message: format!(
                            "La ruta discurre a menos de 20 cm de la línea eléctrica «{}» y {} no está apantallado.",
                            wall.label, spec.label
                        ),
                    });
                }
            }
        }
        let min_bend_m = spec.bend_radius_mm / 1000.0;
        if min_bend_m > 0.0 {
            for win in route.windows(3) {
                if let Some(radius) = corner_radius_m(win[0], win[1], win[2]) {
                    if radius + 1e-9 < min_bend_m {
                        alerts.push(CableAlert {
                            cable_id: cable.id.clone(),
                            cable_label: label.clone(),
                            severity: AlertSeverity::Error,
                            kind: AlertKind::BendTooSharp,
                            message: format!(
                                "Codo demasiado cerrado para {}: radio aproximado {:.0} mm, mínimo {:.0} mm. Añade un punto intermedio o suaviza el giro.",
                                spec.label,
                                radius * 1000.0,
                                spec.bend_radius_mm
                            ),
                        });
                        break;
                    }
                }
            }
        }
        for wall in &plan.walls {
            if wall.kind != PlanWallKind::CableTray || wall.capacity == 0 {
                continue;
            }
            let key = (cable.id.clone(), wall.id.clone());
            if tray_alerts.contains(&key) {
                continue;
            }
            let users: Vec<&String> = routes
                .iter()
                .filter(|(_, r)| {
                    r.windows(2).any(|seg| {
                        segments_intersect(seg[0], seg[1], wall.a, wall.b)
                            || segment_distance(seg[0], seg[1], wall.a, wall.b) <= 0.05
                    })
                })
                .map(|(id, _)| id)
                .collect();
            if users.len() as u32 > wall.capacity && users.contains(&&cable.id) {
                tray_alerts.insert(key);
                alerts.push(CableAlert {
                    cable_id: cable.id.clone(),
                    cable_label: label.clone(),
                    severity: AlertSeverity::Error,
                    kind: AlertKind::TrayOverflow,
                    message: format!(
                        "La bandeja «{}» admite {} cable(s) y transporta {}; amplía la capacidad o reparte las rutas.",
                        wall.label,
                        wall.capacity,
                        users.len()
                    ),
                });
            }
        }
        for endpoint in [&cable.a, &cable.b] {
            let Some(port) = logical
                .nodes
                .iter()
                .find(|node| node.id == endpoint.node)
                .and_then(|node| node.ports.iter().find(|port| port.id == endpoint.port))
            else {
                continue;
            };
            if let Some(connector) = port.connector {
                if !spec.connectors.contains(&connector) {
                    alerts.push(CableAlert {
                        cable_id: cable.id.clone(),
                        cable_label: label.clone(),
                        severity: AlertSeverity::Error,
                        kind: AlertKind::ConnectorMismatch,
                        message: format!(
                            "El puerto {}:{} usa {} y no es compatible con {} (requiere {}).",
                            endpoint.node,
                            endpoint.port,
                            connector.label(),
                            spec.label,
                            spec.connector_label
                        ),
                    });
                } else if spec.min_connector_speed_mbps > 0
                    && connector_max_speed_mbps(connector) < spec.min_connector_speed_mbps
                {
                    alerts.push(CableAlert {
                        cable_id: cable.id.clone(),
                        cable_label: label.clone(),
                        severity: AlertSeverity::Error,
                        kind: AlertKind::ConnectorSpeedMismatch,
                        message: format!(
                            "El puerto {}:{} usa {} (máx. {} Mbps) y {} exige al menos {} Mbps; usa SFP+ o un medio más lento.",
                            endpoint.node,
                            endpoint.port,
                            connector.label(),
                            connector_max_speed_mbps(connector),
                            spec.label,
                            spec.min_connector_speed_mbps
                        ),
                    });
                }
            }
        }
    }
    alerts
}

/// Evaluación física de un enlace del laboratorio realista.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LinkEvaluation {
    pub cable_id: String,
    pub state: LinkState,
    pub length_m: Option<f64>,
    pub bandwidth_kbit: u64,
    /// Retardo base del medio más el retardo por longitud del cable.
    pub delay_ms: f64,
    /// Jitter añadido por interferencias o líneas eléctricas.
    pub jitter_ms: f64,
    /// Pérdida base más penalizaciones; 100 % cuando el enlace está caído.
    pub loss_percent: f64,
    pub blocking_errors: Vec<String>,
    pub degradations: Vec<String>,
}

/// Estima el retardo adicional de propagación/relación longitud-retardo.
pub const LINK_DELAY_MS_PER_M: f64 = 0.005;

/// Evalúa todos los enlaces del laboratorio con una sola pasada de alertas.
pub fn evaluate_links(logical: &crate::protocol::LogicalConfig) -> Vec<LinkEvaluation> {
    let alerts = validate_realistic(logical);
    logical
        .cables
        .iter()
        .map(|cable| {
            let mine: Vec<&CableAlert> = alerts
                .iter()
                .filter(|alert| alert.cable_id == cable.id)
                .collect();
            evaluate_link_with_alerts(logical, cable, &mine)
        })
        .collect()
}

/// Evalúa el estado físico (`Ok`/`Degraded`/`Down`) de un cable concreto.
pub fn evaluate_link(
    logical: &crate::protocol::LogicalConfig,
    cable: &crate::protocol::LogicalCable,
) -> LinkEvaluation {
    let alerts = validate_realistic(logical);
    let mine: Vec<&CableAlert> = alerts
        .iter()
        .filter(|alert| alert.cable_id == cable.id)
        .collect();
    evaluate_link_with_alerts(logical, cable, &mine)
}

fn evaluate_link_with_alerts(
    logical: &crate::protocol::LogicalConfig,
    cable: &crate::protocol::LogicalCable,
    alerts: &[&CableAlert],
) -> LinkEvaluation {
    let plan = &logical.realistic;
    let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
    let spec = effective_spec(&install);
    let mut blocking_errors = Vec::new();
    let mut degradations = Vec::new();
    for alert in alerts {
        match alert.severity {
            AlertSeverity::Error => blocking_errors.push(alert.message.clone()),
            AlertSeverity::Warning => {
                if alert.kind != AlertKind::MissingPosition {
                    degradations.push(alert.message.clone());
                }
            }
        }
    }
    let route = cable_route(plan, cable, &install);
    if route.is_none() && blocking_errors.is_empty() {
        blocking_errors.push("Falta la posición de un extremo; no hay ruta física.".into());
    }
    if !blocking_errors.is_empty() || route.is_none() {
        return LinkEvaluation {
            cable_id: cable.id.clone(),
            state: LinkState::Down,
            length_m: route.as_ref().map(|r| route_length_m(r, install.slack_m)),
            bandwidth_kbit: spec.bandwidth_kbit,
            delay_ms: 0.0,
            jitter_ms: 0.0,
            loss_percent: 100.0,
            blocking_errors,
            degradations,
        };
    }
    let route = route.unwrap_or_default();
    let length_m = route_length_m(&route, install.slack_m);
    let mut delay_ms = spec.delay_ms + length_m * LINK_DELAY_MS_PER_M;
    let mut loss_percent = spec.loss_percent;
    let mut jitter_ms = 0.0;
    let emi_count = alerts
        .iter()
        .filter(|alert| alert.kind == AlertKind::NearInterference)
        .count();
    let power_count = alerts
        .iter()
        .filter(|alert| alert.kind == AlertKind::NearPowerLine)
        .count();
    if emi_count > 0 {
        let (loss, jitter) = match spec.emi_resistance {
            EmiResistance::Low => (2.0, 1.5),
            EmiResistance::Medium => (0.8, 0.5),
            EmiResistance::High => (0.0, 0.0),
        };
        loss_percent += loss * emi_count as f64;
        jitter_ms += jitter * emi_count as f64;
        delay_ms *= 1.0 + 0.05 * emi_count as f64;
    }
    if power_count > 0 {
        let (loss, jitter) = match spec.emi_resistance {
            EmiResistance::Low => (1.5, 1.0),
            EmiResistance::Medium => (0.5, 0.3),
            EmiResistance::High => (0.0, 0.0),
        };
        loss_percent += loss * power_count as f64;
        jitter_ms += jitter * power_count as f64;
    }
    loss_percent = loss_percent.min(99.0);
    let degraded = loss_percent > spec.loss_percent + 1e-9 || jitter_ms > 1e-9;
    LinkEvaluation {
        cable_id: cable.id.clone(),
        state: if degraded {
            LinkState::Degraded
        } else {
            LinkState::Ok
        },
        length_m: Some(length_m),
        bandwidth_kbit: spec.bandwidth_kbit,
        delay_ms,
        jitter_ms,
        loss_percent,
        blocking_errors,
        degradations,
    }
}

/// Argumentos `tc qdisc replace ... netem` efectivos según la evaluación del
/// enlace. Un enlace caído aplica pérdida del 100 % (sin tráfico útil).
pub fn link_shaping_args(eval: &LinkEvaluation) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "qdisc".into(),
        "replace".into(),
        "root".into(),
        "netem".into(),
    ];
    if eval.state == LinkState::Down {
        args.push("loss".into());
        args.push("100.00%".into());
        return args;
    }
    if eval.bandwidth_kbit > 0 {
        args.push("rate".into());
        args.push(format!("{}kbit", eval.bandwidth_kbit));
    }
    if eval.delay_ms > 0.0 {
        args.push("delay".into());
        args.push(format!("{:.2}ms", eval.delay_ms));
        if eval.jitter_ms > 0.0 {
            args.push(format!("{:.2}ms", eval.jitter_ms));
        }
    }
    if eval.loss_percent > 0.0 {
        args.push("loss".into());
        args.push(format!("{:.2}%", eval.loss_percent));
    }
    args
}

/// Resumen legible de la simulación efectiva de un enlace.
pub fn simulation_summary_for_eval(eval: &LinkEvaluation) -> String {
    if eval.state == LinkState::Down {
        format!("{} · sin tráfico (loss 100 %)", eval.state.label())
    } else if eval.state == LinkState::Degraded {
        format!(
            "{} · rate {} kbit/s · delay {:.2} ms (jitter {:.2} ms) · loss {:.2} %",
            eval.state.label(),
            eval.bandwidth_kbit,
            eval.delay_ms,
            eval.jitter_ms,
            eval.loss_percent
        )
    } else {
        format!(
            "{} · rate {} kbit/s · delay {:.2} ms · loss {:.2} %",
            eval.state.label(),
            eval.bandwidth_kbit,
            eval.delay_ms,
            eval.loss_percent
        )
    }
}

/// Calcula el presupuesto (BOM): metros y conectores por medio, costos de
/// cables y equipos editables, descuento, mano de obra, impuestos y total.
pub fn calculate_bom(logical: &crate::protocol::LogicalConfig) -> Bom {
    let plan = &logical.realistic;
    struct Group {
        medium: CableMedium,
        label: String,
        count: usize,
        meters: f64,
        cost_m: f64,
        cost_c: f64,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut cable_count = 0usize;
    let mut connector_count = 0usize;
    let mut cable_total_eur = 0.0;
    let mut connector_total_eur = 0.0;
    let waste_multiplier = 1.0 + plan.cable_waste_percent / 100.0;
    for cable in &logical.cables {
        let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
        let spec = effective_spec(&install);
        let meters = cable_route(plan, cable, &install)
            .map(|route| route_length_m(&route, install.slack_m))
            .unwrap_or(0.0);
        let cables = 1usize;
        let connectors = 2usize;
        let cable_cost = meters * waste_multiplier * spec.cost_per_meter_eur;
        let connector_cost = connectors as f64 * spec.connector_cost_eur;
        cable_count += cables;
        connector_count += connectors;
        cable_total_eur += cable_cost;
        connector_total_eur += connector_cost;
        if let Some(group) = groups
            .iter_mut()
            .find(|g| g.label == spec.label && g.medium == install.medium)
        {
            group.count += 1;
            group.meters += meters;
        } else {
            groups.push(Group {
                medium: install.medium,
                label: spec.label,
                count: 1,
                meters,
                cost_m: spec.cost_per_meter_eur,
                cost_c: spec.connector_cost_eur,
            });
        }
    }
    let lines: Vec<BomLine> = groups
        .into_iter()
        .map(|group| {
            let connectors = group.count * 2;
            let billed_meters = group.meters * waste_multiplier;
            let cable_cost = billed_meters * group.cost_m;
            let connector_cost = connectors as f64 * group.cost_c;
            BomLine {
                medium: group.medium,
                label: group.label,
                cable_count: group.count,
                meters: group.meters,
                billed_meters,
                connector_count: connectors,
                cable_cost_eur: cable_cost,
                connector_cost_eur: connector_cost,
                total_eur: cable_cost + connector_cost,
            }
        })
        .collect();
    let equipment: Vec<BomEquipmentLine> = logical
        .nodes
        .iter()
        .map(|node| BomEquipmentLine {
            node_id: node.id.clone(),
            name: node.name.clone(),
            cost_eur: plan.equipment_costs.get(&node.id).copied().unwrap_or(0.0),
        })
        .collect();
    let equipment_total_eur: f64 = equipment.iter().map(|line| line.cost_eur).sum();
    let base_materials_eur = cable_total_eur + connector_total_eur + equipment_total_eur;
    let margin_eur = base_materials_eur * plan.margin_percent / 100.0;
    let materials_total_eur = base_materials_eur + margin_eur;
    let discount_eur = materials_total_eur * plan.discount_percent / 100.0;
    let labor_cost_eur = plan.labor_hours * plan.labor_rate_eur;
    let tax_base_eur = (materials_total_eur - discount_eur + labor_cost_eur).max(0.0);
    let tax_eur = tax_base_eur * plan.tax_percent / 100.0;
    Bom {
        lines,
        equipment,
        cable_count,
        connector_count,
        cable_total_eur,
        connector_total_eur,
        equipment_total_eur,
        cable_waste_percent: plan.cable_waste_percent,
        margin_percent: plan.margin_percent,
        margin_eur,
        materials_total_eur,
        labor_hours: plan.labor_hours,
        labor_rate_eur: plan.labor_rate_eur,
        labor_cost_eur,
        discount_percent: plan.discount_percent,
        discount_eur,
        tax_percent: plan.tax_percent,
        tax_base_eur,
        tax_eur,
        total_eur: tax_base_eur + tax_eur,
    }
}

/// Formatea un número con dos decimales y coma decimal (estilo español).
pub fn number_es(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}

fn csv_field(value: &str) -> String {
    if value.contains(';') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Serializa el presupuesto en CSV (separador `;`, decimales con coma).
pub fn budget_csv(lab_name: &str, bom: &Bom) -> String {
    let mut out = String::new();
    out.push_str(&format!("Laboratorio;{}\n", csv_field(lab_name)));
    out.push_str("Moneda;EUR\n\n");
    out.push_str(
        "Tipo;Metros;Cables;Conectores;Metros con desperdicio;Coste cable (EUR);Coste conectores (EUR);Total (EUR)\n",
    );
    for line in &bom.lines {
        out.push_str(&format!(
            "{};{};{};{};{};{};{};{}\n",
            csv_field(&line.label),
            number_es(line.meters),
            line.cable_count,
            line.connector_count,
            number_es(line.billed_meters),
            number_es(line.cable_cost_eur),
            number_es(line.connector_cost_eur),
            number_es(line.total_eur)
        ));
    }
    out.push_str(&format!(
        "\nTotales cables;{};{};{};{};{};{};{}\n",
        number_es(bom.lines.iter().map(|l| l.meters).sum()),
        bom.cable_count,
        bom.connector_count,
        number_es(bom.lines.iter().map(|l| l.billed_meters).sum::<f64>()),
        number_es(bom.cable_total_eur),
        number_es(bom.connector_total_eur),
        number_es(bom.cable_total_eur + bom.connector_total_eur)
    ));
    out.push_str("\nEquipo;Cantidad;Coste unitario (EUR);Coste total (EUR)\n");
    for item in &bom.equipment {
        out.push_str(&format!(
            "{};1;{};{}\n",
            csv_field(&item.name),
            number_es(item.cost_eur),
            number_es(item.cost_eur)
        ));
    }
    out.push_str(&format!(
        "\nTotal cables;{}\nTotal conectores;{}\nTotal equipos;{}\nDesperdicio de cable ({} %);-\n\
         Margen comercial ({} %);{}\nMateriales;{}\n\
         Descuento ({} %);-{}\nMano de obra ({} h × {} €/h);{}\nBase imponible;{}\n\
         Impuesto ({} %);{}\nTOTAL;{}\n",
        number_es(bom.cable_total_eur),
        number_es(bom.connector_total_eur),
        number_es(bom.equipment_total_eur),
        number_es(bom.cable_waste_percent),
        number_es(bom.margin_percent),
        number_es(bom.margin_eur),
        number_es(bom.materials_total_eur),
        number_es(bom.discount_percent),
        number_es(bom.discount_eur),
        number_es(bom.labor_hours),
        number_es(bom.labor_rate_eur),
        number_es(bom.labor_cost_eur),
        number_es(bom.tax_base_eur),
        number_es(bom.tax_percent),
        number_es(bom.tax_eur),
        number_es(bom.total_eur)
    ));
    out
}

/// Serializa el presupuesto en Markdown legible.
pub fn budget_markdown(lab_name: &str, bom: &Bom) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Presupuesto — {lab_name}\n\n"));
    out.push_str("Moneda: EUR\n\n");
    out.push_str("## Cables y conectores\n\n");
    out.push_str(
        "| Medio | Metros | Cables | Conectores | Metros con desperdicio | Coste cable | Coste conectores | Total |\n",
    );
    out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|\n");
    for line in &bom.lines {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            line.label,
            number_es(line.meters),
            line.cable_count,
            line.connector_count,
            number_es(line.billed_meters),
            format_eur(line.cable_cost_eur),
            format_eur(line.connector_cost_eur),
            format_eur(line.total_eur)
        ));
    }
    out.push_str(&format!(
        "| **Totales** | **{}** | **{}** | **{}** | **{}** | **{}** | **{}** | **{}** |\n\n",
        number_es(bom.lines.iter().map(|l| l.meters).sum::<f64>()),
        bom.cable_count,
        bom.connector_count,
        number_es(bom.lines.iter().map(|l| l.billed_meters).sum::<f64>()),
        format_eur(bom.cable_total_eur),
        format_eur(bom.connector_total_eur),
        format_eur(bom.cable_total_eur + bom.connector_total_eur)
    ));
    out.push_str("## Equipos\n\n");
    out.push_str("| Equipo | Coste |\n|---|---:|\n");
    for item in &bom.equipment {
        out.push_str(&format!(
            "| {} | {} |\n",
            item.name,
            format_eur(item.cost_eur)
        ));
    }
    out.push_str(&format!(
        "\n**Total equipos:** {}\n\n## Resumen económico\n\n\
         | Concepto | Importe |\n|---|---:|\n\
         | Desperdicio de cable ({} %) | incluido en cables |\n\
         | Margen comercial ({} %) | {} |\n\
         | Materiales | {} |\n\
         | Descuento ({} %) | -{} |\n\
         | Mano de obra ({} h × {}/h) | {} |\n\
         | Base imponible | {} |\n\
         | Impuesto ({} %) | {} |\n\
         | **TOTAL:** | **{}** |\n",
        format_eur(bom.equipment_total_eur),
        number_es(bom.cable_waste_percent),
        number_es(bom.margin_percent),
        format_eur(bom.margin_eur),
        format_eur(bom.materials_total_eur),
        number_es(bom.discount_percent),
        format_eur(bom.discount_eur),
        number_es(bom.labor_hours),
        format_eur(bom.labor_rate_eur),
        format_eur(bom.labor_cost_eur),
        format_eur(bom.tax_base_eur),
        number_es(bom.tax_percent),
        format_eur(bom.tax_eur),
        format_eur(bom.total_eur)
    ));
    out
}

/// Documento JSON autodescriptivo del presupuesto.
pub fn budget_json(lab_name: &str, bom: &Bom) -> serde_json::Value {
    serde_json::json!({
        "format": "netlab-budget",
        "version": 1,
        "generated_at": crate::protocol::now_secs(),
        "lab": lab_name,
        "currency": "EUR",
        "lines": serde_json::to_value(&bom.lines).unwrap_or_default(),
        "equipment": serde_json::to_value(&bom.equipment).unwrap_or_default(),
        "cable_count": bom.cable_count,
        "connector_count": bom.connector_count,
        "cable_total_eur": bom.cable_total_eur,
        "connector_total_eur": bom.connector_total_eur,
        "equipment_total_eur": bom.equipment_total_eur,
        "cable_waste_percent": bom.cable_waste_percent,
        "margin_percent": bom.margin_percent,
        "margin_eur": bom.margin_eur,
        "materials_total_eur": bom.materials_total_eur,
        "labor_hours": bom.labor_hours,
        "labor_rate_eur": bom.labor_rate_eur,
        "labor_cost_eur": bom.labor_cost_eur,
        "discount_percent": bom.discount_percent,
        "discount_eur": bom.discount_eur,
        "tax_percent": bom.tax_percent,
        "tax_base_eur": bom.tax_base_eur,
        "tax_eur": bom.tax_eur,
        "total_eur": bom.total_eur,
    })
}

/// Calcula puntos de paso automáticos que rodean paredes y tabiques.
///
/// Usa una rejilla adaptada al tamaño de la sala (como máximo ~80×80 celdas),
/// prefiere atravesar puertas (menor coste), evita zonas EMI y líneas
/// eléctricas cuando el cobre es sensible y suaviza los codos en fibra.
/// Devuelve una lista vacía si no hay ruta posible o si ambos extremos ya
/// están en la misma celda.
pub fn auto_route_waypoints(
    plan: &RealisticPlan,
    from: PlanPoint,
    to: PlanPoint,
) -> Vec<PlanPoint> {
    auto_route_waypoints_for(plan, from, to, Some(CableMedium::UtpCat6))
}

/// Variante de [`auto_route_waypoints`] que tiene en cuenta el medio del cable
/// (inmunidad EMI y suavizado de codos para fibra).
pub fn auto_route_waypoints_for(
    plan: &RealisticPlan,
    from: PlanPoint,
    to: PlanPoint,
    medium: Option<CableMedium>,
) -> Vec<PlanPoint> {
    let walls: Vec<(PlanPoint, PlanPoint)> = plan
        .walls
        .iter()
        .filter(|w| w.kind.blocks_cables())
        .map(|w| (w.a, w.b))
        .collect();
    let blocked = |a: PlanPoint, b: PlanPoint| {
        walls
            .iter()
            .any(|(wa, wb)| segments_intersect(a, b, *wa, *wb))
    };
    let cell = plan
        .scale_m_per_cell
        .max(plan.room_width_m / 80.0)
        .max(plan.room_height_m / 80.0)
        .max(0.25);
    let cols = ((plan.room_width_m / cell).ceil() as usize + 1).clamp(2, 82);
    let rows = ((plan.room_height_m / cell).ceil() as usize + 1).clamp(2, 82);
    let grid_point = |c: usize, r: usize| PlanPoint {
        x: (c as f64 * cell).min(plan.room_width_m),
        y: (r as f64 * cell).min(plan.room_height_m),
    };
    let to_cell = |p: PlanPoint| -> (usize, usize) {
        (
            ((p.x / cell).round() as isize).clamp(0, cols as isize - 1) as usize,
            ((p.y / cell).round() as isize).clamp(0, rows as isize - 1) as usize,
        )
    };
    let (sc, sr) = to_cell(from);
    let (tc, tr) = to_cell(to);
    if (sc, sr) == (tc, tr) {
        return Vec::new();
    }

    let emi_resistance = medium
        .map(|m| cable_spec(m).emi_resistance)
        .unwrap_or(EmiResistance::Medium);
    let is_fiber = medium.is_some_and(|m| {
        matches!(
            m,
            CableMedium::FiberMultimode | CableMedium::FiberSinglemode
        )
    });
    let doors: Vec<(PlanPoint, PlanPoint)> = plan
        .walls
        .iter()
        .filter(|w| w.kind == PlanWallKind::Door)
        .map(|w| (w.a, w.b))
        .collect();
    let clearances = cell * 0.75;
    // Factor de coste por recorrer cada celda: puertas baratas, EMI y potencia
    // caras para medios sensibles, y ligera preferencia por no rozar paredes.
    let point_factor = |p: PlanPoint| -> f64 {
        let mut factor = 1.0f64;
        if doors
            .iter()
            .any(|(a, b)| point_segment_distance(p, *a, *b) <= clearances + 0.35)
        {
            factor = 0.55;
        }
        if emi_resistance != EmiResistance::High {
            let emi_weight = match emi_resistance {
                EmiResistance::Low => 4.5,
                EmiResistance::Medium => 2.5,
                EmiResistance::High => 0.0,
            };
            for zone in &plan.interference {
                let dist = point_segment_distance(zone.center, p, p);
                if dist <= zone.radius_m + cell * 0.5 {
                    factor += emi_weight;
                }
            }
            for wall in &plan.walls {
                if wall.kind != PlanWallKind::PowerLine {
                    continue;
                }
                if segment_distance(p, p, wall.a, wall.b) <= clearances + 0.2 {
                    factor += 2.5;
                }
            }
        }
        if plan
            .walls
            .iter()
            .any(|w| w.kind.blocks_cables() && segment_distance(p, p, w.a, w.b) <= cell * 0.45)
        {
            factor += 0.25;
        }
        factor
    };

    let idx = |c: usize, r: usize| r * cols + c;
    let total = cols * rows;
    let mut dist = vec![u64::MAX; total];
    let mut prev = vec![usize::MAX; total];
    let mut heap = std::collections::BinaryHeap::new();
    let start = idx(sc, sr);
    let goal = idx(tc, tr);
    dist[start] = 0;
    heap.push(std::cmp::Reverse((0u64, 0u64, start)));
    let heuristic = |c: usize, r: usize| -> u64 {
        let dx = c.abs_diff(tc) as f64;
        let dy = r.abs_diff(tr) as f64;
        // Admisible: distancia euclídea en metros por el coste mínimo posible
        // por metro (0,5 al atravesar una puerta con descuento).
        ((dx * dx + dy * dy).sqrt() * cell * 1000.0 * 0.5) as u64
    };
    let dirs: [(isize, isize); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    while let Some(std::cmp::Reverse((_estimate, cost, current))) = heap.pop() {
        if cost > dist[current] {
            continue;
        }
        if current == goal {
            break;
        }
        let c = current % cols;
        let r = current / cols;
        let cur_p = grid_point(c, r);
        for (dc, dr) in dirs {
            let nc = c as isize + dc;
            let nr = r as isize + dr;
            if nc < 0 || nr < 0 || nc >= cols as isize || nr >= rows as isize {
                continue;
            }
            let (nc, nr) = (nc as usize, nr as usize);
            let np = grid_point(nc, nr);
            if blocked(cur_p, np) {
                continue;
            }
            let mid = PlanPoint {
                x: (cur_p.x + np.x) / 2.0,
                y: (cur_p.y + np.y) / 2.0,
            };
            let step = (cur_p.x - np.x).hypot(cur_p.y - np.y);
            let factor = 0.5 * (point_factor(mid) + point_factor(np));
            let next_cost = cost + (step * 1000.0 * factor).round() as u64;
            let ni = idx(nc, nr);
            if next_cost < dist[ni] {
                dist[ni] = next_cost;
                prev[ni] = current;
                heap.push(std::cmp::Reverse((
                    next_cost + heuristic(nc, nr),
                    next_cost,
                    ni,
                )));
            }
        }
    }
    if prev[goal] == usize::MAX && goal != start {
        return Vec::new();
    }
    let mut cells = Vec::new();
    let mut cur = goal;
    loop {
        cells.push(cur);
        if cur == start {
            break;
        }
        cur = prev[cur];
        if cur == usize::MAX {
            return Vec::new();
        }
    }
    cells.reverse();
    let mut pts: Vec<PlanPoint> = cells
        .iter()
        .map(|i| grid_point(i % cols, i / cols))
        .collect();
    pts[0] = from;
    if let Some(last) = pts.last_mut() {
        *last = to;
    }
    // Elimina puntos duplicados y vértices colineales.
    let mut simplified: Vec<PlanPoint> = Vec::new();
    for p in pts {
        if let Some(last) = simplified.last() {
            if (last.x - p.x).abs() < 1e-9 && (last.y - p.y).abs() < 1e-9 {
                continue;
            }
        }
        while simplified.len() >= 2 {
            let a = simplified[simplified.len() - 2];
            let b = *simplified.last().unwrap();
            let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            if cross.abs() < 1e-7 {
                simplified.pop();
            } else {
                break;
            }
        }
        simplified.push(p);
    }
    let route = if is_fiber {
        // Chaikin selectivo en los codos para respetar el radio de curvatura
        // de la fibra sin alejar la ruta del pasillo encontrado.
        let bend_m = (cable_spec(CableMedium::FiberMultimode).bend_radius_mm / 1000.0).max(0.03);
        let mut smooth = vec![simplified[0]];
        for win in simplified.windows(3) {
            let (prev, cur, next) = (win[0], win[1], win[2]);
            let d1 = (cur.x - prev.x).hypot(cur.y - prev.y);
            let d2 = (next.x - cur.x).hypot(next.y - cur.y);
            let cut = (d1.min(d2) * 0.3).min((bend_m * 6.0).max(0.15));
            if d1 > 1e-6 && d2 > 1e-6 && cut > 1e-6 {
                smooth.push(PlanPoint {
                    x: cur.x + (prev.x - cur.x) / d1 * cut,
                    y: cur.y + (prev.y - cur.y) / d1 * cut,
                });
                smooth.push(PlanPoint {
                    x: cur.x + (next.x - cur.x) / d2 * cut,
                    y: cur.y + (next.y - cur.y) / d2 * cut,
                });
            } else {
                smooth.push(cur);
            }
        }
        if let Some(last) = simplified.last() {
            smooth.push(*last);
        }
        smooth
    } else {
        simplified
    };
    if route.len() <= 2 {
        Vec::new()
    } else {
        route[1..route.len() - 1].to_vec()
    }
}

/// Argumentos base de `tc qdisc replace ... netem` para simular un cable
/// realista sin geometría (compatibilidad y pruebas del catálogo).
#[allow(dead_code)]
pub fn simulation_qdisc_args(install: &CableInstall) -> Vec<String> {
    let spec = effective_spec(install);
    let mut args: Vec<String> = vec![
        "qdisc".into(),
        "replace".into(),
        "root".into(),
        "netem".into(),
    ];
    if spec.bandwidth_kbit > 0 {
        args.push("rate".into());
        args.push(format!("{}kbit", spec.bandwidth_kbit));
    }
    if spec.delay_ms > 0.0 {
        args.push("delay".into());
        args.push(format!("{:.2}ms", spec.delay_ms));
    }
    if spec.loss_percent > 0.0 {
        args.push("loss".into());
        args.push(format!("{:.2}%", spec.loss_percent));
    }
    args
}

/// Resumen legible de la simulación de un medio (para la UI y documentación).
pub fn simulation_summary(install: &CableInstall) -> String {
    let spec = effective_spec(install);
    format!(
        "rate {} kbit/s · delay {:.2} ms · loss {:.2} %",
        spec.bandwidth_kbit, spec.delay_ms, spec.loss_percent
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Genera un plano SVG autocontenido con sala, paredes, EMI, equipos y rutas.
pub fn plan_svg(lab_name: &str, logical: &crate::protocol::LogicalConfig) -> String {
    let plan = &logical.realistic;
    let room_w = plan.room_width_m.max(1.0);
    let room_h = plan.room_height_m.max(1.0);
    let scale = (1200.0 / room_w).min(800.0 / room_h).min(60.0);
    let pad = 48.0;
    let width = room_w * scale + pad * 2.0;
    let height = room_h * scale + pad * 2.0 + 70.0;
    let px = |p: PlanPoint| -> (f64, f64) { (pad + p.x * scale, pad + p.y * scale) };
    let mut out = String::new();
    out.push_str(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.0} {height:.0}\">\n"
    ));
    out.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{width:.0}\" height=\"{height:.0}\" fill=\"#f8fafc\"/>\n"
    ));
    out.push_str(&format!(
        "<text x=\"{:.1}\" y=\"24\" font-family=\"sans-serif\" font-size=\"16\" font-weight=\"bold\" fill=\"#0f172a\">Plano 2D — {}</text>\n",
        pad,
        xml_escape(lab_name)
    ));
    out.push_str(&format!(
        "<text x=\"{:.1}\" y=\"42\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#64748b\">Sala {} × {} m · escala {} m/celda</text>\n",
        pad,
        room_w,
        room_h,
        plan.scale_m_per_cell
    ));
    let (rx, ry) = px(PlanPoint { x: 0.0, y: 0.0 });
    out.push_str(&format!(
        "<rect x=\"{rx:.1}\" y=\"{ry:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"#ffffff\" stroke=\"#334155\" stroke-width=\"2\"/>\n",
        room_w * scale,
        room_h * scale
    ));
    for zone in &plan.interference {
        let (cx, cy) = px(zone.center);
        out.push_str(&format!(
            "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{:.1}\" fill=\"#f9731622\" stroke=\"#ea580c\" stroke-dasharray=\"4 3\"/>\n",
            zone.radius_m * scale
        ));
        out.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"10\" fill=\"#c2410c\">{}</text>\n",
            cy - zone.radius_m * scale - 4.0,
            xml_escape(&zone.label)
        ));
    }
    for wall in &plan.walls {
        let (ax, ay) = px(wall.a);
        let (bx, by) = px(wall.b);
        let (color, width, dash) = match wall.kind {
            PlanWallKind::Wall => ("#1e293b", 4.0, ""),
            PlanWallKind::Partition => ("#475569", 2.5, ""),
            PlanWallKind::Door => ("#16a34a", 3.0, "stroke-dasharray=\"6 4\""),
            PlanWallKind::CableTray => ("#2563eb", 3.0, "stroke-dasharray=\"10 4\""),
            PlanWallKind::PowerLine => ("#dc2626", 2.0, "stroke-dasharray=\"3 3\""),
        };
        out.push_str(&format!(
            "<line x1=\"{ax:.1}\" y1=\"{ay:.1}\" x2=\"{bx:.1}\" y2=\"{by:.1}\" stroke=\"{color}\" stroke-width=\"{width}\" {dash}/>\n"
        ));
        if !wall.label.trim().is_empty() {
            out.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"10\" fill=\"{color}\">{}</text>\n",
                (ax + bx) / 2.0,
                (ay + by) / 2.0 - 4.0,
                xml_escape(&wall.label)
            ));
        }
    }
    let alerts = validate_realistic(logical);
    for cable in &logical.cables {
        let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
        let Some(route) = cable_route(plan, cable, &install) else {
            continue;
        };
        let has_error = alerts
            .iter()
            .any(|a| a.cable_id == cable.id && a.severity == AlertSeverity::Error);
        let color = if has_error { "#dc2626" } else { "#16a34a" };
        let points = route
            .iter()
            .map(|p| {
                let (x, y) = px(*p);
                format!("{x:.1},{y:.1}")
            })
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(
            "<polyline points=\"{points}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.2\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n"
        ));
        for p in &route {
            let (x, y) = px(*p);
            out.push_str(&format!(
                "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"3\" fill=\"{color}\"/>\n"
            ));
        }
    }
    for node in &logical.nodes {
        let Some(p) = plan.equipment.get(&node.id) else {
            continue;
        };
        let (cx, cy) = px(*p);
        out.push_str(&format!(
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"104\" height=\"38\" rx=\"7\" fill=\"#eef2ff\" stroke=\"#3730a3\" stroke-width=\"1.2\"/>\n",
            cx - 52.0,
            cy - 19.0
        ));
        out.push_str(&format!(
            "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#1e1b4b\">{}</text>\n",
            cy + 4.0,
            xml_escape(&node.name)
        ));
    }
    out.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"sans-serif\" font-size=\"10\" fill=\"#475569\">Verde: cable correcto · Rojo: error de validación · Azul discontinuo: bandeja · Rojo discontinuo: línea eléctrica</text>\n",
        pad,
        height - 18.0
    ));
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_cubre_todos_los_medios_con_datos_completos() {
        assert_eq!(CATALOG.len(), CableMedium::ALL.len());
        for medium in CableMedium::ALL {
            let spec = cable_spec(medium);
            assert_eq!(spec.medium, medium);
            assert!(!spec.label.trim().is_empty());
            assert!(!spec.max_speed_label.trim().is_empty());
            assert!(spec.max_distance_m > 0.0);
            assert!(!spec.pros.is_empty());
            assert!(!spec.cons.is_empty());
            assert!(!spec.connectors.is_empty());
            assert!(!spec.connector_label.trim().is_empty());
            assert!(spec.cost_per_meter_eur > 0.0);
            assert!(spec.connector_cost_eur >= 0.0);
            assert!(!spec.simulator.trim().is_empty());
            assert!(!spec.real_world.trim().is_empty());
            assert_ne!(spec.simulator.trim(), spec.real_world.trim());
        }
    }

    #[test]
    fn claves_estables_y_datos_clave_del_catalogo() {
        let json = serde_json::to_string(&CableMedium::UtpCat6a).unwrap();
        assert_eq!(json, "\"utp_cat6a\"");
        let parsed: CableMedium = serde_json::from_str("\"fiber_multimode\"").unwrap();
        assert_eq!(parsed, CableMedium::FiberMultimode);
        assert_eq!(CableMedium::default(), CableMedium::UtpCat6);

        let cat6a = cable_spec(CableMedium::UtpCat6a);
        assert_eq!(cat6a.max_speed_mbps, 10_000);
        assert_eq!(cat6a.max_distance_m, 100.0);
        assert_eq!(cat6a.connectors, &[ConnectorKind::Rj45]);

        let om = cable_spec(CableMedium::FiberMultimode);
        assert_eq!(om.emi_resistance, EmiResistance::High);
        assert!(om.connectors.contains(&ConnectorKind::Sfp));
        assert!(om.connectors.contains(&ConnectorKind::SfpPlus));

        let dac = cable_spec(CableMedium::DacTwinax);
        assert_eq!(dac.max_distance_m, 5.0);
        assert!(cable_spec(CableMedium::SerialConsole).max_distance_m < 100.0);
    }

    #[test]
    fn formatea_euros_y_metros_en_espanol() {
        assert_eq!(format_eur(12.5), "12,50 €");
        assert_eq!(format_meters(2.0), "2 m");
        assert_eq!(format_meters(2.345), "2,35 m");
        assert_eq!(format_meters(0.0), "0 m");
        assert_eq!(ConnectorKind::SfpPlus.label(), "SFP+");
        assert_eq!(EmiResistance::Medium.label(), "Media");
    }

    fn node(
        id: &str,
        name: &str,
        connector: Option<ConnectorKind>,
    ) -> crate::protocol::LogicalNode {
        crate::protocol::LogicalNode {
            id: id.into(),
            name: name.into(),
            kind: crate::protocol::NodeKind::Equipment,
            backend: crate::protocol::NodeBackend::Vm,
            subtype: "pc".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: name.into(),
            x: 0.0,
            y: 0.0,
            ports: vec![crate::protocol::LogicalPort {
                id: "p1".into(),
                name: "eth0".into(),
                connector,
                ..Default::default()
            }],
            router: None,
            status: "up".into(),
            error: None,
        }
    }

    fn cable(id: &str, a: &str, b: &str) -> crate::protocol::LogicalCable {
        crate::protocol::LogicalCable {
            id: id.into(),
            a: crate::protocol::CableEndpoint {
                node: a.into(),
                port: "p1".into(),
            },
            b: crate::protocol::CableEndpoint {
                node: b.into(),
                port: "p1".into(),
            },
            kind: "vm_bridge".into(),
            ..Default::default()
        }
    }

    fn logical_two_nodes(medium: CableMedium) -> crate::protocol::LogicalConfig {
        let mut logical = crate::protocol::LogicalConfig {
            nodes: vec![
                node("n1", "PC1", Some(ConnectorKind::Rj45)),
                node("n2", "PC2", None),
            ],
            cables: vec![cable("c1", "n1", "n2")],
            realistic: RealisticPlan {
                room_width_m: 20.0,
                room_height_m: 10.0,
                ..Default::default()
            },
            ..Default::default()
        };
        logical
            .realistic
            .equipment
            .insert("n1".into(), PlanPoint { x: 1.0, y: 1.0 });
        logical
            .realistic
            .equipment
            .insert("n2".into(), PlanPoint { x: 4.0, y: 1.0 });
        logical.realistic.cables.insert(
            "c1".into(),
            CableInstall {
                medium,
                ..Default::default()
            },
        );
        logical
    }

    #[test]
    fn plan_por_defecto_y_validacion_rechaza_datos_invalidos() {
        let plan = RealisticPlan::default();
        assert!(validate_plan(&plan).is_ok());
        assert_eq!(plan.scale_m_per_cell, 1.0);
        assert_eq!(plan.room_width_m, 20.0);
        assert_eq!(plan.room_height_m, 12.0);

        let mut bad = plan.clone();
        bad.scale_m_per_cell = 0.0;
        assert!(validate_plan(&bad).unwrap_err().contains("escala"));
        let mut bad = plan.clone();
        bad.room_width_m = 1000.0;
        assert!(validate_plan(&bad).unwrap_err().contains("dimensiones"));
        let mut bad = plan.clone();
        bad.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Pared".into(),
            a: PlanPoint { x: 0.0, y: 0.0 },
            b: PlanPoint { x: 30.0, y: 0.0 },
            kind: crate::protocol::PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        assert!(validate_plan(&bad)
            .unwrap_err()
            .contains("fuera de la sala"));
        let mut bad = plan.clone();
        bad.equipment_costs.insert("n1".into(), -1.0);
        assert!(validate_plan(&bad).unwrap_err().contains("costo"));
    }

    #[test]
    fn longitud_con_puntos_de_paso_y_holgura() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        let install = logical.realistic.cables.get("c1").unwrap().clone();
        let route = cable_route(&logical.realistic, &logical.cables[0], &install).unwrap();
        assert!((route_length_m(&route, 0.0) - 3.0).abs() < 1e-9);
        assert!((route_length_m(&route, 2.5) - 5.5).abs() < 1e-9);
        // Ruta en L: (1,1) → (4,1) → (4,3) → (4,1) suma 3 + 2 + 2 = 7.
        let points = vec![
            PlanPoint { x: 1.0, y: 1.0 },
            PlanPoint { x: 4.0, y: 1.0 },
            PlanPoint { x: 4.0, y: 3.0 },
            PlanPoint { x: 4.0, y: 1.0 },
        ];
        assert!((route_length_m(&points, 0.0) - 7.0).abs() < 1e-9);
        logical.realistic.equipment.remove("n2");
        let missing = logical.realistic.cables.get("c1").unwrap().clone();
        assert!(cable_route(&logical.realistic, &logical.cables[0], &missing).is_none());
    }

    #[test]
    fn validacion_en_vivo_detecta_distancia_paredes_emi_y_conector() {
        // DAC de 6 m (ruta de 3 m con holgura de 3,5 m) supera su máximo de 5 m.
        let mut logical = logical_two_nodes(CableMedium::DacTwinax);
        logical.realistic.cables.get_mut("c1").unwrap().slack_m = 3.5;
        let alerts = validate_realistic(&logical);
        assert!(
            alerts
                .iter()
                .any(|a| a.kind == AlertKind::ExceedsMaxDistance
                    && a.severity == AlertSeverity::Error)
        );
        // Puerto n1 declarado RJ45 incompatible con DAC (SFP/SFP+).
        assert!(alerts
            .iter()
            .any(|a| a.kind == AlertKind::ConnectorMismatch && a.severity == AlertSeverity::Error));

        let mut logical = logical_two_nodes(CableMedium::FiberMultimode);
        logical
            .realistic
            .interference
            .push(crate::protocol::InterferenceZone {
                id: "z1".into(),
                label: "Motor".into(),
                center: PlanPoint { x: 2.0, y: 1.0 },
                radius_m: 0.5,
            });
        // Fibra: inmune a EMI, sin aviso pese a cruzar la zona.
        assert!(!validate_realistic(&logical)
            .iter()
            .any(|a| a.kind == AlertKind::NearInterference));

        let mut logical = logical_two_nodes(CableMedium::UtpCat5e);
        logical
            .realistic
            .interference
            .push(crate::protocol::InterferenceZone {
                id: "z1".into(),
                label: "Motor".into(),
                center: PlanPoint { x: 2.0, y: 1.0 },
                radius_m: 0.5,
            });
        logical.realistic.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Pared norte".into(),
            a: PlanPoint { x: 2.0, y: 0.0 },
            b: PlanPoint { x: 2.0, y: 5.0 },
            kind: crate::protocol::PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        let alerts = validate_realistic(&logical);
        assert!(alerts.iter().any(|a| a.kind == AlertKind::NearInterference));
        assert!(alerts
            .iter()
            .any(|a| a.kind == AlertKind::CrossesWall && a.severity == AlertSeverity::Error));
        assert!(!alerts
            .iter()
            .any(|a| a.kind == AlertKind::ConnectorMismatch));

        // Una puerta en el mismo tramo no bloquea el cable.
        logical.realistic.walls[0].kind = crate::protocol::PlanWallKind::Door;
        assert!(!validate_realistic(&logical)
            .iter()
            .any(|a| a.kind == AlertKind::CrossesWall));
    }

    #[test]
    fn interseccion_de_segmentos_basica() {
        let a = PlanPoint { x: 0.0, y: 0.0 };
        let b = PlanPoint { x: 2.0, y: 2.0 };
        let c = PlanPoint { x: 0.0, y: 2.0 };
        let d = PlanPoint { x: 2.0, y: 0.0 };
        assert!(segments_intersect(a, b, c, d));
        let e = PlanPoint { x: 3.0, y: 3.0 };
        let f = PlanPoint { x: 4.0, y: 4.0 };
        assert!(!segments_intersect(a, b, e, f));
        // Tocar el extremo también cuenta.
        assert!(segments_intersect(a, b, b, e));
    }

    #[test]
    fn bom_agrupa_metros_conectores_y_equipos() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.equipment_costs.insert("n1".into(), 450.0);
        logical.realistic.equipment_costs.insert("n2".into(), 550.0);
        logical.realistic.cables.get_mut("c1").unwrap().slack_m = 2.0;
        let bom = calculate_bom(&logical);
        assert_eq!(bom.lines.len(), 1);
        let line = &bom.lines[0];
        assert_eq!(line.medium, CableMedium::UtpCat6);
        assert_eq!(line.cable_count, 1);
        assert_eq!(line.connector_count, 2);
        assert!((line.meters - 5.0).abs() < 1e-9);
        let spec = cable_spec(CableMedium::UtpCat6);
        assert!((line.cable_cost_eur - 5.0 * spec.cost_per_meter_eur).abs() < 1e-9);
        assert!((line.connector_cost_eur - 2.0 * spec.connector_cost_eur).abs() < 1e-9);
        assert!((bom.equipment_total_eur - 1000.0).abs() < 1e-9);
        assert!((bom.total_eur - (line.total_eur + 1000.0)).abs() < 1e-9);
        assert_eq!(bom.connector_count, 2);
        assert_eq!(bom.cable_count, 1);
        assert_eq!(bom.equipment.len(), 2);
    }

    #[test]
    fn bom_aplica_desperdicio_de_cable_y_margen_comercial() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.cable_waste_percent = 10.0;
        logical.realistic.margin_percent = 20.0;
        let bom = calculate_bom(&logical);
        let spec = cable_spec(CableMedium::UtpCat6);
        let line = &bom.lines[0];
        assert!((line.meters - 3.0).abs() < 1e-9);
        assert!((line.billed_meters - 3.3).abs() < 1e-9);
        assert!((line.cable_cost_eur - 3.3 * spec.cost_per_meter_eur).abs() < 1e-9);
        let base = bom.cable_total_eur + bom.connector_total_eur + bom.equipment_total_eur;
        assert!((bom.margin_eur - base * 0.20).abs() < 1e-9);
        assert!((bom.materials_total_eur - base * 1.20).abs() < 1e-9);
        assert!(budget_json("Lab", &bom)["margin_eur"].as_f64().is_some());

        logical.realistic.cable_waste_percent = 101.0;
        assert!(validate_realistic(&logical).is_empty());
        assert!(validate_plan(&logical.realistic).is_err());
        logical.realistic.cable_waste_percent = 0.0;
        logical.realistic.margin_percent = -1.0;
        assert!(validate_plan(&logical.realistic).is_err());
    }

    #[test]
    fn modelo_retrocompatible_de_paredes_equipos_y_perfiles() {
        // JSON antiguo sin grosor/altura ni dimensiones de equipo.
        let wall: crate::protocol::PlanWall = serde_json::from_str(
            r#"{"id":"w1","label":"Pared","a":{"x":0,"y":0},"b":{"x":3,"y":0},"kind":"wall","capacity":0}"#,
        )
        .unwrap();
        assert!((wall.thickness_m - 0.15).abs() < 1e-9);
        assert!((wall.height_m - 2.7).abs() < 1e-9);
        let plan: RealisticPlan =
            serde_json::from_str(r#"{"room_width_m":10,"room_height_m":8}"#).unwrap();
        assert!(plan.equipment_sizes.is_empty());

        let mut bad = plan.clone();
        bad.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Pared".into(),
            a: PlanPoint { x: 0.0, y: 0.0 },
            b: PlanPoint { x: 3.0, y: 0.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            thickness_m: 9.0,
            ..Default::default()
        });
        assert!(validate_plan(&bad).unwrap_err().contains("grosor"));
        bad.walls[0].thickness_m = 0.15;
        bad.walls[0].height_m = 0.0;
        assert!(validate_plan(&bad).unwrap_err().contains("altura"));
        let mut bad = plan.clone();
        bad.equipment_sizes.insert(
            "n1".into(),
            crate::protocol::EquipmentSize {
                width_m: 0.0,
                depth_m: 0.4,
                height_m: 0.2,
            },
        );
        assert!(validate_plan(&bad).unwrap_err().contains("dimensiones"));

        assert_eq!(equipment_profile("PC").key, "pc");
        assert_eq!(equipment_profile("bridge").key, "switch");
        assert_eq!(
            default_connector_for_node(crate::protocol::NodeKind::Equipment, "pc"),
            Some(ConnectorKind::Rj45)
        );
        assert_eq!(
            default_connector_for_node(crate::protocol::NodeKind::Switch, "bridge"),
            None
        );
        assert_eq!(
            equipment_profile("server").default_connector,
            Some(ConnectorKind::Rj45)
        );
        assert!(equipment_profile("switch").rack_units.is_some());

        let logical = logical_two_nodes(CableMedium::UtpCat6);
        let pc = &logical.nodes[0];
        let default_size = effective_equipment_size(&logical.realistic, pc);
        assert!((default_size.width_m - 0.20).abs() < 1e-9);
        assert!((default_size.height_m - 0.45).abs() < 1e-9);
        let mut custom = logical.realistic.clone();
        custom.equipment_sizes.insert(
            "n1".into(),
            crate::protocol::EquipmentSize {
                width_m: 0.8,
                depth_m: 0.6,
                height_m: 1.2,
            },
        );
        let overridden = effective_equipment_size(&custom, pc);
        assert!((overridden.width_m - 0.8).abs() < 1e-9);
        assert!((overridden.height_m - 1.2).abs() < 1e-9);
    }

    #[test]
    fn ruta_automatica_prefiere_puerta_evita_emi_y_suaviza_fibra() {
        let mut plan = RealisticPlan {
            room_width_m: 12.0,
            room_height_m: 8.0,
            scale_m_per_cell: 0.25,
            ..Default::default()
        };
        let a = PlanPoint { x: 1.0, y: 4.0 };
        let b = PlanPoint { x: 11.0, y: 4.0 };
        plan.interference.push(crate::protocol::InterferenceZone {
            id: "emi".into(),
            label: "Motor".into(),
            center: PlanPoint { x: 6.0, y: 4.0 },
            radius_m: 1.5,
        });
        let utp = auto_route_waypoints_for(&plan, a, b, Some(CableMedium::UtpCat6));
        let mut route = vec![a];
        route.extend(utp.iter().copied());
        route.push(b);
        assert!(route_interference_zones(&plan, &route).is_empty());
        assert!(!utp.is_empty());
        // Fibra inmune: puede atravesar la zona EMI en línea recta.
        let fiber = auto_route_waypoints_for(&plan, a, b, Some(CableMedium::FiberMultimode));
        let mut fiber_route = vec![a];
        fiber_route.extend(fiber.iter().copied());
        fiber_route.push(b);
        assert!(!route_interference_zones(&plan, &fiber_route).is_empty());

        // Línea eléctrica en el pasillo directo: el cobre se desvía.
        let mut power_plan = RealisticPlan {
            room_width_m: 12.0,
            room_height_m: 8.0,
            scale_m_per_cell: 0.25,
            ..Default::default()
        };
        power_plan.walls.push(crate::protocol::PlanWall {
            id: "p".into(),
            label: "Potencia".into(),
            a: PlanPoint { x: 0.0, y: 4.05 },
            b: PlanPoint { x: 12.0, y: 4.05 },
            kind: PlanWallKind::PowerLine,
            capacity: 0,
            ..Default::default()
        });
        let mut power_route = vec![a];
        power_route.extend(auto_route_waypoints_for(
            &power_plan,
            a,
            b,
            Some(CableMedium::UtpCat6),
        ));
        power_route.push(b);
        // Los extremos distan 5 cm de la línea, así que se ignoran el primer y
        // último tramo; el resto de la ruta debe separarse del tendido.
        let segments: Vec<_> = power_route.windows(2).collect();
        let interior_near = segments
            .iter()
            .skip(1)
            .take(segments.len().saturating_sub(2))
            .any(|seg| {
                segment_distance(seg[0], seg[1], power_plan.walls[0].a, power_plan.walls[0].b)
                    <= 0.25
            });
        assert!(
            !interior_near,
            "la ruta de cobre debe separarse de la línea eléctrica"
        );
        assert!(
            power_route.len() >= 4,
            "la ruta debe rodear la línea eléctrica"
        );

        // Tabique con puerta: la ruta la atraviesa y la fibra suaviza codos.
        let mut door_plan = RealisticPlan {
            room_width_m: 12.0,
            room_height_m: 8.0,
            scale_m_per_cell: 0.25,
            ..Default::default()
        };
        door_plan.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Tabique norte".into(),
            a: PlanPoint { x: 6.0, y: 0.0 },
            b: PlanPoint { x: 6.0, y: 3.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        door_plan.walls.push(crate::protocol::PlanWall {
            id: "w2".into(),
            label: "Tabique sur".into(),
            a: PlanPoint { x: 6.0, y: 4.0 },
            b: PlanPoint { x: 6.0, y: 8.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        door_plan.walls.push(crate::protocol::PlanWall {
            id: "d1".into(),
            label: "Puerta".into(),
            a: PlanPoint { x: 6.0, y: 3.0 },
            b: PlanPoint { x: 6.0, y: 4.0 },
            kind: PlanWallKind::Door,
            capacity: 0,
            ..Default::default()
        });
        let start = PlanPoint { x: 2.0, y: 1.0 };
        let end = PlanPoint { x: 10.0, y: 1.0 };
        let mut door_route = vec![start];
        door_route.extend(auto_route_waypoints_for(
            &door_plan,
            start,
            end,
            Some(CableMedium::UtpCat6),
        ));
        door_route.push(end);
        assert!(route_wall_crossings(&door_plan, &door_route).is_empty());
        let crosses_door = door_route.windows(2).any(|seg| {
            segments_intersect(seg[0], seg[1], door_plan.walls[2].a, door_plan.walls[2].b)
        });
        assert!(crosses_door, "la ruta debe cruzar por la puerta");
        let fiber_waypoints =
            auto_route_waypoints_for(&door_plan, start, end, Some(CableMedium::FiberMultimode));
        let diagonal = fiber_waypoints
            .windows(2)
            .any(|seg| (seg[0].x - seg[1].x).abs() > 1e-3 && (seg[0].y - seg[1].y).abs() > 1e-3);
        assert!(
            diagonal,
            "la fibra debe suavizar los codos con tramos diagonales"
        );
    }

    #[test]
    fn evaluacion_fisica_ok_degradado_y_caido_con_netem() {
        // Enlace correcto: retardo base + longitud.
        let logical = logical_two_nodes(CableMedium::UtpCat6);
        let eval = evaluate_link(&logical, &logical.cables[0]);
        assert_eq!(eval.state, LinkState::Ok);
        assert!((eval.delay_ms - (0.5 + 3.0 * LINK_DELAY_MS_PER_M)).abs() < 1e-9);
        assert!((eval.loss_percent - 0.0).abs() < 1e-9);
        let args = link_shaping_args(&eval);
        assert!(args.windows(2).any(|w| w[0] == "delay" && w[1] == "0.52ms"));
        assert!(!args.contains(&"jitter".to_string()));

        // EMI + línea eléctrica en cobre Cat6 (resistencia media): degradado.
        let mut degraded = logical_two_nodes(CableMedium::UtpCat6);
        degraded
            .realistic
            .interference
            .push(crate::protocol::InterferenceZone {
                id: "z1".into(),
                label: "Motor".into(),
                center: PlanPoint { x: 2.0, y: 1.0 },
                radius_m: 0.5,
            });
        degraded.realistic.walls.push(crate::protocol::PlanWall {
            id: "p1".into(),
            label: "Potencia".into(),
            a: PlanPoint { x: 1.0, y: 1.05 },
            b: PlanPoint { x: 4.0, y: 1.05 },
            kind: PlanWallKind::PowerLine,
            capacity: 0,
            ..Default::default()
        });
        let eval = evaluate_link(&degraded, &degraded.cables[0]);
        assert_eq!(eval.state, LinkState::Degraded);
        assert!(eval.loss_percent > 1.0);
        assert!(eval.jitter_ms > 0.5);
        let args = link_shaping_args(&eval);
        assert!(args
            .windows(2)
            .any(|w| w[0] == "loss" && w[1].ends_with('%')));
        assert!(args.iter().any(|a| a.ends_with("ms")));

        // Fibra inmune: sigue Ok pese a la EMI y la línea eléctrica.
        let mut fiber = degraded.clone();
        fiber.nodes[0].ports[0].connector = Some(ConnectorKind::SfpPlus);
        fiber.realistic.cables.get_mut("c1").unwrap().medium = CableMedium::FiberMultimode;
        let eval = evaluate_link(&fiber, &fiber.cables[0]);
        assert_eq!(eval.state, LinkState::Ok);
        assert_eq!(eval.loss_percent, 0.0);

        // Pared bloqueante: Down y netem con pérdida total.
        let mut down = logical_two_nodes(CableMedium::UtpCat6);
        down.realistic.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Pared".into(),
            a: PlanPoint { x: 2.5, y: 0.0 },
            b: PlanPoint { x: 2.5, y: 5.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        let eval = evaluate_link(&down, &down.cables[0]);
        assert_eq!(eval.state, LinkState::Down);
        assert!(!eval.blocking_errors.is_empty());
        let args = link_shaping_args(&eval);
        assert!(args.windows(2).any(|w| w[0] == "loss" && w[1] == "100.00%"));
        // Conector incompatible también tumba el enlace.
        let mut mismatch = logical_two_nodes(CableMedium::DacTwinax);
        let eval = evaluate_link(&mismatch, &mismatch.cables[0]);
        assert_eq!(eval.state, LinkState::Down);
        // Evaluación conjunta devuelve todos los cables.
        mismatch.realistic.cables.clear();
        mismatch
            .realistic
            .cables
            .insert("c1".into(), CableInstall::default());
        assert_eq!(evaluate_links(&mismatch).len(), 1);
    }

    #[test]
    fn exportaciones_csv_json_y_markdown_incluyen_totales() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.equipment_costs.insert("n1".into(), 100.0);
        let bom = calculate_bom(&logical);
        let csv = budget_csv("Laboratorio; prueba", &bom);
        assert!(csv.contains("Laboratorio;\"Laboratorio; prueba\""));
        assert!(csv.contains("UTP Cat6;3,00;1;2;"));
        assert!(csv.contains("TOTAL;"));
        let md = budget_markdown("Mi lab", &bom);
        assert!(md.contains("# Presupuesto — Mi lab"));
        assert!(md.contains("| UTP Cat6 | 3,00 | 1 | 2 |"));
        assert!(md.contains("**TOTAL:**"));
        let json = budget_json("Mi lab", &bom);
        assert_eq!(json["format"], "netlab-budget");
        assert_eq!(json["currency"], "EUR");
        assert_eq!(json["cable_count"], 1);
        assert_eq!(json["connector_count"], 2);
        assert!(json["lines"].as_array().is_some_and(|l| l.len() == 1));
    }

    #[test]
    fn logical_config_antiguo_sin_plano_ni_conector_es_compatible() {
        let old_port: crate::protocol::LogicalPort =
            serde_json::from_str(r#"{"id":"p1","name":"eth0"}"#).unwrap();
        assert!(old_port.connector.is_none());
        let old_logical: crate::protocol::LogicalConfig =
            serde_json::from_str(r#"{"nodes":[],"cables":[]}"#).unwrap();
        assert!(old_logical.realistic.walls.is_empty());
        assert_eq!(old_logical.realistic.scale_m_per_cell, 1.0);
        let plan = RealisticPlan::default();
        assert!(validate_plan(&plan).is_ok());
    }

    #[test]
    fn bom_incluye_descuento_mano_de_obra_e_impuestos() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.equipment_costs.insert("n1".into(), 100.0);
        logical.realistic.labor_hours = 2.0;
        logical.realistic.labor_rate_eur = 25.0;
        logical.realistic.discount_percent = 10.0;
        logical.realistic.tax_percent = 21.0;
        let bom = calculate_bom(&logical);
        let materials = bom.cable_total_eur + bom.connector_total_eur + 100.0;
        let discount = materials * 0.10;
        let labor = 50.0;
        let base = materials - discount + labor;
        let tax = base * 0.21;
        assert!((bom.materials_total_eur - materials).abs() < 1e-9);
        assert!((bom.discount_eur - discount).abs() < 1e-9);
        assert!((bom.labor_cost_eur - labor).abs() < 1e-9);
        assert!((bom.tax_base_eur - base).abs() < 1e-9);
        assert!((bom.tax_eur - tax).abs() < 1e-9);
        assert!((bom.total_eur - (base + tax)).abs() < 1e-9);
        let json = budget_json("Lab", &bom);
        assert!(json["discount_eur"].as_f64().is_some());
        assert!(json["tax_eur"].as_f64().is_some());
        let csv = budget_csv("Lab", &bom);
        assert!(csv.contains("Mano de obra"));
        assert!(csv.contains("TOTAL;"));
    }

    #[test]
    fn cable_personalizado_sustituye_al_catalogo() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        let custom = CustomCableSpec {
            label: "Coax RG-6".into(),
            max_speed_mbps: 100,
            max_distance_m: 50.0,
            emi_resistance: EmiResistance::Low,
            connectors: vec![ConnectorKind::Rj45],
            cost_per_meter_eur: 0.9,
            connector_cost_eur: 0.4,
            bandwidth_kbit: 0,
            delay_ms: 2.0,
            loss_percent: 0.5,
            min_connector_speed_mbps: 0,
            diameter_mm: 7.0,
            bend_radius_mm: 60.0,
            weight_kg_per_m: 0.06,
        };
        logical.realistic.cables.get_mut("c1").unwrap().custom = Some(custom);
        let install = logical.realistic.cables.get("c1").unwrap().clone();
        let spec = effective_spec(&install);
        assert!(spec.custom);
        assert_eq!(spec.label, "Coax RG-6");
        assert_eq!(spec.bandwidth_kbit, 100_000);
        let bom = calculate_bom(&logical);
        assert_eq!(bom.lines[0].label, "Coax RG-6");
        assert!((bom.lines[0].cable_cost_eur - 3.0 * 0.9).abs() < 1e-9);
        let args = simulation_qdisc_args(&install);
        assert!(args.windows(2).any(|w| w == ["delay", "2.00ms"]));
        assert!(args.windows(2).any(|w| w == ["loss", "0.50%"]));
        // Ficha inválida (sin etiqueta ni conectores) se rechaza al validar.
        let mut bad = logical.realistic.clone();
        let invalid = CustomCableSpec {
            label: "   ".into(),
            connectors: Vec::new(),
            ..Default::default()
        };
        bad.cables.get_mut("c1").unwrap().custom = Some(invalid);
        assert!(validate_plan(&bad).is_err());
    }

    #[test]
    fn alertas_de_codo_bandeja_linea_electrica_y_velocidad() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        // Codo muy cerrado: radio mínimo 40 mm y giro casi de 180°.
        logical.realistic.cables.get_mut("c1").unwrap().waypoints = vec![
            PlanPoint { x: 1.05, y: 1.05 },
            PlanPoint { x: 1.05, y: 1.0 },
        ];
        let alerts = validate_realistic(&logical);
        assert!(alerts.iter().any(|a| a.kind == AlertKind::BendTooSharp));

        // Línea eléctrica junto al cable UTP (EMI media): aviso.
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.walls.push(crate::protocol::PlanWall {
            id: "p1".into(),
            label: "Potencia".into(),
            a: PlanPoint { x: 1.0, y: 1.05 },
            b: PlanPoint { x: 4.0, y: 1.05 },
            kind: crate::protocol::PlanWallKind::PowerLine,
            capacity: 0,
            ..Default::default()
        });
        let alerts = validate_realistic(&logical);
        assert!(alerts.iter().any(|a| a.kind == AlertKind::NearPowerLine));
        // Fibra apantallada no avisa por la línea eléctrica.
        let mut fibra = logical.clone();
        fibra.realistic.cables.insert(
            "c1".into(),
            CableInstall {
                medium: CableMedium::FiberMultimode,
                ..Default::default()
            },
        );
        assert!(!validate_realistic(&fibra)
            .iter()
            .any(|a| a.kind == AlertKind::NearPowerLine));

        // Bandeja con capacidad 0 = sin límite; con capacidad 0 explícita no avisa.
        let mut tray = logical_two_nodes(CableMedium::UtpCat6);
        tray.realistic.walls.push(crate::protocol::PlanWall {
            id: "b1".into(),
            label: "Bandeja".into(),
            a: PlanPoint { x: 1.0, y: 1.0 },
            b: PlanPoint { x: 4.0, y: 1.0 },
            kind: crate::protocol::PlanWallKind::CableTray,
            capacity: 0,
            ..Default::default()
        });
        assert!(!validate_realistic(&tray)
            .iter()
            .any(|a| a.kind == AlertKind::TrayOverflow));
        tray.realistic.walls[0].capacity = 0;
        // Con capacidad 1 y dos cables que la comparten, ambos reciben alerta.
        let mut two = tray.clone();
        two.realistic.walls[0].capacity = 1;
        two.cables.push(crate::protocol::LogicalCable {
            id: "c2".into(),
            a: crate::protocol::CableEndpoint {
                node: "n2".into(),
                port: "p1".into(),
            },
            b: crate::protocol::CableEndpoint {
                node: "n1".into(),
                port: "p2".into(),
            },
            ..Default::default()
        });
        two.realistic
            .cables
            .insert("c2".into(), CableInstall::default());
        let alerts = validate_realistic(&two);
        assert_eq!(
            alerts
                .iter()
                .filter(|a| a.kind == AlertKind::TrayOverflow)
                .count(),
            2
        );

        // SFP (1 Gbps) no sirve para fibra multimodo que exige SFP+ (10 Gbps).
        let mut speed = logical_two_nodes(CableMedium::FiberMultimode);
        speed.nodes[0].ports[0].connector = Some(ConnectorKind::Sfp);
        let alerts = validate_realistic(&speed);
        assert!(alerts
            .iter()
            .any(|a| a.kind == AlertKind::ConnectorSpeedMismatch));
    }

    #[test]
    fn ruta_automatica_rodea_paredes_y_svg_se_genera() {
        let mut logical = logical_two_nodes(CableMedium::UtpCat6);
        logical.realistic.walls.push(crate::protocol::PlanWall {
            id: "w1".into(),
            label: "Tabique".into(),
            a: PlanPoint { x: 2.5, y: 0.0 },
            b: PlanPoint { x: 2.5, y: 2.0 },
            kind: crate::protocol::PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        let a = PlanPoint { x: 1.0, y: 1.0 };
        let b = PlanPoint { x: 4.0, y: 1.0 };
        let waypoints = auto_route_waypoints(&logical.realistic, a, b);
        assert!(!waypoints.is_empty(), "debe rodear el tabique");
        // La ruta resultante no cruza la pared.
        let mut route = vec![a];
        route.extend(waypoints.iter().copied());
        route.push(b);
        assert!(route_wall_crossings(&logical.realistic, &route).is_empty());
        let svg = plan_svg("Laboratorio <prueba>", &logical);
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(svg.contains("Laboratorio &lt;prueba&gt;"));
        assert!(svg.contains("<polyline"));
    }

    #[test]
    fn medio_por_defecto_segun_conectores() {
        assert_eq!(
            default_medium_for_connectors(None, None),
            Some(CableMedium::UtpCat6)
        );
        assert_eq!(
            default_medium_for_connectors(Some(ConnectorKind::Rj45), Some(ConnectorKind::Rj45)),
            Some(CableMedium::UtpCat6)
        );
        assert_eq!(
            default_medium_for_connectors(Some(ConnectorKind::Rj45), Some(ConnectorKind::Sfp)),
            None
        );
        assert_eq!(
            default_medium_for_connectors(Some(ConnectorKind::Sfp), None),
            Some(CableMedium::FiberMultimode)
        );
        assert_eq!(
            default_medium_for_connectors(Some(ConnectorKind::Serial), None),
            Some(CableMedium::SerialConsole)
        );
    }
}

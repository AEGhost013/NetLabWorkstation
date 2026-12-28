//! Catálogo de cables y medios del laboratorio realista.
//!
//! Datos puros y deterministas que alimentan la ficha comparativa, la
//! validación del plano 2D y el cálculo de costos (BOM). No toca red, procesos
//! ni archivos.

use crate::protocol::{
    CableInstall, CableMedium, ConnectorKind, EmiResistance, PlanPoint, RealisticPlan,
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
    CrossesWall,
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
    pub meters: f64,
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

/// Valida en vivo todos los cables del laboratorio realista.
///
/// Genera alertas por distancia máxima excedida, cruce de paredes/tabiques,
/// proximidad a zonas de interferencia en medios no inmunes y conectores de
/// puerto incompatibles con el medio seleccionado. Un cable sin posición de
/// algún extremo produce un aviso y no se evalúa geométricamente.
pub fn validate_realistic(logical: &crate::protocol::LogicalConfig) -> Vec<CableAlert> {
    let plan = &logical.realistic;
    let mut alerts = Vec::new();
    for cable in &logical.cables {
        let label = cable_label(logical, cable);
        let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
        let spec = cable_spec(install.medium);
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
                }
            }
        }
    }
    alerts
}

/// Calcula el presupuesto (BOM): metros y conectores por medio, costos de
/// cables y equipos editables, y total general.
pub fn calculate_bom(logical: &crate::protocol::LogicalConfig) -> Bom {
    let plan = &logical.realistic;
    let mut lines = Vec::new();
    let mut cable_count = 0usize;
    let mut connector_count = 0usize;
    let mut cable_total_eur = 0.0;
    let mut connector_total_eur = 0.0;
    for medium in CableMedium::ALL {
        let spec = cable_spec(medium);
        let mut count = 0usize;
        let mut meters = 0.0;
        for cable in &logical.cables {
            let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
            if install.medium != medium {
                continue;
            }
            count += 1;
            if let Some(route) = cable_route(plan, cable, &install) {
                meters += route_length_m(&route, install.slack_m);
            }
        }
        if count == 0 {
            continue;
        }
        let connectors = count * 2;
        let cable_cost = meters * spec.cost_per_meter_eur;
        let connector_cost = connectors as f64 * spec.connector_cost_eur;
        cable_count += count;
        connector_count += connectors;
        cable_total_eur += cable_cost;
        connector_total_eur += connector_cost;
        lines.push(BomLine {
            medium,
            label: spec.label.to_string(),
            cable_count: count,
            meters,
            connector_count: connectors,
            cable_cost_eur: cable_cost,
            connector_cost_eur: connector_cost,
            total_eur: cable_cost + connector_cost,
        });
    }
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
    Bom {
        lines,
        equipment,
        cable_count,
        connector_count,
        cable_total_eur,
        connector_total_eur,
        equipment_total_eur,
        total_eur: cable_total_eur + connector_total_eur + equipment_total_eur,
    }
}

fn number_es(value: f64) -> String {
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
        "Tipo;Metros;Cables;Conectores;Coste cable (EUR);Coste conectores (EUR);Total (EUR)\n",
    );
    for line in &bom.lines {
        out.push_str(&format!(
            "{};{};{};{};{};{};{}\n",
            csv_field(&line.label),
            number_es(line.meters),
            line.cable_count,
            line.connector_count,
            number_es(line.cable_cost_eur),
            number_es(line.connector_cost_eur),
            number_es(line.total_eur)
        ));
    }
    out.push_str(&format!(
        "\nTotales cables;{};{};{};{};{};{}\n",
        number_es(bom.lines.iter().map(|l| l.meters).sum()),
        bom.cable_count,
        bom.connector_count,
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
        "\nTotal cables;{}\nTotal conectores;{}\nTotal equipos;{}\nTOTAL;{}\n",
        number_es(bom.cable_total_eur),
        number_es(bom.connector_total_eur),
        number_es(bom.equipment_total_eur),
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
        "| Medio | Metros | Cables | Conectores | Coste cable | Coste conectores | Total |\n",
    );
    out.push_str("|---|---:|---:|---:|---:|---:|---:|\n");
    for line in &bom.lines {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} |\n",
            line.label,
            number_es(line.meters),
            line.cable_count,
            line.connector_count,
            format_eur(line.cable_cost_eur),
            format_eur(line.connector_cost_eur),
            format_eur(line.total_eur)
        ));
    }
    out.push_str(&format!(
        "| **Totales** | **{}** | **{}** | **{}** | **{}** | **{}** | **{}** |\n\n",
        number_es(bom.lines.iter().map(|l| l.meters).sum::<f64>()),
        bom.cable_count,
        bom.connector_count,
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
        "\n**Total equipos:** {}\n\n**TOTAL:** {}\n",
        format_eur(bom.equipment_total_eur),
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
        "total_eur": bom.total_eur,
    })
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
}

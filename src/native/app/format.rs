//! Etiquetas, colores y formato de valores para la interfaz nativa.

use crate::protocol::{
    CableMedium, LabState, LogicalCable, LogicalNode, NodeBackend, NodeKind, UplinkInfo, UplinkMode,
};
use eframe::egui::Color32;

/// Recorta una etiqueta larga (por ejemplo el nombre del laboratorio en una
/// pestaña de documento) a `max_chars` caracteres añadiendo elipsis.
pub(in crate::native) fn shorten_label(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars == 0 {
        return text.to_string();
    }
    let visible = max_chars.saturating_sub(1);
    let mut short: String = text.chars().take(visible).collect();
    short.push('…');
    short
}

/// Nombre legible del modo de salida del uplink.
pub(in crate::native) fn uplink_mode_label(mode: UplinkMode) -> &'static str {
    match mode {
        UplinkMode::Nat => "NAT al host (veth + subred propia)",
        UplinkMode::Bridge => "Puente L2 sobre interfaz física (macvlan)",
    }
}

/// Líneas de resumen del uplink autorizado para inspector y vista de red.
pub(in crate::native) fn uplink_lines(info: &UplinkInfo) -> Vec<String> {
    let mut lines = vec![
        format!("Modo: {}", uplink_mode_label(info.mode)),
        format!("Interfaz host: {}", info.host_if),
    ];
    match info.mode {
        UplinkMode::Nat => {
            lines.push(format!(
                "Subred: {} · host {} · lab {}",
                info.subnet, info.host_ip, info.lab_ip
            ));
            lines.push(format!("Prefijo: /{}", info.prefix));
            lines.push(format!(
                "NAT hacia Internet: {}",
                if info.nat { "sí" } else { "no" }
            ));
        }
        UplinkMode::Bridge => {
            lines.push(
                "L2 directo en el segmento de la interfaz física; IPv4 vía DHCP externo"
                    .to_string(),
            );
        }
    }
    lines.push(format!(
        "Servidor DHCP NetLab: {}",
        if info.dhcp_server {
            "activo"
        } else {
            "desactivado"
        }
    ));
    lines.push(format!(
        "Cliente DHCP (router del lab): {}",
        if info.dhcp_client || info.mode == UplinkMode::Bridge {
            "sí"
        } else {
            "no (IP estática)"
        }
    ));
    lines
}

pub(in crate::native) fn state_label(raw: &str) -> &str {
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

pub(in crate::native) fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Equipment => "Equipo",
        NodeKind::Router => "Router",
        NodeKind::Switch => "Switch",
        NodeKind::Internet => "Internet",
    }
}

pub(in crate::native) fn backend_label(backend: NodeBackend) -> &'static str {
    match backend {
        NodeBackend::Vm => "VM QEMU/KVM",
        NodeBackend::Netns => "Netns Linux",
        NodeBackend::Bridge => "Bridge Linux",
        NodeBackend::Uplink => "Uplink autorizado",
    }
}

pub(in crate::native) fn cable_medium(lab: &LabState, cable: &LogicalCable) -> CableMedium {
    lab.logical
        .realistic
        .cables
        .get(&cable.id)
        .map(|install| install.medium)
        .unwrap_or(if lab.lab_type == crate::protocol::LabType::LowLevel {
            CableMedium::UtpCat5e
        } else {
            CableMedium::UtpCat6
        })
}

pub(in crate::native) fn cable_exceeds_medium_range(lab: &LabState, cable: &LogicalCable) -> bool {
    let mut install = lab
        .logical
        .realistic
        .cables
        .get(&cable.id)
        .cloned()
        .unwrap_or_default();
    install.medium = cable_medium(lab, cable);
    crate::realistic::cable_route(&lab.logical.realistic, cable, &install)
        .map(|route| {
            crate::realistic::route_length_m(&route, install.slack_m)
                > crate::realistic::effective_spec(&install).max_distance_m + 1e-9
        })
        .unwrap_or(false)
}

pub(in crate::native) fn cable_hover_label(lab: &LabState, cable: &LogicalCable) -> String {
    let mut install = lab
        .logical
        .realistic
        .cables
        .get(&cable.id)
        .cloned()
        .unwrap_or_default();
    install.medium = cable_medium(lab, cable);
    let length = crate::realistic::cable_route(&lab.logical.realistic, cable, &install)
        .map(|route| crate::realistic::route_length_m(&route, install.slack_m));
    cable_hover_label_with_length(lab, cable, length)
}

pub(in crate::native) fn cable_hover_label_with_length(
    lab: &LabState,
    cable: &LogicalCable,
    length_m: Option<f64>,
) -> String {
    let mut install = lab
        .logical
        .realistic
        .cables
        .get(&cable.id)
        .cloned()
        .unwrap_or_default();
    install.medium = cable_medium(lab, cable);
    let spec = crate::realistic::effective_spec(&install);
    let length = length_m
        .map(crate::realistic::format_meters)
        .unwrap_or_else(|| "—".to_string());
    let state = if crate::native::topology::cable_is_up(cable, lab) {
        "UP"
    } else {
        "OFF"
    };
    format!("{} · {} · {state}", spec.label, length)
}

/// Icono del catálogo para personalizar nodos lógicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum NodeIcon {
    Desktop,
    Laptop,
    Server,
    Router,
    Switch,
    Internet,
    Wifi,
    Firewall,
    Database,
    Printer,
    Mobile,
    Terminal,
}

impl NodeIcon {
    /// Todas las opciones en el orden del catálogo compartido con el backend.
    pub(in crate::native) const ALL: [NodeIcon; 12] = [
        NodeIcon::Desktop,
        NodeIcon::Laptop,
        NodeIcon::Server,
        NodeIcon::Router,
        NodeIcon::Switch,
        NodeIcon::Internet,
        NodeIcon::Wifi,
        NodeIcon::Firewall,
        NodeIcon::Database,
        NodeIcon::Printer,
        NodeIcon::Mobile,
        NodeIcon::Terminal,
    ];

    /// Clave estable compartida con `validate::NODE_ICONS`.
    pub(in crate::native) fn key(self) -> &'static str {
        match self {
            NodeIcon::Desktop => "desktop",
            NodeIcon::Laptop => "laptop",
            NodeIcon::Server => "server",
            NodeIcon::Router => "router",
            NodeIcon::Switch => "switch",
            NodeIcon::Internet => "internet",
            NodeIcon::Wifi => "wifi",
            NodeIcon::Firewall => "firewall",
            NodeIcon::Database => "database",
            NodeIcon::Printer => "printer",
            NodeIcon::Mobile => "mobile",
            NodeIcon::Terminal => "terminal",
        }
    }

    /// Etiqueta breve en español para tooltips y menús.
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            NodeIcon::Desktop => "PC",
            NodeIcon::Laptop => "Portátil",
            NodeIcon::Server => "Servidor",
            NodeIcon::Router => "Router",
            NodeIcon::Switch => "Switch",
            NodeIcon::Internet => "Internet",
            NodeIcon::Wifi => "Wi-Fi",
            NodeIcon::Firewall => "Cortafuegos",
            NodeIcon::Database => "Base de datos",
            NodeIcon::Printer => "Impresora",
            NodeIcon::Mobile => "Móvil",
            NodeIcon::Terminal => "Terminal",
        }
    }

    /// Glifo Phosphor correspondiente.
    pub(in crate::native) fn glyph(self) -> &'static str {
        match self {
            NodeIcon::Desktop => egui_phosphor::regular::DESKTOP,
            NodeIcon::Laptop => egui_phosphor::regular::LAPTOP,
            NodeIcon::Server => egui_phosphor::regular::HARD_DRIVES,
            NodeIcon::Router => egui_phosphor::regular::SHARE_NETWORK,
            NodeIcon::Switch => egui_phosphor::regular::BRIDGE,
            NodeIcon::Internet => egui_phosphor::regular::CLOUD,
            NodeIcon::Wifi => egui_phosphor::regular::WIFI_HIGH,
            NodeIcon::Firewall => egui_phosphor::regular::SHIELD_CHECK,
            NodeIcon::Database => egui_phosphor::regular::DATABASE,
            NodeIcon::Printer => egui_phosphor::regular::PRINTER,
            NodeIcon::Mobile => egui_phosphor::regular::DEVICE_MOBILE,
            NodeIcon::Terminal => egui_phosphor::regular::TERMINAL_WINDOW,
        }
    }

    /// Busca una opción por su clave; ignora espacios y mayúsculas.
    pub(in crate::native) fn from_key(raw: &str) -> Option<Self> {
        let key = raw.trim();
        if key.is_empty() {
            return None;
        }
        Self::ALL
            .into_iter()
            .find(|icon| icon.key().eq_ignore_ascii_case(key))
    }
}

/// Modelo visual resuelto de un nodo lógico.
///
/// Los campos opcionales son `None` cuando el nodo usa la apariencia
/// predeterminada de su [`NodeKind`]; si están presentes, el lienzo, el
/// explorador y el inspector los aplican al instante.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::native) struct NodeVisual {
    pub custom_color: Option<Color32>,
    pub custom_icon: Option<NodeIcon>,
}

impl NodeVisual {
    /// Construye el modelo visual a partir de los campos persistidos del nodo.
    pub(in crate::native) fn from_node(node: &LogicalNode) -> Self {
        Self {
            custom_color: parse_node_color(&node.color),
            custom_icon: NodeIcon::from_key(&node.icon),
        }
    }

    /// Color de acento efectivo del nodo.
    pub(in crate::native) fn resolved_color(self, kind: NodeKind) -> Color32 {
        self.custom_color
            .unwrap_or_else(|| default_node_color(kind))
    }

    /// Icono efectivo del nodo.
    pub(in crate::native) fn resolved_icon(self, kind: NodeKind) -> NodeIcon {
        self.custom_icon
            .unwrap_or_else(|| default_node_icon_choice(kind))
    }

    /// Glifo Phosphor del icono efectivo del nodo.
    pub(in crate::native) fn glyph(self, kind: NodeKind) -> &'static str {
        self.resolved_icon(kind).glyph()
    }
}

/// Paleta compacta de atajos de color para el editor de apariencia de nodos.
pub(in crate::native) const NODE_COLOR_PRESETS: &[(&str, &str)] = &[
    ("#60A5FA", "Azul"),
    ("#22C55E", "Verde"),
    ("#F59E0B", "Ámbar"),
    ("#A855F7", "Violeta"),
    ("#EF4444", "Rojo"),
    ("#22D3EE", "Cian"),
    ("#94A3B8", "Gris"),
];

/// Icono predeterminado (opción del catálogo) según el tipo de nodo.
pub(in crate::native) fn default_node_icon_choice(kind: NodeKind) -> NodeIcon {
    match kind {
        NodeKind::Equipment => NodeIcon::Desktop,
        NodeKind::Router => NodeIcon::Router,
        NodeKind::Switch => NodeIcon::Switch,
        NodeKind::Internet => NodeIcon::Internet,
    }
}

/// Glifo del icono predeterminado según el tipo de nodo.
pub(in crate::native) fn default_node_icon(kind: NodeKind) -> &'static str {
    default_node_icon_choice(kind).glyph()
}

/// Color de acento predeterminado según el tipo de nodo.
pub(in crate::native) fn default_node_color(kind: NodeKind) -> Color32 {
    match kind {
        NodeKind::Equipment => Color32::from_rgb(100, 116, 139),
        NodeKind::Router => Color32::from_rgb(129, 140, 248),
        NodeKind::Switch => Color32::from_rgb(56, 189, 248),
        NodeKind::Internet => Color32::from_rgb(251, 191, 36),
    }
}

/// Convierte un color `#RRGGBB` en [`Color32`] si el formato es válido.
pub(in crate::native) fn parse_node_color(raw: &str) -> Option<Color32> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

/// Formatea un color como `#RRGGBB`.
pub(in crate::native) fn format_node_color(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

pub(in crate::native) fn base_name(path: &str) -> String {
    if path.trim().is_empty() {
        return "—".into();
    }
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// Ruta por defecto para exportar la topología de un laboratorio a la
/// biblioteca (`topologias/<nombre-saneado>.json`).
pub(in crate::native) fn resource_export_path(lab_name: &str) -> String {
    let mut stem = String::new();
    for ch in lab_name.chars() {
        if ch.is_ascii_alphanumeric() {
            stem.push(ch.to_ascii_lowercase());
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    while stem.ends_with('-') {
        stem.pop();
    }
    let stem: String = stem.chars().take(48).collect();
    let stem = if stem.is_empty() {
        "laboratorio".to_string()
    } else {
        stem
    };
    format!("topologias/{stem}.json")
}

/// Ruta local por defecto para descargar un recurso (`<home>/descargas/<nombre>`).
pub(in crate::native) fn resource_download_path(home: &std::path::Path, name: &str) -> String {
    home.join("descargas")
        .join(name)
        .to_string_lossy()
        .to_string()
}

pub(in crate::native) fn fmt_bytes(n: u64) -> String {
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

pub(in crate::native) fn fmt_time(ts: u64) -> String {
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

/// Formatea una marca de tiempo local como `dd/mm HH:MM:SS` (o `—` si es 0).
pub(in crate::native) fn fmt_datetime(ts: u64) -> String {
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

/// Comando de montaje 9p listo para copiar en el invitado.
pub(in crate::native) fn shared_mount_command(folder: &crate::protocol::SharedFolder) -> String {
    let name = folder.name.trim();
    let tag = crate::protocol::shared_mount_tag(name);
    let mount = format!("/mnt/{name}");
    let opts = if folder.read_only {
        "trans=virtio,version=9p2000.L,ro"
    } else {
        "trans=virtio,version=9p2000.L"
    };
    format!("sudo mkdir -p {mount} && sudo mount -t 9p -o {opts} {tag} {mount}")
}

#[allow(dead_code)]
pub(in crate::native) fn fmt_gps_time(ts: u64) -> String {
    fmt_datetime(ts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        CableEndpoint, CableInstall, LabType, LogicalCable, LogicalConfig, LogicalNode,
        NodeBackend, PlanPoint, RealisticPlan,
    };
    use std::collections::HashMap;

    fn cable_lab() -> (LabState, LogicalCable) {
        let endpoint_a = CableEndpoint {
            node: "a".into(),
            port: "eth0".into(),
        };
        let endpoint_b = CableEndpoint {
            node: "b".into(),
            port: "eth0".into(),
        };
        let cable = LogicalCable {
            id: "cable-1".into(),
            a: endpoint_a,
            b: endpoint_b,
            ..Default::default()
        };
        let node = |id: &str| LogicalNode {
            id: id.into(),
            name: id.into(),
            kind: crate::protocol::NodeKind::Switch,
            backend: NodeBackend::Bridge,
            subtype: "bridge".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: id.into(),
            x: 0.0,
            y: 0.0,
            ports: Vec::new(),
            router: None,
            status: "up".into(),
            error: None,
        };
        let mut plan = RealisticPlan::default();
        plan.equipment.insert("a".into(), PlanPoint::default());
        plan.equipment
            .insert("b".into(), PlanPoint { x: 3.0, y: 4.0 });
        plan.cables.insert(
            cable.id.clone(),
            CableInstall {
                medium: CableMedium::FiberSinglemode,
                ..Default::default()
            },
        );
        let lab = LabState {
            lab_id: "lab".into(),
            lab_type: LabType::Realistic,
            interfaces: Vec::new(),
            bridges: Vec::new(),
            vms: Vec::new(),
            logical: LogicalConfig {
                nodes: vec![node("a"), node("b")],
                cables: vec![cable.clone()],
                realistic: plan,
                ..Default::default()
            },
            simulations: Vec::new(),
            events: Vec::new(),
            generated_at: 0,
        };
        (lab, cable)
    }

    #[test]
    fn tooltip_de_cable_incluye_medio_longitud_y_estado() {
        let (lab, cable) = cable_lab();
        assert_eq!(
            cable_hover_label(&lab, &cable),
            "Fibra Monomodo OS2 · 5 m · UP"
        );
        assert!(!cable_exceeds_medium_range(&lab, &cable));

        let mut out_of_range = lab.clone();
        out_of_range
            .logical
            .realistic
            .cables
            .get_mut(&cable.id)
            .expect("la fixture contiene la instalación")
            .medium = CableMedium::UtpCat5e;
        out_of_range
            .logical
            .realistic
            .equipment
            .insert("b".into(), PlanPoint { x: 101.0, y: 0.0 });
        assert!(cable_exceeds_medium_range(&out_of_range, &cable));

        let mut lab_off = lab.clone();
        lab_off.logical.nodes[0].status = "down".into();
        assert!(cable_hover_label(&lab_off, &cable).ends_with("· OFF"));
    }

    #[test]
    fn cable_sin_plano_usa_medio_predeterminado_por_tipo() {
        let (mut lab, cable) = cable_lab();
        lab.logical.realistic.cables = HashMap::new();
        lab.lab_type = LabType::LowLevel;
        assert_eq!(cable_medium(&lab, &cable), CableMedium::UtpCat5e);
    }

    #[test]
    fn formatea_tamanos_y_rutas() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(2048), "2.0 KiB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024), "3.0 MiB");
        assert_eq!(fmt_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
        assert_eq!(base_name("/isos/debian.iso"), "debian.iso");
        assert_eq!(base_name("  "), "—");
    }

    #[test]
    fn comando_de_montaje_9p_indica_etiqueta_y_permisos() {
        let ro = crate::protocol::SharedFolder {
            name: "docs".into(),
            path: "/tmp".into(),
            read_only: true,
        };
        let cmd = shared_mount_command(&ro);
        assert!(cmd.contains("version=9p2000.L,ro"));
        assert!(cmd.contains("netlab_docs /mnt/docs"));
        let rw = crate::protocol::SharedFolder {
            read_only: false,
            ..ro
        };
        let cmd = shared_mount_command(&rw);
        assert!(cmd.contains("version=9p2000.L "));
        assert!(!cmd.contains(",ro"));
    }

    #[test]
    fn traduce_estados_y_tipos_del_protocolo() {
        assert_eq!(state_label("running"), "en marcha");
        assert_eq!(state_label("stopped"), "detenida");
        assert_eq!(state_label("DESCONOCIDO"), "DESCONOCIDO");
        assert_eq!(state_label(""), "—");
        assert_eq!(kind_label(NodeKind::Router), "Router");
        assert_eq!(backend_label(NodeBackend::Netns), "Netns Linux");
        assert_eq!(backend_label(NodeBackend::Uplink), "Uplink autorizado");
    }

    #[test]
    fn iconos_y_colores_de_nodo_se_resuelven_con_respaldo() {
        use crate::validate::NODE_ICONS;
        for key in NODE_ICONS {
            assert_eq!(
                NodeIcon::from_key(key).map(NodeIcon::key),
                Some(key),
                "falta el icono {key} en el catálogo nativo"
            );
        }
        for icon in NodeIcon::ALL {
            assert!(!icon.label().is_empty());
            assert!(!icon.glyph().is_empty());
        }
        assert_eq!(
            parse_node_color("#22C55E"),
            Some(Color32::from_rgb(34, 197, 94))
        );
        assert_eq!(format_node_color(Color32::from_rgb(34, 197, 94)), "#22C55E");
        assert!(parse_node_color("rojo").is_none());
        assert!(parse_node_color("#12345").is_none());
        let mut node = LogicalNode {
            id: "n".into(),
            name: "Nodo".into(),
            kind: NodeKind::Router,
            backend: NodeBackend::Netns,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: String::new(),
            x: 0.0,
            y: 0.0,
            ports: Vec::new(),
            router: None,
            status: String::new(),
            error: None,
        };
        let visual = NodeVisual::from_node(&node);
        assert_eq!(
            visual.resolved_color(NodeKind::Router),
            default_node_color(NodeKind::Router)
        );
        assert_eq!(
            visual.glyph(NodeKind::Router),
            default_node_icon(NodeKind::Router)
        );
        node.color = "#22c55e".into();
        node.icon = "firewall".into();
        let visual = NodeVisual::from_node(&node);
        assert_eq!(
            visual.resolved_color(NodeKind::Router),
            Color32::from_rgb(34, 197, 94)
        );
        assert_eq!(
            visual.glyph(NodeKind::Router),
            egui_phosphor::regular::SHIELD_CHECK
        );
        let visual = NodeVisual::from_node(&node);
        assert_eq!(visual.custom_color, Some(Color32::from_rgb(34, 197, 94)));
        assert_eq!(visual.custom_icon, Some(NodeIcon::Firewall));
        assert_eq!(visual.resolved_icon(NodeKind::Router), NodeIcon::Firewall);
        node.color = "#invalido".into();
        node.icon = "desconocido".into();
        let visual = NodeVisual::from_node(&node);
        assert_eq!(visual.custom_color, None);
        assert_eq!(visual.custom_icon, None);
        assert_eq!(
            visual.resolved_color(NodeKind::Router),
            default_node_color(NodeKind::Router)
        );
        assert_eq!(
            visual.glyph(NodeKind::Router),
            default_node_icon(NodeKind::Router)
        );
    }

    #[test]
    fn marca_de_tiempo_local_es_estable() {
        assert_eq!(fmt_datetime(0), "—");
        assert_eq!(fmt_gps_time(0), "—");
    }

    #[test]
    fn recorta_etiquetas_largas_sin_partir_caracteres() {
        assert_eq!(shorten_label("Topología", 20), "Topología");
        assert_eq!(
            shorten_label("Laboratorio de enrutamiento", 12),
            "Laboratorio…"
        );
        assert_eq!(shorten_label("ñandú", 0), "ñandú");
        assert_eq!(shorten_label("", 4), "");
    }

    #[test]
    fn rutas_por_defecto_de_exportacion_y_descarga() {
        assert_eq!(
            resource_export_path("Lab Red 1"),
            "topologias/lab-red-1.json"
        );
        assert_eq!(
            resource_export_path("  ///  "),
            "topologias/laboratorio.json"
        );
        let target = resource_download_path(std::path::Path::new("/tmp/home"), "debian.iso");
        assert_eq!(target, "/tmp/home/descargas/debian.iso");
    }
}

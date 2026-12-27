//! Etiquetas, colores y formato de valores para la interfaz nativa.

use crate::protocol::{LogicalNode, NodeBackend, NodeKind};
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

/// Opción del catálogo de iconos para personalizar nodos lógicos.
pub(in crate::native) struct NodeIconChoice {
    pub key: &'static str,
    pub label: &'static str,
    pub glyph: &'static str,
}

/// Catálogo de iconos seleccionables (claves compartidas con el validador).
pub(in crate::native) const NODE_ICON_CHOICES: &[NodeIconChoice] = &[
    NodeIconChoice {
        key: "desktop",
        label: "Equipo",
        glyph: egui_phosphor::regular::DESKTOP,
    },
    NodeIconChoice {
        key: "laptop",
        label: "Portátil",
        glyph: egui_phosphor::regular::LAPTOP,
    },
    NodeIconChoice {
        key: "server",
        label: "Servidor",
        glyph: egui_phosphor::regular::HARD_DRIVES,
    },
    NodeIconChoice {
        key: "router",
        label: "Router",
        glyph: egui_phosphor::regular::SHARE_NETWORK,
    },
    NodeIconChoice {
        key: "switch",
        label: "Switch",
        glyph: egui_phosphor::regular::BRIDGE,
    },
    NodeIconChoice {
        key: "internet",
        label: "Internet",
        glyph: egui_phosphor::regular::CLOUD,
    },
    NodeIconChoice {
        key: "wifi",
        label: "Wi-Fi",
        glyph: egui_phosphor::regular::WIFI_HIGH,
    },
    NodeIconChoice {
        key: "firewall",
        label: "Cortafuegos",
        glyph: egui_phosphor::regular::SHIELD_CHECK,
    },
    NodeIconChoice {
        key: "database",
        label: "Base de datos",
        glyph: egui_phosphor::regular::DATABASE,
    },
    NodeIconChoice {
        key: "printer",
        label: "Impresora",
        glyph: egui_phosphor::regular::PRINTER,
    },
    NodeIconChoice {
        key: "mobile",
        label: "Móvil",
        glyph: egui_phosphor::regular::DEVICE_MOBILE,
    },
    NodeIconChoice {
        key: "terminal",
        label: "Terminal",
        glyph: egui_phosphor::regular::TERMINAL_WINDOW,
    },
];

/// Paleta de atajos de color para el editor de apariencia de nodos.
pub(in crate::native) const NODE_COLOR_PRESETS: &[(&str, &str)] = &[
    ("#60A5FA", "Azul"),
    ("#38BDF8", "Cielo"),
    ("#22C55E", "Verde"),
    ("#14B8A6", "Turquesa"),
    ("#EAB308", "Amarillo"),
    ("#F59E0B", "Ámbar"),
    ("#F97316", "Naranja"),
    ("#EF4444", "Rojo"),
    ("#EC4899", "Rosa"),
    ("#A855F7", "Morado"),
    ("#94A3B8", "Gris"),
];

/// Icono predeterminado según el tipo de nodo.
pub(in crate::native) fn default_node_icon(kind: NodeKind) -> &'static str {
    use egui_phosphor::regular::{BRIDGE, CLOUD, DESKTOP, SHARE_NETWORK};
    match kind {
        NodeKind::Equipment => DESKTOP,
        NodeKind::Router => SHARE_NETWORK,
        NodeKind::Switch => BRIDGE,
        NodeKind::Internet => CLOUD,
    }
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

/// Glifo del icono de un nodo, respetando el icono personalizado si es válido.
pub(in crate::native) fn resolved_node_icon(node: &LogicalNode) -> &'static str {
    let key = node.icon.trim();
    NODE_ICON_CHOICES
        .iter()
        .find(|choice| choice.key == key)
        .map(|choice| choice.glyph)
        .unwrap_or_else(|| default_node_icon(node.kind))
}

/// Color de acento de un nodo, respetando el color personalizado si es válido.
pub(in crate::native) fn resolved_node_color(node: &LogicalNode) -> Color32 {
    parse_node_color(&node.color).unwrap_or_else(|| default_node_color(node.kind))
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

#[allow(dead_code)]
pub(in crate::native) fn fmt_gps_time(ts: u64) -> String {
    fmt_datetime(ts)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(
                NODE_ICON_CHOICES.iter().any(|choice| choice.key == key),
                "falta el icono {key} en el catálogo nativo"
            );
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
        assert_eq!(
            resolved_node_color(&node),
            default_node_color(NodeKind::Router)
        );
        assert_eq!(
            resolved_node_icon(&node),
            default_node_icon(NodeKind::Router)
        );
        node.color = "#22c55e".into();
        node.icon = "firewall".into();
        assert_eq!(resolved_node_color(&node), Color32::from_rgb(34, 197, 94));
        assert_eq!(
            resolved_node_icon(&node),
            egui_phosphor::regular::SHIELD_CHECK
        );
        node.color = "#invalido".into();
        node.icon = "desconocido".into();
        assert_eq!(
            resolved_node_color(&node),
            default_node_color(NodeKind::Router)
        );
        assert_eq!(
            resolved_node_icon(&node),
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

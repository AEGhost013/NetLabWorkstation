//! Etiquetas, colores y formato de valores para la interfaz nativa.

use crate::protocol::{NodeBackend, NodeKind};
use eframe::egui;

pub(in crate::native) const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
pub(in crate::native) const RUNNING_COLOR: egui::Color32 = egui::Color32::from_rgb(34, 197, 94);
pub(in crate::native) const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
pub(in crate::native) const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
pub(in crate::native) const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);
pub(in crate::native) const MENU_FILL: egui::Color32 = egui::Color32::from_rgb(15, 20, 29);
pub(in crate::native) const RIBBON_FILL: egui::Color32 = egui::Color32::from_rgb(25, 33, 48);
pub(in crate::native) const PANEL_FILL: egui::Color32 = egui::Color32::from_rgb(18, 24, 36);
pub(in crate::native) const CANVAS_FILL: egui::Color32 = egui::Color32::from_rgb(9, 13, 20);
pub(in crate::native) const STATUS_FILL: egui::Color32 = egui::Color32::from_rgb(14, 90, 138);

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

pub(in crate::native) fn base_name(path: &str) -> String {
    if path.trim().is_empty() {
        return "—".into();
    }
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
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

#[allow(dead_code)]
pub(in crate::native) fn fmt_gps_time(ts: u64) -> String {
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
    fn verde_se_reserva_para_estados_activos() {
        assert_eq!(RUNNING_COLOR, egui::Color32::from_rgb(34, 197, 94));
        assert_ne!(OK_COLOR, RUNNING_COLOR);
    }

    #[test]
    fn paleta_flat_office_2013_dark() {
        assert_eq!(MENU_FILL, egui::Color32::from_rgb(15, 20, 29));
        assert_eq!(RIBBON_FILL, egui::Color32::from_rgb(25, 33, 48));
        assert_eq!(PANEL_FILL, egui::Color32::from_rgb(18, 24, 36));
        assert_eq!(CANVAS_FILL, egui::Color32::from_rgb(9, 13, 20));
        assert_eq!(STATUS_FILL, egui::Color32::from_rgb(14, 90, 138));
    }
}

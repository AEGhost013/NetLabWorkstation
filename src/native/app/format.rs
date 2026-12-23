//! Etiquetas, colores y formato de valores para la interfaz nativa.
//!
//! Son funciones puras (misma entrada, misma salida, sin tocar red ni disco)
//! que traducen estados y tipos del protocolo a textos en español y formatean
//! tamaños, rutas y horas para mostrarlos en la UI.

use crate::protocol::{NodeBackend, NodeKind};
use eframe::egui;

/// Colores reutilizados para textos e indicadores de estado de la interfaz.
pub(in crate::native) const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
pub(in crate::native) const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
pub(in crate::native) const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
pub(in crate::native) const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);

/// Convierte el estado técnico que llega del backend (`running`, `stopped`,
/// etc.) en una etiqueta legible. Si no conoce el valor lo devuelve tal cual;
/// una cadena vacía se muestra como un guion.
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

/// Nombre visible del tipo de nodo lógico.
pub(in crate::native) fn kind_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Equipment => "Equipo",
        NodeKind::Router => "Router",
        NodeKind::Switch => "Switch",
        NodeKind::Internet => "Internet",
    }
}

/// Nombre visible del backend real que implementa un nodo.
pub(in crate::native) fn backend_label(backend: NodeBackend) -> &'static str {
    match backend {
        NodeBackend::Vm => "VM QEMU/KVM",
        NodeBackend::Netns => "Netns Linux",
        NodeBackend::Bridge => "Bridge Linux",
        NodeBackend::Uplink => "Uplink autorizado",
    }
}

/// Devuelve solo el nombre de archivo de una ruta (lo que va tras la última
/// `/`), útil para mostrar ISOs e imágenes sin la carpeta completa. Si la
/// ruta está vacía o en blanco muestra `—`; si no se puede extraer el nombre,
/// conserva la ruta original.
pub(in crate::native) fn base_name(path: &str) -> String {
    if path.trim().is_empty() {
        return "—".into();
    }
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// Formatea un tamaño en bytes con la unidad más cómoda (B, KiB, MiB o GiB)
/// usando un número fijo de decimales.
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

/// Formatea un timestamp Unix (segundos) como hora local `HH:MM:SS`.
///
/// `0` se muestra como `—`. Usa la API de libc en bloque `unsafe` porque
/// `localtime_r` es una función C que escribe en la estructura `tm` que le
/// pasamos; se comprueba que no devuelva nulo antes de leerla.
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

/// Formatea un timestamp Unix como fecha y hora local `DD/MM HH:MM:SS`
/// (la usan las instantáneas GPS). Mismo uso de libc que [`fmt_time`].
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
}

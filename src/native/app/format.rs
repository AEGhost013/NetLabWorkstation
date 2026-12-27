//! Etiquetas, colores y formato de valores para la interfaz nativa.

use crate::protocol::{NodeBackend, NodeKind};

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

/// Comando para montar en el invitado una carpeta compartida por virtio-9p.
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

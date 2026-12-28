//! Validaciones compartidas de identificadores, nombres y rutas.
//!
//! Centraliza las reglas que usan el backend HTTP, el gestor de laboratorios,
//! el supervisor y el helper de uplink para que un mismo valor se acepte o se
//! rechace igual en todos los procesos y capas.

use anyhow::{bail, Result};

/// Extensiones admitidas en la subida de ISOs e imágenes de disco.
const ISO_UPLOAD_EXTS: [&str; 3] = ["iso", "img", "qcow2"];

/// `true` si `id` es un identificador alfanumérico no vacío de hasta 64
/// caracteres (laboratorios y ejecuciones de plugins).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Valida un identificador alfanumérico y devuelve error si no es válido.
pub fn validate_id(id: &str) -> Result<()> {
    if !valid_id(id) {
        bail!("id de laboratorio inválido");
    }
    Ok(())
}

/// Valida el nombre visible de un laboratorio (1–48 caracteres, sin
/// caracteres de control). Se aplica tras recortar espacios exteriores.
pub fn validate_lab_name(name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 48 {
        bail!("el nombre del laboratorio debe tener entre 1 y 48 caracteres");
    }
    if name.chars().any(|c| c.is_control()) {
        bail!("el nombre del laboratorio contiene caracteres no permitidos");
    }
    Ok(())
}

/// `true` si `value` es seguro como componente de ruta (1–32 caracteres
/// alfanuméricos o `-`, `_`, `.`, sin `..`, punto inicial ni `-` inicial).
pub fn safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && !value.contains('/')
        && !value.contains("..")
        && value != "."
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// `true` si `name` es un nombre de VM válido (1–24 caracteres, sin `/`,
/// `..`, punto inicial ni `-` inicial).
pub fn valid_vm_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 24
        && !name.contains('/')
        && !name.contains("..")
        && !name.starts_with('.')
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Valida un nombre de VM y devuelve un error con el motivo concreto.
pub fn validate_vm_name(name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.len() > 24 {
        bail!("el nombre de la VM debe tener entre 1 y 24 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de VM inválido (usa letras, números, -, _ o .)");
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        bail!("nombre de VM inválido: {name}");
    }
    Ok(())
}

/// Valida el nombre de una instantánea de VM (`[A-Za-z0-9_-]`, 1–32 chars).
pub fn validate_snapshot_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 32 {
        bail!("el nombre de la instantánea debe tener entre 1 y 32 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("nombre de instantánea inválido (letras, números, - o _)");
    }
    Ok(())
}

/// Valida el nombre de una carpeta compartida con una VM (`[A-Za-z0-9_.-]`,
/// 1–32 chars, sin punto/`-` inicial ni `..`; se usa en la etiqueta 9p).
pub fn validate_shared_folder_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 32 {
        bail!("el nombre de la carpeta compartida debe tener entre 1 y 32 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de carpeta compartida inválido (usa letras, números, -, _ o .)");
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        bail!("nombre de carpeta compartida inválido: {name}");
    }
    Ok(())
}

/// Valida un nombre de nodo lógico (1–24 chars, seguro como ruta y sin `..`).
pub fn validate_logical_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 24 {
        bail!("el nombre del nodo debe tener entre 1 y 24 caracteres");
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de nodo inválido: {name}");
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        bail!("nombre de nodo inválido: {name}");
    }
    Ok(())
}

/// Claves de icono admitidas para personalizar nodos lógicos en la UI.
pub const NODE_ICONS: [&str; 12] = [
    "desktop", "laptop", "server", "router", "switch", "internet", "wifi", "firewall", "database",
    "printer", "mobile", "terminal",
];

/// Valida un color de nodo vacío o en formato `#RRGGBB` (hexadecimal).
///
/// El valor vacío significa «usar el color predeterminado del tipo de nodo».
pub fn validate_node_color(color: &str) -> Result<()> {
    let value = color.trim();
    if value.is_empty() {
        return Ok(());
    }
    let Some(hex) = value.strip_prefix('#') else {
        bail!("color de nodo inválido: usa el formato #RRGGBB");
    };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("color de nodo inválido: usa el formato #RRGGBB");
    }
    Ok(())
}

/// Valida una clave de icono de nodo vacía o presente en [`NODE_ICONS`].
///
/// El valor vacío significa «usar el icono predeterminado del tipo de nodo».
pub fn validate_node_icon(icon: &str) -> Result<()> {
    let value = icon.trim();
    if value.is_empty() || NODE_ICONS.contains(&value) {
        return Ok(());
    }
    bail!("icono de nodo inválido: {value}");
}

/// Valida un nombre de interfaz Linux (máx. 15 caracteres, sin `-` inicial,
/// distinto de `lo` y solo con letras, números, `-`, `_` o `.`).
pub fn validate_ifname(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 15
        || name.starts_with('-')
        || name == "lo"
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        bail!("nombre de interfaz inválido: {name}");
    }
    Ok(())
}

/// Valida el nombre de archivo de una subida: un único componente sin rutas,
/// sin punto inicial y con extensión de ISO o imagen qcow2.
pub fn iso_upload_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() {
        bail!("indica un nombre de archivo");
    }
    if name.len() > 160 {
        bail!("nombre de archivo demasiado largo");
    }
    if name.starts_with('.') || name.contains('/') || name.contains('\\') || name.contains('\0') {
        bail!("nombre de archivo inválido: {raw}");
    }
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if !ISO_UPLOAD_EXTS.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
        bail!("extensión no admitida (usa .iso, .img o .qcow2)");
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_color_e_icono_de_nodo() {
        assert!(validate_node_color("").is_ok());
        assert!(validate_node_color(" #22c55e ").is_ok());
        assert!(validate_node_color("#000000").is_ok());
        assert!(validate_node_color("22c55e").is_err());
        assert!(validate_node_color("#22c55").is_err());
        assert!(validate_node_color("#zzzzzz").is_err());
        assert!(validate_node_icon("").is_ok());
        for icon in NODE_ICONS {
            assert!(validate_node_icon(icon).is_ok());
        }
        assert!(validate_node_icon("cohete").is_err());
    }

    #[test]
    fn valida_nombre_de_laboratorio() {
        assert!(validate_lab_name("Prácticas de enrutamiento").is_ok());
        assert!(validate_lab_name("  lab  ").is_ok());
        assert!(validate_lab_name("").is_err());
        assert!(validate_lab_name("   ").is_err());
        assert!(validate_lab_name(&"a".repeat(49)).is_err());
        assert!(validate_lab_name("lab\nmalo").is_err());
    }

    #[test]
    fn valida_ids_y_componentes() {
        assert!(valid_id("abc123"));
        assert!(valid_id(&"a".repeat(64)));
        assert!(!valid_id(""));
        assert!(!valid_id(&"a".repeat(65)));
        assert!(!valid_id("a-b"));
        assert!(!valid_id("a/b"));

        assert!(safe_component("router1.lab_a"));
        assert!(!safe_component(""));
        assert!(!safe_component(".."));
        assert!(!safe_component("-inicio"));
        assert!(!safe_component("a/b"));
        assert!(!safe_component(&"a".repeat(33)));
    }

    #[test]
    fn valida_nombres_de_vm() {
        assert!(valid_vm_name("vm-1_a.b"));
        assert!(validate_vm_name("  vm1  ").is_ok());
        assert!(!valid_vm_name(""));
        assert!(!valid_vm_name("con espacio"));
        assert!(!valid_vm_name(".oculta"));
        assert!(!valid_vm_name("-inicio"));
        assert!(!valid_vm_name("a..b"));
        assert!(!valid_vm_name(&"a".repeat(25)));
        assert!(validate_vm_name("").is_err());
        assert!(validate_vm_name("../fuera").is_err());
    }

    #[test]
    fn valida_instantaneas_e_interfaces() {
        assert!(validate_snapshot_name("snap_1-ok").is_ok());
        assert!(validate_snapshot_name("").is_err());
        assert!(validate_snapshot_name("con espacio").is_err());
        assert!(validate_snapshot_name(&"a".repeat(33)).is_err());

        assert!(validate_ifname("eth0.10").is_ok());
        assert!(validate_ifname("lo").is_err());
        assert!(validate_ifname("-mala").is_err());
        assert!(validate_ifname(&"a".repeat(16)).is_err());
        assert!(validate_ifname("a b").is_err());
    }

    #[test]
    fn valida_nombres_de_carpeta_compartida() {
        assert!(validate_shared_folder_name("docs").is_ok());
        assert!(validate_shared_folder_name("carpeta-1_a.b").is_ok());
        assert!(validate_shared_folder_name("").is_err());
        assert!(validate_shared_folder_name(".oculta").is_err());
        assert!(validate_shared_folder_name("-inicio").is_err());
        assert!(validate_shared_folder_name("a..b").is_err());
        assert!(validate_shared_folder_name("con espacio").is_err());
        assert!(validate_shared_folder_name("a/b").is_err());
        assert!(validate_shared_folder_name(&"a".repeat(33)).is_err());
    }

    #[test]
    fn valida_nombres_de_nodo() {
        assert!(validate_logical_name("router-1").is_ok());
        assert!(validate_logical_name("").is_err());
        assert!(validate_logical_name(".oculto").is_err());
        assert!(validate_logical_name("a..b").is_err());
        assert!(validate_logical_name(&"a".repeat(25)).is_err());
    }

    #[test]
    fn valida_nombres_de_subida() {
        assert_eq!(iso_upload_name("debian.iso").unwrap(), "debian.iso");
        assert_eq!(iso_upload_name(" alpine.iso ").unwrap(), "alpine.iso");
        assert_eq!(iso_upload_name("base.QCOW2").unwrap(), "base.QCOW2");
        assert!(iso_upload_name("").is_err());
        assert!(iso_upload_name("../fuera.iso").is_err());
        assert!(iso_upload_name("sub/dir.iso").is_err());
        assert!(iso_upload_name("sub\\dir.iso").is_err());
        assert!(iso_upload_name(".oculta.iso").is_err());
        assert!(iso_upload_name("script.sh").is_err());
    }
}

//! Validaciones compartidas de identificadores, nombres y rutas.
//!
//! Centraliza las reglas que usan el backend HTTP, el gestor de laboratorios,
//! el supervisor y el helper de uplink para que un mismo valor se acepte o se
//! rechace igual en todos los procesos y capas.
//!
//! Concepto de Rust útil aquí: las funciones `valid_*` devuelven `bool` para
//! preguntas sí/no, mientras que las `validate_*` devuelven `Result<()>` y usan
//! `bail!` para salir con un error `anyhow` descriptivo. `?` deja propagar ese
//! error al llamador sin escribir `match` en cada paso.

use anyhow::{bail, Result};

/// Extensiones admitidas en la subida de ISOs e imágenes de disco.
const ISO_UPLOAD_EXTS: [&str; 3] = ["iso", "img", "qcow2"];

/// `true` si `id` es un identificador alfanumérico no vacío de hasta 64
/// caracteres (laboratorios y ejecuciones de plugins).
///
/// Solo acepta ASCII alfanumérico (`is_ascii_alphanumeric`): sin guiones,
/// espacios, `/` ni caracteres no ASCII, lo que evita rutas y ambigüedades.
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

/// `true` si `value` es seguro como componente de ruta (1–32 caracteres
/// alfanuméricos o `-`, `_`, `.`, sin `..`, punto inicial ni `-` inicial).
///
/// Rechaza `/` y `..` para impedir traversal de rutas; rechazar el `-` inicial
/// evita que el valor se confunda con una opción de línea de comandos.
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
///
/// A diferencia de [`valid_vm_name`], normaliza los espacios de los extremos
/// con `trim()` y comprueba las mismas reglas en pasos para dar mensajes útiles.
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

/// Valida un nombre de interfaz Linux (máx. 15 caracteres, sin `-` inicial,
/// distinto de `lo` y solo con letras, números, `-`, `_` o `.`).
///
/// El límite de 15 viene de `IFNAMSIZ` (16 bytes incluyendo el terminador nulo)
/// en Linux; `lo` se reserva porque es la interfaz de loopback.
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
///
/// Devuelve el nombre normalizado (`trim()` aplicado) para que el llamador use
/// exactamente el valor validado. Rechaza `/`, `\`, `\0` y nombres ocultos para
/// evitar traversal y conflictos al construir la ruta destino.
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
    // `unwrap_or("")` evita fallar si no hay extensión válida en UTF-8; luego se
    // compara sin distinguir mayúsculas contra la lista permitida.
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

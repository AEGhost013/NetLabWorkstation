//! Assets estáticos (UI y librerías vendorizadas) incrustados en el binario.
//!
//! `rust-embed` lee el directorio `assets/` en tiempo de compilación, de modo
//! que el binario release es autocontenido. La CSP impide cargar scripts
//! externos, así que todo lo que la UI necesita vive aquí.

use rust_embed::RustEmbed;

/// Archivos de `assets/` embebidos en el ejecutable.
#[derive(RustEmbed)]
#[folder = "assets"]
pub struct Assets;

/// Devuelve el contenido embebido de `path` (relativo a `assets/`), si existe.
pub fn get(path: &str) -> Option<rust_embed::EmbeddedFile> {
    Assets::get(path)
}

/// Tipo MIME (sin parámetros) inferido de la extensión de `path`.
pub fn mime(path: &str) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

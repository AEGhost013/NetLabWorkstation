//! Assets estáticos (UI y librerías vendorizadas) incrustados en el binario.
//!
//! `rust-embed` lee el directorio `assets/` en tiempo de compilación, de modo
//! que el binario release es autocontenido. La CSP impide cargar scripts
//! externos, así que todo lo que la UI necesita vive aquí.
//!
//! Esto evita depender de rutas en disco o de un servidor de archivos estáticos
//! en tiempo de ejecución: los bytes van incrustados en el propio ejecutable.

use rust_embed::RustEmbed;

/// Archivos de `assets/` embebidos en el ejecutable.
///
/// La macro `#[derive(RustEmbed)]` genera los métodos estáticos de acceso a
/// partir del directorio indicado en `#[folder = "assets"]`; `pub` permite que
/// otros módulos del crate usen el tipo.
#[derive(RustEmbed)]
#[folder = "assets"]
pub struct Assets;

/// Devuelve el contenido embebido de `path` (relativo a `assets/`), si existe.
///
/// Devuelve `Option`: `Some(archivo)` cuando la ruta está incrustada y `None`
/// si no existe. `path` debe ser relativo al directorio `assets/` (no se lee
/// nada del disco en tiempo de ejecución).
pub fn get(path: &str) -> Option<rust_embed::EmbeddedFile> {
    Assets::get(path)
}

/// Tipo MIME (sin parámetros) inferido de la extensión de `path`.
///
/// `first_or_octet_stream` devuelve el primer tipo conocido o
/// `application/octet-stream` como reserva; `essence_str` quita parámetros
/// como `; charset=utf-8` para dejar solo el tipo/subtipo.
pub fn mime(path: &str) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .essence_str()
        .to_string()
}

//! Selectores de archivos del frontend nativo mediante las ventanas nativas
//! del sistema (`rfd`). Centraliza títulos, filtros y el botón «Examinar…»
//! para que los formularios no dupliquen apertura ni manejo de rutas.

use eframe::egui;
use std::path::Path;

/// Ayuda a elegir un punto de partida coherente con la ruta ya escrita: usa su
/// carpeta si existe y su nombre si es un archivo de guardado.
fn starting_paths(current: &str) -> (Option<std::path::PathBuf>, Option<String>) {
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let path = Path::new(trimmed);
    if trimmed.ends_with(std::path::MAIN_SEPARATOR) {
        return (Some(path.to_path_buf()), None);
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string());
    (parent, name)
}

/// Botón «Examinar…» para cargar un archivo existente en `value`.
///
/// Devuelve `true` si el usuario eligió una ruta y se actualizó `value`.
pub(in crate::native) fn browse_open_button(
    ui: &mut egui::Ui,
    value: &mut String,
    title: &str,
    filter_name: &str,
    extensions: &[&str],
) -> bool {
    let clicked = ui
        .button(format!("{} Examinar…", egui_phosphor::regular::FOLDER_OPEN))
        .on_hover_text(format!("{title}: abre la ventana de archivos del sistema"))
        .clicked();
    if !clicked {
        return false;
    }
    let (dir, _) = starting_paths(value);
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = dir.filter(|dir| dir.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    if !filter_name.is_empty() && !extensions.is_empty() {
        dialog = dialog.add_filter(filter_name, extensions);
    }
    if let Some(path) = dialog.pick_file() {
        *value = path.display().to_string();
        return true;
    }
    false
}

/// Botón «Examinar…» para elegir una carpeta existente del host en `value`.
///
/// Devuelve `true` si el usuario eligió una carpeta y se actualizó `value`.
pub(in crate::native) fn browse_folder_button(
    ui: &mut egui::Ui,
    value: &mut String,
    title: &str,
) -> bool {
    let clicked = ui
        .button(format!("{} Examinar…", egui_phosphor::regular::FOLDER_OPEN))
        .on_hover_text(format!("{title}: abre el selector de carpetas del sistema"))
        .clicked();
    if !clicked {
        return false;
    }
    let mut dialog = rfd::FileDialog::new().set_title(title);
    let trimmed = value.trim();
    if !trimmed.is_empty() {
        let path = Path::new(trimmed);
        if path.is_dir() {
            dialog = dialog.set_directory(path);
        } else if let Some(parent) = path.parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
    }
    if let Some(path) = dialog.pick_folder() {
        *value = path.display().to_string();
        return true;
    }
    false
}

/// Botón «Examinar…» para elegir el destino de un archivo que se va a guardar.
///
/// Si `value` ya contiene una ruta se propone su carpeta y nombre. Devuelve
/// `true` si se actualizó `value`.
pub(in crate::native) fn browse_save_button(
    ui: &mut egui::Ui,
    value: &mut String,
    title: &str,
    suggested_name: &str,
    filter_name: &str,
    extensions: &[&str],
) -> bool {
    let clicked = ui
        .button(format!("{} Examinar…", egui_phosphor::regular::FOLDER_OPEN))
        .on_hover_text(format!("{title}: abre la ventana de guardado del sistema"))
        .clicked();
    if !clicked {
        return false;
    }
    let (dir, current_name) = starting_paths(value);
    let name = current_name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| suggested_name.to_string());
    let mut dialog = rfd::FileDialog::new().set_title(title).set_file_name(name);
    if let Some(dir) = dir.filter(|dir| dir.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    if !filter_name.is_empty() && !extensions.is_empty() {
        dialog = dialog.add_filter(filter_name, extensions);
    }
    if let Some(path) = dialog.save_file() {
        *value = path.display().to_string();
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_paths_separa_carpeta_y_nombre() {
        let (dir, name) = starting_paths("/tmp/isos/debian.iso");
        assert_eq!(dir.unwrap().to_string_lossy(), "/tmp/isos");
        assert_eq!(name.as_deref(), Some("debian.iso"));
        assert_eq!(starting_paths(""), (None, None));
    }
}

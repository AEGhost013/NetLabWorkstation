//! Sistema de temas del frontend nativo.
//!
//! Centraliza la paleta semántica, los tokens de espaciado, los temas
//! integrados (`dark`, `light`, `system`, `contrast` y `contrast-dark`), la
//! carga de temas personalizados desde `<home>/temas/*.json` y el color de
//! acento configurable. Las vistas leen siempre los colores mediante
//! [`palette`], nunca mediante literales, de modo que cambiar de tema solo
//! requiere aplicar la nueva paleta sobre el `egui::Context`.

use super::{Msg, NativeApp};
use eframe::egui;
use serde::Deserialize;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Escala de espaciado y medidas
pub(in crate::native) const SPACE_XS: f32 = 4.0;
pub(in crate::native) const SPACE_SM: f32 = 8.0;
pub(in crate::native) const SPACE_MD: f32 = 12.0;
pub(in crate::native) const SPACE_LG: f32 = 16.0;
pub(in crate::native) const RADIUS_SM: u8 = 2;
pub(in crate::native) const RIBBON_BUTTON_HEIGHT: f32 = 62.0;
pub(in crate::native) const RIBBON_GROUP_HEIGHT: f32 = 84.0;
pub(in crate::native) const TITLE_BAR_HEIGHT: f32 = 30.0;
pub(in crate::native) const TAB_HEIGHT: f32 = 28.0;

/// Paleta completa de un tema. Todos los colores de la interfaz nativa salen
/// de aquí; los temas personalizados pueden sobrescribir cualquier campo vía
/// su nombre en `colors`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub dark_mode: bool,
    // Colores semánticos
    pub accent: Color32,
    pub running: Color32,
    pub err: Color32,
    pub warn: Color32,
    pub muted: Color32,
    // Cabecera, menús, ribbon y paneles
    pub header_fill: Color32,
    pub header_dark: Color32,
    pub header_text: Color32,
    pub header_muted: Color32,
    pub tab_hover: Color32,
    pub menu_fill: Color32,
    pub ribbon_fill: Color32,
    pub ribbon_hover: Color32,
    pub ribbon_active: Color32,
    pub panel_fill: Color32,
    pub canvas_fill: Color32,
    pub canvas_deep: Color32,
    pub status_fill: Color32,
    pub border: Color32,
    pub text: Color32,
    pub disabled_text: Color32,
    pub primary_button: Color32,
    pub primary_button_stroke: Color32,
    pub danger_button: Color32,
    pub danger_button_stroke: Color32,
    pub widget_inactive_fill: Color32,
    pub widget_inactive_stroke: Color32,
    pub widget_hovered_stroke: Color32,
    pub selection_bg: Color32,
    // Tarjetas, selección y lienzos
    pub selected_fill: Color32,
    pub selected_text: Color32,
    pub card_fill: Color32,
    pub card_hover_stroke: Color32,
    pub grid_line: Color32,
    pub topology_node_fill: Color32,
    pub topology_node_idle_fill: Color32,
    pub topology_node_text: Color32,
    pub topology_link_idle: Color32,
    pub topology_port_fill: Color32,
    pub empty_text: Color32,
    // Consola, terminal y barra de estado
    pub console_bg: Color32,
    pub terminal_bg: Color32,
    pub terminal_fg: Color32,
    pub terminal_cursor: Color32,
    pub status_connected_icon: Color32,
    pub status_error_icon: Color32,
}

use egui::Color32;

/// Paleta Office 2013 Dark (tema por defecto histórico).
pub fn dark_palette() -> ThemePalette {
    ThemePalette {
        dark_mode: true,
        accent: rgb(56, 189, 248),
        running: rgb(34, 197, 94),
        err: rgb(248, 113, 113),
        warn: rgb(251, 191, 36),
        muted: rgb(148, 163, 184),
        header_fill: rgb(32, 86, 150),
        header_dark: rgb(22, 62, 110),
        header_text: Color32::WHITE,
        header_muted: rgb(198, 218, 240),
        tab_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
        menu_fill: rgb(15, 20, 29),
        ribbon_fill: rgb(25, 33, 48),
        ribbon_hover: rgb(43, 57, 80),
        ribbon_active: rgb(33, 47, 69),
        panel_fill: rgb(18, 24, 36),
        canvas_fill: rgb(9, 13, 20),
        canvas_deep: rgb(5, 9, 18),
        status_fill: rgb(14, 90, 138),
        border: rgb(36, 43, 56),
        text: rgb(226, 232, 240),
        disabled_text: rgb(92, 106, 128),
        primary_button: rgb(30, 92, 158),
        primary_button_stroke: rgb(48, 116, 190),
        danger_button: rgb(185, 28, 28),
        danger_button_stroke: rgb(220, 60, 60),
        widget_inactive_fill: rgb(35, 47, 68),
        widget_inactive_stroke: rgb(55, 70, 95),
        widget_hovered_stroke: rgb(84, 112, 152),
        selection_bg: rgb(30, 64, 100),
        selected_fill: rgb(30, 64, 100),
        selected_text: Color32::WHITE,
        card_fill: rgb(21, 28, 42),
        card_hover_stroke: rgb(84, 112, 152),
        grid_line: Color32::from_rgba_unmultiplied(148, 163, 184, 22),
        topology_node_fill: rgb(15, 28, 48),
        topology_node_idle_fill: rgb(12, 18, 30),
        topology_node_text: Color32::WHITE,
        topology_link_idle: rgb(100, 116, 139),
        topology_port_fill: rgb(8, 13, 24),
        empty_text: rgb(203, 213, 225),
        console_bg: rgb(4, 8, 16),
        terminal_bg: rgb(4, 8, 16),
        terminal_fg: rgb(220, 225, 235),
        terminal_cursor: rgb(140, 200, 255),
        status_connected_icon: rgb(125, 211, 252),
        status_error_icon: rgb(254, 202, 202),
    }
}

/// Paleta Office 2013 Light.
pub fn light_palette() -> ThemePalette {
    ThemePalette {
        dark_mode: false,
        accent: rgb(0, 120, 212),
        running: rgb(22, 163, 74),
        err: rgb(185, 28, 28),
        warn: rgb(180, 83, 9),
        muted: rgb(100, 116, 139),
        header_fill: rgb(232, 240, 249),
        header_dark: rgb(203, 219, 235),
        header_text: rgb(15, 23, 42),
        header_muted: rgb(51, 65, 85),
        tab_hover: Color32::from_rgba_unmultiplied(15, 23, 42, 24),
        menu_fill: rgb(238, 242, 247),
        ribbon_fill: rgb(248, 250, 252),
        ribbon_hover: rgb(226, 234, 244),
        ribbon_active: rgb(214, 226, 240),
        panel_fill: rgb(241, 245, 249),
        canvas_fill: Color32::WHITE,
        canvas_deep: rgb(248, 250, 252),
        status_fill: rgb(214, 231, 246),
        border: rgb(203, 213, 225),
        text: rgb(15, 23, 42),
        disabled_text: rgb(148, 163, 184),
        primary_button: rgb(0, 120, 212),
        primary_button_stroke: rgb(16, 110, 190),
        danger_button: rgb(220, 38, 38),
        danger_button_stroke: rgb(239, 68, 68),
        widget_inactive_fill: rgb(226, 232, 240),
        widget_inactive_stroke: rgb(203, 213, 225),
        widget_hovered_stroke: rgb(148, 163, 184),
        selection_bg: rgb(205, 228, 247),
        selected_fill: rgb(214, 232, 248),
        selected_text: rgb(15, 23, 42),
        card_fill: Color32::WHITE,
        card_hover_stroke: rgb(100, 116, 139),
        grid_line: Color32::from_rgba_unmultiplied(100, 116, 139, 40),
        topology_node_fill: Color32::WHITE,
        topology_node_idle_fill: rgb(238, 242, 247),
        topology_node_text: rgb(15, 23, 42),
        topology_link_idle: rgb(100, 116, 139),
        topology_port_fill: Color32::WHITE,
        empty_text: rgb(71, 85, 105),
        console_bg: rgb(241, 245, 249),
        terminal_bg: rgb(15, 23, 42),
        terminal_fg: rgb(226, 232, 240),
        terminal_cursor: rgb(96, 165, 250),
        status_connected_icon: rgb(0, 90, 158),
        status_error_icon: rgb(185, 28, 28),
    }
}

/// Alto contraste sobre fondo oscuro (texto blanco puro, bordes y foco vivos).
pub fn contrast_dark_palette() -> ThemePalette {
    ThemePalette {
        dark_mode: true,
        accent: rgb(0, 229, 255),
        running: rgb(0, 255, 127),
        err: rgb(255, 85, 85),
        warn: rgb(255, 215, 0),
        muted: rgb(208, 208, 208),
        header_fill: rgb(0, 0, 0),
        header_dark: rgb(48, 48, 48),
        header_text: Color32::WHITE,
        header_muted: rgb(255, 255, 0),
        tab_hover: rgb(51, 51, 51),
        menu_fill: rgb(0, 0, 0),
        ribbon_fill: rgb(0, 0, 0),
        ribbon_hover: rgb(51, 51, 51),
        ribbon_active: rgb(34, 34, 34),
        panel_fill: rgb(0, 0, 0),
        canvas_fill: rgb(0, 0, 0),
        canvas_deep: rgb(0, 0, 0),
        status_fill: rgb(0, 0, 0),
        border: rgb(255, 255, 255),
        text: Color32::WHITE,
        disabled_text: rgb(168, 168, 168),
        primary_button: rgb(0, 51, 153),
        primary_button_stroke: rgb(255, 255, 0),
        danger_button: rgb(153, 0, 0),
        danger_button_stroke: rgb(255, 255, 0),
        widget_inactive_fill: rgb(0, 0, 0),
        widget_inactive_stroke: rgb(255, 255, 255),
        widget_hovered_stroke: rgb(255, 255, 0),
        selection_bg: rgb(60, 60, 0),
        selected_fill: rgb(255, 255, 0),
        selected_text: rgb(0, 0, 0),
        card_fill: rgb(0, 0, 0),
        card_hover_stroke: rgb(255, 255, 0),
        grid_line: Color32::from_rgba_unmultiplied(255, 255, 255, 48),
        topology_node_fill: rgb(0, 0, 0),
        topology_node_idle_fill: rgb(0, 0, 0),
        topology_node_text: Color32::WHITE,
        topology_link_idle: rgb(224, 224, 224),
        topology_port_fill: rgb(0, 0, 0),
        empty_text: Color32::WHITE,
        console_bg: rgb(0, 0, 0),
        terminal_bg: rgb(0, 0, 0),
        terminal_fg: Color32::WHITE,
        terminal_cursor: rgb(255, 255, 0),
        status_connected_icon: rgb(0, 255, 127),
        status_error_icon: rgb(255, 85, 85),
    }
}

/// Alto contraste sobre fondo claro (texto negro puro y bordes negros).
pub fn contrast_light_palette() -> ThemePalette {
    ThemePalette {
        dark_mode: false,
        accent: rgb(0, 51, 204),
        running: rgb(0, 122, 0),
        err: rgb(192, 0, 0),
        warn: rgb(138, 75, 0),
        muted: rgb(64, 64, 64),
        header_fill: Color32::WHITE,
        header_dark: rgb(224, 224, 224),
        header_text: Color32::BLACK,
        header_muted: Color32::BLACK,
        tab_hover: rgb(224, 224, 224),
        menu_fill: Color32::WHITE,
        ribbon_fill: Color32::WHITE,
        ribbon_hover: rgb(224, 224, 224),
        ribbon_active: rgb(204, 204, 204),
        panel_fill: Color32::WHITE,
        canvas_fill: Color32::WHITE,
        canvas_deep: Color32::WHITE,
        status_fill: Color32::WHITE,
        border: rgb(0, 0, 0),
        text: Color32::BLACK,
        disabled_text: rgb(90, 90, 90),
        primary_button: rgb(0, 51, 204),
        primary_button_stroke: rgb(0, 0, 0),
        danger_button: rgb(192, 0, 0),
        danger_button_stroke: rgb(0, 0, 0),
        widget_inactive_fill: Color32::WHITE,
        widget_inactive_stroke: rgb(0, 0, 0),
        widget_hovered_stroke: rgb(0, 51, 204),
        selection_bg: rgb(204, 224, 255),
        selected_fill: rgb(204, 224, 255),
        selected_text: Color32::BLACK,
        card_fill: Color32::WHITE,
        card_hover_stroke: rgb(0, 0, 0),
        grid_line: Color32::from_rgba_unmultiplied(0, 0, 0, 56),
        topology_node_fill: Color32::WHITE,
        topology_node_idle_fill: rgb(240, 240, 240),
        topology_node_text: Color32::BLACK,
        topology_link_idle: rgb(64, 64, 64),
        topology_port_fill: Color32::WHITE,
        empty_text: Color32::BLACK,
        console_bg: rgb(240, 240, 240),
        terminal_bg: rgb(0, 0, 0),
        terminal_fg: Color32::WHITE,
        terminal_cursor: rgb(255, 255, 0),
        status_connected_icon: rgb(0, 122, 0),
        status_error_icon: rgb(192, 0, 0),
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

thread_local! {
    static CURRENT: RefCell<ThemePalette> = RefCell::new(dark_palette());
}

/// Paleta activa en el hilo de dibujo de la interfaz.
pub(in crate::native) fn palette() -> ThemePalette {
    CURRENT.with(|cell| *cell.borrow())
}

/// Orden y etiquetas de los temas integrados en los menús y Ajustes.
pub(in crate::native) const BUILTIN_THEMES: &[(&str, &str)] = &[
    ("dark", "Oscuro (Office 2013)"),
    ("light", "Claro (Office 2013)"),
    ("system", "Sistema"),
    ("contrast", "Alto contraste"),
    ("contrast-dark", "Alto contraste oscuro"),
];

/// `true` si `id` corresponde a un tema integrado.
pub(in crate::native) fn is_builtin_theme(id: &str) -> bool {
    crate::settings::BUILTIN_THEMES.contains(&id)
}

/// Tema resuelto listo para aplicar a `egui` y consultar en la interfaz.
#[derive(Clone, Debug)]
pub(in crate::native) struct ResolvedTheme {
    pub name: String,
    pub palette: ThemePalette,
    pub system: bool,
    pub missing: bool,
}

/// Tema personalizado cargado desde `<home>/temas/<archivo>.json`.
#[derive(Clone, Debug)]
pub(in crate::native) struct ThemeDefinition {
    pub id: String,
    pub name: String,
    pub palette: ThemePalette,
}

/// Directorio de temas personalizados.
pub(in crate::native) fn custom_themes_dir(home: &Path) -> PathBuf {
    home.join("temas")
}

/// Catálogo visible en menús/Ajustes: integrados primero y personalizados
/// ordenados por nombre.
pub(in crate::native) fn theme_catalog(custom: &[ThemeDefinition]) -> Vec<(String, String)> {
    let mut items: Vec<(String, String)> = BUILTIN_THEMES
        .iter()
        .map(|(id, name)| ((*id).to_string(), (*name).to_string()))
        .collect();
    let mut custom_items: Vec<(String, String)> = custom
        .iter()
        .map(|theme| (theme.id.clone(), theme.name.clone()))
        .collect();
    custom_items.sort_by_key(|(_, name)| name.to_lowercase());
    items.extend(custom_items);
    items
}

/// Resuelve el identificador guardado en ajustes a una paleta concreta.
/// Un identificador desconocido o ausente cae en el tema oscuro integrado.
pub(in crate::native) fn resolve_theme(
    id: &str,
    accent_override: Option<Color32>,
    custom: &[ThemeDefinition],
    system_dark: bool,
) -> ResolvedTheme {
    let (name, mut palette, system, missing) = match id {
        "dark" => (
            "Oscuro (Office 2013)".to_string(),
            dark_palette(),
            false,
            false,
        ),
        "light" => (
            "Claro (Office 2013)".to_string(),
            light_palette(),
            false,
            false,
        ),
        "system" => (
            if system_dark {
                "Sistema (oscuro)".to_string()
            } else {
                "Sistema (claro)".to_string()
            },
            if system_dark {
                dark_palette()
            } else {
                light_palette()
            },
            true,
            false,
        ),
        "contrast" => (
            "Alto contraste".to_string(),
            contrast_light_palette(),
            false,
            false,
        ),
        "contrast-dark" => (
            "Alto contraste oscuro".to_string(),
            contrast_dark_palette(),
            false,
            false,
        ),
        other => match custom.iter().find(|theme| theme.id == other) {
            Some(theme) => (theme.name.clone(), theme.palette, false, false),
            None => (
                "Oscuro (tema no encontrado)".to_string(),
                dark_palette(),
                false,
                true,
            ),
        },
    };
    if let Some(accent) = accent_override {
        palette.accent = accent;
    }
    ResolvedTheme {
        name,
        palette,
        system,
        missing,
    }
}

/// Convierte un color `#RGB`, `#RRGGBB` o `#RRGGBBAA` (con o sin `#`) a
/// `Color32`. Devuelve `None` si el formato no es válido.
pub(in crate::native) fn parse_hex_color(raw: &str) -> Option<Color32> {
    let value = raw.trim();
    let hex = value.strip_prefix('#').unwrap_or(value);
    match hex.len() {
        3 => {
            let mut channels = [0u8; 3];
            for (index, ch) in hex.chars().enumerate() {
                let digit = ch.to_digit(16)? as u8;
                channels[index] = digit * 17;
            }
            Some(Color32::from_rgb(channels[0], channels[1], channels[2]))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color32::from_rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Color32::from_rgba_unmultiplied(r, g, b, a))
        }
        _ => None,
    }
}

/// Acento guardado en ajustes: vacío = usar el acento del tema; un hex
/// inválido también se ignora (el backend ya lo valida al guardar).
pub(in crate::native) fn accent_from_setting(raw: &str) -> Option<Color32> {
    if raw.trim().is_empty() {
        None
    } else {
        parse_hex_color(raw)
    }
}

/// Formatea un color como `#RRGGBB` (sin canal alfa) para guardarlo o mostrarlo.
pub(in crate::native) fn color_to_hex(color: Color32) -> String {
    let [r, g, b, _] = color.to_array();
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[derive(Deserialize)]
struct CustomThemeFile {
    id: String,
    name: String,
    #[serde(default)]
    dark: Option<bool>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    colors: std::collections::BTreeMap<String, String>,
}

fn apply_palette_color(
    palette: &mut ThemePalette,
    key: &str,
    color: Color32,
) -> Result<(), String> {
    match key {
        "accent" => palette.accent = color,
        "running" => palette.running = color,
        "err" => palette.err = color,
        "warn" => palette.warn = color,
        "muted" => palette.muted = color,
        "header_fill" => palette.header_fill = color,
        "header_dark" => palette.header_dark = color,
        "header_text" => palette.header_text = color,
        "header_muted" => palette.header_muted = color,
        "tab_hover" => palette.tab_hover = color,
        "menu_fill" => palette.menu_fill = color,
        "ribbon_fill" => palette.ribbon_fill = color,
        "ribbon_hover" => palette.ribbon_hover = color,
        "ribbon_active" => palette.ribbon_active = color,
        "panel_fill" => palette.panel_fill = color,
        "canvas_fill" => palette.canvas_fill = color,
        "canvas_deep" => palette.canvas_deep = color,
        "status_fill" => palette.status_fill = color,
        "border" => palette.border = color,
        "text" => palette.text = color,
        "disabled_text" => palette.disabled_text = color,
        "primary_button" => palette.primary_button = color,
        "primary_button_stroke" => palette.primary_button_stroke = color,
        "danger_button" => palette.danger_button = color,
        "danger_button_stroke" => palette.danger_button_stroke = color,
        "widget_inactive_fill" => palette.widget_inactive_fill = color,
        "widget_inactive_stroke" => palette.widget_inactive_stroke = color,
        "widget_hovered_stroke" => palette.widget_hovered_stroke = color,
        "selection_bg" => palette.selection_bg = color,
        "selected_fill" => palette.selected_fill = color,
        "selected_text" => palette.selected_text = color,
        "card_fill" => palette.card_fill = color,
        "card_hover_stroke" => palette.card_hover_stroke = color,
        "grid_line" => palette.grid_line = color,
        "topology_node_fill" => palette.topology_node_fill = color,
        "topology_node_idle_fill" => palette.topology_node_idle_fill = color,
        "topology_node_text" => palette.topology_node_text = color,
        "topology_link_idle" => palette.topology_link_idle = color,
        "topology_port_fill" => palette.topology_port_fill = color,
        "empty_text" => palette.empty_text = color,
        "console_bg" => palette.console_bg = color,
        "terminal_bg" => palette.terminal_bg = color,
        "terminal_fg" => palette.terminal_fg = color,
        "terminal_cursor" => palette.terminal_cursor = color,
        "status_connected_icon" => palette.status_connected_icon = color,
        "status_error_icon" => palette.status_error_icon = color,
        _ => return Err(format!("color desconocido: {key}")),
    }
    Ok(())
}

fn load_custom_theme_file(path: &Path) -> Result<ThemeDefinition, String> {
    let bytes = fs::read(path).map_err(|err| format!("no se puede leer: {err}"))?;
    let raw: CustomThemeFile =
        serde_json::from_slice(&bytes).map_err(|err| format!("JSON inválido: {err}"))?;
    let id = crate::settings::validate_theme(&raw.id).map_err(|err| err.to_string())?;
    if is_builtin_theme(&id) {
        return Err(format!("el id «{id}» está reservado por un tema integrado"));
    }
    let name = raw.name.trim();
    if name.is_empty() {
        return Err("falta el nombre del tema".to_string());
    }
    let mut palette = match raw.base.as_deref() {
        Some("dark") => dark_palette(),
        Some("light") => light_palette(),
        Some("contrast") => contrast_light_palette(),
        Some("contrast-dark") => contrast_dark_palette(),
        Some("system") => return Err("base «system» no permitida; usa dark o light".to_string()),
        Some(other) => return Err(format!("base desconocida: {other}")),
        None => {
            if raw.dark.unwrap_or(true) {
                dark_palette()
            } else {
                light_palette()
            }
        }
    };
    if let Some(dark) = raw.dark {
        palette.dark_mode = dark;
    }
    for (key, value) in &raw.colors {
        let color = parse_hex_color(value)
            .ok_or_else(|| format!("color no válido para «{key}»: {value} (usa #RRGGBB)"))?;
        apply_palette_color(&mut palette, key, color)?;
    }
    Ok(ThemeDefinition {
        id,
        name: name.to_string(),
        palette,
    })
}

/// Carga los temas personalizados de `<home>/temas/*.json`. Los archivos
/// inválidos o con ids duplicados se omiten y se devuelven como errores para
/// mostrarlos en Ajustes sin romper la interfaz.
pub(in crate::native) fn load_custom_themes(home: &Path) -> (Vec<ThemeDefinition>, Vec<String>) {
    let dir = custom_themes_dir(home);
    let mut paths: Vec<PathBuf> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    let mut themes: Vec<ThemeDefinition> = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        match load_custom_theme_file(&path) {
            Ok(theme) => {
                if themes.iter().any(|existing| existing.id == theme.id) {
                    errors.push(format!("{filename}: id duplicado «{}»", theme.id));
                } else {
                    themes.push(theme);
                }
            }
            Err(err) => errors.push(format!("{filename}: {err}")),
        }
    }
    (themes, errors)
}

/// Instala las fuentes del tema: fuentes por defecto de egui más Phosphor como
/// fallback de texto proporcional, de modo que los iconos se mezclen con las
/// etiquetas sin mostrar glifos ausentes («tofu»).
pub(in crate::native) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
}

fn visuals_from(palette: &ThemePalette) -> egui::Visuals {
    let mut visuals = if palette.dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = palette.dark_mode;
    visuals.panel_fill = palette.panel_fill;
    visuals.window_fill = palette.panel_fill;
    visuals.extreme_bg_color = palette.canvas_fill;
    visuals.window_stroke = egui::Stroke::new(1.0, palette.border);
    visuals.window_corner_radius = egui::CornerRadius::same(RADIUS_SM);
    visuals.faint_bg_color = palette.ribbon_fill;
    visuals.selection.bg_fill = palette.selection_bg;
    visuals.selection.stroke = egui::Stroke::new(1.0, palette.accent);
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warn;
    visuals.error_fg_color = palette.err;

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(RADIUS_SM);
        widget.bg_stroke = egui::Stroke::new(1.0, palette.border);
    }
    visuals.widgets.noninteractive.bg_fill = palette.panel_fill;
    visuals.widgets.noninteractive.weak_bg_fill = palette.panel_fill;
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, palette.text);

    visuals.widgets.inactive.bg_fill = palette.widget_inactive_fill;
    visuals.widgets.inactive.weak_bg_fill = palette.widget_inactive_fill;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, palette.widget_inactive_stroke);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, palette.text);

    visuals.widgets.hovered.bg_fill = palette.ribbon_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.ribbon_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, palette.widget_hovered_stroke);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, palette.text);

    visuals.widgets.active.bg_fill = palette.ribbon_active;
    visuals.widgets.active.weak_bg_fill = palette.ribbon_active;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, palette.accent);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, palette.text);

    visuals.widgets.open.bg_fill = palette.ribbon_active;
    visuals.widgets.open.weak_bg_fill = palette.ribbon_active;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, palette.border);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, palette.text);
    visuals
}

/// Aplica una paleta ya resuelta al contexto de egui y la guarda como paleta
/// activa del hilo de dibujo.
pub(in crate::native) fn apply_resolved_theme(ctx: &egui::Context, resolved: &ResolvedTheme) {
    CURRENT.with(|cell| *cell.borrow_mut() = resolved.palette);
    let preference = if resolved.system {
        egui::ThemePreference::System
    } else if resolved.palette.dark_mode {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    };
    ctx.set_theme(preference);
    let visuals = visuals_from(&resolved.palette);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.spacing.item_spacing = egui::vec2(SPACE_SM, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 26.0;
        style.spacing.window_margin = egui::Margin::same(SPACE_MD as i8);
        style
            .text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(18.0));
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(12.5));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.0));
    });
    ctx.request_repaint();
}

impl NativeApp {
    /// `true` si el sistema operativo pide modo claro u oscuro.
    fn system_is_dark(ctx: &egui::Context) -> bool {
        ctx.system_theme()
            .map(|theme| theme == egui::Theme::Dark)
            .unwrap_or_else(|| ctx.theme() == egui::Theme::Dark)
    }

    /// Tema actualmente resuelto (incluye el modo claro/oscuro del sistema).
    pub(in crate::native) fn resolved_theme(&self, ctx: &egui::Context) -> ResolvedTheme {
        resolve_theme(
            &self.theme_id,
            accent_from_setting(&self.theme_accent),
            &self.custom_themes,
            Self::system_is_dark(ctx),
        )
    }

    /// Aplica el tema si cambió el identificador, el acento, los temas
    /// personalizados o el modo claro/oscuro del sistema.
    pub(in crate::native) fn sync_theme(&mut self, ctx: &egui::Context) {
        let resolved = self.resolved_theme(ctx);
        let key = format!(
            "{}|{}|{}|{}|{}",
            self.theme_id,
            self.theme_accent,
            resolved.palette.dark_mode,
            resolved.system,
            self.custom_themes.len()
        );
        if self.applied_theme_key.as_deref() != Some(key.as_str()) {
            apply_resolved_theme(ctx, &resolved);
            self.applied_theme_key = Some(key);
        }
    }

    /// Marca la apariencia como pendiente de guardar y la aplica al instante.
    fn mark_appearance_changed(&mut self, ctx: &egui::Context) {
        self.appearance_dirty = true;
        self.appearance_touched = true;
        self.last_appearance_change = Instant::now();
        self.sync_theme(ctx);
        ctx.request_repaint_after(Duration::from_millis(400));
    }

    pub(in crate::native) fn cable_color(
        &self,
        medium: crate::protocol::CableMedium,
    ) -> egui::Color32 {
        let rgba = self
            .cable_colors
            .get(&medium)
            .copied()
            .unwrap_or_else(|| crate::settings::default_cable_color(medium));
        egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
    }

    pub(in crate::native) fn set_cable_color(
        &mut self,
        medium: crate::protocol::CableMedium,
        color: egui::Color32,
    ) {
        let mut settings = crate::settings::load(&self.home);
        settings.cable_colors.insert(medium, color.to_array());
        settings.theme.clone_from(&self.theme_id);
        settings.accent.clone_from(&self.theme_accent);
        match crate::settings::save(&self.home, &settings) {
            Ok(()) => self.cable_colors = settings.cable_colors,
            Err(error) => {
                self.toast(
                    format!("No se pudo guardar el color del cable: {error}"),
                    true,
                );
            }
        }
    }

    pub(in crate::native) fn reset_cable_colors(&mut self) {
        let colors = crate::settings::default_cable_colors();
        let mut settings = crate::settings::load(&self.home);
        settings.cable_colors = colors.clone();
        settings.theme.clone_from(&self.theme_id);
        settings.accent.clone_from(&self.theme_accent);
        match crate::settings::save(&self.home, &settings) {
            Ok(()) => {
                self.cable_colors = colors;
                self.toast("Colores de cable restaurados", false);
            }
            Err(error) => {
                self.toast(
                    format!("No se pudieron restaurar los colores: {error}"),
                    true,
                );
            }
        }
    }

    /// Selecciona un tema integrado o personalizado.
    pub(in crate::native) fn choose_theme(&mut self, id: &str, ctx: &egui::Context) {
        if self.theme_id == id {
            return;
        }
        self.theme_id = id.to_string();
        self.mark_appearance_changed(ctx);
    }

    /// Fija un color de acento personalizado (`#RRGGBB`).
    pub(in crate::native) fn choose_accent(&mut self, accent: &str, ctx: &egui::Context) {
        let normalized = accent.trim().to_ascii_uppercase();
        if self.theme_accent == normalized {
            return;
        }
        self.theme_accent = normalized;
        self.mark_appearance_changed(ctx);
    }

    /// Vuelve al color de acento propio del tema.
    pub(in crate::native) fn reset_accent(&mut self, ctx: &egui::Context) {
        if self.theme_accent.is_empty() {
            return;
        }
        self.theme_accent.clear();
        self.mark_appearance_changed(ctx);
    }

    /// Avanza al siguiente tema del catálogo (integrado + personalizados).
    pub(in crate::native) fn cycle_theme(&mut self, ctx: &egui::Context) {
        let catalog: Vec<String> = theme_catalog(&self.custom_themes)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        if catalog.is_empty() {
            return;
        }
        let next = catalog
            .iter()
            .position(|id| *id == self.theme_id)
            .map(|index| (index + 1) % catalog.len())
            .unwrap_or(0);
        let id = catalog[next].clone();
        self.choose_theme(&id, ctx);
    }

    /// Recarga `<home>/temas/*.json`; los errores se muestran en Ajustes.
    pub(in crate::native) fn reload_custom_themes(&mut self) {
        let (themes, errors) = load_custom_themes(&self.home);
        self.custom_themes = themes;
        self.custom_theme_errors = errors;
        self.applied_theme_key = None;
    }

    /// Persiste la apariencia si hay cambios pendientes tras el debounce.
    pub(in crate::native) fn flush_appearance_if_due(&mut self, now: Instant) {
        if !self.appearance_dirty
            || now.duration_since(self.last_appearance_change) < Duration::from_millis(350)
        {
            return;
        }
        self.appearance_dirty = false;
        let theme = self.theme_id.clone();
        let accent = self.theme_accent.clone();
        self.spawn_task(move |client| Msg::Appearance(client.set_appearance(&theme, &accent)));
    }

    /// Guardado síncrono al cerrar la ventana si quedaba un cambio pendiente.
    pub(in crate::native) fn flush_appearance_blocking(&mut self) {
        if self.appearance_dirty {
            self.appearance_dirty = false;
            let _ = self
                .client
                .set_appearance(&self.theme_id, &self.theme_accent);
        }
    }
}

/// Ancho del borde invisible que inicia el redimensionado de la ventana.
pub(in crate::native) const WINDOW_RESIZE_BORDER: f32 = 4.0;

/// Dirección de redimensionado que corresponde a un punto del borde de la
/// ventana, o `None` si el punto está fuera de la ventana o en su interior.
pub(in crate::native) fn window_resize_direction(
    pos: egui::Pos2,
    screen: egui::Rect,
    border: f32,
) -> Option<egui::ResizeDirection> {
    if !screen.contains(pos) {
        return None;
    }
    let left = pos.x <= screen.left() + border;
    let right = pos.x >= screen.right() - border;
    let top = pos.y <= screen.top() + border;
    let bottom = pos.y >= screen.bottom() - border;
    use egui::ResizeDirection as Dir;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(Dir::NorthWest),
        (_, true, true, _) => Some(Dir::NorthEast),
        (true, _, _, true) => Some(Dir::SouthWest),
        (_, true, _, true) => Some(Dir::SouthEast),
        (true, _, _, _) => Some(Dir::West),
        (_, true, _, _) => Some(Dir::East),
        (_, _, true, _) => Some(Dir::North),
        (_, _, _, true) => Some(Dir::South),
        _ => None,
    }
}

/// Botón de icono plano para la cabecera azul (QAT y acciones de pestañas).
pub(in crate::native) fn header_icon_button(ui: &mut egui::Ui, icon: &str, tooltip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let p = palette();
    if pressed || hovered {
        let fill = if pressed { p.header_dark } else { p.tab_hover };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), fill);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(15.0),
        p.header_text,
    );
    response.on_hover_text(tooltip).clicked()
}

/// Botón de control de la ventana principal (minimizar, maximizar/restaurar y
/// cerrar) integrado en la cabecera del ribbon.
pub(in crate::native) fn window_control_button(
    ui: &mut egui::Ui,
    icon: &str,
    tooltip: &str,
    close: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(38.0, 24.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let p = palette();
    if hovered || pressed {
        let fill = if close {
            if pressed {
                egui::Color32::from_rgb(170, 20, 20)
            } else {
                egui::Color32::from_rgb(196, 43, 28)
            }
        } else if pressed {
            p.header_dark
        } else {
            p.tab_hover
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), fill);
    }
    let icon_color = if close && (hovered || pressed) {
        egui::Color32::WHITE
    } else {
        p.header_text
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(13.0),
        icon_color,
    );
    let response = response.on_hover_text(tooltip);
    super::help::note(ui, &response, tooltip);
    let details = super::help::detail_for(tooltip, tooltip);
    response.clicked() && !super::help::register(ui, &response, tooltip, tooltip, &details)
}

/// Botón grande del ribbon: icono arriba, etiqueta debajo y tooltip.
pub(in crate::native) fn ribbon_button(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    enabled: bool,
    tooltip: &str,
) -> bool {
    ribbon_button_impl(ui, icon, label, enabled, false, tooltip)
}

/// Variante con estado seleccionado para toggles (paneles de la pestaña Vista).
pub(in crate::native) fn ribbon_toggle(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> bool {
    ribbon_button_impl(ui, icon, label, enabled, selected, tooltip)
}

fn ribbon_button_impl(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    enabled: bool,
    selected: bool,
    tooltip: &str,
) -> bool {
    let p = palette();
    let enabled = enabled && ui.is_enabled();
    let font = egui::FontId::proportional(11.5);
    let text_color = if !enabled {
        p.disabled_text
    } else if selected {
        p.header_text
    } else {
        p.text
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let width = (galley.size().x + 18.0).max(58.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, RIBBON_BUTTON_HEIGHT), sense);
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));

    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let painter = ui.painter();
    if pressed {
        painter.rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), p.ribbon_active);
    } else if selected || hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), p.ribbon_hover);
    }
    if selected {
        painter.line_segment(
            [
                egui::pos2(rect.left() + SPACE_XS, rect.top() + 1.0),
                egui::pos2(rect.right() - SPACE_XS, rect.top() + 1.0),
            ],
            egui::Stroke::new(2.0, p.accent),
        );
    }

    let icon_color = if !enabled {
        p.disabled_text
    } else if selected {
        p.accent
    } else {
        p.header_muted
    };
    painter.text(
        egui::pos2(rect.center().x, rect.top() + 19.0),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(21.0),
        icon_color,
    );
    let label_pos = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 36.0);
    painter.galley(label_pos, galley, text_color);

    let tip = if enabled {
        tooltip.to_string()
    } else {
        format!("{tooltip} · Requiere un laboratorio abierto")
    };
    let response = response.on_hover_text(&tip);
    let details = super::help::detail_for(label, &tip);
    let intercepted = super::help::register(ui, &response, label, &tip, &details);
    enabled && response.clicked() && !intercepted
}

/// Fila de menú contextual/desplegable con icono, etiqueta y atajo opcional.
pub(in crate::native) fn menu_item(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    shortcut: Option<&str>,
    enabled: bool,
) -> bool {
    let mut button = egui::Button::new(format!("{icon}  {label}"));
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    let response = ui.add_enabled(enabled, button);
    super::help::note(ui, &response, label);
    if enabled {
        let details = super::help::detail_for(label, label);
        response.clicked() && !super::help::register(ui, &response, label, label, &details)
    } else {
        false
    }
}

/// Variante destructiva de [`menu_item`], con texto en color de peligro.
pub(in crate::native) fn danger_menu_item(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    shortcut: Option<&str>,
    enabled: bool,
) -> bool {
    let mut button =
        egui::Button::new(egui::RichText::new(format!("{icon}  {label}")).color(palette().err));
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    let response = ui.add_enabled(enabled, button);
    super::help::note(ui, &response, label);
    if enabled {
        let details = super::help::detail_for(label, label);
        response.clicked() && !super::help::register(ui, &response, label, label, &details)
    } else {
        false
    }
}

/// Botón primario reutilizable para acciones principales de vistas y diálogos.
pub(in crate::native) fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    primary_button_enabled(ui, text, true, "")
}

/// Variante del botón primario que puede deshabilitarse explicando el motivo.
pub(in crate::native) fn primary_button_enabled(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    disabled_hint: &str,
) -> egui::Response {
    let p = palette();
    let button = egui::Button::new(
        egui::RichText::new(text)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(p.primary_button)
    .stroke(egui::Stroke::new(1.0, p.primary_button_stroke));
    let response = ui.add_enabled(enabled, button);
    if enabled {
        response
    } else {
        response.on_disabled_hover_text(disabled_hint)
    }
}

/// Botón de acción destructiva con color semántico de peligro.
pub(in crate::native) fn danger_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = palette();
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(p.danger_button)
        .stroke(egui::Stroke::new(1.0, p.danger_button_stroke)),
    )
}

/// Relación de contraste WCAG entre dos colores opacos (1.0–21.0).
#[cfg(test)]
fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    fn relative_luminance(color: Color32) -> f32 {
        let [r, g, b, _] = color.to_array();
        let channel = |value: u8| {
            let v = value as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (light, dark) = if la > lb { (la, lb) } else { (lb, la) };
    (light + 0.05) / (dark + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built_in_palettes() -> Vec<(&'static str, ThemePalette)> {
        vec![
            ("dark", dark_palette()),
            ("light", light_palette()),
            ("contrast", contrast_light_palette()),
            ("contrast-dark", contrast_dark_palette()),
        ]
    }

    #[test]
    fn paleta_flat_office_2013_dark() {
        let p = dark_palette();
        assert_eq!(p.menu_fill, egui::Color32::from_rgb(15, 20, 29));
        assert_eq!(p.ribbon_fill, egui::Color32::from_rgb(25, 33, 48));
        assert_eq!(p.panel_fill, egui::Color32::from_rgb(18, 24, 36));
        assert_eq!(p.canvas_fill, egui::Color32::from_rgb(9, 13, 20));
        assert_eq!(p.status_fill, egui::Color32::from_rgb(14, 90, 138));
    }

    #[test]
    fn cabecera_office_contrasta_con_el_cuerpo_del_ribbon() {
        let p = dark_palette();
        assert_ne!(p.header_fill, p.ribbon_fill);
        assert_ne!(p.header_fill, p.header_dark);
        assert_ne!(p.text, p.disabled_text);
        assert!(p.ribbon_hover != p.ribbon_active);
        assert_eq!(p.header_text, egui::Color32::WHITE);
    }

    #[test]
    fn barras_superior_e_inferior_cambian_con_el_tema() {
        let dark = dark_palette();
        let light = light_palette();
        let contrast = contrast_light_palette();
        let contrast_dark = contrast_dark_palette();
        // Cabecera y barra de estado son claramente distintas entre los temas
        // claro/oscuro y entre alto contraste claro/oscuro.
        assert_ne!(dark.header_fill, light.header_fill);
        assert_ne!(dark.status_fill, light.status_fill);
        assert_ne!(light.header_fill, contrast.header_fill);
        assert_ne!(light.status_fill, contrast.status_fill);
        assert_ne!(contrast.header_fill, contrast_dark.header_fill);
        assert_ne!(contrast.status_fill, contrast_dark.status_fill);
        // En los temas claros ambas barras usan superficies claras y texto oscuro.
        assert_ne!(light.header_text, Color32::WHITE);
        assert_ne!(contrast.header_text, Color32::WHITE);
    }

    #[test]
    fn verde_se_reserva_para_estados_activos() {
        assert_eq!(dark_palette().running, egui::Color32::from_rgb(34, 197, 94));
        assert_ne!(dark_palette().accent, dark_palette().running);
    }

    #[test]
    fn todos_los_temas_integrados_cumplen_contraste_aa() {
        for (id, p) in built_in_palettes() {
            let checks = [
                ("texto/panel", p.text, p.panel_fill),
                ("texto/ribbon", p.text, p.ribbon_fill),
                ("texto/lienzo", p.text, p.canvas_fill),
                ("cabecera/texto", p.header_text, p.header_fill),
                ("cabecera/muted", p.header_muted, p.header_fill),
                ("estado/texto", p.header_text, p.status_fill),
                ("nodo/texto", p.topology_node_text, p.topology_node_fill),
                ("vacío/lienzo", p.empty_text, p.canvas_deep),
                ("seleccionado", p.selected_text, p.selected_fill),
                ("error/panel", p.err, p.panel_fill),
            ];
            for (label, fg, bg) in checks {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{id}: {label} tiene contraste {ratio:.2} (< 4.5)"
                );
            }
            assert_ne!(p.panel_fill, p.text, "{id}: texto igual al fondo");
        }
    }

    #[test]
    fn escala_de_espaciado_ordenada() {
        const {
            assert!(SPACE_XS < SPACE_SM && SPACE_SM < SPACE_MD && SPACE_MD < SPACE_LG);
            assert!(RIBBON_BUTTON_HEIGHT < RIBBON_GROUP_HEIGHT);
        }
    }

    #[test]
    fn instala_iconos_phosphor_en_texto_proporcional() {
        use egui_phosphor::regular as icon;
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let font = egui::FontId::proportional(14.0);
        // Cubre los iconos usados por la shell, las vistas y los diálogos.
        let icons = [
            icon::ARROWS_CLOCKWISE,
            icon::ARROW_LEFT,
            icon::ARROW_RIGHT,
            icon::BRIDGE,
            icon::BUG,
            icon::CAMERA,
            icon::CARET_DOWN,
            icon::CARET_UP,
            icon::CHECK_CIRCLE,
            icon::CIRCLE,
            icon::CLOUD,
            icon::CROSSHAIR,
            icon::DESKTOP,
            icon::FOLDER_OPEN,
            icon::GEAR,
            icon::HOUSE,
            icon::KEYBOARD,
            icon::LAYOUT,
            icon::LINK,
            icon::MINUS,
            icon::LINK_SIMPLE_HORIZONTAL,
            icon::LIST_CHECKS,
            icon::MAGNIFYING_GLASS,
            icon::MAGNIFYING_GLASS_MINUS,
            icon::MAGNIFYING_GLASS_PLUS,
            icon::PALETTE,
            icon::PLAY,
            icon::PLUG,
            icon::PLUGS,
            icon::PLUS,
            icon::QUESTION,
            icon::RECTANGLE,
            icon::SHARE_NETWORK,
            icon::SIDEBAR,
            icon::SQUARE,
            icon::STOP,
            icon::TAG,
            icon::TERMINAL,
            icon::TRASH,
            icon::UPLOAD_SIMPLE,
            icon::WARNING,
            icon::WRENCH,
            icon::X,
            icon::X_CIRCLE,
        ];
        for glyph in icons {
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyph(&font, glyph.chars().next().unwrap())),
                "falta el icono Phosphor U+{:04X}",
                glyph.chars().next().unwrap() as u32
            );
        }
    }

    #[test]
    fn bordes_de_ventana_resuelven_direccion_de_redimensionado() {
        let screen = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let border = 4.0;
        let dir = |x: f32, y: f32| window_resize_direction(egui::pos2(x, y), screen, border);
        assert_eq!(dir(10.0, 20.0), Some(egui::ResizeDirection::NorthWest));
        assert_eq!(dir(810.0, 20.0), Some(egui::ResizeDirection::NorthEast));
        assert_eq!(dir(10.0, 620.0), Some(egui::ResizeDirection::SouthWest));
        assert_eq!(dir(810.0, 620.0), Some(egui::ResizeDirection::SouthEast));
        assert_eq!(dir(400.0, 21.0), Some(egui::ResizeDirection::North));
        assert_eq!(dir(400.0, 619.0), Some(egui::ResizeDirection::South));
        assert_eq!(dir(11.0, 300.0), Some(egui::ResizeDirection::West));
        assert_eq!(dir(809.0, 300.0), Some(egui::ResizeDirection::East));
        assert_eq!(dir(400.0, 300.0), None);
        assert_eq!(dir(9.0, 300.0), None);
        assert_eq!(dir(400.0, 621.0), None);
    }

    #[test]
    fn parsea_y_formatea_colores_hex() {
        assert_eq!(
            parse_hex_color("#38bdf8"),
            Some(egui::Color32::from_rgb(56, 189, 248))
        );
        assert_eq!(
            parse_hex_color("fff"),
            Some(egui::Color32::from_rgb(255, 255, 255))
        );
        assert_eq!(
            parse_hex_color("#11223380"),
            Some(egui::Color32::from_rgba_unmultiplied(
                0x11, 0x22, 0x33, 0x80
            ))
        );
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("azul"), None);
        assert_eq!(
            color_to_hex(egui::Color32::from_rgb(56, 189, 248)),
            "#38BDF8"
        );
    }

    #[test]
    fn resuelve_integrados_sistema_acento_y_desconocido() {
        let custom = vec![ThemeDefinition {
            id: "mi-tema".to_string(),
            name: "Mi tema".to_string(),
            palette: {
                let mut p = dark_palette();
                p.header_fill = rgb(10, 20, 30);
                p
            },
        }];
        let dark = resolve_theme("dark", None, &custom, false);
        assert_eq!(dark.palette, dark_palette());
        assert!(!dark.system && !dark.missing);
        let light = resolve_theme("light", None, &custom, true);
        assert_eq!(light.palette, light_palette());
        let system_dark = resolve_theme("system", None, &custom, true);
        assert!(system_dark.system);
        assert!(system_dark.palette.dark_mode);
        let system_light = resolve_theme("system", None, &custom, false);
        assert!(!system_light.palette.dark_mode);
        let accent = egui::Color32::from_rgb(1, 2, 3);
        let custom_resolved = resolve_theme("mi-tema", Some(accent), &custom, false);
        assert_eq!(custom_resolved.name, "Mi tema");
        assert_eq!(custom_resolved.palette.accent, accent);
        assert_eq!(custom_resolved.palette.header_fill, rgb(10, 20, 30));
        let missing = resolve_theme("no-existe", None, &custom, false);
        assert!(missing.missing);
        assert_eq!(missing.palette.accent, dark_palette().accent);
    }

    #[test]
    fn carga_temas_personalizados_y_reporta_errores() {
        let dir = std::env::temp_dir().join(format!("netlab-theme-custom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("temas")).unwrap();
        fs::write(
            dir.join("temas/valido.json"),
            r##"{
                "id": "bosque",
                "name": "Bosque",
                "dark": true,
                "colors": {
                    "header_fill": "#14532d",
                    "accent": "#22c55e",
                    "text": "#ecfdf5"
                }
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("temas/zduplicado.json"),
            r##"{"id": "bosque", "name": "Otro bosque"}"##,
        )
        .unwrap();
        fs::write(
            dir.join("temas/roto.json"),
            r##"{"id": "roto", "name": "Roto", "colors": {"inventado": "#fff"}}"##,
        )
        .unwrap();
        fs::write(dir.join("temas/ignorado.txt"), "no es json").unwrap();
        let (themes, errors) = load_custom_themes(&dir);
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].id, "bosque");
        assert_eq!(themes[0].name, "Bosque");
        assert_eq!(themes[0].palette.header_fill, rgb(0x14, 0x53, 0x2d));
        assert_eq!(themes[0].palette.accent, rgb(0x22, 0xc5, 0x5e));
        assert_eq!(themes[0].palette.text, rgb(0xec, 0xfd, 0xf5));
        assert_eq!(themes[0].palette.panel_fill, dark_palette().panel_fill);
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|e| e.contains("duplicado")));
        assert!(errors.iter().any(|e| e.contains("color desconocido")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tema_personalizado_claro_hereda_paleta_light() {
        let dir = std::env::temp_dir().join(format!("netlab-theme-light-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("temas")).unwrap();
        fs::write(
            dir.join("temas/claro.json"),
            r##"{"id": "claro", "name": "Claro", "dark": false, "colors": {"border": "#000000"}}"##,
        )
        .unwrap();
        let (themes, errors) = load_custom_themes(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(themes.len(), 1);
        assert!(!themes[0].palette.dark_mode);
        assert_eq!(themes[0].palette.panel_fill, light_palette().panel_fill);
        assert_eq!(themes[0].palette.border, Color32::BLACK);
        let _ = fs::remove_dir_all(&dir);
    }
}

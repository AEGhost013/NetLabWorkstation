//! Tokens de diseño y aplicación del tema visual Office 2013 Dark.
//!
//! Centraliza la paleta semántica, la escala de espaciado y los helpers de
//! botones de la cabecera y del ribbon para que las vistas no repitan colores
//! ni medidas mágicas.

use eframe::egui;

// Paleta semántica
pub(in crate::native) const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
pub(in crate::native) const RUNNING_COLOR: egui::Color32 = egui::Color32::from_rgb(34, 197, 94);
pub(in crate::native) const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
pub(in crate::native) const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
pub(in crate::native) const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);

// Zonas de la shell
pub(in crate::native) const HEADER_FILL: egui::Color32 = egui::Color32::from_rgb(32, 86, 150);
pub(in crate::native) const HEADER_DARK: egui::Color32 = egui::Color32::from_rgb(22, 62, 110);
pub(in crate::native) const HEADER_TEXT: egui::Color32 = egui::Color32::from_rgb(255, 255, 255);
pub(in crate::native) const HEADER_MUTED: egui::Color32 = egui::Color32::from_rgb(198, 218, 240);
pub(in crate::native) const TAB_HOVER: egui::Color32 =
    egui::Color32::from_rgba_premultiplied(255, 255, 255, 28);
pub(in crate::native) const MENU_FILL: egui::Color32 = egui::Color32::from_rgb(15, 20, 29);
pub(in crate::native) const RIBBON_FILL: egui::Color32 = egui::Color32::from_rgb(25, 33, 48);
pub(in crate::native) const RIBBON_HOVER: egui::Color32 = egui::Color32::from_rgb(43, 57, 80);
pub(in crate::native) const RIBBON_ACTIVE: egui::Color32 = egui::Color32::from_rgb(33, 47, 69);
pub(in crate::native) const PANEL_FILL: egui::Color32 = egui::Color32::from_rgb(18, 24, 36);
pub(in crate::native) const CANVAS_FILL: egui::Color32 = egui::Color32::from_rgb(9, 13, 20);
pub(in crate::native) const STATUS_FILL: egui::Color32 = egui::Color32::from_rgb(14, 90, 138);
pub(in crate::native) const BORDER: egui::Color32 = egui::Color32::from_rgb(36, 43, 56);
pub(in crate::native) const TEXT_COLOR: egui::Color32 = egui::Color32::from_rgb(226, 232, 240);
pub(in crate::native) const DISABLED_TEXT: egui::Color32 = egui::Color32::from_rgb(92, 106, 128);
pub(in crate::native) const PRIMARY_BUTTON: egui::Color32 = egui::Color32::from_rgb(30, 92, 158);
pub(in crate::native) const DANGER_BUTTON: egui::Color32 = egui::Color32::from_rgb(185, 28, 28);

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

/// Instala las fuentes del tema: fuentes por defecto de egui más Phosphor como
/// fallback de texto proporcional, de modo que los iconos se mezclen con las
/// etiquetas sin mostrar glifos ausentes («tofu»).
pub(in crate::native) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
}

/// Instala `egui::Visuals` y la escala tipográfica/espaciado del tema oscuro.
pub(in crate::native) fn install_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL_FILL;
    visuals.window_fill = PANEL_FILL;
    visuals.extreme_bg_color = CANVAS_FILL;
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(RADIUS_SM);
    visuals.faint_bg_color = RIBBON_FILL;
    visuals.selection.bg_fill = egui::Color32::from_rgb(30, 64, 100);
    visuals.selection.stroke = egui::Stroke::new(1.0, OK_COLOR);

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::same(RADIUS_SM);
        widget.bg_stroke = egui::Stroke::new(1.0, BORDER);
    }
    visuals.widgets.noninteractive.bg_fill = PANEL_FILL;
    visuals.widgets.noninteractive.weak_bg_fill = PANEL_FILL;
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_COLOR);

    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(35, 47, 68);
    visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(35, 47, 68);
    visuals.widgets.inactive.bg_stroke =
        egui::Stroke::new(1.0, egui::Color32::from_rgb(55, 70, 95));
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_COLOR);

    visuals.widgets.hovered.bg_fill = RIBBON_HOVER;
    visuals.widgets.hovered.weak_bg_fill = RIBBON_HOVER;
    visuals.widgets.hovered.bg_stroke =
        egui::Stroke::new(1.0, egui::Color32::from_rgb(84, 112, 152));
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, HEADER_TEXT);

    visuals.widgets.active.bg_fill = RIBBON_ACTIVE;
    visuals.widgets.active.weak_bg_fill = RIBBON_ACTIVE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, OK_COLOR);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, HEADER_TEXT);

    visuals.widgets.open.bg_fill = RIBBON_ACTIVE;
    visuals.widgets.open.weak_bg_fill = RIBBON_ACTIVE;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, HEADER_TEXT);

    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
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
    if pressed || hovered {
        let fill = if pressed { HEADER_DARK } else { TAB_HOVER };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), fill);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(15.0),
        HEADER_TEXT,
    );
    response.on_hover_text(tooltip).clicked()
}

/// Botón de control de la ventana principal (minimizar, maximizar/restaurar y
/// cerrar) integrado en la cabecera azul del ribbon.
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
    if hovered || pressed {
        let fill = if close {
            if pressed {
                egui::Color32::from_rgb(170, 20, 20)
            } else {
                egui::Color32::from_rgb(196, 43, 28)
            }
        } else if pressed {
            HEADER_DARK
        } else {
            TAB_HOVER
        };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), fill);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(13.0),
        HEADER_TEXT,
    );
    response.on_hover_text(tooltip).clicked()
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
    let enabled = enabled && ui.is_enabled();
    let font = egui::FontId::proportional(11.5);
    let text_color = if !enabled {
        DISABLED_TEXT
    } else if selected {
        HEADER_TEXT
    } else {
        TEXT_COLOR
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
        painter.rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), RIBBON_ACTIVE);
    } else if selected || hovered {
        painter.rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), RIBBON_HOVER);
    }
    if selected {
        painter.line_segment(
            [
                egui::pos2(rect.left() + SPACE_XS, rect.top() + 1.0),
                egui::pos2(rect.right() - SPACE_XS, rect.top() + 1.0),
            ],
            egui::Stroke::new(2.0, OK_COLOR),
        );
    }

    let icon_color = if !enabled {
        DISABLED_TEXT
    } else if selected {
        OK_COLOR
    } else {
        HEADER_MUTED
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
    let response = response.on_hover_text(tip);
    enabled && response.clicked()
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
    ui.add_enabled(enabled, button).clicked()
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
        egui::Button::new(egui::RichText::new(format!("{icon}  {label}")).color(ERR_COLOR));
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(shortcut);
    }
    ui.add_enabled(enabled, button).clicked()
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
    let button = egui::Button::new(
        egui::RichText::new(text)
            .strong()
            .color(egui::Color32::WHITE),
    )
    .fill(PRIMARY_BUTTON)
    .stroke(egui::Stroke::new(
        1.0,
        egui::Color32::from_rgb(48, 116, 190),
    ));
    let response = ui.add_enabled(enabled, button);
    if enabled {
        response
    } else {
        response.on_disabled_hover_text(disabled_hint)
    }
}

/// Botón de acción destructiva con color semántico de peligro.
pub(in crate::native) fn danger_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(DANGER_BUTTON)
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(220, 60, 60))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paleta_flat_office_2013_dark() {
        assert_eq!(MENU_FILL, egui::Color32::from_rgb(15, 20, 29));
        assert_eq!(RIBBON_FILL, egui::Color32::from_rgb(25, 33, 48));
        assert_eq!(PANEL_FILL, egui::Color32::from_rgb(18, 24, 36));
        assert_eq!(CANVAS_FILL, egui::Color32::from_rgb(9, 13, 20));
        assert_eq!(STATUS_FILL, egui::Color32::from_rgb(14, 90, 138));
    }

    #[test]
    fn cabecera_office_contrasta_con_el_cuerpo_del_ribbon() {
        assert_ne!(HEADER_FILL, RIBBON_FILL);
        assert_ne!(HEADER_FILL, HEADER_DARK);
        assert_ne!(TEXT_COLOR, DISABLED_TEXT);
        assert!(RIBBON_HOVER != RIBBON_ACTIVE);
        assert_eq!(HEADER_TEXT, egui::Color32::WHITE);
    }

    #[test]
    fn verde_se_reserva_para_estados_activos() {
        assert_eq!(RUNNING_COLOR, egui::Color32::from_rgb(34, 197, 94));
        assert_ne!(OK_COLOR, RUNNING_COLOR);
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
}

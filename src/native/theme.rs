//! Sistema visual del frontend nativo (tema oscuro refinado).
//!
//! Centraliza la paleta, los acentos configurables, la instalación de estilos
//! de egui/eframe y un conjunto de widgets reutilizables (tarjetas, cabeceras
//! de página, insignias de estado, estados vacíos, botones jerarquizados y
//! modales). Las vistas y los diálogos no deben definir colores propios: usan
//! las constantes y helpers de este módulo para mantener contraste y aspecto
//! coherentes.
//!
//! El acento activo se guarda además en un atómico para que el dibujo directo
//! con `painter` (lienzos de topología y «Bajo el capó») pueda consultarlo sin
//! propagar el valor por todas las firmas. [`install`] lo actualiza y aplica
//! la paleta a `egui::Context`.

use eframe::egui;
use std::sync::atomic::{AtomicU8, Ordering};

/// Fondo general de la ventana y de los lienzos externos.
pub(in crate::native) const BG: egui::Color32 = egui::Color32::from_rgb(11, 14, 20);
/// Fondo de paneles fijos (barra superior, lateral y de estado).
pub(in crate::native) const PANEL: egui::Color32 = egui::Color32::from_rgb(15, 19, 28);
/// Fondo de tarjetas y ventanas modales.
pub(in crate::native) const SURFACE: egui::Color32 = egui::Color32::from_rgb(20, 26, 36);
/// Fondo elevado para botones, campos y elementos interactivos.
pub(in crate::native) const SURFACE_2: egui::Color32 = egui::Color32::from_rgb(27, 35, 48);
/// Fondo de campos de texto y terminales embebidas.
pub(in crate::native) const INPUT_BG: egui::Color32 = egui::Color32::from_rgb(13, 17, 25);
/// Borde principal de tarjetas y ventanas.
pub(in crate::native) const BORDER: egui::Color32 = egui::Color32::from_rgb(38, 48, 65);
/// Borde sutil para separadores y tarjetas anidadas.
pub(in crate::native) const BORDER_SOFT: egui::Color32 = egui::Color32::from_rgb(30, 38, 52);
/// Fondo de los lienzos interactivos (topología y «Bajo el capó»).
pub(in crate::native) const CANVAS_BG: egui::Color32 = egui::Color32::from_rgb(8, 11, 17);
/// Texto principal con buen contraste sobre `SURFACE`.
pub(in crate::native) const TEXT: egui::Color32 = egui::Color32::from_rgb(230, 236, 245);
/// Texto secundario.
pub(in crate::native) const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);
/// Texto terciario / ayudas de bajo énfasis.
pub(in crate::native) const FAINT: egui::Color32 = egui::Color32::from_rgb(100, 116, 139);
/// Estado correcto / en marcha.
pub(in crate::native) const OK_COLOR: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
/// Aviso / elemento seleccionado.
pub(in crate::native) const WARN_COLOR: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
/// Error / acción destructiva.
pub(in crate::native) const ERR_COLOR: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
/// Información / enlaces.
pub(in crate::native) const INFO_COLOR: egui::Color32 = egui::Color32::from_rgb(125, 180, 250);

/// Color de nodo lógico según su tipo (equipo, router, switch, Internet).
pub(in crate::native) const NODE_EQUIPMENT: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
pub(in crate::native) const NODE_ROUTER: egui::Color32 = egui::Color32::from_rgb(129, 140, 248);
pub(in crate::native) const NODE_SWITCH: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
pub(in crate::native) const NODE_INTERNET: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);

/// Mezcla lineal de dos colores (`t = 0` devuelve `a`, `t = 1` devuelve `b`).
pub(in crate::native) fn mix(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    egui::Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

/// Acento visual configurable del frontend nativo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::native) enum Accent {
    Neutral,
    Blue,
    Teal,
    Green,
    Violet,
    Amber,
}

impl Accent {
    /// Todos los acentos en el orden mostrado en Ajustes.
    pub(in crate::native) const ALL: [Accent; 6] = [
        Accent::Neutral,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Violet,
        Accent::Amber,
    ];

    /// Identificador estable que se persiste en `settings.json`.
    pub(in crate::native) fn id(self) -> &'static str {
        match self {
            Accent::Neutral => "neutral",
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Green => "green",
            Accent::Violet => "violet",
            Accent::Amber => "amber",
        }
    }

    /// Etiqueta en español para el selector de Ajustes.
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Accent::Neutral => "Neutro",
            Accent::Blue => "Azul",
            Accent::Teal => "Cian",
            Accent::Green => "Verde",
            Accent::Violet => "Violeta",
            Accent::Amber => "Ámbar",
        }
    }

    /// Convierte el valor persistido (o cualquier texto) en un acento; los
    /// valores desconocidos caen a `Neutral`.
    pub(in crate::native) fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "blue" => Accent::Blue,
            "teal" => Accent::Teal,
            "green" => Accent::Green,
            "violet" => Accent::Violet,
            "amber" => Accent::Amber,
            _ => Accent::Neutral,
        }
    }

    /// Color principal del acento.
    pub(in crate::native) fn color(self) -> egui::Color32 {
        match self {
            Accent::Neutral => egui::Color32::from_rgb(203, 213, 225),
            Accent::Blue => egui::Color32::from_rgb(96, 165, 250),
            Accent::Teal => egui::Color32::from_rgb(45, 212, 191),
            Accent::Green => egui::Color32::from_rgb(74, 222, 128),
            Accent::Violet => egui::Color32::from_rgb(167, 139, 250),
            Accent::Amber => egui::Color32::from_rgb(245, 158, 11),
        }
    }

    /// Índice numérico para el atómico global.
    fn index(self) -> u8 {
        match self {
            Accent::Neutral => 0,
            Accent::Blue => 1,
            Accent::Teal => 2,
            Accent::Green => 3,
            Accent::Violet => 4,
            Accent::Amber => 5,
        }
    }

    /// Reconstruye el acento a partir de su índice atómico.
    fn from_index(value: u8) -> Self {
        Self::ALL
            .get(value as usize)
            .copied()
            .unwrap_or(Accent::Neutral)
    }
}

/// Atómico con el acento activo (índice en [`Accent::ALL`]).
static ACTIVE_ACCENT: AtomicU8 = AtomicU8::new(0);

/// Fija el acento activo que consultan los helpers y los lienzos.
pub(in crate::native) fn set_accent(accent: Accent) {
    ACTIVE_ACCENT.store(accent.index(), Ordering::Relaxed);
}

/// Acento activo actual.
pub(in crate::native) fn active_accent() -> Accent {
    Accent::from_index(ACTIVE_ACCENT.load(Ordering::Relaxed))
}

/// Color principal del acento activo.
pub(in crate::native) fn accent_color() -> egui::Color32 {
    active_accent().color()
}

/// Variante oscura del acento para fondos de selección y botones rellenos.
pub(in crate::native) fn accent_soft() -> egui::Color32 {
    mix(PANEL, accent_color(), 0.28)
}

/// Instala la paleta oscura refinada y la tipografía/espaciado base en `ctx`.
///
/// Es idempotente: puede llamarse al arrancar y cada vez que cambia el acento
/// en Ajustes. Fuerza el tema oscuro de egui y sobrescribe todos los colores
/// relevantes para no depender del tema del escritorio.
pub(in crate::native) fn install(ctx: &egui::Context, accent: Accent) {
    set_accent(accent);
    let accent_color = accent.color();
    let accent_soft = mix(PANEL, accent_color, 0.28);
    let accent_border = mix(BORDER, accent_color, 0.55);

    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = None;
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(14);
    visuals.menu_corner_radius = egui::CornerRadius::same(10);
    visuals.faint_bg_color = SURFACE;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.text_edit_bg_color = Some(INPUT_BG);
    visuals.code.bg_color = INPUT_BG;
    visuals.code.stroke = egui::Stroke::new(1.0, BORDER_SOFT);
    visuals.code.corner_radius = egui::CornerRadius::same(6);
    visuals.selection.bg_fill = mix(SURFACE, accent_color, 0.45);
    visuals.selection.stroke = egui::Stroke::new(1.5, TEXT);
    visuals.hyperlink_color = accent_color;
    visuals.warn_fg_color = WARN_COLOR;
    visuals.error_fg_color = ERR_COLOR;
    visuals.window_shadow = egui::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: egui::Color32::from_black_alpha(150),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: egui::Color32::from_black_alpha(140),
    };
    visuals.button_frame = true;
    visuals.collapsing_header_frame = true;
    visuals.indent_has_left_vline = false;
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.disabled_alpha = 0.45;

    visuals.widgets.noninteractive = egui::style::WidgetVisuals {
        bg_fill: PANEL,
        weak_bg_fill: PANEL,
        bg_stroke: egui::Stroke::new(1.0, BORDER_SOFT),
        corner_radius: egui::CornerRadius::same(6),
        fg_stroke: egui::Stroke::new(1.0, TEXT),
        expansion: 0.0,
    };
    visuals.widgets.inactive = egui::style::WidgetVisuals {
        bg_fill: SURFACE_2,
        weak_bg_fill: SURFACE_2,
        bg_stroke: egui::Stroke::new(1.0, BORDER),
        corner_radius: egui::CornerRadius::same(7),
        fg_stroke: egui::Stroke::new(1.0, TEXT),
        expansion: 0.0,
    };
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        bg_fill: mix(SURFACE_2, accent_color, 0.16),
        weak_bg_fill: mix(SURFACE_2, accent_color, 0.16),
        bg_stroke: egui::Stroke::new(1.0, accent_border),
        corner_radius: egui::CornerRadius::same(7),
        fg_stroke: egui::Stroke::new(1.0, TEXT),
        expansion: 0.0,
    };
    visuals.widgets.active = egui::style::WidgetVisuals {
        bg_fill: accent_soft,
        weak_bg_fill: accent_soft,
        bg_stroke: egui::Stroke::new(1.0, accent_color),
        corner_radius: egui::CornerRadius::same(7),
        fg_stroke: egui::Stroke::new(1.0, TEXT),
        expansion: 0.0,
    };
    visuals.widgets.open = egui::style::WidgetVisuals {
        bg_fill: SURFACE_2,
        weak_bg_fill: SURFACE_2,
        bg_stroke: egui::Stroke::new(1.0, accent_border),
        corner_radius: egui::CornerRadius::same(7),
        fg_stroke: egui::Stroke::new(1.0, TEXT),
        expansion: 0.0,
    };

    ctx.set_visuals_of(egui::Theme::Dark, visuals);
    ctx.set_visuals_of(egui::Theme::Light, egui::Visuals::dark());

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(11.0, 6.0);
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.window_margin = egui::Margin::same(16);
        style.spacing.indent = 18.0;
        style.spacing.interact_size = egui::vec2(40.0, 30.0);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.combo_width = 160.0;
        style.text_styles = [
            (
                egui::TextStyle::Heading,
                egui::FontId::new(21.0, egui::FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Body,
                egui::FontId::new(14.0, egui::FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Button,
                egui::FontId::new(14.0, egui::FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Small,
                egui::FontId::new(12.0, egui::FontFamily::Proportional),
            ),
            (
                egui::TextStyle::Monospace,
                egui::FontId::new(13.0, egui::FontFamily::Monospace),
            ),
        ]
        .into_iter()
        .collect();
    });
}

/// Marco base de tarjeta con borde sutil, esquinas redondeadas y padding.
pub(in crate::native) fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
}

/// Dibuja una tarjeta y devuelve el resultado del closure.
pub(in crate::native) fn card<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    card_frame().show(ui, add_contents).inner
}

/// Tarjeta seleccionable: igual que [`card`] pero con borde y fondo teñidos
/// del acento cuando `selected` es `true`. Se usa para VMs y filas de proyecto.
pub(in crate::native) fn selectable_card<R>(
    ui: &mut egui::Ui,
    selected: bool,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let frame = egui::Frame::new()
        .fill(if selected {
            mix(SURFACE, accent_color(), 0.10)
        } else {
            SURFACE
        })
        .stroke(egui::Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected {
                mix(BORDER, accent_color(), 0.65)
            } else {
                BORDER_SOFT
            },
        ))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14));
    frame.show(ui, add_contents).inner
}

/// Cabecera estándar de vista: título grande, subtítulo opcional y acciones a
/// la derecha dentro del closure `actions`.
pub(in crate::native) fn page_header(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    actions: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(23.0).strong().color(TEXT));
            if !subtitle.is_empty() {
                ui.add_space(-2.0);
                ui.label(egui::RichText::new(subtitle).size(12.5).color(MUTED));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            actions(ui);
        });
    });
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(6.0);
}

/// Título de sección con tamaño intermedio y color de texto principal.
pub(in crate::native) fn section_title(ui: &mut egui::Ui, title: &str) {
    ui.label(egui::RichText::new(title).size(15.0).strong().color(TEXT));
}

/// Insignia compacta de estado (píldora con fondo tenue del color indicado).
pub(in crate::native) fn badge(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(mix(SURFACE, color, 0.16))
        .stroke(egui::Stroke::new(1.0, mix(BORDER, color, 0.45)))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.5).strong().color(color));
        });
}

/// Insignia de estado a partir del valor técnico del backend (`running`,
/// `stopped`, `up`, `error`…) con color semántico.
pub(in crate::native) fn state_badge(ui: &mut egui::Ui, raw: &str) {
    let color = match raw.to_lowercase().as_str() {
        "running" | "up" | "active" => OK_COLOR,
        "error" | "missing" | "down" => ERR_COLOR,
        "starting" | "stopping" | "paused" => WARN_COLOR,
        _ => MUTED,
    };
    badge(ui, super::app::state_label(raw), color);
}

/// Aviso de error enmarcado (fondo rojizo tenue y borde).
pub(in crate::native) fn error_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(mix(SURFACE, ERR_COLOR, 0.12))
        .stroke(egui::Stroke::new(1.0, mix(BORDER, ERR_COLOR, 0.55)))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(format!("⚠ {text}")).color(ERR_COLOR));
        });
}

/// Aviso de advertencia enmarcado.
pub(in crate::native) fn warn_banner(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(mix(SURFACE, WARN_COLOR, 0.10))
        .stroke(egui::Stroke::new(1.0, mix(BORDER, WARN_COLOR, 0.5)))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(WARN_COLOR));
        });
}

/// Bloque de estado vacío centrado con icono, título y explicación.
pub(in crate::native) fn empty_state(ui: &mut egui::Ui, icon: &str, title: &str, text: &str) {
    card(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(18.0);
            ui.label(egui::RichText::new(icon).size(30.0).color(FAINT));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(title).size(16.0).strong().color(TEXT));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(text).color(MUTED));
            ui.add_space(18.0);
        });
    });
}

/// Estado vacío con botón de acción principal; devuelve `true` si se pulsó.
pub(in crate::native) fn empty_state_action(
    ui: &mut egui::Ui,
    icon: &str,
    title: &str,
    text: &str,
    action_label: &str,
) -> bool {
    let mut clicked = false;
    card(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(18.0);
            ui.label(egui::RichText::new(icon).size(30.0).color(FAINT));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(title).size(16.0).strong().color(TEXT));
            ui.add_space(2.0);
            ui.label(egui::RichText::new(text).color(MUTED));
            ui.add_space(10.0);
            if primary_button(ui, action_label, true).clicked() {
                clicked = true;
            }
            ui.add_space(12.0);
        });
    });
    clicked
}

/// Botón principal (relleno con el acento activo y texto oscuro si contrasta).
pub(in crate::native) fn primary_button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
) -> egui::Response {
    let accent = accent_color();
    let fg = if accent.r() as u32 + accent.g() as u32 + accent.b() as u32 > 460 {
        egui::Color32::from_rgb(12, 16, 22)
    } else {
        egui::Color32::from_rgb(245, 248, 252)
    };
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).strong().color(fg))
            .fill(accent)
            .stroke(egui::Stroke::new(
                1.0,
                mix(accent, egui::Color32::WHITE, 0.25),
            )),
    )
}

/// Botón destructivo (texto y borde rojos, fondo tenue).
pub(in crate::native) fn danger_button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).color(ERR_COLOR))
            .fill(mix(SURFACE, ERR_COLOR, 0.12))
            .stroke(egui::Stroke::new(1.0, mix(BORDER, ERR_COLOR, 0.5))),
    )
}

/// Botón secundario con énfasis normal (borde visible y fondo elevado).
pub(in crate::native) fn secondary_button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(text).color(TEXT))
            .fill(SURFACE_2)
            .stroke(egui::Stroke::new(1.0, BORDER)),
    )
}

/// Campo de búsqueda con icono y texto de ayuda.
pub(in crate::native) fn search_box(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    query: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(query)
            .id_salt(id_salt)
            .desired_width(width)
            .hint_text(format!("Buscar {hint}…")),
    )
}

/// Ventana modal centrada con el marco del tema.
pub(in crate::native) fn modal(title: &str) -> egui::Window<'static> {
    egui::Window::new(title.to_owned())
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(egui::Stroke::new(1.0, BORDER))
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::same(18))
                .shadow(egui::Shadow {
                    offset: [0, 10],
                    blur: 28,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(150),
                }),
        )
}

/// Fila de botones de pie de diálogo: «Cancelar» a la izquierda y la acción
/// principal/destructiva a la derecha. Devuelve `(cancelar, confirmar)`.
pub(in crate::native) fn dialog_buttons(
    ui: &mut egui::Ui,
    confirm_label: &str,
    confirm_enabled: bool,
    danger: bool,
) -> (bool, bool) {
    let mut cancel = false;
    let mut confirm = false;
    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("Cancelar").clicked() {
            cancel = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clicked = if danger {
                danger_button(ui, confirm_label, confirm_enabled).clicked()
            } else {
                primary_button(ui, confirm_label, confirm_enabled).clicked()
            };
            if clicked {
                confirm = true;
            }
        });
    });
    (cancel, confirm)
}

/// Tarjeta de métrica compacta (etiqueta + valor grande coloreado).
pub(in crate::native) fn stat_card(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    color: egui::Color32,
) {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(11.5).color(MUTED));
            ui.label(egui::RichText::new(value).size(18.0).strong().color(color));
        });
}

/// Selector visual de acento (muestras pulsables). Devuelve `Some(accent)` si
/// el usuario elige uno distinto del actual.
pub(in crate::native) fn accent_picker(ui: &mut egui::Ui, current: Accent) -> Option<Accent> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        for accent in Accent::ALL {
            let selected = accent == current;
            let color = accent.color();
            let text_color = if color.r() as u32 + color.g() as u32 + color.b() as u32 > 460 {
                egui::Color32::from_rgb(12, 16, 22)
            } else {
                egui::Color32::from_rgb(245, 248, 252)
            };
            let button = egui::Button::new(
                egui::RichText::new(accent.label())
                    .color(text_color)
                    .strong(),
            )
            .fill(color)
            .stroke(egui::Stroke::new(
                if selected { 2.5 } else { 1.0 },
                if selected { TEXT } else { BORDER },
            ))
            .min_size(egui::vec2(74.0, 30.0));
            if ui
                .add(button)
                .on_hover_text("Color de acento de botones, selección y elementos activos")
                .clicked()
                && !selected
            {
                chosen = Some(accent);
            }
        }
    });
    chosen
}

/// Fila clave/valor con etiqueta atenuada y valor principal.
pub(in crate::native) fn kv_row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(key).color(MUTED).size(12.0));
        ui.label(egui::RichText::new(value).color(TEXT));
    });
}

/// Indicador de punto de estado con texto.
pub(in crate::native) fn status_dot(ui: &mut egui::Ui, color: egui::Color32, text: &str) {
    ui.label(
        egui::RichText::new(format!("● {text}"))
            .color(color)
            .size(12.0),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acentos_se_convierten_y_normalizan() {
        assert_eq!(Accent::from_id("blue"), Accent::Blue);
        assert_eq!(Accent::from_id(" VIOLET "), Accent::Violet);
        assert_eq!(Accent::from_id("desconocido"), Accent::Neutral);
        for accent in Accent::ALL {
            assert_eq!(Accent::from_id(accent.id()), accent);
            assert_eq!(Accent::from_id(accent.label()), Accent::Neutral);
            assert_eq!(Accent::from_index(accent.index()), accent);
        }
    }

    #[test]
    fn mezcla_colores_en_los_extremos_y_centro() {
        let a = egui::Color32::from_rgb(0, 0, 0);
        let b = egui::Color32::from_rgb(100, 200, 40);
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        assert_eq!(mix(a, b, 0.5), egui::Color32::from_rgb(50, 100, 20));
    }

    #[test]
    fn set_accent_actualiza_el_color_global() {
        set_accent(Accent::Teal);
        assert_eq!(accent_color(), Accent::Teal.color());
        set_accent(Accent::Neutral);
        assert_eq!(accent_color(), Accent::Neutral.color());
        install_smoke();
        set_accent(Accent::Neutral);
    }

    fn install_smoke() {
        let ctx = egui::Context::default();
        install(&ctx, Accent::Blue);
    }
}

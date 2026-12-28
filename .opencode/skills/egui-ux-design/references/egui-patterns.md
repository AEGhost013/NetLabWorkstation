# Patrones de Implementación UX en `egui`

> Nota de versión: Verifica en `Cargo.toml` si el proyecto usa `egui` <= 0.33 (`eframe::App::update`) o `egui` >= 0.34 (`eframe::App::ui` + `logic`). En versiones recientes, `Frame` usa `corner_radius` en lugar de `rounding`.

## 1. Sistema de Tokens y Tema Centralizado

```rust
use egui::{Color32, Context, CornerRadius, Margin, Stroke, Style, Visuals};

pub struct DesignTokens {
    pub accent: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub text_muted: Color32,
    pub radius_sm: u8,
    pub radius_md: u8,
    pub space_xs: f32,
    pub space_sm: f32,
    pub space_md: f32,
    pub space_lg: f32,
}

impl DesignTokens {
    pub fn for_visuals(dark: bool) -> Self {
        if dark {
            Self {
                accent: Color32::from_rgb(59, 130, 246),
                danger: Color32::from_rgb(239, 68, 68),
                warning: Color32::from_rgb(245, 158, 11),
                success: Color32::from_rgb(34, 197, 94),
                text_muted: Color32::from_rgb(156, 163, 175),
                radius_sm: 4,
                radius_md: 8,
                space_xs: 4.0,
                space_sm: 8.0,
                space_md: 16.0,
                space_lg: 24.0,
            }
        } else {
            Self {
                accent: Color32::from_rgb(37, 99, 235),
                danger: Color32::from_rgb(220, 38, 38),
                warning: Color32::from_rgb(217, 119, 6),
                success: Color32::from_rgb(22, 163, 74),
                text_muted: Color32::from_rgb(107, 114, 128),
                radius_sm: 4,
                radius_md: 8,
                space_xs: 4.0,
                space_sm: 8.0,
                space_md: 16.0,
                space_lg: 24.0,
            }
        }
    }

    pub fn apply(&self, ctx: &Context, dark: bool) {
        let mut style = Style::default();
        let mut visuals = if dark { Visuals::dark() } else { Visuals::light() };

        visuals.selection.bg_fill = self.accent;
        visuals.widgets.active.corner_radius = CornerRadius::same(self.radius_sm);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(self.radius_sm);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(self.radius_sm);
        visuals.window_corner_radius = CornerRadius::same(self.radius_md);

        style.spacing.item_spacing = egui::vec2(self.space_sm, self.space_sm);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.window_margin = Margin::same(self.space_md as i8);
        style.spacing.interact_size.y = 26.0;
        style.visuals = visuals;

        ctx.set_style(style);
    }
}
```

## 2. Botón Deshabilitado con Explicación (Affordance)

```rust
let can_save = !self.name.trim().is_empty() && !self.is_saving;

let save_btn = ui.add_enabled(
    can_save,
    egui::Button::new("Guardar cambios").fill(tokens.accent),
);

if !can_save {
    let reason = if self.is_saving {
        "Guardando cambios..."
    } else {
        "Ingresa un nombre válido antes de guardar"
    };
    save_btn.on_disabled_hover_text(reason);
}
```

## 3. Formulario Estable con `egui::Grid`

Evita usar `ui.horizontal` sueltos para formularios (desalinean los inputs):

```rust
egui::Grid::new("settings_form")
    .num_columns(2)
    .spacing([16.0, 10.0])
    .show(ui, |ui| {
        ui.label("Nombre del perfil");
        ui.add(egui::TextEdit::singleline(&mut self.profile_name).desired_width(240.0));
        ui.end_row();

        ui.label("Intervalo (ms)");
        ui.add(egui::DragValue::new(&mut self.interval_ms).range(50..=5000));
        ui.end_row();
    });
```

## 4. Estado Vacío Centrado (Empty State)

```rust
fn show_empty_state(ui: &mut egui::Ui, tokens: &DesignTokens, on_create: &mut bool) {
    ui.vertical_centered(|ui| {
        ui.add_space(tokens.space_lg * 2.0);
        ui.heading("Aún no hay conexiones configuradas");
        ui.add_space(tokens.space_xs);
        ui.label(
            egui::RichText::new("Crea una nueva conexión para empezar a inspeccionar eventos.")
                .color(tokens.text_muted),
        );
        ui.add_space(tokens.space_md);
        if ui.button("Nueva conexión").clicked() {
            *on_create = true;
        }
    });
}
```

## 5. Confirmación Destructiva con `egui::Modal` y Escape

```rust
if self.confirm_delete.is_some() {
    let modal = egui::Modal::new(egui::Id::new("confirm_delete_modal")).show(ui.ctx(), |ui| {
        ui.set_max_width(360.0);
        ui.heading("¿Eliminar elemento?");
        ui.add_space(8.0);
        ui.label("Esta acción no se puede deshacer y borrará la configuración local.");
        ui.add_space(16.0);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let delete_btn = egui::Button::new(
                egui::RichText::new("Eliminar").color(egui::Color32::WHITE),
            )
            .fill(tokens.danger);

            if ui.add(delete_btn).clicked() {
                // Ejecutar borrado
                self.confirm_delete = None;
            }
            if ui.button("Cancelar").clicked() {
                self.confirm_delete = None;
            }
        });
    });

    if modal.should_close() {
        self.confirm_delete = None;
    }
}
```

## 6. Bucles Seguros con `push_id` y Números Sin Jitter

```rust
for item in &mut self.items {
    ui.push_id(item.id, |ui| {
        ui.horizontal(|ui| {
            ui.label(&item.title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Monospace evita que el ancho cambie frame a frame
                ui.monospace(format!("{:>6.1} ms", item.latency_ms));
            });
        });
    });
}
```
```

---


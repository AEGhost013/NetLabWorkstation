//! Diálogos del laboratorio realista: catálogo comparativo de cables, editor
//! del plano 2D (escala, sala, paredes, interferencias y costos), ruta física
//! de un cable y exportación del presupuesto a la biblioteca.

use super::*;
use crate::protocol::*;
use crate::realistic::*;
use eframe::egui;

fn next_plan_id(prefix: &str, used: impl IntoIterator<Item = String>) -> String {
    let used: Vec<String> = used.into_iter().collect();
    let mut n = 1usize;
    loop {
        let candidate = format!("{prefix}-{n}");
        if !used.iter().any(|id| id == &candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn format_extension(format: &str) -> &'static str {
    match format {
        "json" => "json",
        "svg" => "svg",
        "md" | "markdown" => "md",
        _ => "csv",
    }
}

fn with_format_extension(path: &str, format: &str) -> String {
    let ext = format_extension(format);
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let stem = match trimmed.rsplit_once('.') {
        Some((stem, old)) if !stem.is_empty() && old.len() <= 5 => stem,
        _ => trimmed,
    };
    format!("{stem}.{ext}")
}

fn shade_color(color: egui::Color32, amount: i16) -> egui::Color32 {
    let [r, g, b, a] = color.to_array();
    let adjust = |channel: u8| (i16::from(channel) + amount).clamp(0, 255) as u8;
    egui::Color32::from_rgba_unmultiplied(adjust(r), adjust(g), adjust(b), a)
}

fn paint_cable_thumbnail(ui: &mut egui::Ui, medium: CableMedium, color: egui::Color32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(68.0, 48.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(RADIUS_SM),
        palette().canvas_deep,
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(RADIUS_SM),
        egui::Stroke::new(1.0, palette().border),
        egui::StrokeKind::Inside,
    );
    let center_y = rect.center().y;
    match medium {
        CableMedium::UtpCat5e | CableMedium::UtpCat6 | CableMedium::UtpCat6a => {
            for pair in 0..4 {
                let pair_color = if pair % 2 == 0 {
                    color
                } else {
                    shade_color(color, -35)
                };
                let y = center_y - 10.0 + pair as f32 * 5.0;
                let mut previous = egui::pos2(rect.left() + 6.0, y);
                for step in 1..=8 {
                    let x = rect.left() + 7.0 + step as f32 * 4.0;
                    let next_y = y + if step % 2 == 0 { -1.5 } else { 1.5 };
                    let next = egui::pos2(x, next_y);
                    painter.line_segment([previous, next], egui::Stroke::new(1.4, pair_color));
                    previous = next;
                }
            }
            let plug = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 21.0, rect.top() + 11.0),
                egui::vec2(15.0, 25.0),
            );
            painter.rect_filled(plug, egui::CornerRadius::same(2), shade_color(color, -50));
            painter.rect_stroke(
                plug,
                egui::CornerRadius::same(2),
                egui::Stroke::new(1.2, color),
                egui::StrokeKind::Inside,
            );
            for pin in 0..4 {
                let x = plug.left() + 3.0 + pin as f32 * 3.0;
                painter.line_segment(
                    [
                        egui::pos2(x, plug.top() + 3.0),
                        egui::pos2(x, plug.top() + 8.0),
                    ],
                    egui::Stroke::new(1.0, egui::Color32::WHITE),
                );
            }
            painter.line_segment(
                [
                    egui::pos2(plug.left() + 4.0, plug.bottom()),
                    egui::pos2(plug.left() + 4.0, plug.bottom() + 2.0),
                ],
                egui::Stroke::new(1.0, color),
            );
        }
        CableMedium::FiberMultimode | CableMedium::FiberSinglemode => {
            let accent = if medium == CableMedium::FiberSinglemode {
                egui::Color32::from_rgb(0x25, 0x6d, 0xd8)
            } else {
                color
            };
            painter.line_segment(
                [
                    egui::pos2(rect.left() + 5.0, center_y),
                    egui::pos2(rect.right() - 34.0, center_y),
                ],
                egui::Stroke::new(3.0, color),
            );
            for offset in [-7.0, 7.0] {
                let plug = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - 31.0, center_y + offset - 5.0),
                    egui::vec2(22.0, 10.0),
                );
                painter.rect_filled(plug, egui::CornerRadius::same(2), shade_color(accent, -50));
                painter.rect_stroke(
                    plug,
                    egui::CornerRadius::same(2),
                    egui::Stroke::new(1.2, accent),
                    egui::StrokeKind::Inside,
                );
                painter.line_segment(
                    [
                        egui::pos2(plug.right() - 4.0, plug.top() + 2.0),
                        egui::pos2(plug.right() - 4.0, plug.bottom() - 2.0),
                    ],
                    egui::Stroke::new(1.2, color),
                );
            }
        }
        CableMedium::DacTwinax => {
            painter.line_segment(
                [
                    egui::pos2(rect.left() + 4.0, center_y),
                    egui::pos2(rect.right() - 29.0, center_y),
                ],
                egui::Stroke::new(5.0, color),
            );
            let module = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 32.0, rect.top() + 10.0),
                egui::vec2(25.0, 28.0),
            );
            painter.rect_filled(module, egui::CornerRadius::same(2), shade_color(color, -55));
            painter.rect_stroke(
                module,
                egui::CornerRadius::same(2),
                egui::Stroke::new(1.2, color),
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    egui::pos2(module.left() + 4.0, module.top() + 5.0),
                    egui::pos2(module.right() - 4.0, module.top() + 5.0),
                ],
                egui::Stroke::new(1.2, egui::Color32::WHITE),
            );
            painter.circle_filled(
                egui::pos2(module.center().x, module.center().y + 4.0),
                2.0,
                color,
            );
        }
        CableMedium::SerialConsole => {
            painter.line_segment(
                [
                    egui::pos2(rect.left() + 4.0, center_y),
                    egui::pos2(rect.left() + 29.0, center_y),
                ],
                egui::Stroke::new(2.5, color),
            );
            let db9 = vec![
                egui::pos2(rect.left() + 31.0, rect.top() + 11.0),
                egui::pos2(rect.right() - 5.0, rect.top() + 14.0),
                egui::pos2(rect.right() - 9.0, rect.bottom() - 11.0),
                egui::pos2(rect.left() + 35.0, rect.bottom() - 11.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                db9.clone(),
                shade_color(color, -55),
                egui::Stroke::new(1.2, color),
            ));
            for pin in 0..5 {
                let x = rect.left() + 35.0 + pin as f32 * 4.0;
                painter.circle_filled(egui::pos2(x, center_y - 4.0), 0.9, egui::Color32::WHITE);
                painter.circle_filled(
                    egui::pos2(x + 2.0, center_y + 4.0),
                    0.9,
                    egui::Color32::WHITE,
                );
            }
        }
    }
    let _ = response.on_hover_text(crate::realistic::cable_spec(medium).label);
}

impl NativeApp {
    pub(super) fn dialog_realistic(&mut self, ctx: &egui::Context) {
        self.dialog_cable_catalog(ctx);
        self.dialog_realistic_plan_editor(ctx);
        self.dialog_cable_route(ctx);
        self.dialog_cable_info(ctx);
        self.dialog_budget_export(ctx);
        self.dialog_plan_export(ctx);
        self.dialog_plan_import(ctx);
    }

    fn dialog_cable_catalog(&mut self, ctx: &egui::Context) {
        if !self.show_cable_catalog {
            return;
        }
        let mut open = true;
        let mut close_requested = false;
        let mut catalog_info: Option<CableMedium> = None;
        let mut selected_medium = None;
        egui::Window::new("Catálogo comparativo de cables y medios")
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(860.0)
            .default_height(560.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Velocidad, alcance, inmunidad EMI, conectores y costes de referencia. \
                         Los costes son editables por laboratorio a través del medio y la ruta de cada cable.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(SPACE_XS);
                egui::ScrollArea::vertical()
                    .id_salt("cable-catalog-scroll")
                    .show(ui, |ui| {
                        for spec in &CATALOG {
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let color = self.cable_color(spec.medium);
                                    paint_cable_thumbnail(ui, spec.medium, color);
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.strong(spec.label);
                                            if help::cable_info_button(ui, spec.medium) {
                                                catalog_info = Some(spec.medium);
                                            }
                                            if ui.button("Seleccionar").clicked() {
                                                selected_medium = Some(spec.medium);
                                            }
                                        });
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} · hasta {} · EMI {}",
                                                spec.max_speed_label,
                                                format_meters(spec.max_distance_m),
                                                spec.emi_resistance.label()
                                            ))
                                            .small()
                                            .color(palette().muted),
                                        );
                                        ui.label(format!(
                                            "Conector/transceptor: {} · Cable: {}/m · Conector: {} por extremo",
                                            spec.connector_label,
                                            format_eur(spec.cost_per_meter_eur),
                                            format_eur(spec.connector_cost_eur)
                                        ));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Ventajas: {}",
                                                    spec.pros.join(" · ")
                                                ))
                                                .small(),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Limitaciones: {}",
                                                    spec.cons.join(" · ")
                                                ))
                                                .small()
                                                .color(palette().muted),
                                            );
                                        });
                                    });
                                });
                            });
                        }
                    });
                if escape_pressed(ui) {
                    close_requested = true;
                }
            });
        if let Some(medium) = catalog_info {
            self.cable_info = Some(medium);
        }
        if let Some(medium) = selected_medium {
            self.select_catalog_cable_medium(medium);
        }
        if !open || close_requested {
            self.show_cable_catalog = false;
        }
    }

    fn select_catalog_cable_medium(&mut self, medium: CableMedium) {
        self.show_cable_catalog = false;
        if self.selected_cable.is_some() {
            self.pending_cable_medium = None;
        }
        if let (Some(cable_id), Some(lab_id), Some(lab)) = (
            self.selected_cable.clone(),
            self.current_lab.clone(),
            self.lab_state.as_mut(),
        ) {
            let mut plan = lab.logical.realistic.clone();
            let install = plan.cables.entry(cable_id.clone()).or_default();
            install.medium = medium;
            install.custom = None;
            lab.logical.realistic = plan.clone();
            self.spawn_action("Aplicar medio de cable", move |client| {
                client.set_realistic_plan_with_force(&lab_id, &plan, true)?;
                Ok(format!(
                    "{} aplicado a {cable_id}",
                    cable_spec(medium).label
                ))
            });
        } else {
            self.selected_cable = None;
            self.selected_node = None;
            self.pending_cable_medium = Some(medium);
            self.view = crate::native::app::View::Topology;
            self.toast(
                format!(
                    "Medio {} listo: {} en el lienzo para crear el cable",
                    cable_spec(medium).label,
                    if self.port_pick.is_some() {
                        "selecciona el puerto destino"
                    } else {
                        "selecciona dos puertos"
                    }
                ),
                false,
            );
        }
    }

    fn dialog_realistic_plan_editor(&mut self, ctx: &egui::Context) {
        let Some(mut plan) = self.realistic_plan_editor.take() else {
            return;
        };
        if self.realistic_editor_last.is_none() {
            self.realistic_editor_last = Some(plan.clone());
        }
        let mut force = self.realistic_plan_force;
        let logical_base = self.lab_state.as_ref().map(|lab| lab.logical.clone());
        let nodes: Vec<(String, String)> = self
            .lab_state
            .as_ref()
            .map(|lab| {
                lab.logical
                    .nodes
                    .iter()
                    .map(|n| (n.id.clone(), n.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let mut open = true;
        let mut cancel = false;
        let mut save = false;
        let mut undo_clicked = false;
        let mut redo_clicked = false;
        let mut key_undo = false;
        let mut key_redo = false;
        let undo_available = !self.realistic_plan_undo.is_empty();
        let redo_available = !self.realistic_plan_redo.is_empty();
        egui::Window::new("Editar plano 2D y costos")
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(760.0)
            .default_height(600.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Define la escala y dimensiones de la sala, las paredes/tabiques \
                         (bloquean cables), puertas, bandejas (con capacidad) y líneas \
                         eléctricas de potencia, las zonas de interferencia, los costes y \
                         la mano de obra/impuestos del presupuesto.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(undo_available, egui::Button::new("Deshacer"))
                        .on_hover_text("Deshacer (Ctrl+Z)")
                        .clicked()
                    {
                        undo_clicked = true;
                    }
                    if ui
                        .add_enabled(redo_available, egui::Button::new("Rehacer"))
                        .on_hover_text("Rehacer (Ctrl+Y)")
                        .clicked()
                    {
                        redo_clicked = true;
                    }
                    if !ui.ctx().memory(|m| m.focused().is_some()) {
                        ui.input(|i| {
                            if i.modifiers.command && i.key_pressed(egui::Key::Z) {
                                if i.modifiers.shift {
                                    key_redo = true;
                                } else {
                                    key_undo = true;
                                }
                            }
                            if i.modifiers.command && i.key_pressed(egui::Key::Y) {
                                key_redo = true;
                            }
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Escala:");
                    ui.add(
                        egui::DragValue::new(&mut plan.scale_m_per_cell)
                            .speed(0.05)
                            .range(0.05..=20.0)
                            .suffix(" m/celda"),
                    );
                    ui.separator();
                    ui.label("Sala:");
                    ui.add(
                        egui::DragValue::new(&mut plan.room_width_m)
                            .speed(0.5)
                            .range(1.0..=500.0)
                            .suffix(" m ancho"),
                    );
                    ui.add(
                        egui::DragValue::new(&mut plan.room_height_m)
                            .speed(0.5)
                            .range(1.0..=500.0)
                            .suffix(" m alto"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Presupuesto:");
                    ui.label("Horas");
                    ui.add(
                        egui::DragValue::new(&mut plan.labor_hours)
                            .speed(0.25)
                            .range(0.0..=1_000_000.0)
                            .suffix(" h"),
                    );
                    ui.label("Precio/h");
                    ui.add(
                        egui::DragValue::new(&mut plan.labor_rate_eur)
                            .speed(0.5)
                            .range(0.0..=1_000_000.0)
                            .suffix(" €/h"),
                    );
                    ui.label("Descuento");
                    ui.add(
                        egui::DragValue::new(&mut plan.discount_percent)
                            .speed(0.5)
                            .range(0.0..=100.0)
                            .suffix(" %"),
                    );
                    ui.label("Impuesto");
                    ui.add(
                        egui::DragValue::new(&mut plan.tax_percent)
                            .speed(0.5)
                            .range(0.0..=100.0)
                            .suffix(" %"),
                    );
                });
                ui.label(
                    egui::RichText::new(
                        "Arrastra los equipos en el lienzo para colocarlos; aquí solo se editan \
                         sus costes y los elementos constructivos.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("plan-editor-scroll")
                    .show(ui, |ui| {
                        ui.strong(format!(
                            "Paredes, puertas y bandejas ({})",
                            plan.walls.len()
                        ));
                        let mut remove_wall: Option<usize> = None;
                        for (i, wall) in plan.walls.iter_mut().enumerate() {
                            ui.push_id(("plan-wall", i), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    egui::ComboBox::from_id_salt(("wall-kind", i))
                                        .selected_text(wall.kind.label())
                                        .show_ui(ui, |ui| {
                                            for kind in PlanWallKind::ALL {
                                                ui.selectable_value(
                                                    &mut wall.kind,
                                                    kind,
                                                    kind.label(),
                                                );
                                            }
                                        });
                                    ui.add(
                                        egui::TextEdit::singleline(&mut wall.label)
                                            .desired_width(130.0)
                                            .hint_text("etiqueta"),
                                    );
                                    if wall.kind == PlanWallKind::CableTray {
                                        ui.label("Capacidad");
                                        ui.add(
                                            egui::DragValue::new(&mut wall.capacity)
                                                .speed(1.0)
                                                .range(0..=100_000)
                                                .suffix(" cables"),
                                        );
                                    }
                                    ui.label("A");
                                    ui.add(
                                        egui::DragValue::new(&mut wall.a.x)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_width_m)
                                            .prefix("x "),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut wall.a.y)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_height_m)
                                            .prefix("y "),
                                    );
                                    ui.label("B");
                                    ui.add(
                                        egui::DragValue::new(&mut wall.b.x)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_width_m)
                                            .prefix("x "),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut wall.b.y)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_height_m)
                                            .prefix("y "),
                                    );
                                    if ui
                                        .small_button(egui_phosphor::regular::TRASH)
                                        .on_hover_text("Quitar elemento")
                                        .clicked()
                                    {
                                        remove_wall = Some(i);
                                    }
                                });
                            });
                        }
                        if let Some(i) = remove_wall {
                            plan.walls.remove(i);
                        }
                        if ui.button("+ Añadir pared").clicked() {
                            let w = plan.room_width_m;
                            plan.walls.push(PlanWall {
                                id: next_plan_id("wall", plan.walls.iter().map(|w| w.id.clone())),
                                label: format!("Pared {}", plan.walls.len() + 1),
                                a: PlanPoint { x: 1.0, y: 1.0 },
                                b: PlanPoint {
                                    x: (w - 1.0).max(1.0),
                                    y: 1.0,
                                },
                                kind: PlanWallKind::Wall,
                                capacity: 0,
                                ..Default::default()
                            });
                        }
                        ui.add_space(SPACE_XS);
                        ui.separator();
                        ui.strong(format!(
                            "Zonas de interferencia EMI ({})",
                            plan.interference.len()
                        ));
                        let mut remove_zone: Option<usize> = None;
                        for (i, zone) in plan.interference.iter_mut().enumerate() {
                            ui.push_id(("plan-zone", i), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut zone.label)
                                            .desired_width(140.0)
                                            .hint_text("fuente EMI"),
                                    );
                                    ui.label("Centro");
                                    ui.add(
                                        egui::DragValue::new(&mut zone.center.x)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_width_m)
                                            .prefix("x "),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut zone.center.y)
                                            .speed(0.1)
                                            .range(0.0..=plan.room_height_m)
                                            .prefix("y "),
                                    );
                                    ui.add(
                                        egui::DragValue::new(&mut zone.radius_m)
                                            .speed(0.1)
                                            .range(0.1..=500.0)
                                            .prefix("radio ")
                                            .suffix(" m"),
                                    );
                                    if ui
                                        .small_button(egui_phosphor::regular::TRASH)
                                        .on_hover_text("Quitar zona")
                                        .clicked()
                                    {
                                        remove_zone = Some(i);
                                    }
                                });
                            });
                        }
                        if let Some(i) = remove_zone {
                            plan.interference.remove(i);
                        }
                        if ui.button("+ Añadir zona de interferencia").clicked() {
                            plan.interference.push(InterferenceZone {
                                id: next_plan_id(
                                    "emi",
                                    plan.interference.iter().map(|z| z.id.clone()),
                                ),
                                label: "Motor / cuadro eléctrico".into(),
                                center: PlanPoint {
                                    x: plan.room_width_m / 2.0,
                                    y: plan.room_height_m / 2.0,
                                },
                                radius_m: 1.5,
                            });
                        }
                        ui.add_space(SPACE_XS);
                        ui.separator();
                        ui.strong("Costos de equipos (EUR)");
                        for (node_id, node_name) in &nodes {
                            let cost = plan.equipment_costs.entry(node_id.clone()).or_insert(0.0);
                            ui.horizontal(|ui| {
                                ui.label(node_name);
                                ui.add(
                                    egui::DragValue::new(cost)
                                        .speed(1.0)
                                        .range(0.0..=10_000_000.0)
                                        .suffix(" €"),
                                );
                            });
                        }
                        if nodes.is_empty() {
                            ui.label(
                                egui::RichText::new("Sin equipos en el laboratorio.")
                                    .color(palette().muted),
                            );
                        }
                    });
                let validation = validate_plan(&plan);
                if let Err(err) = &validation {
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                let mut critical = Vec::new();
                if validation.is_ok() {
                    if let Some(base) = &logical_base {
                        let mut hypothetical = base.clone();
                        hypothetical.realistic = plan.clone();
                        critical = validate_realistic(&hypothetical)
                            .into_iter()
                            .filter(|a| a.severity == AlertSeverity::Error)
                            .collect();
                    }
                }
                if !critical.is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} error(es) crítico(s) de cableado:",
                            critical.len()
                        ))
                        .color(palette().err),
                    );
                    for alert in critical.iter().take(4) {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {}",
                                egui_phosphor::regular::DOT,
                                alert.message
                            ))
                            .small()
                            .color(palette().err),
                        );
                    }
                    ui.checkbox(
                        &mut force,
                        "Guardar con errores críticos (forzar; quedan avisos visibles)",
                    );
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let can_save = validation.is_ok() && (critical.is_empty() || force);
                let (cancel_clicked, save_clicked) = dialog_actions_enabled(
                    ui,
                    "Guardar plano",
                    can_save,
                    if critical.is_empty() {
                        "Corrige los valores inválidos del plano"
                    } else {
                        "Corrige los errores o marca la casilla para forzar el guardado"
                    },
                );
                cancel = cancel || cancel_clicked;
                save = save_clicked && can_save;
            });
        let undo_requested = undo_clicked || key_undo;
        let redo_requested = redo_clicked || key_redo;
        if undo_requested && !self.realistic_plan_undo.is_empty() {
            if let Some(prev) = self.realistic_plan_undo.pop() {
                self.realistic_plan_redo.push(plan.clone());
                plan = prev;
                self.realistic_editor_last = Some(plan.clone());
            }
        } else if redo_requested {
            if let Some(next) = self.realistic_plan_redo.pop() {
                self.realistic_plan_undo.push(plan.clone());
                plan = next;
                self.realistic_editor_last = Some(plan.clone());
            }
        } else if self.realistic_editor_last.as_ref() != Some(&plan) {
            if let Some(prev) = self.realistic_editor_last.replace(plan.clone()) {
                self.realistic_plan_undo.push(prev);
                if self.realistic_plan_undo.len() > 32 {
                    self.realistic_plan_undo.remove(0);
                }
                self.realistic_plan_redo.clear();
            }
        }
        if !open || cancel {
            self.realistic_plan_editor = None;
            self.realistic_editor_last = None;
            self.realistic_plan_force = false;
        } else if save {
            if let Some(lab_id) = self.current_lab.clone() {
                let to_save = plan.clone();
                let force_save = force;
                self.spawn_action("Guardar plano 2D", move |c| {
                    c.set_realistic_plan_with_force(&lab_id, &to_save, force_save)?;
                    Ok(String::new())
                });
            }
            self.realistic_plan_editor = None;
            self.realistic_editor_last = None;
            self.realistic_plan_force = false;
        } else {
            self.realistic_plan_force = force;
            self.realistic_plan_editor = Some(plan);
        }
    }

    fn dialog_cable_route(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.cable_route_form.take() else {
            return;
        };
        let lab = self.lab_state.as_ref().map(|lab| lab.logical.clone());
        let Some(logical) = lab else {
            self.cable_route_form = None;
            return;
        };
        let Some(cable) = logical
            .cables
            .iter()
            .find(|cable| cable.id == form.cable_id)
            .cloned()
        else {
            self.cable_route_form = None;
            return;
        };
        let room_w = logical.realistic.room_width_m;
        let room_h = logical.realistic.room_height_m;
        let mut open = true;
        let mut cancel = false;
        let mut save = false;
        let mut route_info: Option<CableMedium> = None;
        egui::Window::new("Medio y ruta del cable")
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.strong(&form.cable_name);
                ui.add_space(SPACE_XS);
                let mut custom_enabled = form.custom.is_some();
                ui.checkbox(
                    &mut custom_enabled,
                    "Cable personalizado (ficha propia en lugar del catálogo)",
                );
                if custom_enabled && form.custom.is_none() {
                    form.custom = Some(CustomCableSpec::default());
                } else if !custom_enabled {
                    form.custom = None;
                }
                if form.custom.is_none() {
                    ui.horizontal(|ui| {
                        ui.label("Medio:");
                        egui::ComboBox::from_id_salt("cable-route-medium")
                            .selected_text(cable_spec(form.medium).label)
                            .show_ui(ui, |ui| {
                                for medium in CableMedium::ALL {
                                    let spec = cable_spec(medium);
                                    ui.horizontal(|ui| {
                                        ui.selectable_value(&mut form.medium, medium, spec.label);
                                        if help::cable_info_button(ui, medium) {
                                            route_info = Some(medium);
                                        }
                                    });
                                }
                            });
                        if help::cable_info_button(ui, form.medium) {
                            route_info = Some(form.medium);
                        }
                        ui.separator();
                        ui.label("Holgura vertical/rack:");
                        ui.add(
                            egui::DragValue::new(&mut form.slack_m)
                                .speed(0.1)
                                .range(0.0..=100.0)
                                .suffix(" m"),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Holgura vertical/rack:");
                        ui.add(
                            egui::DragValue::new(&mut form.slack_m)
                                .speed(0.1)
                                .range(0.0..=100.0)
                                .suffix(" m"),
                        );
                    });
                    if let Some(custom) = form.custom.as_mut() {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.strong("Ficha del cable personalizado");
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Nombre");
                                ui.add(
                                    egui::TextEdit::singleline(&mut custom.label)
                                        .desired_width(170.0),
                                );
                                ui.label("Velocidad máx.");
                                ui.add(
                                    egui::DragValue::new(&mut custom.max_speed_mbps)
                                        .speed(100.0)
                                        .range(0..=1_000_000)
                                        .suffix(" Mbps"),
                                );
                                ui.label("Alcance máx.");
                                ui.add(
                                    egui::DragValue::new(&mut custom.max_distance_m)
                                        .speed(1.0)
                                        .range(0.1..=100_000.0)
                                        .suffix(" m"),
                                );
                                ui.label("EMI");
                                egui::ComboBox::from_id_salt("custom-cable-emi")
                                    .selected_text(custom.emi_resistance.label())
                                    .show_ui(ui, |ui| {
                                        for emi in [EmiResistance::Low, EmiResistance::Medium, EmiResistance::High] {
                                            ui.selectable_value(
                                                &mut custom.emi_resistance,
                                                emi,
                                                emi.label(),
                                            );
                                        }
                                    });
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Conectores:");
                                for kind in ConnectorKind::ALL {
                                    let mut on = custom.connectors.contains(&kind);
                                    if ui.checkbox(&mut on, kind.label()).changed() {
                                        if on {
                                            if !custom.connectors.contains(&kind) {
                                                custom.connectors.push(kind);
                                            }
                                        } else {
                                            custom.connectors.retain(|c| *c != kind);
                                        }
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Coste/m");
                                ui.add(
                                    egui::DragValue::new(&mut custom.cost_per_meter_eur)
                                        .speed(0.05)
                                        .range(0.0..=1_000_000.0)
                                        .suffix(" €"),
                                );
                                ui.label("Coste/conector");
                                ui.add(
                                    egui::DragValue::new(&mut custom.connector_cost_eur)
                                        .speed(0.1)
                                        .range(0.0..=1_000_000.0)
                                        .suffix(" €"),
                                );
                                ui.label("Ø");
                                ui.add(
                                    egui::DragValue::new(&mut custom.diameter_mm)
                                        .speed(0.1)
                                        .range(0.1..=100.0)
                                        .suffix(" mm"),
                                );
                                ui.label("Radio curvatura");
                                ui.add(
                                    egui::DragValue::new(&mut custom.bend_radius_mm)
                                        .speed(1.0)
                                        .range(0.0..=10_000.0)
                                        .suffix(" mm"),
                                );
                                ui.label("Peso");
                                ui.add(
                                    egui::DragValue::new(&mut custom.weight_kg_per_m)
                                        .speed(0.01)
                                        .range(0.0..=100.0)
                                        .suffix(" kg/m"),
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Simulación netns:");
                                ui.label("Rate");
                                ui.add(
                                    egui::DragValue::new(&mut custom.bandwidth_kbit)
                                        .speed(100.0)
                                        .range(0..=1_000_000_000)
                                        .suffix(" kbit/s"),
                                );
                                ui.label("Delay");
                                ui.add(
                                    egui::DragValue::new(&mut custom.delay_ms)
                                        .speed(0.1)
                                        .range(0.0..=60_000.0)
                                        .suffix(" ms"),
                                );
                                ui.label("Loss");
                                ui.add(
                                    egui::DragValue::new(&mut custom.loss_percent)
                                        .speed(0.1)
                                        .range(0.0..=100.0)
                                        .suffix(" %"),
                                );
                                ui.label("Vel. mín. conector");
                                ui.add(
                                    egui::DragValue::new(&mut custom.min_connector_speed_mbps)
                                        .speed(100.0)
                                        .range(0..=1_000_000)
                                        .suffix(" Mbps"),
                                );
                            });
                        });
                    }
                }
                let spec = effective_spec(&CableInstall {
                    medium: form.medium,
                    waypoints: Vec::new(),
                    slack_m: form.slack_m,
                    custom: form.custom.clone(),
                });
                ui.label(
                    egui::RichText::new(format!(
                        "Máx. {} · {} · EMI {} · Conector: {}",
                        format_meters(spec.max_distance_m),
                        spec.max_speed_label,
                        spec.emi_resistance.label(),
                        spec.connector_label
                    ))
                    .small()
                    .color(palette().muted),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "Coste: {}/m + {} por conector · diámetro {:.1} mm · curvatura mín. {:.0} mm · peso {:.3} kg/m",
                        format_eur(spec.cost_per_meter_eur),
                        format_eur(spec.connector_cost_eur),
                        spec.diameter_mm,
                        spec.bend_radius_mm,
                        spec.weight_kg_per_m
                    ))
                    .small()
                    .color(palette().muted),
                );
                ui.separator();
                ui.strong("Puntos de ruta intermedios (metros)");
                ui.label(
                    egui::RichText::new(
                        "La ruta va del equipo A a los puntos intermedios y de ahí al equipo B. \
                         Rodea paredes o sigue bandejas añadiendo puntos; también puedes arrastrarlos \
                         directamente sobre el plano.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.horizontal(|ui| {
                    if ui
                        .button("Ruta automática")
                        .on_hover_text("Calcula una ruta que rodea paredes y tabiques")
                        .clicked()
                    {
                        let a = logical.realistic.equipment.get(&cable.a.node).copied();
                        let b = logical.realistic.equipment.get(&cable.b.node).copied();
                        if let (Some(a), Some(b)) = (a, b) {
                            form.waypoints = auto_route_waypoints(&logical.realistic, a, b);
                        }
                    }
                    if ui.button("Quitar todos los puntos").clicked() {
                        form.waypoints.clear();
                    }
                });
                let mut remove: Option<usize> = None;
                for (i, point) in form.waypoints.iter_mut().enumerate() {
                    ui.push_id(("waypoint", i), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("Punto {}", i + 1));
                            ui.add(
                                egui::DragValue::new(&mut point.x)
                                    .speed(0.1)
                                    .range(0.0..=room_w)
                                    .prefix("x "),
                            );
                            ui.add(
                                egui::DragValue::new(&mut point.y)
                                    .speed(0.1)
                                    .range(0.0..=room_h)
                                    .prefix("y "),
                            );
                            if ui
                                .small_button(egui_phosphor::regular::TRASH)
                                .on_hover_text("Quitar punto")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = remove {
                    form.waypoints.remove(i);
                }
                if ui.button("+ Añadir punto de ruta").clicked() {
                    let base = form.waypoints.last().copied().unwrap_or_else(|| {
                        logical
                            .realistic
                            .equipment
                            .get(&cable.a.node)
                            .copied()
                            .unwrap_or(PlanPoint { x: 2.0, y: 2.0 })
                    });
                    form.waypoints.push(PlanPoint {
                        x: (base.x + 2.0).clamp(0.0, room_w),
                        y: (base.y + 1.0).clamp(0.0, room_h),
                    });
                }
                // Longitud y comprobación local con el formulario actual.
                let install = CableInstall {
                    medium: form.medium,
                    waypoints: form.waypoints.clone(),
                    slack_m: form.slack_m,
                    custom: form.custom.clone(),
                };
                let mut preview_plan = logical.realistic.clone();
                preview_plan.cables.insert(cable.id.clone(), install.clone());
                let mut preview_logical = logical.clone();
                preview_logical.realistic = preview_plan.clone();
                let cable_alerts: Vec<CableAlert> = validate_realistic(&preview_logical)
                    .into_iter()
                    .filter(|a| a.cable_id == cable.id)
                    .collect();
                let critical = cable_alerts
                    .iter()
                    .any(|a| a.severity == AlertSeverity::Error);
                let route = cable_route(&preview_plan, &cable, &install);
                if let Some(route) = &route {
                    let len = route_length_m(route, form.slack_m);
                    let over = len > spec.max_distance_m + 1e-9;
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!(
                            "Longitud calculada: {} (máximo {}){}",
                            format_meters(len),
                            format_meters(spec.max_distance_m),
                            if over { " — excede el máximo" } else { "" }
                        ))
                        .color(if over { palette().err } else { palette().text }),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "Simulación: {}",
                            simulation_summary(&install)
                        ))
                        .small()
                        .color(palette().muted),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(
                            "Falta la posición de un equipo en el plano; no se puede calcular la longitud.",
                        )
                        .color(palette().warn),
                    );
                }
                for alert in &cable_alerts {
                    let color = if alert.severity == AlertSeverity::Error {
                        palette().err
                    } else {
                        palette().warn
                    };
                    ui.label(
                        egui::RichText::new(format!("{}: {}", alert.severity.label(), alert.message))
                            .small()
                            .color(color),
                    );
                }
                if critical {
                    ui.checkbox(
                        &mut form.force,
                        "Guardar con errores críticos (forzar; quedan avisos visibles)",
                    );
                }
                let validation = validate_plan(&preview_plan);
                if let Err(err) = &validation {
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let can_save = validation.is_ok() && (!critical || form.force);
                let (cancel_clicked, save_clicked) = dialog_actions_enabled(
                    ui,
                    "Guardar ruta",
                    can_save,
                    if critical {
                        "Corrige los errores o marca la casilla para forzar el guardado"
                    } else {
                        "Corrige los valores inválidos"
                    },
                );
                cancel = cancel || cancel_clicked;
                save = save_clicked && can_save;
            });
        if let Some(medium) = route_info {
            self.cable_info = Some(medium);
        }
        if !open || cancel {
            self.cable_route_form = None;
        } else if save {
            let mut next = logical.realistic.clone();
            next.cables.insert(
                cable.id.clone(),
                CableInstall {
                    medium: form.medium,
                    waypoints: form.waypoints.clone(),
                    slack_m: form.slack_m,
                    custom: form.custom.clone(),
                },
            );
            let force = form.force;
            if let Some(lab_id) = self.current_lab.clone() {
                self.spawn_action("Guardar ruta del cable", move |c| {
                    c.set_realistic_plan_with_force(&lab_id, &next, force)?;
                    Ok(String::new())
                });
            }
            self.cable_route_form = None;
        } else {
            self.cable_route_form = Some(form);
        }
    }

    fn dialog_cable_info(&mut self, ctx: &egui::Context) {
        let Some(medium) = self.cable_info else {
            return;
        };
        let spec = cable_spec(medium);
        let mut open = true;
        let mut close_requested = false;
        egui::Window::new(format!(
            "{}  Ficha técnica · {}",
            egui_phosphor::regular::INFO,
            spec.label
        ))
        .movable(true)
        .collapsible(false)
        .resizable(true)
        .default_width(480.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!("Velocidad máx.: {}", spec.max_speed_label))
                        .small(),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Alcance: {}", format_meters(spec.max_distance_m)))
                        .small(),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("EMI: {}", spec.emi_resistance.label())).small(),
                );
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Conector: {}", spec.connector_label)).small(),
                );
            });
            ui.separator();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("En el simulador");
                ui.add_space(4.0);
                ui.label(spec.simulator);
            });
            ui.add_space(SPACE_XS);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong("En la vida real");
                ui.add_space(4.0);
                ui.label(spec.real_world);
            });
            ui.add_space(SPACE_XS);
            ui.label(
                egui::RichText::new(format!(
                    "Referencia de coste: {}/m + {} por conector",
                    format_eur(spec.cost_per_meter_eur),
                    format_eur(spec.connector_cost_eur)
                ))
                .small()
                .color(palette().muted),
            );
            if escape_pressed(ui) {
                close_requested = true;
            }
        });
        if !open || close_requested {
            self.cable_info = None;
        }
    }

    fn dialog_budget_export(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.budget_export.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut export = false;
        egui::Window::new("Exportar presupuesto")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "El presupuesto se guarda dentro de la biblioteca de recursos \
                     (<home>/recursos/presupuestos).",
                );
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label("Formato:");
                    for (key, label) in [("csv", "CSV"), ("json", "JSON"), ("md", "Markdown")] {
                        if ui.selectable_label(dialog.format == key, label).clicked() {
                            dialog.format = key.into();
                            if !dialog.path.trim().is_empty() {
                                dialog.path = with_format_extension(&dialog.path, &dialog.format);
                            }
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Ruta:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.path)
                            .desired_width(360.0)
                            .hint_text("presupuestos/presupuesto.csv"),
                    );
                });
                ui.checkbox(&mut dialog.overwrite, "Sobrescribir si ya existe");
                let expected = format!(".{}", format_extension(&dialog.format));
                let ext_ok = dialog.path.trim().to_ascii_lowercase().ends_with(&expected);
                if !ext_ok {
                    ui.label(
                        egui::RichText::new(format!(
                            "La ruta debe terminar en {expected} para el formato seleccionado."
                        ))
                        .color(palette().err),
                    );
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let (cancel_clicked, export_clicked) = dialog_actions_enabled(
                    ui,
                    "Exportar",
                    ext_ok && !dialog.path.trim().is_empty(),
                    "Indica una ruta con la extensión correcta",
                );
                cancel = cancel || cancel_clicked;
                export = export_clicked && ext_ok && !dialog.path.trim().is_empty();
            });
        if !open || cancel {
            self.budget_export = None;
        } else if export {
            if let Some(lab_id) = self.current_lab.clone() {
                let path = dialog.path.trim().to_string();
                let format = dialog.format.clone();
                let overwrite = dialog.overwrite;
                self.spawn_action("Exportar presupuesto", move |c| {
                    let entry = c.resource_export_bom(&lab_id, &path, &format, overwrite)?;
                    Ok(entry.path)
                });
            }
            self.budget_export = None;
        } else {
            self.budget_export = Some(dialog);
        }
    }

    fn dialog_plan_export(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.plan_export.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut export = false;
        egui::Window::new("Exportar plano realista")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "El plano se guarda en la biblioteca de recursos dentro de \
                     <home>/recursos/planos: SVG como imagen vectorial o JSON \
                     reimportable sobre otro laboratorio realista.",
                );
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label("Formato:");
                    for (key, label) in [("svg", "SVG (imagen)"), ("json", "JSON (reimportable)")] {
                        if ui.selectable_label(dialog.format == key, label).clicked() {
                            dialog.format = key.into();
                            if !dialog.path.trim().is_empty() {
                                dialog.path = with_format_extension(&dialog.path, &dialog.format);
                            }
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Ruta:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.path)
                            .desired_width(380.0)
                            .hint_text("planos/plano.svg"),
                    );
                });
                ui.checkbox(&mut dialog.overwrite, "Sobrescribir si ya existe");
                let path = dialog.path.trim().to_ascii_lowercase();
                let expected = format!(".{}", format_extension(&dialog.format));
                let ext_ok = path.ends_with(&expected);
                let dir_ok = path.starts_with("planos/");
                if !ext_ok {
                    ui.label(
                        egui::RichText::new(format!(
                            "La ruta debe terminar en {expected} para el formato seleccionado."
                        ))
                        .color(palette().err),
                    );
                }
                if !dir_ok {
                    ui.label(
                        egui::RichText::new("La ruta debe empezar por «planos/».")
                            .color(palette().err),
                    );
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let valid = ext_ok && dir_ok && !dialog.path.trim().is_empty();
                let (cancel_clicked, export_clicked) = dialog_actions_enabled(
                    ui,
                    "Exportar plano",
                    valid,
                    "Indica una ruta válida dentro de planos/",
                );
                cancel = cancel || cancel_clicked;
                export = export_clicked && valid;
            });
        if !open || cancel {
            self.plan_export = None;
        } else if export {
            if let Some(lab_id) = self.current_lab.clone() {
                let path = dialog.path.trim().to_string();
                let format = dialog.format.clone();
                let overwrite = dialog.overwrite;
                self.spawn_action("Exportar plano realista", move |c| {
                    let entry = c.resource_export_plan(&lab_id, &path, Some(&format), overwrite)?;
                    Ok(entry.path)
                });
            }
            self.plan_export = None;
        } else {
            self.plan_export = Some(dialog);
        }
    }

    fn dialog_plan_import(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.plan_import.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut import = false;
        egui::Window::new("Importar plano realista")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Aplica un plano JSON exportado (dentro de planos/) al laboratorio \
                     actual; los equipos y cables se emparejan por sus identificadores.",
                );
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label("Ruta:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.path)
                            .desired_width(380.0)
                            .hint_text("planos/plano.json"),
                    );
                });
                ui.checkbox(
                    &mut dialog.force,
                    "Forzar si el plano tiene errores críticos de cableado",
                );
                let path = dialog.path.trim().to_ascii_lowercase();
                let valid = path.starts_with("planos/") && path.ends_with(".json");
                if !valid {
                    ui.label(
                        egui::RichText::new(
                            "La ruta debe ser un archivo .json dentro de «planos/».",
                        )
                        .color(palette().err),
                    );
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let (cancel_clicked, import_clicked) = dialog_actions_enabled(
                    ui,
                    "Importar plano",
                    valid,
                    "Indica una ruta válida dentro de planos/",
                );
                cancel = cancel || cancel_clicked;
                import = import_clicked && valid;
            });
        if !open || cancel {
            self.plan_import = None;
        } else if import {
            if let Some(lab_id) = self.current_lab.clone() {
                let path = dialog.path.trim().to_string();
                let force = dialog.force;
                self.spawn_action("Importar plano realista", move |c| {
                    let _ = c.resource_import_plan_with_force(&lab_id, &path, force)?;
                    Ok(String::new())
                });
            }
            self.plan_import = None;
        } else {
            self.plan_import = Some(dialog);
        }
    }
}

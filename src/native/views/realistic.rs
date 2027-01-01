//! Plano físico 2D, validación en vivo y presupuesto del laboratorio realista.
//!
//! La vista dibuja la sala a escala (metros → píxeles con la escala del
//! plano), permite arrastrar equipos, seleccionar cables y muestra alertas de
//! distancia, paredes, interferencias y conectores. El presupuesto se calcula
//! con funciones puras de [`crate::realistic`] y se exporta a la biblioteca de
//! recursos mediante el cliente HTTP compartido.

use crate::native::app::*;
use crate::native::scene3d::*;
use crate::native::topology::{
    cable_is_up, draw_dashed_polyline, draw_drag_connect_preview, port_offset_with_span,
};
use crate::protocol::*;
use crate::realistic::*;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, _] = a.to_array();
    let [br, bg, bb, _] = b.to_array();
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

const REALISTIC_NODE_W: f32 = 116.0;
const REALISTIC_NODE_H: f32 = 48.0;

fn realistic_node_rect(center: Pos2, zoom: f32) -> Rect {
    Rect::from_center_size(
        center,
        Vec2::new(REALISTIC_NODE_W * zoom, REALISTIC_NODE_H * zoom),
    )
}

fn realistic_node_ports(node: &LogicalNode, node_rect: Rect, zoom: f32) -> Vec<(String, Pos2)> {
    let y = if node.backend == NodeBackend::Vm {
        node_rect.min.y
    } else {
        node_rect.max.y
    };
    let max_span = (REALISTIC_NODE_W - 24.0) * zoom;
    node.ports
        .iter()
        .enumerate()
        .map(|(i, port)| {
            let offset = port_offset_with_span(node.ports.len(), i, max_span);
            (port.id.clone(), Pos2::new(node_rect.center().x + offset, y))
        })
        .collect()
}

/// Posición de un equipo en metros: la guardada en el plano o una disposición
/// provisional dentro de la sala para equipos aún no colocados.
fn node_plan_pos(plan: &RealisticPlan, node: &LogicalNode, index: usize) -> PlanPoint {
    if let Some(point) = plan.equipment.get(&node.id) {
        return *point;
    }
    let cols = (plan.room_width_m / 3.0).floor().max(1.0) as usize;
    let col = index % cols;
    let row = index / cols;
    PlanPoint {
        x: (1.5 + col as f64 * 3.0).min((plan.room_width_m - 0.5).max(0.5)),
        y: (1.5 + row as f64 * 2.5).min((plan.room_height_m - 0.5).max(0.5)),
    }
}

fn meters_to_screen(rect: Rect, pan: Vec2, px_per_m: f32, p: PlanPoint) -> Pos2 {
    Pos2::new(
        rect.min.x + pan.x + p.x as f32 * px_per_m,
        rect.min.y + pan.y + p.y as f32 * px_per_m,
    )
}

fn screen_to_meters(rect: Rect, pan: Vec2, px_per_m: f32, screen: Pos2) -> PlanPoint {
    PlanPoint {
        x: ((screen.x - rect.min.x - pan.x) / px_per_m) as f64,
        y: ((screen.y - rect.min.y - pan.y) / px_per_m) as f64,
    }
}

fn clamp_to_room(plan: &RealisticPlan, mut p: PlanPoint) -> PlanPoint {
    p.x = p.x.clamp(0.0, plan.room_width_m);
    p.y = p.y.clamp(0.0, plan.room_height_m);
    p
}

fn point_polyline_distance(ptr: Pos2, points: &[Pos2]) -> f32 {
    points
        .windows(2)
        .map(|seg| {
            let a = seg[0];
            let b = seg[1];
            let ab = b - a;
            let len2 = ab.length_sq();
            if len2 <= f32::EPSILON {
                (ptr - a).length()
            } else {
                let t = ((ptr - a).dot(ab) / len2).clamp(0.0, 1.0);
                (ptr - (a + ab * t)).length()
            }
        })
        .fold(f32::INFINITY, f32::min)
}

/// Punto de una curva Bézier cúbica para el parámetro `t` en `[0, 1]`.
fn cubic_point(points: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let a = u * u * u;
    let b = 3.0 * u * u * t;
    let c = 3.0 * u * t * t;
    let d = t * t * t;
    Pos2::new(
        points[0].x * a + points[1].x * b + points[2].x * c + points[3].x * d,
        points[0].y * a + points[1].y * b + points[2].y * c + points[3].y * d,
    )
}

/// Curva Bézier cúbica del segmento `index` de una ruta de cable.
///
/// Usa una spline de Catmull-Rom convertida a Bézier para que la ruta pase
/// exactamente por los extremos de los puertos y por cada punto de ruta.
fn cable_segment_curve(anchors: &[Pos2], index: usize) -> [Pos2; 4] {
    let p1 = anchors[index];
    let p2 = anchors[index + 1];
    let p0 = if index == 0 { p1 } else { anchors[index - 1] };
    let p3 = if index + 2 >= anchors.len() {
        p2
    } else {
        anchors[index + 2]
    };
    let c1 = p1 + (p2 - p0) / 6.0;
    let c2 = p2 - (p3 - p1) / 6.0;
    [p1, c1, c2, p2]
}

fn cable_segment_polyline(anchors: &[Pos2], index: usize, steps: usize) -> Vec<Pos2> {
    let curve = cable_segment_curve(anchors, index);
    let steps = steps.max(1);
    (0..=steps)
        .map(|step| cubic_point(curve, step as f32 / steps as f32))
        .collect()
}

/// Distancia mínima del puntero a la curva suavizada del cable.
fn point_cable_distance(ptr: Pos2, anchors: &[Pos2]) -> f32 {
    if anchors.len() < 2 {
        return f32::INFINITY;
    }
    (0..anchors.len() - 1)
        .map(|index| point_polyline_distance(ptr, &cable_segment_polyline(anchors, index, 24)))
        .fold(f32::INFINITY, f32::min)
}

/// Segmento de la curva del cable más cercano al puntero.
///
/// Devuelve el índice de segmento (que coincide con la posición de inserción
/// en `waypoints`) y su distancia en píxeles.
fn nearest_cable_segment(ptr: Pos2, anchors: &[Pos2]) -> Option<(usize, f32)> {
    if anchors.len() < 2 {
        return None;
    }
    (0..anchors.len() - 1)
        .map(|index| {
            let dist = point_polyline_distance(ptr, &cable_segment_polyline(anchors, index, 24));
            (index, dist)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

fn realistic_port_screen(
    lab: &crate::protocol::LabState,
    positions: &HashMap<String, PlanPoint>,
    endpoint: &crate::protocol::CableEndpoint,
    rect: Rect,
    pan: Vec2,
    px_per_m: f32,
    zoom: f32,
) -> Option<Pos2> {
    let node = lab.logical.nodes.iter().find(|n| n.id == endpoint.node)?;
    let p = positions.get(&node.id)?;
    let center = meters_to_screen(rect, pan, px_per_m, *p);
    let node_rect = realistic_node_rect(center, zoom);
    let ports = realistic_node_ports(node, node_rect, zoom);
    if endpoint.port.is_empty() {
        return Some(Pos2::new(node_rect.center().x, node_rect.max.y));
    }
    ports
        .into_iter()
        .find(|(id, _)| id == &endpoint.port)
        .map(|(_, pos)| pos)
}

/// Índice (en `install.waypoints`) del primer vértice intermedio de la
/// ruta en pantalla que esté dentro de `radius` del puntero.
fn hit_waypoint_index(points: &[Pos2], ptr: Pos2, radius: f32) -> Option<usize> {
    if points.len() < 3 {
        return None;
    }
    points
        .iter()
        .enumerate()
        .skip(1)
        .take(points.len() - 2)
        .find_map(|(idx, p)| (p.distance(ptr) <= radius).then_some(idx - 1))
}

fn hit_cable_waypoint(
    cable_routes: &[(String, Vec<PlanPoint>, Vec<Pos2>)],
    selected_cable: Option<&str>,
    ptr: Pos2,
    radius: f32,
) -> Option<(String, usize)> {
    let selected_hit = selected_cable.and_then(|selected| {
        cable_routes
            .iter()
            .find(|(id, _, _)| id == selected)
            .and_then(|(id, _, screen)| {
                hit_waypoint_index(screen, ptr, radius).map(|index| (id.clone(), index))
            })
    });
    selected_hit.or_else(|| {
        cable_routes.iter().find_map(|(id, _, screen)| {
            hit_waypoint_index(screen, ptr, radius).map(|index| (id.clone(), index))
        })
    })
}

/// Inserta un punto de ruta en el segmento indicado de la curva del cable.
///
/// El índice de segmento coincide con la posición de inserción dentro de
/// `waypoints` (el extremo A y el extremo B no son puntos de ruta). Devuelve
/// `false` si se alcanzó el máximo de 64 puntos de ruta.
fn insert_waypoint(install: &mut CableInstall, segment: usize, point: PlanPoint) -> bool {
    if install.waypoints.len() >= 64 {
        return false;
    }
    let index = segment.min(install.waypoints.len());
    install.waypoints.insert(index, point);
    true
}

fn wall_color(kind: PlanWallKind) -> Color32 {
    match kind {
        PlanWallKind::Wall => palette().text,
        PlanWallKind::Partition => palette().muted,
        PlanWallKind::Door => palette().running,
        PlanWallKind::CableTray => palette().warn,
        PlanWallKind::PowerLine => palette().err,
    }
}

/// Ajuste magnético a la cuadrícula y a los ejes/aristas de paredes cercanas.
fn snap_plan_point(plan: &RealisticPlan, mut p: PlanPoint) -> PlanPoint {
    let step = plan.scale_m_per_cell.clamp(0.05, 2.0);
    p.x = (p.x / step).round() * step;
    p.y = (p.y / step).round() * step;
    for wall in &plan.walls {
        for x in [wall.a.x, wall.b.x] {
            if (p.x - x).abs() <= 0.3 {
                p.x = x;
            }
        }
        for y in [wall.a.y, wall.b.y] {
            if (p.y - y).abs() <= 0.3 {
                p.y = y;
            }
        }
    }
    p.x = p.x.clamp(0.0, plan.room_width_m);
    p.y = p.y.clamp(0.0, plan.room_height_m);
    p
}

/// Siguiente identificador libre con el prefijo indicado.
fn next_realistic_id(prefix: &str, used: impl IntoIterator<Item = String>) -> String {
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

impl NativeApp {
    /// Activa una herramienta del plano realista y limpia estados transitorios
    /// de dibujo o cableado de la herramienta anterior.
    pub(in crate::native) fn select_realistic_tool(&mut self, tool: RealisticTool) {
        if self.realistic_tool != tool {
            self.realistic_tool = tool;
            self.realistic_draw_start = None;
            if tool != RealisticTool::Cable {
                self.port_pick = None;
            }
        }
    }

    /// Persiste un plano realista modificado por una herramienta del lienzo.
    fn save_realistic_plan_edit(&mut self, plan: RealisticPlan, label: &'static str) {
        if let Some(state) = &mut self.lab_state {
            state.logical.realistic = plan.clone();
        }
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        self.spawn_action(label, move |c| {
            c.set_realistic_plan(&lab_id, &plan)?;
            Ok(String::new())
        });
    }

    /// Vista principal del laboratorio realista: plano 2D con sala, paredes,
    /// interferencias, equipos, rutas de cables y alertas de validación.
    pub(in crate::native) fn view_realistic_plan(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let mut plan = lab.logical.realistic.clone();
        let alerts = validate_realistic(&lab.logical);
        let mut header_export_plan = false;
        let mut header_import_plan = false;

        ui.horizontal(|ui| {
            ui.heading("Plano realista");
            ui.separator();
            let is_3d = self.realistic_view_3d;
            let toggle_2d = ui.selectable_label(!is_3d, "2D");
            help::note(ui, &toggle_2d, "Ver y editar el plano 2D a escala");
            if toggle_2d.clicked() && is_3d {
                self.realistic_view_3d = false;
                self.realistic_camera_key = None;
            }
            let toggle_3d = ui.selectable_label(is_3d, "3D");
            help::note(ui, &toggle_3d, "Ver el plano en 3D con cámara orbital");
            if toggle_3d.clicked() && !is_3d {
                self.realistic_view_3d = true;
                self.realistic_camera_preset = CameraPreset::Isometric;
                self.realistic_camera_key = None;
            }
            ui.separator();
            let export_plan = ui.button("Exportar plano…");
            help::note(ui, &export_plan, "Exportar el plano aislado como SVG o JSON");
            if help::clicked(
                ui,
                &export_plan,
                "Exportar plano…",
                "Exportar el plano aislado como SVG o JSON",
                "Guarda el plano 2D en la biblioteca de recursos (carpeta planos) como imagen SVG o como JSON reimportable.",
            ) {
                header_export_plan = true;
            }
            let import_plan = ui.button("Importar plano…");
            help::note(ui, &import_plan, "Aplicar un plano JSON de la biblioteca");
            if help::clicked(
                ui,
                &import_plan,
                "Importar plano…",
                "Aplicar un plano JSON de la biblioteca",
                "Carga un plano JSON de la carpeta planos y lo aplica al laboratorio actual.",
            ) {
                header_import_plan = true;
            }
            ui.label(
                egui::RichText::new(format!(
                    "1 celda = {} m · Sala {} x {} m",
                    format_meters(plan.scale_m_per_cell),
                    plan.room_width_m,
                    plan.room_height_m
                ))
                .small()
                .color(palette().muted),
            );
        });
        if self.realistic_view_3d {
            let width_m = plan.room_width_m as f32;
            let height_m = plan.room_height_m as f32;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Cámara 3D:").small().color(palette().muted));
                for (preset, label, hint) in [
                    (
                        CameraPreset::Isometric,
                        "Isométrica",
                        "Vista isométrica desde el sureste",
                    ),
                    (CameraPreset::Top, "Superior", "Vista cenital del plano"),
                    (CameraPreset::Front, "Frontal", "Vista frontal desde el sur"),
                ] {
                    let btn = ui.selectable_label(self.realistic_camera_preset == preset, label);
                    help::note(ui, &btn, hint);
                    if btn.clicked() {
                        self.set_realistic_camera_preset(preset, width_m, height_m);
                    }
                }
                let center = ui.button("Centrar");
                help::note(ui, &center, "Centrar la sala y restablecer el zoom");
                if center.clicked() {
                    self.realistic_camera
                        .center_on_room(width_m, height_m);
                    self.topo_zoom = 1.0;
                    self.topo_pan = Vec2::ZERO;
                }
                ui.label(
                    egui::RichText::new(
                        "Arrastra con el botón derecho para orbitar, botón central (o Mayús+derecho) para desplazar y rueda para zoom.",
                    )
                    .small()
                    .color(palette().muted),
                );
            });
        }
        if header_export_plan {
            let lab_id = self.current_lab.clone().unwrap_or_default();
            let safe_id: String = lab_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            self.plan_export = Some(PlanExportDialog {
                path: format!("planos/plano-{safe_id}.svg"),
                format: "svg".into(),
                overwrite: false,
            });
        }
        if header_import_plan {
            let lab_id = self.current_lab.clone().unwrap_or_default();
            let safe_id: String = lab_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            self.plan_import = Some(PlanImportDialog {
                path: format!("planos/plano-{safe_id}.json"),
                force: false,
            });
        }
        if !alerts.is_empty() {
            egui::CollapsingHeader::new(format!("Alertas de validación ({})", alerts.len()))
                .default_open(true)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(84.0)
                        .id_salt("realistic-alerts")
                        .show(ui, |ui| {
                            for alert in &alerts {
                                let color = if alert.severity == AlertSeverity::Error {
                                    palette().err
                                } else {
                                    palette().warn
                                };
                                let icon = if alert.severity == AlertSeverity::Error {
                                    egui_phosphor::regular::X_CIRCLE
                                } else {
                                    egui_phosphor::regular::WARNING
                                };
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{icon} {} — {}: {}",
                                        alert.cable_label,
                                        alert.severity.label(),
                                        alert.message
                                    ))
                                    .small()
                                    .color(color),
                                );
                            }
                        });
                });
        }
        if let Some(pick) = self.port_pick.clone() {
            let node_name = lab
                .logical
                .nodes
                .iter()
                .find(|n| n.id == pick.node)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| pick.node.clone());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Cableando desde {node_name}:{} — elige un puerto destino",
                        pick.port
                    ))
                    .color(palette().warn),
                );
                let cancel = ui.small_button("Cancelar");
                help::note(ui, &cancel, "Cancelar el cableado en curso");
                if help::clicked(
                    ui,
                    &cancel,
                    "Cancelar cableado",
                    "Cancelar el cableado en curso",
                    "Cancela la selección del primer puerto y sale del modo de conexión.",
                ) {
                    self.port_pick = None;
                }
            });
        }
        ui.separator();

        if self.realistic_view_3d {
            self.view_realistic_plan_3d(ui, lab, &plan);
            return;
        }

        let size = egui::vec2(
            ui.available_width().max(200.0),
            ui.available_height().max(200.0),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let active_tool = self.realistic_tool;
        let response = if active_tool == RealisticTool::Select {
            response
        } else {
            response.on_hover_cursor(egui::CursorIcon::Crosshair)
        };
        help::note(
            ui,
            &response,
            "Plano 2D: elige una herramienta en la cinta para dibujar paredes, puertas, bandejas, EMI o líneas eléctricas; en Seleccionar arrastra equipos, edita puntos de ruta con doble clic y conecta con Ctrl+arrastra",
        );
        let help_canvas_click = help::is_mode(ui.ctx()) && response.clicked();
        if help_canvas_click {
            help::trigger(
                ui.ctx(),
                "Plano 2D realista",
                "Sala a escala con equipos, paredes, zonas de interferencia y rutas de cables",
                "Arrastra equipos para colocarlos en metros, mantén Ctrl al arrastrar un equipo sobre otro para conectarlos automáticamente o haz clic en dos puertos para cablearlos. Haz doble clic sobre un cable para insertar un punto de ruta, arrástralo para moldear la ruta y elimínalo con clic derecho. Usa la rueda para acercar/alejar y el botón central para desplazar el plano; las alertas de distancia, paredes, EMI y conectores se recalculan automáticamente.",
            );
        }

        // Zoom con rueda manteniendo fijo el punto bajo el cursor.
        if let Some(ptr) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old_zoom = self.topo_zoom;
                let new_zoom = (old_zoom * (1.0 + scroll * 0.0015)).clamp(0.25, 4.0);
                if (new_zoom - old_zoom).abs() > f32::EPSILON {
                    let old_ppm = 40.0 / plan.scale_m_per_cell.clamp(0.05, 20.0) as f32 * old_zoom;
                    let m = screen_to_meters(rect, self.topo_pan, old_ppm, ptr);
                    let new_ppm = 40.0 / plan.scale_m_per_cell.clamp(0.05, 20.0) as f32 * new_zoom;
                    self.topo_zoom = new_zoom;
                    self.topo_pan = Vec2::new(
                        ptr.x - rect.min.x - m.x as f32 * new_ppm,
                        ptr.y - rect.min.y - m.y as f32 * new_ppm,
                    );
                }
            }
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            self.topo_pan += response.drag_delta();
        }

        let pan = self.topo_pan;
        let zoom = self.topo_zoom;
        let px_per_m = 40.0 / plan.scale_m_per_cell.clamp(0.05, 20.0) as f32 * zoom;

        let mut positions: HashMap<String, PlanPoint> = HashMap::new();
        for (i, node) in lab.logical.nodes.iter().enumerate() {
            positions.insert(node.id.clone(), node_plan_pos(&plan, node, i));
        }

        // Rutas actuales de los cables para dibujar y hacer hit-testing.
        // Si un equipo aún no tiene posición guardada en el plano, usa su
        // posición provisional en pantalla para que el cable sea visible.
        let cable_routes: Vec<(String, Vec<PlanPoint>, Vec<Pos2>)> = lab
            .logical
            .cables
            .iter()
            .filter_map(|cable| {
                let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
                let route = cable_route(&plan, cable, &install).or_else(|| {
                    let a = *positions.get(&cable.a.node)?;
                    let b = *positions.get(&cable.b.node)?;
                    let mut pts = Vec::with_capacity(install.waypoints.len() + 2);
                    pts.push(a);
                    pts.extend(install.waypoints.iter().copied());
                    pts.push(b);
                    Some(pts)
                })?;
                let mut screen: Vec<Pos2> = route
                    .iter()
                    .map(|p| meters_to_screen(rect, pan, px_per_m, *p))
                    .collect();
                if let Some(port) =
                    realistic_port_screen(lab, &positions, &cable.a, rect, pan, px_per_m, zoom)
                {
                    if let Some(first) = screen.first_mut() {
                        *first = port;
                    }
                }
                if let Some(port) =
                    realistic_port_screen(lab, &positions, &cable.b, rect, pan, px_per_m, zoom)
                {
                    if let Some(last) = screen.last_mut() {
                        *last = port;
                    }
                }
                Some((cable.id.clone(), route, screen))
            })
            .collect();

        let ptr_m = response
            .interact_pointer_pos()
            .map(|ptr| screen_to_meters(rect, pan, px_per_m, ptr));

        // Herramientas de dibujo directo: pared/puerta/bandeja/línea y zona EMI.
        if let Some(kind) = active_tool.wall_kind() {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(m) = ptr_m {
                    self.realistic_draw_start =
                        Some(clamp_to_room(&plan, snap_plan_point(&plan, m)));
                }
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(start) = self.realistic_draw_start.take() {
                    if let Some(m) = ptr_m {
                        let end = clamp_to_room(&plan, snap_plan_point(&plan, m));
                        let length = ((end.x - start.x).powi(2) + (end.y - start.y).powi(2)).sqrt();
                        if length >= 0.1 {
                            let (prefix, label) = match kind {
                                PlanWallKind::Wall => ("wall", "Pared"),
                                PlanWallKind::Partition => ("partition", "Tabique"),
                                PlanWallKind::Door => ("door", "Puerta / paso"),
                                PlanWallKind::CableTray => ("tray", "Bandeja"),
                                PlanWallKind::PowerLine => ("power", "Línea eléctrica"),
                            };
                            let id =
                                next_realistic_id(prefix, plan.walls.iter().map(|w| w.id.clone()));
                            let count = plan.walls.iter().filter(|w| w.kind == kind).count();
                            plan.walls.push(PlanWall {
                                id,
                                label: format!("{label} {}", count + 1),
                                a: start,
                                b: end,
                                kind,
                                capacity: 0,
                                ..Default::default()
                            });
                            self.save_realistic_plan_edit(plan.clone(), "Dibujar en el plano");
                        } else {
                            self.toast("Arrastra en el plano para dibujar el elemento", true);
                        }
                    }
                }
            }
        } else if active_tool == RealisticTool::Emi {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(m) = ptr_m {
                    self.realistic_draw_start =
                        Some(clamp_to_room(&plan, snap_plan_point(&plan, m)));
                }
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(start) = self.realistic_draw_start.take() {
                    let radius = ptr_m
                        .map(|m| ((m.x - start.x).powi(2) + (m.y - start.y).powi(2)).sqrt())
                        .filter(|r| *r >= 0.25)
                        .unwrap_or(2.0)
                        .clamp(0.25, 500.0);
                    let id =
                        next_realistic_id("emi", plan.interference.iter().map(|z| z.id.clone()));
                    plan.interference.push(InterferenceZone {
                        id,
                        label: format!("Interferencia EMI {}", plan.interference.len() + 1),
                        center: start,
                        radius_m: radius,
                    });
                    self.save_realistic_plan_edit(plan.clone(), "Dibujar zona EMI");
                }
            }
        }

        // Arrastre en curso de un punto de ruta (vértice intermedio) con ajuste
        // magnético a la cuadrícula y a los ejes de paredes.
        if let Some((cable_id, index)) = self.drag_waypoint.clone() {
            if let Some(m) = ptr_m {
                let next = snap_plan_point(&plan, PlanPoint { x: m.x, y: m.y });
                if let Some(install) = plan.cables.get_mut(&cable_id) {
                    if let Some(slot) = install.waypoints.get_mut(index) {
                        if (slot.x - next.x).abs() + (slot.y - next.y).abs() > 0.02 {
                            self.drag_waypoint_moved = true;
                        }
                        *slot = next;
                    }
                }
                if let Some(state) = &mut self.lab_state {
                    if let Some(install) = state.logical.realistic.cables.get_mut(&cable_id) {
                        if let Some(slot) = install.waypoints.get_mut(index) {
                            *slot = next;
                        }
                    }
                }
            }
        }

        // Arrastre en curso de un equipo.
        if let Some((node_id, offset)) = self.drag_node.clone() {
            if let Some(m) = ptr_m {
                let next = clamp_to_room(
                    &plan,
                    snap_plan_point(
                        &plan,
                        PlanPoint {
                            x: m.x - offset.x as f64,
                            y: m.y - offset.y as f64,
                        },
                    ),
                );
                if let Some(old) = positions.get(&node_id) {
                    if (old.x - next.x).abs() + (old.y - next.y).abs() > 0.02 {
                        self.drag_moved = true;
                    }
                }
                positions.insert(node_id.clone(), next);
                plan.equipment.insert(node_id.clone(), next);
                if let Some(state) = &mut self.lab_state {
                    state.logical.realistic.equipment.insert(node_id, next);
                }
            }
        }

        // Geometría en pantalla de equipos y sus puertos para hit-testing y dibujo.
        let node_geoms: HashMap<String, (Rect, Vec<(String, Pos2)>)> = lab
            .logical
            .nodes
            .iter()
            .filter_map(|node| {
                let p = positions.get(&node.id)?;
                let center = meters_to_screen(rect, pan, px_per_m, *p);
                let node_rect = realistic_node_rect(center, zoom);
                let ports = realistic_node_ports(node, node_rect, zoom);
                Some((node.id.clone(), (node_rect, ports)))
            })
            .collect();

        // Doble clic cerca de un segmento de cable: inserta un punto de ruta
        // en ese segmento, respetando el snap activo de la cuadrícula/paredes.
        if !help_canvas_click && active_tool == RealisticTool::Select && response.double_clicked() {
            if let (Some(ptr), Some(m)) = (response.interact_pointer_pos(), ptr_m) {
                let nearest = cable_routes
                    .iter()
                    .filter(|(_, _, screen)| screen.len() >= 2)
                    .filter_map(|(id, _, screen)| {
                        let (seg, dist) = nearest_cable_segment(ptr, screen)?;
                        (dist <= 8.0).then_some((id.clone(), seg, dist))
                    })
                    .min_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((cable_id, segment, _)) = nearest {
                    let point =
                        clamp_to_room(&plan, snap_plan_point(&plan, PlanPoint { x: m.x, y: m.y }));
                    let install = plan.cables.entry(cable_id.clone()).or_default();
                    if insert_waypoint(install, segment, point) {
                        self.selected_cable = Some(cable_id.clone());
                        self.selected_node = None;
                        self.hood_selected = None;
                        if let Some(state) = &mut self.lab_state {
                            let install =
                                state.logical.realistic.cables.entry(cable_id).or_default();
                            insert_waypoint(install, segment, point);
                        }
                        let save_plan = self
                            .lab_state
                            .as_ref()
                            .map(|state| state.logical.realistic.clone());
                        if let (Some(lab_id), Some(save_plan)) =
                            (self.current_lab.clone(), save_plan)
                        {
                            self.spawn_action("Añadir punto de ruta", move |c| {
                                c.set_realistic_plan(&lab_id, &save_plan)?;
                                Ok(String::new())
                            });
                        }
                    } else {
                        self.toast("El cable ya tiene el máximo de 64 puntos de ruta", true);
                    }
                }
            }
        }

        // Clic derecho sobre un punto de ruta: lo elimina y guarda el plano.
        if !help_canvas_click
            && active_tool == RealisticTool::Select
            && response.secondary_clicked()
        {
            if let Some(ptr) = response.interact_pointer_pos() {
                let hit =
                    hit_cable_waypoint(&cable_routes, self.selected_cable.as_deref(), ptr, 11.0);
                if let Some((cable_id, index)) = hit {
                    if let Some(install) = plan.cables.get_mut(&cable_id) {
                        if index < install.waypoints.len() {
                            install.waypoints.remove(index);
                        }
                    }
                    if let Some(state) = &mut self.lab_state {
                        if let Some(install) = state.logical.realistic.cables.get_mut(&cable_id) {
                            if index < install.waypoints.len() {
                                install.waypoints.remove(index);
                            }
                        }
                    }
                    self.selected_cable = Some(cable_id);
                    self.selected_node = None;
                    self.hood_selected = None;
                    let save_plan = self
                        .lab_state
                        .as_ref()
                        .map(|state| state.logical.realistic.clone());
                    if let (Some(lab_id), Some(save_plan)) = (self.current_lab.clone(), save_plan) {
                        self.spawn_action("Eliminar punto de ruta", move |c| {
                            c.set_realistic_plan(&lab_id, &save_plan)?;
                            Ok(String::new())
                        });
                    }
                }
            }
        }

        // Clic primario: primero puertos para cablear; luego cable, equipo o vacío.
        if !help_canvas_click && response.clicked() {
            if let Some(ptr) = response.interact_pointer_pos() {
                let mut hit_port: Option<CableEndpoint> = None;
                for node in lab.logical.nodes.iter().rev() {
                    if let Some((_, ports)) = node_geoms.get(&node.id) {
                        for (port_id, pos) in ports {
                            if (*pos - ptr).length() <= 11.0 {
                                hit_port = Some(CableEndpoint {
                                    node: node.id.clone(),
                                    port: port_id.clone(),
                                });
                                break;
                            }
                        }
                    }
                    if hit_port.is_some() {
                        break;
                    }
                }
                if let Some(endpoint) = hit_port {
                    match self.port_pick.clone() {
                        None => {
                            self.port_pick = Some(endpoint);
                        }
                        Some(pick) if pick == endpoint => {
                            self.port_pick = None;
                        }
                        Some(pick) if pick.node == endpoint.node => {
                            self.toast("No se puede conectar un nodo consigo mismo", true);
                        }
                        Some(pick) => {
                            self.port_pick = None;
                            if let Some(lab_id) = self.current_lab.clone() {
                                let a = pick;
                                let b = endpoint;
                                self.spawn_action("Conectar cable", move |c| {
                                    c.connect_cable(&lab_id, &a, &b)?;
                                    Ok(String::new())
                                });
                            }
                        }
                    }
                } else if active_tool == RealisticTool::Select {
                    let mut hit_cable = None;
                    for (id, _, screen) in &cable_routes {
                        if screen.len() >= 2 && point_cable_distance(ptr, screen) <= 9.0 {
                            hit_cable = Some(id.clone());
                            break;
                        }
                    }
                    if let Some(cable_id) = hit_cable {
                        self.selected_cable = Some(cable_id);
                        self.selected_node = None;
                        self.hood_selected = None;
                    } else {
                        let mut hit_node = None;
                        for node in lab.logical.nodes.iter().rev() {
                            if let Some((node_rect, _)) = node_geoms.get(&node.id) {
                                if node_rect.expand(6.0).contains(ptr) {
                                    hit_node = Some(node.id.clone());
                                    break;
                                }
                            }
                        }
                        if let Some(node_id) = hit_node {
                            self.selected_node = Some(node_id);
                            self.selected_cable = None;
                            self.hood_selected = None;
                        } else {
                            self.selected_node = None;
                            self.selected_cable = None;
                            self.hood_selected = None;
                        }
                    }
                }
            }
        }

        // Inicio de arrastre de un punto de ruta intermedio o de un equipo.
        // Con Ctrl sobre un equipo se inicia una conexión automática.
        if response.drag_started_by(egui::PointerButton::Primary)
            && matches!(active_tool, RealisticTool::Select | RealisticTool::Cable)
        {
            if let (Some(ptr), Some(m)) = (response.interact_pointer_pos(), ptr_m) {
                // Prioridad a los vértices intermedios de la ruta del cable
                // seleccionado (y si no, de cualquier cable).
                let hit_waypoint = if active_tool == RealisticTool::Select {
                    hit_cable_waypoint(&cable_routes, self.selected_cable.as_deref(), ptr, 11.0)
                } else {
                    None
                };
                if let Some((cable_id, index)) = hit_waypoint {
                    self.selected_cable = Some(cable_id.clone());
                    self.selected_node = None;
                    self.hood_selected = None;
                    self.drag_waypoint = Some((cable_id, index));
                    self.drag_waypoint_moved = false;
                } else {
                    let over_port = node_geoms.values().any(|(_, ports)| {
                        ports.iter().any(|(_, pos)| (*pos - ptr).length() <= 11.0)
                    });
                    if !over_port {
                        let mut hit = None;
                        for node in lab.logical.nodes.iter().rev() {
                            if let (Some(p), Some((node_rect, _))) =
                                (positions.get(&node.id), node_geoms.get(&node.id))
                            {
                                if node_rect.expand(6.0).contains(ptr) {
                                    hit = Some((node.id.clone(), *p));
                                    break;
                                }
                            }
                        }
                        if let Some((node_id, p)) = hit {
                            self.selected_node = Some(node_id.clone());
                            self.selected_cable = None;
                            self.hood_selected = None;
                            let ctrl_held = active_tool == RealisticTool::Cable
                                || ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                            if ctrl_held {
                                self.drag_connect = Some(node_id);
                                self.drag_node = None;
                                self.drag_moved = false;
                            } else {
                                self.drag_node = Some((
                                    node_id,
                                    Vec2::new((m.x - p.x) as f32, (m.y - p.y) as f32),
                                ));
                                self.drag_moved = false;
                            }
                        }
                    }
                }
            }
        }

        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(source_id) = self.drag_connect.take() {
                if let Some(ptr) = response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                {
                    let target_id = lab.logical.nodes.iter().rev().find_map(|node| {
                        node_geoms
                            .get(&node.id)
                            .is_some_and(|(node_rect, _)| node_rect.expand(6.0).contains(ptr))
                            .then(|| node.id.clone())
                    });
                    if let Some(target_id) = target_id {
                        if target_id != source_id {
                            self.auto_connect_nodes(lab, &source_id, &target_id);
                        }
                    }
                }
            }
            if let Some((cable_id, index)) = self.drag_waypoint.take() {
                if self.drag_waypoint_moved {
                    if let Some(state) = &mut self.lab_state {
                        if let Some(p) = state
                            .logical
                            .realistic
                            .cables
                            .get(&cable_id)
                            .and_then(|install| install.waypoints.get(index).copied())
                        {
                            if let Some(install) = plan.cables.get_mut(&cable_id) {
                                install.waypoints[index] = p;
                            }
                        }
                    }
                    let save_plan = self
                        .lab_state
                        .as_ref()
                        .map(|state| state.logical.realistic.clone());
                    if let (Some(lab_id), Some(save_plan)) = (self.current_lab.clone(), save_plan) {
                        self.spawn_action("Mover punto de ruta", move |c| {
                            c.set_realistic_plan(&lab_id, &save_plan)?;
                            Ok(String::new())
                        });
                    }
                }
                self.drag_waypoint_moved = false;
            }
            if let Some((node_id, _)) = self.drag_node.take() {
                if self.drag_moved {
                    if let Some(state) = &mut self.lab_state {
                        if let Some(p) = positions.get(&node_id) {
                            state
                                .logical
                                .realistic
                                .equipment
                                .insert(node_id.clone(), *p);
                        }
                    }
                    let save_plan = self
                        .lab_state
                        .as_ref()
                        .map(|state| state.logical.realistic.clone());
                    if let (Some(lab_id), Some(save_plan)) = (self.current_lab.clone(), save_plan) {
                        self.spawn_action("Mover equipo", move |c| {
                            c.set_realistic_plan(&lab_id, &save_plan)?;
                            Ok(String::new())
                        });
                    }
                }
                self.drag_moved = false;
            }
        }

        // Fondo, cuadrícula y sala.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette().canvas_deep);
        let cell_px = 40.0 * zoom;
        if cell_px > 8.0 {
            let grid_color = palette().grid_line;
            let mut x = rect.min.x + pan.x.rem_euclid(cell_px);
            while x < rect.max.x {
                painter.line_segment(
                    [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)],
                    Stroke::new(1.0, grid_color),
                );
                x += cell_px;
            }
            let mut y = rect.min.y + pan.y.rem_euclid(cell_px);
            while y < rect.max.y {
                painter.line_segment(
                    [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)],
                    Stroke::new(1.0, grid_color),
                );
                y += cell_px;
            }
        }
        let room_a = meters_to_screen(rect, pan, px_per_m, PlanPoint { x: 0.0, y: 0.0 });
        let room_b = meters_to_screen(
            rect,
            pan,
            px_per_m,
            PlanPoint {
                x: plan.room_width_m,
                y: plan.room_height_m,
            },
        );
        let room_rect = Rect::from_two_pos(room_a, room_b);
        painter.rect_filled(room_rect, 0.0, palette().canvas_fill);
        painter.rect_stroke(
            room_rect,
            0.0,
            Stroke::new(2.0, palette().border),
            egui::StrokeKind::Inside,
        );

        // Zonas de interferencia.
        for zone in &plan.interference {
            let center = meters_to_screen(rect, pan, px_per_m, zone.center);
            let radius = (zone.radius_m as f32 * px_per_m).max(1.0);
            painter.circle_filled(
                center,
                radius,
                Color32::from_rgba_unmultiplied(240, 140, 40, 26),
            );
            painter.circle_stroke(center, radius, Stroke::new(1.5, palette().warn));
            painter.text(
                Pos2::new(center.x, center.y - radius - 8.0),
                egui::Align2::CENTER_CENTER,
                if zone.label.trim().is_empty() {
                    "Interferencias"
                } else {
                    zone.label.as_str()
                },
                FontId::proportional(10.0),
                palette().warn,
            );
        }

        // Paredes, tabiques, puertas y bandejas.
        for wall in &plan.walls {
            let a = meters_to_screen(rect, pan, px_per_m, wall.a);
            let b = meters_to_screen(rect, pan, px_per_m, wall.b);
            let color = wall_color(wall.kind);
            let width = match wall.kind {
                PlanWallKind::Wall => 4.0,
                PlanWallKind::Partition => 2.5,
                PlanWallKind::Door | PlanWallKind::CableTray => 3.0,
                PlanWallKind::PowerLine => 2.0,
            };
            painter.line_segment([a, b], Stroke::new(width, color));
            let mid = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            let label = if wall.label.trim().is_empty() {
                wall.kind.label().to_string()
            } else {
                format!("{} ({})", wall.label, wall.kind.label())
            };
            painter.text(
                mid - Vec2::new(0.0, 9.0),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(9.5),
                color,
            );
        }

        // Vista previa de la herramienta de dibujo activa.
        if let Some(start) = self.realistic_draw_start {
            let a = meters_to_screen(rect, pan, px_per_m, start);
            if let Some(kind) = active_tool.wall_kind() {
                let color = wall_color(kind);
                if let Some(m) = ptr_m {
                    let b = meters_to_screen(rect, pan, px_per_m, m);
                    painter.line_segment([a, b], Stroke::new(2.5, color.gamma_multiply(0.7)));
                    painter.circle_filled(a, 3.0, color);
                    painter.circle_filled(b, 3.0, color);
                }
            } else if active_tool == RealisticTool::Emi {
                let radius_px = ptr_m
                    .map(|m| {
                        ((m.x - start.x).powi(2) + (m.y - start.y).powi(2)).sqrt() as f32 * px_per_m
                    })
                    .filter(|r| *r >= 4.0)
                    .unwrap_or(2.0 * px_per_m);
                painter.circle_stroke(
                    a,
                    radius_px,
                    Stroke::new(2.0, palette().warn.gamma_multiply(0.8)),
                );
                painter.circle_filled(a, 3.0, palette().warn);
            }
        }

        // Cables.
        let pointer = response.hover_pos();
        let mut cable_hover = None;
        for (id, route, screen) in &cable_routes {
            let selected = self.selected_cable.as_deref() == Some(id.as_str());
            let Some(cable) = lab.logical.cables.iter().find(|cable| &cable.id == id) else {
                continue;
            };
            let active = cable_is_up(cable, lab);
            let medium = cable_medium(lab, cable);
            let install = plan.cables.get(id).cloned().unwrap_or_default();
            let length = route_length_m(route, install.slack_m);
            let over_range = length > effective_spec(&install).max_distance_m + 1e-9;
            let base_color = if over_range {
                palette().err
            } else {
                self.cable_color(medium)
            };
            let [r, g, b, _] = base_color.to_array();
            let color = if active {
                base_color
            } else {
                Color32::from_rgba_unmultiplied(r, g, b, 112)
            };
            let stroke = Stroke::new(if selected { 3.5 } else { 2.2 }, color);
            for index in 0..screen.len().saturating_sub(1) {
                let curve = cable_segment_curve(screen, index);
                if active {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    ));
                } else {
                    let points = cable_segment_polyline(screen, index, 16);
                    draw_dashed_polyline(&painter, &points, stroke, 7.0, 5.0);
                }
            }
            for (idx, p) in screen.iter().enumerate() {
                if idx == 0 || idx + 1 == screen.len() {
                    painter.circle_filled(*p, 3.5, color);
                } else {
                    painter.circle_stroke(*p, 4.0, Stroke::new(2.0, color));
                }
            }
            if cable_hover.is_none()
                && pointer.is_some_and(|ptr| point_cable_distance(ptr, screen) <= 8.0)
            {
                cable_hover = Some(cable_hover_label_with_length(lab, cable, Some(length)));
            }
        }
        if let Some(label) = cable_hover {
            let _ = response.clone().on_hover_text(label);
        }

        // Equipos y sus puertos.
        for node in &lab.logical.nodes {
            let Some(p) = positions.get(&node.id) else {
                continue;
            };
            let center = meters_to_screen(rect, pan, px_per_m, *p);
            let node_rect = realistic_node_rect(center, zoom);
            let ports = realistic_node_ports(node, node_rect, zoom);
            let selected = self.selected_node.as_deref() == Some(node.id.as_str());
            let visual = NodeVisual::from_node(node);
            let accent = visual.resolved_color(node.kind);
            let corner = egui::CornerRadius::same(RADIUS_SM);
            painter.rect_filled(node_rect, corner, palette().topology_node_fill);
            painter.rect_stroke(
                node_rect,
                corner,
                Stroke::new(
                    if selected { 2.5 } else { 1.2 },
                    if selected { palette().warn } else { accent },
                ),
                egui::StrokeKind::Inside,
            );
            let pos_text = format!("{:.1}, {:.1} m", p.x, p.y);
            painter.text(
                Pos2::new(node_rect.center().x, node_rect.min.y + 15.0 * zoom),
                egui::Align2::CENTER_CENTER,
                format!("{} {}", visual.glyph(node.kind), node.name),
                FontId::proportional((12.0 * zoom).clamp(8.0, 18.0)),
                palette().topology_node_text,
            );
            painter.text(
                Pos2::new(node_rect.center().x, node_rect.min.y + 33.0 * zoom),
                egui::Align2::CENTER_CENTER,
                pos_text,
                FontId::proportional((9.5 * zoom).clamp(7.0, 12.0)),
                palette().muted,
            );
            for (i, (port_id, pos)) in ports.iter().enumerate() {
                let connected_up = lab.logical.cables.iter().any(|cable| {
                    ((cable.a.node == node.id && cable.a.port == *port_id)
                        || (cable.b.node == node.id && cable.b.port == *port_id))
                        && cable_is_up(cable, lab)
                });
                let picking = self
                    .port_pick
                    .as_ref()
                    .map(|pick| pick.node == node.id && pick.port == *port_id)
                    .unwrap_or(false);
                let color = if picking {
                    palette().warn
                } else if connected_up {
                    palette().running
                } else {
                    palette().muted
                };
                painter.circle_filled(*pos, 5.5 * zoom.max(0.7), palette().topology_port_fill);
                painter.circle_stroke(*pos, 5.5 * zoom.max(0.7), Stroke::new(2.0, color));
                if picking {
                    painter.circle_stroke(*pos, 9.5, Stroke::new(2.0, palette().warn));
                }
                if zoom >= 1.05 {
                    let label = node
                        .ports
                        .get(i)
                        .map(|port| port.name.as_str())
                        .unwrap_or(port_id.as_str());
                    let label_pos = if node.backend == NodeBackend::Vm {
                        Pos2::new(pos.x, pos.y - 12.0)
                    } else {
                        Pos2::new(pos.x, pos.y + 12.0)
                    };
                    let align = if node.backend == NodeBackend::Vm {
                        egui::Align2::CENTER_BOTTOM
                    } else {
                        egui::Align2::CENTER_TOP
                    };
                    painter.text(
                        label_pos,
                        align,
                        label,
                        FontId::proportional(9.0),
                        palette().muted,
                    );
                }
            }
        }

        // Vista previa de conexión automática al arrastrar con Ctrl.
        if let Some(source_id) = self.drag_connect.as_deref() {
            if let (Some((src_rect, _)), Some(ptr)) = (
                node_geoms.get(source_id),
                response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos())),
            ) {
                let hovered = lab.logical.nodes.iter().rev().find_map(|node| {
                    node_geoms
                        .get(&node.id)
                        .is_some_and(|(node_rect, _)| node_rect.expand(6.0).contains(ptr))
                        .then(|| (&node.id, node_geoms.get(&node.id)))
                });
                let (target_center, valid) = match hovered {
                    Some((id, Some((node_rect, _)))) => (Some(node_rect.center()), id != source_id),
                    _ => (None, false),
                };
                let corner = egui::CornerRadius::same(RADIUS_SM);
                painter.rect_stroke(
                    *src_rect,
                    corner,
                    Stroke::new(2.5, palette().warn),
                    egui::StrokeKind::Inside,
                );
                if let Some((_, Some((node_rect, _)))) = hovered {
                    painter.rect_stroke(
                        *node_rect,
                        corner,
                        Stroke::new(
                            2.5,
                            if valid {
                                palette().running
                            } else {
                                palette().err
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                draw_drag_connect_preview(&painter, src_rect.center(), target_center, ptr, valid);
            }
        }

        if lab.logical.nodes.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Sin equipos: añade equipos con «Nuevo equipo» y arrástralos por el plano.",
                FontId::proportional(14.0),
                palette().empty_text,
            );
        }
    }

    /// Fija un preset de cámara 3D y reinicia el encuadre para la sala actual.
    fn set_realistic_camera_preset(&mut self, preset: CameraPreset, width_m: f32, height_m: f32) {
        self.realistic_camera_preset = preset;
        self.realistic_camera = Camera3D::from_preset(preset, width_m, height_m);
        self.realistic_camera_key = None;
        self.topo_zoom = 1.0;
        self.topo_pan = Vec2::ZERO;
    }

    /// Visor 3D integrado del plano realista: cámara orbital con paneo/zoom,
    /// picking de equipos y cables sincronizado con el inspector y dibujo
    /// ordenado por profundidad (pintor).
    fn view_realistic_plan_3d(&mut self, ui: &mut egui::Ui, lab: &LabState, plan: &RealisticPlan) {
        let size = egui::vec2(
            ui.available_width().max(200.0),
            ui.available_height().max(200.0),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if !ui.is_rect_visible(rect) {
            return;
        }
        help::note(
            ui,
            &response,
            "Vista 3D: botón derecho para orbitar, botón central o Mayús+derecho para desplazar, rueda para zoom y clic para seleccionar equipos o cables",
        );
        let help_canvas_click = help::is_mode(ui.ctx()) && response.clicked();
        if help_canvas_click {
            help::trigger(
                ui.ctx(),
                "Visor 3D del plano realista",
                "Sala, paredes con huecos de puertas, equipos, bandejas, EMI y cables en tres dimensiones",
                "Arrastra con el botón derecho para orbitar la cámara, con el botón central o Mayús+botón derecho para desplazar la vista y usa la rueda para acercar o alejar (zoom sincronizado con el plano 2D). Haz clic en un equipo o cable para seleccionarlo y editar su ficha en el inspector. Usa los botones Isométrica, Superior, Frontal y Centrar para recolocar la cámara.",
            );
        }

        let scene = Scene3D::from_logical(&lab.logical);
        let width_m = plan.room_width_m.max(0.5) as f32;
        let height_m = plan.room_height_m.max(0.5) as f32;
        let key = format!(
            "{}:{width_m:.2}:{height_m:.2}",
            self.current_lab.clone().unwrap_or_default()
        );
        if self.realistic_camera_key.as_deref() != Some(key.as_str()) {
            self.realistic_camera =
                Camera3D::from_preset(self.realistic_camera_preset, width_m, height_m);
            self.realistic_camera_key = Some(key);
        }

        // Zoom con rueda compartido con el estado global del lienzo.
        if let Some(_ptr) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old_zoom = self.topo_zoom;
                let new_zoom = (old_zoom * (1.0 + scroll * 0.0015)).clamp(0.25, 4.0);
                if (new_zoom - old_zoom).abs() > f32::EPSILON {
                    self.topo_zoom = new_zoom;
                }
            }
        }

        let fit = self
            .realistic_camera
            .fit_distance(scene.room_width_m, scene.room_height_m);
        let mut camera = self.realistic_camera;
        camera.distance = fit / self.topo_zoom.clamp(0.25, 4.0);

        let shift = ui.input(|i| i.modifiers.shift);
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Middle)
            || (shift && response.dragged_by(egui::PointerButton::Secondary))
        {
            camera.pan([delta.x, delta.y], rect.height());
            self.realistic_camera = camera;
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            camera.orbit([delta.x, delta.y]);
            self.realistic_camera = camera;
        }
        camera.distance = fit / self.topo_zoom.clamp(0.25, 4.0);

        // Picking con clic primario sincronizado con el inspector.
        if !help_canvas_click && response.clicked() {
            if let Some(ptr) = response.interact_pointer_pos() {
                let ray = camera.ray_from_screen(ptr, rect);
                match scene.pick(&ray) {
                    Some(ScenePick::Equipment(id)) => {
                        self.selected_node = Some(id);
                        self.selected_cable = None;
                        self.hood_selected = None;
                        self.port_pick = None;
                    }
                    Some(ScenePick::Cable(id)) => {
                        self.selected_cable = Some(id);
                        self.selected_node = None;
                        self.hood_selected = None;
                        self.port_pick = None;
                    }
                    None => {
                        self.selected_node = None;
                        self.selected_cable = None;
                        self.hood_selected = None;
                    }
                }
            }
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette().canvas_deep);

        let project = |p: Vec3| camera.project(p, rect);

        // Suelo de la sala y rejilla métrica.
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(scene.room_width_m, 0.0, 0.0),
            Vec3::new(scene.room_width_m, scene.room_height_m, 0.0),
            Vec3::new(0.0, scene.room_height_m, 0.0),
        ];
        if let (Some(a), Some(b), Some(c), Some(d)) = (
            project(corners[0]),
            project(corners[1]),
            project(corners[2]),
            project(corners[3]),
        ) {
            painter.add(egui::Shape::convex_polygon(
                vec![a.pos, b.pos, c.pos, d.pos],
                with_alpha(palette().canvas_fill, 210),
                Stroke::new(2.0, palette().border),
            ));
        }
        let step = scene
            .grid_step_m
            .max(scene.room_width_m.max(scene.room_height_m) / 48.0);
        if step > 0.01 {
            let mut x = 0.0;
            while x <= scene.room_width_m + 1e-4 {
                if let (Some(a), Some(b)) = (
                    project(Vec3::new(x, 0.0, 0.0)),
                    project(Vec3::new(x, scene.room_height_m, 0.0)),
                ) {
                    painter.line_segment(
                        [a.pos, b.pos],
                        Stroke::new(1.0, with_alpha(palette().grid_line, 150)),
                    );
                }
                x += step;
            }
            let mut y = 0.0;
            while y <= scene.room_height_m + 1e-4 {
                if let (Some(a), Some(b)) = (
                    project(Vec3::new(0.0, y, 0.0)),
                    project(Vec3::new(scene.room_width_m, y, 0.0)),
                ) {
                    painter.line_segment(
                        [a.pos, b.pos],
                        Stroke::new(1.0, with_alpha(palette().grid_line, 150)),
                    );
                }
                y += step;
            }
        }

        enum Prim3D {
            Face {
                depth: f32,
                pts: Vec<Pos2>,
                fill: Color32,
                stroke: Stroke,
            },
            Line {
                depth: f32,
                a: Pos2,
                b: Pos2,
                stroke: Stroke,
                dashed: bool,
            },
        }
        let mut prims: Vec<Prim3D> = Vec::new();
        let push_prism =
            |prims: &mut Vec<Prim3D>, quads: &[[Vec3; 4]; 6], fill: Color32, stroke: Stroke| {
                for face in quads {
                    let mut pts = Vec::with_capacity(4);
                    let mut depth = 0.0_f32;
                    let mut visible = true;
                    for point in face {
                        match project(*point) {
                            Some(p) => {
                                pts.push(p.pos);
                                depth += p.depth;
                            }
                            None => {
                                visible = false;
                                break;
                            }
                        }
                    }
                    if visible {
                        prims.push(Prim3D::Face {
                            depth: depth / 4.0,
                            pts,
                            fill,
                            stroke,
                        });
                    }
                }
            };

        // Zonas EMI translúcidas como cilindros bajos.
        for zone in &scene.emi_zones {
            let segments = 24;
            let mut bottom = Vec::with_capacity(segments);
            let mut top = Vec::with_capacity(segments);
            let mut depth_sum = 0.0_f32;
            let mut ok = true;
            for i in 0..segments {
                let angle = i as f32 / segments as f32 * std::f32::consts::TAU;
                let x = zone.center.x + zone.radius_m * angle.cos();
                let y = zone.center.y + zone.radius_m * angle.sin();
                match (
                    project(Vec3::new(x, y, 0.02)),
                    project(Vec3::new(x, y, zone.height_m)),
                ) {
                    (Some(pb), Some(pt)) => {
                        bottom.push(pb.pos);
                        top.push(pt.pos);
                        depth_sum += pb.depth + pt.depth;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let depth = depth_sum / (segments as f32 * 2.0);
                let sides: Vec<(Pos2, Pos2)> = (0..segments)
                    .step_by(3)
                    .map(|i| (bottom[i], top[i]))
                    .collect();
                let fill = with_alpha(palette().warn, 26);
                let stroke = Stroke::new(1.0, with_alpha(palette().warn, 120));
                prims.push(Prim3D::Face {
                    depth: depth + zone.radius_m * 0.2,
                    pts: bottom,
                    fill,
                    stroke,
                });
                prims.push(Prim3D::Face {
                    depth,
                    pts: top,
                    fill: with_alpha(palette().warn, 20),
                    stroke,
                });
                for (a, b) in sides {
                    prims.push(Prim3D::Line {
                        depth,
                        a,
                        b,
                        stroke: Stroke::new(1.0, with_alpha(palette().warn, 90)),
                        dashed: false,
                    });
                }
            }
        }

        // Líneas eléctricas.
        for line in &scene.power_lines {
            if let (Some(a), Some(b)) = (project(line.a), project(line.b)) {
                prims.push(Prim3D::Line {
                    depth: (a.depth + b.depth) * 0.5,
                    a: a.pos,
                    b: b.pos,
                    stroke: Stroke::new(2.4, palette().warn),
                    dashed: true,
                });
            }
        }

        // Bandejas portacables.
        for tray in &scene.trays {
            if let Some(quads) = prism_quads(
                tray.a,
                tray.b,
                tray.width_m,
                tray.elevation_m - tray.thickness_m * 0.5,
                tray.elevation_m + tray.thickness_m * 0.5,
            ) {
                push_prism(
                    &mut prims,
                    &quads,
                    with_alpha(palette().muted, 120),
                    Stroke::new(1.0, with_alpha(palette().text, 150)),
                );
            }
        }

        // Paredes y tabiques.
        for wall in &scene.walls {
            if let Some(quads) = prism_quads(wall.a, wall.b, wall.thickness_m, 0.0, wall.height_m) {
                let fill = match wall.kind {
                    WallKind3D::Wall => with_alpha(palette().border, 225),
                    WallKind3D::Partition => with_alpha(palette().muted, 195),
                };
                push_prism(
                    &mut prims,
                    &quads,
                    fill,
                    Stroke::new(1.0, with_alpha(palette().text, 120)),
                );
            }
        }

        // Puertas: hueco libre hasta la altura de paso y dintel encima.
        for door in &scene.doors {
            if door.wall_height_m > door.opening_height_m + 0.02 {
                if let Some(quads) = prism_quads(
                    door.a,
                    door.b,
                    door.thickness_m,
                    door.opening_height_m,
                    door.wall_height_m,
                ) {
                    push_prism(
                        &mut prims,
                        &quads,
                        with_alpha(palette().border, 220),
                        Stroke::new(1.0, with_alpha(palette().text, 120)),
                    );
                }
            }
            // Marco inferior del hueco de paso.
            if let (Some(a), Some(b)) = (
                project(Vec3::new(door.a.x, door.a.y, 0.03)),
                project(Vec3::new(door.b.x, door.b.y, 0.03)),
            ) {
                prims.push(Prim3D::Line {
                    depth: (a.depth + b.depth) * 0.5,
                    a: a.pos,
                    b: b.pos,
                    stroke: Stroke::new(2.0, palette().running),
                    dashed: false,
                });
            }
        }

        // Equipos como volúmenes con color de estado y borde de selección.
        for eq in &scene.equipment {
            let node = lab.logical.nodes.iter().find(|n| n.id == eq.id);
            let accent = node
                .map(|n| NodeVisual::from_node(n).resolved_color(n.kind))
                .unwrap_or_else(|| palette().border);
            let selected = self.selected_node.as_deref() == Some(eq.id.as_str());
            let base = blend(palette().topology_node_fill, accent, 0.35);
            let status_color = match eq.status {
                LinkState::Ok => palette().running,
                LinkState::Degraded => palette().warn,
                LinkState::Down => palette().err,
            };
            let stroke = if selected {
                Stroke::new(2.6, palette().warn)
            } else {
                Stroke::new(1.4, status_color)
            };
            let quads = box_quads(eq.min, eq.max);
            push_prism(&mut prims, &quads, with_alpha(base, 232), stroke);
        }

        // Cables con subidas verticales, color por medio y estado del enlace.
        for cable in &scene.cables {
            let selected = self.selected_cable.as_deref() == Some(cable.id.as_str());
            let medium_color = self.cable_color(cable.medium);
            let color = match cable.state {
                LinkState::Ok => medium_color,
                LinkState::Degraded => blend(medium_color, palette().warn, 0.45),
                LinkState::Down => palette().err,
            };
            let dashed = cable.state == LinkState::Down;
            for seg in cable.points.windows(2) {
                let (Some(a), Some(b)) = (project(seg[0]), project(seg[1])) else {
                    continue;
                };
                let depth = (a.depth + b.depth) * 0.5;
                if selected {
                    prims.push(Prim3D::Line {
                        depth: depth - 0.001,
                        a: a.pos,
                        b: b.pos,
                        stroke: Stroke::new(4.6, with_alpha(palette().warn, 150)),
                        dashed: false,
                    });
                }
                prims.push(Prim3D::Line {
                    depth,
                    a: a.pos,
                    b: b.pos,
                    stroke: Stroke::new(if selected { 2.6 } else { 2.1 }, color),
                    dashed,
                });
            }
        }

        prims.sort_by(|a, b| {
            let da = match a {
                Prim3D::Face { depth, .. } | Prim3D::Line { depth, .. } => *depth,
            };
            let db = match b {
                Prim3D::Face { depth, .. } | Prim3D::Line { depth, .. } => *depth,
            };
            db.total_cmp(&da)
        });
        for prim in prims {
            match prim {
                Prim3D::Face {
                    pts, fill, stroke, ..
                } => {
                    if pts.len() >= 3 {
                        painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
                    }
                }
                Prim3D::Line {
                    a,
                    b,
                    stroke,
                    dashed,
                    ..
                } => {
                    if dashed {
                        draw_dashed_polyline(&painter, &[a, b], stroke, 7.0, 5.0);
                    } else {
                        painter.line_segment([a, b], stroke);
                    }
                }
            }
        }

        // Etiquetas de equipos con su estado y de zonas EMI.
        for eq in &scene.equipment {
            let top_center = Vec3::new(
                (eq.min.x + eq.max.x) * 0.5,
                (eq.min.y + eq.max.y) * 0.5,
                eq.max.z,
            );
            if let Some(p) = project(top_center) {
                let node = lab.logical.nodes.iter().find(|n| n.id == eq.id);
                let (glyph, name) = match node {
                    Some(n) => (NodeVisual::from_node(n).glyph(n.kind), n.name.clone()),
                    None => ("", eq.label.clone()),
                };
                let selected = self.selected_node.as_deref() == Some(eq.id.as_str());
                let color = if selected {
                    palette().warn
                } else {
                    palette().topology_node_text
                };
                painter.text(
                    p.pos - Vec2::new(0.0, 3.0),
                    egui::Align2::CENTER_BOTTOM,
                    format!("{glyph} {name}"),
                    FontId::proportional(11.0),
                    color,
                );
                let status_color = match eq.status {
                    LinkState::Ok => palette().running,
                    LinkState::Degraded => palette().warn,
                    LinkState::Down => palette().err,
                };
                painter.text(
                    p.pos + Vec2::new(0.0, 3.0),
                    egui::Align2::CENTER_TOP,
                    eq.status.label(),
                    FontId::proportional(9.5),
                    status_color,
                );
            }
        }
        for zone in &scene.emi_zones {
            let label_pos = Vec3::new(zone.center.x, zone.center.y, zone.height_m + 0.25);
            if let Some(p) = project(label_pos) {
                if !zone.label.trim().is_empty() {
                    painter.text(
                        p.pos,
                        egui::Align2::CENTER_CENTER,
                        &zone.label,
                        FontId::proportional(10.0),
                        palette().warn,
                    );
                }
            }
        }

        if lab.logical.nodes.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Sin equipos: vuelve a 2D para añadir y colocar equipos en el plano.",
                FontId::proportional(14.0),
                palette().empty_text,
            );
        }
    }

    /// Ficha del cable seleccionado en el inspector: medio, longitud, ficha
    /// técnica, alertas y acceso al editor de ruta y al catálogo comparativo.
    pub(in crate::native) fn realistic_cable_inspector(
        &mut self,
        ui: &mut egui::Ui,
        lab: &LabState,
        cable: &LogicalCable,
    ) {
        let plan = &lab.logical.realistic;
        let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
        let spec = effective_spec(&install);
        let length =
            cable_route(plan, cable, &install).map(|route| route_length_m(&route, install.slack_m));
        ui.separator();
        ui.strong("Instalación física");
        ui.horizontal(|ui| {
            ui.label(format!(
                "Medio: {}{}",
                spec.label,
                if spec.custom { " (personalizado)" } else { "" }
            ));
            if !spec.custom && help::cable_info_button(ui, install.medium) {
                self.cable_info = Some(install.medium);
            }
        });
        let eval = evaluate_link(&lab.logical, cable);
        let state_color = match eval.state {
            LinkState::Ok => palette().running,
            LinkState::Degraded => palette().warn,
            LinkState::Down => palette().err,
        };
        ui.label(
            egui::RichText::new(format!(
                "Simulación en netns: {}",
                simulation_summary_for_eval(&eval)
            ))
            .small()
            .color(state_color),
        );
        let observed: Vec<&LinkSimulation> = lab
            .simulations
            .iter()
            .filter(|sim| sim.cable_id == cable.id)
            .collect();
        for sim in observed {
            let detail = if sim.observed {
                format!("netem observado en {}: {}", sim.iface, sim.qdisc)
            } else {
                format!("sin qdisc netem observado en {}", sim.iface)
            };
            ui.label(egui::RichText::new(detail).small().color(palette().muted));
            if let Some(err) = &sim.error {
                ui.label(
                    egui::RichText::new(format!("Error de tc en {}: {err}", sim.iface))
                        .small()
                        .color(palette().err),
                );
            }
        }
        let cable_cost = length.unwrap_or(0.0)
            * (1.0 + plan.cable_waste_percent / 100.0)
            * spec.cost_per_meter_eur
            + 2.0 * spec.connector_cost_eur;
        ui.label(
            egui::RichText::new(format!(
                "Coste estimado del cable: {} · detalle en la pestaña «Presupuesto»",
                format_eur(cable_cost)
            ))
            .small()
            .color(palette().muted),
        );
        match length {
            Some(len) => {
                let over = len > spec.max_distance_m + 1e-9;
                ui.label(
                    egui::RichText::new(format!(
                        "Longitud calculada: {} (máx. {})",
                        format_meters(len),
                        format_meters(spec.max_distance_m)
                    ))
                    .color(if over { palette().err } else { palette().text }),
                );
            }
            None => {
                ui.label(
                    egui::RichText::new("Sin posición de ambos equipos en el plano")
                        .color(palette().warn),
                );
            }
        }
        ui.label(
            egui::RichText::new(format!(
                "Holgura vertical/rack: {} · {} punto(s) de ruta",
                format_meters(install.slack_m),
                install.waypoints.len()
            ))
            .small()
            .color(palette().muted),
        );
        ui.label(
            egui::RichText::new(format!(
                "Velocidad máx.: {} · EMI: {} · Conector: {}",
                spec.max_speed_label,
                spec.emi_resistance.label(),
                spec.connector_label
            ))
            .small()
            .color(palette().muted),
        );
        let cable_alerts: Vec<CableAlert> = validate_realistic(&lab.logical)
            .into_iter()
            .filter(|a| a.cable_id == cable.id)
            .collect();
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
        ui.horizontal_wrapped(|ui| {
            let edit = ui.button("Editar medio y ruta…");
            help::note(ui, &edit, "Cambiar el medio, la holgura y los puntos de ruta del cable");
            if help::clicked(
                ui,
                &edit,
                "Editar medio y ruta…",
                "Cambiar el medio, la holgura y los puntos de ruta del cable",
                "Abre el formulario del cable para elegir otro medio, ajustar la holgura vertical/rack y definir puntos intermedios que rodeen paredes.",
            ) {
                let name = format!(
                    "{}:{} {} {}:{}",
                    cable.a.node,
                    cable.a.port,
                    egui_phosphor::regular::ARROWS_LEFT_RIGHT,
                    cable.b.node,
                    cable.b.port
                );
                self.cable_route_form = Some(CableRouteForm {
                    cable_id: cable.id.clone(),
                    cable_name: name,
                    medium: install.medium,
                    slack_m: install.slack_m,
                    waypoints: install.waypoints.clone(),
                    custom: install.custom.clone(),
                    force: false,
                });
            }
            let catalog = ui.button("Cambiar medio…");
            help::note(ui, &catalog, "Elegir y aplicar otro medio al cable seleccionado");
            if help::clicked(
                ui,
                &catalog,
                "Cambiar medio del cable",
                "Elegir y aplicar otro medio al cable seleccionado",
                "Abre el catálogo comparativo; al seleccionar un medio se aplica directamente a este cable.",
            ) {
                self.show_cable_catalog = true;
            }
        });
    }

    /// Vista de documento «Presupuesto» para laboratorios realistas: desglose
    /// completo, desperdicio/margen configurables, edición rápida de costos y
    /// exportación CSV/JSON a la biblioteca de recursos.
    pub(in crate::native) fn view_realistic_budget(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            ui.label(egui::RichText::new("Cargando laboratorio…").color(palette().muted));
            return;
        };
        if lab.lab_type != LabType::Realistic {
            ui.label(
                egui::RichText::new("El presupuesto solo aplica a laboratorios realistas.")
                    .color(palette().muted),
            );
            return;
        }
        let mut plan = lab.logical.realistic.clone();
        let mut changed = false;
        let mut commit = false;
        let mut open_export: Option<&'static str> = None;

        ui.horizontal_wrapped(|ui| {
            ui.heading("Presupuesto del laboratorio");
            ui.separator();
            let csv = ui.button("Exportar CSV…");
            if csv.clicked() {
                open_export = Some("csv");
            }
            let json = ui.button("Exportar JSON…");
            if json.clicked() {
                open_export = Some("json");
            }
            let alerts = validate_realistic(&lab.logical);
            if !alerts.is_empty() {
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("{} alerta(s) de validación", alerts.len()))
                        .small()
                        .color(palette().warn),
                );
            }
        });
        if let Some(format) = open_export {
            let lab_id = self.current_lab.clone().unwrap_or_default();
            let safe_id: String = lab_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            self.budget_export = Some(BudgetExportDialog {
                path: format!("presupuestos/presupuesto-{safe_id}.{format}"),
                format: format.into(),
                overwrite: false,
            });
        }
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("realistic-budget-view-scroll")
            .show(ui, |ui| {
                ui.strong("Parámetros económicos y desperdicio");
                ui.add_space(SPACE_XS);
                egui::Grid::new("realistic-budget-params")
                    .striped(true)
                    .num_columns(4)
                    .spacing([18.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Desperdicio de cable (%)");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.cable_waste_percent)
                                .speed(0.5)
                                .range(0.0..=100.0)
                                .suffix(" %"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.label("Margen comercial (%)");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.margin_percent)
                                .speed(0.5)
                                .range(0.0..=100.0)
                                .suffix(" %"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.end_row();

                        ui.label("Horas de mano de obra");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.labor_hours)
                                .speed(0.25)
                                .range(0.0..=1_000_000.0)
                                .suffix(" h"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.label("Precio por hora (€)");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.labor_rate_eur)
                                .speed(0.5)
                                .range(0.0..=1_000_000.0)
                                .suffix(" €/h"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.end_row();

                        ui.label("Descuento comercial (%)");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.discount_percent)
                                .speed(0.5)
                                .range(0.0..=100.0)
                                .suffix(" %"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.label("Impuesto (%)");
                        let r = ui.add(
                            egui::DragValue::new(&mut plan.tax_percent)
                                .speed(0.5)
                                .range(0.0..=100.0)
                                .suffix(" %"),
                        );
                        if r.changed() {
                            changed = true;
                            commit |= r.lost_focus() || r.drag_stopped();
                        }
                        ui.end_row();
                    });

                if changed {
                    if let Some(state) = &mut self.lab_state {
                        state.logical.realistic = plan.clone();
                    }
                }
                let mut logical_for_bom = lab.logical.clone();
                logical_for_bom.realistic = plan.clone();
                let bom = calculate_bom(&logical_for_bom);

                ui.add_space(SPACE_SM);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Materiales: {}", format_eur(bom.materials_total_eur)));
                    ui.separator();
                    ui.strong(format!("Mano de obra: {}", format_eur(bom.labor_cost_eur)));
                    ui.separator();
                    ui.strong(format!("TOTAL: {}", format_eur(bom.total_eur)));
                });
                ui.add_space(SPACE_SM);
                ui.strong("Desglose de cables y conectores");
                if bom.lines.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Sin cables todavía. Conecta puertos y define su medio en el inspector del cable.",
                        )
                        .color(palette().muted),
                    );
                } else {
                    egui::Grid::new("realistic-bom-lines")
                        .striped(true)
                        .num_columns(8)
                        .spacing([14.0, 4.0])
                        .show(ui, |ui| {
                            ui.strong("Medio");
                            ui.strong("Metros");
                            ui.strong("Cables");
                            ui.strong("Conectores");
                            ui.strong("Metros con desperdicio");
                            ui.strong("Coste cable");
                            ui.strong("Coste conectores");
                            ui.strong("Total");
                            ui.end_row();
                            for line in &bom.lines {
                                ui.label(&line.label);
                                ui.label(format_meters(line.meters));
                                ui.label(line.cable_count.to_string());
                                ui.label(line.connector_count.to_string());
                                ui.label(format_meters(line.billed_meters));
                                ui.label(format_eur(line.cable_cost_eur));
                                ui.label(format_eur(line.connector_cost_eur));
                                ui.strong(format_eur(line.total_eur));
                                ui.end_row();
                            }
                        });
                }

                ui.add_space(SPACE_SM);
                ui.strong("Equipos (edición rápida del coste unitario)");
                if bom.equipment.is_empty() {
                    ui.label(egui::RichText::new("Sin equipos.").color(palette().muted));
                } else {
                    egui::Grid::new("realistic-bom-equipment")
                        .striped(true)
                        .num_columns(3)
                        .spacing([18.0, 4.0])
                        .show(ui, |ui| {
                            ui.strong("Equipo");
                            ui.strong("Coste unitario");
                            ui.strong("Total");
                            ui.end_row();
                            for item in &bom.equipment {
                                let cost = plan
                                    .equipment_costs
                                    .entry(item.node_id.clone())
                                    .or_insert(0.0);
                                ui.label(&item.name);
                                let r = ui.add(
                                    egui::DragValue::new(cost)
                                        .speed(1.0)
                                        .range(0.0..=10_000_000.0)
                                        .suffix(" €"),
                                );
                                if r.changed() {
                                    changed = true;
                                    commit |= r.lost_focus() || r.drag_stopped();
                                }
                                ui.label(format_eur(*cost));
                                ui.end_row();
                            }
                        });
                }

                ui.add_space(SPACE_SM);
                ui.strong("Resumen económico");
                egui::Grid::new("realistic-bom-summary")
                    .striped(true)
                    .num_columns(2)
                    .spacing([18.0, 4.0])
                    .show(ui, |ui| {
                        let rows = [
                            ("Cables", format_eur(bom.cable_total_eur)),
                            ("Conectores", format_eur(bom.connector_total_eur)),
                            ("Equipos", format_eur(bom.equipment_total_eur)),
                            (
                                "Margen comercial",
                                format!(
                                    "{} % -> {}",
                                    number_es(bom.margin_percent),
                                    format_eur(bom.margin_eur)
                                ),
                            ),
                            (
                                "Desperdicio de cable",
                                format!("{} %", number_es(bom.cable_waste_percent)),
                            ),
                            ("Materiales", format_eur(bom.materials_total_eur)),
                            (
                                "Descuento",
                                format!(
                                    "{} % -> -{}",
                                    number_es(bom.discount_percent),
                                    format_eur(bom.discount_eur)
                                ),
                            ),
                            (
                                "Mano de obra",
                                format!(
                                    "{} h x {}/h -> {}",
                                    number_es(bom.labor_hours),
                                    format_eur(bom.labor_rate_eur),
                                    format_eur(bom.labor_cost_eur)
                                ),
                            ),
                            ("Base imponible", format_eur(bom.tax_base_eur)),
                            (
                                "Impuesto",
                                format!(
                                    "{} % -> {}",
                                    number_es(bom.tax_percent),
                                    format_eur(bom.tax_eur)
                                ),
                            ),
                        ];
                        for (label, value) in rows {
                            ui.label(label);
                            ui.label(value);
                            ui.end_row();
                        }
                        ui.strong("TOTAL");
                        ui.strong(format_eur(bom.total_eur));
                        ui.end_row();
                    });
                ui.add_space(SPACE_XS);
                ui.label(
                    egui::RichText::new(
                        "Los cambios se guardan automáticamente al confirmar o soltar el control. \
                         Los costes por metro y conector de cada medio se definen en el catálogo/editor del plano.",
                    )
                    .small()
                    .color(palette().muted),
                );
            });

        if changed {
            if let Some(state) = &mut self.lab_state {
                state.logical.realistic = plan.clone();
            }
            if commit {
                self.save_realistic_plan_edit(plan, "Editar presupuesto");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puertos_del_plano_realista_se_anclan_al_borde_del_equipo() {
        let vm = LogicalNode {
            id: "vm1".into(),
            name: "PC1".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: "pc1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![
                LogicalPort {
                    id: "eth0".into(),
                    ..Default::default()
                },
                LogicalPort {
                    id: "eth1".into(),
                    ..Default::default()
                },
            ],
            router: None,
            status: String::new(),
            error: None,
        };
        let rect = realistic_node_rect(Pos2::new(200.0, 120.0), 1.0);
        let ports = realistic_node_ports(&vm, rect, 1.0);
        assert_eq!(ports.len(), 2);
        assert!(ports.iter().all(|(_, pos)| pos.y == rect.min.y));

        let sw = LogicalNode {
            id: "sw1".into(),
            name: "SW1".into(),
            kind: NodeKind::Switch,
            backend: NodeBackend::Bridge,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: "sw1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "p1".into(),
                ..Default::default()
            }],
            router: None,
            status: String::new(),
            error: None,
        };
        let sw_ports = realistic_node_ports(&sw, rect, 1.0);
        assert_eq!(sw_ports.len(), 1);
        assert_eq!(sw_ports[0].1.y, rect.max.y);
        assert_eq!(sw_ports[0].1.x, rect.center().x);
    }

    #[test]
    fn segmento_mas_cercano_de_curva_bezier_en_pantalla() {
        let screen = [
            Pos2::new(0.0, 0.0),
            Pos2::new(100.0, 0.0),
            Pos2::new(100.0, 100.0),
        ];
        let curve = cable_segment_curve(&screen, 0);
        assert_eq!(curve[0], screen[0]);
        assert_eq!(curve[3], screen[1]);
        // Puntos medios exactos de las curvas de ambos segmentos.
        let (seg, dist) = nearest_cable_segment(Pos2::new(50.0, -6.25), &screen).unwrap();
        assert_eq!(seg, 0);
        assert!(dist < 0.1);
        let (seg, dist) = nearest_cable_segment(Pos2::new(106.25, 50.0), &screen).unwrap();
        assert_eq!(seg, 1);
        assert!(dist < 0.1);
        let straight = [Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0)];
        let (seg, dist) = nearest_cable_segment(Pos2::new(40.0, 5.0), &straight).unwrap();
        assert_eq!(seg, 0);
        assert!((dist - 5.0).abs() < 0.1);
        assert!(nearest_cable_segment(Pos2::new(0.0, 0.0), &[]).is_none());
        assert_eq!(point_cable_distance(screen[0], &screen).round(), 0.0);
    }

    #[test]
    fn la_curva_pasa_por_los_extremos_y_por_cada_waypoint() {
        let anchors = [
            Pos2::new(10.0, 20.0),
            Pos2::new(60.0, 90.0),
            Pos2::new(140.0, 30.0),
        ];
        for index in 0..anchors.len() - 1 {
            let curve = cable_segment_curve(&anchors, index);
            assert_eq!(curve[0], anchors[index]);
            assert_eq!(curve[3], anchors[index + 1]);
        }
        let first = cable_segment_polyline(&anchors, 0, 8);
        assert!(first.iter().any(|p| (*p - anchors[0]).length() < 1e-3));
        let second = cable_segment_polyline(&anchors, 1, 8);
        assert!(second.iter().any(|p| (*p - anchors[2]).length() < 1e-3));
    }

    #[test]
    fn hit_de_punto_de_ruta_ignora_extremos() {
        let screen = [
            Pos2::new(0.0, 0.0),
            Pos2::new(50.0, 50.0),
            Pos2::new(100.0, 0.0),
        ];
        assert_eq!(hit_waypoint_index(&screen, Pos2::new(0.0, 0.0), 11.0), None);
        assert_eq!(
            hit_waypoint_index(&screen, Pos2::new(100.0, 0.0), 11.0),
            None
        );
        assert_eq!(
            hit_waypoint_index(&screen, Pos2::new(53.0, 47.0), 11.0),
            Some(0)
        );
        assert_eq!(
            hit_waypoint_index(&screen[..2], Pos2::new(50.0, 50.0), 11.0),
            None
        );
    }

    #[test]
    fn hit_de_waypoint_prioriza_el_cable_seleccionado() {
        let screen = vec![
            Pos2::new(0.0, 0.0),
            Pos2::new(50.0, 50.0),
            Pos2::new(100.0, 0.0),
        ];
        let routes = vec![
            ("cable-a".into(), Vec::new(), screen.clone()),
            ("cable-b".into(), Vec::new(), screen),
        ];

        assert_eq!(
            hit_cable_waypoint(&routes, Some("cable-b"), Pos2::new(50.0, 50.0), 11.0),
            Some(("cable-b".into(), 0))
        );
        assert_eq!(
            hit_cable_waypoint(&routes, None, Pos2::new(50.0, 50.0), 11.0),
            Some(("cable-a".into(), 0))
        );
    }

    #[test]
    fn insertar_punto_de_ruta_en_segmento_y_limite() {
        let mut install = CableInstall::default();
        assert!(insert_waypoint(
            &mut install,
            0,
            PlanPoint { x: 1.0, y: 1.0 }
        ));
        assert!(insert_waypoint(
            &mut install,
            0,
            PlanPoint { x: 2.0, y: 2.0 }
        ));
        assert!(insert_waypoint(
            &mut install,
            2,
            PlanPoint { x: 3.0, y: 3.0 }
        ));
        let xs: Vec<f64> = install.waypoints.iter().map(|p| p.x).collect();
        assert_eq!(xs, vec![2.0, 1.0, 3.0]);
        while insert_waypoint(&mut install, 0, PlanPoint { x: 0.0, y: 0.0 }) {}
        assert_eq!(install.waypoints.len(), 64);
    }
}

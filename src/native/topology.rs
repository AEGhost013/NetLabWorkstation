//! Vista de topología lógica interactiva del frontend nativo.
//!
//! Dibuja nodos, puertos y cables sobre un lienzo egui con zoom/arrastre.
//! Arrastrar un nodo actualiza su posición y la guarda con `POST /layout`;
//! hacer clic en dos puertos los conecta con `POST /cables`; el inspector
//! El inspector de la shell muestra detalles y acciones; las interacciones del
//! lienzo solo despachan las operaciones existentes del laboratorio.

use crate::native::app::*;
use crate::protocol::*;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;

const NODE_W: f32 = 156.0;
const NODE_H: f32 = 68.0;
const HALF_H: f32 = NODE_H / 2.0;

fn node_icon(kind: NodeKind) -> &'static str {
    default_node_icon(kind)
}

fn node_color(kind: NodeKind) -> Color32 {
    default_node_color(kind)
}

fn fallback_pos(index: usize) -> Pos2 {
    let col = index % 3;
    let row = index / 3;
    Pos2::new(190.0 + col as f32 * 260.0, 130.0 + row as f32 * 190.0)
}

pub(in crate::native) fn port_offset_with_span(
    port_count: usize,
    index: usize,
    max_span: f32,
) -> f32 {
    let n = port_count.max(1);
    if n <= 1 {
        return 0.0;
    }
    let span = ((n - 1) as f32 * 18.0).min(max_span);
    -span / 2.0 + span * (index.min(n - 1) as f32) / ((n - 1) as f32)
}

fn port_offset(port_count: usize, index: usize) -> f32 {
    port_offset_with_span(port_count, index, 124.0)
}

/// Resuelve el primer puerto libre de `node` o `"auto"` si el backend puede
/// crear uno nuevo (bridges y routers netns con menos de 8 puertos).
pub(in crate::native) fn resolve_auto_port(
    node: &LogicalNode,
    cables: &[LogicalCable],
) -> Result<String, String> {
    if node.backend == NodeBackend::Uplink
        && cables
            .iter()
            .any(|c| c.a.node == node.id || c.b.node == node.id)
    {
        return Err("El nodo Internet ya está conectado; desconecta su cable primero".into());
    }
    if let Some(port) = node.ports.iter().find(|port| {
        !cables.iter().any(|c| {
            (c.a.node == node.id && c.a.port == port.id)
                || (c.b.node == node.id && c.b.port == port.id)
        })
    }) {
        return Ok(port.id.clone());
    }
    if node.backend == NodeBackend::Bridge
        || (node.backend == NodeBackend::Netns && node.ports.len() < 8)
    {
        return Ok("auto".into());
    }
    Err(format!("El nodo {} no tiene puertos libres", node.name))
}

/// Calcula el par de extremos para conectar automáticamente dos nodos.
pub(in crate::native) fn auto_connect_endpoints(
    lab: &LabState,
    source_id: &str,
    target_id: &str,
) -> Result<(CableEndpoint, CableEndpoint), String> {
    if source_id == target_id {
        return Err("No se puede conectar un nodo consigo mismo".into());
    }
    let src = lab
        .logical
        .nodes
        .iter()
        .find(|n| n.id == source_id)
        .ok_or_else(|| "Nodo origen no encontrado".to_string())?;
    let dst = lab
        .logical
        .nodes
        .iter()
        .find(|n| n.id == target_id)
        .ok_or_else(|| "Nodo destino no encontrado".to_string())?;
    let a_port = resolve_auto_port(src, &lab.logical.cables)?;
    let b_port = resolve_auto_port(dst, &lab.logical.cables)?;
    Ok((
        CableEndpoint {
            node: source_id.to_string(),
            port: a_port,
        },
        CableEndpoint {
            node: target_id.to_string(),
            port: b_port,
        },
    ))
}

/// Dibuja la línea de vista previa mientras se arrastra con `Ctrl` para
/// conectar dos nodos automáticamente.
pub(in crate::native) fn draw_drag_connect_preview(
    painter: &egui::Painter,
    source_center: Pos2,
    target_center: Option<Pos2>,
    ptr: Pos2,
    valid: bool,
) {
    let end = target_center.unwrap_or(ptr);
    let color = if target_center.is_some() {
        if valid {
            palette().running
        } else {
            palette().err
        }
    } else {
        palette().warn
    };
    let delta = end - source_center;
    let dist = delta.length();
    if dist > 1.0 {
        let dir = delta / dist;
        let dash = 8.0;
        let gap = 5.0;
        let mut t = 0.0;
        while t < dist {
            let t_end = (t + dash).min(dist);
            painter.line_segment(
                [source_center + dir * t, source_center + dir * t_end],
                Stroke::new(2.5, color),
            );
            t += dash + gap;
        }
    }
    painter.circle_filled(end, 4.5, color);
    if target_center.is_some() {
        let mid = Pos2::new(
            (source_center.x + end.x) / 2.0,
            (source_center.y + end.y) / 2.0,
        );
        let label = if valid {
            "Soltar para conectar"
        } else {
            "Mismo nodo"
        };
        let badge = Rect::from_center_size(mid, Vec2::new(if valid { 126.0 } else { 88.0 }, 20.0));
        painter.rect_filled(badge, egui::CornerRadius::same(4), palette().panel_fill);
        painter.rect_stroke(
            badge,
            egui::CornerRadius::same(4),
            Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
        painter.text(
            mid,
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            color,
        );
    }
}

fn world_to_screen(rect: Rect, pan: Vec2, zoom: f32, world: Pos2) -> Pos2 {
    Pos2::new(
        rect.min.x + pan.x + world.x * zoom,
        rect.min.y + pan.y + world.y * zoom,
    )
}

fn screen_to_world(rect: Rect, pan: Vec2, zoom: f32, screen: Pos2) -> Pos2 {
    Pos2::new(
        (screen.x - rect.min.x - pan.x) / zoom,
        (screen.y - rect.min.y - pan.y) / zoom,
    )
}

fn point_segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    (p - proj).length()
}

fn cable_curve(a: Pos2, b: Pos2, zoom: f32) -> [Pos2; 4] {
    let tangent =
        ((b.y - a.y).abs() * 0.35 + (b.x - a.x).abs() * 0.08).clamp(24.0 * zoom, 128.0 * zoom);
    let direction = if b.y >= a.y { 1.0 } else { -1.0 };
    [
        a,
        a + Vec2::new(0.0, tangent * direction),
        b + Vec2::new(0.0, tangent * direction),
        b,
    ]
}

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

fn cubic_polyline(points: [Pos2; 4], steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|step| cubic_point(points, step as f32 / steps.max(1) as f32))
        .collect()
}

pub(in crate::native) fn draw_dashed_polyline(
    painter: &egui::Painter,
    points: &[Pos2],
    stroke: Stroke,
    dash_length: f32,
    gap_length: f32,
) {
    for segment in points.windows(2) {
        let delta = segment[1] - segment[0];
        let length = delta.length();
        if length <= f32::EPSILON {
            continue;
        }
        let direction = delta / length;
        let mut start = 0.0;
        while start < length {
            let end = (start + dash_length.max(1.0)).min(length);
            painter.line_segment(
                [segment[0] + direction * start, segment[0] + direction * end],
                stroke,
            );
            start = end + gap_length.max(0.0);
        }
    }
}

fn point_cubic_distance(point: Pos2, curve: [Pos2; 4]) -> f32 {
    cubic_polyline(curve, 24)
        .windows(2)
        .map(|segment| point_segment_distance(point, segment[0], segment[1]))
        .fold(f32::INFINITY, f32::min)
}

pub(in crate::native) fn node_is_up(node: &LogicalNode, lab: &LabState) -> bool {
    node.backend == NodeBackend::Vm
        && lab
            .vms
            .iter()
            .any(|vm| vm.name == node.ref_name && vm.state == "running")
}

pub(in crate::native) fn cable_is_up(cable: &LogicalCable, lab: &LabState) -> bool {
    let endpoints_up = [&cable.a.node, &cable.b.node].into_iter().all(|node_id| {
        lab.logical
            .nodes
            .iter()
            .find(|node| &node.id == node_id)
            .is_some_and(|node| {
                if node.backend == NodeBackend::Vm {
                    node_is_up(node, lab)
                } else {
                    matches!(node.status.as_str(), "running" | "up")
                }
            })
    });
    let interfaces_up = [&cable.if_a, &cable.if_b]
        .into_iter()
        .flatten()
        .all(|name| {
            lab.interfaces
                .iter()
                .find(|iface| &iface.name == name)
                .is_some_and(|iface| iface.state == "up")
        });
    endpoints_up && interfaces_up
}

fn connect_cable_with_medium(
    client: &crate::native::api::ApiClient,
    lab_id: &str,
    a: &CableEndpoint,
    b: &CableEndpoint,
    medium: Option<CableMedium>,
) -> Result<String, String> {
    client.connect_cable(lab_id, a, b)?;
    let Some(medium) = medium else {
        return Ok(String::new());
    };

    let state = client.lab_state(lab_id)?;
    let cable = state
        .logical
        .cables
        .iter()
        .find(|cable| (cable.a == *a && cable.b == *b) || (cable.a == *b && cable.b == *a));
    let Some(cable) = cable else {
        return Err("No se encontró el cable recién creado para aplicar el medio".into());
    };
    let cable_id = cable.id.clone();
    let mut plan = state.logical.realistic;
    let install = plan.cables.entry(cable_id).or_default();
    install.medium = medium;
    install.custom = None;
    client.set_realistic_plan_with_force(lab_id, &plan, true)?;
    Ok(format!(
        "medio {} aplicado",
        crate::realistic::cable_spec(medium).label
    ))
}

fn world_positions(lab: &LabState) -> HashMap<String, Pos2> {
    lab.logical
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let p = if node.x == 0.0 && node.y == 0.0 {
                fallback_pos(i)
            } else {
                Pos2::new(node.x as f32, node.y as f32)
            };
            (node.id.clone(), p)
        })
        .collect()
}

struct NodeGeom {
    rect: Rect,
    ports: Vec<(String, Pos2)>,
}

fn node_geom(node: &LogicalNode, world: Pos2, rect: Rect, pan: Vec2, zoom: f32) -> NodeGeom {
    let center = world_to_screen(rect, pan, zoom, world);
    let node_rect = Rect::from_center_size(center, Vec2::new(NODE_W * zoom, NODE_H * zoom));
    let ports = node
        .ports
        .iter()
        .enumerate()
        .map(|(i, port)| {
            let offset = port_offset(node.ports.len(), i);
            let port_y = if node.backend == NodeBackend::Vm {
                world.y - HALF_H
            } else {
                world.y + HALF_H
            };
            let pw = Pos2::new(world.x + offset, port_y);
            (port.id.clone(), world_to_screen(rect, pan, zoom, pw))
        })
        .collect();
    NodeGeom {
        rect: node_rect,
        ports,
    }
}

impl NativeApp {
    pub(super) fn view_topology(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Cargando laboratorio…").color(palette().muted));
            });
            return;
        };

        if lab.lab_type == LabType::Realistic {
            self.view_realistic_plan(ui, &lab);
            return;
        }
        let lab_type = lab.lab_type;
        let capabilities = lab_capabilities(lab_type);
        ui.horizontal(|ui| {
            ui.heading(topology_heading(lab_type));
            ui.separator();
            let zoom_out = ui.button("−").on_hover_text("Alejar (Ctrl+-)");
            help::note(ui, &zoom_out, "Alejar (Ctrl+-)");
            if help::clicked(
                ui,
                &zoom_out,
                "Alejar",
                "Alejar (Ctrl+-)",
                "Reduce el zoom del lienzo para ver más parte de la topología.",
            ) {
                self.topo_zoom = (self.topo_zoom * 0.85).max(0.4);
            }
            let zoom_in = ui.button("+").on_hover_text("Acercar (Ctrl++)");
            help::note(ui, &zoom_in, "Acercar (Ctrl++)");
            if help::clicked(
                ui,
                &zoom_in,
                "Acercar",
                "Acercar (Ctrl++)",
                "Aumenta el zoom del lienzo para inspeccionar nodos y cables con más detalle.",
            ) {
                self.topo_zoom = (self.topo_zoom * 1.15).min(2.4);
            }
            let center = ui.button("Centrar").on_hover_text("Centrar vista (Ctrl+0)");
            help::note(ui, &center, "Centrar vista (Ctrl+0)");
            if help::clicked(
                ui,
                &center,
                "Centrar vista",
                "Centrar vista (Ctrl+0)",
                "Restablece el zoom al 100 % y el desplazamiento al origen del lienzo.",
            ) {
                self.topo_zoom = 1.0;
                self.topo_pan = Vec2::ZERO;
            }
            let reset = ui.button("Restablecer disposición");
            help::note(ui, &reset, "Recolocar los nodos en la disposición inicial");
            if help::clicked(
                ui,
                &reset,
                "Restablecer disposición",
                "Recolocar los nodos en la disposición inicial",
                "Mueve todos los nodos a una cuadrícula ordenada y guarda la nueva disposición en el laboratorio.",
            ) {
                let mut positions: HashMap<String, Position> = HashMap::new();
                if let Some(state) = &mut self.lab_state {
                    for (i, node) in state.logical.nodes.iter_mut().enumerate() {
                        let p = fallback_pos(i);
                        node.x = p.x as f64;
                        node.y = p.y as f64;
                        positions.insert(
                            node.id.clone(),
                            Position {
                                x: p.x as f64,
                                y: p.y as f64,
                            },
                        );
                    }
                }
                self.topo_zoom = 1.0;
                self.topo_pan = Vec2::ZERO;
                if let Some(lab_id) = self.current_lab.clone() {
                    self.spawn_action("", move |c| {
                        c.set_layout(&lab_id, "logical", &positions)?;
                        Ok(String::new())
                    });
                }
            }
            ui.label(
                egui::RichText::new(canvas_hint(lab_type))
                    .color(palette().muted)
                    .small(),
            );
            if capabilities.realistic_tools {
                ui.separator();
                ui.label(
                    egui::RichText::new(realistic_tools_notice())
                        .small()
                        .color(palette().warn),
                );
            }
        });
        if let Some(pick) = self.port_pick.clone() {
            let node_name = lab
                .logical
                .nodes
                .iter()
                .find(|n| n.id == pick.node)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| pick.node.clone());
            ui.horizontal(|ui| {
                let pick_hint = if capabilities.commercial_equipment {
                    format!(
                        "Cableando desde {node_name}:{} — elige un puerto destino",
                        pick.port
                    )
                } else {
                    format!(
                        "Conectando desde {node_name}:{} — elige una interfaz destino",
                        pick.port
                    )
                };
                ui.label(egui::RichText::new(pick_hint).color(palette().warn));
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
            "Lienzo de topología: arrastra nodos, usa la rueda para zoom y haz clic en dos puertos para cablear",
        );
        let help_canvas_click = help::is_mode(ui.ctx()) && response.clicked();
        if help_canvas_click {
            help::trigger(
                ui.ctx(),
                "Lienzo de topología",
                "Área interactiva donde se dibujan nodos, puertos y cables del laboratorio",
                "Arrastra un nodo para moverlo, usa la rueda del ratón o los botones de zoom para acercar/alejar, mantén pulsado el botón central para desplazar el lienzo y haz clic en dos puertos para conectarlos. El clic derecho abre el menú contextual del nodo, cable o fondo.",
            );
        }

        // Zoom con rueda manteniendo fijo el punto bajo el cursor.
        if let Some(ptr) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let old_zoom = self.topo_zoom;
                let new_zoom = (old_zoom * (1.0 + scroll * 0.0015)).clamp(0.4, 2.4);
                if (new_zoom - old_zoom).abs() > f32::EPSILON {
                    let world = screen_to_world(rect, self.topo_pan, old_zoom, ptr);
                    self.topo_zoom = new_zoom;
                    self.topo_pan = Vec2::new(
                        ptr.x - rect.min.x - world.x * new_zoom,
                        ptr.y - rect.min.y - world.y * new_zoom,
                    );
                }
            }
        }
        // Arrastrar el lienzo vacío para desplazar.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.topo_pan += response.drag_delta();
        }

        let pan = self.topo_pan;
        let zoom = self.topo_zoom;
        let mut worlds = world_positions(&lab);

        // Geometría previa para hit-testing (aplicando arrastre en curso).
        let mut geoms: HashMap<String, NodeGeom> = HashMap::new();
        for node in &lab.logical.nodes {
            let world = *worlds.get(&node.id).unwrap_or(&Pos2::ZERO);
            geoms.insert(node.id.clone(), node_geom(node, world, rect, pan, zoom));
        }

        // Clic primario sobre el lienzo (el `Response` ya respeta ventanas,
        // menús y capas superiores): puertos, cables o nodos.
        if !help_canvas_click && response.clicked() {
            if let Some(ptr) = response.interact_pointer_pos() {
                let mut hit_port: Option<CableEndpoint> = None;
                for node in &lab.logical.nodes {
                    if let Some(g) = geoms.get(&node.id) {
                        for (port_id, pos) in &g.ports {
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
                                let a = pick.clone();
                                let b = endpoint.clone();
                                let medium = self.pending_cable_medium;
                                self.spawn_action("Conectar cable", move |client| {
                                    connect_cable_with_medium(&client, &lab_id, &a, &b, medium)
                                });
                            }
                        }
                    }
                } else {
                    // Clic en cable o en nodo.
                    let mut hit_cable = None;
                    for cable in &lab.logical.cables {
                        let pa = port_screen(&lab, &geoms, &cable.a);
                        let pb = port_screen(&lab, &geoms, &cable.b);
                        if let (Some(a), Some(b)) = (pa, pb) {
                            if point_cubic_distance(ptr, cable_curve(a, b, zoom)) <= 9.0 {
                                hit_cable = Some(cable.id.clone());
                                break;
                            }
                        }
                    }
                    if let Some(cable_id) = hit_cable {
                        self.selected_cable = Some(cable_id);
                        self.selected_node = None;
                        self.hood_selected = None;
                        self.drag_node = None;
                    } else {
                        let mut hit_node = None;
                        for node in lab.logical.nodes.iter().rev() {
                            if let Some(g) = geoms.get(&node.id) {
                                if g.rect.expand(8.0).contains(ptr) {
                                    hit_node = Some(node);
                                    break;
                                }
                            }
                        }
                        if let Some(node) = hit_node {
                            self.selected_node = Some(node.id.clone());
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

        // Inicio de arrastre de un nodo (solo si el gesto nace sobre el
        // lienzo y no sobre otra capa superior). Con Ctrl se inicia una
        // conexión automática al soltar sobre otro nodo.
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(ptr) = response.interact_pointer_pos() {
                let over_port = geoms
                    .values()
                    .any(|g| g.ports.iter().any(|(_, pos)| (*pos - ptr).length() <= 11.0));
                if !over_port {
                    let mut hit_node = None;
                    for node in lab.logical.nodes.iter().rev() {
                        if let Some(g) = geoms.get(&node.id) {
                            if g.rect.expand(8.0).contains(ptr) {
                                hit_node = Some(node);
                                break;
                            }
                        }
                    }
                    if let Some(node) = hit_node {
                        self.selected_node = Some(node.id.clone());
                        self.selected_cable = None;
                        self.hood_selected = None;
                        let ctrl_held = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
                        if ctrl_held {
                            self.drag_connect = Some(node.id.clone());
                            self.drag_node = None;
                            self.drag_moved = false;
                        } else if let Some(world) = worlds.get(&node.id) {
                            let ptr_world = screen_to_world(rect, pan, zoom, ptr);
                            self.drag_node = Some((node.id.clone(), ptr_world - *world));
                            self.drag_moved = false;
                        }
                    }
                }
            }
        }

        // Clic derecho: fija el objetivo contextual y la selección asociada.
        if response.secondary_clicked() {
            if let Some(ptr) = response.interact_pointer_pos() {
                let mut node_hit = None;
                for node in lab.logical.nodes.iter().rev() {
                    if let Some(g) = geoms.get(&node.id) {
                        if g.rect.expand(8.0).contains(ptr) {
                            node_hit = Some(node.id.clone());
                            break;
                        }
                    }
                }
                if let Some(node_id) = node_hit {
                    self.selected_node = Some(node_id.clone());
                    self.selected_cable = None;
                    self.hood_selected = None;
                    self.topology_context = Some(TopologyContextTarget::Node(node_id));
                } else {
                    let mut cable_hit = None;
                    for cable in &lab.logical.cables {
                        let pa = port_screen(&lab, &geoms, &cable.a);
                        let pb = port_screen(&lab, &geoms, &cable.b);
                        if let (Some(a), Some(b)) = (pa, pb) {
                            if point_cubic_distance(ptr, cable_curve(a, b, zoom)) <= 9.0 {
                                cable_hit = Some(cable.id.clone());
                                break;
                            }
                        }
                    }
                    if let Some(cable_id) = cable_hit {
                        self.selected_cable = Some(cable_id.clone());
                        self.selected_node = None;
                        self.hood_selected = None;
                        self.topology_context = Some(TopologyContextTarget::Cable(cable_id));
                    } else {
                        self.selected_node = None;
                        self.selected_cable = None;
                        self.hood_selected = None;
                        self.topology_context = Some(TopologyContextTarget::Canvas);
                    }
                }
            }
        }

        // Arrastre en curso (el `Response` mantiene la captura aunque el
        // puntero salga del lienzo).
        if let Some((node_id, offset)) = self.drag_node.clone() {
            if let Some(ptr) = response.interact_pointer_pos() {
                let ptr_world = screen_to_world(rect, pan, zoom, ptr);
                let new_world = ptr_world - offset;
                if let Some(old) = worlds.get(&node_id) {
                    if (*old - new_world).length() > 1.5 {
                        self.drag_moved = true;
                    }
                }
                worlds.insert(node_id.clone(), new_world);
                // Mantener el estado sincronizado para no perder la última
                // posición si el puntero se libera fuera del lienzo.
                if self.drag_moved {
                    if let Some(state) = &mut self.lab_state {
                        for node in &mut state.logical.nodes {
                            if node.id == node_id {
                                node.x = new_world.x as f64;
                                node.y = new_world.y as f64;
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
                        geoms
                            .get(&node.id)
                            .is_some_and(|g| g.rect.expand(8.0).contains(ptr))
                            .then(|| node.id.clone())
                    });
                    if let Some(target_id) = target_id {
                        if target_id != source_id {
                            self.auto_connect_nodes(&lab, &source_id, &target_id);
                        }
                    }
                }
            }
            if let Some((node_id, _)) = self.drag_node.take() {
                if self.drag_moved {
                    if let Some(state) = &mut self.lab_state {
                        for node in &mut state.logical.nodes {
                            if node.id == node_id {
                                if let Some(p) = worlds.get(&node.id) {
                                    node.x = p.x as f64;
                                    node.y = p.y as f64;
                                }
                            }
                        }
                    }
                    let positions: HashMap<String, Position> = worlds
                        .iter()
                        .map(|(id, p)| {
                            (
                                id.clone(),
                                Position {
                                    x: p.x as f64,
                                    y: p.y as f64,
                                },
                            )
                        })
                        .collect();
                    if let Some(lab_id) = self.current_lab.clone() {
                        self.spawn_action("", move |c| {
                            c.set_layout(&lab_id, "logical", &positions)?;
                            Ok(String::new())
                        });
                    }
                }
                self.drag_moved = false;
            }
        }

        // Recalcular geometría tras el arrastre/zoom para dibujar.
        for node in &lab.logical.nodes {
            let world = *worlds.get(&node.id).unwrap_or(&Pos2::ZERO);
            geoms.insert(node.id.clone(), node_geom(node, world, rect, pan, zoom));
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette().canvas_deep);
        // Cuadrícula.
        let step = 40.0 * zoom;
        if step > 8.0 {
            let grid_color = palette().grid_line;
            let mut x = rect.min.x + pan.x.rem_euclid(step);
            while x < rect.max.x {
                painter.line_segment(
                    [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)],
                    Stroke::new(1.0, grid_color),
                );
                x += step;
            }
            let mut y = rect.min.y + pan.y.rem_euclid(step);
            while y < rect.max.y {
                painter.line_segment(
                    [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)],
                    Stroke::new(1.0, grid_color),
                );
                y += step;
            }
        }

        // Cables.
        let mut cable_hover = None;
        let pointer = response.hover_pos();
        for cable in &lab.logical.cables {
            let pa = port_screen(&lab, &geoms, &cable.a);
            let pb = port_screen(&lab, &geoms, &cable.b);
            if let (Some(a), Some(b)) = (pa, pb) {
                let selected = self.selected_cable.as_deref() == Some(cable.id.as_str());
                let active = cable_is_up(cable, &lab);
                let curve = cable_curve(a, b, zoom);
                let medium = cable_medium(&lab, cable);
                let over_range = cable_exceeds_medium_range(&lab, cable);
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
                let points = cubic_polyline(curve, 32);
                if selected {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve,
                        false,
                        Color32::TRANSPARENT,
                        Stroke::new(5.0, palette().canvas_deep),
                    ));
                }
                let stroke = Stroke::new(if selected { 3.2 } else { 2.2 }, color);
                if active {
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        curve,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    ));
                } else {
                    draw_dashed_polyline(&painter, &points, stroke, 7.0, 5.0);
                }
                painter.circle_filled(cubic_point(curve, 0.5), 3.5, color);
                if cable_hover.is_none()
                    && pointer.is_some_and(|ptr| point_cubic_distance(ptr, curve) <= 8.0)
                {
                    cable_hover = Some(cable_hover_label(&lab, cable));
                }
            }
        }
        if let Some(label) = cable_hover {
            let _ = response.clone().on_hover_text(label);
        }

        // Nodos.
        for node in &lab.logical.nodes {
            let Some(g) = geoms.get(&node.id) else {
                continue;
            };
            let selected = self.selected_node.as_deref() == Some(node.id.as_str());
            let visual = NodeVisual::from_node(node);
            let accent = visual.resolved_color(node.kind);
            let active = node_is_up(node, &lab);
            let is_vm = node.backend == NodeBackend::Vm;
            let node_error = node.status == "error" || node.error.is_some();
            let corner = egui::CornerRadius::same((10.0 * zoom).clamp(4.0, 14.0) as u8);
            painter.rect_filled(
                g.rect,
                corner,
                if is_vm && !active {
                    palette().topology_node_idle_fill
                } else {
                    palette().topology_node_fill
                },
            );
            painter.rect_stroke(
                g.rect,
                corner,
                Stroke::new(
                    if selected { 2.5 } else { 1.2 },
                    if selected {
                        palette().warn
                    } else if active {
                        palette().running
                    } else if is_vm {
                        palette().muted
                    } else {
                        accent
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let status_color = if node_error {
                palette().err
            } else if active {
                palette().running
            } else if is_vm {
                palette().muted
            } else {
                accent
            };
            let strip = Rect::from_min_max(
                g.rect.min,
                Pos2::new(g.rect.max.x, g.rect.min.y + 4.0 * zoom.max(0.6)),
            );
            painter.rect_filled(strip, corner, status_color);
            painter.text(
                Pos2::new(g.rect.min.x + 18.0 * zoom, g.rect.min.y + 24.0 * zoom),
                egui::Align2::CENTER_CENTER,
                visual.glyph(node.kind),
                FontId::proportional((16.0 * zoom).clamp(11.0, 22.0)),
                accent,
            );
            let text_size = (14.0 * zoom).clamp(9.0, 20.0);
            painter.text(
                Pos2::new(g.rect.center().x, g.rect.min.y + 24.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &node.name,
                FontId::proportional(text_size),
                if is_vm && !active {
                    palette().muted
                } else {
                    palette().topology_node_text
                },
            );
            painter.text(
                Pos2::new(g.rect.center().x, g.rect.min.y + 43.0 * zoom),
                egui::Align2::CENTER_CENTER,
                node_subtitle(lab_type, node.kind, node.backend),
                FontId::proportional((10.5 * zoom).clamp(8.0, 14.0)),
                palette().muted,
            );
            if node.status == "error" || node.error.is_some() {
                painter.circle_filled(
                    Pos2::new(g.rect.max.x - 10.0, g.rect.min.y + 12.0),
                    4.0,
                    palette().err,
                );
            } else if is_vm && !active {
                painter.text(
                    Pos2::new(g.rect.max.x - 7.0, g.rect.min.y + 12.0),
                    egui::Align2::RIGHT_CENTER,
                    "OFF",
                    FontId::proportional((9.0 * zoom).clamp(7.0, 11.0)),
                    palette().muted,
                );
            }
            // Puertos.
            for (i, (port_id, pos)) in g.ports.iter().enumerate() {
                let connected_up = lab.logical.cables.iter().any(|cable| {
                    ((cable.a.node == node.id && cable.a.port == *port_id)
                        || (cable.b.node == node.id && cable.b.port == *port_id))
                        && cable_is_up(cable, &lab)
                });
                let picking = self
                    .port_pick
                    .as_ref()
                    .map(|p| p.node == node.id && p.port == *port_id)
                    .unwrap_or(false);
                let color = if picking {
                    palette().warn
                } else if connected_up {
                    palette().running
                } else {
                    palette().muted
                };
                painter.circle_filled(*pos, 6.0 * zoom.max(0.7), palette().topology_port_fill);
                painter.circle_stroke(*pos, 6.0 * zoom.max(0.7), Stroke::new(2.0, color));
                if picking {
                    painter.circle_stroke(*pos, 10.0, Stroke::new(2.0, palette().warn));
                }
                if zoom >= 1.05 {
                    let label = node
                        .ports
                        .get(i)
                        .map(|p| p.name.as_str())
                        .unwrap_or(port_id.as_str());
                    painter.text(
                        Pos2::new(pos.x, pos.y + 14.0),
                        egui::Align2::CENTER_TOP,
                        label,
                        FontId::proportional(9.0),
                        palette().muted,
                    );
                }
            }
        }

        if lab.logical.nodes.is_empty() {
            let (empty_title, empty_hint) = match lab_type {
                LabType::HighLevel => ("Sin equipos", "Crea un equipo para empezar a cablear."),
                LabType::LowLevel => (
                    "Sin VMs, bridges ni netns",
                    "Añade una VM QEMU, un bridge Linux o un netns.",
                ),
                LabType::Realistic => (
                    "Sin equipos",
                    "Crea equipos para empezar a planificar el cableado.",
                ),
            };
            painter.text(
                rect.center() - Vec2::new(0.0, 12.0),
                egui::Align2::CENTER_CENTER,
                empty_title,
                FontId::proportional(20.0),
                palette().empty_text,
            );
            painter.text(
                rect.center() + Vec2::new(0.0, 16.0),
                egui::Align2::CENTER_CENTER,
                empty_hint,
                FontId::proportional(13.0),
                palette().muted,
            );
        }

        // Vista previa de conexión automática al arrastrar con Ctrl.
        if let Some(source_id) = self.drag_connect.as_deref() {
            if let (Some(src_geom), Some(ptr)) = (
                geoms.get(source_id),
                response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.latest_pos())),
            ) {
                let hovered = lab.logical.nodes.iter().rev().find_map(|node| {
                    geoms
                        .get(&node.id)
                        .is_some_and(|g| g.rect.expand(8.0).contains(ptr))
                        .then(|| (&node.id, geoms.get(&node.id)))
                });
                let (target_center, valid) = match hovered {
                    Some((id, Some(g))) => (Some(g.rect.center()), id != source_id),
                    _ => (None, false),
                };
                painter.rect_stroke(
                    src_geom.rect,
                    egui::CornerRadius::same((10.0 * zoom).clamp(4.0, 14.0) as u8),
                    Stroke::new(2.5, palette().warn),
                    egui::StrokeKind::Inside,
                );
                if let Some((_, Some(g))) = hovered {
                    painter.rect_stroke(
                        g.rect,
                        egui::CornerRadius::same((10.0 * zoom).clamp(4.0, 14.0) as u8),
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
                draw_drag_connect_preview(
                    &painter,
                    src_geom.rect.center(),
                    target_center,
                    ptr,
                    valid,
                );
            }
        }

        // Leyenda.
        let legend_pos = rect.left_bottom() + Vec2::new(12.0, -20.0);
        let legend_text = legend_labels(lab_type);
        let legend = [
            (
                node_icon(NodeKind::Equipment),
                legend_text[0],
                node_color(NodeKind::Equipment),
            ),
            (
                node_icon(NodeKind::Switch),
                legend_text[1],
                node_color(NodeKind::Switch),
            ),
            (
                node_icon(NodeKind::Router),
                legend_text[2],
                node_color(NodeKind::Router),
            ),
            (
                node_icon(NodeKind::Internet),
                legend_text[3],
                node_color(NodeKind::Internet),
            ),
        ];
        let mut x = legend_pos.x;
        for (icon, text, color) in legend {
            painter.text(
                Pos2::new(x, legend_pos.y),
                egui::Align2::LEFT_CENTER,
                format!("{icon} {text}"),
                FontId::proportional(11.0),
                color,
            );
            x += 118.0;
        }
        response.context_menu(|ui| self.topology_context_menu(ui, &lab));
    }

    /// Menú contextual del lienzo lógico según el objetivo del clic derecho.
    fn topology_context_menu(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let target = self
            .topology_context
            .clone()
            .unwrap_or(TopologyContextTarget::Canvas);
        match target {
            TopologyContextTarget::Canvas => {
                let new_label = format!("{}…", new_node_action(lab.lab_type));
                if menu_item(ui, egui_phosphor::regular::PLUS, &new_label, None, true) {
                    self.open_node_form();
                    ui.close();
                }
                if menu_item(
                    ui,
                    egui_phosphor::regular::BRIDGE,
                    "Nuevo bridge…",
                    None,
                    true,
                ) {
                    self.bridge_name.clear();
                    self.show_new_bridge = true;
                    ui.close();
                }
                if menu_item(ui, egui_phosphor::regular::LINK, "Nuevo veth…", None, true) {
                    self.link_name.clear();
                    self.link_peer.clear();
                    self.show_new_link = true;
                    ui.close();
                }
                if menu_item(ui, egui_phosphor::regular::TAG, "Nueva VLAN…", None, true) {
                    self.vlan_parent = lab
                        .interfaces
                        .first()
                        .map(|iface| iface.name.clone())
                        .unwrap_or_default();
                    self.vlan_id = 10;
                    self.show_new_vlan = true;
                    ui.close();
                }
                ui.separator();
                if menu_item(
                    ui,
                    egui_phosphor::regular::CROSSHAIR,
                    "Centrar vista",
                    Some("Ctrl+0"),
                    true,
                ) {
                    self.topo_zoom = 1.0;
                    self.topo_pan = Vec2::ZERO;
                    ui.close();
                }
            }
            TopologyContextTarget::Node(node_id) => {
                let Some(node) = lab
                    .logical
                    .nodes
                    .iter()
                    .find(|node| node.id == node_id)
                    .cloned()
                else {
                    return;
                };
                if menu_item(ui, egui_phosphor::regular::INFO, "Inspeccionar", None, true) {
                    self.selected_node = Some(node.id.clone());
                    self.selected_cable = None;
                    self.hood_selected = None;
                    ui.close();
                }
                if menu_item(
                    ui,
                    egui_phosphor::regular::PALETTE,
                    "Color e icono…",
                    None,
                    true,
                ) {
                    self.open_node_appearance(&node.id);
                    ui.close();
                }
                ui.separator();
                match node.backend {
                    NodeBackend::Vm => {
                        if let Some(vm) =
                            lab.vms.iter().find(|vm| vm.name == node.ref_name).cloned()
                        {
                            self.vm_context_menu(ui, &vm, false);
                        }
                    }
                    NodeBackend::Netns => {
                        if menu_item(
                            ui,
                            egui_phosphor::regular::TERMINAL_WINDOW,
                            "Abrir terminal",
                            None,
                            true,
                        ) {
                            let ctx = ui.ctx().clone();
                            self.open_router_shell(&ctx, &node.ref_name);
                            ui.close();
                        }
                        if menu_item(
                            ui,
                            egui_phosphor::regular::WRENCH,
                            "Configurar router",
                            None,
                            true,
                        ) {
                            self.open_router_form(&node.id);
                            ui.close();
                        }
                    }
                    _ => {}
                }
                ui.separator();
                if danger_menu_item(
                    ui,
                    egui_phosphor::regular::TRASH,
                    if lab.lab_type == LabType::LowLevel {
                        "Eliminar recurso…"
                    } else {
                        "Eliminar nodo…"
                    },
                    Some("Supr"),
                    true,
                ) {
                    if let Some(lab_id) = self.current_lab.clone() {
                        self.confirm_action(ConfirmAction::DeleteNode {
                            lab: lab_id,
                            node: node.id.clone(),
                            name: node.name.clone(),
                        });
                    }
                    ui.close();
                }
            }
            TopologyContextTarget::Cable(cable_id) => {
                if danger_menu_item(
                    ui,
                    egui_phosphor::regular::TRASH,
                    "Desconectar cable…",
                    Some("Supr"),
                    true,
                ) {
                    if let Some(lab_id) = self.current_lab.clone() {
                        self.confirm_action(ConfirmAction::DisconnectCable {
                            lab: lab_id,
                            cable: cable_id,
                        });
                    }
                    ui.close();
                }
            }
        }
    }

    pub(in crate::native) fn topology_inspector(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        if self
            .node_rename
            .as_ref()
            .is_some_and(|form| self.selected_node.as_deref() != Some(form.node_id.as_str()))
        {
            self.node_rename = None;
        }
        ui.heading("Inspector");
        ui.separator();
        if let Some(cable_id) = self.selected_cable.clone() {
            if let Some(cable) = lab.logical.cables.iter().find(|c| c.id == cable_id) {
                let name_of = |id: &str| {
                    lab.logical
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .map(|n| n.name.clone())
                        .unwrap_or_else(|| id.to_string())
                };
                ui.strong(cable_heading(lab.lab_type));
                ui.label(format!(
                    "{} {} {}",
                    egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                    name_of(&cable.a.node),
                    name_of(&cable.b.node)
                ));
                ui.label(format!(
                    "Puertos: {} {} {}",
                    egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                    cable.a.port,
                    cable.b.port
                ));
                ui.horizontal(|ui| {
                    ui.label(format!("Tipo: {}", cable.kind));
                    if lab.lab_type != LabType::Realistic {
                        let medium = match lab.lab_type {
                            LabType::LowLevel => CableMedium::UtpCat5e,
                            _ => CableMedium::UtpCat6,
                        };
                        if help::cable_info_button(ui, medium) {
                            self.cable_info = Some(medium);
                        }
                    }
                });
                if let Some(aux) = &cable.aux_bridge {
                    ui.label(format!("Bridge auxiliar: {aux}"));
                }
                if let Some(iface) = &cable.if_a {
                    ui.label(format!("Interfaz A: {iface}"));
                }
                if let Some(iface) = &cable.if_b {
                    ui.label(format!("Interfaz B: {iface}"));
                }
                if lab.lab_type == LabType::Realistic {
                    let cable_clone = cable.clone();
                    self.realistic_cable_inspector(ui, lab, &cable_clone);
                }
                ui.add_space(6.0);
                let disconnect = ui.button("Desconectar cable");
                help::note(ui, &disconnect, "Desconectar y eliminar este cable");
                if help::clicked(
                    ui,
                    &disconnect,
                    "Desconectar cable",
                    "Desconectar y eliminar este cable",
                    "Pide confirmación antes de eliminar el enlace y liberar sus puertos.",
                ) {
                    if let Some(lab_id) = self.current_lab.clone() {
                        self.confirm_action(ConfirmAction::DisconnectCable {
                            lab: lab_id,
                            cable: cable.id.clone(),
                        });
                    }
                }
                return;
            }
        }
        if let Some(node_id) = self.selected_node.clone() {
            if let Some(node) = lab.logical.nodes.iter().find(|n| n.id == node_id) {
                self.node_inspector_header(ui, node);
                ui.label(node_subtitle(lab.lab_type, node.kind, node.backend));
                if !node.subtype.is_empty() {
                    ui.label(format!("Subtipo: {}", node.subtype));
                }
                ui.label(format!("Referencia: {}", node.ref_name));
                ui.label(format!("Estado: {}", state_label(&node.status)));
                if let Some(err) = &node.error {
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                self.node_inspector_appearance(ui, node);
                ui.separator();
                ui.strong(format!(
                    "{} ({})",
                    ports_label(lab.lab_type),
                    node.ports.len()
                ));
                let cables = lab.logical.cables.clone();
                for port in &node.ports {
                    let connected = cables.iter().find(|c| {
                        (c.a.node == node.id && c.a.port == port.id)
                            || (c.b.node == node.id && c.b.port == port.id)
                    });
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&port.name);
                            let wire = ui.small_button("Cablear");
                            help::note(ui, &wire, "Iniciar el cableado desde este puerto");
                            if help::clicked(
                                ui,
                                &wire,
                                "Cablear",
                                "Iniciar el cableado desde este puerto",
                                "Marca este puerto como origen; a continuación elige otro puerto del lienzo o del inspector para conectar el cable.",
                            ) {
                                self.port_pick = Some(CableEndpoint {
                                    node: node.id.clone(),
                                    port: port.id.clone(),
                                });
                            }
                            if let Some(cable) = connected {
                                let unwire = ui.small_button("Quitar cable");
                                help::note(ui, &unwire, "Desconectar este puerto");
                                if help::clicked(
                                    ui,
                                    &unwire,
                                    "Quitar cable",
                                    "Desconectar este puerto",
                                    "Pide confirmación antes de eliminar el cable conectado a este puerto.",
                                ) {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        self.confirm_action(ConfirmAction::DisconnectCable {
                                            lab: lab_id,
                                            cable: cable.id.clone(),
                                        });
                                    }
                                }
                            }
                            if connected.is_none() && ui.small_button("Quitar puerto").clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    let node_id = node.id.clone();
                                    let pid = port.id.clone();
                                    self.spawn_action("Quitar puerto", move |c| {
                                        c.delete_node_port(&lab_id, &node_id, &pid)?;
                                        Ok(String::new())
                                    });
                                }
                            }
                        });
                        if lab.lab_type == LabType::Realistic {
                            let current = port.connector;
                            egui::ComboBox::from_id_salt(("port-connector", &node.id, &port.id))
                                .selected_text(
                                    current
                                        .map(|c| c.label().to_string())
                                        .unwrap_or_else(|| "Conector sin declarar".into()),
                                )
                                .show_ui(ui, |ui| {
                                    let mut chosen = current;
                                    let mut changed = false;
                                    if ui
                                        .selectable_label(chosen.is_none(), "Sin declarar")
                                        .clicked()
                                    {
                                        chosen = None;
                                        changed = true;
                                    }
                                    for kind in ConnectorKind::ALL {
                                        if ui
                                            .selectable_label(chosen == Some(kind), kind.label())
                                            .clicked()
                                        {
                                            chosen = Some(kind);
                                            changed = true;
                                        }
                                    }
                                    if changed && chosen != current {
                                        if let Some(lab_id) = self.current_lab.clone() {
                                            let node_id = node.id.clone();
                                            let port_id = port.id.clone();
                                            self.spawn_action("Conector del puerto", move |c| {
                                                c.set_port_connector(
                                                    &lab_id, &node_id, &port_id, chosen,
                                                )?;
                                                Ok(format!(
                                                    "Conector de {node_id}:{port_id} actualizado"
                                                ))
                                            });
                                        }
                                    }
                                });
                        }
                        if let Some(ifname) = &port.ifname {
                            ui.label(
                                egui::RichText::new(format!("Interfaz: {ifname}"))
                                    .small()
                                    .color(palette().muted),
                            );
                        }
                        if let Some(ip) = &port.ipv4 {
                            ui.label(format!("IPv4: {ip}"));
                        }
                        if let Some(mac) = &port.mac {
                            ui.label(
                                egui::RichText::new(format!("MAC: {mac}"))
                                    .small()
                                    .color(palette().muted),
                            );
                        }
                        if !port.addresses.is_empty() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Direcciones: {}",
                                    port.addresses.join(", ")
                                ))
                                .small(),
                            );
                        }
                    });
                }
                if ui.button("+ Añadir puerto").clicked() {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let node_id = node.id.clone();
                        self.spawn_action("Añadir puerto", move |c| {
                            c.add_node_port(&lab_id, &node_id)?;
                            Ok(String::new())
                        });
                    }
                }
                ui.separator();
                match node.backend {
                    NodeBackend::Vm => {
                        if let Some(vm) = lab.vms.iter().find(|v| v.name == node.ref_name) {
                            ui.strong(format!("VM · {}", state_label(&vm.state)));
                            ui.horizontal(|ui| {
                                if vm.state == "running" {
                                    if ui.button("Detener").clicked() {
                                        if let Some(lab_id) = self.current_lab.clone() {
                                            let name = vm.name.clone();
                                            self.spawn_action("Detener VM", move |c| {
                                                c.vm_action(&lab_id, &name, "stop")?;
                                                Ok(name)
                                            });
                                        }
                                    }
                                } else if ui.button("Iniciar").clicked() {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        let name = vm.name.clone();
                                        self.spawn_action("Iniciar VM", move |c| {
                                            c.vm_action(&lab_id, &name, "start")?;
                                            Ok(name)
                                        });
                                    }
                                }
                                if ui.button("Consola serial").clicked() {
                                    let ctx = ui.ctx().clone();
                                    self.open_vm_serial_ws(&ctx, &vm.name);
                                }
                                if vm.state == "running"
                                    && vm.vnc
                                    && ui.button("Pantalla VNC").clicked()
                                {
                                    let ctx = ui.ctx().clone();
                                    self.open_vnc(&ctx, &vm.name);
                                }
                                if ui.button("Instantáneas").clicked() {
                                    self.open_snapshots(&vm.name);
                                }
                                if ui.button("Cambiar ISO").clicked() {
                                    self.open_iso_editor(&vm.name, vm.iso.as_deref());
                                }
                                if ui.button("Máquinas").clicked() {
                                    self.view = View::Machines;
                                }
                            });
                        }
                    }
                    NodeBackend::Netns => {
                        if ui.button("Configurar router").clicked() {
                            self.open_router_form(&node.id);
                        }
                        if ui.button("Shell del router").clicked() {
                            let ctx = ui.ctx().clone();
                            let name = node.ref_name.clone();
                            self.open_router_shell(&ctx, &name);
                        }
                    }
                    NodeBackend::Uplink => {
                        if let Some(info) = &lab.logical.uplink {
                            ui.label(format!("Interfaz host: {}", info.host_if));
                            ui.label(format!("IP host: {}", info.host_ip));
                            ui.label(format!("IP lab: {}", info.lab_ip));
                            ui.label(format!("Subred: {}", info.subnet));
                            ui.label(format!("NAT: {}", if info.nat { "sí" } else { "no" }));
                        } else {
                            ui.label(
                                egui::RichText::new("Uplink no autorizado todavía")
                                    .color(palette().muted),
                            );
                        }
                        if ui.button("Autorizar uplink…").clicked() {
                            self.uplink_form.host_if = lab
                                .logical
                                .uplink
                                .as_ref()
                                .map(|u| u.host_if.clone())
                                .unwrap_or_default();
                            self.show_uplink = true;
                        }
                    }
                    NodeBackend::Bridge => {}
                }
                ui.separator();
                let delete_label = if lab.lab_type == LabType::LowLevel {
                    "Eliminar recurso"
                } else {
                    "Eliminar nodo"
                };
                if ui.button(delete_label).clicked() {
                    if let Some(lab_id) = self.current_lab.clone() {
                        self.confirm_action(ConfirmAction::DeleteNode {
                            lab: lab_id,
                            node: node.id.clone(),
                            name: node.name.clone(),
                        });
                    }
                }
                return;
            }
        }
        ui.label(
            egui::RichText::new(
                "Selecciona un nodo o un cable en el lienzo para ver detalles y acciones.",
            )
            .color(palette().muted),
        );
        ui.separator();
        ui.strong(format!("{} del laboratorio", nodes_title(lab.lab_type)));
        for node in &lab.logical.nodes {
            if ui.button(&node.name).clicked() {
                self.selected_node = Some(node.id.clone());
                self.selected_cable = None;
                self.hood_selected = None;
            }
        }
        if !lab.logical.cables.is_empty() {
            ui.separator();
            ui.strong(if lab.lab_type == LabType::LowLevel {
                "Veth y enlaces"
            } else {
                "Cables"
            });
            for cable in &lab.logical.cables {
                let label = format!(
                    "{} {} {} {} {}",
                    egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                    cable.a.node,
                    cable.a.port,
                    cable.b.node,
                    cable.b.port
                );
                if ui.button(label).clicked() {
                    self.selected_cable = Some(cable.id.clone());
                    self.selected_node = None;
                    self.hood_selected = None;
                }
            }
        }
    }

    /// Cabecera con nombre editable in-place: clic para renombrar, Enter o
    /// perder el foco confirma, Escape cancela.
    fn node_inspector_header(&mut self, ui: &mut egui::Ui, node: &LogicalNode) {
        let editing = self
            .node_rename
            .as_ref()
            .is_some_and(|form| form.node_id == node.id);
        if editing {
            let Some(mut form) = self.node_rename.take() else {
                return;
            };
            let mut cancel = false;
            let mut commit = false;
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 8.0).max(120.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut form.value)
                        .desired_width(width)
                        .hint_text("Nombre del nodo"),
                );
                if form.focus_requested {
                    response.request_focus();
                    form.focus_requested = false;
                }
                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if escape {
                    cancel = true;
                } else if enter || response.lost_focus() {
                    commit = true;
                }
            });
            if cancel {
                self.node_rename = None;
            } else if commit {
                let name = form.value.trim().to_string();
                if name.is_empty() {
                    self.toast("El nombre del nodo no puede estar vacío", true);
                    form.focus_requested = true;
                    self.node_rename = Some(form);
                } else {
                    self.apply_node_rename(&form.node_id, &name);
                    self.node_rename = None;
                }
            } else {
                self.node_rename = Some(form);
            }
            return;
        }
        let mut start_editing = false;
        ui.horizontal(|ui| {
            let response = ui
                .add(egui::Button::new(egui::RichText::new(&node.name).heading()).frame(false))
                .on_hover_text("Haz clic para renombrar");
            if response.clicked() {
                start_editing = true;
            }
            if response.hovered() {
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::PENCIL)
                        .small()
                        .color(palette().muted),
                );
            }
        });
        if start_editing {
            self.node_rename = Some(NodeRenameForm {
                node_id: node.id.clone(),
                value: node.name.clone(),
                focus_requested: true,
            });
        }
    }

    /// Selector compacto y directo de color e icono en el Inspector.
    fn node_inspector_appearance(&mut self, ui: &mut egui::Ui, node: &LogicalNode) {
        let visual = NodeVisual::from_node(node);
        let mut next_color = node.color.clone();
        let mut next_icon = node.icon.clone();
        let default_color = default_node_color(node.kind);
        ui.push_id("inspector-node-appearance", |ui| {
            ui.label(
                egui::RichText::new("Color de acento")
                    .small()
                    .color(palette().muted),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_XS;
                for (hex, label) in NODE_COLOR_PRESETS {
                    let swatch = parse_node_color(hex).unwrap_or(palette().muted);
                    let selected = visual.custom_color == Some(swatch);
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, *label)
                    });
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), swatch);
                    let stroke = if selected {
                        Stroke::new(2.0, palette().text)
                    } else if response.hovered() {
                        Stroke::new(1.5, palette().text)
                    } else {
                        Stroke::new(1.0, palette().border)
                    };
                    ui.painter().rect_stroke(
                        rect,
                        egui::CornerRadius::same(RADIUS_SM),
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    if response.on_hover_text(*label).clicked() {
                        next_color = (*hex).to_string();
                    }
                }
                let reset_color = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE)
                                .color(default_color),
                        )
                        .frame(false)
                        .min_size(egui::vec2(22.0, 22.0)),
                    )
                    .on_hover_text(format!(
                        "Usar color predeterminado del tipo ({})",
                        format_node_color(default_color)
                    ));
                if reset_color.clicked() {
                    next_color.clear();
                }
            });
            ui.add_space(SPACE_XS);
            let resolved_glyph = visual.glyph(node.kind);
            let resolved_color = visual.resolved_color(node.kind);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Icono").small().color(palette().muted));
                ui.label(
                    egui::RichText::new(resolved_glyph)
                        .size(16.0)
                        .color(resolved_color),
                );
                ui.label(
                    egui::RichText::new(visual.resolved_icon(node.kind).label())
                        .small()
                        .color(palette().muted),
                );
                if visual.custom_icon.is_some()
                    && ui
                        .small_button(format!(
                            "{} Tipo",
                            egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE
                        ))
                        .on_hover_text("Usar el icono predeterminado del tipo de nodo")
                        .clicked()
                {
                    next_icon.clear();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(SPACE_XS, SPACE_XS);
                for icon in NodeIcon::ALL {
                    let selected = visual.custom_icon == Some(icon);
                    let color = if selected {
                        resolved_color
                    } else {
                        palette().text
                    };
                    let button = egui::Button::new(
                        egui::RichText::new(icon.glyph()).size(16.0).color(color),
                    )
                    .fill(if selected {
                        palette().ribbon_active
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(if selected {
                        Stroke::new(1.5, resolved_color)
                    } else {
                        Stroke::new(1.0, palette().border)
                    })
                    .min_size(egui::vec2(30.0, 28.0));
                    let response = ui
                        .push_id(("inspector-icon", icon.key()), |ui| {
                            ui.add(button).on_hover_text(icon.label())
                        })
                        .inner;
                    if response.clicked() {
                        next_icon = icon.key().to_string();
                    }
                }
            });
        });
        if next_color != node.color || next_icon != node.icon {
            self.apply_node_appearance(&node.id, next_color, next_icon);
        }
    }

    /// Conecta automáticamente dos nodos eligiendo su primer puerto libre
    /// (o `"auto"` en bridges y routers netns con capacidad disponible).
    pub(in crate::native) fn auto_connect_nodes(
        &mut self,
        lab: &LabState,
        source_id: &str,
        target_id: &str,
    ) {
        match auto_connect_endpoints(lab, source_id, target_id) {
            Ok((a, b)) => {
                self.port_pick = None;
                if let Some(lab_id) = self.current_lab.clone() {
                    let medium = self.pending_cable_medium;
                    self.spawn_action("Conectar cable", move |client| {
                        connect_cable_with_medium(&client, &lab_id, &a, &b, medium)
                    });
                }
            }
            Err(err) => {
                self.toast(err, true);
            }
        }
    }

    fn apply_node_rename(&mut self, node_id: &str, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        let node_id = node_id.to_string();
        let Some(node) = self
            .lab_state
            .as_mut()
            .and_then(|state| state.logical.nodes.iter_mut().find(|n| n.id == node_id))
        else {
            return;
        };
        if node.name == name {
            return;
        }
        node.name = name.clone();
        self.spawn_action("", move |c| {
            c.rename_node(&lab_id, &node_id, &name)?;
            Ok(String::new())
        });
    }

    fn apply_node_appearance(&mut self, node_id: &str, color: String, icon: String) {
        let color = color.trim().to_ascii_uppercase();
        let icon = icon.trim().to_ascii_lowercase();
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        let node_id = node_id.to_string();
        let Some(node) = self
            .lab_state
            .as_mut()
            .and_then(|state| state.logical.nodes.iter_mut().find(|n| n.id == node_id))
        else {
            return;
        };
        if node.color == color && node.icon == icon {
            return;
        }
        node.color = color.clone();
        node.icon = icon.clone();
        self.spawn_action("", move |c| {
            c.set_node_appearance(&lab_id, &node_id, &color, &icon)?;
            Ok(String::new())
        });
    }
}

fn port_screen(
    _lab: &LabState,
    geoms: &HashMap<String, NodeGeom>,
    endpoint: &CableEndpoint,
) -> Option<Pos2> {
    let geom = geoms.get(&endpoint.node)?;
    if endpoint.port.is_empty() {
        return Some(Pos2::new(geom.rect.center().x, geom.rect.max.y));
    }
    geom.ports
        .iter()
        .find(|(id, _)| *id == endpoint.port)
        .map(|(_, pos)| *pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curva_de_cable_ancla_en_puertos_y_sale_perpendicular() {
        let a = Pos2::new(20.0, 30.0);
        let b = Pos2::new(120.0, 90.0);
        let curve = cable_curve(a, b, 1.0);
        assert_eq!(curve[0], a);
        assert_eq!(curve[3], b);
        assert_eq!(curve[1].x, a.x);
        assert_eq!(curve[2].x, b.x);
        assert!(curve[1].y > a.y);
        assert!(curve[2].y > b.y);
    }

    #[test]
    fn geometria_de_puertos_coincide_con_el_borde_inferior_del_nodo() {
        let node = LogicalNode {
            id: "n1".into(),
            name: "Nodo".into(),
            kind: NodeKind::default(),
            backend: NodeBackend::Netns,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: String::new(),
            x: 0.0,
            y: 0.0,
            ports: vec![
                LogicalPort {
                    id: "p1".into(),
                    ..Default::default()
                },
                LogicalPort {
                    id: "p2".into(),
                    ..Default::default()
                },
            ],
            router: None,
            status: String::new(),
            error: None,
        };
        let geom = node_geom(
            &node,
            Pos2::new(200.0, 120.0),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
            Vec2::ZERO,
            1.0,
        );

        assert_eq!(geom.ports.len(), 2);
        assert!(geom
            .ports
            .iter()
            .all(|(_, position)| position.y == geom.rect.max.y));
    }

    #[test]
    fn el_puerto_de_equipo_vm_usa_el_borde_superior() {
        let mut node = LogicalNode {
            id: "vm1".into(),
            name: "Equipo".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: String::new(),
            x: 200.0,
            y: 120.0,
            ports: vec![LogicalPort {
                id: "eth0".into(),
                ..Default::default()
            }],
            router: None,
            status: String::new(),
            error: None,
        };
        node.x = 200.0;
        node.y = 120.0;
        let geom = node_geom(
            &node,
            Pos2::new(200.0, 120.0),
            Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
            Vec2::ZERO,
            1.0,
        );
        assert!(geom
            .ports
            .iter()
            .all(|(_, position)| position.y == geom.rect.min.y));
    }

    #[test]
    fn hit_testing_usa_la_curva_y_el_tipo_no_se_confunde_con_estado() {
        let curve = cable_curve(Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0), 1.0);
        let middle = cubic_point(curve, 0.5);
        assert!(point_cubic_distance(middle, curve) < 1.0);
        for kind in [
            NodeKind::Equipment,
            NodeKind::Router,
            NodeKind::Switch,
            NodeKind::Internet,
        ] {
            assert_ne!(node_color(kind), palette().running);
        }
    }

    #[test]
    fn resolve_auto_port_elige_puerto_libre_o_auto() {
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
        let cable_vm = LogicalCable {
            id: "c1".into(),
            a: CableEndpoint {
                node: "vm1".into(),
                port: "eth0".into(),
            },
            b: CableEndpoint {
                node: "sw1".into(),
                port: "p1".into(),
            },
            ..Default::default()
        };
        assert_eq!(
            resolve_auto_port(&vm, std::slice::from_ref(&cable_vm)).unwrap(),
            "eth1"
        );
        assert_eq!(
            resolve_auto_port(&sw, std::slice::from_ref(&cable_vm)).unwrap(),
            "auto"
        );
        let cable_vm2 = LogicalCable {
            id: "c2".into(),
            a: CableEndpoint {
                node: "vm1".into(),
                port: "eth1".into(),
            },
            b: CableEndpoint {
                node: "sw1".into(),
                port: "p2".into(),
            },
            ..Default::default()
        };
        assert!(resolve_auto_port(&vm, &[cable_vm, cable_vm2]).is_err());
    }

    #[test]
    fn auto_connect_endpoints_rechaza_mismo_nodo_y_uplink_ocupado() {
        let mut lab = LabState {
            lab_id: "lab1".into(),
            lab_type: LabType::Realistic,
            interfaces: Vec::new(),
            bridges: Vec::new(),
            vms: Vec::new(),
            logical: LogicalConfig::default(),
            events: Vec::new(),
            generated_at: 0,
        };
        lab.logical.nodes.push(LogicalNode {
            id: "n1".into(),
            name: "PC1".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: "pc1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "eth0".into(),
                ..Default::default()
            }],
            router: None,
            status: String::new(),
            error: None,
        });
        lab.logical.nodes.push(LogicalNode {
            id: "net".into(),
            name: "Internet".into(),
            kind: NodeKind::Internet,
            backend: NodeBackend::Uplink,
            subtype: String::new(),
            color: String::new(),
            icon: String::new(),
            ref_name: "net".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "wan".into(),
                ..Default::default()
            }],
            router: None,
            status: String::new(),
            error: None,
        });
        assert!(auto_connect_endpoints(&lab, "n1", "n1").is_err());
        let (a, b) = auto_connect_endpoints(&lab, "n1", "net").unwrap();
        assert_eq!(a.port, "eth0");
        assert_eq!(b.port, "wan");
        lab.logical.cables.push(LogicalCable {
            id: "c1".into(),
            a,
            b,
            ..Default::default()
        });
        assert!(auto_connect_endpoints(&lab, "n1", "net").is_err());
    }
}

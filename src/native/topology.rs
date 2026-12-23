//! Vista de topología lógica interactiva del frontend nativo.
//!
//! Dibuja nodos, puertos y cables sobre un lienzo egui con zoom/arrastre.
//! Arrastrar un nodo actualiza su posición y la guarda con `POST /layout`;
//! hacer clic en dos puertos los conecta con `POST /cables`; el inspector
//! lateral muestra detalles, permite añadir/quitar puertos, abrir el shell o
//! configuración de routers netns y eliminar nodos/cables con confirmación.
//!
//! Para alguien que empieza con Rust y egui, conviene distinguir tres capas:
//!
//! - **Mundo lógico**: posiciones de los nodos en coordenadas fijas (las que se
//!   persisten en el laboratorio). No dependen de la ventana ni del zoom.
//! - **Pantalla**: píxeles dentro del rectángulo del lienzo. Se obtienen
//!   aplicando `topo_pan` (desplazamiento) y `topo_zoom` (escala) al mundo.
//! - **Dibujo inmediato**: cada fotograma egui reconstruye las geometrías,
//!   atiende los eventos del puntero y vuelve a pintar todo; no hay widgets
//!   persistentes por nodo, solo cálculos y llamadas a `painter`.
//!
//! El estado del arrastre y de la selección vive en `NativeApp` (campos
//! `selected_node`, `selected_cable`, `port_pick`, `drag_node`, `drag_pos`,
//! `drag_moved`, `topo_pan` y `topo_zoom`), de modo que sobrevive entre
//! fotogramas. Las acciones que hablan con el backend se lanzan con
//! `spawn_action` en un hilo aparte para no bloquear el repintado.

use crate::native::api::enc;
use crate::native::app::*;
use crate::protocol::*;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;

/// Ancho fijo de un nodo en coordenadas de mundo (se multiplica por el zoom al dibujar).
const NODE_W: f32 = 156.0;
/// Alto fijo de un nodo en coordenadas de mundo.
const NODE_H: f32 = 68.0;
/// Mitad del alto: se usa para colocar los puertos en el borde inferior del nodo.
const HALF_H: f32 = NODE_H / 2.0;

/// Color de acento según el tipo de nodo lógico (equipo, router, switch o Internet).
fn node_color(kind: NodeKind) -> Color32 {
    match kind {
        NodeKind::Equipment => theme::NODE_EQUIPMENT,
        NodeKind::Router => theme::NODE_ROUTER,
        NodeKind::Switch => theme::NODE_SWITCH,
        NodeKind::Internet => theme::NODE_INTERNET,
    }
}

/// Posición de mundo por defecto cuando un nodo aún no tiene coordenadas
/// guardadas (`x == 0` e `y == 0`): rejilla de tres columnas.
fn fallback_pos(index: usize) -> Pos2 {
    let col = index % 3;
    let row = index / 3;
    Pos2::new(190.0 + col as f32 * 260.0, 130.0 + row as f32 * 190.0)
}

/// Desplazamiento horizontal (respecto al centro del nodo) del puerto `index`
/// de `port_count` puertos, repartidos en una fila y con separación limitada.
fn port_offset(port_count: usize, index: usize) -> f32 {
    let n = port_count.max(1);
    if n <= 1 {
        return 0.0;
    }
    let span = ((n - 1) as f32 * 18.0).min(124.0);
    -span / 2.0 + span * (index.min(n - 1) as f32) / ((n - 1) as f32)
}

/// Convierte una posición de mundo a coordenadas de pantalla relativas a `rect`.
/// `pan` está en píxeles y `zoom` escala solo las coordenadas de mundo.
fn world_to_screen(rect: Rect, pan: Vec2, zoom: f32, world: Pos2) -> Pos2 {
    Pos2::new(
        rect.min.x + pan.x + world.x * zoom,
        rect.min.y + pan.y + world.y * zoom,
    )
}

/// Operación inversa de [`world_to_screen`]: pasa un punto de pantalla a mundo.
/// Se usa para hit-testing y para arrastrar nodos conservando el desfase inicial.
fn screen_to_world(rect: Rect, pan: Vec2, zoom: f32, screen: Pos2) -> Pos2 {
    Pos2::new(
        (screen.x - rect.min.x - pan.x) / zoom,
        (screen.y - rect.min.y - pan.y) / zoom,
    )
}

/// Distancia mínima del punto `p` al segmento `a`-`b`; sirve para detectar
/// clics sobre un cable con un margen visual.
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

/// Posición de mundo del nodo arrastrado: sigue al puntero aunque salga del
/// lienzo (arrastre libre) y conserva la última posición válida si el puntero
/// desaparece de la ventana.
fn dragged_world(
    rect: Rect,
    pan: Vec2,
    zoom: f32,
    pointer: Option<Pos2>,
    offset: Vec2,
    last: Option<Pos2>,
) -> Option<Pos2> {
    match pointer {
        Some(ptr) => Some(screen_to_world(rect, pan, zoom, ptr) - offset),
        None => last,
    }
}

/// Fija la posición final del nodo arrastrado en las posiciones de mundo y en
/// el estado local, y devuelve el mapa completo que se guarda en el servidor.
fn commit_node_drag(
    worlds: &mut HashMap<String, Pos2>,
    lab_state: &mut Option<LabState>,
    node_id: &str,
    pos: Pos2,
) -> HashMap<String, Position> {
    worlds.insert(node_id.to_string(), pos);
    if let Some(state) = lab_state {
        if let Some(node) = state.logical.nodes.iter_mut().find(|n| n.id == node_id) {
            node.x = pos.x as f64;
            node.y = pos.y as f64;
        }
    }
    worlds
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
        .collect()
}

/// Posiciones de mundo de todos los nodos del laboratorio, indexadas por id.
/// Los nodos sin coordenadas guardadas reciben una posición en rejilla.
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

/// Geometría calculada de un nodo para un fotograma: su rectángulo en pantalla
/// y la posición en pantalla de cada uno de sus puertos (id, posición).
///
/// Se recalcula cada vez que cambia el zoom, el desplazamiento o la posición de
/// un nodo; no se guarda en el laboratorio.
struct NodeGeom {
    rect: Rect,
    ports: Vec<(String, Pos2)>,
}

/// Calcula el rectángulo de pantalla del nodo y la posición de sus puertos a
/// partir de su posición de mundo, aplicando `pan` y `zoom`.
fn node_geom(node: &LogicalNode, world: Pos2, rect: Rect, pan: Vec2, zoom: f32) -> NodeGeom {
    let center = world_to_screen(rect, pan, zoom, world);
    let node_rect = Rect::from_center_size(center, Vec2::new(NODE_W * zoom, NODE_H * zoom));
    let ports = node
        .ports
        .iter()
        .enumerate()
        .map(|(i, port)| {
            let offset = port_offset(node.ports.len(), i);
            let pw = Pos2::new(world.x + offset, world.y + HALF_H);
            (port.id.clone(), world_to_screen(rect, pan, zoom, pw))
        })
        .collect();
    NodeGeom {
        rect: node_rect,
        ports,
    }
}

impl NativeApp {
    /// Dibuja la vista completa de topología: barra de herramientas, lienzo
    /// interactivo y panel inspector lateral.
    ///
    /// Se ejecuta una vez por fotograma. Primero se atienden los eventos de
    /// puntero/rueda sobre el lienzo (que pueden modificar el estado de
    /// arrastre o lanzar acciones contra la API) y después se pinta el
    /// resultado. `lab` es un clon del estado del laboratorio para poder leerlo
    /// mientras `self` se modifica (por ejemplo, al seleccionar o arrastrar).
    pub(super) fn view_topology(&mut self, ui: &mut egui::Ui) {
        // `let Some(...) = ... else` es un `Option`: si no hay laboratorio
        // cargado, se sale sin dibujar nada.
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        // El inspector se muestra primero a la derecha; egui reserva ese panel
        // y el lienzo ocupa el espacio restante.
        egui::Panel::right("topology-inspector")
            .resizable(true)
            .default_size(330.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER_SOFT))
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("topology-inspector-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.topology_inspector(ui, &lab);
                    });
            });

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Topología lógica")
                    .size(20.0)
                    .strong()
                    .color(theme::TEXT),
            );
            ui.separator();
            if theme::primary_button(ui, "+ Nuevo nodo", true).clicked() {
                self.open_node_form();
            }
            if theme::secondary_button(ui, "−", true)
                .on_hover_text("Alejar")
                .clicked()
            {
                self.topo_zoom = (self.topo_zoom * 0.85).max(0.4);
            }
            if theme::secondary_button(ui, "+", true)
                .on_hover_text("Acercar")
                .clicked()
            {
                self.topo_zoom = (self.topo_zoom * 1.15).min(2.4);
            }
            if theme::secondary_button(ui, "⌖", true)
                .on_hover_text("Centrar (zoom 100 %)")
                .clicked()
            {
                self.topo_zoom = 1.0;
                self.topo_pan = Vec2::ZERO;
            }
            if theme::secondary_button(ui, "⟲", true)
                .on_hover_text("Restablecer disposición en rejilla")
                .clicked()
            {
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
                egui::RichText::new(
                    "Arrastra nodos · clic en dos puertos para cablear · rueda para zoom",
                )
                .color(theme::FAINT)
                .small(),
            );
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
                ui.label(
                    egui::RichText::new(format!(
                        "Cableando desde {node_name}:{} — elige un puerto destino",
                        pick.port
                    ))
                    .strong()
                    .color(theme::WARN_COLOR),
                );
                if ui.small_button("Cancelar").clicked() {
                    self.port_pick = None;
                }
            });
        }
        ui.separator();

        // `allocate_exact_size` reserva el área del lienzo y devuelve su rect
        // (coordenadas de pantalla) junto con la respuesta de interacción.
        let size = egui::vec2(
            ui.available_width().max(200.0),
            ui.available_height().max(200.0),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        #[cfg(test)]
        {
            // Expuesto solo a pruebas para conocer el rect del lienzo.
            self.last_canvas_rect = Some(rect);
        }
        // Si el panel está oculto o fuera de pantalla, no hace falta procesar
        // eventos ni pintar; ahorra trabajo en fotogramas no visibles.
        if !ui.is_rect_visible(rect) {
            return;
        }

        // Zoom con rueda manteniendo fijo el punto bajo el cursor.
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                    let old_zoom = self.topo_zoom;
                    let new_zoom = (old_zoom * (1.0 + scroll * 0.0015)).clamp(0.4, 2.4);
                    if (new_zoom - old_zoom).abs() > f32::EPSILON {
                        // Guardar el punto de mundo bajo el cursor antes de
                        // cambiar el zoom y recolocar el pan para que siga
                        // cayendo en el mismo píxel (zoom "anclado al cursor").
                        let world = screen_to_world(rect, self.topo_pan, old_zoom, ptr);
                        self.topo_zoom = new_zoom;
                        self.topo_pan = Vec2::new(
                            ptr.x - rect.min.x - world.x * new_zoom,
                            ptr.y - rect.min.y - world.y * new_zoom,
                        );
                    }
                }
            }
        }
        // Arrastrar el lienzo vacío para desplazar.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.topo_pan += response.drag_delta();
        }

        // Copias locales del estado de cámara y del puntero para este fotograma.
        let pan = self.topo_pan;
        let zoom = self.topo_zoom;
        let mut worlds = world_positions(&lab);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let primary_released = ui.input(|i| i.pointer.primary_released());

        // Geometría previa para hit-testing (aplicando arrastre en curso).
        // Se guarda por id de nodo para consultarla desde la selección y el
        // dibujo sin recalcular cada vez.
        let mut geoms: HashMap<String, NodeGeom> = HashMap::new();
        for node in &lab.logical.nodes {
            let world = *worlds.get(&node.id).unwrap_or(&Pos2::ZERO);
            geoms.insert(node.id.clone(), node_geom(node, world, rect, pan, zoom));
        }

        // --- Inicio de interacción: clic primario recién pulsado ---
        if primary_pressed {
            if let Some(ptr) = pointer {
                if rect.contains(ptr) {
                    // 1) ¿Se ha pulsado cerca de un puerto? (radio de 11 px)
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
                        // Máquina de estados del cableado: sin selección se
                        // elige el origen; el mismo puerto cancela; otro nodo
                        // distinto crea el cable; el mismo nodo avisa.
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
                                    // Clonar `a` y `b` porque el cierre `move`
                                    // se queda con ellos y se envía al hilo.
                                    let a = pick.clone();
                                    let b = endpoint.clone();
                                    self.spawn_action("Conectar cable", move |c| {
                                        c.connect_cable(&lab_id, &a, &b)?;
                                        Ok(String::new())
                                    });
                                }
                            }
                        }
                    } else {
                        // 2) Clic en cable o en nodo.
                        let mut hit_cable = None;
                        for cable in &lab.logical.cables {
                            let pa = port_screen(&lab, &geoms, &cable.a);
                            let pb = port_screen(&lab, &geoms, &cable.b);
                            // Solo se comprueba el cable si ambos extremos
                            // tienen representación en pantalla.
                            if let (Some(a), Some(b)) = (pa, pb) {
                                if point_segment_distance(ptr, a, b) <= 9.0 {
                                    hit_cable = Some(cable.id.clone());
                                    break;
                                }
                            }
                        }
                        if let Some(cable_id) = hit_cable {
                            self.selected_cable = Some(cable_id);
                            self.selected_node = None;
                            self.drag_node = None;
                        } else {
                            // Los nodos se recorren en orden inverso para que
                            // el último dibujado (el de encima) gane el clic.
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
                                if let Some(world) = worlds.get(&node.id) {
                                    // Guardar el desplazamiento entre el
                                    // puntero y el centro del nodo para que
                                    // el nodo no "salte" al empezar a arrastrar.
                                    let ptr_world = screen_to_world(rect, pan, zoom, ptr);
                                    self.drag_node = Some((node.id.clone(), ptr_world - *world));
                                    self.drag_pos = Some(*world);
                                    self.drag_moved = false;
                                }
                            } else {
                                // Clic en vacío: limpiar selección.
                                self.selected_node = None;
                                self.selected_cable = None;
                            }
                        }
                    }
                }
            }
        }

        // En el fotograma de liberación `primary_down` ya es falso; aplicar
        // también ahí el último delta del puntero evita perder el movimiento
        // final. La posición válida se conserva en `drag_pos` si el puntero
        // salió del lienzo.
        if primary_down || primary_released {
            if let Some((node_id, offset)) = self.drag_node.clone() {
                if let Some(new_world) =
                    dragged_world(rect, pan, zoom, pointer, offset, self.drag_pos)
                {
                    // Umbral de 1,5 px de mundo para distinguir un arrastre
                    // real de un simple clic con micro-movimiento.
                    if let Some(old) = worlds.get(&node_id) {
                        if (*old - new_world).length() > 1.5 {
                            self.drag_moved = true;
                        }
                    }
                    worlds.insert(node_id, new_world);
                    self.drag_pos = Some(new_world);
                }
            }
        }

        // Al soltar, si hubo arrastre real se confirma la posición localmente y
        // se envía el mapa completo de posiciones al servidor.
        if primary_released {
            if let Some((node_id, _)) = self.drag_node.take() {
                let final_pos = self.drag_pos.take();
                if self.drag_moved {
                    if let Some(p) = final_pos {
                        let positions =
                            commit_node_drag(&mut worlds, &mut self.lab_state, &node_id, p);
                        if let Some(lab_id) = self.current_lab.clone() {
                            self.spawn_action("", move |c| {
                                c.set_layout(&lab_id, "logical", &positions)?;
                                Ok(String::new())
                            });
                        }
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

        // `painter_at` limita el dibujo al rectángulo del lienzo para que nada
        // se salga por encima de los paneles vecinos.
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::CANVAS_BG);
        // Cuadrícula.
        // `rem_euclid` hace que las líneas se desplacen con el pan y se repitan
        // cada `step` píxeles; si el zoom es muy pequeño se omite por densidad.
        let step = 40.0 * zoom;
        if step > 8.0 {
            let grid_color = Color32::from_rgba_unmultiplied(148, 163, 184, 28);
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

        // Cables: se dibujan antes que los nodos para quedar por debajo.
        for cable in &lab.logical.cables {
            let pa = port_screen(&lab, &geoms, &cable.a);
            let pb = port_screen(&lab, &geoms, &cable.b);
            if let (Some(a), Some(b)) = (pa, pb) {
                let selected = self.selected_cable.as_deref() == Some(cable.id.as_str());
                let color = if selected {
                    theme::WARN_COLOR
                } else {
                    theme::accent_color()
                };
                painter.line_segment([a, b], Stroke::new(if selected { 3.0 } else { 2.0 }, color));
                let mid = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                painter.circle_filled(mid, 3.5, color);
            }
        }

        // Nodos.
        for node in &lab.logical.nodes {
            let Some(g) = geoms.get(&node.id) else {
                continue;
            };
            let selected = self.selected_node.as_deref() == Some(node.id.as_str());
            let accent = node_color(node.kind);
            let corner = egui::CornerRadius::same((10.0 * zoom).clamp(4.0, 14.0) as u8);
            painter.rect_filled(g.rect, corner, theme::SURFACE);
            painter.rect_stroke(
                g.rect,
                corner,
                Stroke::new(
                    if selected { 2.5 } else { 1.2 },
                    if selected { theme::WARN_COLOR } else { accent },
                ),
                egui::StrokeKind::Inside,
            );
            // Franja de color superior.
            let strip = Rect::from_min_max(
                g.rect.min,
                Pos2::new(g.rect.max.x, g.rect.min.y + 4.0 * zoom.max(0.6)),
            );
            painter.rect_filled(strip, corner, accent);
            let text_size = (14.0 * zoom).clamp(9.0, 20.0);
            painter.text(
                Pos2::new(g.rect.center().x, g.rect.min.y + 24.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &node.name,
                FontId::proportional(text_size),
                theme::TEXT,
            );
            painter.text(
                Pos2::new(g.rect.center().x, g.rect.min.y + 43.0 * zoom),
                egui::Align2::CENTER_CENTER,
                format!(
                    "{} · {}",
                    kind_label(node.kind),
                    backend_label(node.backend)
                ),
                FontId::proportional((10.5 * zoom).clamp(8.0, 14.0)),
                theme::MUTED,
            );
            // Punto rojo en la esquina si el nodo está en error.
            if node.status == "error" || node.error.is_some() {
                painter.circle_filled(
                    Pos2::new(g.rect.max.x - 10.0, g.rect.min.y + 12.0),
                    4.0,
                    ERR_COLOR,
                );
            }
            // Puertos: círculo vacío si no tienen cable, verde si conectados y
            // naranja si están siendo elegidos para cablear.
            for (i, (port_id, pos)) in g.ports.iter().enumerate() {
                let cable = lab.logical.cables.iter().find(|c| {
                    (c.a.node == node.id && c.a.port == *port_id)
                        || (c.b.node == node.id && c.b.port == *port_id)
                });
                let picking = self
                    .port_pick
                    .as_ref()
                    .map(|p| p.node == node.id && p.port == *port_id)
                    .unwrap_or(false);
                let color = if picking {
                    theme::WARN_COLOR
                } else if cable.is_some() {
                    theme::OK_COLOR
                } else {
                    theme::FAINT
                };
                painter.circle_filled(*pos, 6.0 * zoom.max(0.7), theme::PANEL);
                painter.circle_stroke(*pos, 6.0 * zoom.max(0.7), Stroke::new(2.0, color));
                if picking {
                    // Aro extra para destacar el puerto de origen del cableado.
                    painter.circle_stroke(*pos, 10.0, Stroke::new(2.0, theme::WARN_COLOR));
                }
                // Las etiquetas de puerto solo se muestran con zoom suficiente
                // para no saturar el lienzo.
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
                        theme::MUTED,
                    );
                }
            }
        }

        if lab.logical.nodes.is_empty() {
            painter.text(
                rect.center() - Vec2::new(0.0, 12.0),
                egui::Align2::CENTER_CENTER,
                "Sin nodos lógicos",
                FontId::proportional(20.0),
                theme::TEXT,
            );
            painter.text(
                rect.center() + Vec2::new(0.0, 16.0),
                egui::Align2::CENTER_CENTER,
                "Crea un nodo para empezar a cablear.",
                FontId::proportional(13.0),
                theme::MUTED,
            );
        }

        // Leyenda.
        let legend_pos = rect.left_bottom() + Vec2::new(12.0, -20.0);
        let legend = [
            ("• Equipo", node_color(NodeKind::Equipment)),
            ("• Switch/Bridge", node_color(NodeKind::Switch)),
            ("• Router", node_color(NodeKind::Router)),
            ("• Internet", node_color(NodeKind::Internet)),
        ];
        let mut x = legend_pos.x;
        for (text, color) in legend {
            painter.text(
                Pos2::new(x, legend_pos.y),
                egui::Align2::LEFT_CENTER,
                text,
                FontId::proportional(11.0),
                color,
            );
            x += 118.0;
        }
        // Guardar contexto para shells abiertos desde el inspector.
        if let Some(sel) = self.selected_node.clone() {
            let referenced = lab.logical.nodes.iter().find(|n| n.id == sel);
            if let Some(node) = referenced {
                let _ = node;
            }
        }
    }

    /// Panel lateral de detalles: muestra primero el cable seleccionado (si
    /// hay), luego el nodo seleccionado (puertos y acciones según su backend)
    /// y, si no hay selección, las listas de nodos y cables del laboratorio.
    fn topology_inspector(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        ui.label(
            egui::RichText::new("Inspector")
                .size(15.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.add_space(2.0);
        ui.separator();
        if let Some(cable_id) = self.selected_cable.clone() {
            if let Some(cable) = lab.logical.cables.iter().find(|c| c.id == cable_id) {
                // Resuelve el nombre visible de un nodo a partir de su id; si
                // no existe, muestra el id tal cual.
                let name_of = |id: &str| {
                    lab.logical
                        .nodes
                        .iter()
                        .find(|n| n.id == id)
                        .map(|n| n.name.clone())
                        .unwrap_or_else(|| id.to_string())
                };
                theme::badge(ui, "Cable lógico", theme::INFO_COLOR);
                ui.add_space(4.0);
                theme::card(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} ↔ {}",
                            name_of(&cable.a.node),
                            name_of(&cable.b.node)
                        ))
                        .strong()
                        .color(theme::TEXT),
                    );
                    theme::kv_row(
                        ui,
                        "Puertos",
                        &format!("{} ↔ {}", cable.a.port, cable.b.port),
                    );
                    theme::kv_row(ui, "Tipo", &cable.kind);
                    if let Some(aux) = &cable.aux_bridge {
                        theme::kv_row(ui, "Bridge auxiliar", aux);
                    }
                    if let Some(iface) = &cable.if_a {
                        theme::kv_row(ui, "Interfaz A", iface);
                    }
                    if let Some(iface) = &cable.if_b {
                        theme::kv_row(ui, "Interfaz B", iface);
                    }
                });
                ui.add_space(6.0);
                if theme::danger_button(ui, "Desconectar cable", true).clicked() {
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
                ui.label(
                    egui::RichText::new(&node.name)
                        .size(17.0)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.horizontal_wrapped(|ui| {
                    theme::badge(ui, kind_label(node.kind), node_color(node.kind));
                    theme::badge(ui, backend_label(node.backend), theme::MUTED);
                    theme::state_badge(ui, &node.status);
                });
                ui.add_space(4.0);
                theme::card(ui, |ui| {
                    if !node.subtype.is_empty() {
                        theme::kv_row(ui, "Subtipo", &node.subtype);
                    }
                    theme::kv_row(ui, "Referencia", &node.ref_name);
                });
                if let Some(err) = &node.error {
                    ui.add_space(4.0);
                    theme::error_banner(ui, err);
                }
                ui.add_space(6.0);
                theme::section_title(ui, &format!("Puertos ({})", node.ports.len()));
                ui.add_space(2.0);
                // Clonar la lista de cables permite consultarla dentro de los
                // cierres de egui sin conflictos de préstamo con `self`.
                let cables = lab.logical.cables.clone();
                for port in &node.ports {
                    let connected = cables.iter().find(|c| {
                        (c.a.node == node.id && c.a.port == port.id)
                            || (c.b.node == node.id && c.b.port == port.id)
                    });
                    theme::card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(&port.name).strong().color(theme::TEXT));
                            if connected.is_some() {
                                theme::badge(ui, "conectado", theme::OK_COLOR);
                            } else {
                                theme::badge(ui, "libre", theme::MUTED);
                            }
                            if theme::secondary_button(ui, "Cablear", true).clicked() {
                                self.port_pick = Some(CableEndpoint {
                                    node: node.id.clone(),
                                    port: port.id.clone(),
                                });
                            }
                            if let Some(cable) = connected {
                                if theme::secondary_button(ui, "Quitar cable", true).clicked() {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        self.confirm_action(ConfirmAction::DisconnectCable {
                                            lab: lab_id,
                                            cable: cable.id.clone(),
                                        });
                                    }
                                }
                            }
                            if connected.is_none()
                                && theme::secondary_button(ui, "Quitar puerto", true).clicked()
                            {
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
                        if let Some(ifname) = &port.ifname {
                            ui.label(
                                egui::RichText::new(format!("Interfaz: {ifname}"))
                                    .small()
                                    .color(theme::MUTED),
                            );
                        }
                        if let Some(ip) = &port.ipv4 {
                            ui.label(egui::RichText::new(format!("IPv4: {ip}")).color(theme::TEXT));
                        }
                        if let Some(mac) = &port.mac {
                            ui.label(
                                egui::RichText::new(format!("MAC: {mac}"))
                                    .small()
                                    .color(theme::MUTED),
                            );
                        }
                        if !port.addresses.is_empty() {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Direcciones: {}",
                                    port.addresses.join(", ")
                                ))
                                .small()
                                .color(theme::MUTED),
                            );
                        }
                    });
                }
                ui.add_space(4.0);
                if theme::secondary_button(ui, "+ Añadir puerto", true).clicked() {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let node_id = node.id.clone();
                        self.spawn_action("Añadir puerto", move |c| {
                            c.add_node_port(&lab_id, &node_id)?;
                            Ok(String::new())
                        });
                    }
                }
                ui.add_space(6.0);
                ui.separator();
                // Acciones disponibles según el tipo de backend del nodo.
                match node.backend {
                    NodeBackend::Vm => {
                        if let Some(vm) = lab.vms.iter().find(|v| v.name == node.ref_name) {
                            ui.horizontal_wrapped(|ui| {
                                theme::section_title(ui, "VM");
                                theme::state_badge(ui, &vm.state);
                            });
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                if vm.state == "running" {
                                    if theme::primary_button(ui, "■ Detener", true).clicked() {
                                        if let Some(lab_id) = self.current_lab.clone() {
                                            let name = vm.name.clone();
                                            self.spawn_action("Detener VM", move |c| {
                                                c.vm_action(&lab_id, &name, "stop")?;
                                                Ok(name)
                                            });
                                        }
                                    }
                                } else if theme::primary_button(ui, "▶ Iniciar", true).clicked() {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        let name = vm.name.clone();
                                        self.spawn_action("Iniciar VM", move |c| {
                                            c.vm_action(&lab_id, &name, "start")?;
                                            Ok(name)
                                        });
                                    }
                                }
                                if theme::secondary_button(ui, "Consola serial", true).clicked() {
                                    let ctx = ui.ctx().clone();
                                    self.open_vm_serial_ws(&ctx, &vm.name);
                                }
                                if vm.state == "running"
                                    && vm.vnc
                                    && theme::secondary_button(ui, "Pantalla VNC", true).clicked()
                                {
                                    let ctx = ui.ctx().clone();
                                    self.open_vnc(&ctx, &vm.name);
                                }
                                if theme::secondary_button(ui, "Instantáneas", true).clicked() {
                                    self.open_snapshots(&vm.name);
                                }
                                if theme::secondary_button(ui, "Cambiar ISO", true).clicked() {
                                    self.open_iso_editor(&vm.name, vm.iso.as_deref());
                                }
                                if theme::secondary_button(ui, "Máquinas", true).clicked() {
                                    self.view = View::Machines;
                                }
                            });
                        }
                    }
                    NodeBackend::Netns => {
                        ui.horizontal_wrapped(|ui| {
                            if theme::primary_button(ui, "Configurar router", true).clicked() {
                                self.open_router_form(&node.id);
                            }
                            if theme::secondary_button(ui, "Shell del router", true).clicked() {
                                let ctx = ui.ctx().clone();
                                let name = node.ref_name.clone();
                                self.open_router_shell(&ctx, &name);
                            }
                        });
                    }
                    NodeBackend::Uplink => {
                        if let Some(info) = &lab.logical.uplink {
                            theme::card(ui, |ui| {
                                theme::kv_row(ui, "Interfaz host", &info.host_if);
                                theme::kv_row(ui, "IP host", &info.host_ip);
                                theme::kv_row(ui, "IP lab", &info.lab_ip);
                                theme::kv_row(ui, "Subred", &info.subnet);
                                theme::kv_row(
                                    ui,
                                    "NAT",
                                    if info.nat { "activado" } else { "desactivado" },
                                );
                            });
                        } else {
                            ui.label(
                                egui::RichText::new("Uplink no autorizado todavía")
                                    .color(theme::MUTED),
                            );
                        }
                        ui.add_space(4.0);
                        if theme::secondary_button(ui, "Autorizar uplink…", true).clicked() {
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
                ui.add_space(6.0);
                ui.separator();
                if theme::danger_button(ui, "Eliminar nodo", true).clicked() {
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
            .color(theme::MUTED),
        );
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        theme::section_title(ui, "Nodos del laboratorio");
        ui.add_space(2.0);
        if lab.logical.nodes.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Aún no hay nodos lógicos. Crea el primero con «+ Nuevo nodo».",
                )
                .color(theme::FAINT)
                .small(),
            );
        }
        for node in &lab.logical.nodes {
            let selected = self.selected_node.as_deref() == Some(node.id.as_str());
            let label = format!("{} · {}", node.name, kind_label(node.kind));
            let button = egui::Button::new(egui::RichText::new(label).color(if selected {
                theme::accent_color()
            } else {
                theme::TEXT
            }))
            .fill(if selected {
                theme::accent_soft()
            } else {
                theme::SURFACE
            })
            .stroke(egui::Stroke::new(
                1.0,
                if selected {
                    theme::accent_color()
                } else {
                    theme::BORDER_SOFT
                },
            ));
            if ui.add(button).clicked() {
                self.selected_node = Some(node.id.clone());
                self.selected_cable = None;
            }
        }
        if !lab.logical.cables.is_empty() {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            theme::section_title(ui, "Cables");
            ui.add_space(2.0);
            for cable in &lab.logical.cables {
                let label = format!(
                    "{} {} ↔ {} {}",
                    cable.a.node, cable.a.port, cable.b.node, cable.b.port
                );
                let selected = self.selected_cable.as_deref() == Some(cable.id.as_str());
                let button = egui::Button::new(egui::RichText::new(label).color(if selected {
                    theme::accent_color()
                } else {
                    theme::TEXT
                }))
                .fill(if selected {
                    theme::accent_soft()
                } else {
                    theme::SURFACE
                })
                .stroke(egui::Stroke::new(
                    1.0,
                    if selected {
                        theme::accent_color()
                    } else {
                        theme::BORDER_SOFT
                    },
                ));
                if ui.add(button).clicked() {
                    self.selected_cable = Some(cable.id.clone());
                    self.selected_node = None;
                }
            }
        }
        let _ = enc;
    }
}

/// Devuelve la posición en pantalla de un extremo de cable.
///
/// Si `endpoint.port` está vacío se usa el centro del nodo (útil para uplinks o
/// conexiones sin puerto concreto). Devuelve `None` si el nodo o el puerto no
/// están en la geometría calculada, y en ese caso el cable no se dibuja.
fn port_screen(
    _lab: &LabState,
    geoms: &HashMap<String, NodeGeom>,
    endpoint: &CableEndpoint,
) -> Option<Pos2> {
    let geom = geoms.get(&endpoint.node)?;
    if endpoint.port.is_empty() {
        return Some(geom.rect.center());
    }
    geom.ports
        .iter()
        .find(|(id, _)| *id == endpoint.port)
        .map(|(_, pos)| *pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::api::ApiClient;

    fn node(id: &str, x: f64, y: f64) -> LogicalNode {
        LogicalNode {
            id: id.to_string(),
            name: id.to_string(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: String::new(),
            ref_name: id.to_string(),
            x,
            y,
            ports: Vec::new(),
            router: None,
            status: String::new(),
            error: None,
        }
    }

    #[test]
    fn dragged_world_sigue_al_puntero_fuera_del_lienzo_y_conserva_la_ultima() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(400.0, 300.0));
        let offset = Vec2::new(5.0, 7.0);
        let last = Pos2::new(100.0, 80.0);
        // Puntero dentro con zoom 2: mundo = (ptr - rect.min) / 2 - offset.
        let inside = dragged_world(
            rect,
            Vec2::ZERO,
            2.0,
            Some(Pos2::new(110.0, 120.0)),
            offset,
            Some(last),
        );
        assert_eq!(inside, Some(Pos2::new(45.0, 43.0)));
        // Puntero fuera del lienzo: el arrastre sigue siendo libre.
        let outside = dragged_world(
            rect,
            Vec2::ZERO,
            2.0,
            Some(Pos2::new(900.0, 120.0)),
            offset,
            Some(last),
        );
        assert_eq!(outside, Some(Pos2::new(440.0, 43.0)));
        // Sin posición de puntero se conserva la última posición válida.
        let no_pointer = dragged_world(rect, Vec2::ZERO, 2.0, None, offset, Some(last));
        assert_eq!(no_pointer, Some(last));
    }

    #[test]
    fn commit_node_drag_actualiza_estado_y_guarda_la_posicion_arrastrada() {
        let mut worlds = HashMap::from([
            ("a".to_string(), Pos2::new(10.0, 20.0)),
            ("b".to_string(), Pos2::new(30.0, 40.0)),
        ]);
        let mut state = Some(LabState {
            lab_id: "lab".into(),
            interfaces: Vec::new(),
            bridges: Vec::new(),
            vms: Vec::new(),
            logical: LogicalConfig {
                nodes: vec![node("a", 10.0, 20.0), node("b", 30.0, 40.0)],
                ..Default::default()
            },
            events: Vec::new(),
            generated_at: 0,
        });
        let positions = commit_node_drag(&mut worlds, &mut state, "a", Pos2::new(123.5, 77.25));
        assert_eq!(worlds.get("a"), Some(&Pos2::new(123.5, 77.25)));
        assert_eq!(positions.get("a").map(|p| (p.x, p.y)), Some((123.5, 77.25)));
        assert_eq!(positions.get("b").map(|p| (p.x, p.y)), Some((30.0, 40.0)));
        let n = &state.as_ref().unwrap().logical.nodes[0];
        assert_eq!((n.x, n.y), (123.5, 77.25));
    }

    #[test]
    fn arrastrar_nodo_con_el_puntero_actualiza_y_persiste_la_posicion() {
        let mut app = NativeApp::from_client(
            ApiClient::new_lazy("http://127.0.0.1:9", "/tmp/no-token".into()),
            "/tmp".into(),
        );
        app.current_lab = Some("lab".into());
        app.lab_state = Some(LabState {
            lab_id: "lab".into(),
            interfaces: Vec::new(),
            bridges: Vec::new(),
            vms: Vec::new(),
            logical: LogicalConfig {
                nodes: vec![node("vm:a", 100.0, 100.0)],
                ..Default::default()
            },
            events: Vec::new(),
            generated_at: 0,
        });
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let frame = |app: &mut NativeApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.view_topology(ui);
                });
            });
            out.textures_delta.clear();
        };
        // Fotograma inicial para obtener el rect del lienzo.
        frame(&mut app, Vec::new());
        let rect = app.last_canvas_rect.expect("rect del lienzo");
        let start = rect.min + Vec2::new(100.0, 100.0);
        // Soltar fuera del lienzo: el arrastre debe ser libre y persistir.
        let end = rect.max + Vec2::new(40.0, 30.0);
        let press = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(&mut app, vec![egui::Event::PointerMoved(start)]);
        frame(&mut app, vec![press(start, true)]);
        assert!(app.drag_node.is_some(), "el clic debe iniciar el arrastre");
        frame(&mut app, vec![egui::Event::PointerMoved(end)]);
        assert!(rect.max.x < end.x && rect.max.y < end.y);
        frame(&mut app, vec![press(end, false)]);
        assert!(app.drag_node.is_none());
        assert!(!app.drag_moved);
        let node = &app.lab_state.as_ref().unwrap().logical.nodes[0];
        assert_eq!(
            (node.x, node.y),
            ((end.x - rect.min.x) as f64, (end.y - rect.min.y) as f64)
        );
    }
}

//! Vista «Bajo el capó»: topología real del netns con bridges, VMs, taps,
//! veth/VLAN y sus enlaces, con posiciones personalizables por laboratorio
//! (`POST /layout` con `view: "hood"`), inspector y acciones directas.
//!
//! La disposición automática replica la de la UI web: bridges en una fila,
//! VMs alrededor de su bridge primario y el resto de interfaces debajo. Las
//! posiciones arrastradas se guardan en `logical.hood_positions` con claves
//! `bridge:<nombre>`, `vm:<nombre>` e `iface:<nombre>`.
//!
//! Para leer este archivo con comodidad conviene tener presente:
//!
//! - **Dos sistemas de coordenadas**: el «mundo» (el lienzo lógico, con ancho
//!   fijo [`WORLD_W`] y posiciones guardadas en [`Position`]) y la «pantalla»
//!   (píxeles reales dentro del rectángulo que egui nos cede). Las funciones
//!   [`world_to_screen`] y [`screen_to_world`] convierten entre ambos usando
//!   el desplazamiento (`pan`) y el zoom.
//! - **Un solo lienzo pintado a mano**: cada fotograma se calculan posiciones
//!   ([`base_hood_positions`]), se aplican las personalizadas, se procesan
//!   clics/arrastres/zoom y se dibuja con `egui::Painter` en
//!   [`NativeApp::paint_hood`]. No hay widgets por nodo: el «hit-testing» se
//!   hace comparando el puntero con rectángulos ([`Hit`]).
//! - **El estado de la vista vive en `NativeApp`** (campos `hood_*`), mientras
//!   que los datos del laboratorio llegan como `&LabState` en cada fotograma.
//! - **Las acciones que hablan con el backend no bloquean la UI**: se lanzan
//!   con `spawn_action`, que recibe un cierre (`move |c| ...`) y envía el
//!   resultado de vuelta como mensaje.

use crate::native::app::*;
use crate::protocol::*;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;

/// Ancho total del «mundo» lógico sobre el que se colocan los nodos.
const WORLD_W: f32 = 820.0;
/// Tamaño (sin zoom) de una caja de bridge en el lienzo.
const BRIDGE_W: f32 = 156.0;
const BRIDGE_H: f32 = 56.0;
/// Tamaño (sin zoom) de una caja de máquina virtual.
const VM_W: f32 = 156.0;
const VM_H: f32 = 60.0;
/// Tamaño (sin zoom) de una caja de interfaz extra (veth, VLAN...).
const IFACE_W: f32 = 120.0;
const IFACE_H: f32 = 36.0;

/// Acorta `text` a como máximo `max` caracteres; si recorta, el último
/// carácter visible es un ellipsis `…`.
///
/// Se cuenta por caracteres Unicode (`chars()`), no por bytes, para no partir
/// nombres con tildes o símbolos. Devuelve un `String` nuevo (copia).
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Pasa una posición del mundo lógico a coordenadas de pantalla dentro de
/// `rect`, aplicando primero el zoom y luego el desplazamiento `pan`.
fn world_to_screen(rect: Rect, pan: Vec2, zoom: f32, world: Pos2) -> Pos2 {
    Pos2::new(
        rect.min.x + pan.x + world.x * zoom,
        rect.min.y + pan.y + world.y * zoom,
    )
}

/// Operación inversa de [`world_to_screen`]: convierte un punto de pantalla
/// (por ejemplo el puntero del ratón) a coordenadas del mundo lógico.
/// Se usa para saber qué nodo hay bajo el cursor y para colocar lo arrastrado.
fn screen_to_world(rect: Rect, pan: Vec2, zoom: f32, screen: Pos2) -> Pos2 {
    Pos2::new(
        (screen.x - rect.min.x - pan.x) / zoom,
        (screen.y - rect.min.y - pan.y) / zoom,
    )
}

/// Reúne en un `HashSet` todos los taps asociados a las VMs del laboratorio
/// (tanto los de cada NIC como el tap «principal» de la VM). Sirve para no
/// pintar esos taps además como interfaces sueltas: ya se dibujan como parte
/// de su VM/bridge.
fn tap_set(lab: &LabState) -> HashSet<String> {
    let mut taps = HashSet::new();
    for vm in &lab.vms {
        for nic in &vm.nics {
            taps.insert(nic.tap.clone());
        }
        // El tap de nivel VM puede estar vacío; no lo añadimos como nombre válido.
        if !vm.tap.is_empty() {
            taps.insert(vm.tap.clone());
        }
    }
    taps
}

/// Interfaces extra que se muestran en «Bajo el capó» (excluye loopback,
/// bridges y taps de VM, que ya aparecen en sus nodos).
fn extra_ifaces<'a>(lab: &'a LabState, taps: &HashSet<String>) -> Vec<&'a Iface> {
    lab.interfaces
        .iter()
        .filter(|i| !matches!(i.kind.as_str(), "loopback" | "bridge") && !taps.contains(&i.name))
        .collect()
}

/// Calcula la disposición automática de todos los nodos del hood en
/// coordenadas de mundo.
///
/// El resultado es un mapa `clave -> Pos2` donde la clave incluye el tipo
/// (`bridge:nombre`, `vm:nombre`, `iface:nombre`). Las posiciones guardadas
/// por el usuario se superponen después en [`NativeApp::view_hood`].
///
/// Esquema:
/// 1. Los bridges se reparten en una fila horizontal a `y = 325`.
/// 2. Cada VM se coloca en un arco por encima de su bridge «primario» (la
///    primera NIC con bridge o, si no hay, `vm.bridge`).
/// 3. Las VMs cuyo bridge no existe se agrupan en una fila inferior (`y = 500`).
/// 4. Las interfaces extra (veth, VLAN, taps sueltos) van en la fila de abajo
///    (`y = 592`).
fn base_hood_positions(lab: &LabState, extra: &[&Iface]) -> HashMap<String, Pos2> {
    let mut pos: HashMap<String, Pos2> = HashMap::new();
    // Número de «huecos» horizontales para bridges; margen lateral solo si hay
    // más de uno, para que no queden pegados a los bordes del lienzo.
    let nb = lab.bridges.len().max(1) as f32;
    let margin = if lab.bridges.len() > 1 { 105.0 } else { 0.0 };
    let slot = (WORLD_W - margin * 2.0) / nb;
    let mut bridge_pos: HashMap<String, Pos2> = HashMap::new();
    for (i, bridge) in lab.bridges.iter().enumerate() {
        // Centro de cada hueco: +0.5 desplaza del borde al centro del slot.
        let p = Pos2::new(margin + slot * (i as f32 + 0.5), 325.0);
        bridge_pos.insert(bridge.name.clone(), p);
        pos.insert(format!("bridge:{}", bridge.name), p);
    }
    // Agrupamos referencias a VMs por nombre de bridge; `&str` evita clonar
    // nombres. Las claves son prestadas de `lab`, por eso viven lo mismo.
    let mut attached: HashMap<&str, Vec<&VmInfo>> = HashMap::new();
    for bridge in &lab.bridges {
        attached.entry(bridge.name.as_str()).or_default();
    }
    let mut loose: Vec<&VmInfo> = Vec::new();
    for vm in &lab.vms {
        // Bridge primario = primera NIC con bridge no vacío; si no hay, el
        // campo `vm.bridge` clásico.
        let primary = vm
            .nics
            .first()
            .map(|n| n.bridge.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(vm.bridge.as_str());
        if let Some(list) = attached.get_mut(primary) {
            list.push(vm);
        } else {
            loose.push(vm);
        }
    }
    for (bridge, list) in attached {
        // `copied()` convierte `Option<&Pos2>` en `Option<Pos2>` (Pos2 es Copy).
        let Some(bp) = bridge_pos.get(bridge).copied() else {
            continue;
        };
        let n = list.len();
        if n == 0 {
            continue;
        }
        // Las VMs se abren en abanico sobre el bridge: ángulo total `spread`
        // (limitado a 238°) y radio reducido si el bridge está cerca de un borde.
        let spread = 238.0f32.min(62.0 * n as f32);
        let half = (spread / 2.0) * PI / 180.0;
        // Distancia horizontal disponible hasta el borde más cercano, con un
        // mínimo de 58 para que el arco no se colapse.
        let max_x = 58.0f32.max(bp.x.min(WORLD_W - bp.x) - 86.0);
        // `half.sin().max(0.24)` evita dividir por casi cero; radio máximo 188.
        let radius = 188.0f32.min(max_x / half.sin().max(0.24));
        for (k, vm) in list.iter().enumerate() {
            // Con una sola VM se pone justo arriba (270°). Con varias se
            // reparte el abanico de izquierda a derecha (270° ± spread/2).
            let deg = if n == 1 {
                270.0
            } else {
                270.0 - spread / 2.0 + (k as f32 / (n - 1) as f32) * spread
            };
            let rad = deg * PI / 180.0;
            pos.insert(
                format!("vm:{}", vm.name),
                Pos2::new(bp.x + rad.cos() * radius, bp.y + rad.sin() * radius * 0.92),
            );
        }
    }
    let nl = loose.len();
    for (k, vm) in loose.iter().enumerate() {
        // Fila centrada de VMs sin bridge conocido.
        let spacing = 160.0f32.min(640.0 / nl.max(1) as f32);
        let x = WORLD_W / 2.0 + (k as f32 - (nl.saturating_sub(1)) as f32 / 2.0) * spacing;
        pos.insert(format!("vm:{}", vm.name), Pos2::new(x, 500.0));
    }
    let ni = extra.len().max(1) as f32;
    for (k, iface) in extra.iter().enumerate() {
        // Una única interfaz va centrada; varias se reparten entre márgenes
        // de 72 px a lo ancho del lienzo.
        let x = if extra.len() == 1 {
            WORLD_W / 2.0
        } else {
            72.0 + (k as f32 * (WORLD_W - 144.0)) / (ni - 1.0)
        };
        pos.insert(format!("iface:{}", iface.name), Pos2::new(x, 592.0));
    }
    pos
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

/// Devuelve una copia de las posiciones guardadas con `key` actualizada.
///
/// No muta `base` (por eso clona el mapa): primero se prepara la copia y solo
/// después se guarda el resultado en el estado y se envía al backend.
fn with_hood_position(
    base: &HashMap<String, Position>,
    key: &str,
    pos: Pos2,
) -> HashMap<String, Position> {
    let mut custom = base.clone();
    // `Position` usa `f64` (formato de la API); `Pos2` de egui usa `f32`.
    custom.insert(
        key.to_string(),
        Position {
            x: pos.x as f64,
            y: pos.y as f64,
        },
    );
    custom
}

/// Rectángulo invisible de un nodo para el «hit-testing» (saber qué se pulsó).
/// Guarda el tipo (`"bridge"`, `"vm"` o `"iface"`), el nombre y las mitades
/// de su ancho/alto en unidades de mundo (sin zoom).
struct Hit {
    kind: &'static str,
    name: String,
    half_w: f32,
    half_h: f32,
}

impl NativeApp {
    /// Dibuja y gestiona toda la vista «Bajo el capó»: barra de herramientas,
    /// lienzo de topología con zoom/pan/arrastre y panel inspector derecho.
    ///
    /// Se ejecuta en cada fotograma mientras la vista está activa: egui es un
    /// modo inmediato, así que el estado persistente vive en `self` (`hood_*`)
    /// y en `lab_state` (que se clona al principio para no tener préstamos
    /// prestados de `self` durante las llamadas `&mut self` posteriores).
    pub(in crate::native) fn view_hood(&mut self, ui: &mut egui::Ui) {
        // `Option` en vez de `unwrap`: si aún no hay laboratorio, salimos.
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        // Panel derecho con el inspector del nodo seleccionado.
        egui::Panel::right("hood-inspector")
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
                    .id_salt("hood-inspector-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.hood_inspector(ui, &lab);
                    });
            });

        // Barra superior: alta rápida (bridge/veth/VLAN) y controles de cámara.
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Bajo el capó")
                    .size(20.0)
                    .strong()
                    .color(theme::TEXT),
            );
            ui.separator();
            if theme::primary_button(ui, "+ Bridge", true).clicked() {
                self.bridge_name.clear();
                self.show_new_bridge = true;
            }
            if theme::secondary_button(ui, "+ veth", true).clicked() {
                self.link_name.clear();
                self.link_peer.clear();
                self.show_new_link = true;
            }
            if theme::secondary_button(ui, "+ VLAN", true).clicked() {
                self.vlan_parent = lab
                    .interfaces
                    .first()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.vlan_id = 10;
                self.show_new_vlan = true;
            }
            if theme::secondary_button(ui, "−", true)
                .on_hover_text("Alejar")
                .clicked()
            {
                self.hood_zoom = (self.hood_zoom * 0.85).max(0.35);
            }
            if theme::secondary_button(ui, "+", true)
                .on_hover_text("Acercar")
                .clicked()
            {
                self.hood_zoom = (self.hood_zoom * 1.15).min(2.4);
            }
            if theme::secondary_button(ui, "⌖", true)
                .on_hover_text("Centrar (zoom 100 %)")
                .clicked()
            {
                self.hood_zoom = 1.0;
                self.hood_pan = Vec2::ZERO;
            }
            if theme::secondary_button(ui, "⟲", true)
                .on_hover_text("Restablecer disposición guardada")
                .clicked()
            {
                // Borrado local optimista: vaciamos mapa en memoria y, si hay
                // lab, pedimos al backend que guarde un layout «hood» vacío.
                self.hood_positions.clear();
                self.hood_zoom = 1.0;
                self.hood_pan = Vec2::ZERO;
                if let Some(state) = &mut self.lab_state {
                    state.logical.hood_positions.clear();
                }
                if let Some(lab_id) = self.current_lab.clone() {
                    let empty: HashMap<String, Position> = HashMap::new();
                    self.spawn_action("", move |c| {
                        c.set_layout(&lab_id, "hood", &empty)?;
                        Ok(String::new())
                    });
                }
            }
            ui.label(
                egui::RichText::new(
                    "Arrastra nodos · clic para inspeccionar · rueda para zoom · botón central para desplazar",
                )
                .color(theme::FAINT)
                .small(),
            );
        });
        ui.separator();

        // Rectángulo del lienzo: ocupa el espacio restante del panel central.
        let size = egui::vec2(
            ui.available_width().max(200.0),
            ui.available_height().max(200.0),
        );
        // `allocate_exact_size` reserva el rectángulo y devuelve un `Response`
        // que acumula la interacción de este fotograma (hover, arrastre...).
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if !ui.is_rect_visible(rect) {
            return;
        }
        // Zoom con la rueda manteniendo quieto el punto bajo el cursor: se
        // calcula qué coordenada de mundo había bajo el puntero y se reajusta
        // `pan` para que siga en el mismo sitio de la pantalla con el zoom nuevo.
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                    let old_zoom = self.hood_zoom;
                    let new_zoom = (old_zoom * (1.0 + scroll * 0.0015)).clamp(0.35, 2.4);
                    if (new_zoom - old_zoom).abs() > f32::EPSILON {
                        let world = screen_to_world(rect, self.hood_pan, old_zoom, ptr);
                        self.hood_zoom = new_zoom;
                        self.hood_pan = Vec2::new(
                            ptr.x - rect.min.x - world.x * new_zoom,
                            ptr.y - rect.min.y - world.y * new_zoom,
                        );
                    }
                }
            }
        }
        // Botón central del ratón: desplaza la cámara (pan) sin mover nodos.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.hood_pan += response.drag_delta();
        }

        // Copiamos pan/zoom a locales (`f32`/`Vec2` son Copy) para no pelear
        // con préstamos de `self` durante el resto del cálculo.
        let pan = self.hood_pan;
        let zoom = self.hood_zoom;
        let taps = tap_set(&lab);
        let extra = extra_ifaces(&lab, &taps);
        // Posiciones de este fotograma = base automática + personalizadas.
        // Solo se aceptan personalizadas cuya clave siga existiendo (si se
        // borró un nodo, su posición guardada se ignora).
        let mut worlds = base_hood_positions(&lab, &extra);
        for (key, p) in &self.hood_positions {
            if worlds.contains_key(key) {
                worlds.insert(key.clone(), Pos2::new(p.x as f32, p.y as f32));
            }
        }

        // Entrada cruda del puntero: se lee una vez y se reutiliza.
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let primary_pressed = ui.input(|i| i.pointer.primary_pressed());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        let primary_released = ui.input(|i| i.pointer.primary_released());

        // Lista de elementos con tamaño para hit-testing (el último dibujado
        // queda encima: primero bridges, luego VMs y finalmente interfaces).
        // Mismo orden que el pintado; por eso al buscar se recorre al revés.
        let mut hits: Vec<Hit> = Vec::new();
        for bridge in &lab.bridges {
            hits.push(Hit {
                kind: "bridge",
                name: bridge.name.clone(),
                half_w: BRIDGE_W / 2.0,
                half_h: BRIDGE_H / 2.0,
            });
        }
        for vm in &lab.vms {
            hits.push(Hit {
                kind: "vm",
                name: vm.name.clone(),
                half_w: VM_W / 2.0,
                half_h: VM_H / 2.0,
            });
        }
        for iface in &extra {
            hits.push(Hit {
                kind: "iface",
                name: iface.name.clone(),
                half_w: IFACE_W / 2.0,
                half_h: IFACE_H / 2.0,
            });
        }

        if primary_pressed {
            if let Some(ptr) = pointer {
                if rect.contains(ptr) {
                    // Clic dentro del lienzo: convertimos a mundo y probamos de
                    // arriba abajo (`.rev()`) con un margen de 8 px de pantalla
                    // (`pad` se divide por zoom para expresarlo en mundo).
                    let world = screen_to_world(rect, pan, zoom, ptr);
                    let pad = 8.0 / zoom;
                    let mut picked: Option<Hit> = None;
                    for hit in hits.iter().rev() {
                        let key = format!("{}:{}", hit.kind, hit.name);
                        let Some(pos) = worlds.get(&key).copied() else {
                            continue;
                        };
                        let r = Rect::from_center_size(
                            pos,
                            Vec2::new((hit.half_w + pad) * 2.0, (hit.half_h + pad) * 2.0),
                        );
                        if r.contains(world) {
                            picked = Some(Hit {
                                kind: hit.kind,
                                name: hit.name.clone(),
                                half_w: hit.half_w,
                                half_h: hit.half_h,
                            });
                            break;
                        }
                    }
                    if let Some(hit) = picked {
                        // Seleccionar un nodo prepara también un posible
                        // arrastre: se guarda la diferencia entre el puntero y
                        // el centro (`offset`) para que el nodo no «salte» al
                        // centro del cursor al empezar a moverlo.
                        let key = format!("{}:{}", hit.kind, hit.name);
                        self.hood_selected = Some((hit.kind.to_string(), hit.name.clone()));
                        if let Some(pos) = worlds.get(&key).copied() {
                            self.hood_drag = Some((key, world - pos));
                            self.hood_drag_pos = Some(pos);
                            self.hood_drag_moved = false;
                        }
                        ui.ctx().request_repaint();
                    } else if self.hood_selected.take().is_some() {
                        // Clic en vacío: deselecciona (si había algo).
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        // Aplicar también en el fotograma de liberación evita perder el último
        // movimiento; `hood_drag_pos` conserva la posición si el puntero salió.
        if primary_down || primary_released {
            if let Some((key, offset)) = self.hood_drag.clone() {
                if let Some(new_pos) =
                    dragged_world(rect, pan, zoom, pointer, offset, self.hood_drag_pos)
                {
                    // Solo cuenta como movimiento si se supera un umbral de
                    // 1.5 unidades: así un simple clic no guarda posición nueva.
                    if let Some(old) = worlds.get(&key).copied() {
                        if (old - new_pos).length() > 1.5 {
                            self.hood_drag_moved = true;
                        }
                    }
                    worlds.insert(key, new_pos);
                    self.hood_drag_pos = Some(new_pos);
                }
            }
        }

        if primary_released {
            // Al soltar: si hubo arrastre real, actualizamos estado local y
            // lanzamos el guardado en el backend; si fue un clic, solo limpiamos.
            if let Some((key, _)) = self.hood_drag.take() {
                let final_pos = self.hood_drag_pos.take();
                if self.hood_drag_moved {
                    if let Some(p) = final_pos {
                        let custom = with_hood_position(&self.hood_positions, &key, p);
                        self.hood_positions = custom.clone();
                        if let Some(state) = &mut self.lab_state {
                            state.logical.hood_positions = custom.clone();
                        }
                        if let Some(lab_id) = self.current_lab.clone() {
                            self.spawn_action("", move |c| {
                                c.set_layout(&lab_id, "hood", &custom)?;
                                Ok(String::new())
                            });
                        }
                    }
                }
                self.hood_drag_moved = false;
            }
        }

        // Recalcular posiciones finales tras el arrastre y pintar.
        let mut draw_worlds = base_hood_positions(&lab, &extra);
        for (key, p) in &self.hood_positions {
            if draw_worlds.contains_key(key) {
                draw_worlds.insert(key.clone(), Pos2::new(p.x as f32, p.y as f32));
            }
        }
        // Mantener la posición visual del nodo que se esté arrastrando.
        if let Some((key, _)) = &self.hood_drag {
            if let Some(p) = worlds.get(key) {
                draw_worlds.insert(key.clone(), *p);
            }
        }
        self.paint_hood(ui, rect, &lab, &extra, &draw_worlds, pan, zoom);
    }

    /// Pinta el lienzo completo: fondo con rejilla, enlaces entre nodos y
    /// cajas de bridges, VMs e interfaces extra. Recibe las posiciones ya
    /// resueltas en `worlds` y no modifica el estado (por eso `&self`).
    ///
    /// `ui.painter_at(rect)` recorta el dibujo al rectángulo del lienzo para
    /// que los nodos no se salgan por encima del resto de la interfaz.
    #[allow(clippy::too_many_arguments)]
    fn paint_hood(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        lab: &LabState,
        extra: &[&Iface],
        worlds: &HashMap<String, Pos2>,
        pan: Vec2,
        zoom: f32,
    ) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::CANVAS_BG);
        // Rejilla cada 40 unidades de mundo (escalada con el zoom); se omite si
        // queda demasiado densa. `rem_euclid` mantiene las líneas alineadas al
        // desplazar la cámara.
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

        // Pequeños ayudantes locales: posición de pantalla de un bridge por
        // nombre, y comprobación de si un nodo está seleccionado.
        // Devuelven `Option`/`bool` para no tener que usar `unwrap()`.
        let bridge_pos = |name: &str| -> Option<Pos2> {
            worlds
                .get(&format!("bridge:{name}"))
                .copied()
                .map(|p| world_to_screen(rect, pan, zoom, p))
        };
        let selected = |kind: &str, name: &str| -> bool {
            self.hood_selected
                .as_ref()
                .map(|(k, n)| k == kind && n == name)
                .unwrap_or(false)
        };
        let line_color = theme::OK_COLOR;
        let muted_line = theme::FAINT;
        let hot_line = theme::WARN_COLOR;

        // Enlaces VM -> bridge (uno por NIC) e interfaz -> master.
        // Colores: verde si la VM está viva, gris si no, ámbar si el enlace
        // toca el nodo seleccionado (para resaltar su vecindad).
        for vm in &lab.vms {
            let Some(vp) = worlds.get(&format!("vm:{}", vm.name)) else {
                continue;
            };
            let vp = world_to_screen(rect, pan, zoom, *vp);
            let nics: Vec<(String, String)> = if vm.nics.is_empty() {
                vec![(vm.bridge.clone(), vm.tap.clone())]
            } else {
                vm.nics
                    .iter()
                    .map(|n| (n.bridge.clone(), n.tap.clone()))
                    .collect()
            };
            for (i, (bridge, _tap)) in nics.iter().enumerate() {
                if bridge.is_empty() {
                    continue;
                }
                let Some(mut bp) = bridge_pos(bridge) else {
                    continue;
                };
                // Separa ligeramente los extremos de cada NIC para que varios
                // enlaces al mismo bridge no se solapen: offset simétrico
                // alrededor del centro según el índice de la NIC.
                bp.x += (i as f32 - (nics.len().saturating_sub(1)) as f32 / 2.0) * 14.0 * zoom;
                let hot = selected("vm", &vm.name) || selected("bridge", bridge);
                let live = vm.state == "running";
                let color = if hot {
                    hot_line
                } else if live {
                    line_color
                } else {
                    muted_line
                };
                painter.line_segment([vp, bp], Stroke::new(if hot { 2.5 } else { 1.8 }, color));
            }
        }
        for iface in extra {
            let Some(ip) = worlds.get(&format!("iface:{}", iface.name)) else {
                continue;
            };
            let ip = world_to_screen(rect, pan, zoom, *ip);
            let Some(master) = &iface.master else {
                continue;
            };
            let Some(mp) = bridge_pos(master) else {
                continue;
            };
            let hot = selected("iface", &iface.name) || selected("bridge", master);
            painter.line_segment(
                [ip, mp],
                Stroke::new(
                    if hot { 2.5 } else { 1.8 },
                    if hot { hot_line } else { muted_line },
                ),
            );
        }

        // Cierre local para pintar texto centrado reutilizando el mismo painter.
        let paint_text =
            |pos: Pos2, anchor: egui::Align2, text: &str, size: f32, color: Color32| {
                painter.text(pos, anchor, text, FontId::proportional(size), color);
            };

        // Bridges: caja redondeada con borde azul, nombre, número de puertos,
        // estado y un punto verde/gris según si está «up».
        // El borde cambia a `WARN_COLOR` y se engrosa cuando el nodo se selecciona.
        for bridge in &lab.bridges {
            let Some(world) = worlds.get(&format!("bridge:{}", bridge.name)) else {
                continue;
            };
            let center = world_to_screen(rect, pan, zoom, *world);
            let r = Rect::from_center_size(center, Vec2::new(BRIDGE_W * zoom, BRIDGE_H * zoom));
            let sel = selected("bridge", &bridge.name);
            let accent = theme::NODE_SWITCH;
            let corner = egui::CornerRadius::same((11.0 * zoom).clamp(4.0, 14.0) as u8);
            painter.rect_filled(r, corner, theme::SURFACE);
            painter.rect_stroke(
                r,
                corner,
                Stroke::new(
                    if sel { 2.5 } else { 1.2 },
                    if sel { theme::WARN_COLOR } else { accent },
                ),
                egui::StrokeKind::Inside,
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 19.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(&bridge.name, 15),
                (13.0 * zoom).clamp(9.0, 19.0),
                theme::TEXT,
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 38.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(
                    &format!(
                        "{} puerto(s) · {}",
                        bridge.ports.len(),
                        state_label(&bridge.state)
                    ),
                    24,
                ),
                (9.5 * zoom).clamp(7.0, 13.0),
                theme::MUTED,
            );
            painter.circle_filled(
                Pos2::new(r.max.x - 11.0, r.min.y + 11.0),
                3.5,
                if bridge.state == "up" {
                    theme::OK_COLOR
                } else {
                    theme::MUTED
                },
            );
        }

        // VMs: caja con nombre, bridges únicos a los que está conectada y
        // estado; el punto de esquina usa color según running/error/otro.
        for vm in &lab.vms {
            let Some(world) = worlds.get(&format!("vm:{}", vm.name)) else {
                continue;
            };
            let center = world_to_screen(rect, pan, zoom, *world);
            let r = Rect::from_center_size(center, Vec2::new(VM_W * zoom, VM_H * zoom));
            let sel = selected("vm", &vm.name);
            let accent = theme::NODE_EQUIPMENT;
            let corner = egui::CornerRadius::same((11.0 * zoom).clamp(4.0, 14.0) as u8);
            painter.rect_filled(r, corner, theme::SURFACE);
            painter.rect_stroke(
                r,
                corner,
                Stroke::new(
                    if sel { 2.5 } else { 1.2 },
                    if sel { theme::WARN_COLOR } else { accent },
                ),
                egui::StrokeKind::Inside,
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 20.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(&vm.name, 17),
                (13.0 * zoom).clamp(9.0, 19.0),
                theme::TEXT,
            );
            let bridges: Vec<String> = if vm.nics.is_empty() {
                vec![vm.bridge.clone()]
            } else {
                vm.nics.iter().map(|n| n.bridge.clone()).collect()
            };
            // Deduplicar en orden (un `Vec` pequeño es más simple que un set y
            // conserva el orden para mostrar el texto); se ignoran bridges vacíos.
            let mut b_unique: Vec<String> = Vec::new();
            for b in bridges.into_iter().filter(|b| !b.is_empty()) {
                if !b_unique.contains(&b) {
                    b_unique.push(b);
                }
            }
            let sub = format!(
                "{} · {}",
                if b_unique.is_empty() {
                    "sin bridge".to_string()
                } else {
                    b_unique.join(", ")
                },
                state_label(&vm.state)
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 41.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(&sub, 26),
                (9.5 * zoom).clamp(7.0, 13.0),
                theme::MUTED,
            );
            let status_color = match vm.state.as_str() {
                "running" => theme::OK_COLOR,
                "error" => theme::ERR_COLOR,
                _ => theme::MUTED,
            };
            painter.circle_filled(Pos2::new(r.max.x - 11.0, r.min.y + 11.0), 3.5, status_color);
        }

        // Interfaces extra (veth, VLAN, taps no asociados...).
        for iface in extra {
            let Some(world) = worlds.get(&format!("iface:{}", iface.name)) else {
                continue;
            };
            let center = world_to_screen(rect, pan, zoom, *world);
            let r = Rect::from_center_size(center, Vec2::new(IFACE_W * zoom, IFACE_H * zoom));
            let sel = selected("iface", &iface.name);
            let accent = theme::MUTED;
            let corner = egui::CornerRadius::same((9.0 * zoom).clamp(3.0, 12.0) as u8);
            painter.rect_filled(r, corner, theme::SURFACE);
            painter.rect_stroke(
                r,
                corner,
                Stroke::new(
                    if sel { 2.5 } else { 1.1 },
                    if sel { theme::WARN_COLOR } else { accent },
                ),
                egui::StrokeKind::Inside,
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 12.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(&iface.name, 16),
                (10.5 * zoom).clamp(8.0, 15.0),
                theme::TEXT,
            );
            paint_text(
                Pos2::new(r.center().x, r.min.y + 26.0 * zoom),
                egui::Align2::CENTER_CENTER,
                &truncate(&iface.kind, 18),
                (8.5 * zoom).clamp(7.0, 12.0),
                theme::MUTED,
            );
        }

        // Estado vacío: aparece cuando no hay nada que dibujar en el netns.
        if lab.vms.is_empty() && lab.bridges.len() <= 1 && extra.is_empty() {
            paint_text(
                rect.center() - Vec2::new(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                "Sin elementos visibles en el netns",
                18.0,
                theme::TEXT,
            );
            paint_text(
                rect.center() + Vec2::new(0.0, 16.0),
                egui::Align2::CENTER_CENTER,
                "Crea un bridge o una VM para inspeccionar la red real.",
                12.5,
                theme::MUTED,
            );
        }
    }

    /// Panel derecho: muestra el inspector del nodo seleccionado o una ayuda
    /// si no hay selección. El tipo guardado en `hood_selected` es un texto
    /// (`"vm"`, `"bridge"`, `"iface"`) que decide qué sub-inspector abrir.
    fn hood_inspector(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        ui.label(
            egui::RichText::new("Inspector")
                .size(15.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.label(
            egui::RichText::new("Bajo el capó")
                .size(11.5)
                .color(theme::FAINT),
        );
        ui.add_space(2.0);
        ui.separator();
        let Some((kind, name)) = self.hood_selected.clone() else {
            theme::empty_state(
                ui,
                "◎",
                "Nada seleccionado",
                "Haz clic en un bridge, una VM o una interfaz del lienzo para ver sus detalles y acciones.",
            );
            return;
        };
        match kind.as_str() {
            "vm" => self.hood_inspect_vm(ui, lab, &name),
            "bridge" => self.hood_inspect_bridge(ui, lab, &name),
            "iface" => self.hood_inspect_iface(ui, lab, &name),
            _ => {}
        }
    }

    /// Inspector de una VM: recursos, discos/ISO, red, consolas, acciones de
    /// ciclo de vida y gestión de NICs (mover una NIC a otro bridge).
    fn hood_inspect_vm(&mut self, ui: &mut egui::Ui, lab: &LabState, name: &str) {
        // Buscamos la VM y la clonamos: así liberamos el préstamo de `lab`
        // antes de llamar a métodos `&mut self` (acciones) más abajo.
        let Some(vm) = lab.vms.iter().find(|v| v.name == name).cloned() else {
            return;
        };
        let running = vm.state == "running";
        ui.label(
            egui::RichText::new(&vm.name)
                .size(18.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.horizontal_wrapped(|ui| {
            theme::badge(ui, "Máquina virtual", theme::NODE_EQUIPMENT);
            theme::state_badge(ui, &vm.state);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            egui::Grid::new("hood-vm-kv")
                .num_columns(2)
                .striped(true)
                .spacing(egui::vec2(10.0, 5.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Recursos").color(MUTED));
                    ui.label(format!(
                        "{} MiB · {} vCPU · {} GiB",
                        vm.memory_mb, vm.cpus, vm.disk_gb
                    ));
                    ui.end_row();
                    ui.label(egui::RichText::new("Disco").color(MUTED));
                    ui.label(if let Some(img) = &vm.disk_image {
                        format!("{} (copiada)", base_name(img))
                    } else {
                        base_name(&vm.disk)
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("ISO").color(MUTED));
                    ui.label(
                        vm.iso
                            .as_deref()
                            .map(base_name)
                            .unwrap_or_else(|| "sin ISO".into()),
                    );
                    ui.end_row();
                    ui.label(egui::RichText::new("Red").color(MUTED));
                    ui.label(if vm.offline {
                        "aislada (-nic none)".to_string()
                    } else {
                        format!("{} NIC(s)", vm.nics.len())
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("Cloud-init").color(MUTED));
                    ui.label(if vm.cloud_init {
                        vm.cloud_init_profile
                            .as_deref()
                            .unwrap_or("seed NoCloud activo")
                    } else {
                        "—"
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("PID").color(MUTED));
                    ui.label(vm.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".into()));
                    ui.end_row();
                    ui.label(egui::RichText::new("Consolas").color(MUTED));
                    ui.label(format!(
                        "serial {} · VNC {}",
                        if running { "● viva" } else { "○ detenida" },
                        if vm.vnc {
                            "● activo"
                        } else {
                            "○ no disponible"
                        }
                    ));
                    ui.end_row();
                });
        });
        if let Some(err) = &vm.error {
            ui.add_space(4.0);
            theme::error_banner(ui, err);
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        theme::section_title(ui, "Acciones");
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            // Cada botón clona primero `lab_id` y el nombre en variables `move`
            // para que el cierre enviado a `spawn_action` sea 'static (no
            // presta nada de `self` ni de `lab`).
            if running {
                if theme::primary_button(ui, "■ Detener", true).clicked() {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let n = vm.name.clone();
                        self.spawn_action("Detener VM", move |c| {
                            c.vm_action(&lab_id, &n, "stop")?;
                            Ok(n)
                        });
                    }
                }
                if theme::danger_button(ui, "Forzar", true)
                    .on_hover_text("Apaga la VM a la fuerza")
                    .clicked()
                {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let n = vm.name.clone();
                        self.spawn_action("Forzar parada", move |c| {
                            c.stop_vm_force(&lab_id, &n)?;
                            Ok(n)
                        });
                    }
                }
            } else if theme::primary_button(ui, "▶ Iniciar", true).clicked() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = vm.name.clone();
                    self.spawn_action("Iniciar VM", move |c| {
                        c.vm_action(&lab_id, &n, "start")?;
                        Ok(n)
                    });
                }
            }
            let ctx = ui.ctx().clone();
            if theme::secondary_button(ui, "Consola serial", running).clicked() {
                self.open_vm_serial_ws(&ctx, &vm.name);
            }
            if theme::secondary_button(ui, "Pantalla VNC", running && vm.vnc).clicked() {
                self.open_vnc(&ctx, &vm.name);
            }
            if theme::secondary_button(ui, "Instantáneas", true).clicked() {
                self.open_snapshots(&vm.name);
            }
            if theme::secondary_button(ui, "Cambiar ISO", !running).clicked() {
                self.open_iso_editor(&vm.name, vm.iso.as_deref());
            }
            if theme::danger_button(ui, "Eliminar", true).clicked() {
                if let Some(lab_id) = self.current_lab.clone() {
                    self.confirm_action(ConfirmAction::DeleteVm {
                        lab: lab_id,
                        name: vm.name.clone(),
                    });
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        theme::section_title(
            ui,
            &format!(
                "Red · {}",
                if vm.offline {
                    "sin NICs".to_string()
                } else {
                    format!("{} NIC(s)", vm.nics.len())
                }
            ),
        );
        ui.add_space(2.0);
        for (i, nic) in vm.nics.iter().enumerate() {
            theme::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("NIC {i}"));
                    ui.label(
                        egui::RichText::new(&nic.mac)
                            .monospace()
                            .small()
                            .color(MUTED),
                    );
                    ui.label(
                        egui::RichText::new(&nic.tap)
                            .monospace()
                            .color(theme::FAINT)
                            .small(),
                    );
                });
                let live = lab.interfaces.iter().find(|iface| iface.name == nic.tap);
                let addrs = live
                    .map(|iface| {
                        if iface.addresses.is_empty() {
                            "—".to_string()
                        } else {
                            iface.addresses.join(", ")
                        }
                    })
                    .unwrap_or_else(|| "—".into());
                theme::kv_row(ui, "IP observada", &addrs);
                let key = format!("hood:{}:{i}", vm.name);
                // Borrador de selección por NIC: se guarda en `vm_attach_bridge`
                // para conservar lo que el usuario eligió aunque no pulse
                // «Mover NIC» todavía; si no hay borrador, parte del bridge actual.
                let mut chosen = self
                    .vm_attach_bridge
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| nic.bridge.clone());
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("hood-attach", &vm.name, i))
                        .selected_text(if chosen.is_empty() { "—" } else { &chosen })
                        .show_ui(ui, |ui| {
                            for bridge in &lab.bridges {
                                ui.selectable_value(&mut chosen, bridge.name.clone(), &bridge.name);
                            }
                        });
                    if theme::secondary_button(ui, "Mover NIC", !chosen.is_empty()).clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            let n = vm.name.clone();
                            let b = chosen.clone();
                            let idx = i;
                            self.spawn_action("Mover NIC", move |c| {
                                c.attach_vm(&lab_id, &n, &b, idx)?;
                                Ok(format!("{n} NIC {idx} -> {b}"))
                            });
                        }
                    }
                    self.vm_attach_bridge.insert(key, chosen);
                });
            });
        }
        ui.label(
            egui::RichText::new(
                "«Mover» reasigna el tap de esa NIC a otro bridge en caliente; cada NIC conserva su MAC.",
            )
            .color(theme::FAINT)
            .small(),
        );
        ui.add_space(6.0);
        ui.separator();
        self.vm_disk_backup_ui(ui, &vm.name, running);
    }

    /// Inspector de un bridge: estado, MAC/direcciones (tomados de la interfaz
    /// homónima si existe), puertos y acciones (crear VM en él o eliminarlo si
    /// está vacío).
    fn hood_inspect_bridge(&mut self, ui: &mut egui::Ui, lab: &LabState, name: &str) {
        let Some(bridge) = lab.bridges.iter().find(|b| b.name == name).cloned() else {
            return;
        };
        ui.label(
            egui::RichText::new(&bridge.name)
                .size(18.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.horizontal_wrapped(|ui| {
            theme::badge(ui, "Bridge L2", theme::NODE_SWITCH);
            theme::state_badge(ui, &bridge.state);
        });
        ui.add_space(4.0);
        let iface = lab.interfaces.iter().find(|i| i.name == bridge.name);
        theme::card(ui, |ui| {
            egui::Grid::new("hood-bridge-kv")
                .num_columns(2)
                .striped(true)
                .spacing(egui::vec2(10.0, 5.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Estado").color(MUTED));
                    ui.label(state_label(&bridge.state));
                    ui.end_row();
                    ui.label(egui::RichText::new("MAC").color(MUTED));
                    ui.label(iface.map(|i| i.mac.as_str()).unwrap_or("—"));
                    ui.end_row();
                    ui.label(egui::RichText::new("Direcciones").color(MUTED));
                    ui.label(
                        iface
                            .map(|i| {
                                if i.addresses.is_empty() {
                                    "—".to_string()
                                } else {
                                    i.addresses.join(", ")
                                }
                            })
                            .unwrap_or_else(|| "—".into()),
                    );
                    ui.end_row();
                    ui.label(egui::RichText::new("Puertos").color(MUTED));
                    ui.label(if bridge.ports.is_empty() {
                        "—".to_string()
                    } else {
                        bridge.ports.join(", ")
                    });
                    ui.end_row();
                });
        });
        if bridge.internal {
            ui.add_space(4.0);
            theme::warn_banner(ui, "Bridge auxiliar creado por un cable lógico");
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        theme::section_title(ui, "Acciones");
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button(ui, "Nueva VM aquí", true).clicked() {
                self.open_vm_form_on(&bridge.name);
            }
            if theme::danger_button(ui, "Eliminar bridge", bridge.ports.is_empty())
                .on_disabled_hover_text("Un bridge con puertos no se puede eliminar")
                .clicked()
            {
                if let Some(lab_id) = self.current_lab.clone() {
                    self.confirm_action(ConfirmAction::DeleteBridge {
                        lab: lab_id,
                        name: bridge.name.clone(),
                    });
                }
            }
        });
        if !bridge.ports.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Un bridge con puertos (taps, veth, VLAN) no se puede eliminar.",
                )
                .color(theme::FAINT)
                .small(),
            );
        }
    }

    /// Inspector de una interfaz extra: tipo, estado, master L2, MAC/MTU,
    /// direcciones y contadores de tráfico. Si procede, permite cambiar su
    /// master o eliminarla.
    fn hood_inspect_iface(&mut self, ui: &mut egui::Ui, lab: &LabState, name: &str) {
        let Some(iface) = lab.interfaces.iter().find(|i| i.name == name).cloned() else {
            return;
        };
        ui.label(
            egui::RichText::new(&iface.name)
                .size(18.0)
                .strong()
                .color(theme::TEXT),
        );
        ui.horizontal_wrapped(|ui| {
            theme::badge(ui, &format!("Interfaz · {}", iface.kind), theme::INFO_COLOR);
            theme::state_badge(ui, &iface.state);
        });
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            egui::Grid::new("hood-iface-kv")
                .num_columns(2)
                .striped(true)
                .spacing(egui::vec2(10.0, 5.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Estado").color(MUTED));
                    ui.label(state_label(&iface.state));
                    ui.end_row();
                    ui.label(egui::RichText::new("Tipo").color(MUTED));
                    ui.label(&iface.kind);
                    ui.end_row();
                    ui.label(egui::RichText::new("Master").color(MUTED));
                    ui.label(iface.master.as_deref().unwrap_or("—"));
                    ui.end_row();
                    ui.label(egui::RichText::new("MAC").color(MUTED));
                    ui.label(if iface.mac.is_empty() {
                        "—"
                    } else {
                        &iface.mac
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("MTU").color(MUTED));
                    ui.label(iface.mtu.to_string());
                    ui.end_row();
                    ui.label(egui::RichText::new("Direcciones").color(MUTED));
                    ui.label(if iface.addresses.is_empty() {
                        "—".to_string()
                    } else {
                        iface.addresses.join(", ")
                    });
                    ui.end_row();
                    ui.label(egui::RichText::new("Tráfico").color(MUTED));
                    ui.label(format!(
                        "↓ {} · ↑ {}",
                        fmt_bytes(iface.rx_bytes),
                        fmt_bytes(iface.tx_bytes)
                    ));
                    ui.end_row();
                });
        });
        if !matches!(iface.kind.as_str(), "loopback" | "bridge") {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            theme::section_title(ui, "Master L2");
            ui.add_space(2.0);
            // Borrador por interfaz (análogo al de las NIC): conserva la
            // elección del ComboBox hasta que se pulsa «Aplicar».
            let mut chosen = self
                .master_edit
                .get(&iface.name)
                .cloned()
                .unwrap_or_else(|| iface.master.clone().unwrap_or_default());
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt(("hood-master", &iface.name))
                    .selected_text(if chosen.is_empty() {
                        "— sin master —"
                    } else {
                        &chosen
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut chosen, String::new(), "— sin master —");
                        for bridge in &lab.bridges {
                            ui.selectable_value(&mut chosen, bridge.name.clone(), &bridge.name);
                        }
                    });
                if theme::secondary_button(ui, "Aplicar", true).clicked() {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let iface_name = iface.name.clone();
                        let master_opt = if chosen.is_empty() {
                            None
                        } else {
                            Some(chosen.clone())
                        };
                        self.spawn_action("Cambiar master", move |c| {
                            c.set_master(&lab_id, &iface_name, master_opt.as_deref())?;
                            Ok(match &master_opt {
                                Some(m) => format!("{iface_name} -> {m}"),
                                None => format!("{iface_name} sin master"),
                            })
                        });
                    }
                }
                self.master_edit.insert(iface.name.clone(), chosen);
            });
            ui.label(
                egui::RichText::new(
                    "Esclavizar un tap/veth a un bridge actualiza el cableado lógico equivalente.",
                )
                .color(MUTED)
                .small(),
            );
        }
        // Solo se permite eliminar interfaces que representen enlaces creados
        // por el usuario; las demás (loopback, taps de VM, bridges, ethernet)
        // se gestionan desde su propio nodo o no son borrables aquí.
        let can_delete = !matches!(
            iface.kind.as_str(),
            "loopback" | "tap" | "bridge" | "ethernet"
        );
        if can_delete {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            theme::section_title(ui, "Acciones");
            ui.add_space(2.0);
            if theme::danger_button(ui, "Eliminar interfaz", true).clicked() {
                if let Some(lab_id) = self.current_lab.clone() {
                    self.confirm_action(ConfirmAction::DeleteLink {
                        lab: lab_id,
                        name: iface.name.clone(),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(name: &str, bridge: &str, tap: &str) -> VmInfo {
        VmInfo {
            name: name.into(),
            state: "running".into(),
            bridge: bridge.into(),
            tap: tap.into(),
            mac: "02:00:00:00:00:01".into(),
            memory_mb: 512,
            cpus: 1,
            disk_gb: 8,
            disk: "/tmp/disk.qcow2".into(),
            iso: None,
            serial_log: String::new(),
            pid: Some(123),
            error: None,
            nics: vec![NicInfo {
                index: 0,
                bridge: bridge.into(),
                tap: tap.into(),
                mac: "02:00:00:00:00:01".into(),
            }],
            cloud_init: false,
            cloud_init_profile: None,
            disk_image: None,
            offline: false,
            vnc: true,
            role: String::new(),
            subtype: String::new(),
        }
    }

    fn iface(name: &str, kind: &str, master: Option<&str>) -> Iface {
        Iface {
            name: name.into(),
            kind: kind.into(),
            state: "up".into(),
            mac: String::new(),
            mtu: 1500,
            addresses: Vec::new(),
            master: master.map(str::to_string),
            rx_bytes: 0,
            tx_bytes: 0,
            internal: false,
        }
    }

    fn lab_fixture() -> LabState {
        LabState {
            lab_id: "lab1".into(),
            interfaces: vec![
                iface("lo", "loopback", None),
                iface("lab0", "bridge", None),
                iface("lab1", "bridge", None),
                iface("tap-v1", "tap", Some("lab0")),
                iface("veth-a", "veth", Some("lab0")),
                iface("vlan10", "vlan", Some("lab1")),
            ],
            bridges: vec![
                BridgeInfo {
                    name: "lab0".into(),
                    state: "up".into(),
                    ports: vec!["tap-v1".into(), "veth-a".into()],
                    internal: false,
                },
                BridgeInfo {
                    name: "lab1".into(),
                    state: "up".into(),
                    ports: vec!["vlan10".into()],
                    internal: false,
                },
            ],
            vms: vec![vm("v1", "lab0", "tap-v1"), vm("v2", "lab1", "tap-v2")],
            logical: LogicalConfig::default(),
            events: Vec::new(),
            generated_at: 0,
        }
    }

    #[test]
    fn calcula_disposicion_automatica_del_hood() {
        let lab = lab_fixture();
        let taps = tap_set(&lab);
        let extra = extra_ifaces(&lab, &taps);
        let extra_names: Vec<&str> = extra.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(extra_names, vec!["veth-a", "vlan10"]);

        let pos = base_hood_positions(&lab, &extra);
        assert!(pos.contains_key("bridge:lab0"));
        assert!(pos.contains_key("bridge:lab1"));
        assert!(pos.contains_key("vm:v1"));
        assert!(pos.contains_key("vm:v2"));
        assert!(pos.contains_key("iface:veth-a"));
        assert!(pos.contains_key("iface:vlan10"));
        assert!(!pos.contains_key("iface:lo"));
        assert!(!pos.contains_key("iface:tap-v1"));
        assert!(pos["bridge:lab0"].x < pos["bridge:lab1"].x);
        assert!((pos["bridge:lab0"].y - 325.0).abs() < 0.01);
        assert!((pos["iface:veth-a"].y - 592.0).abs() < 0.01);
    }

    #[test]
    fn vms_sin_bridge_van_a_la_fila_inferior() {
        let mut lab = lab_fixture();
        lab.vms = vec![vm("suelta", "desconocido", "tap-x")];
        let taps = tap_set(&lab);
        let extra = extra_ifaces(&lab, &taps);
        let pos = base_hood_positions(&lab, &extra);
        let p = pos["vm:suelta"];
        assert!((p.x - WORLD_W / 2.0).abs() < 0.01);
        assert!((p.y - 500.0).abs() < 0.01);
    }

    #[test]
    fn recorta_etiquetas_largas() {
        assert_eq!(truncate("corto", 10), "corto");
        assert_eq!(truncate("abcdefghij", 5), "abcd…");
    }

    #[test]
    fn dragged_world_sigue_al_puntero_fuera_del_lienzo_y_conserva_la_ultima() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(200.0, 100.0));
        let offset = Vec2::new(4.0, 6.0);
        let last = Pos2::new(50.0, 30.0);
        assert_eq!(
            dragged_world(
                rect,
                Vec2::ZERO,
                1.0,
                Some(Pos2::new(80.0, 60.0)),
                offset,
                Some(last)
            ),
            Some(Pos2::new(76.0, 54.0))
        );
        // Fuera del lienzo el nodo sigue al puntero (arrastre libre).
        assert_eq!(
            dragged_world(
                rect,
                Vec2::ZERO,
                1.0,
                Some(Pos2::new(500.0, 60.0)),
                offset,
                Some(last)
            ),
            Some(Pos2::new(496.0, 54.0))
        );
        assert_eq!(
            dragged_world(rect, Vec2::ZERO, 1.0, None, offset, Some(last)),
            Some(last)
        );
    }

    #[test]
    fn with_hood_position_inserta_sin_mutar_el_original() {
        let base = HashMap::from([("vm:v1".to_string(), Position { x: 1.0, y: 2.0 })]);
        let custom = with_hood_position(&base, "vm:v2", Pos2::new(123.5, 45.25));
        assert_eq!(base.len(), 1);
        assert_eq!(custom["vm:v2"].x, 123.5);
        assert_eq!(custom["vm:v2"].y, 45.25);
        assert_eq!(custom["vm:v1"].x, 1.0);
    }
}

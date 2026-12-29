//! Geometría, cámara orbital y picking 3D puros para el visor realista.
//!
//! El módulo no depende del contexto de egui salvo por `Pos2`/`Rect` para
//! proyectar y desproyectar coordenadas de pantalla. Construye una escena 3D
//! ligera a partir de [`crate::protocol::LogicalConfig`]: suelo, paredes con
//! huecos de puertas, equipos como volúmenes, bandejas elevadas, zonas EMI
//! translúcidas, líneas eléctricas y cables con subidas verticales. La vista
//! nativa sólo se encarga de pintar las primitivas y traducir colores del tema.

use crate::protocol::{
    CableMedium, LinkState, LogicalConfig, LogicalNode, PlanPoint, PlanWallKind, RealisticPlan,
};
use crate::realistic::{
    cable_route, effective_equipment_size, evaluate_links, validate_realistic, AlertKind,
    AlertSeverity, CableAlert,
};
use eframe::egui::{Pos2, Rect};
use std::collections::HashMap;

/// Altura a la que discurren los cables por el techo/bandejas (metros).
pub const CABLE_ELEVATION_M: f32 = 1.9;
/// Elevación de las bandejas portacables (metros).
pub const TRAY_ELEVATION_M: f32 = 2.15;
/// Altura libre de paso de una puerta (metros).
pub const DOOR_OPENING_M: f32 = 2.05;

/// Vector 3D en metros (X/Y del plano y Z hacia arriba).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    /// Construye un vector 3D.
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Suma de vectores.
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    /// Resta de vectores.
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    /// Escala uniforme.
    pub fn scale(self, factor: f32) -> Self {
        Self::new(self.x * factor, self.y * factor, self.z * factor)
    }

    /// Producto escalar.
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Producto vectorial.
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// Norma euclídea.
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// Versión normalizada; devuelve `None` si la longitud es despreciable.
    pub fn try_normalized(self) -> Option<Self> {
        let len = self.length();
        (len > 1e-6).then(|| self.scale(1.0 / len))
    }

    /// Normaliza o devuelve `fallback` si el vector es nulo.
    pub fn normalized_or(self, fallback: Self) -> Self {
        self.try_normalized().unwrap_or(fallback)
    }

    /// Proyección al plano del suelo (`z = 0`).
    pub fn xy(self) -> Self {
        Self::new(self.x, self.y, 0.0)
    }

    /// Convierte un punto del plano 2D a altura `z`.
    pub fn from_plan(p: PlanPoint, z: f32) -> Self {
        Self::new(p.x as f32, p.y as f32, z)
    }
}

/// Cámara orbital en perspectiva alrededor de un objetivo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3D {
    /// Punto mirado por la cámara (metros).
    pub target: Vec3,
    /// Giro horizontal en radianes.
    pub yaw: f32,
    /// Elevación sobre el plano del suelo en radianes.
    pub pitch: f32,
    /// Distancia del ojo al objetivo en metros.
    pub distance: f32,
    /// Campo de visión vertical en radianes.
    pub fov_y: f32,
}

/// Vistas rápidas de la cámara orbital.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraPreset {
    /// Perspectiva isométrica desde el sureste.
    Isometric,
    /// Vista cenital casi vertical.
    Top,
    /// Vista frontal desde el sur del plano.
    Front,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self::from_preset(CameraPreset::Isometric, 10.0, 8.0)
    }
}

impl Camera3D {
    /// Cámara con la orientación de un preset y encuadre para una sala de
    /// `width_m × height_m`.
    pub fn from_preset(preset: CameraPreset, width_m: f32, height_m: f32) -> Self {
        let (yaw_deg, pitch_deg) = match preset {
            CameraPreset::Isometric => (-55.0_f32, 35.264_f32),
            CameraPreset::Top => (-90.0, 89.0),
            CameraPreset::Front => (-90.0, 12.0),
        };
        let mut camera = Self {
            target: Vec3::new(width_m.max(0.5) * 0.5, height_m.max(0.5) * 0.5, 0.85),
            yaw: yaw_deg.to_radians(),
            pitch: pitch_deg.to_radians(),
            distance: 12.0,
            fov_y: 45.0_f32.to_radians(),
        };
        if preset == CameraPreset::Top {
            camera.target.z = 0.0;
        }
        camera.distance = camera.fit_distance(width_m, height_m);
        camera
    }

    /// Distancia base para encajar la sala completa en el campo de visión.
    pub fn fit_distance(&self, width_m: f32, height_m: f32) -> f32 {
        let radius = ((width_m.max(1.0) * width_m.max(1.0))
            + (height_m.max(1.0) * height_m.max(1.0))
            + 2.7_f32 * 2.7)
            .sqrt()
            * 0.5;
        (radius / (self.fov_y * 0.5).sin().max(0.2)).max(2.0)
    }

    /// Posición del ojo en el mundo.
    pub fn eye(&self) -> Vec3 {
        let cos_pitch = self.pitch.cos();
        let dir = Vec3::new(
            cos_pitch * self.yaw.cos(),
            cos_pitch * self.yaw.sin(),
            self.pitch.sin(),
        );
        self.target.add(dir.scale(self.distance.max(0.1)))
    }

    /// Base ortonormal de la cámara `(right, up, forward)`.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let cos_pitch = self.pitch.cos();
        let dir = Vec3::new(
            cos_pitch * self.yaw.cos(),
            cos_pitch * self.yaw.sin(),
            self.pitch.sin(),
        );
        let forward = dir.scale(-1.0);
        let horizontal = Vec3::new(-self.yaw.cos(), -self.yaw.sin(), 0.0)
            .normalized_or(Vec3::new(0.0, 1.0, 0.0));
        let world_up = Vec3::new(0.0, 0.0, 1.0);
        let right = horizontal
            .cross(world_up)
            .normalized_or(Vec3::new(1.0, 0.0, 0.0));
        let up = right.cross(forward).normalized_or(Vec3::new(0.0, 0.0, 1.0));
        (right, up, forward)
    }

    /// Proyecta un punto del mundo a píxeles dentro de `viewport`.
    ///
    /// Devuelve `None` si el punto queda detrás del plano cercano.
    pub fn project(&self, world: Vec3, viewport: Rect) -> Option<Projected> {
        let eye = self.eye();
        let (right, up, forward) = self.basis();
        let rel = world.sub(eye);
        let depth = rel.dot(forward);
        if depth <= 0.05 {
            return None;
        }
        let focal = (viewport.height() * 0.5) / (self.fov_y * 0.5).tan().max(0.1);
        let x = viewport.center().x + rel.dot(right) * focal / depth;
        let y = viewport.center().y - rel.dot(up) * focal / depth;
        Some(Projected {
            pos: Pos2::new(x, y),
            depth,
        })
    }

    /// Construye un rayo desde la cámara pasando por un píxel.
    pub fn ray_from_screen(&self, screen: Pos2, viewport: Rect) -> Ray {
        let (right, up, forward) = self.basis();
        let focal = (viewport.height() * 0.5) / (self.fov_y * 0.5).tan().max(0.1);
        let nx = (screen.x - viewport.center().x) / focal;
        let ny = -(screen.y - viewport.center().y) / focal;
        let dir = right
            .scale(nx)
            .add(up.scale(ny))
            .add(forward)
            .normalized_or(forward);
        Ray {
            origin: self.eye(),
            dir,
        }
    }

    /// Orbita la cámara a partir de un arrastre en pantalla (píxeles).
    pub fn orbit(&mut self, delta: [f32; 2]) {
        const SENSITIVITY: f32 = 0.008;
        self.yaw -= delta[0] * SENSITIVITY;
        self.pitch = (self.pitch + delta[1] * SENSITIVITY).clamp(0.08, 1.553);
    }

    /// Desplaza el objetivo en el plano de la pantalla manteniendo la escala
    /// al nivel del objetivo.
    pub fn pan(&mut self, delta: [f32; 2], viewport_height: f32) {
        let (right, up, _) = self.basis();
        let world_per_px =
            (2.0 * self.distance * (self.fov_y * 0.5).tan()) / viewport_height.max(1.0);
        let offset = right
            .scale(-delta[0] * world_per_px)
            .add(up.scale(delta[1] * world_per_px));
        self.target = self.target.add(offset);
    }

    /// Recoloca el objetivo en el centro de la sala conservando la orientación.
    pub fn center_on_room(&mut self, width_m: f32, height_m: f32) {
        self.target.x = width_m.max(0.5) * 0.5;
        self.target.y = height_m.max(0.5) * 0.5;
        if self.pitch > 1.4 {
            self.target.z = 0.0;
        }
    }
}

/// Punto proyectado con su profundidad en la cámara.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projected {
    pub pos: Pos2,
    pub depth: f32,
}

/// Rayo de picking en coordenadas de mundo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

/// Intersección rayo-caja alineada a los ejes; devuelve la distancia `t`.
pub fn ray_aabb(ray: &Ray, min: Vec3, max: Vec3) -> Option<f32> {
    let mut t_min = 0.0_f32;
    let mut t_max = f32::INFINITY;
    for (origin, dir, lo, hi) in [
        (ray.origin.x, ray.dir.x, min.x, max.x),
        (ray.origin.y, ray.dir.y, min.y, max.y),
        (ray.origin.z, ray.dir.z, min.z, max.z),
    ] {
        if dir.abs() < 1e-8 {
            if origin < lo || origin > hi {
                return None;
            }
            continue;
        }
        let mut t1 = (lo - origin) / dir;
        let mut t2 = (hi - origin) / dir;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_min = t_min.max(t1);
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    Some(t_min)
}

/// Distancia mínima entre un rayo (`s >= 0`) y un segmento, con el parámetro
/// `s` del rayo en el punto más cercano.
pub fn ray_segment_distance(ray: &Ray, a: Vec3, b: Vec3) -> (f32, f32) {
    let u = ray.dir;
    let v = b.sub(a);
    let w = ray.origin.sub(a);
    let aa = u.dot(u);
    let bb = u.dot(v);
    let cc = v.dot(v);
    let dd = u.dot(w);
    let ee = v.dot(w);
    if aa < 1e-8 || cc < 1e-8 {
        let t = if aa < 1e-8 { 0.0 } else { (-dd / aa).max(0.0) };
        let dist = ray.origin.add(u.scale(t)).sub(a).length();
        return (dist, t);
    }
    let denom = aa * cc - bb * bb;
    let mut candidates: Vec<(f32, f32)> = Vec::new();
    if denom.abs() > 1e-8 {
        let s = (bb * ee - cc * dd) / denom;
        let t = (aa * ee - bb * dd) / denom;
        if s >= 0.0 && (0.0..=1.0).contains(&t) {
            candidates.push((s, t));
        }
    }
    // Extremos del segmento y origen del rayo.
    candidates.push(((-dd / aa).max(0.0), 0.0));
    candidates.push((((bb - dd) / aa).max(0.0), 1.0));
    candidates.push((0.0, (ee / cc).clamp(0.0, 1.0)));

    let mut best = (f32::INFINITY, 0.0_f32);
    for (s, t) in candidates {
        let p_ray = ray.origin.add(u.scale(s));
        let p_seg = a.add(v.scale(t));
        let dist = p_ray.sub(p_seg).length();
        if dist < best.0 {
            best = (dist, s);
        }
    }
    best
}

/// Resultado del picking sobre la escena 3D.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScenePick {
    /// Equipo/nodo lógico seleccionado.
    Equipment(String),
    /// Cable lógico seleccionado.
    Cable(String),
}

/// Tipo de pared extruida en la escena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallKind3D {
    Wall,
    Partition,
}

/// Segmento de pared/tabique extruido con grosor y altura.
#[derive(Clone, Debug)]
pub struct SceneWall {
    pub a: Vec3,
    pub b: Vec3,
    pub thickness_m: f32,
    pub height_m: f32,
    pub kind: WallKind3D,
}

/// Puerta o paso: hueco libre hasta `opening_height_m` y dintel encima.
#[derive(Clone, Debug)]
pub struct SceneDoor {
    pub a: Vec3,
    pub b: Vec3,
    pub thickness_m: f32,
    pub wall_height_m: f32,
    pub opening_height_m: f32,
}

/// Bandeja portacables elevada.
#[derive(Clone, Debug)]
pub struct SceneTray {
    pub a: Vec3,
    pub b: Vec3,
    pub width_m: f32,
    pub thickness_m: f32,
    pub elevation_m: f32,
}

/// Tendido eléctrico o línea de potencia junto al suelo.
#[derive(Clone, Debug)]
pub struct ScenePowerLine {
    pub a: Vec3,
    pub b: Vec3,
}

/// Zona de interferencia electromagnética como cilindro translúcido.
#[derive(Clone, Debug)]
pub struct SceneEmiZone {
    pub label: String,
    pub center: Vec3,
    pub radius_m: f32,
    pub height_m: f32,
}

/// Volumen de un equipo con su estado físico agregado.
#[derive(Clone, Debug)]
pub struct SceneEquipment {
    pub id: String,
    pub label: String,
    pub min: Vec3,
    pub max: Vec3,
    pub status: LinkState,
}

/// Cable 3D con subidas/bajadas verticales hacia la elevación de reparto.
#[derive(Clone, Debug)]
pub struct SceneCable {
    pub id: String,
    pub medium: CableMedium,
    pub state: LinkState,
    pub points: Vec<Vec3>,
}

/// Escena completa lista para dibujar y hacer picking.
#[derive(Clone, Debug, Default)]
pub struct Scene3D {
    pub room_width_m: f32,
    pub room_height_m: f32,
    pub grid_step_m: f32,
    pub walls: Vec<SceneWall>,
    pub doors: Vec<SceneDoor>,
    pub trays: Vec<SceneTray>,
    pub power_lines: Vec<ScenePowerLine>,
    pub emi_zones: Vec<SceneEmiZone>,
    pub equipment: Vec<SceneEquipment>,
    pub cables: Vec<SceneCable>,
}

impl Scene3D {
    /// Construye la escena 3D a partir de la configuración lógica realista.
    pub fn from_logical(logical: &LogicalConfig) -> Self {
        let plan = &logical.realistic;
        let width = plan.room_width_m.max(0.5) as f32;
        let height = plan.room_height_m.max(0.5) as f32;
        let grid = plan.scale_m_per_cell.clamp(0.1, 10.0) as f32;
        let mut scene = Self {
            room_width_m: width,
            room_height_m: height,
            grid_step_m: grid,
            ..Default::default()
        };

        for wall in &plan.walls {
            let a = Vec3::from_plan(wall.a, 0.0);
            let b = Vec3::from_plan(wall.b, 0.0);
            if a.sub(b).xy().length() < 0.01 {
                continue;
            }
            let thickness = (wall.thickness_m as f32).clamp(0.01, 5.0);
            let wall_height = (wall.height_m as f32).clamp(0.05, 100.0);
            match wall.kind {
                PlanWallKind::Wall | PlanWallKind::Partition => scene.walls.push(SceneWall {
                    a,
                    b,
                    thickness_m: thickness,
                    height_m: wall_height,
                    kind: if wall.kind == PlanWallKind::Wall {
                        WallKind3D::Wall
                    } else {
                        WallKind3D::Partition
                    },
                }),
                PlanWallKind::Door => scene.doors.push(SceneDoor {
                    a,
                    b,
                    thickness_m: thickness,
                    wall_height_m: wall_height,
                    opening_height_m: DOOR_OPENING_M.min((wall_height - 0.05).max(0.5)),
                }),
                PlanWallKind::CableTray => scene.trays.push(SceneTray {
                    a,
                    b,
                    width_m: 0.3,
                    thickness_m: 0.04,
                    elevation_m: TRAY_ELEVATION_M.min((wall_height - 0.02).max(0.1)),
                }),
                PlanWallKind::PowerLine => scene.power_lines.push(ScenePowerLine {
                    a: Vec3::new(a.x, a.y, 0.12),
                    b: Vec3::new(b.x, b.y, 0.12),
                }),
            }
        }

        for zone in &plan.interference {
            scene.emi_zones.push(SceneEmiZone {
                label: zone.label.clone(),
                center: Vec3::from_plan(zone.center, 0.0),
                radius_m: (zone.radius_m as f32).max(0.05),
                height_m: 2.2,
            });
        }

        let evals: HashMap<String, LinkState> = evaluate_links(logical)
            .into_iter()
            .map(|eval| (eval.cable_id, eval.state))
            .collect();
        let mut node_states: HashMap<String, LinkState> = HashMap::new();
        for cable in &logical.cables {
            let state = evals.get(&cable.id).copied().unwrap_or(LinkState::Ok);
            for node_id in [&cable.a.node, &cable.b.node] {
                let entry = node_states.entry(node_id.clone()).or_insert(LinkState::Ok);
                *entry = worse_state(*entry, state);
            }
        }

        let positions: HashMap<String, PlanPoint> = logical
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.clone(), node_position(plan, node, i)))
            .collect();

        for (i, node) in logical.nodes.iter().enumerate() {
            let Some(point) = positions.get(&node.id).copied() else {
                continue;
            };
            let _ = i;
            let size = effective_equipment_size(plan, node);
            let half_w = (size.width_m as f32 * 0.5).max(0.025);
            let half_d = (size.depth_m as f32 * 0.5).max(0.025);
            let height_m = (size.height_m as f32).clamp(0.01, 5.0);
            let status = match node.status.as_str() {
                "down" | "error" => LinkState::Down,
                _ => node_states.get(&node.id).copied().unwrap_or(LinkState::Ok),
            };
            scene.equipment.push(SceneEquipment {
                id: node.id.clone(),
                label: node.name.clone(),
                min: Vec3::new(point.x as f32 - half_w, point.y as f32 - half_d, 0.0),
                max: Vec3::new(point.x as f32 + half_w, point.y as f32 + half_d, height_m),
                status,
            });
        }

        for cable in &logical.cables {
            let install = plan.cables.get(&cable.id).cloned().unwrap_or_default();
            let route = cable_route(plan, cable, &install).or_else(|| {
                let a = positions.get(&cable.a.node).copied()?;
                let b = positions.get(&cable.b.node).copied()?;
                let mut pts = vec![a];
                pts.extend(install.waypoints.iter().copied());
                pts.push(b);
                Some(pts)
            });
            let Some(route) = route else {
                continue;
            };
            let h_a = logical
                .nodes
                .iter()
                .find(|n| n.id == cable.a.node)
                .map(|n| effective_equipment_size(plan, n).height_m as f32)
                .unwrap_or(0.1);
            let h_b = logical
                .nodes
                .iter()
                .find(|n| n.id == cable.b.node)
                .map(|n| effective_equipment_size(plan, n).height_m as f32)
                .unwrap_or(0.1);
            let elevation = CABLE_ELEVATION_M.max(h_a + 0.02).max(h_b + 0.02);
            let points = cable_points_3d(&route, h_a, h_b, elevation);
            scene.cables.push(SceneCable {
                id: cable.id.clone(),
                medium: install.medium,
                state: evals.get(&cable.id).copied().unwrap_or_else(|| {
                    let alerts = validate_realistic(logical);
                    link_state_from_alerts(&alerts, &cable.id)
                }),
                points,
            });
        }

        scene
    }

    /// Picking puro con un rayo: equipos primero por distancia y luego cables.
    pub fn pick(&self, ray: &Ray) -> Option<ScenePick> {
        let mut best_equipment: Option<(f32, &str)> = None;
        for eq in &self.equipment {
            if let Some(t) = ray_aabb(ray, eq.min, eq.max) {
                if best_equipment.is_none_or(|(best, _)| t < best) {
                    best_equipment = Some((t, eq.id.as_str()));
                }
            }
        }
        let mut best_cable: Option<(f32, &str)> = None;
        let threshold = 0.16;
        for cable in &self.cables {
            for seg in cable.points.windows(2) {
                let (dist, t) = ray_segment_distance(ray, seg[0], seg[1]);
                if dist <= threshold && best_cable.is_none_or(|(best, _)| t < best) {
                    best_cable = Some((t, cable.id.as_str()));
                }
            }
        }
        match (best_equipment, best_cable) {
            (Some((te, id)), Some((tc, cid))) => {
                if te <= tc {
                    Some(ScenePick::Equipment(id.to_string()))
                } else {
                    Some(ScenePick::Cable(cid.to_string()))
                }
            }
            (Some((_, id)), None) => Some(ScenePick::Equipment(id.to_string())),
            (None, Some((_, cid))) => Some(ScenePick::Cable(cid.to_string())),
            (None, None) => None,
        }
    }
}

/// Estado peor entre dos enlaces (`Down` > `Degraded` > `Ok`).
pub fn worse_state(a: LinkState, b: LinkState) -> LinkState {
    match (a, b) {
        (LinkState::Down, _) | (_, LinkState::Down) => LinkState::Down,
        (LinkState::Degraded, _) | (_, LinkState::Degraded) => LinkState::Degraded,
        _ => LinkState::Ok,
    }
}

fn link_state_from_alerts(alerts: &[CableAlert], cable_id: &str) -> LinkState {
    let mine = alerts.iter().filter(|a| a.cable_id == cable_id);
    let mut state = LinkState::Ok;
    for alert in mine {
        let next = match alert.severity {
            AlertSeverity::Error => LinkState::Down,
            AlertSeverity::Warning if alert.kind != AlertKind::MissingPosition => {
                LinkState::Degraded
            }
            AlertSeverity::Warning => LinkState::Ok,
        };
        state = worse_state(state, next);
    }
    state
}

/// Posición de un nodo en el plano o una disposición provisional coherente
/// con el lienzo 2D.
fn node_position(plan: &RealisticPlan, node: &LogicalNode, index: usize) -> PlanPoint {
    if let Some(p) = plan.equipment.get(&node.id) {
        return *p;
    }
    let cols = (plan.room_width_m / 3.0).floor().max(1.0) as usize;
    let col = index % cols;
    let row = index / cols;
    PlanPoint {
        x: (1.5 + col as f64 * 3.0).min((plan.room_width_m - 0.5).max(0.5)),
        y: (1.5 + row as f64 * 2.5).min((plan.room_height_m - 0.5).max(0.5)),
    }
}

/// Convierte la ruta 2D en una polilínea 3D con subida/bajada vertical en los
/// extremos desde la altura del equipo hasta la elevación de reparto.
pub fn cable_points_3d(
    route: &[PlanPoint],
    start_height_m: f32,
    end_height_m: f32,
    elevation_m: f32,
) -> Vec<Vec3> {
    if route.is_empty() {
        return Vec::new();
    }
    let elevation = elevation_m
        .max(start_height_m + 0.02)
        .max(end_height_m + 0.02);
    let mut points = Vec::with_capacity(route.len() + 4);
    let first = route[0];
    let last = *route.last().unwrap_or(&first);
    points.push(Vec3::from_plan(first, start_height_m.max(0.02)));
    points.push(Vec3::from_plan(first, elevation));
    for interior in route.iter().skip(1).take(route.len().saturating_sub(2)) {
        points.push(Vec3::from_plan(*interior, elevation));
    }
    points.push(Vec3::from_plan(last, elevation));
    points.push(Vec3::from_plan(last, end_height_m.max(0.02)));
    points.dedup_by(|a, b| a.sub(*b).length() < 1e-4);
    points
}

/// Devuelve las 6 caras (quads) de una caja alineada a los ejes.
pub fn box_quads(min: Vec3, max: Vec3) -> [[Vec3; 4]; 6] {
    let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    [
        // inferior
        [
            p(min.x, min.y, min.z),
            p(max.x, min.y, min.z),
            p(max.x, max.y, min.z),
            p(min.x, max.y, min.z),
        ],
        // superior
        [
            p(min.x, min.y, max.z),
            p(max.x, min.y, max.z),
            p(max.x, max.y, max.z),
            p(min.x, max.y, max.z),
        ],
        // sur (-y)
        [
            p(min.x, min.y, min.z),
            p(max.x, min.y, min.z),
            p(max.x, min.y, max.z),
            p(min.x, min.y, max.z),
        ],
        // norte (+y)
        [
            p(min.x, max.y, min.z),
            p(max.x, max.y, min.z),
            p(max.x, max.y, max.z),
            p(min.x, max.y, max.z),
        ],
        // oeste (-x)
        [
            p(min.x, min.y, min.z),
            p(min.x, max.y, min.z),
            p(min.x, max.y, max.z),
            p(min.x, min.y, max.z),
        ],
        // este (+x)
        [
            p(max.x, min.y, min.z),
            p(max.x, max.y, min.z),
            p(max.x, max.y, max.z),
            p(max.x, min.y, max.z),
        ],
    ]
}

/// Calcula las 6 caras de un prisma ortoédrico siguiendo un segmento del plano
/// (para paredes orientadas) entre las alturas `z0` y `z1`.
pub fn prism_quads(a: Vec3, b: Vec3, thickness_m: f32, z0: f32, z1: f32) -> Option<[[Vec3; 4]; 6]> {
    let dir = b.sub(a).xy().try_normalized()?;
    let normal = Vec3::new(-dir.y, dir.x, 0.0).scale(thickness_m.max(0.005) * 0.5);
    let a0 = Vec3::new(a.x, a.y, z0).sub(normal);
    let a1 = Vec3::new(a.x, a.y, z0).add(normal);
    let b0 = Vec3::new(b.x, b.y, z0).sub(normal);
    let b1 = Vec3::new(b.x, b.y, z0).add(normal);
    let t = |p: Vec3| Vec3::new(p.x, p.y, z1);
    let (at0, at1, bt0, bt1) = (t(a0), t(a1), t(b0), t(b1));
    Some([
        [a0, a1, b1, b0],
        [at0, at1, bt1, bt0],
        [a0, b0, bt0, at0],
        [a1, b1, bt1, at1],
        [a0, a1, at1, at0],
        [b0, b1, bt1, bt0],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        CableEndpoint, CableInstall, ConnectorKind, EquipmentSize, InterferenceZone, LogicalCable,
        LogicalNode, LogicalPort, NodeBackend, NodeKind, PlanWall, RealisticPlan,
    };

    fn viewport() -> Rect {
        Rect::from_min_size(Pos2::new(0.0, 0.0), eframe::egui::vec2(800.0, 600.0))
    }

    fn sample_logical() -> LogicalConfig {
        let mut cfg = LogicalConfig::default();
        cfg.nodes.push(LogicalNode {
            id: "n1".into(),
            name: "PC-1".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: "pc".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: "PC1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "p1".into(),
                connector: Some(ConnectorKind::Rj45),
                ..Default::default()
            }],
            router: None,
            status: "up".into(),
            error: None,
        });
        cfg.nodes.push(LogicalNode {
            id: "n2".into(),
            name: "SW-1".into(),
            kind: NodeKind::Switch,
            backend: NodeBackend::Bridge,
            subtype: "bridge".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: "br-sw1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "p1".into(),
                connector: Some(ConnectorKind::Rj45),
                ..Default::default()
            }],
            router: None,
            status: "up".into(),
            error: None,
        });
        cfg.cables.push(LogicalCable {
            id: "c1".into(),
            a: CableEndpoint {
                node: "n1".into(),
                port: "p1".into(),
            },
            b: CableEndpoint {
                node: "n2".into(),
                port: "p1".into(),
            },
            ..Default::default()
        });
        let mut plan = RealisticPlan {
            scale_m_per_cell: 0.5,
            room_width_m: 12.0,
            room_height_m: 8.0,
            ..Default::default()
        };
        plan.equipment
            .insert("n1".into(), PlanPoint { x: 1.0, y: 1.0 });
        plan.equipment
            .insert("n2".into(), PlanPoint { x: 9.0, y: 1.0 });
        plan.equipment_sizes.insert(
            "n1".into(),
            EquipmentSize {
                width_m: 0.8,
                depth_m: 0.6,
                height_m: 1.2,
            },
        );
        plan.cables.insert(
            "c1".into(),
            CableInstall {
                medium: CableMedium::UtpCat6,
                waypoints: vec![PlanPoint { x: 5.0, y: 4.0 }],
                ..Default::default()
            },
        );
        plan.walls.push(PlanWall {
            id: "w1".into(),
            label: "Pared norte".into(),
            a: PlanPoint { x: 0.0, y: 0.4 },
            b: PlanPoint { x: 4.0, y: 0.4 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            thickness_m: 0.2,
            height_m: 2.8,
        });
        plan.walls.push(PlanWall {
            id: "w2".into(),
            label: "Tabique".into(),
            a: PlanPoint { x: 4.0, y: 0.4 },
            b: PlanPoint { x: 6.0, y: 0.4 },
            kind: PlanWallKind::Partition,
            capacity: 0,
            ..Default::default()
        });
        plan.walls.push(PlanWall {
            id: "d1".into(),
            label: "Puerta".into(),
            a: PlanPoint { x: 6.0, y: 0.4 },
            b: PlanPoint { x: 7.0, y: 0.4 },
            kind: PlanWallKind::Door,
            capacity: 0,
            ..Default::default()
        });
        plan.walls.push(PlanWall {
            id: "t1".into(),
            label: "Bandeja".into(),
            a: PlanPoint { x: 1.0, y: 6.0 },
            b: PlanPoint { x: 8.0, y: 6.0 },
            kind: PlanWallKind::CableTray,
            capacity: 12,
            ..Default::default()
        });
        plan.walls.push(PlanWall {
            id: "p1".into(),
            label: "Potencia".into(),
            a: PlanPoint { x: 0.0, y: 7.0 },
            b: PlanPoint { x: 12.0, y: 7.0 },
            kind: PlanWallKind::PowerLine,
            capacity: 0,
            ..Default::default()
        });
        plan.interference.push(InterferenceZone {
            id: "emi".into(),
            label: "Motor".into(),
            center: PlanPoint { x: 10.0, y: 6.0 },
            radius_m: 1.0,
        });
        cfg.realistic = plan;
        cfg
    }

    #[test]
    fn camara_orbita_panea_zoom_y_presets() {
        let mut cam = Camera3D::from_preset(CameraPreset::Isometric, 12.0, 8.0);
        let eye0 = cam.eye();
        assert!(eye0.z > cam.target.z);
        assert!(cam.distance > 2.0);

        cam.orbit([40.0, -10.0]);
        assert_ne!(
            cam.yaw,
            Camera3D::from_preset(CameraPreset::Isometric, 12.0, 8.0).yaw
        );
        cam.pitch = (cam.pitch + 100.0).min(1.553);
        cam.orbit([0.0, 100.0]);
        assert!(cam.pitch <= 1.553);

        let target0 = cam.target;
        cam.pan([30.0, -20.0], 600.0);
        assert_ne!(cam.target, target0);

        let fit = cam.fit_distance(12.0, 8.0);
        assert!(fit > 2.0);

        let top = Camera3D::from_preset(CameraPreset::Top, 12.0, 8.0);
        let proj = top.project(Vec3::new(6.0, 4.0, 0.0), viewport()).unwrap();
        assert!((proj.pos - viewport().center()).length() < 1.0);
        assert!((top.target.x - 6.0).abs() < 1e-4);
        let front = Camera3D::from_preset(CameraPreset::Front, 12.0, 8.0);
        assert!(front.pitch < 0.3);
    }

    #[test]
    fn proyeccion_y_picking_rayo_caja_y_cable() {
        let mut logical = sample_logical();
        let scene = Scene3D::from_logical(&logical);
        let vp = viewport();
        let cam = Camera3D::from_preset(CameraPreset::Isometric, 12.0, 8.0);
        let eq = scene
            .equipment
            .iter()
            .find(|e| e.id == "n1")
            .expect("equipo n1");
        let center = eq.min.add(eq.max).scale(0.5);
        let projected = cam.project(center, vp).expect("proyección");
        let ray = cam.ray_from_screen(projected.pos, vp);
        assert_eq!(scene.pick(&ray), Some(ScenePick::Equipment("n1".into())));

        let (dist, _) =
            ray_segment_distance(&ray, Vec3::new(0.0, 0.0, 0.1), Vec3::new(5.0, 0.0, 0.1));
        assert!(dist >= 0.0);
        let hit = ray_aabb(
            &Ray {
                origin: Vec3::new(0.5, 0.5, 2.0),
                dir: Vec3::new(0.0, 0.0, -1.0),
            },
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
        );
        assert_eq!(hit, Some(1.0));

        // Picking de cable: rayo que pasa por el centro de un tramo elevado.
        let cable = &scene.cables[0];
        let (a, b) = (cable.points[1], cable.points[2]);
        let mid = a.add(b).scale(0.5);
        // Usar una cámara frontal para mirar el tramo desde el sur.
        let cam = Camera3D::from_preset(CameraPreset::Isometric, 12.0, 8.0);
        let p = cam.project(mid, vp).expect("proyección del cable");
        let ray = cam.ray_from_screen(p.pos, vp);
        assert_eq!(scene.pick(&ray), Some(ScenePick::Cable("c1".into())));
        let _ = &mut logical;
    }

    #[test]
    fn escena_genera_paredes_puertas_equipos_cables_y_estado() {
        let logical = sample_logical();
        let scene = Scene3D::from_logical(&logical);
        assert_eq!(scene.walls.len(), 2);
        assert_eq!(scene.walls[0].thickness_m, 0.2);
        assert_eq!(scene.walls[0].height_m, 2.8);
        assert_eq!(scene.walls[1].kind, WallKind3D::Partition);
        // Puerta: hueco libre hasta 2,05 m con dintel hasta la altura de pared.
        assert_eq!(scene.doors.len(), 1);
        assert_eq!(scene.doors[0].opening_height_m, DOOR_OPENING_M);
        assert!(scene.doors[0].wall_height_m >= DOOR_OPENING_M);
        // Bandeja, línea eléctrica y zona EMI.
        assert_eq!(scene.trays.len(), 1);
        assert_eq!(scene.trays[0].elevation_m, TRAY_ELEVATION_M);
        assert_eq!(scene.power_lines.len(), 1);
        assert_eq!(scene.emi_zones.len(), 1);
        assert!((scene.emi_zones[0].radius_m - 1.0).abs() < 1e-5);

        // Equipo con tamaño personalizado y estado derivado del enlace.
        let n1 = scene.equipment.iter().find(|e| e.id == "n1").unwrap();
        assert!((n1.max.x - n1.min.x - 0.8).abs() < 1e-5);
        assert!((n1.max.z - 1.2).abs() < 1e-5);
        assert_eq!(n1.status, LinkState::Ok);
        // Switch usa el perfil de su subtipo.
        let n2 = scene.equipment.iter().find(|e| e.id == "n2").unwrap();
        assert!((n2.max.z - 0.044).abs() < 0.001);

        // Cable: subida vertical desde el equipo hasta la elevación de reparto
        // y bajada al otro extremo, con estado Ok.
        let cable = &scene.cables[0];
        assert_eq!(cable.state, LinkState::Ok);
        assert_eq!(cable.medium, CableMedium::UtpCat6);
        assert!(cable.points.len() >= 4);
        assert!((cable.points[0].z - 1.2).abs() < 1e-4);
        assert!((cable.points[1].z - cable.points[2].z).abs() < 1e-4);
        assert!(cable.points[1].z >= CABLE_ELEVATION_M);
        assert!(cable.points.last().unwrap().z < cable.points[1].z);

        // Pared bloqueante: el cable pasa a Down y el estado del equipo lo refleja.
        let mut blocked = logical;
        blocked.realistic.walls.push(PlanWall {
            id: "w3".into(),
            label: "Muro".into(),
            a: PlanPoint { x: 5.0, y: 0.0 },
            b: PlanPoint { x: 5.0, y: 8.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        let scene = Scene3D::from_logical(&blocked);
        assert_eq!(scene.cables[0].state, LinkState::Down);
        assert_eq!(scene.equipment[0].status, LinkState::Down);
    }

    #[test]
    fn primitivas_de_cajas_y_prismas_generan_caras_validas() {
        let quads = box_quads(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(quads.len(), 6);
        assert_eq!(quads[0][2], Vec3::new(1.0, 2.0, 0.0));
        let prism = prism_quads(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            0.2,
            0.0,
            2.5,
        )
        .unwrap();
        assert_eq!(prism.len(), 6);
        // El grosor se reparte a ambos lados de la línea de la pared.
        let ys: Vec<f32> = prism
            .iter()
            .flat_map(|face| face.iter().map(|p| p.y))
            .collect();
        let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((min_y + 0.1).abs() < 1e-5);
        assert!((max_y - 0.1).abs() < 1e-5);
        let zero = Vec3::new(0.0, 0.0, 0.0);
        assert!(prism_quads(zero, zero, 0.2, 0.0, 1.0).is_none());
    }
}

//! Geometrías, plantillas y persistencia de las ventanas de consola serial y VNC.
//!
//! El frontend nativo guarda en `<home>/native-windows.json` el modo de ventana
//! (flotante integrada o nativa del SO), las últimas geometrías por ventana y
//! la disposición personalizada guardada por el usuario. Las plantillas de
//! disposición son cálculos puros sobre un rectángulo de trabajo para poder
//! probarlas sin abrir ventanas reales.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Archivo de preferencias de ventanas dentro de `<home>`.
pub(in crate::native) const WINDOW_PREFS_FILE: &str = "native-windows.json";

/// Margen interior mínimo al colocar ventanas en una plantilla.
pub(in crate::native) const WORKSPACE_PADDING: f32 = 8.0;
/// Separación entre celdas en mosaico/columnas/filas.
pub(in crate::native) const WINDOW_GAP: f32 = 10.0;
/// Tamaño mínimo razonable de una ventana de consola/VNC.
pub(in crate::native) const MIN_WINDOW_WIDTH: f32 = 360.0;
pub(in crate::native) const MIN_WINDOW_HEIGHT: f32 = 240.0;
/// Desplazamiento entre ventanas en cascada.
const CASCADE_STEP: f32 = 28.0;

/// Modo de presentación de las ventanas de consola serial y VNC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(in crate::native) enum WindowMode {
    /// Ventanas `egui::Window` flotantes dentro de la ventana principal.
    #[default]
    Floating,
    /// Ventanas nativas del escritorio mediante viewports de egui.
    Native,
}

impl WindowMode {
    /// Etiqueta para menús y botones.
    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Floating => "Flotantes integradas",
            Self::Native => "Ventanas nativas del SO",
        }
    }

    /// Etiqueta corta para el ribbon.
    pub(in crate::native) fn short_label(self) -> &'static str {
        match self {
            Self::Floating => "Integradas",
            Self::Native => "Nativas SO",
        }
    }
}

/// Tipo de ventana de terminal remoto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::native) enum WindowKind {
    Serial,
    Vnc,
}

impl WindowKind {
    /// Prefijo estable para claves de ventana y del archivo de preferencias.
    pub(in crate::native) fn key_prefix(self) -> &'static str {
        match self {
            Self::Serial => "serial",
            Self::Vnc => "vnc",
        }
    }

    /// Tamaño inicial por defecto.
    pub(in crate::native) fn default_size(self) -> (f32, f32) {
        match self {
            Self::Serial => (680.0, 480.0),
            Self::Vnc => (820.0, 600.0),
        }
    }

    /// Título visible de la ventana.
    pub(in crate::native) fn title(self, label: &str) -> String {
        match self {
            Self::Serial => format!("Consola serial · {label}"),
            Self::Vnc => format!("Pantalla VNC · {label}"),
        }
    }
}

/// Posición y tamaño de una ventana en el espacio de trabajo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(in crate::native) struct WindowGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl WindowGeometry {
    pub(in crate::native) fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(in crate::native) fn same_as(&self, other: &Self) -> bool {
        (self.x - other.x).abs() < 0.5
            && (self.y - other.y).abs() < 0.5
            && (self.width - other.width).abs() < 0.5
            && (self.height - other.height).abs() < 0.5
    }
}

/// Rectángulo de trabajo donde se colocan las ventanas (coordenadas de la app
/// para ventanas integradas, del monitor para ventanas nativas).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::native) struct Workspace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Workspace {
    pub(in crate::native) fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width: width.max(1.0),
            height: height.max(1.0),
        }
    }

    fn inner(self) -> (f32, f32, f32, f32) {
        let pad = WORKSPACE_PADDING
            .min(self.width * 0.25)
            .min(self.height * 0.25);
        (
            self.x + pad,
            self.y + pad,
            (self.width - 2.0 * pad).max(1.0),
            (self.height - 2.0 * pad).max(1.0),
        )
    }
}

/// Plantillas de colocación disponibles en el menú «Ventanas».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::native) enum LayoutTemplate {
    Grid,
    Columns,
    Rows,
    Cascade,
}

impl LayoutTemplate {
    pub(in crate::native) const ALL: [Self; 4] =
        [Self::Grid, Self::Columns, Self::Rows, Self::Cascade];

    pub(in crate::native) fn label(self) -> &'static str {
        match self {
            Self::Grid => "Mosaico (cuadrícula)",
            Self::Columns => "Columnas",
            Self::Rows => "Filas",
            Self::Cascade => "Cascada",
        }
    }

    /// Nombre corto para el toast de confirmación.
    pub(in crate::native) fn short_label(self) -> &'static str {
        match self {
            Self::Grid => "mosaico",
            Self::Columns => "columnas",
            Self::Rows => "filas",
            Self::Cascade => "cascada",
        }
    }
}

/// Calcula nuevas geometrías para `current` según la plantilla dentro de
/// `workspace`. Conserva las dimensiones actuales solo en cascada.
pub(in crate::native) fn arrange(
    template: LayoutTemplate,
    current: &[WindowGeometry],
    workspace: Workspace,
    gap: f32,
) -> Vec<WindowGeometry> {
    let n = current.len();
    if n == 0 {
        return Vec::new();
    }
    let (ix, iy, iw, ih) = workspace.inner();
    let gap = gap.max(0.0);
    match template {
        LayoutTemplate::Grid => {
            let cols = (n as f64).sqrt().ceil() as usize;
            let cols = cols.max(1);
            let rows = n.div_ceil(cols);
            let cell_w = ((iw - gap * (cols - 1) as f32) / cols as f32).max(120.0);
            let cell_h = ((ih - gap * (rows - 1) as f32) / rows as f32).max(120.0);
            (0..n)
                .map(|index| {
                    let col = index % cols;
                    let row = index / cols;
                    round_geometry(WindowGeometry::new(
                        ix + col as f32 * (cell_w + gap),
                        iy + row as f32 * (cell_h + gap),
                        cell_w,
                        cell_h,
                    ))
                })
                .collect()
        }
        LayoutTemplate::Columns => {
            let cell_w = ((iw - gap * (n - 1) as f32) / n as f32).max(120.0);
            (0..n)
                .map(|index| {
                    round_geometry(WindowGeometry::new(
                        ix + index as f32 * (cell_w + gap),
                        iy,
                        cell_w,
                        ih,
                    ))
                })
                .collect()
        }
        LayoutTemplate::Rows => {
            let cell_h = ((ih - gap * (n - 1) as f32) / n as f32).max(120.0);
            (0..n)
                .map(|index| {
                    round_geometry(WindowGeometry::new(
                        ix,
                        iy + index as f32 * (cell_h + gap),
                        iw,
                        cell_h,
                    ))
                })
                .collect()
        }
        LayoutTemplate::Cascade => {
            let max_w = iw.max(1.0);
            let max_h = ih.max(1.0);
            (0..n)
                .map(|index| {
                    let base = current[index];
                    let width = base.width.clamp(1.0, max_w);
                    let height = base.height.clamp(1.0, max_h);
                    let max_x = (ix + iw - width).max(ix);
                    let max_y = (iy + ih - height).max(iy);
                    let offset = index as f32 * CASCADE_STEP;
                    let x = (ix + offset).min(max_x);
                    let y = (iy + offset).min(max_y);
                    round_geometry(WindowGeometry::new(x, y, width, height))
                })
                .collect()
        }
    }
}

/// Geometría inicial en cascada para una ventana nueva dentro del espacio.
pub(in crate::native) fn cascade_slot(
    workspace: Workspace,
    width: f32,
    height: f32,
    index: usize,
) -> WindowGeometry {
    let (ix, iy, iw, ih) = workspace.inner();
    let width = width.clamp(MIN_WINDOW_WIDTH.min(iw), iw);
    let height = height.clamp(MIN_WINDOW_HEIGHT.min(ih), ih);
    let max_x = (ix + iw - width).max(ix);
    let max_y = (iy + ih - height).max(iy);
    let offset = index as f32 * CASCADE_STEP;
    round_geometry(WindowGeometry::new(
        (ix + offset).min(max_x),
        (iy + offset).min(max_y),
        width,
        height,
    ))
}

/// Ajusta una geometría guardada para que quepa dentro del espacio actual.
pub(in crate::native) fn clamp_geometry(
    geometry: WindowGeometry,
    workspace: Workspace,
) -> WindowGeometry {
    let (ix, iy, iw, ih) = workspace.inner();
    let min_w = MIN_WINDOW_WIDTH.min(iw);
    let min_h = MIN_WINDOW_HEIGHT.min(ih);
    let width = geometry.width.clamp(min_w, iw);
    let height = geometry.height.clamp(min_h, ih);
    let max_x = (ix + iw - width).max(ix);
    let max_y = (iy + ih - height).max(iy);
    round_geometry(WindowGeometry::new(
        geometry.x.clamp(ix, max_x),
        geometry.y.clamp(iy, max_y),
        width,
        height,
    ))
}

fn round_geometry(g: WindowGeometry) -> WindowGeometry {
    WindowGeometry::new(
        g.x.round(),
        g.y.round(),
        g.width.round().max(1.0),
        g.height.round().max(1.0),
    )
}

/// Preferencias persistentes de ventanas del frontend nativo.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::native) struct WindowPrefs {
    #[serde(default)]
    pub mode: WindowMode,
    /// Últimas geometrías conocidas por clave de ventana.
    #[serde(default)]
    pub geometries: HashMap<String, WindowGeometry>,
    /// Disposición guardada explícitamente por el usuario.
    #[serde(default)]
    pub saved_layout: HashMap<String, WindowGeometry>,
}

impl WindowPrefs {
    /// Carga las preferencias; si no existe el archivo o está dañado usa los
    /// valores por defecto.
    pub(in crate::native) fn load(home: &Path) -> Self {
        fs::read(home.join(WINDOW_PREFS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Guarda las preferencias de forma atómica (tmp + rename).
    pub(in crate::native) fn save(&self, home: &Path) -> std::io::Result<()> {
        let path = home.join(WINDOW_PREFS_FILE);
        let tmp = home.join(format!("{WINDOW_PREFS_FILE}.tmp"));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> Workspace {
        Workspace::new(0.0, 0.0, 1200.0, 800.0)
    }

    fn geometries(n: usize) -> Vec<WindowGeometry> {
        (0..n)
            .map(|i| WindowGeometry::new(100.0 + i as f32 * 20.0, 80.0, 640.0, 480.0))
            .collect()
    }

    #[test]
    fn mosaico_reparte_en_cuadricula_sin_salirse() {
        let out = arrange(LayoutTemplate::Grid, &geometries(4), ws(), WINDOW_GAP);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].width, out[1].width);
        assert_eq!(out[0].height, out[2].height);
        assert!(out[0].x < out[1].x && out[0].y < out[2].y);
        for g in &out {
            assert!(g.x >= 8.0 && g.y >= 8.0);
            assert!(g.x + g.width <= 1200.0 - 8.0 + 0.5);
            assert!(g.y + g.height <= 800.0 - 8.0 + 0.5);
        }
        // Cuatro ventanas ocupan 2x2 y no se solapan.
        assert!(out[0].x + out[0].width <= out[1].x);
        assert!(out[0].y + out[0].height <= out[2].y);
    }

    #[test]
    fn columnas_y_filas_reparten_el_espacio() {
        let cols = arrange(LayoutTemplate::Columns, &geometries(2), ws(), WINDOW_GAP);
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].y, cols[1].y);
        assert!(cols[0].x < cols[1].x);
        assert!(cols[0].x + cols[0].width <= cols[1].x);

        let rows = arrange(LayoutTemplate::Rows, &geometries(2), ws(), WINDOW_GAP);
        assert_eq!(rows[0].x, rows[1].x);
        assert!(rows[0].y < rows[1].y);
        assert!(rows[0].y + rows[0].height <= rows[1].y);
    }

    #[test]
    fn cascada_conserva_tamano_y_desplaza_sin_salirse() {
        let input = geometries(3);
        let out = arrange(LayoutTemplate::Cascade, &input, ws(), WINDOW_GAP);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].width, 640.0);
        assert_eq!(out[1].x, out[0].x + CASCADE_STEP);
        assert_eq!(out[2].y, out[1].y + CASCADE_STEP);
        for g in &out {
            assert!(g.x + g.width <= 1200.0);
            assert!(g.y + g.height <= 800.0);
        }
    }

    #[test]
    fn sin_ventanas_no_hay_geometrias() {
        assert!(arrange(LayoutTemplate::Grid, &[], ws(), WINDOW_GAP).is_empty());
    }

    #[test]
    fn clamp_mantiene_ventana_dentro_del_espacio() {
        let target = ws();
        let g = clamp_geometry(WindowGeometry::new(-50.0, 900.0, 3000.0, 100.0), target);
        assert!(g.x >= 8.0 && g.y >= 8.0);
        assert!(g.width <= 1184.0 && g.height >= MIN_WINDOW_HEIGHT);
        assert!(g.x + g.width <= 1200.0);
        assert!(g.y + g.height <= 800.0);
    }

    #[test]
    fn preferencias_persisten_y_toleran_archivo_danado() {
        let dir = std::env::temp_dir().join(format!(
            "netlab-window-prefs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        let mut prefs = WindowPrefs {
            mode: WindowMode::Native,
            ..Default::default()
        };
        prefs.geometries.insert(
            "serial:l/vm1".into(),
            WindowGeometry::new(10.0, 20.0, 640.0, 480.0),
        );
        prefs.saved_layout.insert(
            "vnc:l/vm1".into(),
            WindowGeometry::new(30.0, 40.0, 800.0, 600.0),
        );
        prefs.save(&dir).unwrap();

        let loaded = WindowPrefs::load(&dir);
        assert_eq!(loaded.mode, WindowMode::Native);
        assert_eq!(
            loaded.geometries.get("serial:l/vm1"),
            Some(&WindowGeometry::new(10.0, 20.0, 640.0, 480.0))
        );
        assert_eq!(
            loaded.saved_layout.get("vnc:l/vm1"),
            Some(&WindowGeometry::new(30.0, 40.0, 800.0, 600.0))
        );

        fs::write(dir.join(WINDOW_PREFS_FILE), b"{ da\xC3\xB1ado").unwrap();
        let fallback = WindowPrefs::load(&dir);
        assert_eq!(fallback.mode, WindowMode::Floating);
        assert!(fallback.geometries.is_empty());
        assert!(fallback.saved_layout.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}

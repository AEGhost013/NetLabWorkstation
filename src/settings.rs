//! Ajustes persistentes del usuario (`<home>/settings.json`).
//!
//! Guarda preferencias no sensibles: ISOs recientes, apariencia y colores de
//! medios. La escritura es atómica (tmp + rename).

use crate::protocol::CableMedium;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

/// Identificadores de los temas integrados en el frontend nativo.
pub const BUILTIN_THEMES: &[&str] = &["dark", "light", "system", "contrast", "contrast-dark"];

/// Tema integrado por defecto (Office 2013 Dark).
pub const DEFAULT_THEME: &str = "dark";

/// Acento vacío = usar el color de acento propio del tema seleccionado.
pub const DEFAULT_ACCENT: &str = "";

fn default_theme() -> String {
    DEFAULT_THEME.to_string()
}

fn default_accent() -> String {
    DEFAULT_ACCENT.to_string()
}

/// Colores de red convencionales para los siete medios del catálogo.
pub fn default_cable_colors() -> HashMap<CableMedium, [u8; 4]> {
    CableMedium::ALL
        .into_iter()
        .map(|medium| (medium, default_cable_color(medium)))
        .collect()
}

/// Color RGBA opaco predeterminado para un medio de cable.
pub fn default_cable_color(medium: CableMedium) -> [u8; 4] {
    let [r, g, b] = match medium {
        CableMedium::UtpCat5e => [0x94, 0xa3, 0xb8],
        CableMedium::UtpCat6 => [0x3b, 0x82, 0xf6],
        CableMedium::UtpCat6a => [0x02, 0x84, 0xc7],
        CableMedium::FiberMultimode => [0x22, 0xd3, 0xee],
        CableMedium::FiberSinglemode => [0xfa, 0xcc, 0x15],
        CableMedium::DacTwinax => [0xf9, 0x73, 0x16],
        CableMedium::SerialConsole => [0x38, 0xbd, 0xf8],
    };
    [r, g, b, 0xff]
}

/// Preferencias persistentes; los campos ausentes se toleran por compatibilidad.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub iso_dir: Option<String>,
    #[serde(default)]
    pub recent_isos: Vec<String>,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default = "default_cable_colors")]
    pub cable_colors: HashMap<CableMedium, [u8; 4]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            iso_dir: None,
            recent_isos: Vec::new(),
            theme: default_theme(),
            accent: default_accent(),
            cable_colors: default_cable_colors(),
        }
    }
}

/// Valida un identificador de tema: minúsculas ASCII, dígitos, `-` o `_`,
/// empezando por letra o dígito y con un máximo de 48 caracteres. Los temas
/// personalizados comparten este formato para que no puedan escapar del
/// directorio `<home>/temas`.
pub fn validate_theme(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.is_empty() {
        bail!("indica un tema");
    }
    let mut chars = id.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if !first_ok
        || id.len() > 48
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        bail!("identificador de tema no válido: usa minúsculas, números, guiones o guion bajo (máx. 48)");
    }
    Ok(id.to_string())
}

/// Valida un color de acento en formato `#RRGGBB` (se normaliza a mayúsculas).
/// La cadena vacía significa «usar el acento predeterminado del tema».
pub fn validate_accent(raw: &str) -> Result<String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("color de acento no válido: usa el formato #RRGGBB");
    }
    Ok(format!("#{}", hex.to_ascii_uppercase()))
}

/// Entrada de ISO para el desplegable de la UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsoEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub exists: bool,
}

/// Resultado de listar las ISOs del directorio y las recientes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsoListing {
    pub iso_dir: Option<String>,
    pub isos: Vec<IsoEntry>,
    /// Imágenes de disco `*.qcow2` del mismo directorio (p. ej. Alpine Cloud).
    #[serde(default)]
    pub images: Vec<IsoEntry>,
    pub recent: Vec<IsoEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Carga `settings.json`; si no existe o está dañado devuelve los valores por
/// defecto. Sin `settings.json`, usa `<home>/recursos/isos` como directorio de
/// ISOs si existe (lo crea la biblioteca de recursos).
pub fn load(home: &Path) -> Settings {
    let path = home.join("settings.json");
    if let Some(settings) = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        return settings;
    }
    let mut settings = Settings::default();
    let default_isos = home.join(crate::resources::LIBRARY_DIR).join("isos");
    if default_isos.is_dir() {
        settings.iso_dir = Some(default_isos.to_string_lossy().to_string());
    }
    settings
}

/// Guarda `settings.json` de forma atómica (tmp + rename).
pub fn save(home: &Path, settings: &Settings) -> Result<()> {
    let path = home.join("settings.json");
    let tmp = home.join("settings.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(settings)?)
        .with_context(|| format!("escribiendo {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("renombrando {}", path.display()))?;
    Ok(())
}

/// Valida que `raw` sea un directorio absoluto, existente y legible; devuelve
/// su ruta canónica (resuelve symlinks y `..`).
pub fn validate_iso_dir(raw: &str) -> Result<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("indica un directorio");
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        bail!("el directorio debe ser una ruta absoluta");
    }
    if !path.exists() {
        bail!("el directorio no existe: {raw}");
    }
    if !path.is_dir() {
        bail!("no es un directorio: {raw}");
    }
    let canon = path
        .canonicalize()
        .with_context(|| format!("resolviendo {raw}"))?;
    fs::read_dir(&canon).with_context(|| format!("no se puede leer {}", canon.display()))?;
    Ok(canon)
}

/// Lista los archivos con una de las extensiones dadas (sin distinguir
/// mayúsculas) en `dir`, ordenados por nombre. Omite entradas ilegibles o que
/// no sean archivos regulares.
fn scan_ext(dir: &Path, exts: &[&str]) -> Vec<IsoEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let matches = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
            .unwrap_or(false);
        if !matches {
            continue;
        }
        let meta = match fs::metadata(&path) {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        out.push(IsoEntry {
            name,
            path: path.to_string_lossy().to_string(),
            size: meta.len(),
            exists: true,
        });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Lista las ISO (`*.iso`, sin distinguir mayúsculas) de un directorio,
/// ordenadas por nombre. Las entradas ilegibles o que no son archivos se omiten.
pub fn scan_dir(dir: &Path) -> Vec<IsoEntry> {
    scan_ext(dir, &["iso"])
}

/// Lista las imágenes de disco qcow2 (`*.qcow2`) de un directorio, ordenadas
/// por nombre. Se usan como disco base de VMs cloud (Alpine Cloud, etc.).
pub fn scan_images_dir(dir: &Path) -> Vec<IsoEntry> {
    scan_ext(dir, &["qcow2"])
}

/// Construye el listado que consume la UI combinando el directorio configurado
/// y las ISOs recientes, marcando las que ya no existen.
pub fn listing(settings: &Settings) -> IsoListing {
    let mut isos = Vec::new();
    let mut images = Vec::new();
    let mut error = None;
    if let Some(dir) = &settings.iso_dir {
        match validate_iso_dir(dir) {
            Ok(path) => {
                isos = scan_dir(&path);
                images = scan_images_dir(&path);
            }
            Err(err) => error = Some(err.to_string()),
        }
    }
    let recent = settings
        .recent_isos
        .iter()
        .map(|raw| {
            let p = Path::new(raw);
            let meta = fs::metadata(p).ok().filter(|m| m.is_file());
            IsoEntry {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| raw.clone()),
                path: raw.clone(),
                size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                exists: meta.is_some(),
            }
        })
        .collect();
    IsoListing {
        iso_dir: settings.iso_dir.clone(),
        isos,
        images,
        recent,
        error,
    }
}

/// Recuerda una ISO usada (para el desplegable de recientes).
pub fn remember_iso(settings: &mut Settings, path: &str) {
    let norm = Path::new(path)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string());
    settings.recent_isos.retain(|p| p != &norm);
    settings.recent_isos.insert(0, norm);
    settings.recent_isos.truncate(MAX_RECENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_dedups() {
        let mut s = Settings::default();
        remember_iso(&mut s, "/tmp/a.iso");
        remember_iso(&mut s, "/tmp/b.iso");
        remember_iso(&mut s, "/tmp/a.iso");
        assert_eq!(s.recent_isos.len(), 2);
        assert_eq!(s.recent_isos[0], "/tmp/a.iso");
    }

    #[test]
    fn lista_qcow2_del_directorio_de_isos() {
        let dir = std::env::temp_dir().join(format!("netlab-settings-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("alpine.qcow2"), b"QFI\xfb").unwrap();
        fs::write(dir.join("debian.iso"), b"iso").unwrap();
        fs::write(dir.join("notas.txt"), b"x").unwrap();
        let images = scan_images_dir(&dir);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].name, "alpine.qcow2");
        let s = Settings {
            iso_dir: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };
        let l = listing(&s);
        assert_eq!(l.isos.len(), 1);
        assert_eq!(l.images.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn valida_identificadores_de_tema_y_acentos() {
        assert_eq!(validate_theme(" dark ").unwrap(), "dark");
        assert_eq!(validate_theme("contrast-dark").unwrap(), "contrast-dark");
        assert_eq!(validate_theme("mi_tema-2").unwrap(), "mi_tema-2");
        for invalid in [
            "",
            "..",
            "../fuera",
            "Mayus",
            "con espacio",
            "a/b",
            &"a".repeat(49),
            "-empieza",
        ] {
            assert!(
                validate_theme(invalid).is_err(),
                "debe rechazar {invalid:?}"
            );
        }
        assert_eq!(validate_accent("").unwrap(), "");
        assert_eq!(validate_accent("#38bdf8").unwrap(), "#38BDF8");
        assert_eq!(validate_accent("a1B2c3").unwrap(), "#A1B2C3");
        for invalid in ["#", "#fff", "#12345g", "#1234567", "azul"] {
            assert!(
                validate_accent(invalid).is_err(),
                "debe rechazar {invalid:?}"
            );
        }
    }

    #[test]
    fn ajustes_antiguos_conservan_tema_y_acento_por_defecto() {
        let dir =
            std::env::temp_dir().join(format!("netlab-settings-theme-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("settings.json"),
            r#"{"iso_dir": null, "recent_isos": []}"#,
        )
        .unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded.theme, DEFAULT_THEME);
        assert_eq!(loaded.accent, DEFAULT_ACCENT);
        assert_eq!(
            loaded.cable_colors,
            default_cable_colors(),
            "los ajustes antiguos reciben los colores estándar"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn colores_de_cables_se_persisten_y_tienen_colores_estandar() {
        let mut settings = Settings::default();
        for (medium, expected) in [
            (CableMedium::UtpCat5e, [0x94, 0xa3, 0xb8, 0xff]),
            (CableMedium::UtpCat6, [0x3b, 0x82, 0xf6, 0xff]),
            (CableMedium::UtpCat6a, [0x02, 0x84, 0xc7, 0xff]),
            (CableMedium::FiberMultimode, [0x22, 0xd3, 0xee, 0xff]),
            (CableMedium::FiberSinglemode, [0xfa, 0xcc, 0x15, 0xff]),
            (CableMedium::DacTwinax, [0xf9, 0x73, 0x16, 0xff]),
            (CableMedium::SerialConsole, [0x38, 0xbd, 0xf8, 0xff]),
        ] {
            assert_eq!(settings.cable_colors[&medium], expected);
        }
        settings
            .cable_colors
            .insert(CableMedium::UtpCat6, [1, 2, 3, 128]);
        let encoded = serde_json::to_vec(&settings).unwrap();
        let decoded: Settings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.cable_colors[&CableMedium::UtpCat6], [1, 2, 3, 128]);
    }

    #[test]
    fn defaults_to_isos_dir_only_without_settings_file() {
        let dir = std::env::temp_dir().join(format!("netlab-settings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("recursos/isos")).unwrap();
        let expected = dir.join("recursos/isos").to_string_lossy().to_string();
        assert_eq!(load(&dir).iso_dir.as_deref(), Some(expected.as_str()));

        // Un settings.json existente manda aunque no tenga iso_dir.
        fs::write(
            dir.join("settings.json"),
            r#"{"iso_dir": null, "recent_isos": []}"#,
        )
        .unwrap();
        assert_eq!(load(&dir).iso_dir, None);
        let _ = fs::remove_dir_all(&dir);
    }
}

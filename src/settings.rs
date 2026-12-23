//! Ajustes persistentes del usuario (`<home>/settings.json`).
//!
//! Solo guarda preferencias no sensibles: el directorio de ISOs configurado,
//! las últimas ISOs usadas y el acento visual del frontend nativo. La
//! escritura es atómica (tmp + rename).
//!
//! Nota de Rust: `serde` convierte entre las structs y JSON mediante
//! `Serialize`/`Deserialize`; `#[serde(default)]` permite que un campo ausente
//! en JSON use el valor por defecto en lugar de fallar al leer.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

/// Acentos visuales admitidos para el frontend nativo (`ui_accent`).
///
/// El valor por defecto es `neutral`; cualquier otro nombre se rechaza al
/// guardar desde `POST /api/settings`.
pub const UI_ACCENTS: [&str; 6] = ["neutral", "blue", "teal", "green", "violet", "amber"];

/// Preferencias persistentes; los campos ausentes se toleran por compatibilidad.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Settings {
    #[serde(default)]
    pub iso_dir: Option<String>,
    #[serde(default)]
    pub recent_isos: Vec<String>,
    /// Acento visual del frontend nativo (`neutral`, `blue`, …); `None` equivale
    /// a `neutral`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_accent: Option<String>,
}

/// Valida y normaliza un nombre de acento visual. Devuelve el identificador
/// canónico en minúsculas o un error legible en español.
pub fn validate_ui_accent(raw: &str) -> Result<String> {
    let value = raw.trim().to_ascii_lowercase();
    if UI_ACCENTS.contains(&value.as_str()) {
        Ok(value)
    } else {
        bail!(
            "acento visual no válido: {raw} (usa uno de: {})",
            UI_ACCENTS.join(", ")
        )
    }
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
/// defecto. Sin `settings.json`, usa `<home>/isos` como directorio de ISOs si
/// existe (lo crea el instalador en modo servicio).
///
/// Es tolerante a fallos a propósito: un archivo corrupto no debe impedir
/// arrancar; `.ok()` convierte `Result` en `Option` y `and_then` encadena la
/// lectura con el parseo JSON, devolviendo `None` si cualquier paso falla.
pub fn load(home: &Path) -> Settings {
    let path = home.join("settings.json");
    if let Some(settings) = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        return settings;
    }
    let mut settings = Settings::default();
    let default_isos = home.join("isos");
    if default_isos.is_dir() {
        settings.iso_dir = Some(default_isos.to_string_lossy().to_string());
    }
    settings
}

/// Guarda `settings.json` de forma atómica (tmp + rename).
///
/// Escribe primero el temporal y lo renombra al final para no dejar nunca el
/// archivo real a medias si el proceso se interrumpe. Devuelve error con
/// contexto si falla la escritura o el renombrado.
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
///
/// Devuelve error con mensaje en español si alguna comprobación falla. Leer el
/// directorio al final verifica además que el usuario tiene permiso de lectura.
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
    // `canonicalize` resuelve symlinks y `..`; sobre esa ruta se comprueba que
    // se puede listar el contenido.
    let canon = path
        .canonicalize()
        .with_context(|| format!("resolviendo {raw}"))?;
    fs::read_dir(&canon).with_context(|| format!("no se puede leer {}", canon.display()))?;
    Ok(canon)
}

/// Lista los archivos con una de las extensiones dadas (sin distinguir
/// mayúsculas) en `dir`, ordenados por nombre. Omite entradas ilegibles o que
/// no sean archivos regulares.
///
/// `let Ok(rd) = ... else { return out; }` es un «let-else»: si el resultado no
/// coincide con `Ok`, sale devolviendo una lista vacía. `flatten()` sobre el
/// iterador descarta las entradas individuales ilegibles sin abortar el resto.
fn scan_ext(dir: &Path, exts: &[&str]) -> Vec<IsoEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        // Compara la extensión contra la lista permitida sin mayúsculas/minúsculas.
        let matches = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
            .unwrap_or(false);
        if !matches {
            continue;
        }
        // `metadata` sigue symlinks; solo se aceptan archivos regulares.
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
///
/// Si el directorio configurado falla en [`validate_iso_dir`], el error se
/// guarda en `error` para que la UI lo muestre y se devuelve el resto vacío.
/// Las recientes se comprueban una a una: `exists` y `size` salen de
/// `fs::metadata`; si el archivo falta, `exists` es `false` y `size` es 0.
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
            // `filter` conserva el metadata solo si es un archivo regular.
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
///
/// Normaliza la ruta con `canonicalize` (si falla, conserva la original), quita
/// duplicados, coloca la más reciente al principio y recorta a [`MAX_RECENT`].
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
    fn valida_acentos_visuales() {
        for accent in UI_ACCENTS {
            assert_eq!(validate_ui_accent(accent).unwrap(), accent);
        }
        assert_eq!(validate_ui_accent("  Violet ").unwrap(), "violet");
        assert!(validate_ui_accent("rosa").is_err());
        assert!(validate_ui_accent("").is_err());
    }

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
            recent_isos: Vec::new(),
            ui_accent: None,
        };
        let l = listing(&s);
        assert_eq!(l.isos.len(), 1);
        assert_eq!(l.images.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn defaults_to_isos_dir_only_without_settings_file() {
        let dir = std::env::temp_dir().join(format!("netlab-settings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("isos")).unwrap();
        let expected = dir.join("isos").to_string_lossy().to_string();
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

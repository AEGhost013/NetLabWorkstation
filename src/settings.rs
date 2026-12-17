use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Settings {
    #[serde(default)]
    pub iso_dir: Option<String>,
    #[serde(default)]
    pub recent_isos: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsoEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IsoListing {
    pub iso_dir: Option<String>,
    pub isos: Vec<IsoEntry>,
    pub recent: Vec<IsoEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn load(home: &Path) -> Settings {
    let path = home.join("settings.json");
    fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(home: &Path, settings: &Settings) -> Result<()> {
    let path = home.join("settings.json");
    let tmp = home.join("settings.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(settings)?)
        .with_context(|| format!("escribiendo {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("renombrando {}", path.display()))?;
    Ok(())
}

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

pub fn scan_dir(dir: &Path) -> Vec<IsoEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_iso = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("iso"))
            .unwrap_or(false);
        if !is_iso {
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
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn listing(settings: &Settings) -> IsoListing {
    let mut isos = Vec::new();
    let mut error = None;
    if let Some(dir) = &settings.iso_dir {
        match validate_iso_dir(dir) {
            Ok(path) => isos = scan_dir(&path),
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
}

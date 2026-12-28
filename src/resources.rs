//! Biblioteca local de recursos del usuario (`<home>/recursos`).
//!
//! Organiza ISOs, discos qcow2 y topologías exportadas en subcarpetas
//! (`isos/`, `discos/`, `topologias/`, `presupuestos/` y `planos/`) y ofrece operaciones de explorador
//! (listar, árbol de carpetas, crear, renombrar, mover, copiar, eliminar y
//! escribir JSON) confinadas a esa raíz.
//!
//! # Seguridad
//!
//! - Todas las rutas de entrada son relativas a la raíz de la biblioteca y se
//!   validan componente a componente: sin `..`, sin rutas absolutas, sin
//!   componentes vacíos, sin nombres ocultos ni caracteres de control.
//! - Se rechazan enlaces simbólicos y se comprueba que la ruta resuelta quede
//!   dentro de la raíz canónica.
//! - Las carpetas de categoría de primer nivel (`isos`, `discos`, `topologias`, `presupuestos`, `planos`)
//!   no se pueden renombrar, mover ni eliminar; las operaciones de escritura
//!   fallan si el destino ya existe salvo que se pida sobrescribir.
//!
//! Los métodos son síncronos y bloqueantes; los llamadores asíncronos deben
//! ejecutarlos dentro de `spawn_blocking`. Los errores son mensajes en español
//! aptos para devolver en la API (400/404 según corresponda).

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Nombre de la carpeta raíz de la biblioteca dentro de `<home>`.
pub const LIBRARY_DIR: &str = "recursos";
/// Carpetas de primer nivel creadas y protegidas al iniciar la biblioteca.
pub const CATEGORIES: [&str; 5] = ["isos", "discos", "topologias", "presupuestos", "planos"];
/// Extensiones admitidas al subir o nombrar archivos en la biblioteca.
const RESOURCE_EXTS: [&str; 7] = ["iso", "img", "qcow2", "json", "csv", "md", "svg"];
/// Profundidad máxima del árbol de carpetas de la barra lateral.
const TREE_MAX_DEPTH: usize = 6;
/// Número máximo de carpetas en el árbol (evita respuestas enormes).
const TREE_MAX_NODES: usize = 1000;
/// Longitud máxima de un nombre de archivo o carpeta.
const MAX_NAME_LEN: usize = 120;
/// Longitud máxima de una ruta relativa.
const MAX_REL_LEN: usize = 512;
/// Profundidad máxima de una ruta relativa.
const MAX_REL_DEPTH: usize = 16;

/// Tipo de entrada mostrado por el explorador.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Dir,
    Iso,
    Qcow2,
    Img,
    Topology,
    Budget,
    Plan,
    Other,
}

/// Entrada de un directorio de la biblioteca.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceEntry {
    pub name: String,
    /// Ruta relativa a la raíz de la biblioteca, separada por `/`.
    pub path: String,
    pub kind: ResourceKind,
    pub size: u64,
    /// Marca de tiempo de modificación en segundos UNIX (0 si no se pudo leer).
    pub modified: u64,
}

/// Listado de un directorio de la biblioteca.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceListing {
    /// Ruta absoluta de la raíz de la biblioteca.
    pub root: String,
    /// Ruta relativa del directorio listado (`""` es la raíz).
    pub current: String,
    /// Ruta absoluta del directorio listado.
    pub absolute: String,
    /// Ruta relativa del directorio padre (`None` en la raíz).
    pub parent: Option<String>,
    pub entries: Vec<ResourceEntry>,
}

/// Nodo de la barra lateral del explorador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceNode {
    pub name: String,
    pub path: String,
    pub children: Vec<ResourceNode>,
}

/// Raíz canónica de la biblioteca y operaciones confinadas a ella.
#[derive(Debug, Clone)]
pub struct ResourceLibrary {
    root: PathBuf,
}

impl ResourceLibrary {
    /// Crea `<home>/recursos` y las carpetas de categoría si faltan y
    /// devuelve la biblioteca con la raíz canónica. Falla si la raíz o alguna
    /// categoría es un enlace simbólico o no es un directorio.
    pub fn new(home: &Path) -> Result<Self> {
        let root = home.join(LIBRARY_DIR);
        fs::create_dir_all(&root).with_context(|| format!("creando {}", root.display()))?;
        let meta = fs::symlink_metadata(&root)
            .with_context(|| format!("inspeccionando {}", root.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            bail!(
                "la biblioteca de recursos {} no es un directorio válido",
                root.display()
            );
        }
        let canon = root
            .canonicalize()
            .with_context(|| format!("resolviendo {}", root.display()))?;
        for category in CATEGORIES {
            let dir = canon.join(category);
            match fs::symlink_metadata(&dir) {
                Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                    bail!(
                        "la carpeta de recursos {} no es un directorio válido",
                        dir.display()
                    )
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&dir).with_context(|| format!("creando {}", dir.display()))?;
                }
                Err(err) => {
                    return Err(err).with_context(|| format!("inspeccionando {}", dir.display()))
                }
            }
        }
        Ok(Self { root: canon })
    }

    /// Ruta por defecto del directorio de ISOs (`<home>/recursos/isos`).
    pub fn isos_dir(&self) -> PathBuf {
        self.root.join("isos")
    }

    /// Devuelve los metadatos de una entrada existente (archivo o carpeta).
    pub fn stat(&self, rel: &str) -> Result<ResourceEntry> {
        let rel = normalize_rel(rel)?;
        if rel.is_empty() {
            bail!("indica una entrada de la biblioteca");
        }
        let path = self.existing_checked(&rel)?;
        entry_from_path(&path, &rel, &entry_name(&rel))
    }

    /// Lista el contenido de un directorio relativo (`""` para la raíz).
    /// Omite entradas ocultas y enlaces simbólicos; ordena carpetas primero y
    /// luego por nombre sin distinguir mayúsculas.
    pub fn list(&self, rel: &str) -> Result<ResourceListing> {
        let rel = normalize_rel(rel)?;
        let dir = self.existing_checked(&rel)?;
        let meta = fs::symlink_metadata(&dir)
            .with_context(|| format!("inspeccionando {}", dir.display()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            if meta.file_type().is_symlink() {
                bail!("no se admiten enlaces simbólicos en la biblioteca");
            }
            bail!("la ruta no es un directorio: {}", display_rel(&rel));
        }
        let mut entries = Vec::new();
        let rd = fs::read_dir(&dir).with_context(|| format!("leyendo {}", dir.display()))?;
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let entry_rel = join_rel(&rel, &name);
            if file_type.is_dir() {
                let modified = item
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                entries.push(ResourceEntry {
                    name,
                    path: entry_rel,
                    kind: ResourceKind::Dir,
                    size: 0,
                    modified,
                });
            } else if file_type.is_file() {
                let Ok(meta) = item.metadata() else {
                    continue;
                };
                entries.push(ResourceEntry {
                    kind: classify_path(&entry_rel, &name),
                    name,
                    path: entry_rel,
                    size: meta.len(),
                    modified: meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                });
            }
        }
        entries.sort_by(|a, b| {
            let a_dir = a.kind == ResourceKind::Dir;
            let b_dir = b.kind == ResourceKind::Dir;
            b_dir
                .cmp(&a_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(ResourceListing {
            root: self.root.to_string_lossy().to_string(),
            current: rel.clone(),
            absolute: dir.to_string_lossy().to_string(),
            parent: parent_rel(&rel),
            entries,
        })
    }

    /// Devuelve el árbol de carpetas de la biblioteca (sin archivos) hasta una
    /// profundidad y número de nodos acotados. Las categorías de primer nivel
    /// aparecen aunque estén vacías.
    pub fn tree(&self) -> Vec<ResourceNode> {
        let mut budget = TREE_MAX_NODES;
        self.tree_children(&self.root, "", 0, &mut budget)
    }

    fn tree_children(
        &self,
        dir: &Path,
        rel: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Vec<ResourceNode> {
        if depth >= TREE_MAX_DEPTH || *budget == 0 {
            return Vec::new();
        }
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();
        for item in rd.flatten() {
            if *budget == 0 {
                break;
            }
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(ft) = item.file_type() else {
                continue;
            };
            if ft.is_dir() && !ft.is_symlink() {
                dirs.push((name, item.path()));
            }
        }
        dirs.sort_by(|a, b| {
            a.0.to_lowercase()
                .cmp(&b.0.to_lowercase())
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut nodes = Vec::new();
        for (name, path) in dirs {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            let child_rel = join_rel(rel, &name);
            let children = self.tree_children(&path, &child_rel, depth + 1, budget);
            nodes.push(ResourceNode {
                name,
                path: child_rel,
                children,
            });
        }
        nodes
    }

    /// Crea una carpeta `name` dentro de `parent_rel`.
    pub fn create_dir(&self, parent_rel: &str, name: &str) -> Result<ResourceEntry> {
        let parent_rel = normalize_rel(parent_rel)?;
        let name = validate_entry_name(name)?;
        let parent = self.existing_checked(&parent_rel)?;
        require_dir(&parent)?;
        let target = parent.join(&name);
        if path_exists(&target)? {
            bail!("ya existe «{name}» en {}", display_rel(&parent_rel));
        }
        fs::create_dir(&target).with_context(|| format!("creando carpeta {name}"))?;
        entry_from_path(&target, &join_rel(&parent_rel, &name), &name)
    }

    /// Renombra una entrada dentro de su mismo directorio. No permite tocar
    /// las carpetas de categoría de primer nivel.
    pub fn rename(&self, rel: &str, new_name: &str) -> Result<ResourceEntry> {
        let rel = normalize_rel(rel)?;
        ensure_mutable(&rel, "renombrar")?;
        let new_name = validate_entry_name(new_name)?;
        let path = self.existing_checked(&rel)?;
        let parent_rel = parent_rel(&rel).unwrap_or_default();
        let parent = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("ruta de origen inválida"))?;
        let target = parent.join(&new_name);
        let target_rel = join_rel(&parent_rel, &new_name);
        if target_rel == rel {
            return entry_from_path(&path, &rel, &entry_name(&rel));
        }
        if path_exists(&target)? {
            bail!("ya existe «{new_name}» en {}", display_rel(&parent_rel));
        }
        fs::rename(&path, &target).with_context(|| format!("renombrando a {new_name}"))?;
        entry_from_path(&target, &target_rel, &new_name)
    }

    /// Mueve una entrada a otra carpeta de la biblioteca conservando su nombre.
    /// No permite mover carpetas dentro de sí mismas ni tocar categorías raíz.
    pub fn move_entry(&self, from: &str, to_dir: &str) -> Result<ResourceEntry> {
        let from = normalize_rel(from)?;
        let to_dir = normalize_rel(to_dir)?;
        ensure_mutable(&from, "mover")?;
        let src = self.existing_checked(&from)?;
        let dest_dir = self.existing_checked(&to_dir)?;
        require_dir(&dest_dir)?;
        let name = entry_name(&from);
        let target_rel = join_rel(&to_dir, &name);
        if target_rel == from {
            bail!("el destino es la misma ubicación");
        }
        let src_meta = fs::symlink_metadata(&src)
            .with_context(|| format!("inspeccionando {}", src.display()))?;
        if src_meta.is_dir() && (to_dir == from || to_dir.starts_with(&format!("{from}/"))) {
            bail!("no se puede mover una carpeta dentro de sí misma");
        }
        let target = dest_dir.join(&name);
        if path_exists(&target)? {
            bail!("ya existe «{name}» en {}", display_rel(&to_dir));
        }
        fs::rename(&src, &target).with_context(|| {
            format!("moviendo {} a {}", display_rel(&from), display_rel(&to_dir))
        })?;
        entry_from_path(&target, &target_rel, &name)
    }

    /// Copia una entrada (archivo o carpeta recursiva) a otra carpeta de la
    /// biblioteca conservando su nombre. Falla si el destino ya existe o si se
    /// intenta copiar una carpeta dentro de sí misma.
    pub fn copy_entry(&self, from: &str, to_dir: &str) -> Result<ResourceEntry> {
        let from = normalize_rel(from)?;
        let to_dir = normalize_rel(to_dir)?;
        if from.is_empty() {
            bail!("no se puede copiar la raíz de la biblioteca");
        }
        let src = self.existing_checked(&from)?;
        let dest_dir = self.existing_checked(&to_dir)?;
        require_dir(&dest_dir)?;
        if to_dir == from || to_dir.starts_with(&format!("{from}/")) {
            let meta = fs::symlink_metadata(&src)?;
            if meta.is_dir() {
                bail!("no se puede copiar una carpeta dentro de sí misma");
            }
        }
        let name = entry_name(&from);
        let target_rel = join_rel(&to_dir, &name);
        if target_rel == from {
            bail!("el destino es la misma ubicación");
        }
        let target = dest_dir.join(&name);
        if path_exists(&target)? {
            bail!("ya existe «{name}» en {}", display_rel(&to_dir));
        }
        let meta = fs::symlink_metadata(&src)
            .with_context(|| format!("inspeccionando {}", src.display()))?;
        if meta.file_type().is_symlink() {
            bail!("no se admiten enlaces simbólicos en la biblioteca");
        }
        if meta.is_dir() {
            copy_dir_recursive(&src, &target)?;
        } else if meta.is_file() {
            fs::copy(&src, &target)
                .with_context(|| format!("copiando {} a {}", src.display(), target.display()))?;
        } else {
            bail!("tipo de archivo no soportado para copiar");
        }
        entry_from_path(&target, &target_rel, &name)
    }

    /// Elimina un archivo o carpeta (recursiva) de la biblioteca. Protege la
    /// raíz y las carpetas de categoría, y no sigue enlaces simbólicos.
    pub fn delete(&self, rel: &str) -> Result<()> {
        let rel = normalize_rel(rel)?;
        ensure_mutable(&rel, "eliminar")?;
        let path = self.existing_checked(&rel)?;
        let meta = fs::symlink_metadata(&path)
            .with_context(|| format!("inspeccionando {}", path.display()))?;
        if meta.file_type().is_symlink() {
            bail!("no se admiten enlaces simbólicos en la biblioteca");
        }
        if meta.is_dir() {
            fs::remove_dir_all(&path)
                .with_context(|| format!("eliminando carpeta {}", display_rel(&rel)))?;
        } else if meta.is_file() {
            fs::remove_file(&path)
                .with_context(|| format!("eliminando archivo {}", display_rel(&rel)))?;
        } else {
            bail!("tipo de entrada no soportada para eliminar");
        }
        Ok(())
    }

    /// Escribe un texto UTF-8 (`.csv` o `.md`) en `rel` de forma atómica.
    ///
    /// Aplica las mismas protecciones de ruta, extensión, enlaces simbólicos
    /// y sobrescritura que [`Self::write_json`]. Los presupuestos y demás
    /// documentos de texto se guardan dentro de la biblioteca sin tocar el
    /// sistema de archivos fuera de ella.
    pub fn write_text(&self, rel: &str, content: &str, overwrite: bool) -> Result<ResourceEntry> {
        let rel = normalize_rel(rel)?;
        if rel.is_empty() {
            bail!("indica la ruta del archivo de texto");
        }
        let name = entry_name(&rel);
        validate_file_name(&name)?;
        let lower = name.to_ascii_lowercase();
        if !(lower.ends_with(".csv") || lower.ends_with(".md") || lower.ends_with(".svg")) {
            bail!("el archivo de texto debe tener extensión .csv, .md o .svg");
        }
        let parent_rel = parent_rel(&rel).unwrap_or_default();
        let parent = self.existing_checked(&parent_rel)?;
        require_dir(&parent)?;
        let target = parent.join(&name);
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                bail!("no se admiten enlaces simbólicos en la biblioteca");
            }
            if meta.is_dir() {
                bail!("ya existe una carpeta llamada «{name}»");
            }
            if !overwrite {
                bail!("ya existe «{name}» en {}", display_rel(&parent_rel));
            }
        }
        let tmp = parent.join(format!(".{name}.write"));
        if let Err(err) = fs::write(&tmp, content.as_bytes()) {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("escribiendo temporal para {name}"));
        }
        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("guardando {name}"));
        }
        entry_from_path(&target, &rel, &name)
    }

    /// Resuelve un archivo existente de la biblioteca para descargarlo o
    /// usarlo como recurso. Rechaza directorios y enlaces simbólicos.
    pub fn resolve_file(&self, rel: &str) -> Result<PathBuf> {
        let rel = normalize_rel(rel)?;
        if rel.is_empty() {
            bail!("indica un archivo de la biblioteca");
        }
        let path = self.existing_checked(&rel)?;
        let meta = fs::symlink_metadata(&path)
            .with_context(|| format!("inspeccionando {}", path.display()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            bail!("la ruta no es un archivo válido: {}", display_rel(&rel));
        }
        Ok(path)
    }

    /// Comprueba que `dir_rel` existe y es un directorio de la biblioteca;
    /// devuelve su ruta absoluta.
    pub fn upload_target_dir(&self, dir_rel: &str) -> Result<PathBuf> {
        let dir_rel = normalize_rel(dir_rel)?;
        let dir = self.existing_checked(&dir_rel)?;
        require_dir(&dir)?;
        Ok(dir)
    }

    /// Resuelve la carpeta destino efectiva de una subida y su ruta absoluta.
    /// Valida que `dir_rel` exista aunque el archivo se redirija de categoría;
    /// devuelve `(ruta_rel_destino, ruta_absoluta_destino)`.
    pub fn upload_dest_dir(&self, dir_rel: &str, name: &str) -> Result<(String, PathBuf)> {
        let dir_rel = normalize_rel(dir_rel)?;
        self.upload_target_dir(&dir_rel)?;
        let dest_rel = upload_dest_rel(&dir_rel, name)?;
        let dest = self.upload_target_dir(&dest_rel)?;
        Ok((dest_rel, dest))
    }

    /// Escribe un JSON en `rel` de forma atómica (temporal + rename).
    /// `overwrite` permite reemplazar un archivo existente; si no, falla.
    pub fn write_json(
        &self,
        rel: &str,
        value: &serde_json::Value,
        overwrite: bool,
    ) -> Result<ResourceEntry> {
        let rel = normalize_rel(rel)?;
        if rel.is_empty() {
            bail!("indica la ruta del archivo JSON");
        }
        let name = entry_name(&rel);
        validate_file_name(&name)?;
        if !name.to_ascii_lowercase().ends_with(".json") {
            bail!("el archivo debe tener extensión .json");
        }
        let parent_rel = parent_rel(&rel).unwrap_or_default();
        let parent = self.existing_checked(&parent_rel)?;
        require_dir(&parent)?;
        let target = parent.join(&name);
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                bail!("no se admiten enlaces simbólicos en la biblioteca");
            }
            if meta.is_dir() {
                bail!("ya existe una carpeta llamada «{name}»");
            }
            if !overwrite {
                bail!("ya existe «{name}» en {}", display_rel(&parent_rel));
            }
        }
        let tmp = parent.join(format!(".{name}.write"));
        let bytes = serde_json::to_vec_pretty(value)?;
        if let Err(err) = fs::write(&tmp, bytes) {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("escribiendo temporal para {name}"));
        }
        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("guardando {name}"));
        }
        entry_from_path(&target, &rel, &name)
    }

    /// Resuelve `rel` verificando componente a componente que ninguna parte sea
    /// un enlace simbólico y que el resultado quede dentro de la raíz.
    fn existing_checked(&self, rel: &str) -> Result<PathBuf> {
        let mut current = self.root.clone();
        if rel.is_empty() {
            return Ok(current);
        }
        for (idx, comp) in rel.split('/').enumerate() {
            current.push(comp);
            let meta = fs::symlink_metadata(&current).map_err(|err| {
                if err.kind() == std::io::ErrorKind::NotFound {
                    anyhow::anyhow!("no encontrado: {}", display_rel(rel))
                } else {
                    anyhow::anyhow!("inspeccionando {}: {err}", current.display())
                }
            })?;
            if meta.file_type().is_symlink() {
                bail!("no se admiten enlaces simbólicos en la biblioteca");
            }
            let last = idx + 1 == rel.split('/').count();
            if !last && !meta.is_dir() {
                bail!("ruta inválida: {}", display_rel(rel));
            }
        }
        let canon = current
            .canonicalize()
            .with_context(|| format!("resolviendo {}", current.display()))?;
        if !canon.starts_with(&self.root) {
            bail!("la ruta escapa de la biblioteca de recursos");
        }
        Ok(canon)
    }
}

/// Normaliza y valida una ruta relativa a la biblioteca. Devuelve `""` para la
/// raíz. Rechaza rutas absolutas, `..`, componentes ocultos, vacíos, barras
/// invertidas, caracteres de control y excesos de longitud/profundidad.
pub fn normalize_rel(raw: &str) -> Result<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "/" {
        return Ok(String::new());
    }
    if raw.len() > MAX_REL_LEN {
        bail!("ruta de recurso demasiado larga");
    }
    if raw.starts_with('/') || raw.contains('\\') || raw.contains('\0') {
        bail!("ruta de recurso inválida: {raw}");
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        if part.is_empty() {
            bail!("ruta de recurso inválida: {raw}");
        }
        if part == "." || part == ".." || part.starts_with('.') {
            bail!("ruta de recurso inválida: {raw}");
        }
        if part
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
        {
            bail!("ruta de recurso inválida: {raw}");
        }
        if part.len() > MAX_NAME_LEN {
            bail!("nombre de recurso demasiado largo");
        }
        parts.push(part);
    }
    if parts.len() > MAX_REL_DEPTH {
        bail!("ruta de recurso demasiado profunda");
    }
    Ok(parts.join("/"))
}

/// Valida el nombre de una carpeta o archivo (sin separadores). Los nombres
/// que empiezan por punto, contienen `..` o caracteres de control se rechazan.
pub fn validate_entry_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() {
        bail!("indica un nombre");
    }
    if name.len() > MAX_NAME_LEN {
        bail!("el nombre es demasiado largo (máximo {MAX_NAME_LEN} caracteres)");
    }
    if name == "." || name == ".." || name.starts_with('.') {
        bail!("nombre inválido: no puede empezar por punto ni ser «.»/«..»");
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        bail!("nombre inválido: no puede contener rutas ni «..»");
    }
    if name.chars().any(|c| c.is_control() || c == '\0') {
        bail!("nombre inválido: contiene caracteres de control");
    }
    Ok(name.to_string())
}

/// Valida un nombre de archivo admitido en la biblioteca (extensión `.iso`,
/// `.img`, `.qcow2`, `.json`, `.csv` o `.md`).
pub fn validate_file_name(raw: &str) -> Result<String> {
    let name = validate_entry_name(raw)?;
    let ext = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !RESOURCE_EXTS.iter().any(|allowed| *allowed == ext) {
        bail!("extensión no admitida (usa .iso, .img, .qcow2, .json, .csv, .md o .svg)");
    }
    Ok(name)
}

/// Carpeta de categoría que corresponde a un archivo según su extensión:
/// `.iso`/`.img` → `isos`, `.qcow2` → `discos`, `.json` → `topologias` y
/// `.csv`/`.md` → `presupuestos`.
/// Devuelve `None` para extensiones desconocidas.
pub fn category_for_file(name: &str) -> Option<&'static str> {
    match Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "iso" | "img" => Some("isos"),
        "qcow2" => Some("discos"),
        "json" => Some("topologias"),
        "csv" | "md" => Some("presupuestos"),
        "svg" => Some("planos"),
        _ => None,
    }
}

/// Calcula la carpeta destino de una subida dentro de la biblioteca: si
/// `dir_rel` ya es la categoría del archivo o una subcarpeta suya conserva esa
/// ruta; en caso contrario (raíz, otra categoría o carpeta ajena) devuelve la
/// raíz de la categoría que corresponde al archivo.
pub fn upload_dest_rel(dir_rel: &str, name: &str) -> Result<String> {
    let dir_rel = normalize_rel(dir_rel)?;
    let Some(category) = category_for_file(name) else {
        return Ok(dir_rel);
    };
    if dir_rel == category || dir_rel.starts_with(&format!("{category}/")) {
        Ok(dir_rel)
    } else {
        Ok(category.to_string())
    }
}

/// Clasifica un archivo por extensión y carpeta: los JSON dentro de
/// `presupuestos/` son presupuestos y no topologías.
pub fn classify_path(rel: &str, name: &str) -> ResourceKind {
    let parent = parent_rel(rel).unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    if parent == "planos" || parent.starts_with("planos/") {
        return ResourceKind::Plan;
    }
    if lower.ends_with(".json") && (parent == "presupuestos" || parent.starts_with("presupuestos/"))
    {
        return ResourceKind::Budget;
    }
    classify_name(name)
}

/// Clasifica un archivo por su extensión.
pub fn classify_name(name: &str) -> ResourceKind {
    match Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "iso" => ResourceKind::Iso,
        "qcow2" => ResourceKind::Qcow2,
        "img" => ResourceKind::Img,
        "json" => ResourceKind::Topology,
        "csv" | "md" => ResourceKind::Budget,
        "svg" => ResourceKind::Plan,
        _ => ResourceKind::Other,
    }
}

fn display_rel(rel: &str) -> String {
    if rel.is_empty() {
        "la raíz de la biblioteca".to_string()
    } else {
        format!("«{rel}»")
    }
}

fn join_rel(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

fn parent_rel(rel: &str) -> Option<String> {
    if rel.is_empty() {
        None
    } else {
        Some(match rel.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None => String::new(),
        })
    }
}

fn entry_name(rel: &str) -> String {
    rel.rsplit('/').next().unwrap_or(rel).to_string()
}

fn require_dir(path: &Path) -> Result<()> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("inspeccionando {}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("no se admiten enlaces simbólicos en la biblioteca");
    }
    if !meta.is_dir() {
        bail!("la ruta no es un directorio");
    }
    Ok(())
}

fn path_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(anyhow::anyhow!("inspeccionando {}: {err}", path.display())),
    }
}

fn entry_from_path(path: &Path, rel: &str, name: &str) -> Result<ResourceEntry> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("inspeccionando {}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!("no se admiten enlaces simbólicos en la biblioteca");
    }
    let kind = if meta.is_dir() {
        ResourceKind::Dir
    } else {
        classify_path(rel, name)
    };
    Ok(ResourceEntry {
        name: name.to_string(),
        path: rel.to_string(),
        kind,
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0),
    })
}

fn ensure_mutable(rel: &str, action: &str) -> Result<()> {
    if rel.is_empty() {
        bail!("no se puede {action} la raíz de la biblioteca");
    }
    if !rel.contains('/') && CATEGORIES.contains(&rel) {
        bail!("no se puede {action} la carpeta base «{rel}» de la biblioteca");
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir(dst).with_context(|| format!("creando carpeta {}", dst.display()))?;
    let rd = fs::read_dir(src).with_context(|| format!("leyendo {}", src.display()))?;
    for item in rd {
        let item = item.with_context(|| format!("leyendo {}", src.display()))?;
        let ft = item
            .file_type()
            .with_context(|| format!("inspeccionando {}", item.path().display()))?;
        if ft.is_symlink() {
            bail!("no se admiten enlaces simbólicos en la biblioteca");
        }
        let target = dst.join(item.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&item.path(), &target)?;
        } else if ft.is_file() {
            fs::copy(item.path(), &target).with_context(|| {
                format!("copiando {} a {}", item.path().display(), target.display())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!(
            "netlab-resources-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    fn library(tag: &str) -> (PathBuf, ResourceLibrary) {
        let home = temp_home(tag);
        let lib = ResourceLibrary::new(&home).unwrap();
        (home, lib)
    }

    #[test]
    fn crea_raiz_y_categorias() {
        let (home, lib) = library("crear");
        for cat in CATEGORIES {
            assert!(home.join("recursos").join(cat).is_dir());
            assert!(lib.isos_dir().ends_with(Path::new("recursos/isos")));
        }
        assert_eq!(lib.list("").unwrap().current, "");
        assert_eq!(lib.list("").unwrap().entries.len(), 5);
        let names: Vec<String> = lib
            .list("")
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            vec!["discos", "isos", "planos", "presupuestos", "topologias"]
        );
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn normaliza_y_rechaza_rutas_inseguras() {
        assert_eq!(normalize_rel("").unwrap(), "");
        assert_eq!(normalize_rel("/").unwrap(), "");
        assert_eq!(normalize_rel("isos/sub").unwrap(), "isos/sub");
        for bad in [
            "../fuera",
            "isos/../discos",
            "/etc/passwd",
            "isos//sub",
            "isos/",
            "isos\\sub",
            ".oculto",
            "isos/.oculto",
            "isos/a\0b",
        ] {
            assert!(normalize_rel(bad).is_err(), "debe rechazar {bad:?}");
        }
        assert!(normalize_rel(&"a/".repeat(20)).is_err());
        assert!(validate_entry_name("").is_err());
        assert!(validate_entry_name(".x").is_err());
        assert!(validate_entry_name("a..b").is_err());
        assert!(validate_entry_name("a/b").is_err());
        assert!(validate_entry_name("carpeta válida").is_ok());
        assert!(validate_file_name("script.sh").is_err());
        assert!(validate_file_name("debian.ISO").is_ok());
        assert!(validate_file_name("base.qcow2").is_ok());
        assert!(validate_file_name("lab.json").is_ok());
        assert_eq!(classify_name("alpine.qcow2"), ResourceKind::Qcow2);
        assert_eq!(classify_name("alpine.ISO"), ResourceKind::Iso);
        assert_eq!(classify_name("notas.txt"), ResourceKind::Other);
        assert_eq!(
            classify_path("presupuestos/red.json", "red.json"),
            ResourceKind::Budget
        );
        assert_eq!(
            classify_path("topologias/lab.json", "lab.json"),
            ResourceKind::Topology
        );
    }

    #[test]
    fn reubica_subidas_en_la_categoria_correcta() {
        assert_eq!(category_for_file("debian.ISO"), Some("isos"));
        assert_eq!(category_for_file("alpine.img"), Some("isos"));
        assert_eq!(category_for_file("base.qcow2"), Some("discos"));
        assert_eq!(category_for_file("lab.json"), Some("topologias"));
        assert_eq!(category_for_file("presupuesto.csv"), Some("presupuestos"));
        assert_eq!(category_for_file("presupuesto.md"), Some("presupuestos"));
        assert_eq!(category_for_file("notas.txt"), None);

        // Raíz, otra categoría o carpeta ajena se redirigen a la categoría.
        assert_eq!(upload_dest_rel("", "base.qcow2").unwrap(), "discos");
        assert_eq!(upload_dest_rel("isos", "base.qcow2").unwrap(), "discos");
        assert_eq!(upload_dest_rel("topologias", "debian.iso").unwrap(), "isos");
        assert_eq!(upload_dest_rel("varios", "debian.img").unwrap(), "isos");
        assert_eq!(
            upload_dest_rel("isos/sub", "lab.json").unwrap(),
            "topologias"
        );
        // La categoría correcta y sus subcarpetas se conservan.
        assert_eq!(upload_dest_rel("discos", "base.qcow2").unwrap(), "discos");
        assert_eq!(
            upload_dest_rel("discos/linux", "base.qcow2").unwrap(),
            "discos/linux"
        );
        assert_eq!(
            upload_dest_rel("isos/linux/debian", "debian.ISO").unwrap(),
            "isos/linux/debian"
        );
        assert!(upload_dest_rel("../fuera", "base.qcow2").is_err());
    }

    #[test]
    fn lista_clasifica_y_ordena() {
        let (home, lib) = library("listar");
        fs::write(home.join("recursos/isos/debian.iso"), b"iso").unwrap();
        fs::write(home.join("recursos/isos/base.qcow2"), b"QFI\xfb").unwrap();
        fs::write(home.join("recursos/isos/notas.txt"), b"x").unwrap();
        fs::write(home.join("recursos/isos/.oculto.iso"), b"x").unwrap();
        lib.create_dir("isos", "sub").unwrap();
        let listing = lib.list("isos").unwrap();
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["sub", "base.qcow2", "debian.iso", "notas.txt"]);
        assert_eq!(listing.entries[0].kind, ResourceKind::Dir);
        assert_eq!(listing.entries[1].kind, ResourceKind::Qcow2);
        assert_eq!(listing.entries[2].kind, ResourceKind::Iso);
        assert_eq!(listing.entries[3].kind, ResourceKind::Other);
        assert_eq!(listing.parent.as_deref(), Some(""));
        assert_eq!(listing.current, "isos");
        assert_eq!(
            lib.list("isos/sub").unwrap().parent.as_deref(),
            Some("isos")
        );
        assert!(lib.list("noexiste").is_err());
        assert!(lib.list("isos/debian.iso").is_err());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn arbol_muestra_solo_carpetas() {
        let (home, lib) = library("arbol");
        lib.create_dir("isos", "linux").unwrap();
        lib.create_dir("isos/linux", "debian").unwrap();
        lib.create_dir("topologias", "redes").unwrap();
        fs::write(home.join("recursos/isos/a.iso"), b"x").unwrap();
        let tree = lib.tree();
        assert_eq!(
            tree.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            vec!["discos", "isos", "planos", "presupuestos", "topologias"]
        );
        let isos = tree.iter().find(|n| n.name == "isos").unwrap();
        assert_eq!(isos.children.len(), 1);
        assert_eq!(isos.children[0].name, "linux");
        assert_eq!(isos.children[0].children[0].name, "debian");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn gestiona_carpetas_y_archivos_con_protecciones() {
        let (home, lib) = library("gestion");
        let folder = lib.create_dir("isos", "debian").unwrap();
        assert_eq!(folder.path, "isos/debian");
        assert!(lib.create_dir("isos", "debian").is_err());
        assert!(lib.create_dir("isos", "../fuera").is_err());
        assert!(lib.create_dir("isos", ".oculto").is_err());

        // Protección de categorías raíz.
        assert!(lib.rename("isos", "otra").is_err());
        assert!(lib.move_entry("isos", "discos").is_err());
        assert!(lib.delete("isos").is_err());
        assert!(lib.delete("").is_err());

        // Renombrar, mover y copiar.
        let renamed = lib.rename("isos/debian", "debian-13").unwrap();
        assert_eq!(renamed.path, "isos/debian-13");
        let moved = lib.move_entry("isos/debian-13", "discos").unwrap();
        assert_eq!(moved.path, "discos/debian-13");
        let copied = lib.copy_entry("discos/debian-13", "isos").unwrap();
        assert_eq!(copied.path, "isos/debian-13");
        assert!(lib.move_entry("isos/debian-13", "discos").is_err());
        assert!(lib
            .move_entry("discos/debian-13", "discos/debian-13")
            .is_err());

        // Archivos: copiar, mover, eliminar.
        fs::write(home.join("recursos/isos/debian-13/uno.iso"), b"uno").unwrap();
        let fcopy = lib.copy_entry("isos/debian-13/uno.iso", "discos").unwrap();
        assert_eq!(fcopy.path, "discos/uno.iso");
        assert_eq!(fcopy.kind, ResourceKind::Iso);
        assert_eq!(
            fs::read(home.join("recursos/discos/uno.iso")).unwrap(),
            b"uno"
        );
        lib.delete("discos/uno.iso").unwrap();
        assert!(!home.join("recursos/discos/uno.iso").exists());
        lib.delete("isos/debian-13").unwrap();
        assert!(!home.join("recursos/isos/debian-13").exists());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn escribe_json_atomico_y_resuelve_archivos() {
        let (home, lib) = library("json");
        let value = serde_json::json!({"format": "netlab-lab", "config": {}});
        let entry = lib
            .write_json("topologias/red.json", &value, false)
            .unwrap();
        assert_eq!(entry.kind, ResourceKind::Topology);
        assert!(lib
            .write_json("topologias/red.json", &value, false)
            .is_err());
        let entry = lib.write_json("topologias/red.json", &value, true).unwrap();
        assert_eq!(
            entry.size,
            fs::metadata(home.join("recursos/topologias/red.json"))
                .unwrap()
                .len()
        );
        assert!(lib.write_json("topologias/otro.txt", &value, true).is_err());
        assert!(lib.resolve_file("topologias/red.json").is_ok());
        assert!(lib.resolve_file("topologias").is_err());
        assert!(lib.resolve_file("../fuera.json").is_err());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn escribe_presupuestos_csv_y_md_en_su_categoria() {
        let (home, lib) = library("texto");
        let entry = lib
            .write_text("presupuestos/red.csv", "Tipo;Total\nUTP;10,00\n", false)
            .unwrap();
        assert_eq!(entry.kind, ResourceKind::Budget);
        assert!(lib
            .write_text("presupuestos/red.csv", "otro", false)
            .is_err());
        let entry = lib
            .write_text("presupuestos/red.csv", "Tipo;Total\nUTP;12,00\n", true)
            .unwrap();
        assert_eq!(entry.kind, ResourceKind::Budget);
        let md = lib
            .write_text("presupuestos/red.md", "# Presupuesto", true)
            .unwrap();
        assert_eq!(md.kind, ResourceKind::Budget);
        assert!(lib.write_text("presupuestos/red.txt", "x", true).is_err());
        assert!(lib
            .write_text("presupuestos/../fuera.csv", "x", true)
            .is_err());
        assert!(lib.write_text("presupuestos/red.json", "{}", true).is_err());
        assert_eq!(
            fs::read_to_string(home.join("recursos/presupuestos/red.md")).unwrap(),
            "# Presupuesto"
        );
        let _ = fs::remove_dir_all(home);
    }

    #[cfg(unix)]
    #[test]
    fn rechaza_enlaces_simbolicos() {
        use std::os::unix::fs::symlink;
        let (home, lib) = library("symlink");
        let outside = temp_home("fuera");
        fs::write(outside.join("secreto.iso"), b"x").unwrap();
        symlink(&outside, home.join("recursos/isos/enlace")).unwrap();
        let listing = lib.list("isos").unwrap();
        assert!(listing.entries.is_empty());
        assert!(lib.list("isos/enlace").is_err());
        assert!(lib.delete("isos/enlace").is_err());
        assert!(outside.join("secreto.iso").exists());
        let _ = fs::remove_dir_all(home);
        let _ = fs::remove_dir_all(outside);
    }

    #[test]
    fn exporta_y_clasifica_planos_svg_y_json() {
        let (home, lib) = library("planos");
        let style = lib.write_text("planos/sala.svg", "<svg/>", false).unwrap();
        assert_eq!(style.kind, ResourceKind::Plan);
        let refl = lib
            .write_json(
                "planos/sala.json",
                &serde_json::json!({"format":"netlab-plan"}),
                false,
            )
            .unwrap();
        assert_eq!(refl.kind, ResourceKind::Plan);
        let budget = lib
            .write_json("presupuestos/p.json", &serde_json::json!({}), false)
            .unwrap();
        assert_eq!(budget.kind, ResourceKind::Budget);
        assert!(lib.write_text("planos/malo.txt", "x", false).is_err());
        let _ = fs::remove_dir_all(home);
    }
}

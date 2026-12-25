//! Vista «Recursos»: explorador clásico de la biblioteca local
//! (`<home>/recursos`).
//!
//! Presenta un árbol de carpetas a la izquierda, la ruta en migas, búsqueda y
//! ordenación, la tabla central con columnas Nombre/Tipo/Tamaño/Modificado y un
//! panel derecho de detalles. Los estados de carga, vacío y error se muestran
//! de forma explícita y toda la E/S se delega en tareas en segundo plano.

use crate::native::app::*;
use crate::resources::{ResourceEntry, ResourceKind, ResourceNode};
use eframe::egui;

/// Etiqueta legible del tipo de entrada.
pub(in crate::native) fn resource_kind_label(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Dir => "Carpeta",
        ResourceKind::Iso => "Imagen ISO",
        ResourceKind::Qcow2 => "Disco qcow2",
        ResourceKind::Img => "Imagen de disco",
        ResourceKind::Topology => "Topología JSON",
        ResourceKind::Other => "Archivo",
    }
}

/// Icono Phosphor asociado al tipo de entrada.
pub(in crate::native) fn resource_kind_icon(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Dir => egui_phosphor::regular::FOLDER,
        ResourceKind::Iso => egui_phosphor::regular::DISC,
        ResourceKind::Qcow2 => egui_phosphor::regular::HARD_DRIVES,
        ResourceKind::Img => egui_phosphor::regular::HARD_DRIVE,
        ResourceKind::Topology => egui_phosphor::regular::SHARE_NETWORK,
        ResourceKind::Other => egui_phosphor::regular::FILE,
    }
}

/// Filtra por nombre/ruta y ordena una lista de entradas dejando siempre las
/// carpetas antes que los archivos. El criterio se aplica dentro de cada grupo.
pub(in crate::native) fn filter_and_sort_resources(
    entries: &[ResourceEntry],
    search: &str,
    sort: ResourceSort,
    asc: bool,
) -> Vec<ResourceEntry> {
    let query = search.trim().to_lowercase();
    let mut out: Vec<ResourceEntry> = entries
        .iter()
        .filter(|entry| {
            query.is_empty()
                || entry.name.to_lowercase().contains(&query)
                || entry.path.to_lowercase().contains(&query)
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        let a_dir = a.kind == ResourceKind::Dir;
        let b_dir = b.kind == ResourceKind::Dir;
        let group = b_dir.cmp(&a_dir);
        if group != std::cmp::Ordering::Equal {
            return group;
        }
        let ord = match sort {
            ResourceSort::Name => a
                .name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.name.cmp(&b.name)),
            ResourceSort::Size => a.size.cmp(&b.size),
            ResourceSort::Modified => a.modified.cmp(&b.modified),
        };
        let ord = if asc { ord } else { ord.reverse() };
        ord.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Indica si la ruta corresponde a una de las carpetas base protegidas de la
/// biblioteca (`isos`, `discos` o `topologias`).
pub(in crate::native) fn is_protected_resource_path(path: &str) -> bool {
    !path.contains('/') && matches!(path, "isos" | "discos" | "topologias")
}

/// Ruta del directorio padre de `path` (`None` en la raíz).
fn parent_rel(path: &str) -> Option<String> {
    if path.is_empty() {
        None
    } else {
        Some(match path.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None => String::new(),
        })
    }
}

impl NativeApp {
    pub(in crate::native) fn view_resource_explorer(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("resources-tree")
            .resizable(true)
            .default_size(210.0)
            .min_size(150.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL_FILL)
                    .stroke(egui::Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| self.resource_tree_ui(ui));
        egui::Panel::right("resources-details")
            .resizable(true)
            .default_size(280.0)
            .min_size(200.0)
            .frame(
                egui::Frame::new()
                    .fill(PANEL_FILL)
                    .stroke(egui::Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| self.resource_details_ui(ui));
        self.resource_main_ui(ui);
    }

    fn resource_tree_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Carpetas");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button(egui_phosphor::regular::ARROWS_CLOCKWISE)
                    .on_hover_text("Actualizar árbol de carpetas")
                    .clicked()
                {
                    self.refresh_resource_tree();
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("resources-tree-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let root_selected = self.resource_current.is_empty();
                if ui
                    .selectable_label(
                        root_selected,
                        format!("{} Biblioteca", egui_phosphor::regular::FOLDER_OPEN),
                    )
                    .on_hover_text("Raíz de la biblioteca de recursos")
                    .clicked()
                    && !root_selected
                {
                    self.open_resource_dir(String::new());
                }
                let tree = self.resource_tree.clone();
                for node in &tree {
                    self.resource_tree_node(ui, node, 0);
                }
            });
    }

    fn resource_tree_node(&mut self, ui: &mut egui::Ui, node: &ResourceNode, depth: usize) {
        let has_children = !node.children.is_empty();
        let expanded = self.resource_expanded.contains(&node.path);
        let mut navigate = false;
        let mut toggle = false;
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 14.0);
            if has_children {
                let arrow = if expanded {
                    egui_phosphor::regular::CARET_DOWN
                } else {
                    egui_phosphor::regular::CARET_RIGHT
                };
                if ui
                    .small_button(arrow)
                    .on_hover_text(if expanded {
                        "Contraer carpeta"
                    } else {
                        "Expandir carpeta"
                    })
                    .clicked()
                {
                    toggle = true;
                }
            } else {
                ui.add_space(18.0);
            }
            let icon = if expanded && has_children {
                egui_phosphor::regular::FOLDER_OPEN
            } else {
                egui_phosphor::regular::FOLDER
            };
            let selected = self.resource_current == node.path;
            if ui
                .selectable_label(selected, format!("{icon} {}", node.name))
                .on_hover_text(&node.path)
                .clicked()
            {
                navigate = true;
            }
        });
        if toggle {
            if expanded {
                self.resource_expanded.remove(&node.path);
            } else {
                self.resource_expanded.insert(node.path.clone());
            }
        }
        if navigate && self.resource_current != node.path {
            self.open_resource_dir(node.path.clone());
        }
        if expanded && has_children {
            for child in &node.children {
                self.resource_tree_node(ui, child, depth + 1);
            }
        }
    }

    fn resource_main_ui(&mut self, ui: &mut egui::Ui) {
        let current = self.resource_current.clone();
        let mut navigate: Option<String> = None;
        ui.add_space(SPACE_XS);
        ui.horizontal(|ui| {
            let parent = parent_rel(&current);
            if ui
                .add_enabled(
                    parent.is_some(),
                    egui::Button::new(egui_phosphor::regular::ARROW_UP),
                )
                .on_hover_text("Subir a la carpeta superior")
                .on_disabled_hover_text("Ya estás en la raíz de la biblioteca")
                .clicked()
            {
                if let Some(parent) = parent {
                    navigate = Some(parent);
                }
            }
            ui.separator();
            if ui
                .selectable_label(
                    current.is_empty(),
                    format!("{} Biblioteca", egui_phosphor::regular::FOLDER_OPEN),
                )
                .clicked()
                && !current.is_empty()
            {
                navigate = Some(String::new());
            }
            let mut prefix = String::new();
            for part in current.split('/').filter(|part| !part.is_empty()) {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                ui.label(egui::RichText::new("/").color(MUTED));
                let is_current = prefix == current;
                if ui.selectable_label(is_current, part).clicked() && !is_current {
                    navigate = Some(prefix.clone());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.resource_inflight || self.resource_tree_inflight {
                    ui.spinner();
                }
                if ui
                    .small_button(egui_phosphor::regular::ARROWS_CLOCKWISE)
                    .on_hover_text("Actualizar carpeta y árbol")
                    .clicked()
                {
                    self.refresh_resources();
                }
            });
        });
        if let Some(path) = navigate {
            self.open_resource_dir(path);
            return;
        }

        ui.horizontal(|ui| {
            ui.label(format!(
                "{} Buscar:",
                egui_phosphor::regular::MAGNIFYING_GLASS
            ));
            ui.add(
                egui::TextEdit::singleline(&mut self.resource_search)
                    .desired_width(230.0)
                    .hint_text("Filtrar por nombre o ruta"),
            );
            if !self.resource_search.is_empty()
                && ui
                    .small_button(egui_phosphor::regular::X)
                    .on_hover_text("Limpiar búsqueda")
                    .clicked()
            {
                self.resource_search.clear();
            }
            ui.separator();
            ui.label("Ordenar:");
            egui::ComboBox::from_id_salt("resources-sort")
                .selected_text(self.resource_sort.label())
                .show_ui(ui, |ui| {
                    for sort in [
                        ResourceSort::Name,
                        ResourceSort::Size,
                        ResourceSort::Modified,
                    ] {
                        ui.selectable_value(&mut self.resource_sort, sort, sort.label());
                    }
                });
            let arrow = if self.resource_sort_asc {
                egui_phosphor::regular::ARROW_UP
            } else {
                egui_phosphor::regular::ARROW_DOWN
            };
            if ui
                .small_button(arrow)
                .on_hover_text(if self.resource_sort_asc {
                    "Orden ascendente (pulsa para descendente)"
                } else {
                    "Orden descendente (pulsa para ascendente)"
                })
                .clicked()
            {
                self.resource_sort_asc = !self.resource_sort_asc;
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!(
                    "{} Nueva carpeta",
                    egui_phosphor::regular::FOLDER_PLUS
                ))
                .on_hover_text("Crear una carpeta en la ubicación actual")
                .clicked()
            {
                self.resource_new_folder = Some(ResourceNewFolderDialog {
                    parent: self.resource_current.clone(),
                    name: String::new(),
                });
            }
            if ui
                .button(format!(
                    "{} Subir archivo…",
                    egui_phosphor::regular::UPLOAD_SIMPLE
                ))
                .on_hover_text("Subir una ISO, imagen qcow2, disco img o topología JSON")
                .clicked()
            {
                self.resource_upload = Some(ResourceUploadDialog {
                    dir: self.resource_current.clone(),
                    path: String::new(),
                    overwrite: false,
                });
            }
            let has_lab = self.current_lab.is_some();
            if ui
                .add_enabled(
                    has_lab,
                    egui::Button::new(format!(
                        "{} Exportar lab actual…",
                        egui_phosphor::regular::EXPORT
                    )),
                )
                .on_hover_text("Guardar la topología del laboratorio activo en la biblioteca")
                .on_disabled_hover_text("Abre un laboratorio para exportar su topología")
                .clicked()
            {
                self.open_resource_export_dialog();
            }
        });
        ui.separator();

        if let Some(err) = self.resource_error.clone() {
            let mut retry = false;
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::X_CIRCLE)
                        .size(28.0)
                        .color(ERR_COLOR),
                );
                ui.strong("No se pudo cargar la biblioteca");
                ui.label(egui::RichText::new(err).color(ERR_COLOR));
                ui.add_space(SPACE_SM);
                if ui.button("Reintentar").clicked() {
                    retry = true;
                }
            });
            if retry {
                self.refresh_resources();
            }
            return;
        }
        let Some(listing) = self.resource_listing.clone() else {
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new("Cargando biblioteca de recursos…").color(MUTED));
            });
            return;
        };

        let entries = filter_and_sort_resources(
            &listing.entries,
            &self.resource_search,
            self.resource_sort,
            self.resource_sort_asc,
        );
        if entries.is_empty() {
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                let searching = !self.resource_search.trim().is_empty();
                ui.label(
                    egui::RichText::new(if searching {
                        egui_phosphor::regular::MAGNIFYING_GLASS
                    } else {
                        egui_phosphor::regular::FOLDER_OPEN
                    })
                    .size(28.0)
                    .color(MUTED),
                );
                ui.strong(if searching {
                    "Ningún recurso coincide con la búsqueda"
                } else {
                    "Esta carpeta está vacía"
                });
                ui.label(
                    egui::RichText::new(if searching {
                        "Prueba con otro nombre o limpia el filtro."
                    } else {
                        "Crea una carpeta o sube ISOs, discos qcow2 y topologías JSON."
                    })
                    .small()
                    .color(MUTED),
                );
            });
            return;
        }

        let mut open_entry: Option<ResourceEntry> = None;
        egui::ScrollArea::vertical()
            .id_salt("resources-table-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("resources-table-grid")
                    .striped(true)
                    .num_columns(4)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        let headers: [(Option<ResourceSort>, &str); 4] = [
                            (Some(ResourceSort::Name), "Nombre"),
                            (None, "Tipo"),
                            (Some(ResourceSort::Size), "Tamaño"),
                            (Some(ResourceSort::Modified), "Modificado"),
                        ];
                        for (sort, label) in headers {
                            let Some(sort) = sort else {
                                ui.strong(label);
                                continue;
                            };
                            let active = self.resource_sort == sort;
                            let arrow = if active {
                                if self.resource_sort_asc {
                                    " ▲"
                                } else {
                                    " ▼"
                                }
                            } else {
                                ""
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!("{label}{arrow}")).strong(),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(format!("Ordenar por {label}"))
                                .clicked()
                            {
                                if active {
                                    self.resource_sort_asc = !self.resource_sort_asc;
                                } else {
                                    self.resource_sort = sort;
                                    self.resource_sort_asc = true;
                                }
                            }
                        }
                        ui.end_row();
                        for entry in &entries {
                            ui.push_id(("resource-row", &entry.path), |ui| {
                                let selected =
                                    self.resource_selected.as_deref() == Some(entry.path.as_str());
                                let icon = resource_kind_icon(entry.kind);
                                let response = ui
                                    .selectable_label(selected, format!("{icon}  {}", entry.name));
                                if response.clicked() {
                                    self.resource_selected = Some(entry.path.clone());
                                }
                                if response.double_clicked() {
                                    open_entry = Some(entry.clone());
                                }
                                ui.label(
                                    egui::RichText::new(resource_kind_label(entry.kind))
                                        .color(MUTED),
                                );
                                ui.label(if entry.kind == ResourceKind::Dir {
                                    "—".to_string()
                                } else {
                                    fmt_bytes(entry.size)
                                });
                                ui.label(fmt_datetime(entry.modified));
                                ui.end_row();
                            });
                        }
                    });
            });
        if let Some(entry) = open_entry {
            if entry.kind == ResourceKind::Dir {
                self.open_resource_dir(entry.path);
            } else {
                self.resource_selected = Some(entry.path);
            }
        }
    }

    fn resource_details_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Detalles");
        ui.separator();
        let selected = self.resource_listing.as_ref().and_then(|listing| {
            let path = self.resource_selected.as_deref()?;
            listing
                .entries
                .iter()
                .find(|entry| entry.path == path)
                .map(|entry| (listing.root.clone(), entry.clone()))
        });
        let Some((root, entry)) = selected else {
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::INFO)
                        .size(28.0)
                        .color(MUTED),
                );
                ui.label(
                    egui::RichText::new(
                        "Selecciona un archivo o carpeta para ver sus detalles y acciones.",
                    )
                    .small()
                    .color(MUTED),
                );
            });
            if !self.resource_current.is_empty() {
                ui.add_space(SPACE_MD);
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Carpeta actual: /{}", self.resource_current))
                        .small()
                        .color(MUTED),
                );
            }
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("resources-details-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(resource_kind_icon(entry.kind))
                        .size(30.0)
                        .color(OK_COLOR),
                );
                ui.heading(&entry.name);
                ui.label(
                    egui::RichText::new(resource_kind_label(entry.kind))
                        .small()
                        .color(MUTED),
                );
                ui.separator();
                let absolute = std::path::Path::new(&root).join(&entry.path);
                egui::Grid::new("resources-details-grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.strong("Tipo");
                        ui.label(resource_kind_label(entry.kind));
                        ui.end_row();
                        ui.strong("Tamaño");
                        ui.label(if entry.kind == ResourceKind::Dir {
                            "—".to_string()
                        } else {
                            fmt_bytes(entry.size)
                        });
                        ui.end_row();
                        ui.strong("Modificado");
                        ui.label(fmt_datetime(entry.modified));
                        ui.end_row();
                        ui.strong("Ruta");
                        ui.label(
                            egui::RichText::new(format!("/{}", entry.path))
                                .monospace()
                                .small(),
                        );
                        ui.end_row();
                        ui.strong("Ubicación");
                        ui.label(
                            egui::RichText::new(absolute.display().to_string())
                                .small()
                                .color(MUTED),
                        );
                        ui.end_row();
                    });
                ui.separator();
                ui.strong("Acciones");
                ui.add_space(SPACE_XS);
                let protected = is_protected_resource_path(&entry.path);
                if entry.kind == ResourceKind::Dir {
                    if ui
                        .button(format!(
                            "{} Abrir carpeta",
                            egui_phosphor::regular::FOLDER_OPEN
                        ))
                        .clicked()
                    {
                        self.open_resource_dir(entry.path.clone());
                    }
                } else {
                    if ui
                        .button(format!(
                            "{} Descargar…",
                            egui_phosphor::regular::DOWNLOAD_SIMPLE
                        ))
                        .on_hover_text("Guardar una copia en el sistema de archivos local")
                        .clicked()
                    {
                        self.open_resource_download_dialog(&entry.path, &entry.name);
                    }
                    match entry.kind {
                        ResourceKind::Iso => {
                            if primary_button(
                                ui,
                                &format!(
                                    "{} Asignar ISO a VM…",
                                    egui_phosphor::regular::DESKTOP
                                ),
                            )
                            .clicked()
                            {
                                self.open_resource_vm_dialog(
                                    &entry.path,
                                    ResourceVmAction::AssignIso,
                                );
                            }
                            if ui
                                .button(format!(
                                    "{} Crear VM con esta ISO…",
                                    egui_phosphor::regular::PLUS
                                ))
                                .clicked()
                            {
                                self.create_vm_from_resource(&entry);
                            }
                        }
                        ResourceKind::Qcow2 => {
                            if primary_button(
                                ui,
                                &format!(
                                    "{} Crear VM con este disco…",
                                    egui_phosphor::regular::PLUS
                                ),
                            )
                            .clicked()
                            {
                                self.create_vm_from_resource(&entry);
                            }
                            if ui
                                .button(format!(
                                    "{} Instalar disco en VM…",
                                    egui_phosphor::regular::HARD_DRIVES
                                ))
                                .on_hover_text("Reemplazar el disco qcow2 de una VM detenida")
                                .clicked()
                            {
                                self.open_resource_vm_dialog(
                                    &entry.path,
                                    ResourceVmAction::InstallDisk,
                                );
                            }
                        }
                        ResourceKind::Topology
                            if primary_button(
                                ui,
                                &format!(
                                    "{} Importar como laboratorio…",
                                    egui_phosphor::regular::SHARE_NETWORK
                                ),
                            )
                            .clicked() =>
                        {
                            self.open_resource_import_dialog(&entry.path);
                        }
                        _ => {}
                    }
                }
                if ui
                    .button(format!(
                        "{} Abrir en gestor del sistema",
                        egui_phosphor::regular::FOLDER_OPEN
                    ))
                    .on_hover_text("Mostrar el recurso en el gestor de archivos del sistema")
                    .clicked()
                {
                    self.open_resource_in_manager(absolute.clone());
                }
                if protected {
                    ui.label(
                        egui::RichText::new(
                            "Las carpetas base de la biblioteca están protegidas: no se pueden renombrar, mover ni eliminar.",
                        )
                        .small()
                        .color(MUTED),
                    );
                } else {
                    ui.separator();
                    if ui
                        .button(format!(
                            "{} Renombrar…",
                            egui_phosphor::regular::PENCIL_SIMPLE
                        ))
                        .clicked()
                    {
                        self.resource_rename =
                            Some((entry.path.clone(), entry.name.clone()));
                    }
                    if ui
                        .button(format!(
                            "{} Mover a otra carpeta…",
                            egui_phosphor::regular::FOLDER
                        ))
                        .clicked()
                    {
                        self.resource_transfer = Some(ResourceTransferDialog {
                            from: entry.path.clone(),
                            mode: ResourceTransferMode::Move,
                            dest: String::new(),
                        });
                    }
                    if ui
                        .button(format!(
                            "{} Copiar a otra carpeta…",
                            egui_phosphor::regular::COPY
                        ))
                        .clicked()
                    {
                        self.resource_transfer = Some(ResourceTransferDialog {
                            from: entry.path.clone(),
                            mode: ResourceTransferMode::Copy,
                            dest: String::new(),
                        });
                    }
                    ui.add_space(SPACE_XS);
                    if danger_button(
                        ui,
                        &format!("{} Eliminar…", egui_phosphor::regular::TRASH),
                    )
                    .clicked()
                    {
                        self.confirm_action(ConfirmAction::DeleteResource {
                            path: entry.path.clone(),
                            name: entry.name.clone(),
                            is_dir: entry.kind == ResourceKind::Dir,
                        });
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: ResourceKind, size: u64, modified: u64) -> ResourceEntry {
        ResourceEntry {
            name: name.to_string(),
            path: format!("isos/{name}"),
            kind,
            size,
            modified,
        }
    }

    #[test]
    fn filtra_por_nombre_o_ruta_sin_distinguir_mayusculas() {
        let entries = vec![
            entry("Debian.iso", ResourceKind::Iso, 10, 1),
            entry("alpine.qcow2", ResourceKind::Qcow2, 20, 2),
            entry("notas.txt", ResourceKind::Other, 30, 3),
        ];
        let filtered = filter_and_sort_resources(&entries, "ALP", ResourceSort::Name, true);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "alpine.qcow2");
        let by_path = filter_and_sort_resources(&entries, "isos/", ResourceSort::Name, true);
        assert_eq!(by_path.len(), 3);
        assert!(filter_and_sort_resources(&entries, "zzz", ResourceSort::Name, true).is_empty());
    }

    #[test]
    fn ordena_carpetas_primero_y_aplica_criterio_y_direccion() {
        let entries = vec![
            entry("b.iso", ResourceKind::Iso, 30, 20),
            entry("a.iso", ResourceKind::Iso, 10, 30),
            entry("carpeta", ResourceKind::Dir, 0, 1),
            entry("c.qcow2", ResourceKind::Qcow2, 20, 10),
        ];
        let by_name = filter_and_sort_resources(&entries, "", ResourceSort::Name, true);
        assert_eq!(
            by_name.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["carpeta", "a.iso", "b.iso", "c.qcow2"]
        );
        let by_name_desc = filter_and_sort_resources(&entries, "", ResourceSort::Name, false);
        assert_eq!(
            by_name_desc
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["carpeta", "c.qcow2", "b.iso", "a.iso"]
        );
        let by_size = filter_and_sort_resources(&entries, "", ResourceSort::Size, false);
        assert_eq!(
            by_size.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["carpeta", "b.iso", "c.qcow2", "a.iso"]
        );
        let by_modified = filter_and_sort_resources(&entries, "", ResourceSort::Modified, true);
        assert_eq!(
            by_modified
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            vec!["carpeta", "c.qcow2", "b.iso", "a.iso"]
        );
    }

    #[test]
    fn protege_solo_las_carpetas_base() {
        for base in ["isos", "discos", "topologias"] {
            assert!(is_protected_resource_path(base));
        }
        assert!(!is_protected_resource_path("isos/debian"));
        assert!(!is_protected_resource_path(""));
        assert!(!is_protected_resource_path("otra"));
    }

    #[test]
    fn etiquetas_e_iconos_por_tipo() {
        assert_eq!(resource_kind_label(ResourceKind::Dir), "Carpeta");
        assert_eq!(resource_kind_label(ResourceKind::Iso), "Imagen ISO");
        assert_eq!(resource_kind_label(ResourceKind::Qcow2), "Disco qcow2");
        assert_eq!(
            resource_kind_label(ResourceKind::Topology),
            "Topología JSON"
        );
        assert!(!resource_kind_icon(ResourceKind::Iso).is_empty());
    }
}

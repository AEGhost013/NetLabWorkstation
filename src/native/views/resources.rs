//! Vista «Recursos»: explorador clásico de la biblioteca local
//! (`<home>/recursos`).
//!
//! Presenta un árbol de carpetas a la izquierda, la navegación, búsqueda,
//! ordenación y acciones integradas en el ribbon superior, una cuadrícula
//! responsive de tarjetas (icono grande y nombre) en el centro y un panel
//! derecho de detalles. Los estados de carga, vacío y error se muestran de
//! forma explícita y toda la E/S se delega en tareas en segundo plano.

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
        ResourceKind::Budget => "Presupuesto",
        ResourceKind::Plan => "Plano 2D",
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
        ResourceKind::Budget => egui_phosphor::regular::FILE_TEXT,
        ResourceKind::Plan => egui_phosphor::regular::MAP_TRIFOLD,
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
/// biblioteca (`isos`, `discos`, `topologias` o `presupuestos`).
pub(in crate::native) fn is_protected_resource_path(path: &str) -> bool {
    !path.contains('/') && matches!(path, "isos" | "discos" | "topologias" | "presupuestos")
}

/// Separación fija entre tarjetas de la cuadrícula de recursos.
const RESOURCE_GRID_SPACING: f32 = 10.0;

/// Calcula columnas y ancho de tarjeta para llenar el área disponible sin
/// desbordamiento horizontal (ancho mínimo 118 px, máximo 190 px).
pub(in crate::native) fn resource_grid_metrics(available_width: f32) -> (usize, f32) {
    const MIN_CARD_WIDTH: f32 = 118.0;
    const MAX_CARD_WIDTH: f32 = 190.0;
    let available = available_width.max(MIN_CARD_WIDTH);
    let cols = ((available + RESOURCE_GRID_SPACING) / (MIN_CARD_WIDTH + RESOURCE_GRID_SPACING))
        .floor()
        .max(1.0) as usize;
    let card_width = ((available - RESOURCE_GRID_SPACING * (cols.saturating_sub(1) as f32))
        / cols as f32)
        .clamp(96.0, MAX_CARD_WIDTH);
    (cols, card_width)
}

/// Color del icono grande según el tipo de recurso.
fn resource_kind_color(kind: ResourceKind) -> egui::Color32 {
    match kind {
        ResourceKind::Dir => palette().warn,
        ResourceKind::Iso => palette().accent,
        ResourceKind::Qcow2 | ResourceKind::Img => palette().running,
        ResourceKind::Topology => palette().warn,
        ResourceKind::Budget => palette().accent,
        ResourceKind::Plan => palette().running,
        ResourceKind::Other => palette().muted,
    }
}

/// Dibuja una tarjeta de la cuadrícula (icono grande centrado y nombre debajo)
/// y devuelve la respuesta de interacción para selección/doble clic.
fn resource_card(
    ui: &mut egui::Ui,
    entry: &ResourceEntry,
    width: f32,
    selected: bool,
) -> egui::Response {
    const CARD_HEIGHT: f32 = 112.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, CARD_HEIGHT), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let fill = if selected {
            palette().selected_fill
        } else if hovered {
            palette().ribbon_hover
        } else {
            palette().card_fill
        };
        let stroke = if selected {
            egui::Stroke::new(1.5, palette().accent)
        } else if hovered {
            egui::Stroke::new(1.0, palette().card_hover_stroke)
        } else {
            egui::Stroke::new(1.0, palette().border)
        };
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            egui::CornerRadius::same(RADIUS_SM),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        painter.text(
            egui::pos2(rect.center().x, rect.top() + 38.0),
            egui::Align2::CENTER_CENTER,
            resource_kind_icon(entry.kind),
            egui::FontId::proportional(34.0),
            resource_kind_color(entry.kind),
        );
        let name = shorten_label(&entry.name, 26);
        let text_color = if selected {
            palette().selected_text
        } else {
            palette().text
        };
        let galley = painter.layout(
            name,
            egui::FontId::proportional(12.5),
            text_color,
            (width - 12.0).max(20.0),
        );
        let text_pos = egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.bottom() - 8.0 - galley.size().y,
        );
        painter.galley(text_pos, galley, text_color);
    }
    let hint = if entry.kind == ResourceKind::Dir {
        "Clic para seleccionar · doble clic para abrir"
    } else {
        "Clic para ver detalles y acciones"
    };
    response.on_hover_text(format!(
        "{}\n{}\n{hint}",
        entry.name,
        resource_kind_label(entry.kind)
    ))
}

impl NativeApp {
    pub(in crate::native) fn view_resource_explorer(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("resources-tree")
            .resizable(true)
            .default_size(210.0)
            .min_size(150.0)
            .frame(
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| self.resource_tree_ui(ui));
        egui::Panel::right("resources-details")
            .resizable(true)
            .default_size(280.0)
            .min_size(200.0)
            .frame(
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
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
                let root_response = ui
                    .selectable_label(
                        root_selected,
                        format!("{} Biblioteca", egui_phosphor::regular::FOLDER_OPEN),
                    )
                    .on_hover_text("Raíz de la biblioteca de recursos");
                if root_response.clicked() && !root_selected {
                    self.open_resource_dir(String::new());
                }
                root_response.context_menu(|ui| {
                    if menu_item(
                        ui,
                        egui_phosphor::regular::FOLDER_PLUS,
                        "Nueva carpeta en la raíz…",
                        None,
                        true,
                    ) {
                        self.resource_new_folder = Some(ResourceNewFolderDialog {
                            parent: String::new(),
                            name: String::new(),
                        });
                        ui.close();
                    }
                    if menu_item(
                        ui,
                        egui_phosphor::regular::UPLOAD_SIMPLE,
                        "Subir archivo a la raíz…",
                        None,
                        true,
                    ) {
                        self.resource_upload = Some(ResourceUploadDialog {
                            dir: String::new(),
                            path: String::new(),
                            overwrite: false,
                        });
                        ui.close();
                    }
                    ui.separator();
                    if menu_item(
                        ui,
                        egui_phosphor::regular::ARROWS_CLOCKWISE,
                        "Actualizar árbol",
                        None,
                        true,
                    ) {
                        self.refresh_resource_tree();
                        ui.close();
                    }
                });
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
            let response = ui
                .selectable_label(selected, format!("{icon} {}", node.name))
                .on_hover_text(&node.path);
            if response.clicked() {
                navigate = true;
            }
            response.context_menu(|ui| {
                let entry = ResourceEntry {
                    name: node.name.clone(),
                    path: node.path.clone(),
                    kind: ResourceKind::Dir,
                    size: 0,
                    modified: 0,
                };
                self.resource_context_menu(ui, &entry);
            });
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
        if let Some(err) = self.resource_error.clone() {
            let mut retry = false;
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::X_CIRCLE)
                        .size(28.0)
                        .color(palette().err),
                );
                ui.strong("No se pudo cargar la biblioteca");
                ui.label(egui::RichText::new(err).color(palette().err));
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
                ui.label(
                    egui::RichText::new("Cargando biblioteca de recursos…").color(palette().muted),
                );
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
                    .color(palette().muted),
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
                    .color(palette().muted),
                );
            });
            return;
        }

        let selected = self.resource_selected.clone();
        let mut clicked_entry: Option<ResourceEntry> = None;
        let mut open_entry: Option<ResourceEntry> = None;
        egui::ScrollArea::vertical()
            .id_salt("resources-grid-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(SPACE_SM);
                let (cols, card_width) = resource_grid_metrics(ui.available_width());
                egui::Grid::new("resources-card-grid")
                    .num_columns(cols)
                    .spacing([RESOURCE_GRID_SPACING, RESOURCE_GRID_SPACING])
                    .show(ui, |ui| {
                        for (index, entry) in entries.iter().enumerate() {
                            let is_selected = selected.as_deref() == Some(entry.path.as_str());
                            let response = resource_card(ui, entry, card_width, is_selected);
                            if response.clicked() || response.secondary_clicked() {
                                clicked_entry = Some(entry.clone());
                            }
                            if response.double_clicked() {
                                open_entry = Some(entry.clone());
                            }
                            response.context_menu(|ui| self.resource_context_menu(ui, entry));
                            if (index + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                        if !entries.len().is_multiple_of(cols) {
                            ui.end_row();
                        }
                    });
            });
        if let Some(entry) = clicked_entry {
            self.resource_selected = Some(entry.path);
        }
        if let Some(entry) = open_entry {
            if entry.kind == ResourceKind::Dir {
                self.open_resource_dir(entry.path);
            } else {
                self.resource_selected = Some(entry.path);
            }
        }
    }

    /// Menú contextual de una tarjeta, carpeta del árbol o recurso: reutiliza
    /// los mismos diálogos y confirmaciones que el panel de detalles y respeta
    /// las carpetas base protegidas de la biblioteca.
    pub(in crate::native) fn resource_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        entry: &ResourceEntry,
    ) {
        let protected = is_protected_resource_path(&entry.path);
        if entry.kind == ResourceKind::Dir {
            if menu_item(
                ui,
                egui_phosphor::regular::FOLDER_OPEN,
                "Abrir carpeta",
                None,
                true,
            ) {
                self.open_resource_dir(entry.path.clone());
                ui.close();
            }
        } else {
            if menu_item(
                ui,
                egui_phosphor::regular::DOWNLOAD_SIMPLE,
                "Descargar…",
                None,
                true,
            ) {
                self.open_resource_download_dialog(&entry.path, &entry.name);
                ui.close();
            }
            match entry.kind {
                ResourceKind::Iso => {
                    if menu_item(
                        ui,
                        egui_phosphor::regular::DESKTOP,
                        "Asignar ISO a VM…",
                        None,
                        true,
                    ) {
                        self.open_resource_vm_dialog(&entry.path, ResourceVmAction::AssignIso);
                        ui.close();
                    }
                    if menu_item(
                        ui,
                        egui_phosphor::regular::PLUS,
                        "Crear VM con esta ISO…",
                        None,
                        true,
                    ) {
                        self.create_vm_from_resource(entry);
                        ui.close();
                    }
                }
                ResourceKind::Qcow2 => {
                    if menu_item(
                        ui,
                        egui_phosphor::regular::PLUS,
                        "Crear VM con este disco…",
                        None,
                        true,
                    ) {
                        self.create_vm_from_resource(entry);
                        ui.close();
                    }
                    if menu_item(
                        ui,
                        egui_phosphor::regular::HARD_DRIVES,
                        "Instalar disco en VM…",
                        None,
                        true,
                    ) {
                        self.open_resource_vm_dialog(&entry.path, ResourceVmAction::InstallDisk);
                        ui.close();
                    }
                }
                ResourceKind::Topology
                    if menu_item(
                        ui,
                        egui_phosphor::regular::SHARE_NETWORK,
                        "Importar como laboratorio…",
                        None,
                        true,
                    ) =>
                {
                    self.open_resource_import_dialog(&entry.path);
                    ui.close();
                }
                _ => {}
            }
        }
        if menu_item(
            ui,
            egui_phosphor::regular::FOLDER_OPEN,
            "Abrir en gestor del sistema",
            None,
            true,
        ) {
            let abs = self
                .home
                .join(crate::resources::LIBRARY_DIR)
                .join(&entry.path);
            self.open_resource_in_manager(abs);
            ui.close();
        }
        ui.separator();
        if protected {
            menu_item(
                ui,
                egui_phosphor::regular::INFO,
                "Carpeta base protegida",
                None,
                false,
            );
            return;
        }
        if menu_item(
            ui,
            egui_phosphor::regular::PENCIL_SIMPLE,
            "Renombrar…",
            Some("F2"),
            true,
        ) {
            self.resource_rename = Some((entry.path.clone(), entry.name.clone()));
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::FOLDER,
            "Mover a otra carpeta…",
            None,
            true,
        ) {
            self.resource_transfer = Some(ResourceTransferDialog {
                from: entry.path.clone(),
                mode: ResourceTransferMode::Move,
                dest: String::new(),
            });
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::COPY,
            "Copiar a otra carpeta…",
            None,
            true,
        ) {
            self.resource_transfer = Some(ResourceTransferDialog {
                from: entry.path.clone(),
                mode: ResourceTransferMode::Copy,
                dest: String::new(),
            });
            ui.close();
        }
        ui.separator();
        if danger_menu_item(
            ui,
            egui_phosphor::regular::TRASH,
            "Eliminar…",
            Some("Supr"),
            true,
        ) {
            self.confirm_action(ConfirmAction::DeleteResource {
                path: entry.path.clone(),
                name: entry.name.clone(),
                is_dir: entry.kind == ResourceKind::Dir,
            });
            ui.close();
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
                        .color(palette().muted),
                );
                ui.label(
                    egui::RichText::new(
                        "Selecciona un archivo o carpeta para ver sus detalles y acciones.",
                    )
                    .small()
                    .color(palette().muted),
                );
            });
            if !self.resource_current.is_empty() {
                ui.add_space(SPACE_MD);
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("Carpeta actual: /{}", self.resource_current))
                        .small()
                        .color(palette().muted),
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
                        .color(palette().accent),
                );
                ui.heading(&entry.name);
                ui.label(
                    egui::RichText::new(resource_kind_label(entry.kind))
                        .small()
                        .color(palette().muted),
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
                                .color(palette().muted),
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
                        .color(palette().muted),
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
        for base in ["isos", "discos", "topologias", "presupuestos"] {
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
        assert_eq!(resource_kind_label(ResourceKind::Budget), "Presupuesto");
        assert!(!resource_kind_icon(ResourceKind::Iso).is_empty());
        assert!(!resource_kind_icon(ResourceKind::Budget).is_empty());
    }

    #[test]
    fn la_cuadricula_llena_el_ancho_sin_desbordar() {
        for width in [120.0, 240.0, 360.0, 800.0, 1280.0] {
            let (cols, card) = resource_grid_metrics(width);
            assert!(cols >= 1);
            assert!((96.0..=190.0).contains(&card));
            let needed = card * cols as f32 + 10.0 * (cols.saturating_sub(1) as f32);
            assert!(
                needed <= width.max(118.0) + 0.01,
                "ancho {width}: {cols} columnas de {card} = {needed}"
            );
        }
        assert_eq!(resource_grid_metrics(800.0).0, 6);
    }
}

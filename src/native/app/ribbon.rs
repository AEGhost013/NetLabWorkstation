//! Pestañas del ribbon, cuerpo contextual y pestañas de documento Office 2013.

use super::*;
use crate::native::window_layout::{LayoutTemplate, WindowKind, WindowMode};
use crate::protocol::LabType;
use eframe::egui;

impl NativeApp {
    /// Pestañas principales integradas en la cabecera azul.
    pub(super) fn show_ribbon_tabs(&mut self, ui: &mut egui::Ui) {
        ui.add_space(SPACE_XS);
        self.show_file_menu(ui);
        ui.add_space(SPACE_XS);
        self.show_windows_menu(ui);
        ui.add_space(SPACE_XS);
        self.show_view_menu(ui);
        ui.add_space(SPACE_XS);
        if self.view.has_contextual_ribbon() {
            // Pestaña contextual propia de Recursos, Ajustes o Plugins:
            // sustituye a las pestañas del laboratorio según la vista activa.
            let _ = ribbon_tab_button(ui, self.view.label(), true);
        } else {
            for tab in RibbonTab::ALL {
                let active = self.ribbon_tab == tab;
                if ribbon_tab_button(ui, tab.label(), active) {
                    if active {
                        if self.ribbon_collapsed {
                            self.ribbon_collapsed = false;
                        }
                    } else {
                        self.ribbon_tab = tab;
                        if self.ribbon_collapsed {
                            self.ribbon_collapsed = false;
                        }
                    }
                }
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(SPACE_XS);
            let (icon, tooltip) = if self.ribbon_collapsed {
                (
                    egui_phosphor::regular::CARET_DOWN,
                    "Expandir ribbon (Ctrl+F1)",
                )
            } else {
                (
                    egui_phosphor::regular::CARET_UP,
                    "Contraer ribbon (Ctrl+F1)",
                )
            };
            if header_icon_button(ui, icon, tooltip) {
                self.ribbon_collapsed = !self.ribbon_collapsed;
            }
            ui.add_space(SPACE_XS);
            self.show_help_menu(ui);
        });
    }

    /// Pestañas de documento (vistas del laboratorio) bajo el cuerpo del ribbon.
    pub(super) fn show_document_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let temporary = self.view.is_temporary();
            let has_lab = self.current_lab.is_some();
            let is_realistic = self
                .lab_state
                .as_ref()
                .is_some_and(|lab| lab.lab_type == LabType::Realistic)
                || self
                    .current_lab
                    .as_ref()
                    .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                    .is_some_and(|lab| lab.lab_type == LabType::Realistic);
            if !temporary {
                for view in View::DOCUMENTS {
                    if view == View::Budget && !is_realistic {
                        continue;
                    }
                    let enabled = view.is_available(has_lab, is_realistic);
                    let (icon, label) = match view {
                        View::Topology => {
                            let suffix = self
                                .current_lab
                                .as_ref()
                                .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                                .map(|lab| format!(": {}", shorten_label(&lab.name, 22)))
                                .unwrap_or_default();
                            (
                                egui_phosphor::regular::SHARE_NETWORK,
                                format!("{}{}", view.label(), suffix),
                            )
                        }
                        View::Welcome => (egui_phosphor::regular::HOUSE, view.label().to_string()),
                        View::Machines => {
                            (egui_phosphor::regular::DESKTOP, view.label().to_string())
                        }
                        View::Network => (egui_phosphor::regular::BRIDGE, view.label().to_string()),
                        View::Resources => (
                            egui_phosphor::regular::FOLDER_OPEN,
                            view.label().to_string(),
                        ),
                        View::Budget => {
                            (egui_phosphor::regular::CALCULATOR, view.label().to_string())
                        }
                        _ => (egui_phosphor::regular::CIRCLE, view.label().to_string()),
                    };
                    let tooltip = if enabled {
                        match view.document_number() {
                            Some(number) if number <= 6 => {
                                format!("Ir a {} (Ctrl+{number})", view.label())
                            }
                            _ => format!("Ir a {}", view.label()),
                        }
                    } else {
                        "Abre un laboratorio para ver esta vista".to_string()
                    };
                    if document_tab_button(ui, icon, &label, self.view == view, enabled, &tooltip) {
                        self.view = view;
                    }
                }
            }

            if temporary {
                // Las vistas temporales (Ajustes/Plugins) sustituyen las
                // pestañas de documento del laboratorio por la suya propia.
                let (icon, label) = if self.view == View::Plugins {
                    (egui_phosphor::regular::PLUGS, "Plugins")
                } else {
                    (egui_phosphor::regular::GEAR, "Ajustes")
                };
                document_tab_button(ui, icon, label, true, true, "Vista temporal");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(format!(
                            "{}  Volver al espacio de trabajo",
                            egui_phosphor::regular::ARROW_LEFT
                        ))
                        .on_hover_text("Cerrar esta vista temporal y volver al laboratorio")
                        .clicked()
                    {
                        self.return_to_workspace();
                    }
                });
            }
        });
    }

    /// Cuerpo del ribbon: grupos de comandos de la pestaña activa o del
    /// explorador de recursos cuando esa es la vista activa.
    pub(super) fn show_ribbon_body(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(SPACE_XS);
            if self.view.has_contextual_ribbon() {
                match self.view {
                    View::Resources => self.ribbon_resources(ui),
                    View::Settings => self.ribbon_settings(ui),
                    View::Plugins => self.ribbon_plugins(ui),
                    _ => {}
                }
            } else {
                match self.ribbon_tab {
                    RibbonTab::Home => self.ribbon_home(ui),
                    RibbonTab::Topology => self.ribbon_topology(ui),
                    RibbonTab::Simulation => self.ribbon_simulation(ui),
                    RibbonTab::Diagnostics => self.ribbon_diagnostics(ui),
                    RibbonTab::View => self.ribbon_view(ui),
                }
            }
        });
    }

    /// Vuelve al espacio de trabajo del laboratorio activo o a Inicio si no
    /// hay ninguno abierto.
    fn return_to_workspace(&mut self) {
        self.view = if self.current_lab.is_some() {
            View::Topology
        } else {
            View::Welcome
        };
    }

    /// Ribbon contextual de ajustes: apariencia, entorno y navegación.
    fn ribbon_settings(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Apariencia", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::PALETTE,
                "Siguiente tema",
                true,
                "Cambiar al siguiente tema disponible (Ctrl+Mayús+T)",
            ) {
                let ctx = ui.ctx().clone();
                self.cycle_theme(&ctx);
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROWS_CLOCKWISE,
                "Recargar temas",
                true,
                "Volver a cargar los temas personalizados de <home>/temas",
            ) {
                self.reload_custom_themes();
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Entorno", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::WRENCH,
                "Ejecutar preflight",
                true,
                "Volver a ejecutar las comprobaciones del entorno",
            ) {
                self.refresh_preflight();
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Navegación", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROW_LEFT,
                "Volver",
                true,
                "Cerrar Ajustes y volver al espacio de trabajo",
            ) {
                self.return_to_workspace();
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_OPEN,
                "Recursos",
                true,
                "Abrir el explorador de la biblioteca",
            ) {
                self.view = View::Resources;
            }
        });
    }

    /// Ribbon contextual de plugins: refresco y acceso a ajustes/volver.
    fn ribbon_plugins(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Plugins", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROWS_CLOCKWISE,
                "Refrescar plugins",
                true,
                "Volver a descubrir los plugins disponibles",
            ) {
                self.refresh_plugins();
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::LIST_CHECKS,
                "Refrescar ejecuciones",
                true,
                "Actualizar la lista de ejecuciones de plugins",
            ) {
                self.refresh_jobs();
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Navegación", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::GEAR,
                "Ajustes",
                true,
                "Abrir las preferencias y el preflight del entorno",
            ) {
                self.view = View::Settings;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROW_LEFT,
                "Volver",
                true,
                "Cerrar Plugins y volver al espacio de trabajo",
            ) {
                self.return_to_workspace();
            }
        });
    }

    /// Ribbon contextual «Recursos»: navegación (subir, migas, actualizar),
    /// acciones de biblioteca y filtrado/orden, con el área central despejada.
    fn ribbon_resources(&mut self, ui: &mut egui::Ui) {
        let current = self.resource_current.clone();
        let parent = if current.is_empty() {
            None
        } else {
            Some(match current.rsplit_once('/') {
                Some((parent, _)) => parent.to_string(),
                None => String::new(),
            })
        };
        let mut navigate: Option<String> = None;
        let mut refresh = false;

        Self::ribbon_group(ui, "Navegación", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROW_UP,
                "Subir",
                parent.is_some(),
                "Subir a la carpeta superior",
            ) {
                if let Some(parent) = parent.clone() {
                    navigate = Some(parent);
                }
            }
            ui.add_space(SPACE_XS);
            ui.vertical(|ui| {
                ui.add_space(SPACE_XS);
                ui.label(
                    egui::RichText::new(format!("{} Ruta", egui_phosphor::regular::FOLDER_OPEN))
                        .small()
                        .color(palette().muted),
                );
                egui::ScrollArea::horizontal()
                    .id_salt("resources-ribbon-breadcrumb")
                    .auto_shrink([false, true])
                    .max_width(320.0)
                    .max_height(28.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui
                                .selectable_label(current.is_empty(), "Biblioteca")
                                .on_hover_text("Raíz de la biblioteca de recursos")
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
                                ui.label(egui::RichText::new("/").color(palette().muted));
                                let is_current = prefix == current;
                                if ui
                                    .selectable_label(is_current, part)
                                    .on_hover_text(format!("/{prefix}"))
                                    .clicked()
                                    && !is_current
                                {
                                    navigate = Some(prefix.clone());
                                }
                            }
                        });
                    });
            });
            ui.add_space(SPACE_XS);
            if ribbon_button(
                ui,
                egui_phosphor::regular::ARROWS_CLOCKWISE,
                "Actualizar",
                true,
                "Recargar la carpeta actual y el árbol de carpetas",
            ) {
                refresh = true;
            }
        });
        if refresh {
            self.refresh_resources();
        }
        if let Some(path) = navigate {
            self.open_resource_dir(path);
            return;
        }

        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Biblioteca", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_PLUS,
                "Nueva carpeta",
                true,
                "Crear una carpeta en la ubicación actual",
            ) {
                self.resource_new_folder = Some(ResourceNewFolderDialog {
                    parent: self.resource_current.clone(),
                    name: String::new(),
                });
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::UPLOAD_SIMPLE,
                "Subir archivo",
                true,
                "Subir una ISO, imagen qcow2, disco img o topología JSON",
            ) {
                self.resource_upload = Some(ResourceUploadDialog {
                    dir: self.resource_current.clone(),
                    path: String::new(),
                    overwrite: false,
                });
            }
            let has_lab = self.current_lab.is_some();
            if ribbon_button(
                ui,
                egui_phosphor::regular::EXPORT,
                "Exportar lab",
                has_lab,
                "Guardar la topología del laboratorio activo en la biblioteca",
            ) {
                self.open_resource_export_dialog();
            }
        });

        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Filtrado", |ui| {
            ui.vertical(|ui| {
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} Buscar:",
                            egui_phosphor::regular::MAGNIFYING_GLASS
                        ))
                        .small()
                        .color(palette().muted),
                    );
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.resource_search)
                            .desired_width(170.0)
                            .hint_text("Nombre o ruta"),
                    );
                    if self.focus_resource_search {
                        search.request_focus();
                        self.focus_resource_search = false;
                    }
                    search.on_hover_text("Buscar por nombre o ruta (Ctrl+F)");
                    if !self.resource_search.is_empty()
                        && ui
                            .small_button(egui_phosphor::regular::X)
                            .on_hover_text("Limpiar búsqueda")
                            .clicked()
                    {
                        self.resource_search.clear();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Ordenar:")
                            .small()
                            .color(palette().muted),
                    );
                    egui::ComboBox::from_id_salt("resources-ribbon-sort")
                        .selected_text(self.resource_sort.label())
                        .width(110.0)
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
            });
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if self.resource_inflight || self.resource_tree_inflight {
                ui.spinner();
            }
        });
    }

    fn ribbon_home(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Laboratorio", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::PLUS,
                "Nuevo lab",
                true,
                "Crear un laboratorio nuevo (Ctrl+N)",
            ) {
                self.open_new_lab_dialog();
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_OPEN,
                "Importar",
                true,
                "Abrir Recursos para importar una topología JSON o subir archivos",
            ) {
                self.view = View::Resources;
            }
            let has_lab = self.current_lab.is_some();
            if ribbon_small(
                ui,
                egui_phosphor::regular::UPLOAD_SIMPLE,
                "Exportar",
                has_lab,
                "Exportar la topología del laboratorio activo a la biblioteca",
            ) {
                self.open_resource_export_dialog();
            }
        });
        let lab_type = self
            .lab_state
            .as_ref()
            .map(|lab| lab.lab_type)
            .unwrap_or_default();
        let capabilities = lab_capabilities(lab_type);
        Self::ribbon_separator(ui);
        Self::ribbon_group(
            ui,
            if capabilities.commercial_equipment {
                "Equipos y enlaces"
            } else {
                "Primitivas y VMs"
            },
            |ui| {
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::DESKTOP,
                        "Nueva VM",
                        true,
                        "Crear una máquina virtual",
                    ) {
                        self.open_vm_form();
                    }
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::SHARE_NETWORK,
                        new_node_action(lab_type),
                        true,
                        if capabilities.commercial_equipment {
                            "Añadir un equipo, router, switch o Internet"
                        } else {
                            "Añadir una VM QEMU, un bridge Linux o un router netns"
                        },
                    ) {
                        self.open_node_form();
                    }
                    ui.vertical(|ui| {
                        if ribbon_small(
                            ui,
                            egui_phosphor::regular::BRIDGE,
                            "Bridge",
                            true,
                            "Crear un bridge L2",
                        ) {
                            self.bridge_name.clear();
                            self.show_new_bridge = true;
                        }
                        if ribbon_small(
                            ui,
                            egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                            "veth",
                            true,
                            "Crear un enlace veth",
                        ) {
                            self.link_name.clear();
                            self.link_peer.clear();
                            self.show_new_link = true;
                        }
                        if ribbon_small(
                            ui,
                            egui_phosphor::regular::TAG,
                            "VLAN",
                            true,
                            "Crear una VLAN 802.1Q",
                        ) {
                            self.vlan_parent = self
                                .lab_state
                                .as_ref()
                                .and_then(|lab| lab.interfaces.first())
                                .map(|iface| iface.name.clone())
                                .unwrap_or_default();
                            self.vlan_id = 10;
                            self.show_new_vlan = true;
                        }
                    });
                });
            },
        );
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Biblioteca", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_PLUS,
                "Nueva carpeta",
                true,
                "Crear una carpeta en la biblioteca de recursos",
            ) {
                self.view = View::Resources;
                self.resource_new_folder = Some(ResourceNewFolderDialog {
                    parent: self.resource_current.clone(),
                    name: String::new(),
                });
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::UPLOAD_SIMPLE,
                "Subir archivo",
                true,
                "Subir una ISO, disco qcow2, imagen o topología JSON a la biblioteca",
            ) {
                self.view = View::Resources;
                self.resource_upload = Some(ResourceUploadDialog {
                    dir: self.resource_current.clone(),
                    path: String::new(),
                    overwrite: false,
                });
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Espacio de trabajo", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::HOUSE,
                "Inicio",
                true,
                "Volver a la pantalla de inicio",
            ) {
                self.view = View::Welcome;
            }
            let has_lab = self.current_lab.is_some();
            if ribbon_button(
                ui,
                egui_phosphor::regular::SHARE_NETWORK,
                "Topología",
                has_lab,
                "Abrir la topología lógica del laboratorio",
            ) {
                self.view = View::Topology;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::DESKTOP,
                "Máquinas",
                has_lab,
                "Gestionar las máquinas virtuales",
            ) {
                self.view = View::Machines;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::BRIDGE,
                "Red",
                has_lab,
                "Gestionar bridges, veth, VLAN y uplink",
            ) {
                self.view = View::Network;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_OPEN,
                "Recursos",
                true,
                "Explorador de la biblioteca: ISOs, discos qcow2 y topologías JSON",
            ) {
                self.view = View::Resources;
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Sesión", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::TERMINAL,
                    "Terminal",
                    true,
                    "Abrir el terminal del laboratorio",
                ) {
                    self.drawer_tab = DrawerTab::Terminal;
                    self.bottom_drawer_visible = true;
                }
            });
        });
    }

    fn ribbon_topology(&mut self, ui: &mut egui::Ui) {
        let lab_type = self
            .lab_state
            .as_ref()
            .map(|lab| lab.lab_type)
            .unwrap_or_default();
        let capabilities = lab_capabilities(lab_type);
        if lab_type == LabType::Realistic {
            self.ribbon_topology_realistic(ui, capabilities);
            return;
        }
        Self::ribbon_group(
            ui,
            if capabilities.commercial_equipment {
                "Equipos y enlaces"
            } else {
                "Primitivas y enlaces"
            },
            |ui| {
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::SHARE_NETWORK,
                        new_node_action(lab_type),
                        true,
                        if capabilities.commercial_equipment {
                            "Añadir un equipo, router, switch o Internet a la topología"
                        } else {
                            "Añadir una VM QEMU, un bridge Linux o un router netns"
                        },
                    ) {
                        self.open_node_form();
                    }
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::BRIDGE,
                        "Nuevo bridge",
                        true,
                        "Crear un bridge L2",
                    ) {
                        self.bridge_name.clear();
                        self.show_new_bridge = true;
                    }
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                        "Nuevo veth",
                        true,
                        "Crear un enlace veth",
                    ) {
                        self.link_name.clear();
                        self.link_peer.clear();
                        self.show_new_link = true;
                    }
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::TAG,
                        "Nueva VLAN",
                        true,
                        "Crear una VLAN 802.1Q",
                    ) {
                        self.vlan_parent = self
                            .lab_state
                            .as_ref()
                            .and_then(|lab| lab.interfaces.first())
                            .map(|iface| iface.name.clone())
                            .unwrap_or_default();
                        self.vlan_id = 10;
                        self.show_new_vlan = true;
                    }
                });
            },
        );
        Self::ribbon_separator(ui);
        Self::ribbon_group(
            ui,
            if capabilities.commercial_equipment {
                "Cableado y cámara"
            } else {
                "Enlaces y cámara"
            },
            |ui| {
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::LINK,
                        if capabilities.commercial_equipment {
                            "Conectar puerto"
                        } else {
                            "Conectar interfaz"
                        },
                        true,
                        if capabilities.commercial_equipment {
                            "Selecciona dos puertos en el lienzo para cablearlos"
                        } else {
                            "Selecciona dos interfaces en el lienzo para conectarlas"
                        },
                    ) {
                        self.view = View::Topology;
                        self.port_pick = None;
                    }
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::ARROW_LEFT,
                        "Volver al lienzo",
                        true,
                        "Abrir la vista Topología del laboratorio",
                    ) {
                        self.view = View::Topology;
                    }
                });
            },
        );
        if capabilities.raw_primitives {
            Self::ribbon_separator(ui);
            Self::ribbon_group(ui, "Inspección", |ui| {
                let hood = self.bottom_drawer_visible && self.drawer_tab == DrawerTab::Hood;
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    if ribbon_toggle(
                        ui,
                        egui_phosphor::regular::BUG,
                        "Bajo el capó",
                        hood,
                        true,
                        "Ver bridges, taps, veth y VLAN reales del laboratorio",
                    ) {
                        if hood {
                            self.bottom_drawer_visible = false;
                        } else {
                            self.drawer_tab = DrawerTab::Hood;
                            self.bottom_drawer_visible = true;
                            self.selected_node = None;
                            self.selected_cable = None;
                        }
                    }
                });
            });
        }
    }

    /// Barra de herramientas unificada del plano realista: selección, dibujo
    /// de elementos físicos, cableado y apertura del catálogo/editor.
    fn ribbon_topology_realistic(
        &mut self,
        ui: &mut egui::Ui,
        capabilities: crate::native::app::LabCapabilities,
    ) {
        Self::ribbon_group(
            ui,
            if capabilities.commercial_equipment {
                "Equipos"
            } else {
                "Nodos"
            },
            |ui| {
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    if ribbon_button(
                        ui,
                        egui_phosphor::regular::SHARE_NETWORK,
                        new_node_action(LabType::Realistic),
                        true,
                        "Añadir un equipo, router, switch o Internet a la topología",
                    ) {
                        self.open_node_form();
                    }
                });
            },
        );
        Self::ribbon_separator(ui);
        for (group, tools) in [
            ("Selección y cableado", &RealisticTool::ALL[0..2]),
            ("Elementos físicos", &RealisticTool::ALL[2..]),
        ] {
            Self::ribbon_group(ui, group, |ui| {
                ui.add_enabled_ui(self.lab_ready(), |ui| {
                    for &tool in tools {
                        let active = self.realistic_tool == tool;
                        if ribbon_toggle(ui, tool.icon(), tool.label(), active, true, tool.hint()) {
                            self.select_realistic_tool(tool);
                            self.view = View::Topology;
                        }
                    }
                });
            });
            Self::ribbon_separator(ui);
        }
        Self::ribbon_group(ui, "Plano", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::BOOK_OPEN,
                    "Catálogo",
                    true,
                    "Abrir el catálogo comparativo de cables y medios",
                ) {
                    self.show_cable_catalog = true;
                }
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::NOTE_PENCIL,
                    "Editar plano",
                    true,
                    "Editar escala, sala, paredes, interferencias y costes del plano",
                ) {
                    if let Some(lab) = &self.lab_state {
                        self.realistic_plan_editor = Some(lab.logical.realistic.clone());
                        self.realistic_plan_undo.clear();
                        self.realistic_plan_redo.clear();
                        self.realistic_plan_force = false;
                        self.realistic_editor_last = Some(lab.logical.realistic.clone());
                    }
                    self.view = View::Topology;
                }
            });
        });
    }

    fn ribbon_simulation(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Ejecución", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::PLAY,
                    "Iniciar todas",
                    true,
                    "Arrancar todas las VMs (F5)",
                ) {
                    self.run_all_vms("start");
                }
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::STOP,
                    "Detener todas",
                    true,
                    "Detener todas las VMs (Shift+F5)",
                ) {
                    self.run_all_vms("stop");
                }
            });
            if ribbon_small(
                ui,
                egui_phosphor::regular::ARROWS_CLOCKWISE,
                "Refrescar",
                true,
                "Refrescar laboratorios y estado del laboratorio",
            ) {
                self.refresh_labs();
                self.refresh_state();
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Instantánea", |ui| {
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::CAMERA,
                    "Topología",
                    true,
                    "Guardar o restaurar instantáneas de la topología",
                ) {
                    self.topo_snap_name.clear();
                    self.show_topo_snaps = true;
                    self.refresh_topo_snaps();
                }
            });
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Validación", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::CHECK_CIRCLE,
                "Validar entorno",
                true,
                "Ejecutar el preflight del entorno",
            ) {
                self.refresh_preflight();
                self.view = View::Settings;
            }
        });
    }

    fn ribbon_diagnostics(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Herramientas", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::WRENCH,
                "Preflight",
                true,
                "Ver el resultado del preflight del entorno",
            ) {
                self.refresh_preflight();
                self.view = View::Settings;
            }
            ui.add_enabled_ui(self.lab_ready(), |ui| {
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::TERMINAL,
                    "Terminal",
                    true,
                    "Abrir el terminal del laboratorio",
                ) {
                    self.drawer_tab = DrawerTab::Terminal;
                    self.bottom_drawer_visible = true;
                }
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::LIST_CHECKS,
                    "Auditoría",
                    true,
                    "Ver los eventos de auditoría del laboratorio",
                ) {
                    self.drawer_tab = DrawerTab::Audit;
                    self.bottom_drawer_visible = true;
                }
                if ribbon_button(
                    ui,
                    egui_phosphor::regular::BUG,
                    "Bajo el capó",
                    true,
                    "Inspección técnica secundaria: bridges, taps, veth y VLAN reales del laboratorio",
                ) {
                    self.drawer_tab = DrawerTab::Hood;
                    self.bottom_drawer_visible = true;
                    self.selected_node = None;
                    self.selected_cable = None;
                }
            });
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Extensiones", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::PLUGS,
                "Plugins",
                true,
                "Abrir el gestor de plugins",
            ) {
                self.view = View::Plugins;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::KEYBOARD,
                "Atajos",
                true,
                "Ver los atajos de teclado",
            ) {
                self.show_shortcuts = true;
            }
        });
    }

    fn ribbon_view(&mut self, ui: &mut egui::Ui) {
        Self::ribbon_group(ui, "Paneles", |ui| {
            let explorer = self.explorer_visible;
            if ribbon_toggle(
                ui,
                egui_phosphor::regular::SIDEBAR,
                "Explorador",
                explorer,
                true,
                "Mostrar u ocultar el explorador del laboratorio (Ctrl+B)",
            ) {
                self.explorer_visible = !explorer;
            }
            let inspector = self.inspector_visible;
            if ribbon_toggle(
                ui,
                egui_phosphor::regular::RECTANGLE,
                "Inspector",
                inspector,
                true,
                "Mostrar u ocultar el inspector contextual (Ctrl+I)",
            ) {
                self.inspector_visible = !inspector;
            }
            let drawer = self.bottom_drawer_visible;
            if ribbon_toggle(
                ui,
                egui_phosphor::regular::LAYOUT,
                "Cajón inferior",
                drawer,
                true,
                "Mostrar u ocultar terminal, auditoría o Bajo el capó (Ctrl+J)",
            ) {
                self.bottom_drawer_visible = !drawer;
            }
        });
        Self::ribbon_separator(ui);
        let ctx = ui.ctx().clone();
        Self::ribbon_group(ui, "Ventanas", |ui| {
            let has_lab = self.lab_ready();
            if ribbon_button(
                ui,
                egui_phosphor::regular::TERMINAL_WINDOW,
                "Seriales",
                has_lab,
                "Abrir las consolas seriales de todas las VMs en marcha",
            ) {
                self.open_running_vm_windows(&ctx, WindowKind::Serial);
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::MONITOR,
                "VNC",
                has_lab,
                "Abrir las pantallas VNC de todas las VMs en marcha con salida VNC",
            ) {
                self.open_running_vm_windows(&ctx, WindowKind::Vnc);
            }
            let has_windows = !self.windows.is_empty();
            ui.vertical(|ui| {
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::GRID_FOUR,
                    "Mosaico",
                    has_windows,
                    "Colocar las ventanas en mosaico (cuadrícula)",
                ) {
                    self.apply_layout_template(&ctx, LayoutTemplate::Grid);
                }
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::COLUMNS,
                    "Columnas",
                    has_windows,
                    "Colocar las ventanas en columnas",
                ) {
                    self.apply_layout_template(&ctx, LayoutTemplate::Columns);
                }
            });
            ui.vertical(|ui| {
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::ROWS,
                    "Filas",
                    has_windows,
                    "Colocar las ventanas en filas",
                ) {
                    self.apply_layout_template(&ctx, LayoutTemplate::Rows);
                }
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::STACK,
                    "Cascada",
                    has_windows,
                    "Colocar las ventanas en cascada",
                ) {
                    self.apply_layout_template(&ctx, LayoutTemplate::Cascade);
                }
            });
            ui.vertical(|ui| {
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::FLOPPY_DISK,
                    "Guardar",
                    has_windows,
                    "Guardar la disposición actual de las ventanas",
                ) {
                    self.save_window_layout();
                }
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::FOLDER_OPEN,
                    "Aplicar",
                    has_windows && !self.window_prefs.saved_layout.is_empty(),
                    "Aplicar la disposición guardada a las ventanas abiertas",
                ) {
                    self.apply_saved_window_layout(&ctx);
                }
            });
            ui.vertical(|ui| {
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE,
                    "Restablecer",
                    has_windows,
                    "Recolocar las ventanas en cascada con su tamaño inicial",
                ) {
                    self.reset_window_layout(&ctx);
                }
                let mode = self.window_prefs.mode;
                let next_mode = match mode {
                    WindowMode::Floating => WindowMode::Native,
                    WindowMode::Native => WindowMode::Floating,
                };
                if ribbon_small(
                    ui,
                    egui_phosphor::regular::APP_WINDOW,
                    mode.short_label(),
                    true,
                    &format!(
                        "Modo actual: {}. Clic para cambiar a {}",
                        mode.label(),
                        next_mode.label()
                    ),
                ) {
                    self.set_window_mode(next_mode);
                }
            });
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Presentación", |ui| {
            let (icon, label, tip) = if self.ribbon_collapsed {
                (
                    egui_phosphor::regular::CARET_DOWN,
                    "Expandir ribbon",
                    "Mostrar el cuerpo del ribbon (Ctrl+F1)",
                )
            } else {
                (
                    egui_phosphor::regular::CARET_UP,
                    "Contraer ribbon",
                    "Ocultar el cuerpo del ribbon y dejar solo las pestañas (Ctrl+F1)",
                )
            };
            if ribbon_button(ui, icon, label, true, tip) {
                self.ribbon_collapsed = !self.ribbon_collapsed;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::HOUSE,
                "Inicio",
                true,
                "Volver a la pantalla de inicio",
            ) {
                self.view = View::Welcome;
            }
        });
        Self::ribbon_separator(ui);
        Self::ribbon_group(ui, "Configuración", |ui| {
            if ribbon_button(
                ui,
                egui_phosphor::regular::GEAR,
                "Ajustes",
                true,
                "Preferencias y preflight del entorno (Ctrl+,)",
            ) {
                self.view = View::Settings;
            }
            if ribbon_button(
                ui,
                egui_phosphor::regular::FOLDER_OPEN,
                "Recursos",
                true,
                "Explorador de la biblioteca: ISOs, discos qcow2 y topologías JSON",
            ) {
                self.view = View::Resources;
            }
        });
    }

    /// Grupo del ribbon con etiqueta centrada exclusivamente bajo su bloque.
    fn ribbon_group(ui: &mut egui::Ui, title: &str, add_controls: impl FnOnce(&mut egui::Ui)) {
        ui.vertical(|ui| {
            ui.set_min_height(RIBBON_GROUP_HEIGHT);
            let controls = ui.horizontal(|ui| {
                ui.set_min_height(60.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                add_controls(ui);
            });
            let group_width = controls.response.rect.width().max(60.0);
            ui.add_space(3.0);
            let label_font = egui::FontId::proportional(10.5);
            let label_width = ui
                .painter()
                .layout_no_wrap(title.to_string(), label_font.clone(), palette().muted)
                .size()
                .x
                + SPACE_SM;
            let width = group_width.max(label_width);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 14.0), egui::Sense::hover());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                title,
                label_font,
                palette().muted,
            );
        });
    }

    fn ribbon_separator(ui: &mut egui::Ui) {
        ui.add_space(SPACE_XS);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(1.0, RIBBON_GROUP_HEIGHT - SPACE_SM),
            egui::Sense::hover(),
        );
        ui.painter().vline(
            rect.center().x,
            rect.y_range(),
            egui::Stroke::new(1.0, palette().border),
        );
        ui.add_space(SPACE_XS);
    }

    fn lab_ready(&self) -> bool {
        self.current_lab.is_some() && self.lab_state.is_some()
    }
}

fn ribbon_small(ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool, tooltip: &str) -> bool {
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(format!("{icon}  {label}")).min_size(egui::vec2(78.0, 0.0)),
    );
    let response = if enabled {
        response.on_hover_text(tooltip)
    } else {
        response.on_disabled_hover_text(format!("{tooltip} · Requiere un laboratorio abierto"))
    };
    help::note(ui, &response, tooltip);
    if enabled {
        let details = help::detail_for(label, tooltip);
        response.clicked() && !help::register(ui, &response, label, tooltip, &details)
    } else {
        false
    }
}

fn ribbon_tab_button(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(13.0);
    let text_color = if active {
        palette().header_text
    } else {
        palette().header_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_color);
    let width = (galley.size().x + 26.0).max(62.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, TAB_HEIGHT), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));

    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            egui::CornerRadius {
                nw: RADIUS_SM,
                ne: RADIUS_SM,
                sw: 0,
                se: 0,
            },
            palette().ribbon_fill,
        );
        painter.line_segment(
            [
                egui::pos2(rect.left() + 6.0, rect.top() + 1.0),
                egui::pos2(rect.right() - 6.0, rect.top() + 1.0),
            ],
            egui::Stroke::new(2.0, palette().accent),
        );
    } else if response.is_pointer_button_down_on() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(RADIUS_SM),
            palette().header_dark,
        );
    } else if response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(RADIUS_SM),
            palette().tab_hover,
        );
    }
    let text_pos = egui::pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(text_pos, galley, text_color);
    response.clicked()
}

fn document_tab_button(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> bool {
    let font = egui::FontId::proportional(12.5);
    let text = format!("{icon}  {label}");
    let text_color = if !enabled {
        palette().disabled_text
    } else if active {
        palette().header_text
    } else {
        palette().muted
    };
    let galley = ui.painter().layout_no_wrap(text, font, text_color);
    let width = (galley.size().x + 22.0).max(78.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, label));
    let painter = ui.painter();
    if active {
        painter.rect_filled(
            rect,
            egui::CornerRadius {
                nw: RADIUS_SM,
                ne: RADIUS_SM,
                sw: 0,
                se: 0,
            },
            palette().canvas_fill,
        );
        painter.line_segment(
            [
                egui::pos2(rect.left() + 4.0, rect.top() + 1.0),
                egui::pos2(rect.right() - 4.0, rect.top() + 1.0),
            ],
            egui::Stroke::new(2.0, palette().accent),
        );
    } else if enabled && response.hovered() {
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(RADIUS_SM),
            palette().ribbon_hover,
        );
    }
    let text_pos = egui::pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(text_pos, galley, text_color);
    let response = response.on_hover_text(tooltip);
    enabled && response.clicked()
}

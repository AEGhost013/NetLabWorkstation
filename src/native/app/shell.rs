//! Composición de la ventana principal y atajos globales.

use super::*;
use eframe::egui;

/// Acción ejecutable mediante un atajo global de teclado.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::native) enum ShortcutAction {
    Home,
    NewLab,
    ToggleExplorer,
    ToggleInspector,
    ToggleDrawer,
    ToggleRibbon,
    Settings,
    Resources,
    Search,
    PreviousDocument,
    NextDocument,
    Document(usize),
    StartAll,
    StopAll,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Tool(RealisticTool),
    Delete,
    Cancel,
    Rename,
    CycleTheme,
    WhatIsThis,
}

/// Definición única de un atajo: teclas visibles, descripción y enlaces
/// egui que lo disparan. Alimenta el manejador y el diálogo de ayuda.
pub(in crate::native) struct ShortcutSpec {
    pub action: ShortcutAction,
    pub keys: &'static str,
    pub label: &'static str,
    pub bindings: &'static [egui::KeyboardShortcut],
}

const fn sc(modifiers: egui::Modifiers, key: egui::Key) -> egui::KeyboardShortcut {
    egui::KeyboardShortcut::new(modifiers, key)
}

const CTRL_SHIFT: egui::Modifiers = egui::Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: false,
};

/// Orden de prioridad: los atajos con más modificadores van antes que sus
/// variantes simples (p. ej. `Shift+F5` antes de `F5`).
pub(in crate::native) const SHORTCUTS: &[ShortcutSpec] = &[
    ShortcutSpec {
        action: ShortcutAction::WhatIsThis,
        keys: "Shift+F1",
        label: "Modo ¿Qué es esto?",
        bindings: &[sc(egui::Modifiers::SHIFT, egui::Key::F1)],
    },
    ShortcutSpec {
        action: ShortcutAction::Home,
        keys: "Ctrl+H",
        label: "Pantalla de inicio",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::H)],
    },
    ShortcutSpec {
        action: ShortcutAction::NewLab,
        keys: "Ctrl+N",
        label: "Nuevo laboratorio",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::N)],
    },
    ShortcutSpec {
        action: ShortcutAction::ToggleExplorer,
        keys: "Ctrl+B",
        label: "Mostrar/ocultar explorador",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::B)],
    },
    ShortcutSpec {
        action: ShortcutAction::ToggleInspector,
        keys: "Ctrl+I",
        label: "Mostrar/ocultar inspector",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::I)],
    },
    ShortcutSpec {
        action: ShortcutAction::ToggleDrawer,
        keys: "Ctrl+J",
        label: "Mostrar/ocultar cajón inferior",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::J)],
    },
    ShortcutSpec {
        action: ShortcutAction::ToggleRibbon,
        keys: "Ctrl+F1",
        label: "Colapsar/expandir ribbon",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::F1)],
    },
    ShortcutSpec {
        action: ShortcutAction::Settings,
        keys: "Ctrl+,",
        label: "Ajustes",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Comma)],
    },
    ShortcutSpec {
        action: ShortcutAction::CycleTheme,
        keys: "Ctrl+Mayús+T",
        label: "Cambiar al siguiente tema",
        bindings: &[sc(CTRL_SHIFT, egui::Key::T)],
    },
    ShortcutSpec {
        action: ShortcutAction::Resources,
        keys: "Ctrl+R",
        label: "Recursos",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::R)],
    },
    ShortcutSpec {
        action: ShortcutAction::Search,
        keys: "Ctrl+F",
        label: "Buscar en Recursos o Inicio",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::F)],
    },
    ShortcutSpec {
        action: ShortcutAction::PreviousDocument,
        keys: "Ctrl+RePág",
        label: "Documento anterior",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::PageUp)],
    },
    ShortcutSpec {
        action: ShortcutAction::NextDocument,
        keys: "Ctrl+AvPág",
        label: "Documento siguiente",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::PageDown)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(1),
        keys: "Ctrl+1",
        label: "Ir a Inicio",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num1)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(2),
        keys: "Ctrl+2",
        label: "Ir a Topología",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num2)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(3),
        keys: "Ctrl+3",
        label: "Ir a Máquinas",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num3)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(4),
        keys: "Ctrl+4",
        label: "Ir a Red",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num4)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(5),
        keys: "Ctrl+5",
        label: "Ir a Recursos",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num5)],
    },
    ShortcutSpec {
        action: ShortcutAction::Document(6),
        keys: "Ctrl+6",
        label: "Ir a Presupuesto (solo laboratorio realista)",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num6)],
    },
    ShortcutSpec {
        action: ShortcutAction::StopAll,
        keys: "Shift+F5",
        label: "Detener todas las VMs",
        bindings: &[sc(egui::Modifiers::SHIFT, egui::Key::F5)],
    },
    ShortcutSpec {
        action: ShortcutAction::StartAll,
        keys: "F5",
        label: "Iniciar todas las VMs",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::F5)],
    },
    ShortcutSpec {
        action: ShortcutAction::ZoomIn,
        keys: "Ctrl++ / Ctrl+=",
        label: "Acercar el lienzo activo",
        bindings: &[
            sc(egui::Modifiers::CTRL, egui::Key::Plus),
            sc(egui::Modifiers::CTRL, egui::Key::Equals),
        ],
    },
    ShortcutSpec {
        action: ShortcutAction::ZoomOut,
        keys: "Ctrl+-",
        label: "Alejar el lienzo activo",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Minus)],
    },
    ShortcutSpec {
        action: ShortcutAction::ZoomReset,
        keys: "Ctrl+0",
        label: "Centrar el lienzo activo",
        bindings: &[sc(egui::Modifiers::CTRL, egui::Key::Num0)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Select),
        keys: "V",
        label: "Herramienta Seleccionar/Mover",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::V)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Cable),
        keys: "C",
        label: "Herramienta Dibujar cable",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::C)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Wall),
        keys: "W",
        label: "Herramienta Dibujar pared",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::W)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Door),
        keys: "D",
        label: "Herramienta Colocar puerta/paso",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::D)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Tray),
        keys: "B",
        label: "Herramienta Dibujar bandeja",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::B)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::Emi),
        keys: "E",
        label: "Herramienta Dibujar interferencia EMI",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::E)],
    },
    ShortcutSpec {
        action: ShortcutAction::Tool(RealisticTool::PowerLine),
        keys: "L",
        label: "Herramienta Dibujar línea eléctrica",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::L)],
    },
    ShortcutSpec {
        action: ShortcutAction::Delete,
        keys: "Supr",
        label: "Eliminar la selección (con confirmación)",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::Delete)],
    },
    ShortcutSpec {
        action: ShortcutAction::Rename,
        keys: "F2",
        label: "Renombrar recurso seleccionado",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::F2)],
    },
    ShortcutSpec {
        action: ShortcutAction::Cancel,
        keys: "Esc",
        label: "Cancelar cableado o deseleccionar",
        bindings: &[sc(egui::Modifiers::NONE, egui::Key::Escape)],
    },
];

impl NativeApp {
    pub(super) fn show_shell(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.handle_shortcuts(ctx);

        // Cabecera azul del Tema Flat: barra de título + pestañas del ribbon.
        egui::Panel::top("app-header")
            .frame(
                egui::Frame::new()
                    .fill(palette().header_fill)
                    .stroke(egui::Stroke::new(1.0, palette().header_dark))
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.set_min_height(TITLE_BAR_HEIGHT);
                    self.show_title_bar(ui);
                });
                ui.add_space(SPACE_XS);
                ui.horizontal(|ui| {
                    ui.set_min_height(TAB_HEIGHT);
                    self.show_ribbon_tabs(ui);
                });
            });

        // Cuerpo del ribbon (se oculta al contraerlo con Ctrl+F1 o el botón).
        if !self.ribbon_collapsed {
            egui::Panel::top("ribbon")
                .frame(
                    egui::Frame::new()
                        .fill(palette().ribbon_fill)
                        .stroke(egui::Stroke::new(1.0, palette().border))
                        .inner_margin(egui::Margin::symmetric(8, 6)),
                )
                .show(ui, |ui| self.show_ribbon_body(ui));
        }

        // Pestañas de documento: Lógica, Máquinas, Red y Recursos del lab.
        egui::Panel::top("document-tabs")
            .frame(
                egui::Frame::new()
                    .fill(palette().menu_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(6, 3)),
            )
            .show(ui, |ui| {
                self.show_document_tabs(ui);
            });

        let workspace = self.view != View::Welcome && self.current_lab.is_some();
        egui::Panel::bottom("status-bar")
            .frame(
                egui::Frame::new()
                    .fill(palette().status_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| self.show_status_bar(ui));
        if workspace && self.bottom_drawer_visible {
            self.show_bottom_drawer(ui);
        }
        // Los paneles laterales del laboratorio (explorador e inspector) solo
        // aplican a las vistas que forman parte del espacio de trabajo del lab;
        // Recursos, Ajustes y Plugins ocupan todo el ancho.
        let lab_side_panels = workspace && self.view.uses_lab_workspace();
        if lab_side_panels && self.explorer_visible {
            self.show_explorer_panel(ui);
        }
        if lab_side_panels && self.inspector_visible {
            self.show_inspector_panel(ui);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette().canvas_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| match self.view {
                View::Welcome => self.show_welcome(ui),
                View::Topology => self.view_topology(ui),
                View::Machines => self.view_machines(ui),
                View::Network => self.view_network(ui),
                View::Resources => self.view_resource_explorer(ui),
                View::Budget => self.view_realistic_budget(ui),
                View::Settings => self.view_settings(ui),
                View::Plugins => self.view_plugins(ui),
            });

        self.show_help_windows(ctx);
    }

    /// `true` si hay un diálogo modal abierto que debe recibir las teclas.
    fn any_modal_dialog_open(&self) -> bool {
        self.show_new_lab
            || self.show_vm_form
            || self.show_node_form
            || self.router_form.is_some()
            || self.show_uplink
            || self.show_new_bridge
            || self.show_new_link
            || self.show_new_vlan
            || self.show_topo_snaps
            || self.node_appearance.is_some()
            || self.node_rename.is_some()
            || self.snapshot_vm.is_some()
            || self.iso_edit_vm.is_some()
            || self.shared_edit_vm.is_some()
            || self.vm_config_edit.is_some()
            || self.resource_new_folder.is_some()
            || self.resource_rename.is_some()
            || self.resource_transfer.is_some()
            || self.resource_upload.is_some()
            || self.resource_download.is_some()
            || self.resource_export.is_some()
            || self.resource_import.is_some()
            || self.resource_vm.is_some()
            || self.confirm.is_some()
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.any_modal_dialog_open() {
            return;
        }
        // Con un menú contextual abierto, Escape y el resto de teclas los
        // gestiona egui; no deben disparar acciones de fondo.
        if ctx.any_popup_open() {
            return;
        }
        let fired = ctx.input_mut(|input| {
            let mut fired = Vec::new();
            for spec in SHORTCUTS {
                let mut pressed = false;
                for binding in spec.bindings {
                    if input.consume_shortcut(binding) {
                        pressed = true;
                    }
                }
                if pressed {
                    fired.push(spec.action);
                }
            }
            fired
        });
        for action in fired {
            self.apply_shortcut(action, ctx);
        }
    }

    fn apply_shortcut(&mut self, action: ShortcutAction, ctx: &egui::Context) {
        let has_lab = self.current_lab.is_some();
        let is_realistic = self
            .lab_state
            .as_ref()
            .is_some_and(|lab| lab.lab_type == crate::protocol::LabType::Realistic)
            || self
                .current_lab
                .as_ref()
                .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
                .is_some_and(|lab| lab.lab_type == crate::protocol::LabType::Realistic);
        match action {
            ShortcutAction::Home => self.view = View::Welcome,
            ShortcutAction::NewLab => {
                self.open_new_lab_dialog();
            }
            ShortcutAction::ToggleExplorer => self.explorer_visible = !self.explorer_visible,
            ShortcutAction::ToggleInspector => self.inspector_visible = !self.inspector_visible,
            ShortcutAction::ToggleDrawer => {
                self.bottom_drawer_visible = !self.bottom_drawer_visible
            }
            ShortcutAction::ToggleRibbon => self.ribbon_collapsed = !self.ribbon_collapsed,
            ShortcutAction::Settings => self.view = View::Settings,
            ShortcutAction::Resources => self.view = View::Resources,
            ShortcutAction::Search => match self.view {
                View::Resources => self.focus_resource_search = true,
                View::Welcome => self.focus_welcome_filter = true,
                _ => {
                    self.view = View::Resources;
                    self.focus_resource_search = true;
                }
            },
            ShortcutAction::PreviousDocument => {
                if let Some(view) = View::cycle_document(self.view, has_lab, is_realistic, true) {
                    self.view = view;
                }
            }
            ShortcutAction::NextDocument => {
                if let Some(view) = View::cycle_document(self.view, has_lab, is_realistic, false) {
                    self.view = view;
                }
            }
            ShortcutAction::Document(number) => {
                if let Some(view) = View::from_document_number(number) {
                    if view.is_available(has_lab, is_realistic) {
                        self.view = view;
                    }
                }
            }
            ShortcutAction::StartAll => self.run_all_vms("start"),
            ShortcutAction::StopAll => self.run_all_vms("stop"),
            ShortcutAction::ZoomIn => self.zoom_active_canvas(1.15, false),
            ShortcutAction::ZoomOut => self.zoom_active_canvas(0.85, false),
            ShortcutAction::ZoomReset => self.zoom_active_canvas(1.0, true),
            ShortcutAction::Tool(tool) => {
                let realistic = self
                    .lab_state
                    .as_ref()
                    .is_some_and(|lab| lab.lab_type == crate::protocol::LabType::Realistic);
                if realistic {
                    self.select_realistic_tool(tool);
                    if self.view != View::Topology {
                        self.view = View::Topology;
                    }
                }
            }
            ShortcutAction::Delete => self.delete_selected(),
            ShortcutAction::Rename => self.rename_selected_resource(),
            ShortcutAction::Cancel => self.cancel_selection_or_help(),
            ShortcutAction::CycleTheme => self.cycle_theme(ctx),
            ShortcutAction::WhatIsThis => {
                self.help_mode = !self.help_mode;
                self.help_popup = None;
                help::sync_mode(ctx, self.help_mode);
            }
        }
    }

    /// `true` si el zoom activo corresponde al lienzo «Bajo el capó» del cajón.
    pub(in crate::native) fn hood_canvas_active(&self) -> bool {
        self.bottom_drawer_visible
            && self.drawer_tab == DrawerTab::Hood
            && self.view != View::Resources
            && self.current_lab.is_some()
    }

    /// Factor de zoom del lienzo visible actualmente.
    pub(in crate::native) fn active_canvas_zoom(&self) -> f32 {
        if self.view == View::Topology && self.current_lab.is_some() {
            self.topo_zoom.clamp(0.25, 4.0)
        } else if self.hood_canvas_active() {
            self.hood_zoom.clamp(0.25, 4.0)
        } else {
            1.0
        }
    }

    /// Fija el zoom absoluto del lienzo activo; con `reset_pan` también
    /// restablece el desplazamiento al origen.
    pub(in crate::native) fn set_active_zoom(&mut self, zoom: f32, reset_pan: bool) {
        let zoom = zoom.clamp(0.25, 4.0);
        if self.view == View::Topology && self.current_lab.is_some() {
            self.topo_zoom = zoom;
            if reset_pan {
                self.topo_pan = egui::Vec2::ZERO;
                if self.realistic_view_3d {
                    self.realistic_camera_key = None;
                    self.realistic_camera = crate::native::scene3d::Camera3D::from_preset(
                        self.realistic_camera_preset,
                        10.0,
                        8.0,
                    );
                }
            }
        } else if self.hood_canvas_active() {
            self.hood_zoom = zoom;
            if reset_pan {
                self.hood_pan = egui::Vec2::ZERO;
            }
        }
    }

    /// Aplica zoom (o lo restablece con paneo a cero) al lienzo visible:
    /// topología lógica o «Bajo el capó» cuando el cajón está en esa pestaña.
    fn zoom_active_canvas(&mut self, factor: f32, reset: bool) {
        if reset {
            self.set_active_zoom(1.0, true);
        } else {
            let current = self.active_canvas_zoom();
            self.set_active_zoom(current * factor, false);
        }
    }

    fn cancel_selection_or_help(&mut self) {
        if self.help_mode {
            self.help_mode = false;
            return;
        }
        if self.help_popup.take().is_some() {
            return;
        }
        if self.show_shortcuts {
            self.show_shortcuts = false;
            return;
        }
        if self.show_about {
            self.show_about = false;
            return;
        }
        if self.drag_connect.take().is_some() {
            return;
        }
        if self.port_pick.take().is_some() {
            return;
        }
        let had_selection = self.selected_node.take().is_some()
            | self.selected_cable.take().is_some()
            | self.hood_selected.take().is_some()
            | self.resource_selected.take().is_some();
        self.topology_context = None;
        if had_selection {
            self.drag_node = None;
            self.hood_drag = None;
            return;
        }
        if matches!(self.view, View::Settings | View::Plugins) {
            self.view = if self.current_lab.is_some() {
                View::Topology
            } else {
                View::Welcome
            };
        }
    }

    /// Supr: elimina la selección contextual activa pidiendo confirmación
    /// (nunca actúa mientras se escribe en un campo o terminal).
    fn delete_selected(&mut self) {
        if self.view == View::Resources {
            let Some(path) = self.resource_selected.clone() else {
                return;
            };
            let Some(listing) = self.resource_listing.clone() else {
                return;
            };
            let Some(entry) = listing.entries.iter().find(|e| e.path == path).cloned() else {
                return;
            };
            if crate::native::views::is_protected_resource_path(&entry.path) {
                self.toast(
                    "Las carpetas base de la biblioteca están protegidas y no se pueden eliminar",
                    true,
                );
                return;
            }
            self.confirm_action(ConfirmAction::DeleteResource {
                path: entry.path,
                name: entry.name,
                is_dir: entry.kind == crate::resources::ResourceKind::Dir,
            });
            return;
        }
        if self.view == View::Topology {
            if let Some(lab_id) = self.current_lab.clone() {
                if let Some(node_id) = self.selected_node.clone() {
                    if let Some(node) = self
                        .lab_state
                        .as_ref()
                        .and_then(|lab| lab.logical.nodes.iter().find(|n| n.id == node_id))
                    {
                        let name = node.name.clone();
                        self.confirm_action(ConfirmAction::DeleteNode {
                            lab: lab_id,
                            node: node_id,
                            name,
                        });
                        return;
                    }
                }
                if let Some(cable_id) = self.selected_cable.clone() {
                    self.confirm_action(ConfirmAction::DisconnectCable {
                        lab: lab_id,
                        cable: cable_id,
                    });
                    return;
                }
            }
        }
        if self.bottom_drawer_visible && self.drawer_tab == DrawerTab::Hood {
            let Some((kind, name)) = self.hood_selected.clone() else {
                return;
            };
            let Some(lab_id) = self.current_lab.clone() else {
                return;
            };
            let Some(lab) = self.lab_state.as_ref() else {
                return;
            };
            match kind.as_str() {
                "vm" => {
                    if lab.vms.iter().any(|vm| vm.name == name) {
                        self.confirm_action(ConfirmAction::DeleteVm { lab: lab_id, name });
                    }
                }
                "bridge" => {
                    if let Some(bridge) = lab.bridges.iter().find(|b| b.name == name) {
                        if bridge.ports.is_empty() {
                            self.confirm_action(ConfirmAction::DeleteBridge { lab: lab_id, name });
                        } else {
                            self.toast(
                                "Un bridge con puertos no se puede eliminar; quita antes sus conexiones",
                                true,
                            );
                        }
                    }
                }
                "iface" => {
                    if let Some(iface) = lab.interfaces.iter().find(|i| i.name == name) {
                        if matches!(iface.kind.as_str(), "veth" | "vlan") {
                            self.confirm_action(ConfirmAction::DeleteLink { lab: lab_id, name });
                        } else {
                            self.toast(
                                "Esta interfaz no se puede eliminar desde la interfaz",
                                true,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn rename_selected_resource(&mut self) {
        if self.view != View::Resources {
            return;
        }
        let Some(path) = self.resource_selected.clone() else {
            return;
        };
        let Some(listing) = self.resource_listing.clone() else {
            return;
        };
        let Some(entry) = listing.entries.iter().find(|e| e.path == path) else {
            return;
        };
        if crate::native::views::is_protected_resource_path(&entry.path) {
            self.toast(
                "Las carpetas base de la biblioteca están protegidas y no se pueden renombrar",
                true,
            );
            return;
        }
        self.resource_rename = Some((entry.path.clone(), entry.name.clone()));
    }

    fn show_help_windows(&mut self, ctx: &egui::Context) {
        help::show_popup_window(ctx, &mut self.help_popup);
        self.show_manual_window(ctx);
        if self.show_shortcuts {
            egui::Window::new("Atajos de teclado")
                .movable(true)
                .collapsible(false)
                .open(&mut self.show_shortcuts)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcut-grid")
                        .num_columns(2)
                        .spacing([20.0, 6.0])
                        .show(ui, |ui| {
                            for spec in SHORTCUTS {
                                ui.monospace(spec.keys);
                                ui.label(spec.label);
                                ui.end_row();
                            }
                        });
                });
        }
        if self.show_about {
            egui::Window::new("Acerca de NetLab Workstation")
                .movable(true)
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_about)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        paint_app_logo(ui, 64.0);
                        ui.add_space(SPACE_MD);
                        ui.vertical(|ui| {
                            ui.heading("NetLab Workstation");
                            ui.label(
                                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .strong(),
                            );
                            ui.label("Laboratorios de red aislados con namespaces y QEMU/KVM.");
                            ui.add_space(SPACE_XS);
                            ui.label(
                                egui::RichText::new("Creado por andyequinteroo@gmail.com")
                                    .small()
                                    .color(palette().muted),
                            );
                        });
                    });
                });
        }
    }
}

/// Dibuja el logotipo vectorial de la aplicación (red de nodos sobre fondo
/// oscuro) con el tamaño indicado, sin depender de recursos externos.
fn paint_app_logo(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let radius = egui::CornerRadius::same(RADIUS_SM);
    painter.rect_filled(rect, radius, egui::Color32::from_rgb(0x16, 0x36, 0x5c));
    painter.rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.5, egui::Color32::from_rgb(0x7d, 0xd3, 0xfc)),
        egui::StrokeKind::Inside,
    );
    let p = |x: f32, y: f32| egui::pos2(rect.min.x + x * size, rect.min.y + y * size);
    let grid = egui::Stroke::new(
        1.0,
        egui::Color32::from_rgba_unmultiplied(0x7d, 0xd3, 0xfc, 42),
    );
    for y in [0.31, 0.5, 0.69] {
        painter.line_segment([p(0.2, y), p(0.8, y)], grid);
    }
    let link = egui::Stroke::new(1.8, egui::Color32::from_rgb(0x94, 0xa3, 0xb8));
    for (a, b) in [
        ((0.33, 0.31), (0.67, 0.5)),
        ((0.67, 0.5), (0.38, 0.69)),
        ((0.33, 0.31), (0.38, 0.69)),
    ] {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], link);
    }
    painter.line_segment(
        [p(0.67, 0.5), p(0.78, 0.31)],
        egui::Stroke::new(1.8, egui::Color32::from_rgb(0x38, 0xbd, 0xf8)),
    );
    for (pos, radius_p, fill) in [
        (
            (0.33, 0.31),
            0.07,
            egui::Color32::from_rgb(0x0e, 0xa5, 0xe9),
        ),
        ((0.67, 0.5), 0.07, egui::Color32::from_rgb(0x81, 0x8c, 0xf8)),
        (
            (0.38, 0.69),
            0.07,
            egui::Color32::from_rgb(0x10, 0xb9, 0x81),
        ),
        (
            (0.78, 0.31),
            0.045,
            egui::Color32::from_rgb(0x6e, 0xe7, 0xb7),
        ),
    ] {
        painter.circle_filled(p(pos.0, pos.1), radius_p * size, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn atajos_globales_tienen_texto_accion_y_enlaces_unicos() {
        let mut actions = HashSet::new();
        let mut bindings = HashSet::new();
        for spec in SHORTCUTS {
            assert!(!spec.keys.trim().is_empty(), "atajo sin teclas");
            assert!(!spec.label.trim().is_empty(), "atajo sin etiqueta");
            assert!(
                actions.insert(spec.action),
                "acción duplicada: {:?}",
                spec.action
            );
            assert!(!spec.bindings.is_empty(), "atajo sin enlace: {}", spec.keys);
            for binding in spec.bindings {
                assert!(
                    bindings.insert(*binding),
                    "teclas duplicadas entre atajos: {:?}",
                    binding
                );
            }
        }
    }

    #[test]
    fn atajos_de_documento_cubren_las_seis_pestanas() {
        let mut numbers: Vec<usize> = SHORTCUTS
            .iter()
            .filter_map(|spec| match spec.action {
                ShortcutAction::Document(number) => Some(number),
                _ => None,
            })
            .collect();
        numbers.sort_unstable();
        assert_eq!(numbers, vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn shift_f5_se_consume_antes_que_f5() {
        let index_of = |action: ShortcutAction| {
            SHORTCUTS
                .iter()
                .position(|spec| spec.action == action)
                .expect("atajo presente")
        };
        assert!(index_of(ShortcutAction::StopAll) < index_of(ShortcutAction::StartAll));
    }

    #[test]
    fn atajos_de_herramientas_realistas_estan_presentes() {
        use super::RealisticTool;
        for tool in RealisticTool::ALL {
            assert!(
                SHORTCUTS
                    .iter()
                    .any(|spec| spec.action == ShortcutAction::Tool(tool)),
                "falta el atajo de la herramienta {tool:?}"
            );
        }
    }

    #[test]
    fn atajos_contextuales_estan_presentes() {
        for action in [
            ShortcutAction::Cancel,
            ShortcutAction::Delete,
            ShortcutAction::Rename,
            ShortcutAction::Search,
            ShortcutAction::PreviousDocument,
            ShortcutAction::NextDocument,
            ShortcutAction::ZoomIn,
            ShortcutAction::ZoomOut,
            ShortcutAction::ZoomReset,
        ] {
            assert!(
                SHORTCUTS.iter().any(|spec| spec.action == action),
                "falta el atajo {action:?}"
            );
        }
    }
}

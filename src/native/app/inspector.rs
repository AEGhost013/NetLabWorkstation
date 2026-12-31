//! Inspector contextual del nodo, enlace o laboratorio.

use super::*;
use crate::protocol::{CableEndpoint, LabState, LabType, LogicalNode, NodeBackend, VmInfo};
use eframe::egui;

/// Alto de las filas interactivas del resumen (equipos y enlaces).
const SUMMARY_ROW_HEIGHT: f32 = 28.0;
/// Alto de las mini-tarjetas de métricas del laboratorio.
const SUMMARY_METRIC_HEIGHT: f32 = 48.0;
/// Alto de las tarjetas de recurso por VM o interfaz.
const SUMMARY_CARD_HEIGHT: f32 = 54.0;

impl NativeApp {
    pub(super) fn show_inspector_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(310.0)
            .frame(
                egui::Frame::new()
                    .fill(palette().panel_fill)
                    .stroke(egui::Stroke::new(1.0, palette().border))
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                if self.selected_node.is_some() || self.selected_cable.is_some() {
                    ui.horizontal(|ui| {
                        let back = ui.button(format!(
                            "{} Resumen del lab",
                            egui_phosphor::regular::ARROW_LEFT
                        ));
                        let back_short = "Volver al resumen general del laboratorio";
                        help::note(ui, &back, back_short);
                        if help::clicked(
                            ui,
                            &back,
                            "Resumen del laboratorio",
                            back_short,
                            "Limpia la selección de nodo o cable y muestra las métricas y el inventario del laboratorio.",
                        ) {
                            self.selected_node = None;
                            self.selected_cable = None;
                            self.hood_selected = None;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let clear = ui.button(format!(
                                "{} Deseleccionar",
                                egui_phosphor::regular::X
                            ));
                            let clear_short = "Quitar la selección actual del inspector";
                            help::note(ui, &clear, clear_short);
                            if help::clicked(
                                ui,
                                &clear,
                                "Deseleccionar",
                                clear_short,
                                "Cierra el detalle del nodo o cable seleccionado y también cancela cualquier cableado en curso.",
                            ) {
                                self.selected_node = None;
                                self.selected_cable = None;
                                self.hood_selected = None;
                                self.port_pick = None;
                            }
                        });
                    });
                    ui.separator();
                }
                egui::ScrollArea::vertical()
                    .id_salt("inspector-scroll")
                    .show(ui, |ui| {
                        let Some(lab) = self.lab_state.clone() else {
                            ui.label(
                                egui::RichText::new("Cargando laboratorio…").color(palette().muted),
                            );
                            return;
                        };
                        let show_hood = self.bottom_drawer_visible
                            && self.drawer_tab == DrawerTab::Hood
                            && (self.hood_selected.is_some()
                                || (self.selected_node.is_none() && self.selected_cable.is_none()));
                        if show_hood {
                            self.hood_inspector(ui, &lab);
                        } else if self.selected_node.is_some() || self.selected_cable.is_some() {
                            self.topology_inspector(ui, &lab);
                        } else {
                            self.show_lab_summary(ui, &lab);
                        }
                    });
            });
    }

    fn show_lab_summary(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let name = self
            .current_lab
            .as_ref()
            .and_then(|id| self.labs.iter().find(|lab| &lab.id == id))
            .map(|lab| lab.name.clone())
            .unwrap_or_else(|| lab.lab_id.clone());
        let lab_type = lab.lab_type;

        // Cabecera: nombre + badge del modo del laboratorio.
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(shorten_label(&name, 24))
                        .strong()
                        .size(15.0),
                )
                .truncate(),
            )
            .on_hover_text(&name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                lab_mode_badge(ui, lab_type);
            });
        });
        ui.add_space(SPACE_SM);

        match self.view {
            View::Machines => self.show_machines_summary(ui, lab),
            View::Network => self.show_network_summary(ui, lab),
            _ => self.show_topology_summary(ui, lab),
        }
    }

    /// Resumen para las pestañas Topología e Inicio: inventario, equipos y enlaces.
    fn show_topology_summary(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let lab_type = lab.lab_type;
        let capabilities = lab_capabilities(lab_type);

        // Métricas del laboratorio en tres mini-bloques iguales.
        summary_metrics_row(
            ui,
            &[
                ("VMs", lab.vms.len().to_string()),
                ("Bridges", lab.bridges.len().to_string()),
                ("Interfaces", lab.interfaces.len().to_string()),
            ],
        );
        if capabilities.realistic_tools {
            ui.add_space(SPACE_XS);
            ui.label(
                egui::RichText::new(realistic_tools_notice())
                    .small()
                    .color(palette().muted),
            );
        }
        ui.add_space(SPACE_SM);
        ui.separator();
        ui.add_space(SPACE_XS);

        // Equipos / nodos del laboratorio.
        ui.strong(nodes_title(lab_type));
        ui.add_space(SPACE_XS);
        if lab.logical.nodes.is_empty() {
            let empty = if capabilities.commercial_equipment {
                "Todavía no hay equipos."
            } else {
                "Todavía no hay VMs, bridges ni netns."
            };
            ui.label(egui::RichText::new(empty).small().color(palette().muted));
        }
        for node in &lab.logical.nodes {
            let selected = self.selected_node.as_deref() == Some(&node.id);
            let led = node_led_color(node, lab);
            let visual = NodeVisual::from_node(node);
            let icon = visual.glyph(node.kind);
            let icon_color = visual.resolved_color(node.kind);
            let meta = node_summary_meta(lab_type, node);
            let row = summary_row(ui, selected, &node.name, |ui, rect, painter| {
                let cy = rect.center().y;
                painter.circle_filled(egui::pos2(rect.left() + 9.0, cy), 3.5, led);
                painter.text(
                    egui::pos2(rect.left() + 23.0, cy),
                    egui::Align2::LEFT_CENTER,
                    icon,
                    egui::FontId::proportional(14.0),
                    icon_color,
                );
                let meta_font = egui::FontId::proportional(10.5);
                let meta_color = palette().muted;
                let meta_galley =
                    painter.layout_no_wrap(meta.clone(), meta_font.clone(), meta_color);
                let meta_w = meta_galley.size().x;
                let name_left = rect.left() + 41.0;
                let name_max = (rect.right() - 8.0 - meta_w - 8.0 - name_left).max(24.0);
                let name_text =
                    ellipsize_to_width(ui, &node.name, egui::FontId::proportional(13.0), name_max);
                painter.text(
                    egui::pos2(name_left, cy),
                    egui::Align2::LEFT_CENTER,
                    name_text,
                    egui::FontId::proportional(13.0),
                    if selected {
                        palette().selected_text
                    } else {
                        palette().text
                    },
                );
                painter.galley(
                    egui::pos2(rect.right() - 8.0 - meta_w, cy - meta_galley.size().y / 2.0),
                    meta_galley,
                    meta_color,
                );
            });
            let short = format!("Seleccionar el nodo «{}» en el inspector", node.name);
            help::note(ui, &row, &short);
            let details = format!("{short}. Muestra su estado, interfaces y acciones disponibles.");
            if help::clicked(ui, &row, &node.name, &short, &details) {
                self.selected_node = Some(node.id.clone());
                self.selected_cable = None;
                self.hood_selected = None;
                self.port_pick = None;
            }
        }

        ui.add_space(SPACE_SM);
        ui.separator();
        ui.add_space(SPACE_XS);

        // Enlaces / cables del laboratorio.
        ui.horizontal(|ui| {
            ui.strong(
                if capabilities.raw_primitives && !capabilities.commercial_equipment {
                    "Veth y enlaces"
                } else {
                    "Enlaces"
                },
            );
            if lab.lab_type == LabType::Realistic {
                let add = ui.button("+ Agregar cable");
                help::note(
                    ui,
                    &add,
                    "Elegir el medio y crear un cable entre dos puertos",
                );
                if help::clicked(
                    ui,
                    &add,
                    "Agregar cable",
                    "Elegir el medio y crear un cable entre dos puertos",
                    "Abre el catálogo para seleccionar un medio. Después, haz clic en dos puertos del lienzo para crear el enlace.",
                ) {
                    self.selected_cable = None;
                    self.pending_cable_medium = None;
                    self.port_pick = None;
                    self.show_cable_catalog = true;
                }
            }
        });
        ui.add_space(SPACE_XS);
        if lab.logical.cables.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Sin enlaces aún. Haz clic en dos puertos del lienzo para cablear.",
                )
                .small()
                .color(palette().muted),
            );
        }
        for cable in &lab.logical.cables {
            let selected = self.selected_cable.as_deref() == Some(&cable.id);
            let up = crate::native::topology::cable_is_up(cable, lab);
            let endpoint_a = cable_endpoint_name(lab, &cable.a);
            let endpoint_b = cable_endpoint_name(lab, &cable.b);
            let label = format!("{endpoint_a} <-> {endpoint_b}");
            let state = if up { "UP" } else { "OFF" };
            let state_color = if up {
                palette().running
            } else {
                palette().muted
            };
            let row = summary_row(ui, selected, &label, |ui, rect, painter| {
                let cy = rect.center().y;
                painter.text(
                    egui::pos2(rect.left() + 9.0, cy),
                    egui::Align2::LEFT_CENTER,
                    egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                    egui::FontId::proportional(13.0),
                    if up {
                        palette().accent
                    } else {
                        palette().muted
                    },
                );
                let state_font = egui::FontId::proportional(10.5);
                let state_galley =
                    painter.layout_no_wrap(state.to_string(), state_font.clone(), state_color);
                let state_w = state_galley.size().x;
                let text_left = rect.left() + 26.0;
                let text_max = (rect.right() - 8.0 - state_w - 8.0 - text_left).max(24.0);
                let text =
                    ellipsize_to_width(ui, &label, egui::FontId::proportional(13.0), text_max);
                painter.text(
                    egui::pos2(text_left, cy),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::FontId::proportional(13.0),
                    if selected {
                        palette().selected_text
                    } else {
                        palette().text
                    },
                );
                painter.galley(
                    egui::pos2(
                        rect.right() - 8.0 - state_w,
                        cy - state_galley.size().y / 2.0,
                    ),
                    state_galley,
                    state_color,
                );
            });
            let short = "Seleccionar este enlace en el inspector";
            help::note(ui, &row, short);
            if help::clicked(
                ui,
                &row,
                "Enlace",
                short,
                "Muestra los extremos, el estado y las acciones del enlace seleccionado.",
            ) {
                self.selected_cable = Some(cable.id.clone());
                self.selected_node = None;
                self.hood_selected = None;
                self.port_pick = None;
            }
        }
    }

    /// Resumen para la pestaña Máquinas: consumo de recursos y desglose por VM.
    fn show_machines_summary(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let active = lab.vms.iter().filter(|vm| vm.state == "running").count();
        let total = lab.vms.len();
        let vcpus: u64 = lab.vms.iter().map(|vm| vm.cpus as u64).sum();
        let ram_mb: u64 = lab.vms.iter().map(|vm| vm.memory_mb as u64).sum();
        summary_metrics_row(
            ui,
            &[
                ("VMs activas", format!("{active}/{total}")),
                ("vCPUs totales", vcpus.to_string()),
                ("RAM asignada", fmt_memory_mb(ram_mb)),
            ],
        );
        ui.add_space(SPACE_SM);
        ui.separator();
        ui.add_space(SPACE_XS);
        ui.strong("Recursos por VM");
        ui.add_space(SPACE_XS);
        if lab.vms.is_empty() {
            ui.label(
                egui::RichText::new("Todavía no hay máquinas virtuales.")
                    .small()
                    .color(palette().muted),
            );
            return;
        }
        for vm in &lab.vms {
            let node_id = lab
                .logical
                .nodes
                .iter()
                .find(|node| node.backend == NodeBackend::Vm && node.ref_name == vm.name)
                .map(|node| node.id.clone());
            let clickable = node_id.is_some();
            let selected = node_id
                .as_deref()
                .is_some_and(|id| self.selected_node.as_deref() == Some(id));
            let led = vm_led_color(vm);
            let running = vm.state == "running";
            let status = if running { "UP" } else { "OFF" };
            let status_color = if running {
                palette().running
            } else {
                palette().muted
            };
            let meta = format!(
                "{} RAM · {} vCPU · disco qcow2 {} GiB",
                fmt_memory_mb(vm.memory_mb as u64),
                vm.cpus,
                vm.disk_gb
            );
            let response = summary_card(
                ui,
                selected,
                clickable,
                &vm.name,
                SUMMARY_CARD_HEIGHT,
                |ui, rect, painter| {
                    let top = rect.top() + 17.0;
                    let bottom = rect.top() + 38.0;
                    painter.circle_filled(egui::pos2(rect.left() + 11.0, top), 3.5, led);
                    let state_font = egui::FontId::proportional(10.0);
                    let state_galley =
                        painter.layout_no_wrap(status.to_string(), state_font, status_color);
                    let state_w = state_galley.size().x;
                    let name_left = rect.left() + 24.0;
                    let name_max = (rect.right() - 10.0 - state_w - 8.0 - name_left).max(24.0);
                    let name_text = ellipsize_to_width(
                        ui,
                        &vm.name,
                        egui::FontId::proportional(13.5),
                        name_max,
                    );
                    let text_color = if selected {
                        palette().selected_text
                    } else {
                        palette().text
                    };
                    painter.text(
                        egui::pos2(name_left, top),
                        egui::Align2::LEFT_CENTER,
                        name_text,
                        egui::FontId::proportional(13.5),
                        text_color,
                    );
                    painter.galley(
                        egui::pos2(
                            rect.right() - 10.0 - state_w,
                            top - state_galley.size().y / 2.0,
                        ),
                        state_galley,
                        status_color,
                    );
                    let meta_max = (rect.width() - 22.0).max(24.0);
                    let meta_text =
                        ellipsize_to_width(ui, &meta, egui::FontId::proportional(10.5), meta_max);
                    painter.text(
                        egui::pos2(rect.left() + 11.0, bottom),
                        egui::Align2::LEFT_CENTER,
                        meta_text,
                        egui::FontId::proportional(10.5),
                        palette().muted,
                    );
                },
            );
            if clickable {
                let short = format!("Seleccionar la VM «{}» en el inspector", vm.name);
                help::note(ui, &response, &short);
                let details =
                    format!("{short}. Muestra los detalles y acciones de la máquina virtual.");
                if help::clicked(ui, &response, &vm.name, &short, &details) {
                    if let Some(node_id) = node_id {
                        self.selected_node = Some(node_id);
                        self.selected_cable = None;
                        self.hood_selected = None;
                        self.port_pick = None;
                    }
                }
            }
            ui.add_space(SPACE_XS);
        }
    }

    /// Resumen para la pestaña Red: estado L2 y tráfico acumulado por interfaz.
    fn show_network_summary(&mut self, ui: &mut egui::Ui, lab: &LabState) {
        let active_bridges = lab
            .bridges
            .iter()
            .filter(|bridge| bridge.state.eq_ignore_ascii_case("up"))
            .count();
        let up_ifaces = lab
            .interfaces
            .iter()
            .filter(|iface| iface.state.eq_ignore_ascii_case("up"))
            .count();
        let total_traffic: u64 = lab
            .interfaces
            .iter()
            .map(|iface| iface.rx_bytes.saturating_add(iface.tx_bytes))
            .sum();
        summary_metrics_row(
            ui,
            &[
                (
                    "Bridges activos",
                    format!("{active_bridges}/{}", lab.bridges.len()),
                ),
                (
                    "Interfaces UP",
                    format!("{up_ifaces}/{}", lab.interfaces.len()),
                ),
                ("Tráfico total", fmt_bytes(total_traffic)),
            ],
        );
        ui.add_space(SPACE_SM);
        ui.separator();
        ui.add_space(SPACE_XS);
        ui.strong("Tráfico por interfaz");
        ui.add_space(SPACE_XS);
        if lab.interfaces.is_empty() {
            ui.label(
                egui::RichText::new("Sin interfaces en el laboratorio.")
                    .small()
                    .color(palette().muted),
            );
            return;
        }
        for iface in &lab.interfaces {
            let up = iface.state.eq_ignore_ascii_case("up");
            let state = if up { "UP" } else { "OFF" };
            let state_color = if up {
                palette().running
            } else {
                palette().muted
            };
            let icon = if iface.kind == "bridge" {
                egui_phosphor::regular::BRIDGE
            } else {
                egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL
            };
            let icon_color = if up {
                palette().accent
            } else {
                palette().muted
            };
            let meta = format!(
                "{} · RX {} · TX {}",
                if iface.kind.is_empty() {
                    "interfaz"
                } else {
                    &iface.kind
                },
                fmt_bytes(iface.rx_bytes),
                fmt_bytes(iface.tx_bytes)
            );
            summary_card(
                ui,
                false,
                false,
                &iface.name,
                SUMMARY_CARD_HEIGHT,
                |ui, rect, painter| {
                    let top = rect.top() + 17.0;
                    let bottom = rect.top() + 38.0;
                    painter.text(
                        egui::pos2(rect.left() + 10.0, top),
                        egui::Align2::LEFT_CENTER,
                        icon,
                        egui::FontId::proportional(13.0),
                        icon_color,
                    );
                    let state_font = egui::FontId::proportional(10.0);
                    let state_galley =
                        painter.layout_no_wrap(state.to_string(), state_font, state_color);
                    let state_w = state_galley.size().x;
                    let name_left = rect.left() + 25.0;
                    let name_max = (rect.right() - 10.0 - state_w - 8.0 - name_left).max(24.0);
                    let name_text = ellipsize_to_width(
                        ui,
                        &iface.name,
                        egui::FontId::proportional(13.5),
                        name_max,
                    );
                    painter.text(
                        egui::pos2(name_left, top),
                        egui::Align2::LEFT_CENTER,
                        name_text,
                        egui::FontId::proportional(13.5),
                        palette().text,
                    );
                    painter.galley(
                        egui::pos2(
                            rect.right() - 10.0 - state_w,
                            top - state_galley.size().y / 2.0,
                        ),
                        state_galley,
                        state_color,
                    );
                    let meta_max = (rect.width() - 21.0).max(24.0);
                    let meta_text =
                        ellipsize_to_width(ui, &meta, egui::FontId::proportional(10.5), meta_max);
                    painter.text(
                        egui::pos2(rect.left() + 10.0, bottom),
                        egui::Align2::LEFT_CENTER,
                        meta_text,
                        egui::FontId::proportional(10.5),
                        palette().muted,
                    );
                },
            );
            ui.add_space(SPACE_XS);
        }
    }
}

/// Badge plano con icono y etiqueta del modo del laboratorio.
fn lab_mode_badge(ui: &mut egui::Ui, lab_type: LabType) {
    let p = palette();
    egui::Frame::new()
        .fill(p.ribbon_active)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(egui::CornerRadius::same(RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} {}",
                    lab_type_icon(lab_type),
                    lab_type_label(lab_type)
                ))
                .small()
                .color(p.accent),
            );
        });
}

/// Fila horizontal de mini-bloques de métricas con número destacado arriba y
/// etiqueta debajo.
fn summary_metrics_row(ui: &mut egui::Ui, metrics: &[(&str, String)]) {
    if metrics.is_empty() {
        return;
    }
    let p = palette();
    let gap = SPACE_XS;
    let count = metrics.len() as f32;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width, SUMMARY_METRIC_HEIGHT),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    let card_w = ((rect.width() - gap * (count - 1.0)) / count).max(1.0);
    for (index, (label, value)) in metrics.iter().enumerate() {
        let left = rect.left() + index as f32 * (card_w + gap);
        let card = egui::Rect::from_min_size(
            egui::pos2(left, rect.top()),
            egui::vec2(card_w, rect.height()),
        );
        painter.rect(
            card,
            egui::CornerRadius::same(RADIUS_SM),
            p.card_fill,
            egui::Stroke::new(1.0, p.border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            egui::pos2(card.center().x, card.center().y - 8.0),
            egui::Align2::CENTER_CENTER,
            value.as_str(),
            egui::FontId::proportional(17.0),
            p.text,
        );
        painter.text(
            egui::pos2(card.center().x, card.center().y + 11.0),
            egui::Align2::CENTER_CENTER,
            *label,
            egui::FontId::proportional(10.0),
            p.muted,
        );
    }
}

/// Dibuja una fila plana de ancho completo, alineada a la izquierda, con
/// hover/selección sutiles y respuesta de clic accesible.
fn summary_row(
    ui: &mut egui::Ui,
    selected: bool,
    accessible_label: &str,
    paint: impl FnOnce(&egui::Ui, egui::Rect, &egui::Painter),
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, SUMMARY_ROW_HEIGHT), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, accessible_label)
    });
    if ui.is_rect_visible(rect) {
        let p = palette();
        let fill = if selected {
            Some(p.selected_fill)
        } else if response.hovered() {
            Some(p.ribbon_hover)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(RADIUS_SM), fill);
        }
        paint(ui, rect, ui.painter());
    }
    response
}

/// Dibuja una tarjeta plana de ancho completo para recursos por VM o interfaz.
fn summary_card(
    ui: &mut egui::Ui,
    selected: bool,
    clickable: bool,
    accessible_label: &str,
    height: f32,
    paint: impl FnOnce(&egui::Ui, egui::Rect, &egui::Painter),
) -> egui::Response {
    let width = ui.available_width();
    let sense = if clickable {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    if clickable {
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, accessible_label)
        });
    }
    if ui.is_rect_visible(rect) {
        let p = palette();
        let (fill, stroke) = if selected {
            (p.selected_fill, egui::Stroke::new(1.5, p.accent))
        } else if clickable && response.hovered() {
            (p.ribbon_hover, egui::Stroke::new(1.0, p.card_hover_stroke))
        } else {
            (p.card_fill, egui::Stroke::new(1.0, p.border))
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            egui::CornerRadius::same(RADIUS_SM),
            fill,
            stroke,
            egui::StrokeKind::Inside,
        );
        paint(ui, rect, painter);
    }
    if clickable {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Color semántico del LED de estado de una VM.
fn vm_led_color(vm: &VmInfo) -> egui::Color32 {
    let p = palette();
    if vm.state == "error" || vm.error.is_some() {
        return p.err;
    }
    if vm.state == "running" {
        p.running
    } else {
        p.muted
    }
}

/// Formatea una cantidad de memoria asignada en MiB/GiB.
fn fmt_memory_mb(mb: u64) -> String {
    if mb >= 1024 {
        let gib = mb as f64 / 1024.0;
        if (gib - gib.round()).abs() < 0.05 {
            format!("{} GiB", gib.round() as u64)
        } else {
            format!("{gib:.1} GiB").replace('.', ",")
        }
    } else {
        format!("{mb} MiB")
    }
}

/// Color semántico del LED de estado de un nodo.
fn node_led_color(node: &LogicalNode, lab: &LabState) -> egui::Color32 {
    let p = palette();
    if node.status == "error" || node.error.is_some() {
        return p.err;
    }
    if node.backend == NodeBackend::Vm {
        if crate::native::topology::node_is_up(node, lab) {
            return p.running;
        }
        return p.muted;
    }
    if matches!(node.status.as_str(), "running" | "up") {
        p.running
    } else {
        p.muted
    }
}

/// Etiqueta atenuada de tipo/subtipo de un nodo para el resumen.
fn node_summary_meta(lab_type: LabType, node: &LogicalNode) -> String {
    if lab_type == LabType::LowLevel {
        return node_type_label(lab_type, node.kind, node.backend).to_string();
    }
    let kind = kind_label(node.kind);
    let subtype = match node.subtype.as_str() {
        "" => return kind.to_string(),
        "pc" => "PC",
        "server" => "Servidor",
        "cloud" => "Cloud-init",
        "alpine" => "Alpine",
        "bridge" => "Bridge",
        "netns" => "Netns",
        "uplink" => "Uplink",
        other => other,
    };
    format!("{kind} · {subtype}")
}

/// Nombre legible de un extremo de enlace (`Nodo:puerto`).
fn cable_endpoint_name(lab: &LabState, endpoint: &CableEndpoint) -> String {
    let node = lab
        .logical
        .nodes
        .iter()
        .find(|node| node.id == endpoint.node)
        .map(|node| node.name.as_str())
        .unwrap_or(endpoint.node.as_str());
    if endpoint.port.is_empty() {
        node.to_string()
    } else {
        format!("{node}:{}", endpoint.port)
    }
}

/// Recorta un texto con elipsis para que quepa en `max_width` píxeles.
fn ellipsize_to_width(ui: &egui::Ui, text: &str, font: egui::FontId, max_width: f32) -> String {
    let painter = ui.painter();
    let width_of = |value: &str| {
        painter
            .layout_no_wrap(value.to_string(), font.clone(), palette().text)
            .size()
            .x
    };
    if width_of(text) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len();
    while keep > 0 {
        keep -= 1;
        let mut candidate: String = chars[..keep].iter().collect();
        candidate.push('…');
        if width_of(&candidate) <= max_width {
            return candidate;
        }
    }
    "…".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{CableEndpoint, LogicalCable, LogicalConfig, NodeKind};

    fn node(
        id: &str,
        name: &str,
        kind: NodeKind,
        backend: NodeBackend,
        subtype: &str,
    ) -> LogicalNode {
        LogicalNode {
            id: id.into(),
            name: name.into(),
            kind,
            backend,
            subtype: subtype.into(),
            color: String::new(),
            icon: String::new(),
            ref_name: String::new(),
            x: 0.0,
            y: 0.0,
            ports: Vec::new(),
            router: None,
            status: String::new(),
            error: None,
        }
    }

    #[test]
    fn etiqueta_de_tipo_y_subtipo_del_resumen() {
        let pc = node("n1", "PC-1", NodeKind::Equipment, NodeBackend::Vm, "pc");
        let router = node("n2", "R1", NodeKind::Router, NodeBackend::Netns, "netns");
        let switch = node("n3", "SW1", NodeKind::Switch, NodeBackend::Bridge, "bridge");
        let uplink = node(
            "n4",
            "Internet",
            NodeKind::Internet,
            NodeBackend::Uplink,
            "uplink",
        );
        assert_eq!(node_summary_meta(LabType::HighLevel, &pc), "Equipo · PC");
        assert_eq!(
            node_summary_meta(LabType::Realistic, &router),
            "Router · Netns"
        );
        assert_eq!(
            node_summary_meta(LabType::HighLevel, &switch),
            "Switch · Bridge"
        );
        assert_eq!(
            node_summary_meta(LabType::HighLevel, &uplink),
            "Internet · Uplink"
        );
        assert_eq!(node_summary_meta(LabType::LowLevel, &pc), "VM QEMU/KVM");
        let plain = node("n5", "Nodo", NodeKind::Equipment, NodeBackend::Vm, "");
        assert_eq!(node_summary_meta(LabType::HighLevel, &plain), "Equipo");
    }

    #[test]
    fn led_y_nombres_de_enlace_del_resumen() {
        let lab = LabState {
            lab_id: "lab".into(),
            lab_type: LabType::HighLevel,
            interfaces: Vec::new(),
            bridges: Vec::new(),
            vms: Vec::new(),
            logical: LogicalConfig {
                nodes: vec![
                    node("a", "PC-1", NodeKind::Equipment, NodeBackend::Vm, "pc"),
                    node("b", "SW-1", NodeKind::Switch, NodeBackend::Bridge, "bridge"),
                ],
                ..Default::default()
            },
            simulations: Vec::new(),
            events: Vec::new(),
            generated_at: 0,
        };
        let p = palette();
        // VM detenida → LED atenuado; nodo en error → rojo.
        assert_eq!(node_led_color(&lab.logical.nodes[0], &lab), p.muted);
        let mut error = lab.logical.nodes[0].clone();
        error.status = "error".into();
        assert_eq!(node_led_color(&error, &lab), p.err);

        let endpoint = CableEndpoint {
            node: "a".into(),
            port: "eth0".into(),
        };
        assert_eq!(cable_endpoint_name(&lab, &endpoint), "PC-1:eth0");
        let missing = CableEndpoint {
            node: "z".into(),
            port: String::new(),
        };
        assert_eq!(cable_endpoint_name(&lab, &missing), "z");

        let cable = LogicalCable {
            id: "c".into(),
            a: endpoint,
            b: CableEndpoint {
                node: "b".into(),
                port: "port1".into(),
            },
            ..Default::default()
        };
        assert!(!crate::native::topology::cable_is_up(&cable, &lab));
    }

    #[test]
    fn formatea_memoria_asignada_para_el_resumen() {
        assert_eq!(fmt_memory_mb(0), "0 MiB");
        assert_eq!(fmt_memory_mb(512), "512 MiB");
        assert_eq!(fmt_memory_mb(896), "896 MiB");
        assert_eq!(fmt_memory_mb(1024), "1 GiB");
        assert_eq!(fmt_memory_mb(1536), "1,5 GiB");
        assert_eq!(fmt_memory_mb(3072), "3 GiB");
    }
}

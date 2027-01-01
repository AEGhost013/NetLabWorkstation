//! Diálogos de nodo lógico y configuración de router netns.

use super::forms::*;
use super::*;
use crate::protocol::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_new_node(&mut self, ctx: &egui::Context) {
        if !self.show_node_form {
            return;
        }
        let iso_paths: Vec<String> = self
            .isos
            .as_ref()
            .map(|l| l.isos.iter().map(|i| i.path.clone()).collect())
            .unwrap_or_default();
        let image_paths: Vec<String> = self
            .isos
            .as_ref()
            .map(|l| l.images.iter().map(|i| i.path.clone()).collect())
            .unwrap_or_default();
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.node_form.clone();
        let mut error = self.node_form_error.clone();
        let lab_type = self
            .lab_state
            .as_ref()
            .map(|lab| lab.lab_type)
            .unwrap_or_default();
        let low_level = !lab_type.uses_commercial_equipment();
        egui::Window::new(new_node_dialog_title(lab_type))
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        egui::Grid::new("node-form-grid")
                            .num_columns(2)
                            .show(ui, |ui| {
                                let kind_options: [(&str, &str, &str); 4] = if low_level {
                                    [
                                        ("equipment", "VM QEMU/KVM", "VM QEMU/KVM"),
                                        ("router", "Router netns", "Router netns Linux"),
                                        ("switch", "Bridge Linux", "Bridge Linux"),
                                        ("internet", "Uplink", "Uplink (salida autorizada)"),
                                    ]
                                } else {
                                    [
                                        ("equipment", "Equipo (VM)", "Equipo (VM)"),
                                        (
                                            "router",
                                            "Router (VM o netns Linux)",
                                            "Router (VM o netns Linux)",
                                        ),
                                        ("switch", "Switch (bridge o VM)", "Switch (bridge o VM)"),
                                        (
                                            "internet",
                                            "Internet (salida/uplink)",
                                            "Internet (salida/uplink)",
                                        ),
                                    ]
                                };
                                ui.label(if low_level {
                                    "Tipo de recurso"
                                } else {
                                    "Tipo de equipo"
                                });
                                egui::ComboBox::from_id_salt("node-kind")
                                    .selected_text(
                                        kind_options
                                            .iter()
                                            .find(|(value, _, _)| *value == form.kind)
                                            .map(|(_, short, _)| *short)
                                            .unwrap_or(kind_options[0].1),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (value, short, long) in kind_options {
                                            ui.selectable_value(
                                                &mut form.kind,
                                                value.to_string(),
                                                if low_level { long } else { short },
                                            );
                                        }
                                    });
                                ui.end_row();
                                ui.label(if low_level {
                                    "Nombre del recurso"
                                } else {
                                    "Nombre del equipo"
                                });
                                ui.vertical(|ui| {
                                    ui.text_edit_singleline(&mut form.name);
                                    if !form.name.trim().is_empty() {
                                        if let Err(err) =
                                            crate::validate::validate_logical_name(&form.name)
                                        {
                                            ui.label(
                                                egui::RichText::new(err.to_string())
                                                    .small()
                                                    .color(palette().err),
                                            );
                                        }
                                    }
                                });
                                ui.end_row();
                                let backends: Vec<(&str, &str)> = match form.kind.as_str() {
                                    "equipment" => vec![("vm", "VM QEMU/KVM")],
                                    "router" if low_level => vec![
                                        ("netns", "Router netns Linux"),
                                        ("vm", "VM QEMU/KVM router (ISO propia)"),
                                    ],
                                    "router" => vec![
                                        ("netns", "Router ligero (netns Linux)"),
                                        ("vm", "VM router (ISO propia)"),
                                    ],
                                    "internet" => vec![(
                                        "uplink",
                                        "Nodo de salida (requiere autorizar uplink)",
                                    )],
                                    _ if low_level => vec![
                                        ("bridge", "Bridge Linux"),
                                        ("vm", "VM QEMU/KVM switch (ISO propia)"),
                                    ],
                                    _ => vec![
                                        ("bridge", "Switch bridge (Linux)"),
                                        ("vm", "Switch VM (ISO propia)"),
                                    ],
                                };
                                if !backends.iter().any(|(v, _)| *v == form.backend) {
                                    form.backend = backends
                                        .first()
                                        .map(|(v, _)| v.to_string())
                                        .unwrap_or_default();
                                }
                                ui.label("Implementación");
                                egui::ComboBox::from_id_salt("node-backend")
                                    .selected_text(
                                        backends
                                            .iter()
                                            .find(|(v, _)| *v == form.backend)
                                            .map(|(_, l)| *l)
                                            .unwrap_or(&form.backend),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (v, label) in &backends {
                                            ui.selectable_value(
                                                &mut form.backend,
                                                v.to_string(),
                                                *label,
                                            );
                                        }
                                    });
                                ui.end_row();
                                let subtypes: Vec<(&str, &str)> =
                                    subtype_options_for(lab_type, &form.kind, &form.backend);
                                if !subtypes.iter().any(|(v, _)| *v == form.subtype) {
                                    form.subtype = subtypes
                                        .first()
                                        .map(|(v, _)| v.to_string())
                                        .unwrap_or_default();
                                }
                                ui.label("Subtipo");
                                egui::ComboBox::from_id_salt("node-subtype")
                                    .selected_text(
                                        subtypes
                                            .iter()
                                            .find(|(v, _)| *v == form.subtype)
                                            .map(|(_, l)| *l)
                                            .unwrap_or(&form.subtype),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (v, label) in &subtypes {
                                            ui.selectable_value(
                                                &mut form.subtype,
                                                v.to_string(),
                                                *label,
                                            );
                                        }
                                    });
                                ui.end_row();
                                ui.label("Puertos / NICs");
                                ui.add(egui::DragValue::new(&mut form.ports).range(1..=8));
                                ui.end_row();
                            });
                        ui.separator();
                        ui.strong("Apariencia");
                        appearance_editor(
                            ui,
                            "node-form-appearance",
                            parse_kind(&form.kind),
                            &mut form.color,
                            &mut form.icon,
                        );
                        if form.backend == "vm" {
                            ui.separator();
                            ui.strong("Recursos de la VM");
                            egui::Grid::new("node-vm-grid")
                                .num_columns(2)
                                .show(ui, |ui| {
                                    ui.label("Memoria (MiB)");
                                    ui.add(
                                        egui::DragValue::new(&mut form.memory_mb)
                                            .range(128..=65536),
                                    );
                                    ui.end_row();
                                    ui.label("vCPUs");
                                    ui.add(egui::DragValue::new(&mut form.cpus).range(1..=64));
                                    ui.end_row();
                                    ui.label("Disco (GiB)");
                                    ui.add(egui::DragValue::new(&mut form.disk_gb).range(1..=512));
                                    ui.end_row();
                                    ui.label("ISO");
                                    ui.horizontal(|ui| {
                                        ui.text_edit_singleline(&mut form.iso);
                                        egui::ComboBox::from_id_salt("node-iso")
                                            .selected_text("elegir…")
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut form.iso,
                                                    String::new(),
                                                    "— ninguna",
                                                );
                                                for p in &iso_paths {
                                                    ui.selectable_value(
                                                        &mut form.iso,
                                                        p.clone(),
                                                        base_name(p),
                                                    );
                                                }
                                            });
                                        browse_open_button(
                                            ui,
                                            &mut form.iso,
                                            "Elegir ISO",
                                            "Imágenes de disco",
                                            &["iso", "img"],
                                        );
                                    });
                                    ui.end_row();
                                    ui.label("Imagen qcow2");
                                    ui.horizontal(|ui| {
                                        ui.text_edit_singleline(&mut form.disk_image);
                                        egui::ComboBox::from_id_salt("node-image")
                                            .selected_text("elegir…")
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut form.disk_image,
                                                    String::new(),
                                                    "— ninguna",
                                                );
                                                for p in &image_paths {
                                                    ui.selectable_value(
                                                        &mut form.disk_image,
                                                        p.clone(),
                                                        base_name(p),
                                                    );
                                                }
                                            });
                                        browse_open_button(
                                            ui,
                                            &mut form.disk_image,
                                            "Elegir imagen qcow2",
                                            "Imágenes qcow2",
                                            &["qcow2"],
                                        );
                                    });
                                    ui.end_row();
                                });
                            if form.kind == "equipment"
                                && (form.subtype == "cloud" || form.subtype == "alpine")
                            {
                                ui.separator();
                                ui.strong("Cloud-init");
                                egui::Grid::new("node-ci-grid")
                                    .num_columns(2)
                                    .show(ui, |ui| {
                                        ui.label("Usuario");
                                        ui.text_edit_singleline(&mut form.ci_user);
                                        ui.end_row();
                                        ui.label("Contraseña");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut form.ci_password)
                                                .password(true),
                                        );
                                        ui.end_row();
                                        ui.label("Clave SSH pública");
                                        ui.text_edit_multiline(&mut form.ci_ssh_key);
                                        ui.end_row();
                                    });
                            }
                        }
                        if escape_pressed(ui) {
                            cancel = true;
                        }
                    });
                if let Some(err) = &error {
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                let action = if low_level {
                    "Crear recurso"
                } else {
                    "Crear nodo"
                };
                let (footer_cancel, footer_submit) = dialog_actions(ui, action);
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.node_form = form.clone();
        if submit {
            match build_node_request(&form) {
                Err(err) => {
                    error = Some(err);
                    self.node_form_error = error;
                }
                Ok(req) => {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let name = req.name.clone();
                        let label = format!("Crear nodo {name}");
                        self.spawn_action(&label, move |c| {
                            c.create_node(&lab_id, &req)?;
                            Ok(name)
                        });
                        self.show_node_form = false;
                        self.node_form_error = None;
                    }
                }
            }
        } else if !open || cancel {
            self.show_node_form = false;
        }
    }

    pub(super) fn dialog_node_appearance(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.node_appearance.clone() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new(format!("Color e icono · {}", form.node_name))
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Elige el color de acento y el icono que identifican a este nodo en la topología.",
                    )
                    .color(palette().muted)
                    .small(),
                );
                ui.add_space(SPACE_SM);
                appearance_editor(
                    ui,
                    "node-appearance",
                    form.kind,
                    &mut form.color,
                    &mut form.icon,
                );
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                let (footer_cancel, footer_submit) = dialog_actions(ui, "Aplicar");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit {
            if let Some(lab_id) = self.current_lab.clone() {
                let node_id = form.node_id.clone();
                let color = form.color.trim().to_ascii_uppercase();
                let icon = form.icon.trim().to_ascii_lowercase();
                if let Some(state) = &mut self.lab_state {
                    if let Some(node) = state.logical.nodes.iter_mut().find(|n| n.id == node_id) {
                        node.color = color.clone();
                        node.icon = icon.clone();
                    }
                }
                self.spawn_action("Cambiar apariencia del nodo", move |c| {
                    c.set_node_appearance(&lab_id, &node_id, &color, &icon)?;
                    Ok(String::new())
                });
                self.node_appearance = None;
            }
        } else if open && !cancel {
            self.node_appearance = Some(form);
        } else {
            self.node_appearance = None;
        }
    }

    pub(super) fn dialog_router(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.router_form.clone() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new(format!("Configurar router · {}", form.node_ref))
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.checkbox(&mut form.forwarding, "Reenviar paquetes (ip_forward)");
                ui.checkbox(&mut form.nat, "NAT (MASQUERADE) en el puerto WAN");
                egui::Grid::new("router-grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Ruta por defecto (gateway)");
                        ui.text_edit_singleline(&mut form.default_gateway);
                        ui.end_row();
                        ui.label("Puerto WAN");
                        ui.text_edit_singleline(&mut form.wan_port);
                        ui.end_row();
                    });
                ui.separator();
                ui.strong("IPv4 por puerto (CIDR)");
                for (port_id, ipv4) in &mut form.ports {
                    ui.push_id(("router-port", port_id.as_str()), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(port_id.as_str());
                            ui.text_edit_singleline(ipv4);
                        });
                    });
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) = dialog_actions(ui, "Aplicar");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit {
            if let Some(lab_id) = self.current_lab.clone() {
                let node_ref = form.node_ref.clone();
                let config = RouterConfig {
                    forwarding: form.forwarding,
                    nat: form.nat,
                    default_gateway: non_empty(&form.default_gateway),
                    wan_port: non_empty(&form.wan_port),
                };
                let ports: Vec<RouterPortConfig> = form
                    .ports
                    .iter()
                    .map(|(id, ip)| RouterPortConfig {
                        id: id.clone(),
                        ipv4: non_empty(ip),
                    })
                    .collect();
                self.spawn_action("Configurar router", move |c| {
                    c.configure_router(&lab_id, &node_ref, &config, &ports)?;
                    Ok(node_ref)
                });
            }
            self.router_form = None;
        } else if open && !cancel {
            self.router_form = Some(form);
        } else {
            self.router_form = None;
        }
    }
}

/// Controles reutilizables de color (muestras + selector) e icono de un nodo.
fn appearance_editor(
    ui: &mut egui::Ui,
    id_salt: &str,
    kind: NodeKind,
    color: &mut String,
    icon: &mut String,
) {
    ui.push_id(id_salt, |ui| {
        let default_color = default_node_color(kind);
        let default_glyph = default_node_icon(kind);
        let base = parse_node_color(color).unwrap_or(default_color);
        let mut rgb = [base.r(), base.g(), base.b()];
        ui.horizontal(|ui| {
            ui.label("Color");
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *color = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            }
            if !color.trim().is_empty() && ui.small_button("Predeterminado").clicked() {
                color.clear();
            }
            if color.trim().is_empty() {
                ui.label(
                    egui::RichText::new(format!(
                        "predeterminado ({})",
                        format_node_color(default_color)
                    ))
                    .small()
                    .color(palette().muted),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (hex, label) in NODE_COLOR_PRESETS {
                let swatch = parse_node_color(hex).unwrap_or(palette().muted);
                let selected = color.trim().eq_ignore_ascii_case(hex);
                let response = ui.add(
                    egui::Button::new("")
                        .fill(swatch)
                        .min_size(egui::vec2(22.0, 22.0))
                        .stroke(if selected {
                            egui::Stroke::new(2.0, palette().text)
                        } else {
                            egui::Stroke::new(1.0, palette().border)
                        }),
                );
                if response.on_hover_text(*label).clicked() {
                    *color = (*hex).to_string();
                }
            }
        });
        let preview_color = parse_node_color(color).unwrap_or(default_color);
        let preview_glyph = NodeIcon::from_key(icon)
            .map(NodeIcon::glyph)
            .unwrap_or(default_glyph);
        ui.horizontal(|ui| {
            ui.label("Icono");
            ui.label(
                egui::RichText::new(preview_glyph)
                    .size(20.0)
                    .color(preview_color),
            );
            ui.label(
                egui::RichText::new("Vista previa")
                    .small()
                    .color(palette().muted),
            );
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(icon.trim().is_empty(), format!("{default_glyph} Tipo"))
                .on_hover_text("Usar el icono predeterminado del tipo de nodo")
                .clicked()
            {
                icon.clear();
            }
            for choice in NodeIcon::ALL {
                let selected = icon.trim() == choice.key();
                if ui
                    .selectable_label(selected, format!("{} {}", choice.glyph(), choice.label()))
                    .clicked()
                {
                    *icon = choice.key().to_string();
                }
            }
        });
    });
}

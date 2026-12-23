//! Diálogos de nodo lógico y configuración de router netns.
//!
//! - `dialog_new_node`: alta de nodo lógico (equipo, router, switch o
//!   Internet). La lista de «implementaciones» (backend) y «subtipos» depende
//!   del tipo elegido y se recalcula al vuelo.
//! - `dialog_router`: edición de forwarding/NAT, gateway, puerto WAN e IPv4
//!   por puerto de un router netns.

use super::forms::*;
use super::*;
use crate::protocol::*;
use eframe::egui;

impl NativeApp {
    /// Pinta el diálogo «Nuevo nodo lógico» si `show_node_form` está activo.
    ///
    /// Los combos de backend y subtipo se recalculan con `subtype_options`
    /// según el tipo elegido; si el valor actual ya no es válido se sustituye
    /// por la primera opción. Al confirmar se valida con `build_node_request`.
    pub(super) fn dialog_new_node(&mut self, ctx: &egui::Context) {
        if !self.show_node_form {
            return;
        }
        // Rutas de ISOs e imágenes para los combos cuando el backend es VM.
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
        egui::Window::new("Nuevo nodo lógico")
            .collapsible(false)
            .resizable(true)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(620.0)
                    .show(ui, |ui| {
                        egui::Grid::new("node-form-grid")
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label("Tipo de nodo");
                                egui::ComboBox::from_id_salt("node-kind")
                                    .selected_text(match form.kind.as_str() {
                                        "router" => "Router (VM o netns Linux)",
                                        "switch" => "Switch (bridge o VM)",
                                        "internet" => "Internet (salida/uplink)",
                                        _ => "Equipo (VM)",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut form.kind,
                                            "equipment".into(),
                                            "Equipo (VM)",
                                        );
                                        ui.selectable_value(
                                            &mut form.kind,
                                            "router".into(),
                                            "Router (VM o netns Linux)",
                                        );
                                        ui.selectable_value(
                                            &mut form.kind,
                                            "switch".into(),
                                            "Switch (bridge o VM)",
                                        );
                                        ui.selectable_value(
                                            &mut form.kind,
                                            "internet".into(),
                                            "Internet (salida/uplink)",
                                        );
                                    });
                                ui.end_row();
                                ui.label("Nombre");
                                ui.text_edit_singleline(&mut form.name);
                                ui.end_row();
                                // Opciones de backend (implementación) según
                                // el tipo de nodo elegido.
                                let backends: Vec<(&str, &str)> = match form.kind.as_str() {
                                    "equipment" => vec![("vm", "VM QEMU/KVM")],
                                    "router" => vec![
                                        ("netns", "Router ligero (netns Linux)"),
                                        ("vm", "VM router (ISO propia)"),
                                    ],
                                    "internet" => vec![(
                                        "uplink",
                                        "Nodo de salida (requiere autorizar uplink)",
                                    )],
                                    _ => vec![
                                        ("bridge", "Switch bridge (Linux)"),
                                        ("vm", "Switch VM (ISO propia)"),
                                    ],
                                };
                                // Si al cambiar de tipo el backend previo ya
                                // no es válido, se selecciona el primero.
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
                                    subtype_options(&form.kind, &form.backend);
                                // Igual que con el backend: corrige un subtipo
                                // que ya no pertenezca a la combinación actual.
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
                        // Recursos de VM y cloud-init solo aplican al backend VM.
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
                                    });
                                    ui.end_row();
                                });
                            // Cloud-init para equipos con subtipo cloud/alpine.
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
                        if let Some(err) = &error {
                            ui.label(egui::RichText::new(err).color(ERR_COLOR));
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Cancelar").clicked() {
                                cancel = true;
                            }
                            if ui.button("Crear nodo").clicked() {
                                submit = true;
                            }
                        });
                    });
            });
        self.node_form = form.clone();
        if submit {
            // Validación pura fuera de egui: devuelve error o la petición.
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
        } else if !open {
            // Cerrar la ventana (X) descarta el formulario.
            self.show_node_form = false;
        }
    }

    /// Pinta el diálogo «Configurar router» si `router_form` está presente.
    ///
    /// Edita una copia local del formulario y la devuelve a `self.router_form`
    /// mientras la ventana siga abierta. Al aplicar construye `RouterConfig`
    /// y `Vec<RouterPortConfig>` (los vacíos se normalizan a `None` con
    /// `non_empty`) y lanza `configure_router`.
    pub(super) fn dialog_router(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.router_form.clone() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new(format!("Configurar router · {}", form.node_ref))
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
                // Un editor de texto por cada puerto del router.
                ui.separator();
                ui.strong("IPv4 por puerto (CIDR)");
                for (port_id, ipv4) in &mut form.ports {
                    ui.horizontal(|ui| {
                        ui.label(port_id.as_str());
                        ui.text_edit_singleline(ipv4);
                    });
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Aplicar").clicked() {
                        submit = true;
                    }
                });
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
                // `collect` infiere el tipo de destino desde la anotación
                // `Vec<RouterPortConfig>`.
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
        } else if open {
            // La ventana sigue abierta: guarda los cambios para el siguiente
            // fotograma. Si se canceló o cerró, se descarta (None).
            self.router_form = Some(form);
        } else {
            self.router_form = None;
        }
    }
}

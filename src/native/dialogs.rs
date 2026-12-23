//! Diálogos modales del frontend nativo: alta de laboratorio/VM/nodo lógico,
//! configuración de router netns, uplink, primitivas L2, instantáneas, ISO y
//! confirmación de acciones destructivas.

use crate::native::app::*;
use crate::protocol::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn show_dialogs(&mut self, ctx: &egui::Context) {
        self.dialog_new_lab(ctx);
        self.dialog_new_vm(ctx);
        self.dialog_new_node(ctx);
        self.dialog_router(ctx);
        self.dialog_uplink(ctx);
        self.dialog_l2(ctx);
        self.dialog_snapshots(ctx);
        self.dialog_iso(ctx);
        self.dialog_confirm(ctx);
    }

    fn dialog_new_lab(&mut self, ctx: &egui::Context) {
        if !self.show_new_lab {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut name = self.new_lab_name.clone();
        egui::Window::new("Nuevo laboratorio")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Nombre del laboratorio");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .desired_width(320.0)
                        .hint_text("Prácticas de enrutamiento"),
                );
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(!name.trim().is_empty(), egui::Button::new("Crear"))
                        .clicked()
                    {
                        submit = true;
                    }
                });
            });
        self.new_lab_name = name.clone();
        if submit && !name.trim().is_empty() {
            let n = name.trim().to_string();
            self.spawn_action("Crear laboratorio", move |c| {
                let lab = c.create_lab(&n)?;
                Ok(format!("{} · {}", lab.name, lab.id))
            });
            self.refresh_labs();
            self.show_new_lab = false;
            self.new_lab_name.clear();
        } else if !open {
            self.show_new_lab = false;
        }
    }

    fn dialog_new_vm(&mut self, ctx: &egui::Context) {
        if !self.show_vm_form {
            return;
        }
        let Some(lab) = self.lab_state.clone() else {
            self.show_vm_form = false;
            return;
        };
        let iso_paths: Vec<String> = self
            .isos
            .as_ref()
            .map(|l| {
                l.isos
                    .iter()
                    .chain(l.images.iter())
                    .map(|i| i.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let bridges: Vec<String> = lab.bridges.iter().map(|b| b.name.clone()).collect();
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.vm_form.clone();
        let mut error = self.vm_form_error.clone();
        egui::Window::new("Nueva máquina virtual")
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(600.0)
                    .show(ui, |ui| {
                        egui::Grid::new("vm-form-grid")
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label("Nombre");
                                ui.text_edit_singleline(&mut form.name);
                                ui.end_row();
                                ui.label("Memoria (MiB)");
                                ui.add(
                                    egui::DragValue::new(&mut form.memory_mb).range(128..=65536),
                                );
                                ui.end_row();
                                ui.label("vCPUs");
                                ui.add(egui::DragValue::new(&mut form.cpus).range(1..=64));
                                ui.end_row();
                                ui.label("Disco (GiB)");
                                ui.add(egui::DragValue::new(&mut form.disk_gb).range(1..=512));
                                ui.end_row();
                                ui.label("ISO de arranque");
                                ui.horizontal(|ui| {
                                    ui.text_edit_singleline(&mut form.iso);
                                    egui::ComboBox::from_id_salt("vm-iso-combo")
                                        .selected_text(if form.iso.is_empty() {
                                            "elegir…"
                                        } else {
                                            "cambiar"
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut form.iso,
                                                String::new(),
                                                "— sin ISO",
                                            );
                                            if let Some(list) = &self.isos {
                                                for iso in &list.isos {
                                                    ui.selectable_value(
                                                        &mut form.iso,
                                                        iso.path.clone(),
                                                        &iso.name,
                                                    );
                                                }
                                                for iso in &list.recent {
                                                    if !list.isos.iter().any(|i| i.path == iso.path)
                                                    {
                                                        ui.selectable_value(
                                                            &mut form.iso,
                                                            iso.path.clone(),
                                                            format!("{} (reciente)", iso.name),
                                                        );
                                                    }
                                                }
                                            }
                                        });
                                });
                                ui.end_row();
                                ui.label("Imagen qcow2 base");
                                ui.horizontal(|ui| {
                                    ui.text_edit_singleline(&mut form.disk_image);
                                    egui::ComboBox::from_id_salt("vm-image-combo")
                                        .selected_text("elegir…")
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut form.disk_image,
                                                String::new(),
                                                "— ninguna",
                                            );
                                            for path in &iso_paths {
                                                if path.to_lowercase().ends_with(".qcow2") {
                                                    ui.selectable_value(
                                                        &mut form.disk_image,
                                                        path.clone(),
                                                        base_name(path),
                                                    );
                                                }
                                            }
                                            if !form.disk_image.is_empty()
                                                && !iso_paths.iter().any(|p| p == &form.disk_image)
                                            {
                                                let current = form.disk_image.clone();
                                                let label = base_name(&current);
                                                ui.selectable_value(
                                                    &mut form.disk_image,
                                                    current,
                                                    label,
                                                );
                                            }
                                        });
                                });
                                ui.end_row();
                            });
                        ui.checkbox(&mut form.offline, "VM aislada sin red (-nic none)");
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong("Interfaces de red");
                            if !form.offline
                                && form.nics.len() < 8
                                && ui.small_button("+ Añadir NIC").clicked()
                            {
                                let default_bridge = bridges.first().cloned().unwrap_or_default();
                                form.nics.push((default_bridge, String::new()));
                            }
                        });
                        if !form.offline {
                            let mut remove = None;
                            let nic_count = form.nics.len();
                            for (i, (bridge, mac)) in form.nics.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(format!("NIC {i}"));
                                    egui::ComboBox::from_id_salt(("vm-nic-bridge", i))
                                        .selected_text(if bridge.is_empty() {
                                            "—"
                                        } else {
                                            bridge.as_str()
                                        })
                                        .show_ui(ui, |ui| {
                                            for b in &bridges {
                                                ui.selectable_value(bridge, b.clone(), b);
                                            }
                                        });
                                    ui.add(
                                        egui::TextEdit::singleline(mac)
                                            .desired_width(150.0)
                                            .hint_text("MAC auto"),
                                    );
                                    if nic_count > 1 && ui.small_button("×").clicked() {
                                        remove = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = remove {
                                form.nics.remove(i);
                            }
                        }
                        ui.separator();
                        ui.checkbox(&mut form.cloud_init, "Añadir seed cloud-init (NoCloud)");
                        if form.cloud_init {
                            egui::Grid::new("vm-ci-grid").num_columns(2).show(ui, |ui| {
                                ui.label("Perfil");
                                egui::ComboBox::from_id_salt("vm-ci-profile")
                                    .selected_text(&form.ci_profile)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut form.ci_profile,
                                            "cloud-init".into(),
                                            "cloud-init estándar",
                                        );
                                        ui.selectable_value(
                                            &mut form.ci_profile,
                                            "alpine-tiny".into(),
                                            "Alpine Tiny Cloud (offline)",
                                        );
                                    });
                                ui.end_row();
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
                        if let Some(err) = &error {
                            ui.label(egui::RichText::new(err).color(ERR_COLOR));
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Cancelar").clicked() {
                                cancel = true;
                            }
                            if ui.button("Crear VM").clicked() {
                                submit = true;
                            }
                        });
                    });
            });
        self.vm_form = form.clone();
        if submit {
            match build_vm_spec(&form) {
                Err(err) => {
                    error = Some(err);
                    self.vm_form_error = error;
                }
                Ok(spec) => {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let label = format!("Crear VM {}", spec.name);
                        self.spawn_action(&label, move |c| {
                            let res = c.add_vm(&lab_id, &spec)?;
                            Ok(res
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&spec.name)
                                .to_string())
                        });
                        self.show_vm_form = false;
                        self.vm_form_error = None;
                    }
                }
            }
        } else if !open {
            self.show_vm_form = false;
        }
    }

    fn dialog_new_node(&mut self, ctx: &egui::Context) {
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
            self.show_node_form = false;
        }
    }

    fn dialog_router(&mut self, ctx: &egui::Context) {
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
            self.router_form = Some(form);
        } else {
            self.router_form = None;
        }
    }

    fn dialog_uplink(&mut self, ctx: &egui::Context) {
        if !self.show_uplink {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.uplink_form.clone();
        egui::Window::new("Autorizar uplink")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Esta acción ejecuta el helper root autorizado mediante sudo para conectar \
                     el laboratorio a una interfaz del host. Requiere confirmación explícita.",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Interfaz del host");
                    ui.text_edit_singleline(&mut form.host_if);
                });
                ui.checkbox(
                    &mut form.l2,
                    "Modo L2 (sin IP ni ruta en el netns; cable al nodo Internet)",
                );
                ui.checkbox(&mut form.nat, "NAT (solo modo L3)");
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Autorizar uplink").clicked() {
                        submit = true;
                    }
                });
            });
        self.uplink_form = form.clone();
        if submit {
            if let Some(lab_id) = self.current_lab.clone() {
                let host_if = non_empty(&form.host_if);
                let nat = form.nat;
                let l2 = form.l2;
                self.spawn_action("Autorizar uplink", move |c| {
                    let res = c.create_uplink(&lab_id, nat, host_if, l2)?;
                    Ok(res
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or("uplink creado")
                        .to_string())
                });
            }
            self.show_uplink = false;
        } else if !open {
            self.show_uplink = false;
        }
    }

    fn dialog_l2(&mut self, ctx: &egui::Context) {
        if self.show_new_bridge {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut name = self.bridge_name.clone();
            egui::Window::new("Nuevo bridge")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Nombre del bridge");
                    ui.text_edit_singleline(&mut name);
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Crear"))
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            self.bridge_name = name.clone();
            if submit && !name.trim().is_empty() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    self.spawn_action("Crear bridge", move |c| {
                        c.add_bridge(&lab_id, &n)?;
                        Ok(n)
                    });
                }
                self.show_new_bridge = false;
            } else if !open {
                self.show_new_bridge = false;
            }
        }
        if self.show_new_link {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut name = self.link_name.clone();
            let mut peer = self.link_peer.clone();
            egui::Window::new("Nuevo enlace veth")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("link-grid").num_columns(2).show(ui, |ui| {
                        ui.label("Extremo A");
                        ui.text_edit_singleline(&mut name);
                        ui.end_row();
                        ui.label("Extremo B (peer)");
                        ui.text_edit_singleline(&mut peer);
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(
                                !name.trim().is_empty() && !peer.trim().is_empty(),
                                egui::Button::new("Crear"),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            self.link_name = name.clone();
            self.link_peer = peer.clone();
            if submit && !name.trim().is_empty() && !peer.trim().is_empty() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    let p = peer.trim().to_string();
                    self.spawn_action("Crear veth", move |c| {
                        c.add_link(&lab_id, &n, &p)?;
                        Ok(format!("{n} ↔ {p}"))
                    });
                }
                self.show_new_link = false;
            } else if !open {
                self.show_new_link = false;
            }
        }
        if self.show_new_vlan {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut parent = self.vlan_parent.clone();
            let mut id = self.vlan_id;
            let parents: Vec<String> = self
                .lab_state
                .as_ref()
                .map(|l| l.interfaces.iter().map(|i| i.name.clone()).collect())
                .unwrap_or_default();
            egui::Window::new("Nueva VLAN 802.1Q")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Interfaz padre");
                        egui::ComboBox::from_id_salt("vlan-parent")
                            .selected_text(if parent.is_empty() {
                                "elegir…"
                            } else {
                                &parent
                            })
                            .show_ui(ui, |ui| {
                                for p in &parents {
                                    ui.selectable_value(&mut parent, p.clone(), p);
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("VLAN ID");
                        ui.add(egui::DragValue::new(&mut id).range(1..=4094));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(!parent.is_empty(), egui::Button::new("Crear"))
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            self.vlan_parent = parent.clone();
            self.vlan_id = id;
            if submit && !parent.is_empty() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let p = parent.clone();
                    self.spawn_action("Crear VLAN", move |c| {
                        c.add_vlan(&lab_id, &p, id as u16)?;
                        Ok(format!("{p}.{id}"))
                    });
                }
                self.show_new_vlan = false;
            } else if !open {
                self.show_new_vlan = false;
            }
        }
    }

    fn dialog_snapshots(&mut self, ctx: &egui::Context) {
        let Some(vm) = self.snapshot_vm.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.snapshot_vm = None;
            return;
        };
        let mut open = true;
        let mut create = false;
        let mut refresh = false;
        let mut new_name = self.snapshot_new.clone();
        let list = self.snapshot_list.clone();
        let running = self
            .lab_state
            .as_ref()
            .and_then(|l| l.vms.iter().find(|v| v.name == vm))
            .map(|v| v.state == "running")
            .unwrap_or(false);
        egui::Window::new(format!("Instantáneas de {vm}"))
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(if running {
                        "VM en marcha: savevm/loadvm/delvm por QMP (en caliente)."
                    } else {
                        "VM detenida: se listan y borran con qemu-img; inicia la VM para restaurar."
                    })
                    .color(MUTED),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut new_name)
                            .desired_width(240.0)
                            .hint_text("nombre de la instantánea"),
                    );
                    if ui
                        .add_enabled(
                            !new_name.trim().is_empty(),
                            egui::Button::new("Crear instantánea"),
                        )
                        .clicked()
                    {
                        create = true;
                    }
                    if ui.small_button("Actualizar").clicked() {
                        refresh = true;
                    }
                });
                ui.separator();
                match &list {
                    None => {
                        ui.label("Cargando instantáneas…");
                    }
                    Some(items) if items.is_empty() => {
                        ui.label(egui::RichText::new("Sin instantáneas todavía.").color(MUTED));
                    }
                    Some(items) => {
                        for snap in items {
                            ui.horizontal(|ui| {
                                ui.strong(snap);
                                if ui
                                    .add_enabled(running, egui::Button::new("Restaurar").small())
                                    .on_disabled_hover_text("Inicia la VM para restaurar")
                                    .clicked()
                                {
                                    self.confirm_action(ConfirmAction::RestoreSnapshot {
                                        lab: lab_id.clone(),
                                        vm: vm.clone(),
                                        snap: snap.clone(),
                                    });
                                }
                                if ui.small_button("Borrar").clicked() {
                                    self.confirm_action(ConfirmAction::DeleteSnapshot {
                                        lab: lab_id.clone(),
                                        vm: vm.clone(),
                                        snap: snap.clone(),
                                    });
                                }
                            });
                        }
                    }
                }
            });
        self.snapshot_new = new_name.clone();
        if create && !new_name.trim().is_empty() {
            let snap = new_name.trim().to_string();
            let vm2 = vm.clone();
            let lab2 = lab_id.clone();
            self.spawn_action("Crear instantánea", move |c| {
                c.create_snapshot(&lab2, &vm2, &snap)?;
                Ok(format!("{vm2} · {snap}"))
            });
            self.snapshot_new.clear();
            refresh = true;
        }
        if refresh {
            let vm2 = vm.clone();
            let lab2 = lab_id.clone();
            self.spawn_task(move |c| {
                let vm3 = vm2.clone();
                let result = c.snapshots(&lab2, &vm3);
                Msg::Snapshots { vm: vm2, result }
            });
        }
        if !open {
            self.snapshot_vm = None;
            self.snapshot_list = None;
        }
    }

    fn dialog_iso(&mut self, ctx: &egui::Context) {
        let Some(vm) = self.iso_edit_vm.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.iso_edit_vm = None;
            return;
        };
        let options: Vec<String> = self
            .isos
            .as_ref()
            .map(|l| l.isos.iter().map(|i| i.path.clone()).collect())
            .unwrap_or_default();
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut value = self.iso_edit_value.clone();
        egui::Window::new(format!("ISO de arranque de {vm}"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Ruta de la ISO (vacío para arrancar desde el disco)");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut value).desired_width(340.0));
                    egui::ComboBox::from_id_salt("iso-edit-combo")
                        .selected_text("elegir…")
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut value, String::new(), "— sin ISO");
                            for p in &options {
                                ui.selectable_value(&mut value, p.clone(), base_name(p));
                            }
                        });
                });
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Aplicar ISO").clicked() {
                        submit = true;
                    }
                });
            });
        self.iso_edit_value = value.clone();
        if submit {
            let iso = non_empty(&value);
            self.spawn_action("Cambiar ISO", move |c| {
                c.set_vm_iso(&lab_id, &vm, iso.as_deref())?;
                Ok(format!(
                    "{vm} · {}",
                    iso.as_deref()
                        .map(base_name)
                        .unwrap_or_else(|| "sin ISO".into())
                ))
            });
            self.iso_edit_vm = None;
        } else if !open {
            self.iso_edit_vm = None;
        }
    }

    fn dialog_confirm(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.confirm.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut confirm = false;
        egui::Window::new(&dialog.title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(&dialog.text);
                if dialog.ask_keep_disk {
                    ui.checkbox(&mut dialog.keep_disk, "Conservar disco qcow2");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Confirmar").clicked() {
                        confirm = true;
                    }
                });
            });
        if confirm {
            self.confirm = Some(dialog);
            self.execute_confirm();
        } else if open && !cancel {
            self.confirm = Some(dialog);
        }
    }
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn subtype_options(kind: &str, backend: &str) -> Vec<(&'static str, &'static str)> {
    if kind == "equipment" {
        return vec![
            ("pc", "PC Linux"),
            ("server", "Servidor"),
            ("cloud", "Cloud-init (Debian/Ubuntu)"),
            ("alpine", "Alpine Cloud (Tiny Cloud sin red)"),
        ];
    }
    if backend == "vm" {
        return vec![("vm", "VM")];
    }
    if kind == "router" {
        return vec![("netns", "Router ligero (netns)")];
    }
    if kind == "switch" {
        return vec![("bridge", "Switch bridge")];
    }
    if backend == "uplink" || kind == "internet" {
        return vec![("uplink", "Uplink autorizado")];
    }
    vec![("uplink", "Uplink")]
}

fn parse_kind(kind: &str) -> NodeKind {
    match kind {
        "router" => NodeKind::Router,
        "switch" => NodeKind::Switch,
        "internet" => NodeKind::Internet,
        _ => NodeKind::Equipment,
    }
}

fn parse_backend(backend: &str) -> NodeBackend {
    match backend {
        "netns" => NodeBackend::Netns,
        "bridge" => NodeBackend::Bridge,
        "uplink" => NodeBackend::Uplink,
        _ => NodeBackend::Vm,
    }
}

fn build_vm_spec(form: &VmForm) -> Result<VmSpec, String> {
    let name = form.name.trim().to_string();
    if name.is_empty() {
        return Err("Indica un nombre para la VM".into());
    }
    let nics: Vec<NicSpec> = if form.offline {
        Vec::new()
    } else {
        form.nics
            .iter()
            .filter(|(bridge, _)| !bridge.trim().is_empty())
            .map(|(bridge, mac)| NicSpec {
                bridge: bridge.trim().to_string(),
                mac: non_empty(mac),
            })
            .collect()
    };
    if !form.offline && nics.is_empty() {
        return Err("Añade al menos una NIC o marca «VM aislada sin red»".into());
    }
    let iso = non_empty(&form.iso);
    let disk_image = non_empty(&form.disk_image);
    let cloud_init = if form.cloud_init {
        let profile = if form.ci_profile == "alpine-tiny" {
            "alpine-tiny"
        } else {
            "cloud-init"
        };
        if profile == "alpine-tiny" {
            if form.ci_password.is_empty() {
                return Err("Alpine Tiny Cloud necesita una contraseña para root y alpine".into());
            }
            if disk_image.is_none() {
                return Err("Indica una imagen qcow2 de Alpine Cloud (disco base)".into());
            }
        }
        if profile == "cloud-init" {
            if let Some(image) = &disk_image {
                if image.to_lowercase().contains("nocloud") {
                    return Err("Las imágenes Debian «nocloud» no incluyen cloud-init; usa la variante genericcloud o generic.".into());
                }
            }
        }
        Some(CloudInit {
            user: if form.ci_user.trim().is_empty() {
                "root".into()
            } else {
                form.ci_user.trim().to_string()
            },
            password: if form.ci_password.is_empty() {
                None
            } else {
                Some(form.ci_password.clone())
            },
            ssh_key: non_empty(&form.ci_ssh_key),
            profile: Some(profile.to_string()),
        })
    } else {
        None
    };
    Ok(VmSpec {
        name,
        memory_mb: form.memory_mb.max(128),
        cpus: form.cpus.max(1),
        disk_gb: form.disk_gb.max(1),
        iso,
        bridge: nics.first().map(|n| n.bridge.clone()).unwrap_or_default(),
        mac: nics.first().and_then(|n| n.mac.clone()),
        nics,
        cloud_init,
        disk_image,
        offline: form.offline,
        role: String::new(),
        subtype: String::new(),
    })
}

fn build_node_request(form: &NodeForm) -> Result<NodeCreateRequest, String> {
    let name = form.name.trim().to_string();
    if name.is_empty() {
        return Err("Indica un nombre para el nodo".into());
    }
    let kind = parse_kind(&form.kind);
    let backend = parse_backend(&form.backend);
    let vm = if backend == NodeBackend::Vm {
        let cloud_init = if kind == NodeKind::Equipment
            && (form.subtype == "cloud" || form.subtype == "alpine")
        {
            let profile = if form.subtype == "alpine" {
                "alpine-tiny"
            } else {
                "cloud-init"
            };
            if profile == "alpine-tiny" {
                if form.ci_password.is_empty() {
                    return Err(
                        "Alpine Tiny Cloud necesita una contraseña para root y alpine".into(),
                    );
                }
                if non_empty(&form.disk_image).is_none() {
                    return Err("Alpine Cloud necesita una imagen qcow2 base".into());
                }
            }
            Some(CloudInit {
                user: if form.ci_user.trim().is_empty() {
                    "root".into()
                } else {
                    form.ci_user.trim().to_string()
                },
                password: if form.ci_password.is_empty() {
                    None
                } else {
                    Some(form.ci_password.clone())
                },
                ssh_key: non_empty(&form.ci_ssh_key),
                profile: Some(profile.to_string()),
            })
        } else {
            None
        };
        Some(VmSpec {
            name: name.clone(),
            memory_mb: form.memory_mb.max(128),
            cpus: form.cpus.max(1),
            disk_gb: form.disk_gb.max(1),
            iso: non_empty(&form.iso),
            bridge: String::new(),
            mac: None,
            nics: Vec::new(),
            cloud_init,
            disk_image: non_empty(&form.disk_image),
            offline: false,
            role: String::new(),
            subtype: form.subtype.clone(),
        })
    } else {
        None
    };
    Ok(NodeCreateRequest {
        name,
        kind,
        backend,
        subtype: form.subtype.clone(),
        ports: form.ports.clamp(1, 8),
        x: None,
        y: None,
        vm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_form() -> VmForm {
        let mut f = VmForm::new("lab0");
        f.name = "cliente".into();
        f.iso = "/isos/debian.iso".into();
        f
    }

    #[test]
    fn vm_spec_normaliza_nics_y_disco() {
        let mut f = vm_form();
        f.nics.push(("lab1".into(), "  ".into()));
        let spec = build_vm_spec(&f).expect("spec válido");
        assert_eq!(spec.name, "cliente");
        assert_eq!(spec.nics.len(), 2);
        assert_eq!(spec.nics[0].bridge, "lab0");
        assert_eq!(spec.nics[1].bridge, "lab1");
        assert_eq!(spec.bridge, "lab0");
        assert_eq!(spec.iso.as_deref(), Some("/isos/debian.iso"));
        assert!(!spec.offline);
    }

    #[test]
    fn vm_aislada_no_tiene_nics() {
        let mut f = vm_form();
        f.offline = true;
        let spec = build_vm_spec(&f).expect("spec válido");
        assert!(spec.nics.is_empty());
        assert!(spec.bridge.is_empty());
    }

    #[test]
    fn vm_sin_nombre_o_sin_red_falla() {
        let mut f = vm_form();
        f.name = "  ".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("nombre"));
        let mut f = vm_form();
        f.nics.clear();
        assert!(build_vm_spec(&f).unwrap_err().contains("NIC"));
    }

    #[test]
    fn alpine_tiny_exige_password_e_imagen() {
        let mut f = vm_form();
        f.cloud_init = true;
        f.ci_profile = "alpine-tiny".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("contraseña"));
        f.ci_password = "secreto".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("imagen"));
        f.disk_image = "/isos/alpine.qcow2".into();
        let spec = build_vm_spec(&f).expect("spec válido");
        assert!(spec.cloud_init.is_some());
    }

    #[test]
    fn node_request_valida_combinaciones() {
        let mut form = NodeForm {
            name: "R1".into(),
            kind: "router".into(),
            backend: "netns".into(),
            subtype: "netns".into(),
            ports: 3,
            ..Default::default()
        };
        let req = build_node_request(&form).expect("nodo válido");
        assert_eq!(req.kind, NodeKind::Router);
        assert_eq!(req.backend, NodeBackend::Netns);
        assert_eq!(req.ports, 3);
        assert!(req.vm.is_none());

        form.kind = "internet".into();
        form.backend = "uplink".into();
        form.subtype = "uplink".into();
        let req = build_node_request(&form).expect("nodo internet válido");
        assert_eq!(req.kind, NodeKind::Internet);
        assert_eq!(req.backend, NodeBackend::Uplink);
    }
}

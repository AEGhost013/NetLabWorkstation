//! Diálogos de VM, instantáneas e ISO.

use super::forms::*;
use super::*;
use eframe::egui;

/// Aplana el árbol de la biblioteca en pares `(etiqueta, ruta absoluta)` para
/// el desplegable de carpetas compartidas. Incluye la raíz de la biblioteca.
fn resource_dir_choices(
    home: &std::path::Path,
    nodes: &[crate::resources::ResourceNode],
) -> Vec<(String, String)> {
    fn walk(
        nodes: &[crate::resources::ResourceNode],
        base: &std::path::Path,
        out: &mut Vec<(String, String)>,
    ) {
        for node in nodes {
            let abs = base.join(&node.path);
            out.push((node.path.clone(), abs.to_string_lossy().to_string()));
            walk(&node.children, base, out);
        }
    }
    let base = home.join("recursos");
    let mut out = vec![("biblioteca".to_string(), base.to_string_lossy().to_string())];
    walk(nodes, &base, &mut out);
    out
}

/// Editor reutilizable de la lista de carpetas compartidas (formulario de VM
/// nueva y diálogo de VM existente): nombre, ruta del host o de la biblioteca,
/// solo lectura y comando de montaje 9p para el invitado.
fn shared_folders_editor(
    ui: &mut egui::Ui,
    folders: &mut Vec<crate::protocol::SharedFolder>,
    library_dirs: &[(String, String)],
) {
    ui.horizontal(|ui| {
        ui.strong("Carpetas compartidas (virtio-9p)");
        if folders.len() < 16 && ui.small_button("+ Añadir carpeta").clicked() {
            folders.push(crate::protocol::SharedFolder {
                name: String::new(),
                path: String::new(),
                read_only: true,
            });
        }
    });
    if folders.is_empty() {
        ui.label(
            egui::RichText::new(
                "Sin carpetas compartidas. El invitado las verá como dispositivos 9p al arrancar.",
            )
            .small()
            .color(palette().muted),
        );
        return;
    }
    let mut remove = None;
    for (i, folder) in folders.iter_mut().enumerate() {
        ui.push_id(("shared-folder", i), |ui| {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Nombre");
                    ui.add(
                        egui::TextEdit::singleline(&mut folder.name)
                            .desired_width(120.0)
                            .hint_text("docs"),
                    );
                    ui.checkbox(&mut folder.read_only, "Solo lectura");
                    if ui
                        .small_button(egui_phosphor::regular::X)
                        .on_hover_text("Quitar carpeta compartida")
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Ruta host");
                    ui.add(
                        egui::TextEdit::singleline(&mut folder.path)
                            .desired_width(260.0)
                            .hint_text("/ruta/en/host o carpeta de la biblioteca"),
                    );
                    browse_folder_button(ui, &mut folder.path, "Elegir carpeta del host");
                    egui::ComboBox::from_id_salt("shared-folder-library")
                        .selected_text("Biblioteca…")
                        .show_ui(ui, |ui| {
                            for (label, abs) in library_dirs {
                                ui.selectable_value(&mut folder.path, abs.clone(), label);
                            }
                        });
                });
                if !folder.name.trim().is_empty() && !folder.path.trim().is_empty() {
                    ui.label(
                        egui::RichText::new(format!(
                            "Etiqueta 9p: {} · {}",
                            crate::protocol::shared_mount_tag(folder.name.trim()),
                            shared_mount_command(folder)
                        ))
                        .small()
                        .color(palette().muted),
                    );
                }
            });
        });
    }
    if let Some(i) = remove {
        folders.remove(i);
    }
}

impl NativeApp {
    pub(super) fn dialog_new_vm(&mut self, ctx: &egui::Context) {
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
        let library_dirs = resource_dir_choices(&self.home, &self.resource_tree);
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.vm_form.clone();
        let mut error = self.vm_form_error.clone();
        egui::Window::new("Nueva máquina virtual")
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        egui::Grid::new("vm-form-grid")
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label("Nombre");
                                ui.vertical(|ui| {
                                    ui.text_edit_singleline(&mut form.name);
                                    if !form.name.trim().is_empty() {
                                        if let Err(err) =
                                            crate::validate::validate_vm_name(&form.name)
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
                                    browse_open_button(
                                        ui,
                                        &mut form.iso,
                                        "Elegir ISO de arranque",
                                        "Imágenes de disco",
                                        &["iso", "img"],
                                    );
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
                                    browse_open_button(
                                        ui,
                                        &mut form.disk_image,
                                        "Elegir imagen qcow2 base",
                                        "Imágenes qcow2",
                                        &["qcow2"],
                                    );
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
                                    if nic_count > 1
                                        && ui.small_button(egui_phosphor::regular::X).clicked()
                                    {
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
                        ui.separator();
                        shared_folders_editor(ui, &mut form.shared_folders, &library_dirs);
                        if escape_pressed(ui) {
                            cancel = true;
                        }
                    });
                if let Some(err) = &error {
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                let (footer_cancel, footer_submit) = dialog_actions(ui, "Crear VM");
                cancel |= footer_cancel;
                submit |= footer_submit;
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
        } else if !open || cancel {
            self.show_vm_form = false;
        }
    }

    pub(super) fn dialog_snapshots(&mut self, ctx: &egui::Context) {
        let Some(vm) = self.snapshot_vm.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.snapshot_vm = None;
            return;
        };
        let mut open = true;
        let mut cancel = false;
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
            .movable(true)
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
                    .color(palette().muted),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut new_name)
                            .id(egui::Id::unique("snapshot-name"))
                            .desired_width(240.0)
                            .hint_text("nombre de la instantánea"),
                    );
                    let validation = crate::validate::validate_snapshot_name(new_name.trim());
                    let can_create = validation.is_ok();
                    if primary_button_enabled(
                        ui,
                        "Crear instantánea",
                        can_create,
                        validation
                            .as_ref()
                            .err()
                            .map(|err| err.to_string())
                            .as_deref()
                            .unwrap_or("Escribe un nombre para la instantánea"),
                    )
                    .clicked()
                        && can_create
                    {
                        create = true;
                    }
                    if ui.small_button("Actualizar").clicked() {
                        refresh = true;
                    }
                });
                if !new_name.trim().is_empty() {
                    if let Err(err) = crate::validate::validate_snapshot_name(new_name.trim()) {
                        ui.label(
                            egui::RichText::new(err.to_string())
                                .small()
                                .color(palette().err),
                        );
                    }
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                match &list {
                    None => {
                        ui.label(
                            egui::RichText::new("Cargando instantáneas…").color(palette().muted),
                        );
                    }
                    Some(items) if items.is_empty() => {
                        ui.label(
                            egui::RichText::new("Sin instantáneas todavía.").color(palette().muted),
                        );
                    }
                    Some(items) => {
                        for snap in items {
                            ui.push_id(("snapshot", snap), |ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(snap);
                                    if ui
                                        .add_enabled(
                                            running,
                                            egui::Button::new("Restaurar").small(),
                                        )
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
                            });
                        }
                    }
                }
            });
        self.snapshot_new = new_name.clone();
        if create && crate::validate::validate_snapshot_name(new_name.trim()).is_ok() {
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
        if !open || cancel {
            self.snapshot_vm = None;
            self.snapshot_list = None;
        }
    }

    pub(super) fn dialog_iso(&mut self, ctx: &egui::Context) {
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
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Ruta de la ISO (vacío para arrancar desde el disco)");
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut value)
                            .id(egui::Id::unique("iso-edit-path"))
                            .desired_width(340.0),
                    );
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    egui::ComboBox::from_id_salt("iso-edit-combo")
                        .selected_text("elegir…")
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut value, String::new(), "— sin ISO");
                            for p in &options {
                                ui.selectable_value(&mut value, p.clone(), base_name(p));
                            }
                        });
                    browse_open_button(
                        ui,
                        &mut value,
                        "Elegir ISO de arranque",
                        "Imágenes de disco",
                        &["iso", "img"],
                    );
                });
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) = dialog_actions(ui, "Aplicar ISO");
                cancel |= footer_cancel;
                submit |= footer_submit;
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
        } else if !open || cancel {
            self.iso_edit_vm = None;
        }
    }

    pub(super) fn dialog_vm_config(&mut self, ctx: &egui::Context) {
        let Some(form) = self.vm_config_edit.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.vm_config_edit = None;
            return;
        };
        let current = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.vms.iter().find(|vm| vm.name == form.vm))
            .cloned();
        let running = current
            .as_ref()
            .map(|vm| vm.state == "running")
            .unwrap_or(false);
        let min_disk = current.as_ref().map(|vm| vm.disk_gb).unwrap_or(1);
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut edited = form.clone();
        egui::Window::new(format!("Configuración de {}", form.vm))
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(400.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(if running {
                        "La VM está en marcha: detenla para cambiar su configuración."
                    } else {
                        "Los cambios se aplican al arrancar la VM. El disco solo puede ampliarse."
                    })
                    .color(if running {
                        palette().warn
                    } else {
                        palette().muted
                    }),
                );
                ui.separator();
                egui::Grid::new("vm-config-grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Memoria (MiB)");
                        ui.add_enabled(
                            !running,
                            egui::DragValue::new(&mut edited.memory_mb).range(128..=65536),
                        );
                        ui.end_row();
                        ui.label("vCPUs");
                        ui.add_enabled(
                            !running,
                            egui::DragValue::new(&mut edited.cpus).range(1..=64),
                        );
                        ui.end_row();
                        ui.label("Disco (GiB)");
                        ui.add_enabled(
                            !running,
                            egui::DragValue::new(&mut edited.disk_gb).range(min_disk..=512),
                        );
                        ui.end_row();
                    });
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    "Guardar configuración",
                    !running,
                    "Detén la VM para cambiar su configuración",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.vm_config_edit = Some(edited.clone());
        if submit && !running {
            let vm = edited.vm.clone();
            let update = crate::protocol::VmConfigUpdate {
                memory_mb: Some(edited.memory_mb),
                cpus: Some(edited.cpus),
                disk_gb: Some(edited.disk_gb),
            };
            self.spawn_action("Configuración de VM", move |c| {
                let res = c.set_vm_config(&lab_id, &vm, &update)?;
                Ok(format!(
                    "{vm} · {} MiB · {} vCPU · {} GiB",
                    res.get("memory_mb").and_then(|v| v.as_u64()).unwrap_or(0),
                    res.get("cpus").and_then(|v| v.as_u64()).unwrap_or(0),
                    res.get("disk_gb").and_then(|v| v.as_u64()).unwrap_or(0)
                ))
            });
            self.vm_config_edit = None;
        } else if !open || cancel {
            self.vm_config_edit = None;
        }
    }

    pub(super) fn dialog_shared_folders(&mut self, ctx: &egui::Context) {
        let Some(vm) = self.shared_edit_vm.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.shared_edit_vm = None;
            return;
        };
        let library_dirs = resource_dir_choices(&self.home, &self.resource_tree);
        let running = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.vms.iter().find(|v| v.name == vm))
            .map(|v| v.state == "running")
            .unwrap_or(false);
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut folders = self.shared_edit_folders.clone();
        egui::Window::new(format!("Carpetas compartidas de {vm}"))
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(if running {
                        "VM en marcha: los cambios se aplicarán cuando la reinicies (virtio-9p no admite cambios en caliente)."
                    } else {
                        "Las carpetas se exponen con virtio-9p al arrancar la VM. Por defecto son de solo lectura."
                    })
                    .color(palette().muted),
                );
                ui.separator();
                shared_folders_editor(ui, &mut folders, &library_dirs);
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) =
                    dialog_actions(ui, "Guardar carpetas");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.shared_edit_folders = folders.clone();
        if submit {
            let vm2 = vm.clone();
            let lab2 = lab_id.clone();
            self.spawn_action("Carpetas compartidas", move |c| {
                let res = c.set_vm_shared_folders(&lab2, &vm2, &folders)?;
                let suffix = if res
                    .get("restart_required")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    " (reinicia la VM para aplicarlas)"
                } else {
                    ""
                };
                Ok(format!("{vm2} · {} carpeta(s){suffix}", folders.len()))
            });
            self.shared_edit_vm = None;
        } else if !open || cancel {
            self.shared_edit_vm = None;
        }
    }
}

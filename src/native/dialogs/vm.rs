//! Diálogos de VM, instantáneas e ISO.
//!
//! - `dialog_new_vm`: formulario de creación de VM (red, cloud-init, ISO e
//!   imagen qcow2 base). Valida con [`build_vm_spec`].
//! - `dialog_snapshots`: lista/crea/borra/restaura instantáneas de una VM.
//! - `dialog_iso`: cambia la ISO de arranque de una VM ya creada.

use super::forms::*;
use super::*;
use eframe::egui;

impl NativeApp {
    /// Pinta el diálogo «Nueva máquina virtual» si `show_vm_form` está activo.
    ///
    /// Los campos se editan sobre una copia local (`form`); al confirmar se
    /// valida con `build_vm_spec` y, si es válida, se lanza `add_vm`. Si la
    /// validación falla, el error se muestra en el propio diálogo sin cerrarlo.
    pub(super) fn dialog_new_vm(&mut self, ctx: &egui::Context) {
        if !self.show_vm_form {
            return;
        }
        // Sin laboratorio seleccionado no hay dónde crear la VM: cerramos.
        let Some(lab) = self.lab_state.clone() else {
            self.show_vm_form = false;
            return;
        };
        // Rutas de ISOs + imágenes disponibles para los combos de selección.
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
                // `ScrollArea` evita que el formulario se desborde cuando
                // cloud-init y varias NICs están activas a la vez.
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
                                    // Combo que escribe directamente en
                                    // `form.iso` la ruta elegida.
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
                                            // Solo las imágenes .qcow2
                                            // pueden usarse como disco base.
                                            for path in &iso_paths {
                                                if path.to_lowercase().ends_with(".qcow2") {
                                                    ui.selectable_value(
                                                        &mut form.disk_image,
                                                        path.clone(),
                                                        base_name(path),
                                                    );
                                                }
                                            }
                                            // Si la ruta escrita a mano no
                                            // está en la lista, se añade como
                                            // opción para que el combo la muestre.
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
                        // NICs solo si la VM no es offline.
                        ui.horizontal(|ui| {
                            ui.strong("Interfaces de red");
                            // Máximo 8 NICs y solo con red habilitada; al
                            // añadir se elige el primer bridge disponible.
                            if !form.offline
                                && form.nics.len() < 8
                                && ui.small_button("+ Añadir NIC").clicked()
                            {
                                let default_bridge = bridges.first().cloned().unwrap_or_default();
                                form.nics.push((default_bridge, String::new()));
                            }
                        });
                        if !form.offline {
                            // No se puede quitar un elemento del Vec mientras
                            // se itera: se anota el índice y se borra al final.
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
                        // El perfil «alpine-tiny» exige disco base y
                        // contraseña; la validación final está en `build_vm_spec`.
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
            // Validación pura fuera de egui: o devuelve error legible o una
            // `VmSpec` lista para enviar al backend.
            match build_vm_spec(&form) {
                Err(err) => {
                    error = Some(err);
                    self.vm_form_error = error;
                }
                Ok(spec) => {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let label = format!("Crear VM {}", spec.name);
                        // `move` transfiere `lab_id` y `spec` al hilo de la
                        // acción; el nombre por defecto se toma del spec.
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
            // Cerrar la ventana (X) descarta el formulario.
            self.show_vm_form = false;
        }
    }

    /// Pinta el diálogo de instantáneas de la VM en `snapshot_vm`.
    ///
    /// Crea instantáneas nuevas y pide confirmación antes de restaurar o
    /// borrar (acciones destructivas). La lista se recarga con una tarea
    /// asíncrona cuyo resultado llega como `Msg::Snapshots`.
    pub(super) fn dialog_snapshots(&mut self, ctx: &egui::Context) {
        // Sin VM ni laboratorio seleccionados el diálogo no aplica.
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
        // Determina si la VM está arrancada: restauración solo se permite en
        // caliente vía QMP; parada solo lista y borra con qemu-img.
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
                // `list` es un Option: None = cargando, Some(vec) = resultado.
                // El tercer brazo solo entra si Some y no está vacío.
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
                                // El botón se deshabilita si la VM no corre;
                                // si se pulsa, se encola una confirmación en
                                // lugar de ejecutar de inmediato.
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
            // Tras crear hay que recargar la lista.
            refresh = true;
        }
        if refresh {
            // Se clona el `vm` porque `Msg::Snapshots` lo necesita para
            // correlacionar la respuesta con el diálogo abierto.
            let vm2 = vm.clone();
            let lab2 = lab_id.clone();
            self.spawn_task(move |c| {
                let vm3 = vm2.clone();
                let result = c.snapshots(&lab2, &vm3);
                Msg::Snapshots { vm: vm2, result }
            });
        }
        if !open {
            // Al cerrar la ventana se limpia la VM y la lista cacheada.
            self.snapshot_vm = None;
            self.snapshot_list = None;
        }
    }

    /// Pinta el diálogo para cambiar la ISO de arranque de `iso_edit_vm`.
    ///
    /// Un valor vacío significa arrancar desde el disco (se envía `None`).
    /// Al aplicar se lanza `set_vm_iso` y se cierra el diálogo.
    pub(super) fn dialog_iso(&mut self, ctx: &egui::Context) {
        let Some(vm) = self.iso_edit_vm.clone() else {
            return;
        };
        let Some(lab_id) = self.current_lab.clone() else {
            self.iso_edit_vm = None;
            return;
        };
        // Solo se ofrecen las ISOs del catálogo actual (no imágenes qcow2).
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
            // `non_empty` normaliza: texto vacío/espacios -> None (sin ISO).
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
}

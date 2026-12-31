//! Vista de máquinas virtuales: listado, acciones, ISO y snapshots.

use crate::native::app::*;
use eframe::egui;
use std::path::Path;

impl NativeApp {
    pub(in crate::native) fn view_machines(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            super::loading_lab(ui);
            return;
        };
        ui.horizontal(|ui| {
            ui.heading("Máquinas virtuales");
            ui.separator();
            if ui.button("+ Nueva VM").clicked() {
                self.open_vm_form();
            }
            if ui.button("Refrescar ISOs").clicked() {
                self.refresh_isos();
            }
            ui.label(
                egui::RichText::new("QEMU/KVM dentro del netns del laboratorio")
                    .color(palette().muted)
                    .small(),
            );
        });
        ui.separator();
        if lab.vms.is_empty() {
            ui.add_space(SPACE_LG);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(egui_phosphor::regular::DESKTOP)
                        .size(28.0)
                        .color(palette().muted),
                );
                ui.strong("Todavía no hay máquinas virtuales");
                ui.label(
                    egui::RichText::new(
                        "Crea una VM para arrancarla dentro del netns aislado del laboratorio.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(SPACE_SM);
                if primary_button(
                    ui,
                    &format!("{}  Crear primera VM", egui_phosphor::regular::PLUS),
                )
                .clicked()
                {
                    self.open_vm_form();
                }
            });
            ui.add_space(SPACE_LG);
            return;
        }
        let two_columns = ui.available_width() >= 760.0;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let vms = lab.vms.clone();
            if two_columns {
                ui.columns(2, |columns| {
                    for (index, vm) in vms.iter().enumerate() {
                        let ui = &mut columns[index % 2];
                        ui.push_id(("vm-card", &vm.name), |ui| {
                            self.show_vm_card(ui, &lab, vm);
                        });
                    }
                });
            } else {
                for vm in &vms {
                    ui.push_id(("vm-card", &vm.name), |ui| {
                        self.show_vm_card(ui, &lab, vm);
                    });
                }
            }
        });
    }

    fn show_vm_card(
        &mut self,
        ui: &mut egui::Ui,
        lab: &crate::protocol::LabState,
        vm: &crate::protocol::VmInfo,
    ) {
        let card = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(&vm.name);
                let color = match vm.state.as_str() {
                    "running" => palette().running,
                    "error" => palette().err,
                    _ => palette().muted,
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{} {}",
                        egui_phosphor::regular::DOT,
                        state_label(&vm.state)
                    ))
                    .color(color),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{} MiB · {} vCPU · {} GiB",
                        vm.memory_mb, vm.cpus, vm.disk_gb
                    ))
                    .color(palette().muted),
                );
                if vm.offline {
                    ui.label(egui::RichText::new("sin red").color(palette().warn).small());
                }
                if vm.cloud_init {
                    ui.label(
                        egui::RichText::new(format!(
                            "cloud-init{}",
                            vm.cloud_init_profile
                                .as_ref()
                                .map(|p| format!(" · {p}"))
                                .unwrap_or_default()
                        ))
                        .color(palette().muted)
                        .small(),
                    );
                }
            });
            ui.label(format!(
                "Bridge: {} · Tap: {} · MAC: {}",
                if vm.bridge.is_empty() {
                    "—"
                } else {
                    &vm.bridge
                },
                vm.tap,
                vm.mac
            ));
            if !vm.nics.is_empty() {
                let nics: Vec<String> = vm
                    .nics
                    .iter()
                    .map(|n| format!("NIC {} -> {} ({})", n.index, n.bridge, n.tap))
                    .collect();
                ui.label(
                    egui::RichText::new(nics.join(" · "))
                        .color(palette().muted)
                        .small(),
                );
            }
            ui.label(format!(
                "ISO: {} · Disco: {}",
                vm.iso
                    .as_deref()
                    .map(base_name)
                    .unwrap_or_else(|| "—".into()),
                vm.disk
            ));
            if let Some(img) = &vm.disk_image {
                ui.label(
                    egui::RichText::new(format!("Imagen base: {img}"))
                        .small()
                        .color(palette().muted),
                );
            }
            if !vm.shared_folders.is_empty() {
                let folders: Vec<String> = vm
                    .shared_folders
                    .iter()
                    .map(|f| {
                        format!(
                            "{} -> {} ({})",
                            f.name,
                            f.path,
                            if f.read_only { "ro" } else { "rw" }
                        )
                    })
                    .collect();
                ui.label(
                    egui::RichText::new(format!("Carpetas compartidas: {}", folders.join(" · ")))
                        .small()
                        .color(palette().muted),
                );
            }
            if let Some(err) = &vm.error {
                ui.label(egui::RichText::new(err).color(palette().err));
            }
            ui.horizontal_wrapped(|ui| {
                if vm.state == "running" {
                    if ui.button("Detener").clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            let name = vm.name.clone();
                            self.spawn_action("Detener VM", move |c| {
                                c.vm_action(&lab_id, &name, "stop")?;
                                Ok(name)
                            });
                        }
                    }
                    if ui.button("Forzar parada").clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            let name = vm.name.clone();
                            self.spawn_action("Forzar parada", move |c| {
                                c.stop_vm_force(&lab_id, &name)?;
                                Ok(name)
                            });
                        }
                    }
                    if ui.button("Consola serial").clicked() {
                        let ctx = ui.ctx().clone();
                        self.open_vm_serial_ws(&ctx, &vm.name);
                    }
                    if vm.vnc && ui.button("Pantalla VNC").clicked() {
                        let ctx = ui.ctx().clone();
                        self.open_vnc(&ctx, &vm.name);
                    }
                } else if primary_button(ui, &format!("{} Iniciar", egui_phosphor::regular::PLAY))
                    .clicked()
                {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let name = vm.name.clone();
                        self.spawn_action("Iniciar VM", move |c| {
                            c.vm_action(&lab_id, &name, "start")?;
                            Ok(name)
                        });
                    }
                }
                if ui.button("Instantáneas…").clicked() {
                    self.open_snapshots(&vm.name);
                }
                if ui
                    .add_enabled(vm.state != "running", egui::Button::new("Configuración…"))
                    .on_disabled_hover_text("Detén la VM para cambiar RAM, vCPU o disco")
                    .clicked()
                {
                    self.open_vm_config_editor(&vm.name);
                }
                if ui.button("Cambiar ISO…").clicked() {
                    self.open_iso_editor(&vm.name, vm.iso.as_deref());
                }
                if ui.button("Carpetas compartidas…").clicked() {
                    self.open_shared_folders(&vm.name);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Eliminar…").clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            self.confirm_action(ConfirmAction::DeleteVm {
                                lab: lab_id,
                                name: vm.name.clone(),
                            });
                        }
                    }
                });
            });
            let running = vm.state == "running";
            self.vm_disk_backup_ui(ui, &vm.name, running);
            if !lab.bridges.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Adjuntar NIC 0 a:");
                    let current =
                        self.vm_attach_bridge
                            .get(&vm.name)
                            .cloned()
                            .unwrap_or_else(|| {
                                vm.nics
                                    .first()
                                    .map(|n| n.bridge.clone())
                                    .unwrap_or_else(|| vm.bridge.clone())
                            });
                    let mut chosen = current;
                    egui::ComboBox::from_id_salt(("vm-attach", &vm.name))
                        .selected_text(if chosen.is_empty() { "—" } else { &chosen })
                        .show_ui(ui, |ui| {
                            for bridge in &lab.bridges {
                                ui.selectable_value(&mut chosen, bridge.name.clone(), &bridge.name);
                            }
                        });
                    self.vm_attach_bridge
                        .insert(vm.name.clone(), chosen.clone());
                    if ui.button("Mover NIC").clicked() && !chosen.is_empty() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            let name = vm.name.clone();
                            self.spawn_action("Mover NIC", move |c| {
                                c.attach_vm(&lab_id, &name, &chosen, 0)?;
                                Ok(format!("{name} -> {chosen}"))
                            });
                        }
                    }
                });
            }
        });
        card.response
            .context_menu(|ui| self.vm_context_menu(ui, vm, true));
    }

    /// Menú contextual reutilizable de una VM (Máquinas, Bajo el capó y
    /// topología). Las acciones destructivas siempre piden confirmación.
    pub(in crate::native) fn vm_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        vm: &crate::protocol::VmInfo,
        include_delete: bool,
    ) {
        let running = vm.state == "running";
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        if menu_item(
            ui,
            if running {
                egui_phosphor::regular::STOP
            } else {
                egui_phosphor::regular::PLAY
            },
            if running { "Detener VM" } else { "Iniciar VM" },
            None,
            true,
        ) {
            let name = vm.name.clone();
            let action = if running { "stop" } else { "start" };
            let label = if running { "Detener VM" } else { "Iniciar VM" };
            let lab_id = lab_id.clone();
            self.spawn_action(label, move |c| {
                c.vm_action(&lab_id, &name, action)?;
                Ok(name)
            });
            ui.close();
        }
        if running
            && menu_item(
                ui,
                egui_phosphor::regular::WARNING,
                "Forzar parada",
                None,
                true,
            )
        {
            let name = vm.name.clone();
            let lab_id = lab_id.clone();
            self.spawn_action("Forzar parada", move |c| {
                c.stop_vm_force(&lab_id, &name)?;
                Ok(name)
            });
            ui.close();
        }
        ui.separator();
        if menu_item(
            ui,
            egui_phosphor::regular::TERMINAL_WINDOW,
            "Consola serial",
            None,
            running,
        ) {
            let ctx = ui.ctx().clone();
            self.open_vm_serial_ws(&ctx, &vm.name);
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::MONITOR,
            "Pantalla VNC",
            None,
            running && vm.vnc,
        ) {
            let ctx = ui.ctx().clone();
            self.open_vnc(&ctx, &vm.name);
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::CAMERA,
            "Instantáneas…",
            None,
            true,
        ) {
            self.open_snapshots(&vm.name);
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::GEAR,
            "Configuración…",
            None,
            !running,
        ) {
            self.open_vm_config_editor(&vm.name);
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::DISC,
            "Cambiar ISO…",
            None,
            !running,
        ) {
            self.open_iso_editor(&vm.name, vm.iso.as_deref());
            ui.close();
        }
        if menu_item(
            ui,
            egui_phosphor::regular::FOLDER,
            "Carpetas compartidas…",
            None,
            true,
        ) {
            self.open_shared_folders(&vm.name);
            ui.close();
        }
        if include_delete {
            ui.separator();
            if danger_menu_item(
                ui,
                egui_phosphor::regular::TRASH,
                "Eliminar VM…",
                Some("Supr"),
                true,
            ) {
                self.confirm_action(ConfirmAction::DeleteVm {
                    lab: lab_id,
                    name: vm.name.clone(),
                });
                ui.close();
            }
        }
    }
}

impl NativeApp {
    /// Sección reutilizable de backup del disco qcow2 de una VM (subida y
    /// descarga solo con la VM detenida). Se muestra en Máquinas y en el
    /// inspector de «Bajo el capó».
    pub(in crate::native) fn vm_disk_backup_ui(
        &mut self,
        ui: &mut egui::Ui,
        vm_name: &str,
        running: bool,
    ) {
        ui.collapsing("Backup del disco qcow2", |ui| {
            let mut upload = self
                .disk_upload_paths
                .get(vm_name)
                .cloned()
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Restaurar desde:");
                ui.add(
                    egui::TextEdit::singleline(&mut upload)
                        .desired_width(300.0)
                        .hint_text("/ruta/disco.qcow2"),
                );
                browse_open_button(
                    ui,
                    &mut upload,
                    "Elegir disco qcow2 para restaurar",
                    "Imágenes qcow2",
                    &["qcow2"],
                );
                let path = upload.trim().to_string();
                if ui
                    .add_enabled(
                        !running && !path.is_empty(),
                        egui::Button::new("Subir y restaurar"),
                    )
                    .on_hover_text(
                        "Detén la VM para reemplazar su disco; se valida la cabecera qcow2",
                    )
                    .clicked()
                {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let name = vm_name.to_string();
                        self.spawn_action("Restaurar disco", move |c| {
                            c.upload_disk_file(&lab_id, &name, Path::new(&path))?;
                            Ok(name)
                        });
                    }
                }
            });
            self.disk_upload_paths.insert(vm_name.to_string(), upload);
            let mut download = self
                .disk_download_paths
                .get(vm_name)
                .cloned()
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Descargar a:");
                ui.add(
                    egui::TextEdit::singleline(&mut download)
                        .desired_width(300.0)
                        .hint_text("/ruta/backup.qcow2"),
                );
                browse_save_button(
                    ui,
                    &mut download,
                    "Guardar backup del disco",
                    &format!("{vm_name}-backup.qcow2"),
                    "Imágenes qcow2",
                    &["qcow2"],
                );
                let path = download.trim().to_string();
                if ui
                    .add_enabled(
                        !running && !path.is_empty(),
                        egui::Button::new("Descargar disco"),
                    )
                    .on_hover_text("Detén la VM para descargar su disco qcow2")
                    .clicked()
                {
                    if let Some(lab_id) = self.current_lab.clone() {
                        let name = vm_name.to_string();
                        self.spawn_action("Descargar disco", move |c| {
                            let bytes = c.download_disk_file(&lab_id, &name, Path::new(&path))?;
                            Ok(format!("{} ({})", path, fmt_bytes(bytes)))
                        });
                    }
                }
            });
            self.disk_download_paths
                .insert(vm_name.to_string(), download);
            ui.label(
                egui::RichText::new(if running {
                    "Detén la VM para descargar o restaurar su disco."
                } else {
                    "La restauración valida qcow2 y reemplaza el disco de forma atómica."
                })
                .color(palette().muted)
                .small(),
            );
        });
    }
}

//! Vista de máquinas virtuales: listado, acciones, ISO y snapshots.
//!
//! Cada VM se dibuja en una tarjeta con su estado, recursos (memoria, vCPU,
//! disco), red (bridge/tap/MAC/NIC), ISO y disco. Desde aquí se arranca,
//! detiene, fuerza la parada, elimina, abre consola serial/VNC, cambia la ISO,
//! gestiona instantáneas, mueve la NIC 0 a otro bridge y hace copias de
//! seguridad del disco qcow2.
//!
//! Las acciones que hablan con el backend se lanzan en segundo plano con
//! `spawn_action`/`spawn_task`; la vista nunca bloquea el dibujo esperando la
//! respuesta HTTP. La presentación usa los helpers de `theme` (tarjetas,
//! insignias de estado, campos de búsqueda y botones jerarquizados).

use crate::native::app::*;
use eframe::egui;
use std::path::Path;

impl NativeApp {
    /// Dibuja la vista «Máquinas virtuales».
    pub(in crate::native) fn view_machines(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        theme::page_header(
            ui,
            "Máquinas virtuales",
            "QEMU/KVM dentro del netns del laboratorio",
            |ui| {
                if theme::secondary_button(ui, "⟳ Refrescar ISOs", true).clicked() {
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
                if theme::primary_button(ui, "+ Nueva VM", true).clicked() {
                    self.open_vm_form();
                }
            },
        );

        // Resumen numérico del parque de VMs.
        let total = lab.vms.len();
        let running = lab.vms.iter().filter(|v| v.state == "running").count();
        let stopped = total.saturating_sub(running);
        let errors = lab.vms.iter().filter(|v| v.state == "error").count();
        ui.horizontal_wrapped(|ui| {
            theme::stat_card(ui, "Máquinas", &total.to_string(), TEXT);
            theme::stat_card(ui, "En marcha", &running.to_string(), OK_COLOR);
            theme::stat_card(ui, "Detenidas", &stopped.to_string(), MUTED);
            theme::stat_card(
                ui,
                "Con error",
                &errors.to_string(),
                if errors > 0 { ERR_COLOR } else { MUTED },
            );
        });
        ui.add_space(6.0);

        // Filtro local por nombre, bridge, ISO o disco.
        let mut search_row = |ui: &mut egui::Ui| {
            theme::search_box(
                ui,
                "vm-filter",
                &mut self.vm_filter,
                "VMs por nombre o red",
                260.0,
            );
        };
        search_row(ui);
        let filter = self.vm_filter.trim().to_lowercase();
        let vms: Vec<_> = lab
            .vms
            .iter()
            .filter(|vm| {
                filter.is_empty()
                    || vm.name.to_lowercase().contains(&filter)
                    || vm.bridge.to_lowercase().contains(&filter)
                    || vm
                        .iso
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&filter)
                    || vm
                        .nics
                        .iter()
                        .any(|n| n.bridge.to_lowercase().contains(&filter))
            })
            .cloned()
            .collect();
        ui.label(
            egui::RichText::new(format!("Mostrando {} de {} VM(s)", vms.len(), total))
                .color(FAINT)
                .size(11.5),
        );
        ui.add_space(4.0);

        if lab.vms.is_empty() {
            if theme::empty_state_action(
                ui,
                "▣",
                "Sin máquinas virtuales todavía",
                "Crea tu primera VM con una ISO o una imagen qcow2 base, o añade un nodo lógico desde la topología.",
                "+ Crear mi primera VM",
            ) {
                self.open_vm_form();
            }
            return;
        }
        if vms.is_empty() {
            theme::empty_state(
                ui,
                "▣",
                "Ninguna VM coincide con el filtro",
                "Prueba con otro nombre, bridge o ISO.",
            );
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("machines-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for vm in &vms {
                    let mut pick_vm = false;
                    theme::selectable_card(ui, self.selected_vm.as_deref() == Some(vm.name.as_str()), |ui| {
                        // Cabecera: nombre (clic para seleccionar), estado y recursos.
                        ui.horizontal_wrapped(|ui| {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&vm.name)
                                        .size(17.0)
                                        .strong()
                                        .color(TEXT),
                                )
                                .sense(egui::Sense::click()),
                            );
                            if name_resp
                                .on_hover_text("Ver detalles de esta VM en el panel derecho")
                                .clicked()
                            {
                                pick_vm = true;
                            }
                            theme::state_badge(ui, &vm.state);
                            theme::badge(
                                ui,
                                &format!("{} MiB", vm.memory_mb),
                                MUTED,
                            );
                            theme::badge(ui, &format!("{} vCPU", vm.cpus), MUTED);
                            theme::badge(ui, &format!("{} GiB", vm.disk_gb), MUTED);
                            if vm.offline {
                                theme::badge(ui, "sin red", WARN_COLOR);
                            }
                            if vm.cloud_init {
                                theme::badge(
                                    ui,
                                    &format!(
                                        "cloud-init{}",
                                        vm.cloud_init_profile
                                            .as_ref()
                                            .map(|p| format!(" · {p}"))
                                            .unwrap_or_default()
                                    ),
                                    INFO_COLOR,
                                );
                            }
                        });
                        ui.add_space(4.0);
                        theme::kv_row(
                            ui,
                            "Red",
                            &format!(
                                "Bridge: {} · Tap: {} · MAC: {}",
                                if vm.bridge.is_empty() { "—" } else { &vm.bridge },
                                vm.tap,
                                vm.mac
                            ),
                        );
                        if !vm.nics.is_empty() {
                            let nics: Vec<String> = vm
                                .nics
                                .iter()
                                .map(|n| format!("NIC {} → {} ({})", n.index, n.bridge, n.tap))
                                .collect();
                            theme::kv_row(ui, "NICs", &nics.join(" · "));
                        }
                        theme::kv_row(
                            ui,
                            "Almacenamiento",
                            &format!(
                                "ISO: {} · Disco: {}",
                                vm.iso
                                    .as_deref()
                                    .map(base_name)
                                    .unwrap_or_else(|| "—".into()),
                                vm.disk
                            ),
                        );
                        if let Some(img) = &vm.disk_image {
                            theme::kv_row(ui, "Imagen base", img);
                        }
                        if let Some(err) = &vm.error {
                            ui.add_space(4.0);
                            theme::error_banner(ui, err);
                        }
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // Botonera principal de la VM.
                        ui.horizontal_wrapped(|ui| {
                            if theme::secondary_button(
                                ui,
                                if self.selected_vm.as_deref() == Some(vm.name.as_str()) {
                                    "● Detalles"
                                } else {
                                    "Detalles"
                                },
                                true,
                            )
                            .on_hover_text("Mostrar detalles en el panel lateral derecho")
                            .clicked()
                            {
                                pick_vm = true;
                            }
                            ui.separator();
                            if vm.state == "running" {
                                if theme::primary_button(ui, "■ Detener", true).clicked() {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        let name = vm.name.clone();
                                        self.spawn_action("Detener VM", move |c| {
                                            c.vm_action(&lab_id, &name, "stop")?;
                                            Ok(name)
                                        });
                                    }
                                }
                                if theme::danger_button(ui, "Forzar parada", true)
                                    .on_hover_text("Apaga la VM a la fuerza (puede perder datos sin sincronizar)")
                                    .clicked()
                                {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        let name = vm.name.clone();
                                        self.spawn_action("Forzar parada", move |c| {
                                            c.stop_vm_force(&lab_id, &name)?;
                                            Ok(name)
                                        });
                                    }
                                }
                                if theme::secondary_button(ui, "Consola serial", true).clicked() {
                                    let ctx = ui.ctx().clone();
                                    self.open_vm_serial_ws(&ctx, &vm.name);
                                }
                                if vm.vnc
                                    && theme::secondary_button(ui, "Pantalla VNC", true).clicked()
                                {
                                    let ctx = ui.ctx().clone();
                                    self.open_vnc(&ctx, &vm.name);
                                }
                            } else if theme::primary_button(ui, "▶ Iniciar", true).clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    let name = vm.name.clone();
                                    self.spawn_action("Iniciar VM", move |c| {
                                        c.vm_action(&lab_id, &name, "start")?;
                                        Ok(name)
                                    });
                                }
                            }
                            ui.separator();
                            if theme::secondary_button(ui, "Instantáneas…", true).clicked() {
                                self.open_snapshots(&vm.name);
                            }
                            if theme::secondary_button(ui, "Cambiar ISO…", true).clicked() {
                                self.open_iso_editor(&vm.name, vm.iso.as_deref());
                            }
                            if theme::danger_button(ui, "Eliminar…", true).clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    self.confirm_action(ConfirmAction::DeleteVm {
                                        lab: lab_id,
                                        name: vm.name.clone(),
                                    });
                                }
                            }
                        });

                        let running = vm.state == "running";
                        self.vm_disk_backup_ui(ui, &vm.name, running);
                        if !lab.bridges.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new("Adjuntar NIC 0 a:").color(MUTED).size(12.5),
                                );
                                let current = self
                                    .vm_attach_bridge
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
                                            ui.selectable_value(
                                                &mut chosen,
                                                bridge.name.clone(),
                                                &bridge.name,
                                            );
                                        }
                                    });
                                self.vm_attach_bridge.insert(vm.name.clone(), chosen.clone());
                                if theme::secondary_button(ui, "Mover NIC", !chosen.is_empty())
                                    .clicked()
                                {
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
                    if pick_vm {
                        self.selected_vm = Some(vm.name.clone());
                        self.show_details_panel = true;
                    }
                    ui.add_space(8.0);
                }
            });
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
        ui.add_space(4.0);
        egui::CollapsingHeader::new(
            egui::RichText::new("Backup del disco qcow2")
                .size(13.0)
                .color(MUTED),
        )
        .id_salt(("disk-backup", vm_name))
        .show(ui, |ui| {
            let mut upload = self
                .disk_upload_paths
                .get(vm_name)
                .cloned()
                .unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Restaurar desde:")
                        .color(MUTED)
                        .size(12.5),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut upload)
                        .desired_width(340.0)
                        .hint_text("/ruta/disco.qcow2"),
                );
                let path = upload.trim().to_string();
                if theme::secondary_button(ui, "Subir y restaurar", !running && !path.is_empty())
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
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Descargar a:").color(MUTED).size(12.5));
                ui.add(
                    egui::TextEdit::singleline(&mut download)
                        .desired_width(340.0)
                        .hint_text("/ruta/backup.qcow2"),
                );
                let path = download.trim().to_string();
                if theme::secondary_button(ui, "Descargar disco", !running && !path.is_empty())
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
                .color(FAINT)
                .small(),
            );
        });
    }
}

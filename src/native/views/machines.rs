//! Vista de máquinas virtuales: listado, acciones, ISO y snapshots.
//!
//! Cada VM se dibuja en una tarjeta (`egui::Frame::group`) con su estado,
//! recursos (memoria, vCPU, disco), red (bridge/tap/MAC/NIC), ISO y disco.
//! Desde aquí se arranca, detiene, fuerza la parada, elimina, abre consola
//! serial/VNC, cambia la ISO, gestiona instantáneas, mueve la NIC 0 a otro
//! bridge y hace copias de seguridad del disco qcow2.
//!
//! Las acciones que hablan con el backend se lanzan en segundo plano con
//! `spawn_action`/`spawn_task`; la vista nunca bloquea el dibujo esperando la
//! respuesta HTTP.

use crate::native::app::*;
use eframe::egui;
use std::path::Path;

impl NativeApp {
    /// Dibuja la vista «Máquinas virtuales».
    ///
    /// Obtiene una copia clonada del laboratorio actual (`lab_state`). Si es
    /// `None` (aún no hay laboratorio seleccionado) sale sin dibujar.
    /// Dentro de cada tarjeta, los botones clonan los datos necesarios
    /// (`lab_id`, nombre de VM…) para poder moverlos al hilo de la tarea
    /// asíncrona sin prestar `self`.
    pub(in crate::native) fn view_machines(&mut self, ui: &mut egui::Ui) {
        // `let ... else`: si `self.lab_state` es `None`, se sale de la función.
        // Se clona para no mantener prestado `self` mientras se llama a
        // métodos que necesitan `&mut self`.
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.heading("Máquinas virtuales");
            ui.separator();
            if ui.button("+ Nueva VM").clicked() {
                self.open_vm_form();
            }
            if ui.button("Refrescar ISOs").clicked() {
                self.spawn_task(|c| Msg::Isos(c.isos()));
            }
            ui.label(
                egui::RichText::new("QEMU/KVM dentro del netns del laboratorio")
                    .color(MUTED)
                    .small(),
            );
        });
        ui.separator();
        if lab.vms.is_empty() {
            ui.label(egui::RichText::new("Sin máquinas virtuales todavía.").color(MUTED));
            return;
        }
        // Lista desplazable con una tarjeta por VM.
        egui::ScrollArea::vertical().show(ui, |ui| {
            for vm in &lab.vms {
                // Un `Frame::group` dibuja un marco visual alrededor del bloque.
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading(&vm.name);
                        // Color según el estado: verde en marcha, rojo en error,
                        // gris para el resto (detenida, etc.).
                        let color = match vm.state.as_str() {
                            "running" => OK_COLOR,
                            "error" => ERR_COLOR,
                            _ => MUTED,
                        };
                        ui.label(
                            egui::RichText::new(format!("• {}", state_label(&vm.state)))
                                .color(color),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} MiB · {} vCPU · {} GiB",
                                vm.memory_mb, vm.cpus, vm.disk_gb
                            ))
                            .color(MUTED),
                        );
                        if vm.offline {
                            ui.label(egui::RichText::new("sin red").color(WARN_COLOR).small());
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
                                .color(MUTED)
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
                    // Si la VM tiene varias NIC, se resumen en una sola línea.
                    if !vm.nics.is_empty() {
                        // `iter().map(...).collect()` transforma una lista de
                        // NIC en una lista de textos formateados.
                        let nics: Vec<String> = vm
                            .nics
                            .iter()
                            .map(|n| format!("NIC {} -> {} ({})", n.index, n.bridge, n.tap))
                            .collect();
                        ui.label(egui::RichText::new(nics.join(" · ")).color(MUTED).small());
                    }
                    ui.label(format!(
                        "ISO: {} · Disco: {}",
                        // `vm.iso` es `Option<String>`: si hay valor se muestra
                        // solo el nombre del archivo; si no, una raya.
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
                                .color(MUTED),
                        );
                    }
                    if let Some(err) = &vm.error {
                        ui.label(egui::RichText::new(err).color(ERR_COLOR));
                    }
                    // Botonera que se reparte en varias líneas si no cabe.
                    // Cada `spawn_action` recibe un closure `move` con copias
                    // propias de los datos, que se ejecuta en un hilo aparte.
                    ui.horizontal_wrapped(|ui| {
                        if vm.state == "running" {
                            if ui.button("Detener").clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    let name = vm.name.clone();
                                    self.spawn_action("Detener VM", move |c| {
                                        // El `?` propaga cualquier error HTTP al
                                        // manejador común de `spawn_action`.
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
                        } else if ui.button("Iniciar").clicked() {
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
                        if ui.button("Cambiar ISO…").clicked() {
                            self.open_iso_editor(&vm.name, vm.iso.as_deref());
                        }
                        if ui.button("Eliminar…").clicked() {
                            if let Some(lab_id) = self.current_lab.clone() {
                                self.confirm_action(ConfirmAction::DeleteVm {
                                    lab: lab_id,
                                    name: vm.name.clone(),
                                });
                            }
                        }
                    });
                    let running = vm.state == "running";
                    // Sección reutilizable de backup del disco qcow2.
                    self.vm_disk_backup_ui(ui, &vm.name, running);
                    if !lab.bridges.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label("Adjuntar NIC 0 a:");
                            // Se recupera la selección previa de este formulario
                            // o, si no hay, el bridge actual de la NIC 0 / de la VM.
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
                            // `chosen` es una variable local mutable que egui va
                            // cambiando cuando el usuario elige en el desplegable.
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
                            // Se guarda la elección para el siguiente repintado.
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
            }
        });
    }
}

impl NativeApp {
    /// Sección reutilizable de backup del disco qcow2 de una VM (subida y
    /// descarga solo con la VM detenida). Se muestra en Máquinas y en el
    /// inspector de «Bajo el capó».
    ///
    /// Parámetros:
    /// - `ui`: contexto de egui donde se dibuja.
    /// - `vm_name`: nombre de la VM; se usa como clave en los mapas de rutas
    ///   del formulario (`disk_upload_paths`/`disk_download_paths`).
    /// - `running`: si la VM está en marcha; con `true` los botones de subir y
    ///   descargar quedan deshabilitados.
    ///
    /// El bloque está plegado por defecto gracias a `ui.collapsing`.
    pub(in crate::native) fn vm_disk_backup_ui(
        &mut self,
        ui: &mut egui::Ui,
        vm_name: &str,
        running: bool,
    ) {
        ui.collapsing("Backup del disco qcow2", |ui| {
            // Se copia la ruta tecleada desde el mapa y se vuelve a guardar al
            // final: egui edita el `String` local y así se conserva entre frames.
            let mut upload = self
                .disk_upload_paths
                .get(vm_name)
                .cloned()
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Restaurar desde:");
                ui.add(
                    egui::TextEdit::singleline(&mut upload)
                        .desired_width(360.0)
                        .hint_text("/ruta/disco.qcow2"),
                );
                let path = upload.trim().to_string();
                // `add_enabled(condición, botón)` deshabilita el botón cuando la
                // condición es falsa (VM en marcha o ruta vacía).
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
            // Mismo patrón para la ruta de descarga del disco.
            let mut download = self
                .disk_download_paths
                .get(vm_name)
                .cloned()
                .unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label("Descargar a:");
                ui.add(
                    egui::TextEdit::singleline(&mut download)
                        .desired_width(360.0)
                        .hint_text("/ruta/backup.qcow2"),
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
            // Texto de ayuda que cambia según el estado de la VM.
            ui.label(
                egui::RichText::new(if running {
                    "Detén la VM para descargar o restaurar su disco."
                } else {
                    "La restauración valida qcow2 y reemplaza el disco de forma atómica."
                })
                .color(MUTED)
                .small(),
            );
        });
    }
}

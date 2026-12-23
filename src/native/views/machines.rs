//! Vista de máquinas virtuales: listado, acciones, ISO y snapshots.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    pub(in crate::native) fn view_machines(&mut self, ui: &mut egui::Ui) {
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
        egui::ScrollArea::vertical().show(ui, |ui| {
            for vm in &lab.vms {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.heading(&vm.name);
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
                    if !vm.nics.is_empty() {
                        let nics: Vec<String> = vm
                            .nics
                            .iter()
                            .map(|n| format!("NIC {} -> {} ({})", n.index, n.bridge, n.tap))
                            .collect();
                        ui.label(egui::RichText::new(nics.join(" · ")).color(MUTED).small());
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
                                .color(MUTED),
                        );
                    }
                    if let Some(err) = &vm.error {
                        ui.label(egui::RichText::new(err).color(ERR_COLOR));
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
                    if !lab.bridges.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label("Adjuntar NIC 0 a:");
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

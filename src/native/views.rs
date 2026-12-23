//! Vistas del frontend nativo: Máquinas, Red, Terminal, Auditoría, Plugins y
//! Ajustes. Cada vista clona el estado necesario antes de dibujar para poder
//! lanzar acciones asíncronas sin mantener préstamos sobre `self`.

use crate::native::app::*;
use crate::protocol::*;
use eframe::egui::{self, Color32};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

impl NativeApp {
    /* ---------------- Máquinas ---------------- */

    pub(super) fn view_machines(&mut self, ui: &mut egui::Ui) {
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

    /* ---------------- Red ---------------- */

    pub(super) fn view_network(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.heading("Red del laboratorio");
            ui.separator();
            if ui.button("+ Bridge").clicked() {
                self.bridge_name.clear();
                self.show_new_bridge = true;
            }
            if ui.button("+ veth").clicked() {
                self.link_name.clear();
                self.link_peer.clear();
                self.show_new_link = true;
            }
            if ui.button("+ VLAN").clicked() {
                self.vlan_parent = lab
                    .interfaces
                    .first()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.vlan_id = 10;
                self.show_new_vlan = true;
            }
            if ui.button("Uplink autorizado…").clicked() {
                self.uplink_form.host_if = lab
                    .logical
                    .uplink
                    .as_ref()
                    .map(|u| u.host_if.clone())
                    .unwrap_or_default();
                self.show_uplink = true;
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(format!("Bridges ({})", lab.bridges.len()));
            if lab.bridges.is_empty() {
                ui.label(egui::RichText::new("Sin bridges en el laboratorio.").color(MUTED));
            }
            for bridge in &lab.bridges {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("■ {}", bridge.name)).strong());
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · puertos: {}",
                            state_label(&bridge.state),
                            if bridge.ports.is_empty() {
                                "—".to_string()
                            } else {
                                bridge.ports.join(", ")
                            }
                        ))
                        .color(MUTED),
                    );
                    if bridge.internal {
                        ui.label(egui::RichText::new("auxiliar").small().color(WARN_COLOR));
                    }
                    if ui.small_button("Eliminar").clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            self.confirm_action(ConfirmAction::DeleteBridge {
                                lab: lab_id,
                                name: bridge.name.clone(),
                            });
                        }
                    }
                });
            }
            ui.separator();
            ui.strong(format!("Interfaces ({})", lab.interfaces.len()));
            egui::Grid::new("ifaces-grid")
                .striped(true)
                .num_columns(7)
                .show(ui, |ui| {
                    ui.strong("Interfaz");
                    ui.strong("Tipo");
                    ui.strong("Estado");
                    ui.strong("Direcciones");
                    ui.strong("MAC");
                    ui.strong("Master L2");
                    ui.strong("Acciones");
                    ui.end_row();
                    for iface in &lab.interfaces {
                        ui.label(&iface.name);
                        ui.label(&iface.kind);
                        ui.label(state_label(&iface.state));
                        ui.label(if iface.addresses.is_empty() {
                            "—".to_string()
                        } else {
                            iface.addresses.join(", ")
                        });
                        ui.label(egui::RichText::new(&iface.mac).small());
                        let current = self
                            .master_edit
                            .get(&iface.name)
                            .cloned()
                            .unwrap_or_else(|| iface.master.clone().unwrap_or_default());
                        let mut chosen = current;
                        egui::ComboBox::from_id_salt(("master", &iface.name))
                            .selected_text(if chosen.is_empty() { "—" } else { &chosen })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut chosen, String::new(), "—");
                                for bridge in &lab.bridges {
                                    ui.selectable_value(
                                        &mut chosen,
                                        bridge.name.clone(),
                                        &bridge.name,
                                    );
                                }
                            });
                        self.master_edit.insert(iface.name.clone(), chosen.clone());
                        ui.horizontal(|ui| {
                            if ui.small_button("Aplicar master").clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    let iface_name = iface.name.clone();
                                    let master = if chosen.is_empty() {
                                        None
                                    } else {
                                        Some(chosen.clone())
                                    };
                                    self.spawn_action("Cambiar master", move |c| {
                                        c.set_master(&lab_id, &iface_name, master.as_deref())?;
                                        Ok(format!("{} -> {}", iface_name, chosen))
                                    });
                                }
                            }
                            if matches!(iface.kind.as_str(), "veth" | "vlan")
                                && ui.small_button("Eliminar").clicked()
                            {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    self.confirm_action(ConfirmAction::DeleteLink {
                                        lab: lab_id,
                                        name: iface.name.clone(),
                                    });
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            ui.separator();
            ui.strong("Estadísticas de tráfico");
            for iface in &lab.interfaces {
                if iface.rx_bytes > 0 || iface.tx_bytes > 0 {
                    ui.label(format!(
                        "{}: RX {} · TX {}",
                        iface.name,
                        fmt_bytes(iface.rx_bytes),
                        fmt_bytes(iface.tx_bytes)
                    ));
                }
            }
            if let Some(uplink) = &lab.logical.uplink {
                ui.separator();
                ui.strong("Uplink autorizado");
                ui.label(format!(
                    "host_if {} · IP host {} · IP lab {} · subred {} · NAT {}",
                    uplink.host_if,
                    uplink.host_ip,
                    uplink.lab_ip,
                    uplink.subnet,
                    if uplink.nat { "sí" } else { "no" }
                ));
            }
        });
    }

    /* ---------------- Terminal ---------------- */

    pub(super) fn view_terminal(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        ui.heading("Terminales");
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Shell del laboratorio").clicked() {
                self.open_lab_shell(&ctx);
            }
            ui.separator();
            ui.checkbox(
                &mut self.host_confirm,
                "Confirmo abrir shell del HOST (fuera del aislamiento)",
            );
            if ui
                .add_enabled(self.host_confirm, egui::Button::new("Shell del host"))
                .clicked()
            {
                self.open_host_shell(&ctx);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let routers: Vec<String> = lab
                .logical
                .nodes
                .iter()
                .filter(|n| n.backend == NodeBackend::Netns)
                .map(|n| n.ref_name.clone())
                .collect();
            if !routers.is_empty() {
                ui.label("Routers netns:");
                for router in routers {
                    if ui.button(format!("Shell {router}")).clicked() {
                        self.open_router_shell(&ctx, &router);
                    }
                }
            }
            let running: Vec<String> = lab
                .vms
                .iter()
                .filter(|v| v.state == "running")
                .map(|v| v.name.clone())
                .collect();
            if !running.is_empty() {
                ui.separator();
                ui.label("Serial de VMs:");
                for vm in running {
                    if ui.button(format!("Serial {vm}")).clicked() {
                        self.open_vm_serial_ws(&ctx, &vm);
                    }
                }
            }
        });
        ui.separator();

        let Some(term_info) = self.terminal.as_ref().map(|t| {
            (
                t.title.clone(),
                t.alive.load(std::sync::atomic::Ordering::Relaxed),
                t.output.lock().map(|s| s.clone()).unwrap_or_default(),
            )
        }) else {
            ui.label(
                egui::RichText::new(
                    "Abre un shell o una consola serial. El texto se muestra sin secuencias ANSI \
                     y la entrada se envía por línea (Enter). Para pantalla VNC usa la UI web.",
                )
                .color(MUTED),
            );
            return;
        };
        let (title, alive, output) = term_info;
        ui.horizontal(|ui| {
            ui.strong(&title);
            ui.label(
                egui::RichText::new(if alive {
                    "• conectada"
                } else {
                    "○ cerrada"
                })
                .color(if alive { OK_COLOR } else { MUTED }),
            );
            if ui.small_button("Limpiar").clicked() {
                if let Some(term) = &self.terminal {
                    if let Ok(mut guard) = term.output.lock() {
                        guard.clear();
                    }
                }
            }
            if ui.small_button("Cerrar").clicked() {
                self.close_terminal();
            }
        });
        let footer_height = 66.0;
        let term_height = (ui.available_height() - footer_height).max(160.0);
        egui::Frame::group(ui.style())
            .fill(Color32::from_rgb(4, 8, 16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("terminal-output")
                    .max_height(term_height)
                    .min_scrolled_height(term_height)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(output).monospace())
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.term_input)
                    .desired_width((ui.available_width() - 260.0).max(150.0))
                    .hint_text("Escribe y pulsa Enter…"),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.submit_terminal_input();
                response.request_focus();
            }
            if ui.button("Enviar").clicked() {
                self.submit_terminal_input();
            }
            if ui.button("Ctrl+C").clicked() {
                self.send_terminal("\x03");
            }
            if ui.button("Tab").clicked() {
                self.send_terminal("\t");
            }
        });
        if !alive {
            ui.label(
                egui::RichText::new("La sesión WebSocket está cerrada.")
                    .color(MUTED)
                    .small(),
            );
        }
    }

    /* ---------------- Auditoría ---------------- */

    pub(super) fn view_audit(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.heading("Auditoría del laboratorio");
            ui.label(
                egui::RichText::new(format!("{} eventos", lab.events.len()))
                    .color(MUTED)
                    .small(),
            );
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("audit-grid")
                .striped(true)
                .num_columns(4)
                .show(ui, |ui| {
                    ui.strong("Hora");
                    ui.strong("Acción");
                    ui.strong("Resultado");
                    ui.strong("Detalle");
                    ui.end_row();
                    for ev in lab.events.iter().rev() {
                        ui.label(fmt_time(ev.ts));
                        ui.label(&ev.action);
                        ui.label(
                            egui::RichText::new(if ev.ok { "OK" } else { "ERROR" })
                                .color(if ev.ok { OK_COLOR } else { ERR_COLOR }),
                        );
                        ui.label(&ev.detail);
                        ui.end_row();
                    }
                });
        });
    }

    /* ---------------- Plugins ---------------- */

    pub(super) fn view_plugins(&mut self, ui: &mut egui::Ui) {
        let lab = self.lab_state.clone();
        let plugins = self.plugins.clone();
        let jobs = self.jobs.clone();
        ui.horizontal(|ui| {
            ui.heading("Plugins de integración");
            ui.separator();
            if ui.button("Refrescar plugins").clicked() {
                self.refresh_plugins();
            }
            if ui.button("Refrescar ejecuciones").clicked() {
                self.refresh_jobs();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(res) = &plugins {
                ui.label(
                    egui::RichText::new(format!("Directorios: {}", res.dirs.join(" · ")))
                        .color(MUTED)
                        .small(),
                );
                if res.plugins.is_empty() {
                    ui.label(egui::RichText::new("No se encontraron plugins.").color(MUTED));
                }
                for plugin in &res.plugins {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.heading(&plugin.name);
                            ui.label(egui::RichText::new(&plugin.id).color(MUTED));
                            if !plugin.version.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("v{}", plugin.version))
                                        .color(MUTED)
                                        .small(),
                                );
                            }
                            if plugin.available {
                                ui.label(egui::RichText::new("• disponible").color(OK_COLOR));
                            } else {
                                ui.label(egui::RichText::new("• no disponible").color(ERR_COLOR));
                            }
                        });
                        if !plugin.description.is_empty() {
                            ui.label(&plugin.description);
                        }
                        for problem in &plugin.problems {
                            ui.label(egui::RichText::new(problem).color(ERR_COLOR).small());
                        }
                        if !plugin.requirements.is_empty() {
                            let reqs: Vec<String> = plugin
                                .requirements
                                .iter()
                                .map(|r| format!("{} {}", r.name, if r.found { "✔" } else { "✖" }))
                                .collect();
                            ui.label(
                                egui::RichText::new(format!("Requisitos: {}", reqs.join(" · ")))
                                    .small()
                                    .color(MUTED),
                            );
                        }
                        let mut target = self
                            .plugin_targets
                            .get(&plugin.id)
                            .cloned()
                            .unwrap_or_else(|| ("lab".to_string(), String::new()));
                        if !plugin.targets.contains(&target.0) {
                            target = (
                                plugin
                                    .targets
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "lab".into()),
                                String::new(),
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.label("Objetivo:");
                            egui::ComboBox::from_id_salt(("plugin-target-kind", &plugin.id))
                                .selected_text(&target.0)
                                .show_ui(ui, |ui| {
                                    for kind in &plugin.targets {
                                        ui.selectable_value(&mut target.0, kind.clone(), kind);
                                        if target.0 != "lab" && target.1.is_empty() {
                                            target.1.clear();
                                        }
                                    }
                                });
                            if target.0 != "lab" {
                                if let Some(state) = &lab {
                                    let options: Vec<String> = match target.0.as_str() {
                                        "interface" => state
                                            .interfaces
                                            .iter()
                                            .map(|i| i.name.clone())
                                            .collect(),
                                        "bridge" => {
                                            state.bridges.iter().map(|b| b.name.clone()).collect()
                                        }
                                        "vm" => state.vms.iter().map(|v| v.name.clone()).collect(),
                                        _ => Vec::new(),
                                    };
                                    egui::ComboBox::from_id_salt((
                                        "plugin-target-name",
                                        &plugin.id,
                                    ))
                                    .selected_text(if target.1.is_empty() {
                                        "elegir…"
                                    } else {
                                        &target.1
                                    })
                                    .show_ui(ui, |ui| {
                                        for opt in &options {
                                            ui.selectable_value(&mut target.1, opt.clone(), opt);
                                        }
                                    });
                                }
                            }
                        });
                        self.plugin_targets
                            .insert(plugin.id.clone(), target.clone());
                        ui.horizontal_wrapped(|ui| {
                            for action in &plugin.actions {
                                let enabled = plugin.available && lab.is_some();
                                let button = ui
                                    .add_enabled(enabled, egui::Button::new(&action.label))
                                    .on_hover_text(format!(
                                        "{} · timeout {} s",
                                        action.description,
                                        if action.timeout_secs == 0 {
                                            "sin límite".to_string()
                                        } else {
                                            format!("{}", action.timeout_secs)
                                        }
                                    ));
                                if button.clicked() {
                                    if let Some(lab_id) = self.current_lab.clone() {
                                        let plugin_id = plugin.id.clone();
                                        let action_id = action.id.clone();
                                        let kind = target.0.clone();
                                        let name = target.1.clone();
                                        self.spawn_action("Plugin lanzado", move |c| {
                                            let job = c.run_plugin(
                                                &plugin_id, &action_id, &lab_id, &kind, &name,
                                            )?;
                                            let state = job
                                                .get("state")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("running");
                                            Ok(format!("{plugin_id} · {action_id} · {state}"))
                                        });
                                    }
                                }
                            }
                        });
                    });
                }
            } else {
                ui.label("Cargando plugins…");
            }

            ui.separator();
            ui.heading(format!("Ejecuciones ({})", jobs.len()));
            if jobs.is_empty() {
                ui.label(
                    egui::RichText::new("Sin ejecuciones para este laboratorio.").color(MUTED),
                );
            }
            for job in &jobs {
                let header = format!(
                    "{} · {} · {} · {}",
                    job.plugin_id,
                    job.action,
                    job.target_kind,
                    state_label(&job.state)
                );
                egui::CollapsingHeader::new(header)
                    .id_salt(("job", &job.id))
                    .default_open(job.state == "running")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("ID: {}", job.id));
                            ui.label(format!("Objetivo: {} {}", job.target_kind, job.target_name));
                            if let Some(code) = job.exit_code {
                                ui.label(format!("código: {code}"));
                            }
                            if let Some(ms) = job.duration_ms {
                                ui.label(format!("{ms} ms"));
                            }
                            if job.state == "running" && ui.small_button("Cancelar").clicked() {
                                let job_id = job.id.clone();
                                self.spawn_action("Cancelar ejecución", move |c| {
                                    let j = c.cancel_plugin_job(&job_id)?;
                                    Ok(j.get("state")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("cancelada")
                                        .to_string())
                                });
                            }
                        });
                        if let Some(err) = &job.error {
                            ui.label(egui::RichText::new(err).color(ERR_COLOR));
                        }
                        if job.truncated {
                            ui.label(
                                egui::RichText::new("salida truncada a 64 KiB")
                                    .color(WARN_COLOR)
                                    .small(),
                            );
                        }
                        if !job.stdout.is_empty() {
                            ui.strong("stdout");
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(4, 8, 16))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(("stdout", &job.id))
                                        .max_height(180.0)
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&job.stdout).monospace(),
                                                )
                                                .wrap(),
                                            );
                                        });
                                });
                        }
                        if !job.stderr.is_empty() {
                            ui.strong("stderr");
                            egui::Frame::group(ui.style())
                                .fill(Color32::from_rgb(4, 8, 16))
                                .show(ui, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(("stderr", &job.id))
                                        .max_height(140.0)
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&job.stderr).monospace(),
                                                )
                                                .wrap(),
                                            );
                                        });
                                });
                        }
                    });
            }
        });
    }

    /* ---------------- Ajustes ---------------- */

    pub(super) fn view_settings(&mut self, ui: &mut egui::Ui) {
        let lab = self.lab_state.clone();
        let current_lab = self.current_lab.clone();
        let preflight = self.preflight.clone();
        let isos = self.isos.clone();
        let topo_snaps = self.topo_snaps.clone();
        let default_export = current_lab
            .as_ref()
            .map(|id| {
                self.home
                    .join(format!("netlab-{id}.json"))
                    .to_string_lossy()
                    .to_string()
            })
            .unwrap_or_default();
        if self.export_path.is_empty() {
            self.export_path = default_export;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Preflight del entorno");
            if ui.button("Ejecutar comprobaciones").clicked() {
                self.refresh_preflight();
            }
            if let Some(res) = &preflight {
                ui.label(
                    egui::RichText::new(if res.all_required_ok {
                        "Todos los requisitos obligatorios están OK"
                    } else {
                        "Faltan requisitos obligatorios"
                    })
                    .color(if res.all_required_ok { OK_COLOR } else { ERR_COLOR }),
                );
                egui::Grid::new("preflight-grid").striped(true).num_columns(4).show(ui, |ui| {
                    ui.strong("Estado");
                    ui.strong("Comprobación");
                    ui.strong("Obligatoria");
                    ui.strong("Detalle");
                    ui.end_row();
                    for check in &res.checks {
                        ui.label(
                            egui::RichText::new(if check.ok { "OK" } else { "FALLO" })
                                .color(if check.ok { OK_COLOR } else if check.required { ERR_COLOR } else { WARN_COLOR }),
                        );
                        ui.label(&check.name);
                        ui.label(if check.required { "sí" } else { "no" });
                        ui.label(egui::RichText::new(&check.detail).small());
                        ui.end_row();
                    }
                });
            }
            ui.separator();
            ui.heading("Directorio de ISOs");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.iso_dir_edit)
                        .desired_width(360.0)
                        .hint_text("/home/netlab/isos"),
                );
                if ui.button("Guardar").clicked() {
                    let dir = self.iso_dir_edit.trim().to_string();
                    let value = if dir.is_empty() { None } else { Some(dir.clone()) };
                    self.spawn_action("Guardar directorio de ISOs", move |c| {
                        c.set_iso_dir(value.clone())?;
                        c.isos()?;
                        Ok(dir)
                    });
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
                if ui.button("Actualizar listado").clicked() {
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
            });
            if let Some(list) = &isos {
                if let Some(err) = &list.error {
                    ui.label(egui::RichText::new(err).color(ERR_COLOR));
                }
                ui.label(format!(
                    "Directorio: {} · {} ISO(s) · {} imagen(es) qcow2",
                    list.iso_dir.as_deref().unwrap_or("—"),
                    list.isos.len(),
                    list.images.len()
                ));
                for iso in &list.isos {
                    ui.label(format!("{} · {} · {}", iso.name, fmt_bytes(iso.size), iso.path));
                }
                for img in &list.images {
                    ui.label(format!("[qcow2] {} · {} · {}", img.name, fmt_bytes(img.size), img.path));
                }
                ui.label(
                    egui::RichText::new(
                        "La subida de ISOs y discos se hace desde la UI web o copiando archivos al directorio.",
                    )
                    .color(MUTED)
                    .small(),
                );
            }
            ui.separator();
            ui.heading("Exportar / importar laboratorio");
            ui.horizontal(|ui| {
                ui.label("Exportar a:");
                ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(420.0));
                let can_export = current_lab.is_some() && !self.export_path.trim().is_empty();
                if ui.add_enabled(can_export, egui::Button::new("Exportar")).clicked() {
                    if let Some(lab_id) = current_lab.clone() {
                        let path = PathBuf::from(self.export_path.trim());
                        self.spawn_task(move |c| {
                            let result = (|| -> Result<String, String> {
                                let value = c.export_lab(&lab_id)?;
                                let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
                                fs::write(&path, text).map_err(|e| format!("escribiendo {}: {e}", path.display()))?;
                                Ok(path.display().to_string())
                            })();
                            Msg::Export(result)
                        });
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Importar archivo:");
                ui.add(egui::TextEdit::singleline(&mut self.import_path).desired_width(300.0).hint_text("/ruta/lab.json"));
                ui.label("Nombre:");
                ui.add(egui::TextEdit::singleline(&mut self.import_name).desired_width(160.0));
                if ui.button("Importar").clicked() {
                    let path = self.import_path.trim().to_string();
                    let name = self.import_name.trim().to_string();
                    if path.is_empty() {
                        self.toast("Indica la ruta del archivo a importar", true);
                    } else {
                        self.spawn_task(move |c| {
                            let result = (|| -> Result<String, String> {
                                let text = fs::read_to_string(&path)
                                    .map_err(|e| format!("leyendo {path}: {e}"))?;
                                let config: Value = serde_json::from_str(&text)
                                    .map_err(|e| format!("JSON inválido: {e}"))?;
                                let config = config.get("config").cloned().unwrap_or(config);
                                let res = c.import_lab(&name, config)?;
                                let id = res
                                    .get("lab")
                                    .and_then(|l| l.get("id"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("(sin id)");
                                Ok(format!("Laboratorio importado: {id}"))
                            })();
                            Msg::Import(result)
                        });
                    }
                }
            });
            ui.separator();
            ui.heading("Instantáneas de topología");
            ui.horizontal(|ui| {
                if ui.button("Actualizar").clicked() {
                    self.refresh_topo_snaps();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.topo_snap_name)
                        .desired_width(220.0)
                        .hint_text("nombre de la instantánea"),
                );
                if ui.button("Guardar instantánea").clicked() {
                    let name = self.topo_snap_name.trim().to_string();
                    if let Some(lab_id) = current_lab.clone() {
                        if name.is_empty() {
                            self.toast("Indica un nombre para la instantánea", true);
                        } else {
                            self.topo_snap_name.clear();
                            self.spawn_action("Guardar instantánea de topología", move |c| {
                                c.save_topology_snapshot(&lab_id, &name)?;
                                Ok(name)
                            });
                        }
                    }
                }
            });
            if topo_snaps.is_empty() {
                ui.label(egui::RichText::new("Sin instantáneas guardadas para este laboratorio.").color(MUTED));
            }
            for snap in &topo_snaps {
                ui.horizontal(|ui| {
                    ui.strong(&snap.name);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} bridge(s) · {} VM(s)",
                            fmt_gps_time(snap.saved_at),
                            snap.bridges,
                            snap.vms
                        ))
                        .color(MUTED),
                    );
                    if ui.button("Restaurar en lab nuevo").clicked() {
                        if let Some(lab_id) = current_lab.clone() {
                            let name = snap.name.clone();
                            self.spawn_action("Restaurar topología", move |c| {
                                c.restore_topology_snapshot(&lab_id, &name)?;
                                Ok(name)
                            });
                        }
                    }
                });
            }
            ui.separator();
            ui.heading("Zona peligrosa");
            if let Some(lab_id) = current_lab.clone() {
                let name = lab
                    .as_ref()
                    .map(|l| l.lab_id.clone())
                    .unwrap_or_else(|| lab_id.clone());
                if ui.button("Eliminar laboratorio…").clicked() {
                    self.confirm_action(ConfirmAction::DeleteLab { id: lab_id });
                }
                ui.label(egui::RichText::new(format!("Laboratorio actual: {name}")).color(MUTED).small());
            }
        });
    }
}

//! Vista «Resumen»: panel de alto nivel del laboratorio activo.
//!
//! Reúne en una sola pestaña el estado general del proyecto (VMs, en marcha,
//! bridges e interfaces), la lista seleccionable de máquinas virtuales, la red,
//! accesos rápidos a las vistas principales y la actividad reciente. Al pulsar
//! una VM se selecciona para mostrarla en el panel lateral derecho.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Resumen» del laboratorio activo.
    pub(in crate::native) fn view_overview(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        let lab_name = self
            .current_lab
            .as_ref()
            .and_then(|id| self.labs.iter().find(|l| &l.id == id))
            .map(|l| l.name.clone())
            .unwrap_or_else(|| lab.lab_id.clone());
        theme::page_header(
            ui,
            "Resumen del proyecto",
            &format!("{lab_name} · {}", lab.lab_id),
            |ui| {
                if theme::secondary_button(ui, "+ Nuevo nodo", true).clicked() {
                    self.open_node_form();
                }
                if theme::primary_button(ui, "+ Nueva VM", true).clicked() {
                    self.open_vm_form();
                }
            },
        );

        egui::ScrollArea::vertical()
            .id_salt("overview-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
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
                    theme::stat_card(ui, "Bridges", &lab.bridges.len().to_string(), INFO_COLOR);
                    theme::stat_card(
                        ui,
                        "Interfaces",
                        &lab.interfaces.len().to_string(),
                        NODE_ROUTER,
                    );
                });
                ui.add_space(10.0);

                // --- Máquinas virtuales ---
                ui.horizontal(|ui| {
                    theme::section_title(ui, "Máquinas virtuales");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::secondary_button(ui, "Ver todas →", true).clicked() {
                            self.open_tab(View::Machines);
                        }
                    });
                });
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "Haz clic en una máquina para ver y gestionar sus detalles en el panel derecho.",
                    )
                    .color(FAINT)
                    .size(11.5),
                );
                ui.add_space(4.0);
                if lab.vms.is_empty() {
                    if theme::empty_state_action(
                        ui,
                        "▣",
                        "Sin máquinas virtuales todavía",
                        "Crea tu primera VM con una ISO o una imagen qcow2 base.",
                        "+ Crear mi primera VM",
                    ) {
                        self.open_vm_form();
                    }
                } else {
                    let mut select_vm: Option<String> = None;
                    let vms: Vec<_> = lab.vms.to_vec();
                    for vm in &vms {
                        let selected = self.selected_vm.as_deref() == Some(vm.name.as_str());
                        theme::selectable_card(ui, selected, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(&vm.name)
                                        .size(15.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                theme::state_badge(ui, &vm.state);
                                theme::badge(ui, &format!("{} MiB", vm.memory_mb), MUTED);
                                theme::badge(ui, &format!("{} vCPU", vm.cpus), MUTED);
                                theme::badge(ui, &format!("{} GiB", vm.disk_gb), MUTED);
                                if !vm.bridge.is_empty() {
                                    theme::badge(ui, &vm.bridge, INFO_COLOR);
                                }
                                if vm.offline {
                                    theme::badge(ui, "sin red", WARN_COLOR);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::secondary_button(
                                            ui,
                                            if selected { "Seleccionada" } else { "Detalles" },
                                            true,
                                        )
                                        .clicked()
                                        {
                                            select_vm = Some(vm.name.clone());
                                        }
                                    },
                                );
                            });
                        });
                        ui.add_space(6.0);
                    }
                    if let Some(name) = select_vm {
                        self.selected_vm = Some(name);
                        self.show_details_panel = true;
                    }
                }
                ui.add_space(10.0);

                // --- Red y accesos rápidos ---
                ui.columns(2, |cols| {
                    cols[0].allocate_ui_with_layout(
                        egui::vec2(cols[0].available_width(), 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            theme::card(ui, |ui| {
                                ui.horizontal(|ui| {
                                    theme::section_title(ui, "Red");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if theme::secondary_button(ui, "Abrir red →", true)
                                                .clicked()
                                            {
                                                self.open_tab(View::Network);
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                if lab.bridges.is_empty() {
                                    ui.label(
                                        egui::RichText::new("Sin bridges configurados.")
                                            .color(MUTED)
                                            .size(12.5),
                                    );
                                } else {
                                    for bridge in &lab.bridges {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("◇").color(INFO_COLOR),
                                            );
                                            ui.label(
                                                egui::RichText::new(&bridge.name)
                                                    .strong()
                                                    .color(TEXT),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} puerto(s)",
                                                    bridge.ports.len()
                                                ))
                                                .color(FAINT)
                                                .size(11.5),
                                            );
                                        });
                                    }
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} enlace(s) lógicos · {} nodo(s)",
                                        lab.logical.cables.len(),
                                        lab.logical.nodes.len()
                                    ))
                                    .color(MUTED)
                                    .size(12.0),
                                );
                            });
                        },
                    );
                    cols[1].allocate_ui_with_layout(
                        egui::vec2(cols[1].available_width(), 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            theme::card(ui, |ui| {
                                theme::section_title(ui, "Accesos rápidos");
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if theme::secondary_button(ui, "◈ Topología", true).clicked()
                                    {
                                        self.open_tab(View::Topology);
                                    }
                                    if theme::secondary_button(ui, "⇄ Red", true).clicked() {
                                        self.open_tab(View::Network);
                                    }
                                    if theme::secondary_button(ui, "▸ Terminal", true).clicked() {
                                        self.open_tab(View::Terminal);
                                    }
                                    if theme::secondary_button(ui, "▥ Recursos", true).clicked() {
                                        self.open_tab(View::Resources);
                                    }
                                    if theme::secondary_button(ui, "⚙ Ajustes", true).clicked() {
                                        self.open_settings(SettingsCategory::Appearance);
                                    }
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(
                                        "Alterna entre vista de alto nivel y detallada en el menú «Ver».",
                                    )
                                    .color(FAINT)
                                    .size(11.5),
                                );
                            });
                        },
                    );
                });
                ui.add_space(10.0);

                // --- Actividad reciente ---
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Actividad reciente");
                    ui.add_space(4.0);
                    if lab.events.is_empty() {
                        ui.label(
                            egui::RichText::new("Sin eventos de auditoría todavía.")
                                .color(MUTED)
                                .size(12.5),
                        );
                    } else {
                        for event in lab.events.iter().rev().take(6) {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(fmt_time(event.ts))
                                        .monospace()
                                        .size(11.0)
                                        .color(FAINT),
                                );
                                theme::badge(
                                    ui,
                                    &event.action,
                                    if event.ok { OK_COLOR } else { ERR_COLOR },
                                );
                                ui.label(
                                    egui::RichText::new(&event.detail)
                                        .color(MUTED)
                                        .size(12.0),
                                );
                            });
                        }
                    }
                });
                ui.add_space(12.0);
            });
    }
}

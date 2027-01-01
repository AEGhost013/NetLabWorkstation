//! Vista de plugins de integración y ejecuciones.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    pub(in crate::native) fn view_plugins(&mut self, ui: &mut egui::Ui) {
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
                        .color(palette().muted)
                        .small(),
                );
                if res.plugins.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "No se encontraron plugins en los directorios configurados.",
                        )
                        .color(palette().muted),
                    );
                }
                for plugin in &res.plugins {
                    ui.push_id(("plugin", &plugin.id), |ui| {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.heading(&plugin.name);
                                ui.label(egui::RichText::new(&plugin.id).color(palette().muted));
                                if !plugin.version.is_empty() {
                                    ui.label(
                                        egui::RichText::new(format!("v{}", plugin.version))
                                            .color(palette().muted)
                                            .small(),
                                    );
                                }
                                if plugin.available {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} disponible",
                                            egui_phosphor::regular::CHECK_CIRCLE
                                        ))
                                        .color(palette().accent),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} no disponible",
                                            egui_phosphor::regular::X_CIRCLE
                                        ))
                                        .color(palette().err),
                                    );
                                }
                            });
                            if !plugin.description.is_empty() {
                                ui.label(&plugin.description);
                            }
                            for problem in &plugin.problems {
                                ui.label(egui::RichText::new(problem).color(palette().err).small());
                            }
                            if !plugin.requirements.is_empty() {
                                let reqs: Vec<String> = plugin
                                    .requirements
                                    .iter()
                                    .map(|requirement| {
                                        format!(
                                            "{}: {}",
                                            requirement.name,
                                            if requirement.found { "OK" } else { "Falta" }
                                        )
                                    })
                                    .collect();
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Requisitos: {}",
                                        reqs.join(" · ")
                                    ))
                                    .small()
                                    .color(palette().muted),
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
                                            "bridge" => state
                                                .bridges
                                                .iter()
                                                .map(|b| b.name.clone())
                                                .collect(),
                                            "vm" => {
                                                state.vms.iter().map(|v| v.name.clone()).collect()
                                            }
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
                                        .show_ui(
                                            ui,
                                            |ui| {
                                                for opt in &options {
                                                    ui.selectable_value(
                                                        &mut target.1,
                                                        opt.clone(),
                                                        opt,
                                                    );
                                                }
                                            },
                                        );
                                    }
                                }
                            });
                            self.plugin_targets
                                .insert(plugin.id.clone(), target.clone());
                            ui.horizontal_wrapped(|ui| {
                                for action in &plugin.actions {
                                    let enabled = plugin.available && lab.is_some();
                                    let button =
                                        ui.add_enabled(enabled, egui::Button::new(&action.label));
                                    let button = if enabled {
                                        button.on_hover_text(format!(
                                            "{} · timeout {} s",
                                            action.description,
                                            if action.timeout_secs == 0 {
                                                "sin límite".to_string()
                                            } else {
                                                format!("{}", action.timeout_secs)
                                            }
                                        ))
                                    } else {
                                        button.on_disabled_hover_text(if !plugin.available {
                                            "El plugin no está disponible: revisa sus requisitos"
                                        } else {
                                            "Abre un laboratorio para ejecutar acciones de plugins"
                                        })
                                    };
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
                    });
                }
            } else {
                ui.label(egui::RichText::new("Cargando plugins…").color(palette().muted));
            }

            ui.separator();
            ui.heading(format!("Ejecuciones ({})", jobs.len()));
            if jobs.is_empty() {
                ui.label(
                    egui::RichText::new("Sin ejecuciones para este laboratorio.")
                        .color(palette().muted),
                );
            }
            for job in &jobs {
                ui.push_id(("plugin-job", &job.id), |ui| {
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
                                ui.label(format!(
                                    "Objetivo: {} {}",
                                    job.target_kind, job.target_name
                                ));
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
                                ui.label(egui::RichText::new(err).color(palette().err));
                            }
                            if job.truncated {
                                ui.label(
                                    egui::RichText::new("salida truncada a 64 KiB")
                                        .color(palette().warn)
                                        .small(),
                                );
                            }
                            if !job.stdout.is_empty() {
                                ui.strong("stdout");
                                egui::Frame::group(ui.style())
                                    .fill(palette().console_bg)
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("stdout", &job.id))
                                            .max_height(180.0)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&job.stdout)
                                                            .monospace(),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    });
                            }
                            if !job.stderr.is_empty() {
                                ui.strong("stderr");
                                egui::Frame::group(ui.style())
                                    .fill(palette().console_bg)
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("stderr", &job.id))
                                            .max_height(140.0)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&job.stderr)
                                                            .monospace(),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                    });
                            }
                        });
                });
            }
        });
    }
}

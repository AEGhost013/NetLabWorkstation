//! Vista de plugins de integración y ejecuciones.
//!
//! Muestra el catálogo de plugins descubiertos (`plugins`), con su estado de
//! disponibilidad, requisitos y acciones, y el historial de ejecuciones
//! (`jobs`) del laboratorio activo con su salida estándar/error.
//!
//! Cada plugin declara sobre qué tipos de objetivo (`targets`: `lab`,
//! `interface`, `bridge`, `vm`) puede ejecutarse; la vista permite elegir el
//! objetivo concreto y lanzar cualquiera de sus acciones en segundo plano.
//! Los resultados de las ejecuciones se pueden consultar, filtrar y cancelar.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Plugins de integración».
    pub(in crate::native) fn view_plugins(&mut self, ui: &mut egui::Ui) {
        let lab = self.lab_state.clone();
        let plugins = self.plugins.clone();
        let jobs = self.jobs.clone();
        theme::page_header(
            ui,
            "Plugins de integración",
            "Automatizaciones locales que reciben el contexto del laboratorio por stdin",
            |ui| {
                if theme::secondary_button(ui, "⟳ Refrescar ejecuciones", true).clicked() {
                    self.refresh_jobs();
                }
                if theme::secondary_button(ui, "⟳ Refrescar plugins", true).clicked() {
                    self.refresh_plugins();
                }
            },
        );
        egui::ScrollArea::vertical()
            .id_salt("plugins-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    theme::search_box(
                        ui,
                        "plugin-filter",
                        &mut self.plugin_filter,
                        "plugins por nombre, id o descripción",
                        300.0,
                    );
                    if !self.plugin_filter.trim().is_empty() && ui.small_button("✕").clicked() {
                        self.plugin_filter.clear();
                    }
                });
                ui.add_space(4.0);
                let pfilter = self.plugin_filter.trim().to_lowercase();
                if let Some(res) = &plugins {
                    ui.label(
                        egui::RichText::new(format!(
                            "Directorios: {}",
                            if res.dirs.is_empty() {
                                "—".to_string()
                            } else {
                                res.dirs.join(" · ")
                            }
                        ))
                        .color(FAINT)
                        .size(11.5),
                    );
                    ui.add_space(4.0);
                    if res.plugins.is_empty() {
                        theme::empty_state(
                            ui,
                            "❖",
                            "No se encontraron plugins",
                            "Coloca un manifiesto plugin.json en <home>/plugins/<id>/ o configura NETLAB_PLUGINS_DIR.",
                        );
                    }
                    let visible: Vec<_> = res
                        .plugins
                        .iter()
                        .filter(|p| {
                            pfilter.is_empty()
                                || p.name.to_lowercase().contains(&pfilter)
                                || p.id.to_lowercase().contains(&pfilter)
                                || p.description.to_lowercase().contains(&pfilter)
                        })
                        .collect();
                    if !res.plugins.is_empty() && visible.is_empty() {
                        ui.label(
                            egui::RichText::new("Ningún plugin coincide con la búsqueda.")
                                .color(MUTED),
                        );
                    }
                    for plugin in visible {
                        theme::card(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(&plugin.name)
                                        .size(16.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                theme::badge(ui, &plugin.id, MUTED);
                                if !plugin.version.is_empty() {
                                    theme::badge(ui, &format!("v{}", plugin.version), MUTED);
                                }
                                theme::badge(
                                    ui,
                                    if plugin.available {
                                        "disponible"
                                    } else {
                                        "no disponible"
                                    },
                                    if plugin.available { OK_COLOR } else { ERR_COLOR },
                                );
                            });
                            if !plugin.description.is_empty() {
                                ui.label(egui::RichText::new(&plugin.description).color(MUTED));
                            }
                            for problem in &plugin.problems {
                                theme::error_banner(ui, problem);
                            }
                            if !plugin.requirements.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new("Requisitos:").color(FAINT).size(12.0),
                                    );
                                    for r in &plugin.requirements {
                                        theme::badge(
                                            ui,
                                            &format!("{} {}", r.name, if r.found { "✔" } else { "✖" }),
                                            if r.found { OK_COLOR } else { ERR_COLOR },
                                        );
                                    }
                                });
                            }
                            ui.add_space(4.0);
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
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new("Objetivo").color(MUTED).size(12.5),
                                );
                                egui::ComboBox::from_id_salt(("plugin-target-kind", &plugin.id))
                                    .selected_text(match target.0.as_str() {
                                        "lab" => "laboratorio".to_string(),
                                        other => other.to_string(),
                                    })
                                    .show_ui(ui, |ui| {
                                        for kind in &plugin.targets {
                                            let label = match kind.as_str() {
                                                "lab" => "laboratorio",
                                                other => other,
                                            };
                                            ui.selectable_value(&mut target.0, kind.clone(), label);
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
                                            "elegir recurso…"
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
                                    let button = theme::secondary_button(
                                        ui,
                                        &action.label,
                                        enabled,
                                    )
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
                        ui.add_space(8.0);
                    }
                } else {
                    ui.label(egui::RichText::new("Cargando plugins…").color(MUTED));
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                theme::section_title(ui, &format!("Ejecuciones ({})", jobs.len()));
                ui.add_space(4.0);
                if jobs.is_empty() {
                    theme::empty_state(
                        ui,
                        "▸",
                        "Sin ejecuciones para este laboratorio",
                        "Lanza una acción de plugin y su salida aparecerá aquí.",
                    );
                } else {
                    ui.horizontal(|ui| {
                        theme::search_box(
                            ui,
                            "job-filter",
                            &mut self.job_filter,
                            "ejecuciones por plugin o estado",
                            260.0,
                        );
                    });
                    let filter = self.job_filter.trim().to_lowercase();
                    let jobs_vis: Vec<_> = jobs
                        .iter()
                        .filter(|j| {
                            filter.is_empty()
                                || j.plugin_id.to_lowercase().contains(&filter)
                                || j.action.to_lowercase().contains(&filter)
                                || j.state.to_lowercase().contains(&filter)
                                || j.target_name.to_lowercase().contains(&filter)
                        })
                        .collect();
                    if jobs_vis.is_empty() {
                        ui.label(
                            egui::RichText::new("Ninguna ejecución coincide con el filtro.")
                                .color(MUTED),
                        );
                    }
                    for job in jobs_vis {
                        let state_color = match job.state.as_str() {
                            "done" | "ok" | "success" | "finished" => OK_COLOR,
                            "error" | "failed" => ERR_COLOR,
                            "running" => INFO_COLOR,
                            "cancelled" | "canceled" => WARN_COLOR,
                            _ => MUTED,
                        };
                        let header = format!(
                            "{} · {} · {} {} · {}",
                            job.plugin_id,
                            job.action,
                            job.target_kind,
                            if job.target_name.is_empty() {
                                ""
                            } else {
                                &job.target_name
                            },
                            state_label(&job.state)
                        );
                        egui::CollapsingHeader::new(egui::RichText::new(header).color(TEXT))
                            .id_salt(("job", &job.id))
                            .default_open(job.state == "running")
                            .show(ui, |ui| {
                                theme::card(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::badge(ui, state_label(&job.state), state_color);
                                        ui.label(
                                            egui::RichText::new(format!("ID: {}", job.id))
                                                .color(FAINT)
                                                .size(11.5),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Objetivo: {} {}",
                                                job.target_kind, job.target_name
                                            ))
                                            .color(MUTED)
                                            .size(12.5),
                                        );
                                        if let Some(code) = job.exit_code {
                                            ui.label(
                                                egui::RichText::new(format!("código: {code}"))
                                                    .color(MUTED)
                                                    .size(12.5),
                                            );
                                        }
                                        if let Some(ms) = job.duration_ms {
                                            ui.label(
                                                egui::RichText::new(format!("{ms} ms"))
                                                    .color(MUTED)
                                                    .size(12.5),
                                            );
                                        }
                                        if job.state == "running"
                                            && theme::danger_button(ui, "Cancelar", true)
                                                .clicked()
                                        {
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
                                        theme::error_banner(ui, err);
                                    }
                                    if job.truncated {
                                        theme::warn_banner(ui, "Salida truncada a 64 KiB");
                                    }
                                    if !job.stdout.is_empty() {
                                        ui.label(
                                            egui::RichText::new("stdout")
                                                .strong()
                                                .color(MUTED)
                                                .size(12.0),
                                        );
                                        egui::Frame::new()
                                            .fill(INPUT_BG)
                                            .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                                            .corner_radius(egui::CornerRadius::same(8))
                                            .inner_margin(egui::Margin::same(10))
                                            .show(ui, |ui| {
                                                egui::ScrollArea::vertical()
                                                    .id_salt(("stdout", &job.id))
                                                    .max_height(180.0)
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(&job.stdout)
                                                                    .monospace()
                                                                    .color(TEXT),
                                                            )
                                                            .wrap(),
                                                        );
                                                    });
                                            });
                                    }
                                    if !job.stderr.is_empty() {
                                        ui.label(
                                            egui::RichText::new("stderr")
                                                .strong()
                                                .color(ERR_COLOR)
                                                .size(12.0),
                                        );
                                        egui::Frame::new()
                                            .fill(INPUT_BG)
                                            .stroke(egui::Stroke::new(1.0, BORDER_SOFT))
                                            .corner_radius(egui::CornerRadius::same(8))
                                            .inner_margin(egui::Margin::same(10))
                                            .show(ui, |ui| {
                                                egui::ScrollArea::vertical()
                                                    .id_salt(("stderr", &job.id))
                                                    .max_height(140.0)
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(&job.stderr)
                                                                    .monospace()
                                                                    .color(TEXT),
                                                            )
                                                            .wrap(),
                                                        );
                                                    });
                                            });
                                    }
                                });
                            });
                    }
                }
            });
    }
}

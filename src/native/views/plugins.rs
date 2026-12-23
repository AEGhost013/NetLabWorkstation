//! Vista de plugins de integración y ejecuciones.
//!
//! Muestra el catálogo de plugins descubiertos (`plugins`), con su estado de
//! disponibilidad, requisitos y acciones, y el historial de ejecuciones
//! (`jobs`) del laboratorio activo con su salida estándar/error.
//!
//! Cada plugin declara sobre qué tipos de objetivo (`targets`: `lab`,
//! `interface`, `bridge`, `vm`) puede ejecutarse; la vista permite elegir el
//! objetivo concreto y lanzar cualquiera de sus acciones en segundo plano.
//! Los resultados de las ejecuciones se pueden consultar y cancelar aquí.

use crate::native::app::*;
use eframe::egui::{self, Color32};

impl NativeApp {
    /// Dibuja la vista «Plugins de integración».
    ///
    /// Clona primero las listas necesarias (`lab_state`, `plugins`, `jobs`)
    /// para liberar los préstamos sobre `self` antes de llamar a métodos que
    /// necesitan `&mut self` (refrescar, lanzar/cancelar ejecuciones).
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
            // `plugins` es `Option<...>`: hasta que llega la respuesta de la API
            // es `None` y se muestra «Cargando plugins…».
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
                        // Objetivo elegido para este plugin: una tupla
                        // `(tipo, nombre)` guardada en `plugin_targets` por id
                        // de plugin. Si la elección previa ya no es válida (el
                        // plugin no admite ese tipo), se cae al primero que sí.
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
                            // Si el objetivo no es el laboratorio completo, hay
                            // que elegir un recurso concreto de ese tipo.
                            if target.0 != "lab" {
                                if let Some(state) = &lab {
                                    // Se construye la lista de nombres posibles
                                    // según el tipo de objetivo.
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
                        // Se recuerda la selección para el próximo frame.
                        self.plugin_targets
                            .insert(plugin.id.clone(), target.clone());
                        // Botón por acción del plugin; deshabilitado si el plugin
                        // no está disponible o no hay laboratorio activo.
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
                                        // Copias propias (`clone`) para mover el
                                        // closure `move` al hilo de la tarea.
                                        let plugin_id = plugin.id.clone();
                                        let action_id = action.id.clone();
                                        let kind = target.0.clone();
                                        let name = target.1.clone();
                                        self.spawn_action("Plugin lanzado", move |c| {
                                            let job = c.run_plugin(
                                                &plugin_id, &action_id, &lab_id, &kind, &name,
                                            )?;
                                            // La respuesta es un `serde_json::Value`;
                                            // se lee el estado con encadenado de
                                            // `Option` (`and_then`) y un valor por
                                            // defecto si no existe.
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
            // Una sección plegable por ejecución; se abre sola si sigue en marcha.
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
                            // `exit_code` y `duration_ms` son `Option`: solo se
                            // muestran si la ejecución ya terminó y los tiene.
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
                        // Aviso si el backend recortó la salida por superar el
                        // límite de 64 KiB por flujo.
                        if job.truncated {
                            ui.label(
                                egui::RichText::new("salida truncada a 64 KiB")
                                    .color(WARN_COLOR)
                                    .small(),
                            );
                        }
                        // Salida estándar: recuadro oscuro con scroll propio y
                        // texto monoespaciado ajustado al ancho.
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
                        // Salida de error, con el mismo aspecto que stdout.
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
}

//! Vista de ajustes, preflight, ISOs, export/import y topología.

use crate::native::app::*;
use eframe::egui;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

impl NativeApp {
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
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
            ui.heading(if self.view == View::Resources {
                "Recursos"
            } else {
                "Ajustes"
            });
            ui.separator();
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
            }
            ui.collapsing("Subir ISO", |ui| {
                let mut path = self.iso_upload_path.clone();
                let mut overwrite = self.iso_upload_overwrite;
                ui.horizontal(|ui| {
                    ui.label("Archivo local:");
                    ui.add(
                        egui::TextEdit::singleline(&mut path)
                            .desired_width(420.0)
                            .hint_text("/ruta/imagen.iso"),
                    );
                    ui.checkbox(&mut overwrite, "Sobrescribir si existe");
                });
                let trimmed = path.trim().to_string();
                if ui
                    .add_enabled(!trimmed.is_empty(), egui::Button::new("Subir ISO"))
                    .clicked()
                {
                    let src = trimmed.clone();
                    self.spawn_action("Subir ISO", move |c| {
                        c.upload_iso_file(Path::new(&src), overwrite)?;
                        Ok(base_name(&src))
                    });
                }
                ui.label(
                    egui::RichText::new(
                        "Se sube en streaming al directorio de ISOs configurado (límite del servidor).",
                    )
                    .color(MUTED)
                    .small(),
                );
                self.iso_upload_path = path;
                self.iso_upload_overwrite = overwrite;
            });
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

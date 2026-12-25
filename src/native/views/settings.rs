//! Vistas de recursos y ajustes del frontend nativo.

use crate::native::app::*;
use eframe::egui;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

impl NativeApp {
    /// Archivos e imágenes disponibles para los laboratorios.
    #[allow(dead_code)] // se retira en la integración final del explorador
    pub(in crate::native) fn view_resources(&mut self, ui: &mut egui::Ui) {
        let current_lab = self.current_lab.clone();
        let isos = self.isos.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Recursos");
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
                    let value = if dir.is_empty() {
                        None
                    } else {
                        Some(dir.clone())
                    };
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
                egui::Grid::new("resources-files-grid")
                    .striped(true)
                    .num_columns(3)
                    .show(ui, |ui| {
                        ui.strong("Archivo");
                        ui.strong("Tipo");
                        ui.strong("Ruta");
                        ui.end_row();
                        for iso in &list.isos {
                            ui.label(&iso.name);
                            ui.label("ISO");
                            ui.label(egui::RichText::new(&iso.path).small())
                                .on_hover_text(&iso.path);
                            ui.end_row();
                        }
                        for img in &list.images {
                            ui.label(&img.name);
                            ui.label("qcow2");
                            ui.label(egui::RichText::new(&img.path).small())
                                .on_hover_text(&img.path);
                            ui.end_row();
                        }
                    });
            } else {
                ui.label(egui::RichText::new("Cargando archivos…").color(MUTED));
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
                    .on_disabled_hover_text("Indica la ruta local del archivo ISO")
                    .clicked()
                {
                    let src = trimmed;
                    self.spawn_action("Subir ISO", move |c| {
                        c.upload_iso_file(Path::new(&src), overwrite)?;
                        Ok(base_name(&src))
                    });
                }
                self.iso_upload_path = path;
                self.iso_upload_overwrite = overwrite;
            });

            ui.separator();
            ui.heading("Archivos del laboratorio");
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
            ui.horizontal(|ui| {
                ui.label("Exportar a:");
                ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(420.0));
                if ui
                    .add_enabled(
                        current_lab.is_some() && !self.export_path.trim().is_empty(),
                        egui::Button::new("Exportar JSON"),
                    )
                    .on_disabled_hover_text("Abre un laboratorio e indica una ruta de destino")
                    .clicked()
                {
                    if let Some(lab_id) = current_lab.clone() {
                        let path = PathBuf::from(self.export_path.trim());
                        self.spawn_task(move |c| {
                            let result = (|| -> Result<String, String> {
                                let value = c.export_lab(&lab_id)?;
                                let text = serde_json::to_string_pretty(&value)
                                    .map_err(|e| e.to_string())?;
                                fs::write(&path, text)
                                    .map_err(|e| format!("escribiendo {}: {e}", path.display()))?;
                                Ok(path.display().to_string())
                            })();
                            Msg::Export(result)
                        });
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Importar archivo:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.import_path)
                        .desired_width(300.0)
                        .hint_text("/ruta/lab.json"),
                );
                ui.label("Nombre:");
                ui.add(egui::TextEdit::singleline(&mut self.import_name).desired_width(160.0));
                if ui.button("Importar JSON").clicked() {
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
        });
    }

    /// Configuración y comprobaciones del entorno; no mezcla archivos de laboratorio.
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Ajustes");
            ui.separator();

            ui.heading("Preflight del entorno");
            if ui.button("Ejecutar comprobaciones").clicked() {
                self.refresh_preflight();
            }
            if let Some(res) = &self.preflight.clone() {
                ui.label(
                    egui::RichText::new(if res.all_required_ok {
                        "Todos los requisitos obligatorios están OK"
                    } else {
                        "Faltan requisitos obligatorios"
                    })
                    .color(if res.all_required_ok { OK_COLOR } else { ERR_COLOR }),
                );
                egui::Grid::new("settings-preflight-grid")
                    .striped(true)
                    .num_columns(4)
                    .show(ui, |ui| {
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
            } else {
                ui.label(egui::RichText::new("Comprobando requisitos…").color(MUTED));
            }

            ui.separator();
            ui.heading("Rutas y daemon");
            egui::Grid::new("settings-location-grid")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.strong("Workspace");
                    ui.label(self.home.display().to_string());
                    ui.end_row();
                    ui.strong("Daemon local");
                    ui.label("http://127.0.0.1:8787");
                    ui.end_row();
                });

            ui.separator();
            ui.heading("Opciones por defecto");
            ui.label("QEMU y red usan las opciones compatibles con el laboratorio activo; no hay opciones globales adicionales configuradas.");
        });
    }
}

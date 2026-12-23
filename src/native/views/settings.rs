//! Vista de ajustes: preflight, export/import, instantáneas de topología y
//! acciones peligrosas. Los recursos (ISOs/imágenes y su subida) viven en la
//! vista Recursos.
//!
//! Secciones de arriba a abajo:
//! 1. **Preflight del entorno**: comprobaciones de `unshare`, KVM, QEMU… y su
//!    resultado por fila.
//! 2. **Exportar / importar laboratorio**: escritura/lectura de un JSON de
//!    configuración usando rutas del sistema de archivos.
//! 3. **Instantáneas de topología**: guardar, listar y restaurar copias de la
//!    topología del laboratorio actual.
//! 4. **Zona peligrosa**: eliminar el laboratorio (pide confirmación).
//!
//! Las operaciones de disco y API se ejecutan en hilos aparte (`spawn_task`/
//! `spawn_action`); la vista solo lanza la tarea y muestra el resultado cuando
//! llega como mensaje.

use crate::native::app::*;
use eframe::egui;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

impl NativeApp {
    /// Dibuja la vista «Ajustes».
    ///
    /// Al inicio clona el estado necesario (`lab_state`, `current_lab`,
    /// `preflight`, `topo_snaps`) para no mantener préstamos sobre `self`
    /// durante el dibujo y las acciones. También calcula una ruta de exportación
    /// por defecto basada en el directorio `home` y el id del laboratorio.
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
        let lab = self.lab_state.clone();
        let current_lab = self.current_lab.clone();
        let preflight = self.preflight.clone();
        let topo_snaps = self.topo_snaps.clone();
        // Ruta sugerida: `<home>/netlab-<id>.json`; si no hay laboratorio activo
        // queda una cadena vacía (`unwrap_or_default`).
        let default_export = current_lab
            .as_ref()
            .map(|id| {
                self.home
                    .join(format!("netlab-{id}.json"))
                    .to_string_lossy()
                    .to_string()
            })
            .unwrap_or_default();
        // El campo de exportación se inicializa una sola vez si está vacío,
        // para no pisar una ruta que el usuario haya escrito.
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
                    .color(if res.all_required_ok {
                        OK_COLOR
                    } else {
                        ERR_COLOR
                    }),
                );
                // Tabla de comprobaciones: estado (verde si pasa; rojo si falla
                // una obligatoria, ámbar si falla una opcional), nombre,
                // obligatoriedad y detalle técnico.
                egui::Grid::new("preflight-grid")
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
                                egui::RichText::new(if check.ok { "OK" } else { "FALLO" }).color(
                                    if check.ok {
                                        OK_COLOR
                                    } else if check.required {
                                        ERR_COLOR
                                    } else {
                                        WARN_COLOR
                                    },
                                ),
                            );
                            ui.label(&check.name);
                            ui.label(if check.required { "sí" } else { "no" });
                            ui.label(egui::RichText::new(&check.detail).small());
                            ui.end_row();
                        }
                    });
            }
            ui.separator();
            ui.heading("Exportar / importar laboratorio");
            ui.horizontal(|ui| {
                ui.label("Exportar a:");
                ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(420.0));
                let can_export = current_lab.is_some() && !self.export_path.trim().is_empty();
                if ui
                    .add_enabled(can_export, egui::Button::new("Exportar"))
                    .clicked()
                {
                    if let Some(lab_id) = current_lab.clone() {
                        let path = PathBuf::from(self.export_path.trim());
                        self.spawn_task(move |c| {
                            // Closure inmediato que devuelve `Result<String, String>`:
                            // permite usar `?` para encadenar los pasos (exportar,
                            // serializar a JSON y escribir el archivo) y capturar
                            // el primer error. Después se envuelve en `Msg::Export`.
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
                if ui.button("Importar").clicked() {
                    let path = self.import_path.trim().to_string();
                    let name = self.import_name.trim().to_string();
                    if path.is_empty() {
                        self.toast("Indica la ruta del archivo a importar", true);
                    } else {
                        self.spawn_task(move |c| {
                            // Igual que en exportar: closure con `Result` para
                            // leer el archivo, interpretar el JSON y llamar a la API.
                            let result = (|| -> Result<String, String> {
                                let text = fs::read_to_string(&path)
                                    .map_err(|e| format!("leyendo {path}: {e}"))?;
                                let config: Value = serde_json::from_str(&text)
                                    .map_err(|e| format!("JSON inválido: {e}"))?;
                                // Acepta tanto un JSON con forma `{"config": {...}}`
                                // como la configuración directamente en la raíz.
                                let config = config.get("config").cloned().unwrap_or(config);
                                let res = c.import_lab(&name, config)?;
                                // Lectura defensiva del id devuelto: si falta
                                // cualquier nivel se usa «(sin id)».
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
                ui.label(
                    egui::RichText::new("Sin instantáneas guardadas para este laboratorio.")
                        .color(MUTED),
                );
            }
            // Lista de instantáneas; cada una muestra nombre, fecha/hora y
            // recuento de bridges/VMs, con botón para restaurarla como lab nuevo.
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
            // Solo aparece si hay un laboratorio activo. El botón no borra
            // directamente: abre el diálogo de confirmación (`ConfirmAction`).
            if let Some(lab_id) = current_lab.clone() {
                let name = lab
                    .as_ref()
                    .map(|l| l.lab_id.clone())
                    .unwrap_or_else(|| lab_id.clone());
                if ui.button("Eliminar laboratorio…").clicked() {
                    self.confirm_action(ConfirmAction::DeleteLab { id: lab_id });
                }
                ui.label(
                    egui::RichText::new(format!("Laboratorio actual: {name}"))
                        .color(MUTED)
                        .small(),
                );
            }
        });
    }
}

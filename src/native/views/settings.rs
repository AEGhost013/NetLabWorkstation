//! Vista de ajustes: apariencia (acento visual), preflight, export/import,
//! instantáneas de topología y acciones peligrosas. Los recursos (ISOs/imágenes
//! y su subida) viven en la vista Recursos.
//!
//! Secciones de arriba a abajo:
//! 1. **Apariencia**: selector del acento visual del frontend nativo; se guarda
//!    al instante en `settings.json` vía `POST /api/settings`.
//! 2. **Preflight del entorno**: comprobaciones de `unshare`, KVM, QEMU… y su
//!    resultado por fila.
//! 3. **Exportar / importar laboratorio**: escritura/lectura de un JSON de
//!    configuración usando rutas del sistema de archivos.
//! 4. **Instantáneas de topología**: guardar, listar y restaurar copias de la
//!    topología del laboratorio actual.
//! 5. **Zona peligrosa**: eliminar el laboratorio (pide confirmación).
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

        theme::page_header(
            ui,
            "Ajustes",
            "Apariencia, entorno, importación/exportación y mantenimiento",
            |ui| {
                theme::badge(
                    ui,
                    &format!("acento: {}", self.accent.label()),
                    theme::accent_color(),
                );
                theme::badge(ui, &format!("home: {}", self.home.display()), theme::MUTED);
            },
        );

        egui::ScrollArea::vertical()
            .id_salt("settings-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // --- Apariencia ---
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Apariencia");
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(
                            "Tema oscuro fijo. Elige el color de acento de botones, selección y elementos activos; se guarda en settings.json al momento.",
                        )
                        .color(theme::MUTED)
                        .size(12.5),
                    );
                    ui.add_space(6.0);
                    if let Some(chosen) = theme::accent_picker(ui, self.accent) {
                        let id = chosen.id();
                        // El backend es la fuente de verdad: guarda el acento y
                        // devuelve los ajustes para sincronizar el tema al
                        // recibir `Msg::Settings`.
                        self.spawn_task(move |c| {
                            let result = c.set_ui_accent(id).and_then(|_| c.settings());
                            Msg::Settings(result)
                        });
                    }
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Vista previa sobre la interfaz")
                            .color(theme::FAINT)
                            .size(11.0),
                    );
                    ui.add_space(2.0);
                    theme::card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            theme::primary_button(ui, "Acción principal", true);
                            theme::secondary_button(ui, "Secundaria", true);
                            theme::danger_button(ui, "Destructiva", true);
                            theme::badge(ui, "en marcha", theme::OK_COLOR);
                            theme::badge(ui, "aviso", theme::WARN_COLOR);
                            theme::badge(ui, "error", theme::ERR_COLOR);
                        });
                    });
                });
                ui.add_space(8.0);

                // --- Preflight ---
                theme::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        theme::section_title(ui, "Preflight del entorno");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::secondary_button(ui, "⟳ Ejecutar comprobaciones", true)
                                .clicked()
                            {
                                self.refresh_preflight();
                            }
                        });
                    });
                    match &preflight {
                        None => {
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(
                                    "Comprueba unshare, KVM, QEMU, módulos y permisos antes de crear laboratorios.",
                                )
                                .color(theme::MUTED),
                            );
                        }
                        Some(res) => {
                            ui.add_space(4.0);
                            theme::badge(
                                ui,
                                if res.all_required_ok {
                                    "Todos los requisitos obligatorios están OK"
                                } else {
                                    "Faltan requisitos obligatorios"
                                },
                                if res.all_required_ok {
                                    theme::OK_COLOR
                                } else {
                                    theme::ERR_COLOR
                                },
                            );
                            ui.add_space(4.0);
                            egui::ScrollArea::horizontal()
                                .id_salt("preflight-hscroll")
                                .show(ui, |ui| {
                                    egui::Grid::new("preflight-grid")
                                        .striped(true)
                                        .num_columns(4)
                                        .spacing(egui::vec2(14.0, 6.0))
                                        .show(ui, |ui| {
                                            for header in ["Estado", "Comprobación", "Obligatoria", "Detalle"] {
                                                ui.label(
                                                    egui::RichText::new(header)
                                                        .strong()
                                                        .size(12.0)
                                                        .color(theme::MUTED),
                                                );
                                            }
                                            ui.end_row();
                                            for check in &res.checks {
                                                theme::badge(
                                                    ui,
                                                    if check.ok { "OK" } else { "FALLO" },
                                                    if check.ok {
                                                        theme::OK_COLOR
                                                    } else if check.required {
                                                        theme::ERR_COLOR
                                                    } else {
                                                        theme::WARN_COLOR
                                                    },
                                                );
                                                ui.label(
                                                    egui::RichText::new(&check.name)
                                                        .color(theme::TEXT),
                                                );
                                                ui.label(
                                                    egui::RichText::new(if check.required {
                                                        "sí"
                                                    } else {
                                                        "no"
                                                    })
                                                    .color(theme::MUTED),
                                                );
                                                ui.label(
                                                    egui::RichText::new(&check.detail)
                                                        .small()
                                                        .color(theme::FAINT),
                                                );
                                                ui.end_row();
                                            }
                                        });
                                });
                        }
                    }
                });
                ui.add_space(8.0);

                // --- Exportar / importar ---
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Exportar / importar laboratorio");
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Exportar configuración")
                            .strong()
                            .size(12.5)
                            .color(theme::MUTED),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Destino").color(theme::MUTED).size(12.5),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_path)
                                .desired_width(420.0)
                                .hint_text("/ruta/lab.json"),
                        );
                        let can_export =
                            current_lab.is_some() && !self.export_path.trim().is_empty();
                        if theme::secondary_button(ui, "Exportar", can_export).clicked() {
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
                                        fs::write(&path, text).map_err(|e| {
                                            format!("escribiendo {}: {e}", path.display())
                                        })?;
                                        Ok(path.display().to_string())
                                    })();
                                    Msg::Export(result)
                                });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Importar laboratorio")
                            .strong()
                            .size(12.5)
                            .color(theme::MUTED),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Archivo").color(theme::MUTED).size(12.5));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.import_path)
                                .desired_width(300.0)
                                .hint_text("/ruta/lab.json"),
                        );
                        ui.label(
                            egui::RichText::new("Nombre nuevo").color(theme::MUTED).size(12.5),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.import_name)
                                .desired_width(160.0)
                                .hint_text("Importado"),
                        );
                        if theme::primary_button(
                            ui,
                            "Importar",
                            !self.import_path.trim().is_empty(),
                        )
                        .clicked()
                        {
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
                                        let config =
                                            config.get("config").cloned().unwrap_or(config);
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
                });
                ui.add_space(8.0);

                // --- Instantáneas de topología ---
                theme::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        theme::section_title(ui, "Instantáneas de topología");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::secondary_button(ui, "⟳ Actualizar", true).clicked() {
                                self.refresh_topo_snaps();
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.topo_snap_name)
                                .desired_width(240.0)
                                .hint_text("nombre de la instantánea"),
                        );
                        if theme::primary_button(
                            ui,
                            "Guardar instantánea",
                            !self.topo_snap_name.trim().is_empty(),
                        )
                        .clicked()
                        {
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
                    ui.add_space(6.0);
                    if topo_snaps.is_empty() {
                        ui.label(
                            egui::RichText::new("Sin instantáneas guardadas para este laboratorio.")
                                .color(theme::MUTED),
                        );
                    }
                    // Lista de instantáneas; cada una muestra nombre, fecha/hora y
                    // recuento de bridges/VMs, con botón para restaurarla como lab nuevo.
                    for snap in &topo_snaps {
                        theme::card(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(&snap.name)
                                        .strong()
                                        .color(theme::TEXT),
                                );
                                theme::badge(
                                    ui,
                                    &format!(
                                        "{} bridge(s) · {} VM(s)",
                                        snap.bridges, snap.vms
                                    ),
                                    theme::INFO_COLOR,
                                );
                                ui.label(
                                    egui::RichText::new(fmt_gps_time(snap.saved_at))
                                        .color(theme::FAINT)
                                        .size(11.5),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::secondary_button(
                                            ui,
                                            "Restaurar en lab nuevo",
                                            true,
                                        )
                                        .clicked()
                                        {
                                            if let Some(lab_id) = current_lab.clone() {
                                                let name = snap.name.clone();
                                                self.spawn_action(
                                                    "Restaurar topología",
                                                    move |c| {
                                                        c.restore_topology_snapshot(&lab_id, &name)?;
                                                        Ok(name)
                                                    },
                                                );
                                            }
                                        }
                                    },
                                );
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(8.0);

                // --- Zona peligrosa ---
                egui::Frame::new()
                    .fill(theme::mix(theme::SURFACE, theme::ERR_COLOR, 0.07))
                    .stroke(egui::Stroke::new(
                        1.0,
                        theme::mix(theme::BORDER, theme::ERR_COLOR, 0.55),
                    ))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Zona peligrosa")
                                .size(15.0)
                                .strong()
                                .color(theme::ERR_COLOR),
                        );
                        ui.add_space(2.0);
                        // Solo aparece si hay un laboratorio activo. El botón no borra
                        // directamente: abre el diálogo de confirmación (`ConfirmAction`).
                        if let Some(lab_id) = current_lab.clone() {
                            let name = lab
                                .as_ref()
                                .map(|l| l.lab_id.clone())
                                .unwrap_or_else(|| lab_id.clone());
                            ui.label(
                                egui::RichText::new(format!(
                                    "Laboratorio actual: {name}. Eliminarlo detiene sus VMs y borra sus discos e instantáneas."
                                ))
                                .color(theme::MUTED)
                                .size(12.5),
                            );
                            ui.add_space(4.0);
                            if theme::danger_button(ui, "Eliminar laboratorio…", true).clicked() {
                                self.confirm_action(ConfirmAction::DeleteLab { id: lab_id });
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Selecciona un laboratorio para poder eliminarlo.",
                                )
                                .color(theme::MUTED),
                            );
                        }
                    });
            });
    }
}

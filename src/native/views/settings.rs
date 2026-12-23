//! Vista de ajustes categorizada: apariencia, entorno, importar/exportar,
//! instantáneas de topología y zona peligrosa. Los recursos (ISOs/imágenes y su
//! subida) siguen viviendo en la vista Recursos.
//!
//! La vista muestra una lista de categorías a la izquierda y solo el contenido
//! de la categoría activa a la derecha, evitando un único panel largo. Las
//! operaciones de disco y API se ejecutan en hilos aparte (`spawn_task`/
//! `spawn_action`); la vista solo lanza la tarea y muestra el resultado cuando
//! llega como mensaje.

use crate::native::app::*;
use crate::protocol::LabState;
use eframe::egui;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

/// Entrada de la lista de categorías de ajustes. Devuelve `true` si se hizo
/// clic para cambiar de categoría.
fn category_item(ui: &mut egui::Ui, category: SettingsCategory, selected: bool) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bg = if selected {
            accent_soft()
        } else if response.hovered() {
            SURFACE_2
        } else {
            egui::Color32::TRANSPARENT
        };
        painter.rect_filled(rect, egui::CornerRadius::same(7), bg);
        if selected {
            let bar = egui::Rect::from_min_size(
                rect.min + egui::vec2(0.0, 6.0),
                egui::vec2(3.0, rect.height() - 12.0),
            );
            painter.rect_filled(bar, egui::CornerRadius::same(2), accent_color());
        }
        painter.text(
            egui::pos2(rect.min.x + 14.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            category.icon(),
            egui::FontId::proportional(13.5),
            if selected { accent_color() } else { MUTED },
        );
        painter.text(
            egui::pos2(rect.min.x + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            category.label(),
            egui::FontId::proportional(13.5),
            if selected { TEXT } else { MUTED },
        );
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// Cabecera común del contenido de una categoría de ajustes.
fn category_header(ui: &mut egui::Ui, category: SettingsCategory) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!("{} {}", category.icon(), category.label()))
                .size(19.0)
                .strong()
                .color(TEXT),
        );
    });
    ui.label(
        egui::RichText::new(category.description())
            .color(MUTED)
            .size(12.5),
    );
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(8.0);
}

impl NativeApp {
    /// Categoría activa de la vista de ajustes (para abrir una sección
    /// concreta desde el menú).
    fn settings_section_header(ui: &mut egui::Ui, title: &str) {
        theme::section_title(ui, title);
    }

    /// Dibuja la vista «Ajustes» con navegación por categorías.
    pub(in crate::native) fn view_settings(&mut self, ui: &mut egui::Ui) {
        let lab = self.lab_state.clone();
        let current_lab = self.current_lab.clone();
        let preflight = self.preflight.clone();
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

        theme::page_header(
            ui,
            "Ajustes",
            "Configuración organizada por categorías",
            |ui| {
                theme::badge(
                    ui,
                    &format!("acento: {}", self.accent.label()),
                    theme::accent_color(),
                );
                theme::badge(ui, &format!("home: {}", self.home.display()), theme::MUTED);
            },
        );

        let available = ui.available_size();
        let body_height = available.y.max(240.0);
        let mut chosen: Option<SettingsCategory> = None;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(205.0, body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(
                        egui::RichText::new("CATEGORÍAS")
                            .size(10.5)
                            .strong()
                            .color(FAINT),
                    );
                    ui.add_space(4.0);
                    for category in SettingsCategory::ALL {
                        if category_item(ui, category, self.settings_category == category) {
                            chosen = Some(category);
                        }
                        ui.add_space(3.0);
                    }
                },
            );
            ui.separator();
            ui.allocate_ui_with_layout(
                egui::vec2((available.x - 225.0).max(320.0), body_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("settings-scroll", self.settings_category.label()))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            category_header(ui, self.settings_category);
                            match self.settings_category {
                                SettingsCategory::Appearance => {
                                    self.settings_appearance(ui);
                                }
                                SettingsCategory::Environment => {
                                    self.settings_environment(ui, preflight.as_ref());
                                }
                                SettingsCategory::Transfer => {
                                    self.settings_transfer(ui, current_lab.as_deref());
                                }
                                SettingsCategory::Snapshots => {
                                    self.settings_snapshots(
                                        ui,
                                        &topo_snaps,
                                        current_lab.as_deref(),
                                    );
                                }
                                SettingsCategory::Danger => {
                                    self.settings_danger(ui, &lab, current_lab.as_deref());
                                }
                            }
                        });
                },
            );
        });
        if let Some(category) = chosen {
            self.settings_category = category;
        }
    }

    /// Categoría «Apariencia»: selector de acento y vista previa.
    fn settings_appearance(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, |ui| {
            Self::settings_section_header(ui, "Color de acento");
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
                self.spawn_task(move |c| {
                    let result = c.set_ui_accent(id).and_then(|_| c.settings());
                    Msg::Settings(result)
                });
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Vista previa sobre la interfaz")
                    .color(theme::FAINT)
                    .size(11.0),
            );
            ui.add_space(4.0);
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
    }

    /// Categoría «Entorno»: comprobaciones de preflight.
    fn settings_environment(
        &mut self,
        ui: &mut egui::Ui,
        preflight: Option<&crate::native::api::PreflightResponse>,
    ) {
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                Self::settings_section_header(ui, "Preflight del entorno");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::secondary_button(ui, "⟳ Ejecutar comprobaciones", true).clicked() {
                        self.refresh_preflight();
                    }
                });
            });
            match preflight {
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
                                    for header in
                                        ["Estado", "Comprobación", "Obligatoria", "Detalle"]
                                    {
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
                                            egui::RichText::new(&check.name).color(theme::TEXT),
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
    }

    /// Categoría «Importar / exportar».
    fn settings_transfer(&mut self, ui: &mut egui::Ui, current_lab: Option<&str>) {
        theme::card(ui, |ui| {
            Self::settings_section_header(ui, "Exportar configuración");
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Destino")
                        .color(theme::MUTED)
                        .size(12.5),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.export_path)
                        .desired_width(420.0)
                        .hint_text("/ruta/lab.json"),
                );
                let can_export = current_lab.is_some() && !self.export_path.trim().is_empty();
                if theme::secondary_button(ui, "Exportar", can_export).clicked() {
                    if let Some(lab_id) = current_lab.map(str::to_string) {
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
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);
            Self::settings_section_header(ui, "Importar laboratorio");
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Archivo")
                        .color(theme::MUTED)
                        .size(12.5),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.import_path)
                        .desired_width(300.0)
                        .hint_text("/ruta/lab.json"),
                );
                ui.label(
                    egui::RichText::new("Nombre nuevo")
                        .color(theme::MUTED)
                        .size(12.5),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.import_name)
                        .desired_width(160.0)
                        .hint_text("Importado"),
                );
                if theme::primary_button(ui, "Importar", !self.import_path.trim().is_empty())
                    .clicked()
                {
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

    /// Categoría «Instantáneas de topología».
    fn settings_snapshots(
        &mut self,
        ui: &mut egui::Ui,
        topo_snaps: &[crate::manager::TopologySnapshotSummary],
        current_lab: Option<&str>,
    ) {
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                Self::settings_section_header(ui, "Instantáneas de topología");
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
                    !self.topo_snap_name.trim().is_empty() && current_lab.is_some(),
                )
                .clicked()
                {
                    let name = self.topo_snap_name.trim().to_string();
                    if let Some(lab_id) = current_lab.map(str::to_string) {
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
            ui.add_space(8.0);
            if topo_snaps.is_empty() {
                ui.label(
                    egui::RichText::new("Sin instantáneas guardadas para este laboratorio.")
                        .color(theme::MUTED),
                );
            }
            for snap in topo_snaps {
                theme::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&snap.name).strong().color(theme::TEXT));
                        theme::badge(
                            ui,
                            &format!("{} bridge(s) · {} VM(s)", snap.bridges, snap.vms),
                            theme::INFO_COLOR,
                        );
                        ui.label(
                            egui::RichText::new(fmt_gps_time(snap.saved_at))
                                .color(theme::FAINT)
                                .size(11.5),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let enabled = current_lab.is_some();
                            if theme::secondary_button(ui, "Restaurar en lab nuevo", enabled)
                                .clicked()
                            {
                                if let Some(lab_id) = current_lab.map(str::to_string) {
                                    let name = snap.name.clone();
                                    self.spawn_action("Restaurar topología", move |c| {
                                        c.restore_topology_snapshot(&lab_id, &name)?;
                                        Ok(name)
                                    });
                                }
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });
    }

    /// Categoría «Zona peligrosa».
    fn settings_danger(
        &mut self,
        ui: &mut egui::Ui,
        lab: &Option<LabState>,
        current_lab: Option<&str>,
    ) {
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
                if let Some(lab_id) = current_lab.map(str::to_string) {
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
                        egui::RichText::new("Selecciona un laboratorio para poder eliminarlo.")
                            .color(theme::MUTED),
                    );
                }
            });
    }
}

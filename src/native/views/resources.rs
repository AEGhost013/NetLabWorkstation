//! Vista «Recursos»: directorio de ISOs/imágenes del laboratorio, listado de
//! archivos disponibles y subida en streaming de ISOs, `.img` o `.qcow2`.
//!
//! Los datos vienen de `GET /api/isos` (`Msg::Isos`); el directorio se guarda
//! con `POST /api/settings` y la subida usa `POST /api/isos/upload` en segundo
//! plano sin bloquear el hilo de dibujo. El botón «Examinar…» abre el selector
//! nativo de archivos (`rfd`, vía portal XDG) y sube el archivo elegido. La
//! vista agrupa configuración, catálogo filtrable y subida en tarjetas.

use crate::native::app::*;
use eframe::egui;
use std::path::Path;

impl NativeApp {
    /// Lanza la subida en segundo plano de `src` al directorio de recursos.
    fn start_iso_upload(&self, src: String) {
        let src = src.trim().to_string();
        if src.is_empty() {
            return;
        }
        let overwrite = self.iso_upload_overwrite;
        self.spawn_action("Subir imagen", move |c| {
            c.upload_iso_file(Path::new(&src), overwrite)?;
            Ok(base_name(&src))
        });
    }

    /// Dibuja la vista «Recursos».
    pub(in crate::native) fn view_resources(&mut self, ui: &mut egui::Ui) {
        let isos = self.isos.clone();
        theme::page_header(
            ui,
            "Recursos",
            "ISOs e imágenes disponibles para arrancar o crear máquinas virtuales",
            |ui| {
                if theme::secondary_button(ui, "⟳ Actualizar listado", true).clicked() {
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
            },
        );

        egui::ScrollArea::vertical()
            .id_salt("resources-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // --- Resumen ---
                if let Some(list) = &isos {
                    ui.horizontal_wrapped(|ui| {
                        theme::stat_card(ui, "ISOs", &list.isos.len().to_string(), INFO_COLOR);
                        theme::stat_card(
                            ui,
                            "Imágenes qcow2",
                            &list.images.len().to_string(),
                            theme::NODE_ROUTER,
                        );
                        theme::stat_card(
                            ui,
                            "Recientes",
                            &list.recent.len().to_string(),
                            MUTED,
                        );
                    });
                    ui.add_space(8.0);
                }

                // --- Directorio de recursos ---
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Directorio de recursos");
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.iso_dir_edit)
                                .desired_width(420.0)
                                .hint_text("/home/netlab/isos"),
                        );
                        if theme::primary_button(ui, "Guardar", true).clicked() {
                            let dir = self.iso_dir_edit.trim().to_string();
                            let value = if dir.is_empty() { None } else { Some(dir.clone()) };
                            self.spawn_action("Guardar directorio de ISOs", move |c| {
                                c.set_iso_dir(value.clone())?;
                                c.isos()?;
                                Ok(dir)
                            });
                            self.spawn_task(|c| Msg::Isos(c.isos()));
                        }
                        if theme::danger_button(ui, "Quitar", true)
                            .on_hover_text("Dejar de usar un directorio de ISOs configurado")
                            .clicked()
                        {
                            self.iso_dir_edit.clear();
                            self.spawn_action("Quitar directorio de ISOs", move |c| {
                                c.set_iso_dir(None)?;
                                c.isos()?;
                                Ok("sin directorio".into())
                            });
                            self.spawn_task(|c| Msg::Isos(c.isos()));
                        }
                    });
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(
                            "Usa una ruta absoluta existente y con permisos de lectura/escritura para el servicio.",
                        )
                        .color(FAINT)
                        .small(),
                    );
                });
                ui.add_space(8.0);

                // --- Catálogo ---
                if let Some(list) = &isos {
                    if let Some(err) = &list.error {
                        theme::error_banner(ui, err);
                        ui.add_space(6.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        theme::search_box(
                            ui,
                            "resource-filter",
                            &mut self.resource_filter,
                            "ISOs o imágenes por nombre",
                            260.0,
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Directorio activo: {}",
                                list.iso_dir.as_deref().unwrap_or("—")
                            ))
                            .color(FAINT)
                            .small(),
                        );
                    });
                    let filter = self.resource_filter.trim().to_lowercase();
                    let match_name = |name: &str| {
                        filter.is_empty() || name.to_lowercase().contains(&filter)
                    };
                    let isos_vis: Vec<_> = list.isos.iter().filter(|i| match_name(&i.name)).collect();
                    let images_vis: Vec<_> =
                        list.images.iter().filter(|i| match_name(&i.name)).collect();

                    ui.add_space(4.0);
                    theme::section_title(ui, &format!("ISOs disponibles ({})", list.isos.len()));
                    ui.add_space(2.0);
                    if list.isos.is_empty() {
                        ui.label(
                            egui::RichText::new("No hay ISOs en el directorio configurado.")
                                .color(MUTED),
                        );
                    } else if isos_vis.is_empty() {
                        ui.label(
                            egui::RichText::new("Ninguna ISO coincide con el filtro.").color(MUTED),
                        );
                    } else {
                        theme::card(ui, |ui| {
                            egui::Grid::new("resources-isos-grid")
                                .striped(true)
                                .num_columns(3)
                                .spacing(egui::vec2(16.0, 6.0))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("Nombre").strong().color(MUTED).size(12.0));
                                    ui.label(egui::RichText::new("Tamaño").strong().color(MUTED).size(12.0));
                                    ui.label(egui::RichText::new("Ruta").strong().color(MUTED).size(12.0));
                                    ui.end_row();
                                    for iso in isos_vis {
                                        ui.label(egui::RichText::new(&iso.name).color(TEXT));
                                        ui.label(egui::RichText::new(fmt_bytes(iso.size)).color(MUTED));
                                        ui.label(
                                            egui::RichText::new(&iso.path).small().color(FAINT),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    }

                    ui.add_space(8.0);
                    theme::section_title(
                        ui,
                        &format!("Imágenes de disco qcow2 ({})", list.images.len()),
                    );
                    ui.add_space(2.0);
                    if list.images.is_empty() {
                        ui.label(
                            egui::RichText::new("No hay imágenes qcow2 en el directorio.")
                                .color(MUTED),
                        );
                    } else if images_vis.is_empty() {
                        ui.label(
                            egui::RichText::new("Ninguna imagen coincide con el filtro.")
                                .color(MUTED),
                        );
                    } else {
                        theme::card(ui, |ui| {
                            egui::Grid::new("resources-images-grid")
                                .striped(true)
                                .num_columns(3)
                                .spacing(egui::vec2(16.0, 6.0))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("Nombre").strong().color(MUTED).size(12.0));
                                    ui.label(egui::RichText::new("Tamaño").strong().color(MUTED).size(12.0));
                                    ui.label(egui::RichText::new("Ruta").strong().color(MUTED).size(12.0));
                                    ui.end_row();
                                    for img in images_vis {
                                        ui.label(egui::RichText::new(&img.name).color(TEXT));
                                        ui.label(egui::RichText::new(fmt_bytes(img.size)).color(MUTED));
                                        ui.label(
                                            egui::RichText::new(&img.path).small().color(FAINT),
                                        );
                                        ui.end_row();
                                    }
                                });
                        });
                    }

                    if !list.recent.is_empty() {
                        ui.add_space(8.0);
                        theme::section_title(
                            ui,
                            &format!("ISOs recientes ({})", list.recent.len()),
                        );
                        ui.add_space(2.0);
                        theme::card(ui, |ui| {
                            for iso in &list.recent {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(&iso.name).color(TEXT));
                                    if iso.exists {
                                        ui.label(
                                            egui::RichText::new(fmt_bytes(iso.size)).color(MUTED),
                                        );
                                    } else {
                                        theme::badge(ui, "no encontrada", WARN_COLOR);
                                    }
                                    ui.label(
                                        egui::RichText::new(&iso.path).small().color(FAINT),
                                    );
                                });
                            }
                        });
                    }
                } else {
                    ui.label(egui::RichText::new("Cargando recursos…").color(MUTED));
                }

                // --- Subida ---
                ui.add_space(10.0);
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Subir ISO o imagen");
                    ui.add_space(2.0);
                    let mut pick_file = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.iso_upload_path)
                                .desired_width(420.0)
                                .hint_text("/ruta/imagen.iso, .img o .qcow2"),
                        );
                        if theme::secondary_button(ui, "Examinar…", true)
                            .on_hover_text(
                                "Abre el explorador de archivos y usa la ISO o imagen elegida",
                            )
                            .clicked()
                        {
                            pick_file = true;
                        }
                        ui.checkbox(&mut self.iso_upload_overwrite, "Sobrescribir si existe")
                            .on_hover_text("Reemplaza un archivo con el mismo nombre en el destino");
                    });
                    if pick_file {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title("Seleccionar ISO o imagen para subir")
                            .add_filter("ISOs e imágenes", &["iso", "img", "qcow2"])
                            .add_filter("ISOs", &["iso"])
                            .add_filter("Imágenes de disco", &["img", "qcow2"])
                            .pick_file()
                        {
                            self.iso_upload_path = path.to_string_lossy().into_owned();
                            self.start_iso_upload(self.iso_upload_path.clone());
                        }
                    }
                    let trimmed = self.iso_upload_path.trim().to_string();
                    let can_upload = !trimmed.is_empty();
                    ui.add_space(2.0);
                    if theme::primary_button(ui, "Subir a Recursos", can_upload).clicked() {
                        self.start_iso_upload(trimmed);
                    }
                    ui.label(
                        egui::RichText::new(
                            "Se sube en streaming al directorio configurado. Formatos: .iso, .img y .qcow2 (máx. 64 GiB).",
                        )
                        .color(FAINT)
                        .small(),
                    );
                });
            });
    }
}

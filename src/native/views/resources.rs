//! Vista «Recursos»: directorio de ISOs/imágenes del laboratorio, listado de
//! archivos disponibles y subida en streaming de ISOs, `.img` o `.qcow2`.
//!
//! Los datos vienen de `GET /api/isos` (`Msg::Isos`); el directorio se guarda
//! con `POST /api/settings` y la subida usa `POST /api/isos/upload` en segundo
//! plano sin bloquear el hilo de dibujo. El botón «Examinar…» abre el selector
//! nativo de archivos (`rfd`, vía portal XDG) y sube el archivo elegido.

use crate::native::app::*;
use eframe::egui;
use std::path::Path;

impl NativeApp {
    /// Lanza la subida en segundo plano de `src` al directorio de recursos.
    ///
    /// Recorta espacios de la ruta y no hace nada si queda vacía. La subida se
    /// delega en `spawn_action` (otro hilo) y respeta la casilla
    /// `iso_upload_overwrite` capturada en una copia local antes de mover el
    /// closure, ya que el closure se ejecuta después y no puede prestar `self`.
    fn start_iso_upload(&self, src: String) {
        let src = src.trim().to_string();
        if src.is_empty() {
            return;
        }
        let overwrite = self.iso_upload_overwrite;
        self.spawn_action("Subir imagen", move |c| {
            // `?` convierte un error de subida en el resultado de la acción.
            c.upload_iso_file(Path::new(&src), overwrite)?;
            Ok(base_name(&src))
        });
    }

    /// Dibuja la vista «Recursos»: configuración del directorio de ISOs,
    /// listado de ISOs e imágenes qcow2 disponibles y formulario de subida.
    ///
    /// Se clona la lista de ISOs (`self.isos`) al principio para poder leerla
    /// mientras se modifica `self` con los botones (guardar, quitar, elegir
    /// archivo…). Si `isos` es `None`, la carga aún está pendiente.
    pub(in crate::native) fn view_resources(&mut self, ui: &mut egui::Ui) {
        let isos = self.isos.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Recursos");
            ui.label(
                egui::RichText::new(
                    "ISOs e imágenes disponibles para arrancar o crear máquinas virtuales.",
                )
                .color(MUTED),
            );
            ui.separator();

            ui.heading("Directorio de recursos");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.iso_dir_edit)
                        .desired_width(420.0)
                        .hint_text("/home/netlab/isos"),
                );
                if ui.button("Guardar").clicked() {
                    let dir = self.iso_dir_edit.trim().to_string();
                    // La API distingue directorio configurado (`Some`) de
                    // desconfigurado (`None`) cuando el campo está vacío.
                    let value = if dir.is_empty() { None } else { Some(dir.clone()) };
                    self.spawn_action("Guardar directorio de ISOs", move |c| {
                        c.set_iso_dir(value.clone())?;
                        c.isos()?;
                        Ok(dir)
                    });
                    // Además se lanza una tarea que actualiza el listado que se
                    // muestra en la vista (`Msg::Isos`).
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
                if ui.button("Quitar").clicked() {
                    self.iso_dir_edit.clear();
                    self.spawn_action("Quitar directorio de ISOs", move |c| {
                        c.set_iso_dir(None)?;
                        c.isos()?;
                        Ok("sin directorio".into())
                    });
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
                if ui.button("Actualizar listado").clicked() {
                    self.spawn_task(|c| Msg::Isos(c.isos()));
                }
            });
            ui.label(
                egui::RichText::new(
                    "Usa una ruta absoluta existente y con permisos de lectura/escritura para el servicio.",
                )
                .color(MUTED)
                .small(),
            );

            // Listado de recursos respondido por el backend. `isos` es
            // `Option<...>`: `None` mientras la petición no ha terminado.
            if let Some(list) = &isos {
                // Error de lectura del directorio, si lo hubo (no impide
                // mostrar el resto de datos que sí hayan llegado).
                if let Some(err) = &list.error {
                    ui.label(egui::RichText::new(err).color(ERR_COLOR));
                }
                ui.add_space(4.0);
                ui.label(format!(
                    "Directorio activo: {} · {} ISO(s) · {} imagen(es) qcow2",
                    list.iso_dir.as_deref().unwrap_or("—"),
                    list.isos.len(),
                    list.images.len()
                ));

                // Tabla de ISOs: una fila por archivo con nombre, tamaño y ruta.
                ui.add_space(8.0);
                ui.strong(format!("ISOs disponibles ({})", list.isos.len()));
                if list.isos.is_empty() {
                    ui.label(
                        egui::RichText::new("No hay ISOs en el directorio configurado.")
                            .color(MUTED),
                    );
                } else {
                    egui::Grid::new("resources-isos-grid")
                        .striped(true)
                        .num_columns(3)
                        .show(ui, |ui| {
                            ui.strong("Nombre");
                            ui.strong("Tamaño");
                            ui.strong("Ruta");
                            ui.end_row();
                            for iso in &list.isos {
                                ui.label(&iso.name);
                                ui.label(fmt_bytes(iso.size));
                                ui.label(egui::RichText::new(&iso.path).small().color(MUTED));
                                ui.end_row();
                            }
                        });
                }

                // Tabla equivalente para imágenes de disco qcow2.
                ui.add_space(8.0);
                ui.strong(format!("Imágenes de disco qcow2 ({})", list.images.len()));
                if list.images.is_empty() {
                    ui.label(
                        egui::RichText::new("No hay imágenes qcow2 en el directorio.")
                            .color(MUTED),
                    );
                } else {
                    egui::Grid::new("resources-images-grid")
                        .striped(true)
                        .num_columns(3)
                        .show(ui, |ui| {
                            ui.strong("Nombre");
                            ui.strong("Tamaño");
                            ui.strong("Ruta");
                            ui.end_row();
                            for img in &list.images {
                                ui.label(&img.name);
                                ui.label(fmt_bytes(img.size));
                                ui.label(egui::RichText::new(&img.path).small().color(MUTED));
                                ui.end_row();
                            }
                        });
                }

                // Historial de ISOs usadas recientemente; avisa si alguna ya no
                // existe en disco (`iso.exists == false`).
                if !list.recent.is_empty() {
                    ui.add_space(8.0);
                    ui.strong(format!("ISOs recientes ({})", list.recent.len()));
                    for iso in &list.recent {
                        ui.horizontal(|ui| {
                            ui.label(&iso.name);
                            if iso.exists {
                                ui.label(egui::RichText::new(fmt_bytes(iso.size)).color(MUTED));
                            } else {
                                ui.label(
                                    egui::RichText::new("no encontrada").color(WARN_COLOR),
                                );
                            }
                            ui.label(
                                egui::RichText::new(&iso.path).small().color(MUTED),
                            );
                        });
                    }
                }
            } else {
                ui.label(egui::RichText::new("Cargando recursos…").color(MUTED));
            }

            ui.separator();
            ui.heading("Subir ISO o imagen");
            // El diálogo nativo se abre fuera del closure de dibujo (abajo),
            // así que el clic solo marca la bandera `pick_file`. Abrir un
            // diálogo modal dentro del closure bloquearía el bucle de egui de
            // forma incómoda.
            let mut pick_file = false;
            ui.horizontal(|ui| {
                ui.label("Archivo local:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.iso_upload_path)
                        .desired_width(420.0)
                        .hint_text("/ruta/imagen.iso, .img o .qcow2"),
                );
                if ui
                    .button("Examinar…")
                    .on_hover_text("Abre el explorador de archivos y sube la ISO o imagen elegida")
                    .clicked()
                {
                    pick_file = true;
                }
                ui.checkbox(&mut self.iso_upload_overwrite, "Sobrescribir si existe");
            });
            // Selector nativo de archivos (`rfd`). Devuelve `Option<PathBuf>`:
            // `Some` si el usuario eligió un archivo, `None` si canceló.
            if pick_file {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Seleccionar ISO o imagen para subir")
                    .add_filter("ISOs e imágenes", &["iso", "img", "qcow2"])
                    .add_filter("ISOs", &["iso"])
                    .add_filter("Imágenes de disco", &["img", "qcow2"])
                    .pick_file()
                {
                    // Se guarda la ruta en el campo y se lanza la subida.
                    self.iso_upload_path = path.to_string_lossy().into_owned();
                    self.start_iso_upload(self.iso_upload_path.clone());
                }
            }
            let trimmed = self.iso_upload_path.trim().to_string();
            // El botón de subir solo se habilita si hay una ruta escrita.
            let can_upload = !trimmed.is_empty();
            if ui
                .add_enabled(can_upload, egui::Button::new("Subir a Recursos"))
                .clicked()
            {
                self.start_iso_upload(trimmed);
            }
            ui.label(
                egui::RichText::new(
                    "Se sube en streaming al directorio configurado. Formatos: .iso, .img y .qcow2 (máx. 64 GiB).",
                )
                .color(MUTED)
                .small(),
            );
        });
    }
}

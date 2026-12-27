//! Diálogos y acciones del explorador de recursos.
//!
//! Cada diálogo edita un formulario local y, al confirmar, lanza la operación
//! en segundo plano mediante `spawn_action`; el resultado se muestra como toast
//! y refresca listado, árbol y estado del laboratorio.

use super::*;
use crate::resources::{ResourceEntry, ResourceKind};
use eframe::egui;
use std::path::{Path, PathBuf};

impl NativeApp {
    pub(super) fn dialog_resources(&mut self, ctx: &egui::Context) {
        self.dialog_resource_new_folder(ctx);
        self.dialog_resource_rename(ctx);
        self.dialog_resource_transfer(ctx);
        self.dialog_resource_upload(ctx);
        self.dialog_resource_download(ctx);
        self.dialog_resource_export(ctx);
        self.dialog_resource_import(ctx);
        self.dialog_resource_vm(ctx);
    }

    /// Abre el diálogo para descargar un archivo de la biblioteca.
    pub(in crate::native) fn open_resource_download_dialog(&mut self, path: &str, name: &str) {
        self.resource_download = Some(ResourceDownloadDialog {
            path: path.to_string(),
            target: resource_download_path(&self.home, name),
        });
    }

    /// Abre el diálogo para exportar el laboratorio activo a la biblioteca.
    pub(in crate::native) fn open_resource_export_dialog(&mut self) {
        let Some(lab_id) = self.current_lab.clone() else {
            self.toast("Abre un laboratorio para exportar su topología", true);
            return;
        };
        let lab_name = self
            .labs
            .iter()
            .find(|lab| lab.id == lab_id)
            .map(|lab| lab.name.clone())
            .unwrap_or_else(|| lab_id.clone());
        self.resource_export = Some(ResourceExportDialog {
            lab_id,
            path: resource_export_path(&lab_name),
            overwrite: false,
        });
    }

    /// Abre el diálogo para importar una topología JSON como laboratorio.
    pub(in crate::native) fn open_resource_import_dialog(&mut self, path: &str) {
        self.resource_import = Some(ResourceImportDialog {
            path: path.to_string(),
            name: String::new(),
        });
    }

    /// Abre el diálogo para asignar una ISO o instalar un disco en una VM.
    pub(in crate::native) fn open_resource_vm_dialog(
        &mut self,
        path: &str,
        action: ResourceVmAction,
    ) {
        if self.current_lab.is_none() || self.lab_state.is_none() {
            self.toast("Abre un laboratorio para usar este recurso en una VM", true);
            return;
        }
        let vm = self
            .lab_state
            .as_ref()
            .and_then(|lab| {
                lab.vms
                    .iter()
                    .find(|vm| vm.state != "running")
                    .or_else(|| lab.vms.first())
            })
            .map(|vm| vm.name.clone())
            .unwrap_or_default();
        self.resource_vm = Some(ResourceVmDialog {
            path: path.to_string(),
            action,
            vm,
        });
    }

    /// Abre el formulario de nueva VM precargando la ISO o imagen qcow2.
    pub(in crate::native) fn create_vm_from_resource(&mut self, entry: &ResourceEntry) {
        if self.current_lab.is_none() || self.lab_state.is_none() {
            self.toast("Abre un laboratorio para crear una máquina virtual", true);
            return;
        }
        let abs = self
            .home
            .join(crate::resources::LIBRARY_DIR)
            .join(&entry.path)
            .to_string_lossy()
            .to_string();
        self.open_vm_form();
        match entry.kind {
            ResourceKind::Iso => self.vm_form.iso = abs,
            ResourceKind::Qcow2 => self.vm_form.disk_image = abs,
            _ => {}
        }
    }

    /// Abre en el gestor de archivos del sistema la carpeta del recurso (o la
    /// carpeta que lo contiene si es un archivo). Se ejecuta en segundo plano.
    pub(in crate::native) fn open_resource_in_manager(&mut self, abs: PathBuf) {
        self.spawn_action("Abrir en gestor del sistema", move |_client| {
            let target = if abs.is_dir() {
                abs.clone()
            } else {
                abs.parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| abs.clone())
            };
            std::process::Command::new("xdg-open")
                .arg(&target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("no se pudo abrir {}: {e}", target.display()))?;
            Ok(target.display().to_string())
        });
    }

    fn dialog_resource_new_folder(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_new_folder.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Nueva carpeta")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Carpeta de destino: {}",
                        if dialog.parent.is_empty() {
                            "/"
                        } else {
                            &dialog.parent
                        }
                    ))
                    .color(palette().muted)
                    .small(),
                );
                ui.add_space(SPACE_SM);
                ui.horizontal(|ui| {
                    ui.label("Nombre:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.name)
                            .desired_width(280.0)
                            .hint_text("nueva-carpeta"),
                    );
                });
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !dialog.name.trim().is_empty();
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    "Crear carpeta",
                    can_submit,
                    "Indica un nombre para la carpeta",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !dialog.name.trim().is_empty() {
            let parent = dialog.parent;
            let name = dialog.name.trim().to_string();
            self.spawn_action("Crear carpeta", move |client| {
                let rel = if parent.is_empty() {
                    name.clone()
                } else {
                    format!("{parent}/{name}")
                };
                let entry = client.resource_mkdir(&rel)?;
                Ok(entry.path)
            });
        } else if open && !cancel {
            self.resource_new_folder = Some(dialog);
        }
    }

    fn dialog_resource_rename(&mut self, ctx: &egui::Context) {
        let Some((path, mut name)) = self.resource_rename.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Renombrar recurso")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Ruta: /{path}"))
                        .color(palette().muted)
                        .small(),
                );
                ui.label(
                    egui::RichText::new("Se renombra dentro de la misma carpeta.")
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                ui.horizontal(|ui| {
                    ui.label("Nuevo nombre:");
                    ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .desired_width(300.0)
                            .hint_text("nombre-nuevo"),
                    );
                });
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !name.trim().is_empty();
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, "Renombrar", can_submit, "Indica el nuevo nombre");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !name.trim().is_empty() {
            let new_name = name.trim().to_string();
            self.spawn_action("Renombrar recurso", move |client| {
                let entry = client.resource_rename(&path, &new_name)?;
                Ok(entry.path)
            });
        } else if open && !cancel {
            self.resource_rename = Some((path, name));
        }
    }

    fn dialog_resource_transfer(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_transfer.take() else {
            return;
        };
        let moving = dialog.mode == ResourceTransferMode::Move;
        let title = if moving {
            "Mover recurso"
        } else {
            "Copiar recurso"
        };
        let action_label = if moving { "Mover" } else { "Copiar" };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new(title)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Origen: /{}", dialog.from))
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                ui.label("Carpeta destino:");
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.dest)
                        .desired_width(420.0)
                        .hint_text("discos, topologias/redes o / para la raíz"),
                );
                ui.label(
                    egui::RichText::new(
                        "Se conserva el nombre; el destino debe existir y estar vacío de conflictos.",
                    )
                    .small()
                    .color(palette().muted),
                );
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !dialog.dest.trim().is_empty();
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    action_label,
                    can_submit,
                    "Indica la carpeta destino",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !dialog.dest.trim().is_empty() {
            let from = dialog.from.clone();
            let dest = dialog.dest.trim().to_string();
            let mode = dialog.mode;
            let label = if moving {
                "Mover recurso"
            } else {
                "Copiar recurso"
            };
            self.spawn_action(label, move |client| {
                let entry = match mode {
                    ResourceTransferMode::Move => client.resource_move(&from, &dest)?,
                    ResourceTransferMode::Copy => client.resource_copy(&from, &dest)?,
                };
                Ok(entry.path)
            });
        } else if open && !cancel {
            self.resource_transfer = Some(dialog);
        }
    }

    fn dialog_resource_upload(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_upload.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Subir archivo a la biblioteca")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(500.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Carpeta de destino: {}",
                        if dialog.dir.is_empty() {
                            "/"
                        } else {
                            &dialog.dir
                        }
                    ))
                    .color(palette().muted)
                    .small(),
                );
                ui.label(
                    egui::RichText::new("Extensiones admitidas: .iso, .img, .qcow2 y .json")
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                ui.horizontal(|ui| {
                    ui.label("Archivo local:");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.path)
                            .desired_width(360.0)
                            .hint_text("/ruta/debian.iso"),
                    );
                    browse_open_button(
                        ui,
                        &mut dialog.path,
                        "Elegir archivo para subir",
                        "Recursos admitidos",
                        &["iso", "img", "qcow2", "json"],
                    );
                });
                ui.checkbox(&mut dialog.overwrite, "Sobrescribir si ya existe");
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !dialog.path.trim().is_empty();
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    "Subir archivo",
                    can_submit,
                    "Indica la ruta local del archivo",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !dialog.path.trim().is_empty() {
            let dir = dialog.dir;
            let source = PathBuf::from(dialog.path.trim());
            let overwrite = dialog.overwrite;
            self.spawn_action("Subir recurso", move |client| {
                let entry = client.upload_resource_file(&dir, &source, overwrite)?;
                Ok(entry.path)
            });
        } else if open && !cancel {
            self.resource_upload = Some(dialog);
        }
    }

    fn dialog_resource_download(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_download.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Descargar recurso")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Recurso: /{}", dialog.path))
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                ui.label("Guardar como:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.target)
                            .desired_width(360.0)
                            .hint_text("/ruta/debian.iso"),
                    );
                    let suggested = dialog
                        .path
                        .rsplit('/')
                        .next()
                        .filter(|name| !name.is_empty())
                        .unwrap_or("recurso");
                    browse_save_button(
                        ui,
                        &mut dialog.target,
                        "Guardar recurso",
                        suggested,
                        "Todos los archivos",
                        &[],
                    );
                });
                ui.label(
                    egui::RichText::new(
                        "Si el archivo existe se reemplaza de forma atómica al terminar la descarga.",
                    )
                    .small()
                    .color(palette().muted),
                );
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !dialog.target.trim().is_empty();
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    "Descargar",
                    can_submit,
                    "Indica la ruta local de destino",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !dialog.target.trim().is_empty() {
            let rel = dialog.path;
            let target = PathBuf::from(dialog.target.trim());
            self.spawn_action("Descargar recurso", move |client| {
                if let Some(parent) = target.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("creando {}: {e}", parent.display()))?;
                    }
                }
                let bytes = client.download_resource_file(&rel, &target)?;
                Ok(format!("{} ({})", target.display(), fmt_bytes(bytes)))
            });
        } else if open && !cancel {
            self.resource_download = Some(dialog);
        }
    }

    fn dialog_resource_export(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_export.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Exportar laboratorio a la biblioteca")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Guarda la topología del laboratorio activo como JSON de recursos.",
                    )
                    .color(palette().muted)
                    .small(),
                );
                ui.add_space(SPACE_SM);
                ui.label("Ruta dentro de la biblioteca:");
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.path)
                        .desired_width(460.0)
                        .hint_text("topologias/laboratorio.json"),
                );
                ui.checkbox(&mut dialog.overwrite, "Sobrescribir si existe");
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = !dialog.path.trim().is_empty();
                let (footer_cancel, footer_submit) = dialog_actions_enabled(
                    ui,
                    "Exportar JSON",
                    can_submit,
                    "Indica la ruta relativa dentro de la biblioteca",
                );
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open && !dialog.path.trim().is_empty() {
            let lab_id = dialog.lab_id;
            let path = dialog.path.trim().to_string();
            let overwrite = dialog.overwrite;
            self.spawn_action("Exportar topología", move |client| {
                let entry = client.resource_export_lab(&lab_id, &path, overwrite)?;
                Ok(entry.path)
            });
        } else if open && !cancel {
            self.resource_export = Some(dialog);
        }
    }

    fn dialog_resource_import(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_import.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new("Importar topología como laboratorio")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(500.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Archivo: /{}", dialog.path))
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                ui.label("Nombre del laboratorio nuevo (opcional):");
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.name)
                        .desired_width(420.0)
                        .hint_text("si se deja vacío, se usa el nombre del archivo"),
                );
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, "Importar como laboratorio", true, "");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open {
            let path = dialog.path;
            let name = if dialog.name.trim().is_empty() {
                None
            } else {
                Some(dialog.name.trim().to_string())
            };
            self.spawn_action("Importar topología", move |client| {
                let result = client.resource_import_topology(&path, name.as_deref())?;
                let lab_name = result["lab"]["name"]
                    .as_str()
                    .unwrap_or("Laboratorio importado")
                    .to_string();
                Ok(format!("Laboratorio «{lab_name}» creado"))
            });
        } else if open && !cancel {
            self.resource_import = Some(dialog);
        }
    }

    fn dialog_resource_vm(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.resource_vm.take() else {
            return;
        };
        let (title, action_label, action_hint) = match dialog.action {
            ResourceVmAction::AssignIso => (
                "Asignar ISO a una VM",
                "Asignar ISO",
                "La VM debe estar detenida para cambiar su ISO de arranque.",
            ),
            ResourceVmAction::InstallDisk => (
                "Instalar disco qcow2 en una VM",
                "Instalar disco",
                "La VM debe estar detenida; el disco actual se reemplaza de forma atómica.",
            ),
        };
        let lab = self.lab_state.clone();
        let lab_id = self.current_lab.clone();
        let vms: Vec<(String, String)> = lab
            .as_ref()
            .map(|lab| {
                lab.vms
                    .iter()
                    .map(|vm| (vm.name.clone(), vm.state.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        egui::Window::new(title)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("Recurso: /{}", dialog.path))
                        .color(palette().muted)
                        .small(),
                );
                ui.add_space(SPACE_SM);
                if lab_id.is_none() {
                    ui.label(
                        egui::RichText::new("No hay ningún laboratorio abierto.")
                            .color(palette().err),
                    );
                } else if vms.is_empty() {
                    ui.label(
                        egui::RichText::new("El laboratorio activo no tiene VMs.")
                            .color(palette().warn),
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Máquina virtual:");
                        egui::ComboBox::from_id_salt("resource-vm-select")
                            .selected_text(if dialog.vm.is_empty() {
                                "Elige una VM".to_string()
                            } else {
                                dialog.vm.clone()
                            })
                            .show_ui(ui, |ui| {
                                for (name, state) in &vms {
                                    ui.selectable_value(
                                        &mut dialog.vm,
                                        name.clone(),
                                        format!("{name} · {}", state_label(state)),
                                    );
                                }
                            });
                    });
                }
                let selected_state = vms
                    .iter()
                    .find(|(name, _)| name == &dialog.vm)
                    .map(|(_, state)| state.as_str());
                let running = selected_state == Some("running");
                if running {
                    ui.label(
                        egui::RichText::new("Detén la VM seleccionada antes de continuar.")
                            .color(palette().warn)
                            .small(),
                    );
                }
                ui.label(
                    egui::RichText::new(action_hint)
                        .color(palette().muted)
                        .small(),
                );
                if escape_pressed(ui) {
                    cancel = true;
                }
                let can_submit = lab_id.is_some() && !dialog.vm.is_empty() && !running;
                let disabled_hint = if lab_id.is_none() {
                    "Abre un laboratorio primero"
                } else if dialog.vm.is_empty() {
                    "Elige una máquina virtual"
                } else if running {
                    "Detén la VM antes de continuar"
                } else {
                    ""
                };
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, action_label, can_submit, disabled_hint);
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        if submit && !cancel && open {
            if let Some(lab_id) = lab_id {
                let path = dialog.path;
                let vm = dialog.vm;
                match dialog.action {
                    ResourceVmAction::AssignIso => {
                        let abs = self
                            .home
                            .join(crate::resources::LIBRARY_DIR)
                            .join(&path)
                            .to_string_lossy()
                            .to_string();
                        self.spawn_action("Asignar ISO", move |client| {
                            client.set_vm_iso(&lab_id, &vm, Some(&abs))?;
                            Ok(format!("{vm} · {}", base_name(&abs)))
                        });
                    }
                    ResourceVmAction::InstallDisk => {
                        self.spawn_action("Instalar disco en VM", move |client| {
                            client.resource_install_disk(&lab_id, &vm, &path)?;
                            Ok(format!("{vm} · {path}"))
                        });
                    }
                }
            }
        } else if open && !cancel {
            self.resource_vm = Some(dialog);
        }
    }
}

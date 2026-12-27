//! Diálogo de instantáneas de topología: guardar y restaurar como laboratorio nuevo.

use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_topo_snapshots(&mut self, ctx: &egui::Context) {
        if !self.show_topo_snaps {
            return;
        }
        let Some(lab_id) = self.current_lab.clone() else {
            self.show_topo_snaps = false;
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut create = false;
        let mut refresh = false;
        let mut restore: Option<String> = None;
        let mut name = self.topo_snap_name.clone();
        let snaps = self.topo_snaps.clone();
        egui::Window::new("Instantáneas de topología")
            .movable(true)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Guarda la configuración del laboratorio y restáurala como un \
                         laboratorio nuevo con las mismas VMs, bridges y enlaces.",
                    )
                    .color(palette().muted)
                    .small(),
                );
                ui.add_space(SPACE_SM);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .id(egui::Id::unique("topo-snapshot-name"))
                            .desired_width(220.0)
                            .hint_text("nombre de la instantánea"),
                    );
                    let can_create = !name.trim().is_empty();
                    if primary_button_enabled(
                        ui,
                        "Guardar instantánea",
                        can_create,
                        "Escribe un nombre para la instantánea",
                    )
                    .clicked()
                        && can_create
                    {
                        create = true;
                    }
                    if ui.button("Actualizar").clicked() {
                        refresh = true;
                    }
                });
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.separator();
                if snaps.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Sin instantáneas guardadas todavía. Escribe un nombre y pulsa \
                             «Guardar instantánea».",
                        )
                        .color(palette().muted),
                    );
                }
                for snap in &snaps {
                    ui.push_id(("topo-snapshot", &snap.name), |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.strong(&snap.name);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} · {} bridge(s) · {} VM(s)",
                                        fmt_datetime(snap.saved_at),
                                        snap.bridges,
                                        snap.vms
                                    ))
                                    .small()
                                    .color(palette().muted),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Restaurar").clicked() {
                                        restore = Some(snap.name.clone());
                                    }
                                },
                            );
                        });
                    });
                }
            });
        self.topo_snap_name = name.clone();
        if create && !name.trim().is_empty() {
            let snap_name = name.trim().to_string();
            let id = lab_id.clone();
            self.spawn_action("Guardar instantánea de topología", move |c| {
                let snap = c.save_topology_snapshot(&id, &snap_name)?;
                let saved = snap
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&snap_name)
                    .to_string();
                Ok(saved)
            });
            self.topo_snap_name.clear();
            refresh = true;
        }
        if let Some(snap_name) = restore {
            let id = lab_id.clone();
            self.spawn_action("Restaurar instantánea de topología", move |c| {
                let res = c.restore_topology_snapshot(&id, &snap_name)?;
                let new_name = res
                    .get("lab")
                    .and_then(|lab| lab.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(&snap_name);
                Ok(format!("{new_name} (nuevo laboratorio)"))
            });
        }
        if refresh {
            self.refresh_topo_snaps();
        }
        if !open || cancel {
            self.show_topo_snaps = false;
        }
    }
}

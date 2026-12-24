//! Diálogos de uplink y primitivas L2 (bridges, veth, VLAN).

use super::forms::*;
use super::*;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_uplink(&mut self, ctx: &egui::Context) {
        if !self.show_uplink {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.uplink_form.clone();
        egui::Window::new("Autorizar uplink")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Esta acción ejecuta el helper root autorizado mediante sudo para conectar \
                     el laboratorio a una interfaz del host. Requiere confirmación explícita.",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Interfaz del host");
                    ui.text_edit_singleline(&mut form.host_if);
                });
                ui.checkbox(
                    &mut form.l2,
                    "Modo L2 (sin IP ni ruta en el netns; cable al nodo Internet)",
                );
                // En modo L2 no se aplica NAT en el netns: se deshabilita con
                // explicación para evitar configuraciones contradictorias.
                ui.add_enabled_ui(!form.l2, |ui| {
                    if form.l2 {
                        form.nat = false;
                    }
                    ui.checkbox(&mut form.nat, "NAT (solo modo L3)")
                        .on_disabled_hover_text("El modo L2 no usa NAT; desactívalo para NAT");
                });
                if escape_pressed(ui) {
                    cancel = true;
                }
                let (footer_cancel, footer_submit) = dialog_actions(ui, "Autorizar uplink");
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.uplink_form = form.clone();
        if submit && !cancel {
            if let Some(lab_id) = self.current_lab.clone() {
                let host_if = non_empty(&form.host_if);
                let nat = form.nat;
                let l2 = form.l2;
                self.spawn_action("Autorizar uplink", move |c| {
                    let res = c.create_uplink(&lab_id, nat, host_if, l2)?;
                    Ok(res
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or("uplink creado")
                        .to_string())
                });
            }
            self.show_uplink = false;
        } else if !open || cancel {
            self.show_uplink = false;
        }
    }

    pub(super) fn dialog_l2(&mut self, ctx: &egui::Context) {
        if self.show_new_bridge {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut name = self.bridge_name.clone();
            egui::Window::new("Nuevo bridge")
                .movable(true)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Nombre del bridge");
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .id(egui::Id::unique("new-bridge-name")),
                    );
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    if escape_pressed(ui) {
                        cancel = true;
                    }
                    let can_create = !name.trim().is_empty();
                    let (footer_cancel, footer_submit) = dialog_actions_enabled(
                        ui,
                        "Crear",
                        can_create,
                        "Escribe un nombre para el bridge",
                    );
                    cancel |= footer_cancel;
                    submit |= footer_submit;
                });
            self.bridge_name = name.clone();
            if submit && !name.trim().is_empty() && !cancel {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    self.spawn_action("Crear bridge", move |c| {
                        c.add_bridge(&lab_id, &n)?;
                        Ok(n)
                    });
                }
                self.show_new_bridge = false;
            } else if !open || cancel {
                self.show_new_bridge = false;
            }
        }
        if self.show_new_link {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut name = self.link_name.clone();
            let mut peer = self.link_peer.clone();
            egui::Window::new("Nuevo enlace veth")
                .movable(true)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::Grid::new("link-grid").num_columns(2).show(ui, |ui| {
                        ui.label("Extremo A");
                        ui.text_edit_singleline(&mut name);
                        ui.end_row();
                        ui.label("Extremo B (peer)");
                        ui.text_edit_singleline(&mut peer);
                        ui.end_row();
                    });
                    if escape_pressed(ui) {
                        cancel = true;
                    }
                    let can_create = !name.trim().is_empty() && !peer.trim().is_empty();
                    let (footer_cancel, footer_submit) = dialog_actions_enabled(
                        ui,
                        "Crear",
                        can_create,
                        "Rellena los dos extremos del enlace",
                    );
                    cancel |= footer_cancel;
                    submit |= footer_submit;
                });
            self.link_name = name.clone();
            self.link_peer = peer.clone();
            if submit && !name.trim().is_empty() && !peer.trim().is_empty() && !cancel {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    let p = peer.trim().to_string();
                    self.spawn_action("Crear veth", move |c| {
                        c.add_link(&lab_id, &n, &p)?;
                        Ok(format!(
                            "{n} {} {p}",
                            egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL
                        ))
                    });
                }
                self.show_new_link = false;
            } else if !open || cancel {
                self.show_new_link = false;
            }
        }
        if self.show_new_vlan {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut parent = self.vlan_parent.clone();
            let mut id = self.vlan_id;
            let parents: Vec<String> = self
                .lab_state
                .as_ref()
                .map(|l| l.interfaces.iter().map(|i| i.name.clone()).collect())
                .unwrap_or_default();
            egui::Window::new("Nueva VLAN 802.1Q")
                .movable(true)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Interfaz padre");
                        egui::ComboBox::from_id_salt("vlan-parent")
                            .selected_text(if parent.is_empty() {
                                "elegir…"
                            } else {
                                &parent
                            })
                            .show_ui(ui, |ui| {
                                for p in &parents {
                                    ui.selectable_value(&mut parent, p.clone(), p);
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("VLAN ID");
                        ui.add(egui::DragValue::new(&mut id).range(1..=4094));
                    });
                    if escape_pressed(ui) {
                        cancel = true;
                    }
                    let (footer_cancel, footer_submit) = dialog_actions_enabled(
                        ui,
                        "Crear",
                        !parent.is_empty(),
                        "Selecciona la interfaz padre",
                    );
                    cancel |= footer_cancel;
                    submit |= footer_submit;
                });
            self.vlan_parent = parent.clone();
            self.vlan_id = id;
            if submit && !parent.is_empty() && !cancel {
                if let Some(lab_id) = self.current_lab.clone() {
                    let p = parent.clone();
                    self.spawn_action("Crear VLAN", move |c| {
                        c.add_vlan(&lab_id, &p, id as u16)?;
                        Ok(format!("{p}.{id}"))
                    });
                }
                self.show_new_vlan = false;
            } else if !open || cancel {
                self.show_new_vlan = false;
            }
        }
    }
}

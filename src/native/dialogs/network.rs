//! Diálogos de uplink y primitivas L2 (bridges, veth, VLAN).

use super::forms::*;
use super::*;
use crate::protocol::UplinkMode;
use eframe::egui;

impl NativeApp {
    pub(super) fn dialog_uplink(&mut self, ctx: &egui::Context) {
        if !self.show_uplink {
            return;
        }
        let existing = self
            .lab_state
            .as_ref()
            .and_then(|lab| lab.logical.uplink.clone());
        let has_existing = existing.is_some();
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut disable_requested = false;
        let mut form = self.uplink_form.clone();
        let title = if has_existing {
            "Actualizar uplink"
        } else {
            "Autorizar uplink"
        };
        egui::Window::new(title)
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Esta acción ejecuta el helper root autorizado mediante sudo para conectar \
                     el laboratorio con el host. Requiere autorización explícita y la regla \
                     sudoers instalada. Si ya existe un uplink, se retira y se reaplica con esta \
                     configuración.",
                );
                if let Some(info) = &existing {
                    ui.add_space(4.0);
                    ui.group(|ui| {
                        ui.strong("Uplink vigente");
                        for line in uplink_lines(info) {
                            ui.label(egui::RichText::new(line).small());
                        }
                    });
                }
                ui.add_space(4.0);
                ui.strong("Modo de salida");
                ui.radio_value(
                    &mut form.mode,
                    UplinkMode::Nat,
                    "NAT al host (veth dedicado + subred propia)",
                );
                ui.label(
                    egui::RichText::new(
                        "Crea un veth host↔laboratorio y asigna al lado host la puerta de enlace \
                         de una subred 10.213.<octeto>.0/<prefijo>. Con NAT activado, enmascara la \
                         salida a Internet por la ruta por defecto del host sin tocar las \
                         interfaces físicas. Adecuado para aislar el laboratorio y controlar \
                         direccionamiento y DHCP.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.radio_value(
                    &mut form.mode,
                    UplinkMode::Bridge,
                    "Puente L2 sobre interfaz física (macvlan)",
                );
                ui.label(
                    egui::RichText::new(
                        "Crea una macvlan en modo puente sobre una interfaz física existente del \
                         host y la introduce en el laboratorio. El laboratorio queda en el mismo \
                         segmento L2 que esa red: las IP las reparte el DHCP externo (o se \
                         configuran estáticamente en las VMs). No modifica la IP, las rutas ni los \
                         bridges del host.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(if form.mode == UplinkMode::Bridge {
                        "Interfaz física del host"
                    } else {
                        "Interfaz veth del host (opcional)"
                    });
                    ui.text_edit_singleline(&mut form.host_if);
                });
                ui.label(
                    egui::RichText::new(if form.mode == UplinkMode::Bridge {
                        "Obligatoria: nombre de una interfaz física existente (p. ej. eth0, enp3s0)."
                    } else {
                        "Vacío usa nluplink0; debe ser un nombre de interfaz del host no usado."
                    })
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(4.0);
                match form.mode {
                    UplinkMode::Nat => {
                        ui.checkbox(
                            &mut form.nat,
                            "NAT hacia Internet (masquerade por la salida por defecto del host)",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Prefijo IPv4 de la subred");
                            ui.add(egui::DragValue::new(&mut form.prefix).range(24..=30));
                            ui.label(format!(
                                "10.213.<octeto>.0/{} ({} direcciones)",
                                form.prefix,
                                1u32 << (32 - u32::from(form.prefix))
                            ));
                        });
                        ui.label(
                            egui::RichText::new(
                                "/24 permite 254 hosts; /29 y /30 son subredes pequeñas. El /30 \
                                 no admite servidor DHCP (solo hay una IP útil para el router).",
                            )
                            .small()
                            .color(palette().muted),
                        );
                        let can_dhcp = form.prefix != 30;
                        ui.add_enabled_ui(can_dhcp, |ui| {
                            ui.checkbox(
                                &mut form.dhcp_server,
                                "Servidor DHCP de NetLab (dnsmasq en el extremo host del veth)",
                            );
                        });
                        ui.add_enabled_ui(can_dhcp && form.dhcp_server, |ui| {
                            ui.checkbox(
                                &mut form.dhcp_client,
                                "El router del laboratorio pide su IP por DHCP al servidor de NetLab",
                            );
                        });
                        ui.label(
                            egui::RichText::new(
                                "Si el servidor DHCP está activo, las VMs del segmento pueden pedir \
                                 IP, puerta de enlace y DNS. Si el cliente DHCP del router está \
                                 desactivado, el router usa la IP estática .2. En topologías con \
                                 switch o VM el DHCP lo pide el sistema invitado.",
                            )
                            .small()
                            .color(palette().muted),
                        );
                        if form.prefix == 30 {
                            form.dhcp_server = false;
                        }
                        if !form.dhcp_server {
                            form.dhcp_client = false;
                        }
                    }
                    UplinkMode::Bridge => {
                        form.nat = false;
                        form.dhcp_server = false;
                        form.dhcp_client = true;
                        ui.label(
                            egui::RichText::new(
                                "En modo puente el laboratorio no tiene subred propia: el router \
                                 netns actúa como cliente DHCP de la red física y las VMs piden \
                                 DHCP directamente en ese segmento. Las IP estáticas se configuran \
                                 dentro de cada invitado.",
                            )
                            .small()
                            .color(palette().muted),
                        );
                    }
                }
                if let Err(err) = uplink_form_request(&form) {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(err).color(palette().err));
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                if has_existing {
                    ui.add_space(4.0);
                    if danger_button(ui, "Desactivar uplink").clicked() {
                        disable_requested = true;
                    }
                }
                let request = uplink_form_request(&form);
                let (enabled, hint) = match &request {
                    Ok(_) => (true, String::new()),
                    Err(err) => (false, err.clone()),
                };
                let action_label = if has_existing {
                    "Reaplicar uplink"
                } else {
                    "Autorizar uplink"
                };
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, action_label, enabled, &hint);
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.uplink_form = form.clone();
        if disable_requested && !cancel {
            if let Some(lab_id) = self.current_lab.clone() {
                self.confirm_action(ConfirmAction::DisableUplink { lab: lab_id });
            }
            self.show_uplink = false;
        } else if submit && !cancel {
            if let Some(lab_id) = self.current_lab.clone() {
                if let Ok(req) = uplink_form_request(&form) {
                    let action_label = if has_existing {
                        "Reaplicar uplink"
                    } else {
                        "Autorizar uplink"
                    };
                    self.spawn_action(action_label, move |c| {
                        let res = c.create_uplink(&lab_id, &req)?;
                        Ok(res
                            .get("detail")
                            .and_then(|v| v.as_str())
                            .unwrap_or("uplink autorizado")
                            .to_string())
                    });
                    self.show_uplink = false;
                }
            }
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

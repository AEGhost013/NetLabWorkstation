//! Vista de red L2: bridges, veth, VLAN, master y uplink.
//!
//! Las filas de bridges e interfaces exponen menús contextuales que reutilizan
//! las mismas acciones y confirmaciones que sus botones. Los helpers de
//! eliminación y cambio de master también los usa la vista «Bajo el capó».

use crate::native::app::*;
use crate::protocol::Iface;
use eframe::egui;

/// Indica si una interfaz se puede eliminar desde la UI (solo veth y VLAN).
fn iface_can_be_deleted(kind: &str) -> bool {
    matches!(kind, "veth" | "vlan")
}

impl NativeApp {
    /// Pide confirmación para eliminar un bridge del laboratorio activo.
    pub(in crate::native) fn confirm_delete_bridge(&mut self, name: &str) {
        if let Some(lab_id) = self.current_lab.clone() {
            self.confirm_action(ConfirmAction::DeleteBridge {
                lab: lab_id,
                name: name.to_string(),
            });
        }
    }

    /// Pide confirmación para eliminar una interfaz veth/VLAN del laboratorio.
    pub(in crate::native) fn confirm_delete_iface(&mut self, name: &str) {
        if let Some(lab_id) = self.current_lab.clone() {
            self.confirm_action(ConfirmAction::DeleteLink {
                lab: lab_id,
                name: name.to_string(),
            });
        }
    }

    /// Aplica un master L2 (o lo quita con `None`) a una interfaz del
    /// laboratorio activo y muestra el resultado como toast.
    pub(in crate::native) fn apply_iface_master(&mut self, iface_name: &str, master: Option<&str>) {
        let Some(lab_id) = self.current_lab.clone() else {
            return;
        };
        let iface_name = iface_name.to_string();
        let master_opt = master.map(str::to_string);
        self.spawn_action("Cambiar master", move |c| {
            c.set_master(&lab_id, &iface_name, master_opt.as_deref())?;
            Ok(match &master_opt {
                Some(m) => format!("{iface_name} -> {m}"),
                None => format!("{iface_name} sin master"),
            })
        });
    }

    /// Menú contextual de un bridge (Red y «Bajo el capó»).
    pub(in crate::native) fn bridge_context_menu(&mut self, ui: &mut egui::Ui, name: &str) {
        if danger_menu_item(
            ui,
            egui_phosphor::regular::TRASH,
            "Eliminar bridge…",
            Some("Supr"),
            true,
        ) {
            self.confirm_delete_bridge(name);
            ui.close();
        }
    }

    /// Menú contextual de una interfaz: master L2 y eliminación si procede.
    /// Usa la selección del ComboBox (`master_edit`) cuando está disponible.
    pub(in crate::native) fn iface_context_menu(&mut self, ui: &mut egui::Ui, iface: &Iface) {
        let is_loopback = iface.name == "lo";
        let current = iface.master.as_deref().unwrap_or("");
        let chosen = self
            .master_edit
            .get(&iface.name)
            .cloned()
            .unwrap_or_else(|| current.to_string());
        if is_loopback {
            menu_item(
                ui,
                egui_phosphor::regular::INFO,
                "Loopback (sin acciones)",
                None,
                false,
            );
            return;
        }
        if !chosen.is_empty()
            && chosen != current
            && menu_item(
                ui,
                egui_phosphor::regular::LINK,
                &format!("Aplicar master {chosen}"),
                None,
                true,
            )
        {
            self.apply_iface_master(&iface.name, Some(&chosen));
            ui.close();
        }
        if !current.is_empty()
            && menu_item(
                ui,
                egui_phosphor::regular::LINK_SIMPLE_HORIZONTAL,
                "Quitar del master",
                None,
                true,
            )
        {
            self.apply_iface_master(&iface.name, None);
            ui.close();
        }
        if iface_can_be_deleted(&iface.kind) {
            ui.separator();
            let label = format!("Eliminar {}…", iface.kind);
            if danger_menu_item(
                ui,
                egui_phosphor::regular::TRASH,
                &label,
                Some("Supr"),
                true,
            ) {
                self.confirm_delete_iface(&iface.name);
                ui.close();
            }
        } else if chosen == current && current.is_empty() {
            menu_item(
                ui,
                egui_phosphor::regular::INFO,
                "Sin acciones disponibles",
                None,
                false,
            );
        }
    }

    pub(in crate::native) fn view_network(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            super::loading_lab(ui);
            return;
        };
        let heading = if lab.lab_type == crate::protocol::LabType::LowLevel {
            "Primitivas L2 (bridges, veth, VLAN)"
        } else {
            "Red del laboratorio"
        };
        ui.horizontal(|ui| {
            ui.heading(heading);
            ui.separator();
            if ui.button("+ Bridge").clicked() {
                self.bridge_name.clear();
                self.show_new_bridge = true;
            }
            if ui.button("+ veth").clicked() {
                self.link_name.clear();
                self.link_peer.clear();
                self.show_new_link = true;
            }
            if ui.button("+ VLAN").clicked() {
                self.vlan_parent = lab
                    .interfaces
                    .first()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.vlan_id = 10;
                self.show_new_vlan = true;
            }
            let has_uplink = lab.logical.uplink.is_some();
            let uplink_button = if has_uplink {
                "Actualizar uplink…"
            } else {
                "Autorizar uplink…"
            };
            if ui.button(uplink_button).clicked() {
                self.uplink_form = UplinkForm::from_info(lab.logical.uplink.as_ref());
                self.show_uplink = true;
            }
            if has_uplink && ui.button("Desactivar uplink").clicked() {
                if let Some(lab_id) = self.current_lab.clone() {
                    self.confirm_action(ConfirmAction::DisableUplink { lab: lab_id });
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(format!("Bridges ({})", lab.bridges.len()));
            if lab.bridges.is_empty() {
                ui.label(
                    egui::RichText::new("Sin bridges en el laboratorio.").color(palette().muted),
                );
            }
            for bridge in &lab.bridges {
                let row = ui.push_id(("bridge-row", &bridge.name), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {}",
                                egui_phosphor::regular::BRIDGE,
                                bridge.name
                            ))
                            .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · puertos: {}",
                                state_label(&bridge.state),
                                if bridge.ports.is_empty() {
                                    "—".to_string()
                                } else {
                                    bridge.ports.join(", ")
                                }
                            ))
                            .color(palette().muted),
                        );
                        if bridge.internal {
                            ui.label(
                                egui::RichText::new("auxiliar")
                                    .small()
                                    .color(palette().warn),
                            );
                        }
                        if ui.small_button("Eliminar").clicked() {
                            self.confirm_delete_bridge(&bridge.name);
                        }
                    });
                });
                row.response
                    .context_menu(|ui| self.bridge_context_menu(ui, &bridge.name));
            }
            ui.separator();
            ui.strong(format!("Interfaces ({})", lab.interfaces.len()));
            egui::Grid::new("ifaces-grid")
                .striped(true)
                .num_columns(7)
                .show(ui, |ui| {
                    ui.strong("Interfaz");
                    ui.strong("Tipo");
                    ui.strong("Estado");
                    ui.strong("Direcciones");
                    ui.strong("MAC");
                    ui.strong("Master L2");
                    ui.strong("Acciones");
                    ui.end_row();
                    for iface in &lab.interfaces {
                        let row = ui.push_id(("iface-row", &iface.name), |ui| {
                            ui.label(&iface.name);
                            ui.label(&iface.kind);
                            ui.label(state_label(&iface.state));
                            ui.label(if iface.addresses.is_empty() {
                                "—".to_string()
                            } else {
                                iface.addresses.join(", ")
                            });
                            ui.label(egui::RichText::new(&iface.mac).size(14.0));
                            let is_loopback = iface.name == "lo";
                            let current = self
                                .master_edit
                                .get(&iface.name)
                                .cloned()
                                .unwrap_or_else(|| iface.master.clone().unwrap_or_default());
                            let mut chosen = current;
                            if is_loopback {
                                ui.label("—");
                            } else {
                                egui::ComboBox::from_id_salt(("master", &iface.name))
                                    .selected_text(if chosen.is_empty() { "—" } else { &chosen })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut chosen, String::new(), "—");
                                        for bridge in &lab.bridges {
                                            ui.selectable_value(
                                                &mut chosen,
                                                bridge.name.clone(),
                                                &bridge.name,
                                            );
                                        }
                                    });
                            }
                            self.master_edit.insert(iface.name.clone(), chosen.clone());
                            ui.horizontal(|ui| {
                                if !is_loopback && ui.small_button("Aplicar master").clicked() {
                                    let master = if chosen.is_empty() {
                                        None
                                    } else {
                                        Some(chosen.as_str())
                                    };
                                    self.apply_iface_master(&iface.name, master);
                                }
                                if iface_can_be_deleted(&iface.kind)
                                    && ui.small_button("Eliminar").clicked()
                                {
                                    self.confirm_delete_iface(&iface.name);
                                }
                            });
                            ui.end_row();
                        });
                        row.response
                            .context_menu(|ui| self.iface_context_menu(ui, iface));
                    }
                });
            ui.separator();
            ui.strong("Estadísticas de tráfico");
            for iface in &lab.interfaces {
                if iface.rx_bytes > 0 || iface.tx_bytes > 0 {
                    ui.label(format!(
                        "{}: RX {} · TX {}",
                        iface.name,
                        fmt_bytes(iface.rx_bytes),
                        fmt_bytes(iface.tx_bytes)
                    ));
                }
            }
            if let Some(uplink) = &lab.logical.uplink {
                ui.separator();
                ui.strong("Uplink autorizado");
                for line in uplink_lines(uplink) {
                    ui.label(line);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_veth_y_vlan_se_pueden_eliminar_desde_la_red() {
        assert!(iface_can_be_deleted("veth"));
        assert!(iface_can_be_deleted("vlan"));
        assert!(!iface_can_be_deleted("loopback"));
        assert!(!iface_can_be_deleted("bridge"));
        assert!(!iface_can_be_deleted("tap"));
        assert!(!iface_can_be_deleted("ethernet"));
    }
}

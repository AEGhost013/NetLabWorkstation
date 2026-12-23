//! Vista de red L2: bridges, veth, VLAN, master y uplink.
//!
//! Muestra el estado de capa 2 del laboratorio seleccionado: resumen de
//! bridges e interfaces, tabla de interfaces (tipo, estado, direcciones, MAC y
//! master L2), estadísticas de tráfico RX/TX y, si existe, el uplink
//! autorizado. Permite abrir los formularios de creación de bridge, veth, VLAN
//! y uplink, eliminar bridges/interfaces y cambiar el master L2 de una
//! interfaz. La búsqueda local filtra bridges e interfaces por nombre o tipo.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Red del laboratorio».
    pub(in crate::native) fn view_network(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        theme::page_header(
            ui,
            "Red del laboratorio",
            "Bridges, interfaces, VLAN 802.1Q y uplink autorizado",
            |ui| {
                if theme::secondary_button(ui, "+ veth", true)
                    .on_hover_text("Crear un par veth dentro del netns")
                    .clicked()
                {
                    self.link_name.clear();
                    self.link_peer.clear();
                    self.show_new_link = true;
                }
                if theme::secondary_button(ui, "+ VLAN", true)
                    .on_hover_text("Crear una subinterfaz VLAN 802.1Q")
                    .clicked()
                {
                    self.vlan_parent = lab
                        .interfaces
                        .first()
                        .map(|i| i.name.clone())
                        .unwrap_or_default();
                    self.vlan_id = 10;
                    self.show_new_vlan = true;
                }
                if theme::primary_button(ui, "+ Bridge", true).clicked() {
                    self.bridge_name.clear();
                    self.show_new_bridge = true;
                }
                if theme::secondary_button(ui, "Uplink autorizado…", true)
                    .on_hover_text(
                        "Autorizar salida a una interfaz del host (requiere confirmación)",
                    )
                    .clicked()
                {
                    self.uplink_form.host_if = lab
                        .logical
                        .uplink
                        .as_ref()
                        .map(|u| u.host_if.clone())
                        .unwrap_or_default();
                    self.show_uplink = true;
                }
            },
        );

        let vlan_count = lab.interfaces.iter().filter(|i| i.kind == "vlan").count();
        let up_count = lab.interfaces.iter().filter(|i| i.state == "up").count();
        ui.horizontal_wrapped(|ui| {
            theme::stat_card(ui, "Bridges", &lab.bridges.len().to_string(), INFO_COLOR);
            theme::stat_card(ui, "Interfaces", &lab.interfaces.len().to_string(), TEXT);
            theme::stat_card(ui, "Activas", &up_count.to_string(), OK_COLOR);
            theme::stat_card(ui, "VLAN", &vlan_count.to_string(), theme::NODE_ROUTER);
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            theme::search_box(
                ui,
                "iface-filter",
                &mut self.iface_filter,
                "bridges e interfaces",
                260.0,
            );
            ui.label(
                egui::RichText::new("El filtro afecta a bridges, interfaces y tráfico")
                    .color(FAINT)
                    .size(11.5),
            );
        });
        let filter = self.iface_filter.trim().to_lowercase();

        egui::ScrollArea::vertical()
            .id_salt("network-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // --- Bridges ---
                theme::section_title(ui, &format!("Bridges ({})", lab.bridges.len()));
                ui.add_space(4.0);
                let bridges: Vec<_> = lab
                    .bridges
                    .iter()
                    .filter(|b| {
                        filter.is_empty()
                            || b.name.to_lowercase().contains(&filter)
                            || b.ports.iter().any(|p| p.to_lowercase().contains(&filter))
                    })
                    .collect();
                if lab.bridges.is_empty() {
                    theme::empty_state(
                        ui,
                        "◇",
                        "Sin bridges en el laboratorio",
                        "Crea un bridge para conectar VMs, veth y VLAN.",
                    );
                } else if bridges.is_empty() {
                    ui.label(
                        egui::RichText::new("Ningún bridge coincide con el filtro.").color(MUTED),
                    );
                } else {
                    for bridge in bridges {
                        theme::card(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(&bridge.name).strong().color(TEXT));
                                theme::state_badge(ui, &bridge.state);
                                if bridge.internal {
                                    theme::badge(ui, "auxiliar", WARN_COLOR);
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Puertos: {}",
                                        if bridge.ports.is_empty() {
                                            "—".to_string()
                                        } else {
                                            bridge.ports.join(", ")
                                        }
                                    ))
                                    .color(MUTED)
                                    .size(12.5),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if theme::danger_button(ui, "Eliminar", true)
                                            .on_hover_text("Eliminar el bridge del netns")
                                            .clicked()
                                        {
                                            if let Some(lab_id) = self.current_lab.clone() {
                                                self.confirm_action(ConfirmAction::DeleteBridge {
                                                    lab: lab_id,
                                                    name: bridge.name.clone(),
                                                });
                                            }
                                        }
                                    },
                                );
                            });
                        });
                        ui.add_space(6.0);
                    }
                }

                ui.add_space(8.0);
                theme::section_title(ui, &format!("Interfaces ({})", lab.interfaces.len()));
                ui.add_space(4.0);
                let ifaces: Vec<_> = lab
                    .interfaces
                    .iter()
                    .filter(|i| {
                        filter.is_empty()
                            || i.name.to_lowercase().contains(&filter)
                            || i.kind.to_lowercase().contains(&filter)
                            || i.mac.to_lowercase().contains(&filter)
                            || i.addresses
                                .iter()
                                .any(|a| a.to_lowercase().contains(&filter))
                    })
                    .collect();
                if lab.interfaces.is_empty() {
                    ui.label(
                        egui::RichText::new("Sin interfaces en el netns todavía.").color(MUTED),
                    );
                } else if ifaces.is_empty() {
                    ui.label(
                        egui::RichText::new("Ninguna interfaz coincide con el filtro.")
                            .color(MUTED),
                    );
                } else {
                    theme::card(ui, |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("ifaces-hscroll")
                            .show(ui, |ui| {
                                egui::Grid::new("ifaces-grid")
                                    .striped(true)
                                    .num_columns(7)
                                    .spacing(egui::vec2(14.0, 8.0))
                                    .show(ui, |ui| {
                                        for header in [
                                            "Interfaz",
                                            "Tipo",
                                            "Estado",
                                            "Direcciones",
                                            "MAC",
                                            "Master L2",
                                            "Acciones",
                                        ] {
                                            ui.label(
                                                egui::RichText::new(header)
                                                    .strong()
                                                    .size(12.0)
                                                    .color(MUTED),
                                            );
                                        }
                                        ui.end_row();
                                        for iface in ifaces {
                                            ui.label(
                                                egui::RichText::new(&iface.name)
                                                    .color(TEXT)
                                                    .monospace(),
                                            );
                                            theme::badge(ui, &iface.kind, INFO_COLOR);
                                            theme::state_badge(ui, &iface.state);
                                            ui.label(if iface.addresses.is_empty() {
                                                egui::RichText::new("—").color(FAINT)
                                            } else {
                                                egui::RichText::new(iface.addresses.join(", "))
                                                    .color(TEXT)
                                            });
                                            ui.label(
                                                egui::RichText::new(&iface.mac)
                                                    .small()
                                                    .color(MUTED),
                                            );
                                            let current = self
                                                .master_edit
                                                .get(&iface.name)
                                                .cloned()
                                                .unwrap_or_else(|| {
                                                    iface.master.clone().unwrap_or_default()
                                                });
                                            let mut chosen = current;
                                            egui::ComboBox::from_id_salt(("master", &iface.name))
                                                .selected_text(if chosen.is_empty() {
                                                    "—"
                                                } else {
                                                    &chosen
                                                })
                                                .show_ui(ui, |ui| {
                                                    ui.selectable_value(
                                                        &mut chosen,
                                                        String::new(),
                                                        "—",
                                                    );
                                                    for bridge in &lab.bridges {
                                                        ui.selectable_value(
                                                            &mut chosen,
                                                            bridge.name.clone(),
                                                            &bridge.name,
                                                        );
                                                    }
                                                });
                                            self.master_edit
                                                .insert(iface.name.clone(), chosen.clone());
                                            ui.horizontal(|ui| {
                                                if theme::secondary_button(
                                                    ui,
                                                    "Aplicar master",
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(lab_id) = self.current_lab.clone() {
                                                        let iface_name = iface.name.clone();
                                                        let master = if chosen.is_empty() {
                                                            None
                                                        } else {
                                                            Some(chosen.clone())
                                                        };
                                                        self.spawn_action(
                                                            "Cambiar master",
                                                            move |c| {
                                                                c.set_master(
                                                                    &lab_id,
                                                                    &iface_name,
                                                                    master.as_deref(),
                                                                )?;
                                                                Ok(format!(
                                                                    "{} -> {}",
                                                                    iface_name, chosen
                                                                ))
                                                            },
                                                        );
                                                    }
                                                }
                                                if matches!(iface.kind.as_str(), "veth" | "vlan")
                                                    && theme::danger_button(ui, "Eliminar", true)
                                                        .clicked()
                                                {
                                                    if let Some(lab_id) = self.current_lab.clone() {
                                                        self.confirm_action(
                                                            ConfirmAction::DeleteLink {
                                                                lab: lab_id,
                                                                name: iface.name.clone(),
                                                            },
                                                        );
                                                    }
                                                }
                                            });
                                            ui.end_row();
                                        }
                                    });
                            });
                    });
                }

                // --- Tráfico ---
                let traffic: Vec<_> = lab
                    .interfaces
                    .iter()
                    .filter(|i| {
                        (i.rx_bytes > 0 || i.tx_bytes > 0)
                            && (filter.is_empty() || i.name.to_lowercase().contains(&filter))
                    })
                    .collect();
                if !traffic.is_empty() {
                    ui.add_space(10.0);
                    theme::section_title(ui, "Estadísticas de tráfico");
                    ui.add_space(4.0);
                    let max = traffic
                        .iter()
                        .map(|i| i.rx_bytes.max(i.tx_bytes))
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    theme::card(ui, |ui| {
                        for iface in traffic {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&iface.name)
                                        .monospace()
                                        .color(TEXT)
                                        .size(12.5),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "RX {} · TX {}",
                                        fmt_bytes(iface.rx_bytes),
                                        fmt_bytes(iface.tx_bytes)
                                    ))
                                    .color(MUTED)
                                    .size(12.0),
                                );
                                ui.add(
                                    egui::ProgressBar::new(iface.rx_bytes as f32 / max as f32)
                                        .desired_width(140.0)
                                        .fill(OK_COLOR)
                                        .desired_height(6.0),
                                )
                                .on_hover_text("Tráfico recibido (RX) relativo al máximo");
                                ui.add(
                                    egui::ProgressBar::new(iface.tx_bytes as f32 / max as f32)
                                        .desired_width(140.0)
                                        .fill(INFO_COLOR)
                                        .desired_height(6.0),
                                )
                                .on_hover_text("Tráfico transmitido (TX) relativo al máximo");
                            });
                        }
                    });
                }

                // --- Uplink ---
                if let Some(uplink) = &lab.logical.uplink {
                    ui.add_space(10.0);
                    theme::section_title(ui, "Uplink autorizado");
                    ui.add_space(4.0);
                    theme::card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            theme::badge(ui, &format!("host_if {}", uplink.host_if), INFO_COLOR);
                            theme::badge(
                                ui,
                                if uplink.nat {
                                    "NAT activo"
                                } else {
                                    "NAT desactivado"
                                },
                                if uplink.nat { OK_COLOR } else { MUTED },
                            );
                        });
                        ui.add_space(4.0);
                        theme::kv_row(ui, "IP host", &uplink.host_ip);
                        theme::kv_row(ui, "IP laboratorio", &uplink.lab_ip);
                        theme::kv_row(ui, "Subred", &uplink.subnet);
                    });
                }
            });
    }
}

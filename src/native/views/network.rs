//! Vista de red L2: bridges, veth, VLAN, master y uplink.
//!
//! Muestra el estado de capa 2 del laboratorio seleccionado: bridges con sus
//! puertos, tabla de interfaces (tipo, estado, direcciones, MAC y master L2),
//! estadísticas de tráfico RX/TX y, si existe, el uplink autorizado. Permite
//! abrir los formularios de creación de bridge, veth, VLAN y uplink, eliminar
//! bridges/interfaces y cambiar el master L2 de una interfaz.

use crate::native::app::*;
use eframe::egui;

impl NativeApp {
    /// Dibuja la vista «Red del laboratorio».
    ///
    /// Trabaja sobre una copia clonada de `self.lab_state` (para no mantener
    /// prestado `self` durante el dibujo y las acciones). Si no hay laboratorio
    /// activo, no dibuja nada.
    pub(in crate::native) fn view_network(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        // Cabecera con botones para abrir cada formulario de creación. Cada
        // botón reinicializa el formulario y activa su bandera `show_*`, que
        // es la que hace que el diálogo correspondiente se pinte.
        ui.horizontal(|ui| {
            ui.heading("Red del laboratorio");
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
                // Padre por defecto: primera interfaz del lab, si existe.
                self.vlan_parent = lab
                    .interfaces
                    .first()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                self.vlan_id = 10;
                self.show_new_vlan = true;
            }
            if ui.button("Uplink autorizado…").clicked() {
                // Prellena el host interface si ya había un uplink definido.
                self.uplink_form.host_if = lab
                    .logical
                    .uplink
                    .as_ref()
                    .map(|u| u.host_if.clone())
                    .unwrap_or_default();
                self.show_uplink = true;
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(format!("Bridges ({})", lab.bridges.len()));
            if lab.bridges.is_empty() {
                ui.label(egui::RichText::new("Sin bridges en el laboratorio.").color(MUTED));
            }
            for bridge in &lab.bridges {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("■ {}", bridge.name)).strong());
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
                        .color(MUTED),
                    );
                    if bridge.internal {
                        ui.label(egui::RichText::new("auxiliar").small().color(WARN_COLOR));
                    }
                    if ui.small_button("Eliminar").clicked() {
                        if let Some(lab_id) = self.current_lab.clone() {
                            self.confirm_action(ConfirmAction::DeleteBridge {
                                lab: lab_id,
                                name: bridge.name.clone(),
                            });
                        }
                    }
                });
            }
            ui.separator();
            ui.strong(format!("Interfaces ({})", lab.interfaces.len()));
            // Tabla de interfaces: la primera fila es la cabecera y cada
            // interfaz ocupa una fila terminada con `ui.end_row()`.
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
                        ui.label(&iface.name);
                        ui.label(&iface.kind);
                        ui.label(state_label(&iface.state));
                        ui.label(if iface.addresses.is_empty() {
                            "—".to_string()
                        } else {
                            iface.addresses.join(", ")
                        });
                        ui.label(egui::RichText::new(&iface.mac).small());
                        // Selección de master L2: se lee el valor guardado en el
                        // formulario; si no hay, se usa el master actual de la
                        // interfaz (`Option` -> `String` vacío significa «sin
                        // master»). El desplegable modifica `chosen` prestado
                        // mutuamente (`&mut`) y luego se guarda de vuelta.
                        let current = self
                            .master_edit
                            .get(&iface.name)
                            .cloned()
                            .unwrap_or_else(|| iface.master.clone().unwrap_or_default());
                        let mut chosen = current;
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
                        self.master_edit.insert(iface.name.clone(), chosen.clone());
                        ui.horizontal(|ui| {
                            if ui.small_button("Aplicar master").clicked() {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    let iface_name = iface.name.clone();
                                    // La API espera `Option<&str>`: `None` quita el
                                    // master y `Some(nombre)` lo asigna.
                                    let master = if chosen.is_empty() {
                                        None
                                    } else {
                                        Some(chosen.clone())
                                    };
                                    self.spawn_action("Cambiar master", move |c| {
                                        c.set_master(&lab_id, &iface_name, master.as_deref())?;
                                        Ok(format!("{} -> {}", iface_name, chosen))
                                    });
                                }
                            }
                            // `matches!` comprueba si el tipo es veth o vlan; solo
                            // esas interfaces se pueden eliminar desde aquí.
                            if matches!(iface.kind.as_str(), "veth" | "vlan")
                                && ui.small_button("Eliminar").clicked()
                            {
                                if let Some(lab_id) = self.current_lab.clone() {
                                    self.confirm_action(ConfirmAction::DeleteLink {
                                        lab: lab_id,
                                        name: iface.name.clone(),
                                    });
                                }
                            }
                        });
                        ui.end_row();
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
            // Uplink solo se muestra si el laboratorio tiene uno autorizado.
            if let Some(uplink) = &lab.logical.uplink {
                ui.separator();
                ui.strong("Uplink autorizado");
                ui.label(format!(
                    "host_if {} · IP host {} · IP lab {} · subred {} · NAT {}",
                    uplink.host_if,
                    uplink.host_ip,
                    uplink.lab_ip,
                    uplink.subnet,
                    if uplink.nat { "sí" } else { "no" }
                ));
            }
        });
    }
}

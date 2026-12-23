//! Diálogos de uplink y primitivas L2 (bridges, veth, VLAN).
//!
//! - `dialog_uplink`: autoriza el uplink del laboratorio hacia una interfaz
//!   del host (acción privilegiada mediante el helper root).
//! - `dialog_l2`: agrupa tres modales independientes (nuevo bridge, nuevo
//!   enlace veth y nueva VLAN 802.1Q), cada uno con su bandera `show_*`.

use super::forms::*;
use super::*;
use eframe::egui;

impl NativeApp {
    /// Pinta el diálogo «Autorizar uplink» si `show_uplink` está activo.
    ///
    /// El uplink es la única operación que sale del netns y toca la red del
    /// host, por eso el texto avisa de que requiere confirmación explícita.
    /// Al aceptar se llama a `create_uplink` en segundo plano.
    pub(super) fn dialog_uplink(&mut self, ctx: &egui::Context) {
        if !self.show_uplink {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut form = self.uplink_form.clone();
        egui::Window::new("Autorizar uplink")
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
                // Opciones L2 y NAT son mutuamente excluyentes en la lógica
                // del backend; aquí solo se recogen las casillas.
                ui.checkbox(
                    &mut form.l2,
                    "Modo L2 (sin IP ni ruta en el netns; cable al nodo Internet)",
                );
                ui.checkbox(&mut form.nat, "NAT (solo modo L3)");
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui.button("Autorizar uplink").clicked() {
                        submit = true;
                    }
                });
            });
        self.uplink_form = form.clone();
        if submit {
            if let Some(lab_id) = self.current_lab.clone() {
                // Se copian los valores antes del cierre `move` para no
                // prestar `form` dentro del hilo.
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
        } else if !open {
            self.show_uplink = false;
        }
    }

    /// Pinta los tres modales L2 activos: nuevo bridge, nuevo veth y nueva VLAN.
    ///
    /// Cada bloque comprueba su propia bandera `show_new_*`, edita una copia
    /// local del nombre/datos y lanza la acción correspondiente al confirmar.
    pub(super) fn dialog_l2(&mut self, ctx: &egui::Context) {
        if self.show_new_bridge {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut name = self.bridge_name.clone();
            egui::Window::new("Nuevo bridge")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Nombre del bridge");
                    ui.text_edit_singleline(&mut name);
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Crear"))
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            self.bridge_name = name.clone();
            if submit && !name.trim().is_empty() {
                // Si no hay laboratorio seleccionado se cierra igualmente sin
                // crear nada (el backend validaría el lab de todos modos).
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    self.spawn_action("Crear bridge", move |c| {
                        c.add_bridge(&lab_id, &n)?;
                        Ok(n)
                    });
                }
                self.show_new_bridge = false;
            } else if !open {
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
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(
                                !name.trim().is_empty() && !peer.trim().is_empty(),
                                egui::Button::new("Crear"),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            // Ambos extremos del veth son obligatorios para habilitar «Crear».
            self.link_name = name.clone();
            self.link_peer = peer.clone();
            if submit && !name.trim().is_empty() && !peer.trim().is_empty() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let n = name.trim().to_string();
                    let p = peer.trim().to_string();
                    self.spawn_action("Crear veth", move |c| {
                        c.add_link(&lab_id, &n, &p)?;
                        Ok(format!("{n} ↔ {p}"))
                    });
                }
                self.show_new_link = false;
            } else if !open {
                self.show_new_link = false;
            }
        }
        if self.show_new_vlan {
            let mut open = true;
            let mut cancel = false;
            let mut submit = false;
            let mut parent = self.vlan_parent.clone();
            let mut id = self.vlan_id;
            // Interfaces del laboratorio actual como posibles padres de la VLAN.
            let parents: Vec<String> = self
                .lab_state
                .as_ref()
                .map(|l| l.interfaces.iter().map(|i| i.name.clone()).collect())
                .unwrap_or_default();
            egui::Window::new("Nueva VLAN 802.1Q")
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
                        // Rango válido de VLAN 802.1Q: 1..=4094.
                        ui.add(egui::DragValue::new(&mut id).range(1..=4094));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(!parent.is_empty(), egui::Button::new("Crear"))
                            .clicked()
                        {
                            submit = true;
                        }
                    });
                });
            self.vlan_parent = parent.clone();
            self.vlan_id = id;
            if submit && !parent.is_empty() {
                if let Some(lab_id) = self.current_lab.clone() {
                    let p = parent.clone();
                    // `id` es u32 en el formulario; se convierte a u16 para el
                    // protocolo (el rango 1..=4094 ya lo garantiza).
                    self.spawn_action("Crear VLAN", move |c| {
                        c.add_vlan(&lab_id, &p, id as u16)?;
                        Ok(format!("{p}.{id}"))
                    });
                }
                self.show_new_vlan = false;
            } else if !open {
                self.show_new_vlan = false;
            }
        }
    }
}

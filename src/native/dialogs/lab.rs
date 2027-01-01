//! Alta de laboratorio con selector de tipo (alto nivel, bajo nivel, realista).

use super::*;
use crate::native::app::LAB_TYPE_CARDS;
use crate::protocol::LabType;
use eframe::egui;

impl NativeApp {
    /// Diálogo «Nuevo laboratorio»: nombre y tarjetas comparativas del tipo.
    pub(super) fn dialog_new_lab(&mut self, ctx: &egui::Context) {
        if !self.show_new_lab {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut submit = false;
        let mut name = self.new_lab_name.clone();
        let mut lab_type = self.new_lab_type;
        let name_id = egui::Id::unique("new-lab-name");
        egui::Window::new("Nuevo laboratorio")
            .movable(true)
            .collapsible(false)
            .resizable(false)
            .default_width(740.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Nombre del laboratorio");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .id(name_id)
                        .desired_width(360.0)
                        .hint_text("Prácticas de enrutamiento"),
                );
                if !response.has_focus() && ui.memory(|m| m.focused().is_none()) {
                    response.request_focus();
                }
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if escape_pressed(ui) {
                    cancel = true;
                }
                ui.add_space(SPACE_SM);

                let validation = crate::validate::validate_lab_name(&name);
                let can_create = validation.is_ok();
                if name.trim().is_empty() {
                    ui.label(
                        egui::RichText::new("Escribe un nombre para poder crear el laboratorio.")
                            .small()
                            .color(palette().muted),
                    );
                } else if let Err(err) = &validation {
                    ui.label(
                        egui::RichText::new(format!("Nombre inválido: {err}."))
                            .small()
                            .color(palette().err),
                    );
                }
                ui.add_space(SPACE_SM);
                ui.strong("Tipo de laboratorio");
                ui.label(
                    egui::RichText::new(
                        "Elige cómo quieres trabajar: la terminología y las herramientas de la interfaz se adaptan al tipo.",
                    )
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(SPACE_XS);

                if ui.available_width() >= 680.0 {
                    ui.columns(LAB_TYPE_CARDS.len(), |columns| {
                        for (column, card) in columns.iter_mut().zip(LAB_TYPE_CARDS) {
                            if lab_type_card(column, card, lab_type == card.lab_type) {
                                lab_type = card.lab_type;
                            }
                        }
                    });
                } else {
                    for card in LAB_TYPE_CARDS {
                        if lab_type_card(ui, card, lab_type == card.lab_type) {
                            lab_type = card.lab_type;
                        }
                        ui.add_space(SPACE_XS);
                    }
                }
                ui.add_space(SPACE_SM);
                ui.label(
                    egui::RichText::new(match lab_type {
                        LabType::HighLevel => {
                            "Alto nivel: la topología habla de equipos, puertos y enlaces; «Bajo el capó» queda como inspección técnica."
                        }
                        LabType::LowLevel => {
                            "Bajo nivel: la topología muestra directamente VMs QEMU, bridges, veth, taps, VLAN y netns."
                        }
                        LabType::Realistic => {
                            "Realista: activa las herramientas de plano 2D, catálogo de cables y panel de costos."
                        }
                    })
                    .small()
                    .color(palette().muted),
                );
                ui.add_space(SPACE_SM);

                let hint = validation
                    .as_ref()
                    .err()
                    .map(|err| err.to_string())
                    .unwrap_or_default();
                let (footer_cancel, footer_submit) =
                    dialog_actions_enabled(ui, "Crear", can_create, &hint);
                cancel |= footer_cancel;
                submit |= footer_submit;
            });
        self.new_lab_name = name.clone();
        self.new_lab_type = lab_type;
        if submit && crate::validate::validate_lab_name(&name).is_ok() {
            let n = name.trim().to_string();
            self.spawn_action("Crear laboratorio", move |c| {
                let lab = if lab_type == LabType::HighLevel {
                    c.create_lab(&n)?
                } else {
                    c.create_lab_with_type(&n, lab_type)?
                };
                Ok(format!("{} · {}", lab.name, lab.id))
            });
            self.refresh_labs();
            self.show_new_lab = false;
            self.new_lab_name.clear();
            self.new_lab_type = LabType::HighLevel;
        } else if !open || cancel {
            self.show_new_lab = false;
        }
    }
}

/// Dibuja una tarjeta de tipo de laboratorio y devuelve `true` si se pulsa.
fn lab_type_card(ui: &mut egui::Ui, card: crate::native::app::LabTypeCard, selected: bool) -> bool {
    let stroke = if selected {
        egui::Stroke::new(2.0, palette().accent)
    } else {
        egui::Stroke::new(1.0, palette().border)
    };
    let response = ui
        .scope(|ui| {
            egui::Frame::new()
                .fill(palette().panel_fill)
                .stroke(stroke)
                .corner_radius(egui::CornerRadius::same(RADIUS_SM))
                .inner_margin(egui::Margin::same(SPACE_SM as i8))
                .show(ui, |ui| {
                    ui.set_min_height(156.0);
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(card.icon)
                                .size(20.0)
                                .color(if selected {
                                    palette().accent
                                } else {
                                    palette().muted
                                }),
                        );
                        ui.label(egui::RichText::new(card.title).strong());
                        if selected {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(egui_phosphor::regular::CHECK_CIRCLE)
                                            .color(palette().accent),
                                    );
                                },
                            );
                        }
                    });
                    ui.add_space(SPACE_XS);
                    ui.label(egui::RichText::new(card.summary).small());
                    ui.add_space(SPACE_XS);
                    for bullet in card.bullets {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {bullet}",
                                egui_phosphor::regular::DOT
                            ))
                            .small()
                            .color(palette().muted),
                        );
                    }
                });
        })
        .response;
    let response = response.interact(egui::Sense::click());
    let clicked = response.clicked();
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

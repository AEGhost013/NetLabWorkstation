//! Vista de terminal: shell del lab/host, routers, serial de VMs y VNC.
//!
//! Ofrece accesos directos para abrir:
//! - el shell del propio laboratorio (dentro de su netns),
//! - el shell del HOST (fuera del aislamiento), con confirmación explícita,
//! - consolas de los routers netns del laboratorio,
//! - consolas seriales de las VMs en marcha,
//! - pantallas VNC de las VMs que lo permitan.
//!
//! Debajo se dibuja la terminal VT/ANSI básica del cliente nativo. El emulador
//! (`TermEmu`) vive detrás de un `Arc<Mutex<…>>` porque lo comparten el hilo
//! que recibe los datos del WebSocket y el hilo de dibujo de egui; el `Mutex`
//! garantiza que solo uno lo use a la vez y `Arc` permite tener varias copias
//! del puntero con contador de referencias.

use crate::native::app::*;
use crate::native::term_emu::TermEmu;
use crate::native::terminal::key_to_terminal_bytes;
use crate::protocol::*;
use eframe::egui::{self, Color32};
use std::sync::{Arc, Mutex};

/// Color de fondo de la terminal.
const TERM_BG: Color32 = theme::INPUT_BG;
/// Color de texto por defecto cuando la celda no fija un color de primer plano.
const TERM_FG: Color32 = theme::TEXT;
/// Tamaño de fuente monoespaciada en puntos lógicos.
const TERM_FONT_SIZE: f32 = 13.0;
/// Ancho aproximado de una celda de carácter (alineación de la rejilla).
const CELL_W: f32 = 8.4;
/// Alto aproximado de una celda de carácter.
const CELL_H: f32 = 17.0;

impl NativeApp {
    /// Dibuja la vista «Terminales».
    ///
    /// Si hay una pantalla VNC abierta, esta ocupa toda la vista y se vuelve
    /// al selector al cerrarla. Si no, muestra los botones para abrir shells y
    /// consolas, y la terminal activa (si hay alguna) con sus botones de
    /// control de teclado.
    pub(in crate::native) fn view_terminal(&mut self, ui: &mut egui::Ui) {
        let Some(lab) = self.lab_state.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        // Si hay una pantalla VNC abierta ocupa la vista; al cerrarla se vuelve
        // al selector de terminales.
        if self.vnc.is_some() && self.view_vnc(ui) {
            return;
        }
        theme::page_header(
            ui,
            "Terminales",
            "Shell del laboratorio, routers netns, consolas seriales y VNC",
            |ui| {
                let routers = lab
                    .logical
                    .nodes
                    .iter()
                    .filter(|n| n.backend == NodeBackend::Netns)
                    .count();
                let running = lab.vms.iter().filter(|v| v.state == "running").count();
                theme::badge(
                    ui,
                    &format!("{} router(es) netns", routers),
                    theme::NODE_ROUTER,
                );
                theme::badge(ui, &format!("{} VM(s) en marcha", running), theme::OK_COLOR);
            },
        );

        egui::ScrollArea::vertical()
            .id_salt("terminal-view-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // --- Abrir sesiones ---
                theme::card(ui, |ui| {
                    theme::section_title(ui, "Abrir sesión");
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::primary_button(ui, "Shell del laboratorio", true)
                            .on_hover_text(
                                "Abre una shell dentro del netns aislado del laboratorio",
                            )
                            .clicked()
                        {
                            self.open_lab_shell(&ctx);
                        }
                        ui.separator();
                        // Abrir un shell del host rompe el aislamiento; exige marcar la
                        // casilla antes de habilitar el botón (`add_enabled`).
                        ui.checkbox(
                            &mut self.host_confirm,
                            "Confirmo abrir shell del HOST (fuera del aislamiento)",
                        )
                        .on_hover_text(
                            "El shell del host no está aislado; úsalo solo para diagnóstico",
                        );
                        if theme::danger_button(ui, "Shell del host", self.host_confirm)
                            .on_hover_text("Requiere marcar la confirmación anterior")
                            .clicked()
                        {
                            self.open_host_shell(&ctx);
                        }
                    });

                    // Routers netns y VMs en marcha. Se recogen sus nombres en
                    // vectores propios para no prestar `lab` mientras se llama a
                    // `open_router_shell`/`open_vm_serial_ws`.
                    let routers: Vec<String> = lab
                        .logical
                        .nodes
                        .iter()
                        .filter(|n| n.backend == NodeBackend::Netns)
                        .map(|n| n.ref_name.clone())
                        .collect();
                    if !routers.is_empty() {
                        ui.add_space(6.0);
                        theme::section_title(ui, "Routers netns");
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            for router in routers {
                                if theme::secondary_button(ui, &format!("Shell {router}"), true)
                                    .clicked()
                                {
                                    self.open_router_shell(&ctx, &router);
                                }
                            }
                        });
                    }
                    let running: Vec<String> = lab
                        .vms
                        .iter()
                        .filter(|v| v.state == "running")
                        .map(|v| v.name.clone())
                        .collect();
                    if !running.is_empty() {
                        ui.add_space(6.0);
                        theme::section_title(ui, "Consolas seriales de VMs");
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            for vm in running {
                                if theme::secondary_button(ui, &format!("Serial {vm}"), true)
                                    .clicked()
                                {
                                    self.open_vm_serial_ws(&ctx, &vm);
                                }
                            }
                        });
                    }
                });
                ui.add_space(8.0);

                // Si no hay terminal abierta (`None`), se explica cómo abrir una. Si
                // hay, se extraen copias de título, señal de vida y pantalla compartida.
                // `alive` es un `AtomicBool` leído con orden `Relaxed` (basta para un
                // indicador visual); `Arc::clone` comparte la pantalla sin copiarla.
                let Some((title, alive, screen)) = self.terminal.as_ref().map(|t| {
                    (
                        t.title.clone(),
                        t.alive.load(std::sync::atomic::Ordering::Relaxed),
                        Arc::clone(&t.screen),
                    )
                }) else {
                    theme::empty_state(
                        ui,
                        "▸",
                        "Ninguna terminal abierta",
                        "Abre un shell o una consola serial. La pantalla emula VT/ANSI básico \
                         (colores, cursor, pantalla alternativa) y el teclado se envía al PTY. \
                         Para pantalla gráfica usa VNC desde Máquinas o Bajo el capó.",
                    );
                    return;
                };

                theme::card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(&title)
                                .size(15.0)
                                .strong()
                                .color(theme::TEXT),
                        );
                        theme::badge(
                            ui,
                            if alive { "conectada" } else { "cerrada" },
                            if alive { theme::OK_COLOR } else { theme::MUTED },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::danger_button(ui, "Cerrar", true).clicked() {
                                self.close_terminal();
                            }
                            if theme::secondary_button(ui, "Limpiar", true).clicked() {
                                if let Ok(mut guard) = screen.lock() {
                                    guard.reset();
                                }
                            }
                        });
                    });
                });
                ui.add_space(4.0);
                // Se reserva espacio para la barra de teclas inferior y se limita la
                // altura del área de salida a lo que quede disponible (mínimo 160 px).
                let footer_height = 46.0;
                let term_height = (ui.available_height() - footer_height).max(160.0);
                // Aquí se acumulan los bytes que el usuario teclea durante este frame;
                // se envían al PTY justo después de dibujar.
                let mut typed: Vec<u8> = Vec::new();
                egui::Frame::new()
                    .fill(TERM_BG)
                    .stroke(egui::Stroke::new(1.0, theme::BORDER))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        egui::ScrollArea::both()
                            .id_salt("terminal-output")
                            .max_height(term_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                typed = draw_terminal(ui, &screen);
                            });
                    });
                // Envía lo tecleado por el canal de entrada de la terminal. Si la
                // sesión está cerrada se descarta; `let _ = ...` ignora un posible
                // error de envío (canal cerrado).
                if !typed.is_empty() {
                    if let Some(term) = &self.terminal {
                        if term.alive.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = term
                                .input
                                .send(TermCmd::Data(String::from_utf8_lossy(&typed).into_owned()));
                        }
                    }
                }
                // Botones con secuencias de control habituales (Ctrl+C = 0x03, etc.)
                // para pantallas táctiles o cuando el teclado no las envía.
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (label, seq, hint) in [
                        ("Ctrl+C", "\x03", "Interrumpe el proceso en primer plano"),
                        ("Ctrl+D", "\x04", "Envía EOF"),
                        ("Ctrl+L", "\x0c", "Limpia la pantalla"),
                        ("Tab", "\t", "Autocompletar"),
                        ("Esc", "\x1b", "Tecla Escape"),
                    ] {
                        if theme::secondary_button(ui, label, true)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.send_terminal(seq);
                        }
                    }
                    ui.label(
                        egui::RichText::new(
                            "Haz clic en la pantalla y escribe; las teclas van directas al PTY.",
                        )
                        .color(theme::FAINT)
                        .small(),
                    );
                });
                if !alive {
                    ui.add_space(4.0);
                    theme::warn_banner(ui, "La sesión WebSocket está cerrada.");
                }
            });
    }
}

/// Dibuja la rejilla de la terminal, captura teclado si tiene foco y devuelve
/// los bytes que deben enviarse al PTY.
///
/// `screen` es la pantalla compartida (`Arc<Mutex<TermEmu>>`). Se bloquea el
/// mutex mientras se leen las celdas y se dibujan; si el mutex está envenenado
/// (`lock()` devuelve `Err`) se devuelve un vector vacío sin dibujar.
///
/// El dibujo se hace con el `painter` de egui (dibujo inmediato): primero el
/// fondo de cada celda con color, luego las ejecuciones de caracteres del
/// mismo estilo y por último el cursor.
fn draw_terminal(ui: &mut egui::Ui, screen: &Arc<Mutex<TermEmu>>) -> Vec<u8> {
    let mut typed = Vec::new();
    // `let Ok(emu) = ... else` extrae el guard del mutex o sale si falló.
    let Ok(emu) = screen.lock() else {
        return typed;
    };
    let font = egui::FontId::monospace(TERM_FONT_SIZE);
    // Tamaño total del lienzo: celdas * tamaño de celda + 8 px de margen (4
    // por lado, aplicado luego en `origin`).
    let size = egui::vec2(
        emu.cols as f32 * CELL_W + 8.0,
        emu.rows as f32 * CELL_H + 8.0,
    );
    // Reserva un rectángulo fijo en la UI y devuelve la respuesta de
    // interacción (clics, foco de teclado).
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::CANVAS_BG);
    let origin = rect.min + egui::vec2(4.0, 4.0);
    for row in 0..emu.rows {
        let y = origin.y + row as f32 * CELL_H;
        // Fondos de celda (SGR 40-47, 100-107 y 48;...).
        for col in 0..emu.cols {
            if let Some(bg) = emu.grid[row * emu.cols + col].bg {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(origin.x + col as f32 * CELL_W, y),
                    egui::vec2(CELL_W, CELL_H),
                );
                painter.rect_filled(cell_rect, 0.0, bg);
            }
        }
        // Agrupa caracteres consecutivos con el mismo estilo en una sola
        // llamada de texto para no crear una galley por celda.
        let mut col = 0;
        while col < emu.cols {
            let first = emu.grid[row * emu.cols + col];
            let fg = first.fg;
            let bold = first.bold;
            let start = col;
            let mut run = String::new();
            while col < emu.cols {
                let cell = emu.grid[row * emu.cols + col];
                if cell.fg != fg || cell.bold != bold {
                    break;
                }
                run.push(cell.ch);
                col += 1;
            }
            if run.trim().is_empty() {
                continue;
            }
            let color = fg.unwrap_or(TERM_FG);
            let color = if bold {
                Color32::from_rgb(
                    color.r().saturating_add(25),
                    color.g().saturating_add(25),
                    color.b().saturating_add(25),
                )
            } else {
                color
            };
            painter.text(
                egui::pos2(origin.x + start as f32 * CELL_W, y),
                egui::Align2::LEFT_TOP,
                run,
                font.clone(),
                color,
            );
        }
    }
    // Cursor: un rectángulo hueco alrededor de su celda si está visible y
    // dentro de los límites de la rejilla.
    if emu.cursor_visible && emu.cursor_row < emu.rows && emu.cursor_col < emu.cols {
        let cursor = egui::Rect::from_min_size(
            egui::pos2(
                origin.x + emu.cursor_col as f32 * CELL_W,
                origin.y + emu.cursor_row as f32 * CELL_H,
            ),
            egui::vec2(CELL_W, CELL_H),
        );
        painter.rect_stroke(
            cursor,
            0.0,
            egui::Stroke::new(1.5, theme::accent_color()),
            egui::StrokeKind::Inside,
        );
    }
    // Un clic sobre la terminal le da el foco de teclado.
    if response.clicked() {
        response.request_focus();
    }
    // Solo se capturan eventos de teclado si la terminal tiene el foco.
    if response.has_focus() {
        // `ui.input` presta el estado de entrada de este frame.
        ui.input(|input| {
            let mods = input.modifiers;
            // Con Ctrl/Alt/Cmd se bloquea el texto normal para no interferir
            // con atajos; las teclas especiales se tratan en la rama `Key`.
            let text_blocked = mods.ctrl || mods.command || mods.alt;
            for event in &input.events {
                match event {
                    egui::Event::Text(text) if !text_blocked => {
                        // El terminal usa CR (`\r`) como fin de línea: se
                        // traduce el salto `\n` y se añaden los bytes.
                        typed.extend_from_slice(text.replace('\n', "\r").as_bytes());
                    }
                    egui::Event::Paste(text) => {
                        typed.extend_from_slice(text.replace('\n', "\r").as_bytes());
                    }
                    // Patrón con `..` para ignorar campos que no nos interesan
                    // (como `repeat`); `key` y `modifiers` son referencias, de
                    // ahí el `*` al pasarlos.
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        if let Some(bytes) = key_to_terminal_bytes(*key, *modifiers) {
                            typed.extend_from_slice(&bytes);
                        }
                    }
                    _ => {}
                }
            }
        });
    }
    typed
}

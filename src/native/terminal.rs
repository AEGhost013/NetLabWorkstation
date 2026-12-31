//! Terminal WebSocket para el frontend nativo.
//!
//! Se usa para el shell del laboratorio, el shell de routers netns, el shell
//! del host (con confirmación explícita) y la consola serial de las VMs. El
//! backend habla WebSocket binario sobre el PTY/socket; los bytes se alimentan
//! a un emulador VT/ANSI mínimo (`term_emu`) que mantiene la rejilla y los
//! colores, y el teclado se reenvía como bytes de terminal (incluidas flechas,
//! Tab, Ctrl+tecla y pegado). El dibujo de la sesión es reutilizable tanto en
//! el cajón inferior como en las ventanas flotantes/nativas.

use crate::native::api::{enc, ApiClient};
use crate::native::app::{palette, DrawerTab, NativeApp, TermCmd, TermSelection, TerminalSession};
use crate::native::term_emu::TermEmu;
use crate::native::window_layout::WindowKind;
use crate::protocol::encode_resize_ping;
use eframe::egui::{self, Color32};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TERM_FONT_SIZE: f32 = 13.0;
/// Rango de celdas que la rejilla puede adoptar al redimensionar la ventana.
const MIN_TERM_COLS: usize = 20;
const MIN_TERM_ROWS: usize = 5;
const MAX_TERM_COLS: usize = 500;
const MAX_TERM_ROWS: usize = 200;
/// Margen interior del marco de la terminal (6 px por lado).
const TERM_FRAME_PAD: f32 = 12.0;

/// Avance real de la fuente monoespaciada y alto de fila en píxeles.
fn terminal_cell_size(ui: &mut egui::Ui) -> (f32, f32) {
    let font = egui::FontId::monospace(TERM_FONT_SIZE);
    ui.fonts_mut(|fonts| {
        (
            fonts.glyph_width(&font, 'M').max(1.0),
            fonts.row_height(&font).max(1.0),
        )
    })
}

/// Crea una sesión WebSocket de terminal y su hilo lector sin asociarla a
/// ningún contenedor; la usan el cajón y las ventanas de consola serial.
pub(in crate::native) fn connect_terminal(
    client: ApiClient,
    ctx: &egui::Context,
    path: String,
    title: String,
) -> TerminalSession {
    let url = client.ws_url(&path);
    let screen = Arc::new(Mutex::new(TermEmu::new(120, 40)));
    let alive = Arc::new(AtomicBool::new(true));
    let (input, input_rx) = channel::<TermCmd>();
    let screen_thread = Arc::clone(&screen);
    let alive_thread = Arc::clone(&alive);
    let ctx_thread = ctx.clone();
    std::thread::spawn(move || {
        use tungstenite::{stream::MaybeTlsStream, Message};
        match tungstenite::connect(&url) {
            Ok((mut ws, _resp)) => {
                if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                }
                loop {
                    let mut close = false;
                    while let Ok(cmd) = input_rx.try_recv() {
                        match cmd {
                            TermCmd::Data(data) => {
                                if ws.send(Message::Text(data.into())).is_err() {
                                    close = true;
                                    break;
                                }
                            }
                            TermCmd::Resize { cols, rows } => {
                                let payload = encode_resize_ping(cols, rows);
                                if ws.send(Message::Ping(payload.into())).is_err() {
                                    close = true;
                                    break;
                                }
                            }
                            TermCmd::Close => {
                                let _ = ws.close(None);
                                close = true;
                                break;
                            }
                        }
                    }
                    if close {
                        break;
                    }
                    match ws.read() {
                        Ok(Message::Text(text)) => {
                            feed_screen(&screen_thread, text.as_bytes(), &ctx_thread)
                        }
                        Ok(Message::Binary(bytes)) => {
                            feed_screen(&screen_thread, &bytes, &ctx_thread);
                        }
                        Ok(Message::Close(_)) => break,
                        Ok(_) => {}
                        Err(tungstenite::Error::Io(err))
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::WouldBlock
                                    | std::io::ErrorKind::TimedOut
                                    | std::io::ErrorKind::Interrupted
                            ) => {}
                        Err(_) => break,
                    }
                }
            }
            Err(err) => {
                feed_screen(
                    &screen_thread,
                    format!("\r\n[netlab] no se pudo abrir la terminal: {err}\r\n").as_bytes(),
                    &ctx_thread,
                );
            }
        }
        alive_thread.store(false, Ordering::SeqCst);
        ctx_thread.request_repaint();
    });
    TerminalSession {
        title,
        screen,
        input,
        alive,
        focus_pending: AtomicBool::new(true),
        paste_pending: AtomicBool::new(false),
        selection: Mutex::new(None),
    }
}

impl NativeApp {
    /// Abre una sesión WebSocket y la asigna como terminal activa del cajón.
    pub(super) fn open_terminal(&mut self, ctx: &egui::Context, path: String, title: String) {
        self.close_terminal();
        self.terminal = Some(connect_terminal(self.client.clone(), ctx, path, title));
    }

    /// Cierra la terminal activa si existe.
    pub(super) fn close_terminal(&mut self) {
        if let Some(term) = self.terminal.take() {
            let _ = term.input.send(TermCmd::Close);
        }
    }

    /// Abre el shell del laboratorio actual.
    pub(super) fn open_lab_shell(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current_lab.clone() else {
            self.toast("Selecciona un laboratorio", true);
            return;
        };
        let path = format!("/ws/labs/{}/shell", enc(&id));
        self.open_terminal(ctx, path, format!("Shell del laboratorio · {id}"));
        self.drawer_tab = DrawerTab::Terminal;
        self.bottom_drawer_visible = true;
    }

    /// Abre el shell de un router netns del laboratorio actual.
    pub(super) fn open_router_shell(&mut self, ctx: &egui::Context, router: &str) {
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        let path = format!("/ws/labs/{}/routers/{}/shell", enc(&id), enc(router));
        self.open_terminal(ctx, path, format!("Shell del router · {router}"));
        self.drawer_tab = DrawerTab::Terminal;
        self.bottom_drawer_visible = true;
    }

    /// Abre el shell del host (requiere confirmación explícita en la UI).
    pub(super) fn open_host_shell(&mut self, ctx: &egui::Context) {
        self.open_terminal(
            ctx,
            "/ws/host/shell?confirm=host".into(),
            "Shell del host".into(),
        );
        self.drawer_tab = DrawerTab::Terminal;
        self.bottom_drawer_visible = true;
    }

    /// Abre la consola serial WebSocket de una VM como ventana flotante/nativa.
    pub(super) fn open_vm_serial_ws(&mut self, ctx: &egui::Context, vm: &str) {
        self.open_terminal_window(ctx, WindowKind::Serial, vm);
    }
}

/// Dibuja una sesión de terminal (shell o consola serial). Devuelve `true` si
/// el usuario pulsó «Cerrar» en la cabecera de la sesión.
pub(in crate::native) fn draw_terminal_session(
    ui: &mut egui::Ui,
    session: &TerminalSession,
    show_close: bool,
) -> bool {
    let alive = session.alive.load(Ordering::Relaxed);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.strong(&session.title);
        ui.label(
            egui::RichText::new(if alive {
                format!("{} conectada", egui_phosphor::regular::RECORD)
            } else {
                format!("{} cerrada", egui_phosphor::regular::CIRCLE)
            })
            .color(if alive {
                crate::native::app::palette().accent
            } else {
                crate::native::app::palette().muted
            }),
        );
        if ui.small_button("Limpiar").clicked() {
            if let Ok(mut guard) = session.screen.lock() {
                guard.reset();
            }
            if let Ok(mut sel) = session.selection.lock() {
                *sel = None;
            }
        }
        if show_close && ui.small_button("Cerrar").clicked() {
            close = true;
        }
    });
    let footer_height = if alive { 46.0 } else { 66.0 };
    let (cell_w, cell_h) = terminal_cell_size(ui);
    let term_height = (ui.available_height() - footer_height)
        .max(MIN_TERM_ROWS as f32 * cell_h + 8.0 + TERM_FRAME_PAD);
    let input_id = ui.make_persistent_id(("terminal-input", &session.title));
    let focus_pending = session.focus_pending.swap(false, Ordering::SeqCst);
    let force_paste = session.paste_pending.swap(false, Ordering::SeqCst);
    let mut typed: Vec<u8> = Vec::new();
    let mut resized: Option<(usize, usize)> = None;
    egui::Frame::group(ui.style())
        .fill(palette().terminal_bg)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let avail_h = (term_height - TERM_FRAME_PAD).max(1.0);
            let cols = (((avail_w - 8.0) / cell_w).floor().max(0.0) as usize)
                .clamp(MIN_TERM_COLS, MAX_TERM_COLS);
            let rows = (((avail_h - 8.0) / cell_h).floor().max(0.0) as usize)
                .clamp(MIN_TERM_ROWS, MAX_TERM_ROWS);
            let draw = draw_terminal(
                ui,
                session,
                input_id,
                focus_pending,
                TerminalGrid {
                    cols,
                    rows,
                    cell_w,
                    cell_h,
                },
                force_paste,
            );
            typed = draw.bytes;
            resized = draw.resized;
        });
    if let Some((cols, rows)) = resized {
        if alive {
            let _ = session.input.send(TermCmd::Resize {
                cols: cols as u16,
                rows: rows as u16,
            });
        }
    }
    if !typed.is_empty() && alive {
        let _ = session
            .input
            .send(TermCmd::Data(String::from_utf8_lossy(&typed).into_owned()));
    }
    let send = |data: &str| {
        if alive {
            let _ = session.input.send(TermCmd::Data(data.to_string()));
        }
    };
    let has_selection = session
        .selection
        .lock()
        .map(|sel| sel.is_some())
        .unwrap_or(false);
    let mut quick_button_clicked = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(has_selection, egui::Button::new("Copiar"))
            .clicked()
        {
            copy_terminal_selection(ui.ctx(), &session.screen, &session.selection);
            quick_button_clicked = true;
        }
        if ui.button("Pegar").clicked() {
            session.paste_pending.store(true, Ordering::SeqCst);
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            quick_button_clicked = true;
        }
        if ui.button("Ctrl+C").clicked() {
            send("\x03");
            quick_button_clicked = true;
        }
        if ui.button("Ctrl+D").clicked() {
            send("\x04");
            quick_button_clicked = true;
        }
        if ui.button("Ctrl+L").clicked() {
            send("\x0c");
            quick_button_clicked = true;
        }
        if ui.button("Tab").clicked() {
            send("\t");
            quick_button_clicked = true;
        }
        if ui.button("Esc").clicked() {
            send("\x1b");
            quick_button_clicked = true;
        }
        ui.label(
            egui::RichText::new(
                "Clic para enfocar · Arrastra para seleccionar · Ctrl+V / Ctrl+Shift+V pegar · \
                 Tab y flechas directas.",
            )
            .color(crate::native::app::palette().muted)
            .small(),
        );
    });
    if quick_button_clicked {
        ui.memory_mut(|memory| memory.request_focus(input_id));
    }
    if !alive {
        ui.label(
            egui::RichText::new("La sesión WebSocket está cerrada.")
                .color(crate::native::app::palette().muted)
                .small(),
        );
    }
    close
}

const TERM_SEL_BG: Color32 = Color32::from_rgba_premultiplied(50, 95, 160, 140);

fn pos_to_cell(
    pos: egui::Pos2,
    origin: egui::Pos2,
    rows: usize,
    cols: usize,
    cell_w: f32,
    cell_h: f32,
) -> (usize, usize) {
    let col = ((pos.x - origin.x) / cell_w).floor().max(0.0) as usize;
    let row = ((pos.y - origin.y) / cell_h).floor().max(0.0) as usize;
    (
        row.min(rows.saturating_sub(1)),
        col.min(cols.saturating_sub(1)),
    )
}

fn copy_terminal_selection(
    ctx: &egui::Context,
    screen: &Arc<Mutex<TermEmu>>,
    selection: &Mutex<Option<TermSelection>>,
) {
    let Ok(mut sel_guard) = selection.lock() else {
        return;
    };
    let Some(sel) = *sel_guard else {
        return;
    };
    if let Ok(emu) = screen.lock() {
        let text = emu.selected_text(sel.anchor, sel.head);
        if !text.is_empty() {
            ctx.copy_text(text);
        }
    }
    *sel_guard = None;
}

/// Resultado de dibujar una terminal en un frame.
struct TerminalDraw {
    bytes: Vec<u8>,
    resized: Option<(usize, usize)>,
}

/// Dibuja la rejilla de la terminal, la redimensiona al tamaño disponible,
/// captura teclado y selección si tiene foco y devuelve los bytes que deben
/// enviarse al PTY.
struct TerminalGrid {
    cols: usize,
    rows: usize,
    cell_w: f32,
    cell_h: f32,
}

fn draw_terminal(
    ui: &mut egui::Ui,
    session: &TerminalSession,
    input_id: egui::Id,
    focus_pending: bool,
    grid: TerminalGrid,
    force_paste: bool,
) -> TerminalDraw {
    let TerminalGrid {
        cols,
        rows,
        cell_w,
        cell_h,
    } = grid;
    let screen = &session.screen;
    let selection = &session.selection;
    let paste_pending = &session.paste_pending;
    let mut typed = Vec::new();
    let mut resized = None;
    let Ok(mut emu) = screen.lock() else {
        return TerminalDraw {
            bytes: typed,
            resized,
        };
    };
    if emu.cols != cols || emu.rows != rows {
        emu.resize(cols, rows);
        resized = Some((cols, rows));
    }
    let font = egui::FontId::monospace(TERM_FONT_SIZE);
    let size = egui::vec2(
        emu.cols as f32 * cell_w + 8.0,
        emu.rows as f32 * cell_h + 8.0,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let response = ui.interact(rect, input_id, egui::Sense::click_and_drag());
    let origin = rect.min + egui::vec2(4.0, 4.0);

    // Selección con ratón: doble clic selecciona palabra, arrastre selecciona rango, clic simple limpia.
    if let Ok(mut sel_guard) = selection.lock() {
        if response.double_clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                let (row, col) = pos_to_cell(pos, origin, emu.rows, emu.cols, cell_w, cell_h);
                *sel_guard = emu
                    .word_range_at(row, col)
                    .map(|(anchor, head)| TermSelection { anchor, head });
            }
        } else if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let cell = pos_to_cell(pos, origin, emu.rows, emu.cols, cell_w, cell_h);
                *sel_guard = Some(TermSelection {
                    anchor: cell,
                    head: cell,
                });
            }
        } else if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let cell = pos_to_cell(pos, origin, emu.rows, emu.cols, cell_w, cell_h);
                if let Some(sel) = sel_guard.as_mut() {
                    sel.head = cell;
                } else {
                    *sel_guard = Some(TermSelection {
                        anchor: cell,
                        head: cell,
                    });
                }
            }
        } else if response.clicked_by(egui::PointerButton::Primary) {
            *sel_guard = None;
        }
    }

    let current_selection = selection.lock().ok().and_then(|s| *s);
    let norm_sel = current_selection.map(|s| TermEmu::normalize_selection(s.anchor, s.head));

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, palette().terminal_bg);
    let origin = rect.min + egui::vec2(4.0, 4.0);
    for row in 0..emu.rows {
        let y = origin.y + row as f32 * cell_h;
        // Fondos de celda (SGR 40-47, 100-107 y 48;...).
        for col in 0..emu.cols {
            if let Some(bg) = emu.grid[row * emu.cols + col].bg {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(origin.x + col as f32 * cell_w, y),
                    egui::vec2(cell_w, cell_h),
                );
                painter.rect_filled(cell_rect, 0.0, bg);
            }
        }
        // Resaltado de selección de texto en esta fila.
        if let Some(((r0, c0), (r1, c1))) = norm_sel {
            if row >= r0 && row <= r1 {
                let col_start = if row == r0 { c0 } else { 0 };
                let col_end = if row == r1 { c1 } else { emu.cols - 1 };
                if col_start <= col_end {
                    let sel_rect = egui::Rect::from_min_size(
                        egui::pos2(origin.x + col_start as f32 * cell_w, y),
                        egui::vec2((col_end - col_start + 1) as f32 * cell_w, cell_h),
                    );
                    painter.rect_filled(sel_rect, 0.0, TERM_SEL_BG);
                }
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
            let color = fg.unwrap_or_else(|| palette().terminal_fg);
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
                egui::pos2(origin.x + start as f32 * cell_w, y),
                egui::Align2::LEFT_TOP,
                run,
                font.clone(),
                color,
            );
        }
    }
    if emu.cursor_visible && emu.cursor_row < emu.rows && emu.cursor_col < emu.cols {
        let cursor = egui::Rect::from_min_size(
            egui::pos2(
                origin.x + emu.cursor_col as f32 * cell_w,
                origin.y + emu.cursor_row as f32 * cell_h,
            ),
            egui::vec2(cell_w, cell_h),
        );
        painter.rect_stroke(
            cursor,
            0.0,
            egui::Stroke::new(1.5, palette().terminal_cursor),
            egui::StrokeKind::Inside,
        );
    }
    if response.clicked() || response.drag_started() || focus_pending {
        response.request_focus();
    }
    let cursor_keys_app = emu.cursor_keys_app;
    let bracketed_paste = emu.bracketed_paste;
    let rows = emu.rows;
    let cols = emu.cols;
    drop(emu);

    let focused = response.has_focus();
    if force_paste && !focused {
        response.request_focus();
    }
    if focused || force_paste {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                input_id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        let has_selection = current_selection.is_some();
        let actions = ui.input(|input| {
            if focused {
                process_terminal_events(
                    &input.events,
                    input.modifiers,
                    cursor_keys_app,
                    bracketed_paste,
                    has_selection,
                )
            } else {
                // El botón «Pegar» puede llegar en un frame sin foco de
                // teclado: consume al menos el pegado pendiente sin reenviar
                // otras teclas.
                TerminalInputActions {
                    bytes: paste_events_to_bytes(&input.events, bracketed_paste),
                    ..TerminalInputActions::default()
                }
            }
        });
        typed = actions.bytes;
        if actions.copy {
            copy_terminal_selection(ui.ctx(), screen, selection);
        }
        if actions.paste_request {
            paste_pending.store(true, Ordering::SeqCst);
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
    }

    response.context_menu(|ui| {
        let has_selection = selection.lock().map(|s| s.is_some()).unwrap_or(false);
        if ui
            .add_enabled(has_selection, egui::Button::new("Copiar (Ctrl+Shift+C)"))
            .clicked()
        {
            copy_terminal_selection(ui.ctx(), screen, selection);
            ui.memory_mut(|m| m.request_focus(input_id));
            ui.close();
        }
        if ui.button("Pegar (Ctrl+V / Ctrl+Shift+V)").clicked() {
            ui.memory_mut(|m| m.request_focus(input_id));
            paste_pending.store(true, Ordering::SeqCst);
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ui.close();
        }
        ui.separator();
        if ui.button("Seleccionar todo").clicked() {
            if let Ok(mut sel_guard) = selection.lock() {
                *sel_guard = Some(TermSelection {
                    anchor: (0, 0),
                    head: (rows.saturating_sub(1), cols.saturating_sub(1)),
                });
            }
            ui.memory_mut(|m| m.request_focus(input_id));
            ui.close();
        }
        if ui.button("Limpiar pantalla").clicked() {
            if let Ok(mut guard) = screen.lock() {
                guard.reset();
            }
            if let Ok(mut sel_guard) = selection.lock() {
                *sel_guard = None;
            }
            ui.memory_mut(|m| m.request_focus(input_id));
            ui.close();
        }
    });

    TerminalDraw {
        bytes: typed,
        resized,
    }
}

/// Extrae solo los eventos de pegado de la entrada (usado cuando el foco aún
/// no está en la terminal pero hay un pegado solicitado por botón/menú).
fn paste_events_to_bytes(events: &[egui::Event], bracketed_paste: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for event in events {
        if let egui::Event::Paste(text) = event {
            out.extend_from_slice(&encode_pasted_text(text, bracketed_paste));
        }
    }
    out
}

/// Normaliza saltos de línea y aplica `bracketed paste` si el emulador lo
/// anunció.
fn encode_pasted_text(text: &str, bracketed_paste: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed_paste {
        let mut out = Vec::with_capacity(normalized.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(normalized.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        normalized.into_bytes()
    }
}

/// Resultado de procesar los eventos de entrada de egui sobre la terminal.
#[derive(Default, PartialEq, Eq, Debug)]
pub(in crate::native) struct TerminalInputActions {
    pub bytes: Vec<u8>,
    pub copy: bool,
    pub paste_request: bool,
}

/// Convierte los eventos de teclado de egui en bytes para el PTY.
///
/// Mantiene los modificadores del propio evento (no solo los globales del
/// frame) para no perder combinaciones ni confundir AltGr con Ctrl; traduce
/// `Copy`/`Cut` a Ctrl+C/Ctrl+X porque el backend de ventana intercepta esas
/// teclas antes de entregarlas como `Event::Key`; y pega con Ctrl+V.
#[cfg(test)]
pub(in crate::native) fn terminal_events_to_bytes(
    events: &[egui::Event],
    current_modifiers: egui::Modifiers,
) -> Vec<u8> {
    process_terminal_events(events, current_modifiers, false, false, false).bytes
}

/// Variante de `terminal_events_to_bytes` que respeta los modos activos del
/// emulador (`DECCKM` para flechas en aplicación y `bracketed paste`).
#[cfg(test)]
pub(in crate::native) fn terminal_events_to_bytes_with_modes(
    events: &[egui::Event],
    current_modifiers: egui::Modifiers,
    cursor_keys_app: bool,
    bracketed_paste: bool,
) -> Vec<u8> {
    process_terminal_events(
        events,
        current_modifiers,
        cursor_keys_app,
        bracketed_paste,
        false,
    )
    .bytes
}

/// Procesa eventos de entrada para la terminal, separando los bytes para el
/// PTY de las acciones de portapapeles (`Ctrl+Shift+C/V` y `Ctrl+C` con selección).
pub(in crate::native) fn process_terminal_events(
    events: &[egui::Event],
    current_modifiers: egui::Modifiers,
    cursor_keys_app: bool,
    bracketed_paste: bool,
    has_selection: bool,
) -> TerminalInputActions {
    let mut actions = TerminalInputActions::default();
    let mut mods = current_modifiers;
    for event in events {
        match event {
            egui::Event::ModifiersChanged(new_mods) => {
                mods = *new_mods;
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                mods = *modifiers;
                let ctrl = modifiers.ctrl || modifiers.command;
                if ctrl && modifiers.shift && !modifiers.alt {
                    if *key == egui::Key::C {
                        actions.copy = true;
                        continue;
                    }
                    if *key == egui::Key::V {
                        actions.paste_request = true;
                        continue;
                    }
                }
                if ctrl
                    && !modifiers.shift
                    && !modifiers.alt
                    && *key == egui::Key::C
                    && has_selection
                {
                    actions.copy = true;
                    continue;
                }
                if ctrl && !modifiers.shift && !modifiers.alt && *key == egui::Key::V {
                    actions.paste_request = true;
                    continue;
                }
                if let Some(bytes) =
                    key_to_terminal_bytes_with_mode(*key, *modifiers, cursor_keys_app)
                {
                    actions.bytes.extend_from_slice(&bytes);
                }
            }
            egui::Event::Text(text) => {
                // Las combinaciones Ctrl+tecla ya se traducen en `Event::Key`
                // y no deben duplicar texto; AltGr (Ctrl+Alt) sí escribe.
                if (mods.ctrl || mods.command) && !mods.alt {
                    continue;
                }
                if mods.alt && !mods.ctrl && !mods.command {
                    // Alt+tecla imprimible = ESC + carácter (convención xterm).
                    actions.bytes.push(0x1b);
                }
                actions
                    .bytes
                    .extend_from_slice(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
            }
            egui::Event::Paste(text) => {
                actions
                    .bytes
                    .extend_from_slice(&encode_pasted_text(text, bracketed_paste));
            }
            egui::Event::Copy => {
                if has_selection {
                    actions.copy = true;
                } else {
                    actions.bytes.push(0x03);
                }
            }
            egui::Event::Cut => actions.bytes.push(0x18),
            _ => {}
        }
    }
    actions
}

fn feed_screen(screen: &Arc<Mutex<TermEmu>>, bytes: &[u8], ctx: &egui::Context) {
    if let Ok(mut guard) = screen.lock() {
        guard.feed_bytes(bytes);
    }
    ctx.request_repaint();
}

/// Traduce una tecla egui a los bytes que espera una PTY/PowerShell/serial.
/// Devuelve `None` para teclas de texto imprimible (las cubre `Event::Text`).
///
/// Admite Ctrl+tecla (incluidos `^@`, `^[`, `^\`, `^]`, `^^` y `^_`),
/// Alt+tecla (prefijo ESC), Shift+Tab (backtab) y parámetros xterm estándar
/// para flechas, Inicio/Fin, Insert/Supr, RePág/AvPág y F1–F12 con Shift, Alt
/// y/o Ctrl. Ctrl+Alt se trata como AltGr y no como combinación de control.
#[cfg(test)]
pub(in crate::native) fn key_to_terminal_bytes(
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> Option<Vec<u8>> {
    key_to_terminal_bytes_with_mode(key, modifiers, false)
}

/// Traduce una tecla egui teniendo en cuenta si DECCKM (`CSI ? 1 h`) está activo.
pub(in crate::native) fn key_to_terminal_bytes_with_mode(
    key: egui::Key,
    modifiers: egui::Modifiers,
    cursor_keys_app: bool,
) -> Option<Vec<u8>> {
    use egui::Key::*;
    let ctrl = modifiers.ctrl || modifiers.command;
    let alt = modifiers.alt;
    let shift = modifiers.shift;
    let ctrl_combo = ctrl && !alt;
    if ctrl_combo {
        if let Some(byte) = match key {
            A => Some(0x01),
            B => Some(0x02),
            C => Some(0x03),
            D => Some(0x04),
            E => Some(0x05),
            F => Some(0x06),
            G => Some(0x07),
            H => Some(0x08),
            I => Some(0x09),
            J => Some(0x0a),
            K => Some(0x0b),
            L => Some(0x0c),
            M => Some(0x0d),
            N => Some(0x0e),
            O => Some(0x0f),
            P => Some(0x10),
            Q => Some(0x11),
            R => Some(0x12),
            S => Some(0x13),
            T => Some(0x14),
            U => Some(0x15),
            V => Some(0x16),
            W => Some(0x17),
            X => Some(0x18),
            Y => Some(0x19),
            Z => Some(0x1a),
            Space | Num2 => Some(0x00),
            Backspace => Some(0x08),
            OpenBracket => Some(0x1b),
            Backslash => Some(0x1c),
            CloseBracket => Some(0x1d),
            Backtick | Num6 => Some(0x1e),
            Slash | Minus => Some(0x1f),
            _ => None,
        } {
            return Some(vec![byte]);
        }
    }
    // Backtab (Shift+Tab) sin Ctrl/Alt.
    if key == Tab && shift && !ctrl && !alt {
        return Some(b"\x1b[Z".to_vec());
    }

    // Parámetro xterm de modificadores: 1 + Shift + 2*Alt + 4*Ctrl.
    let modifier_param = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
    let arrow = |final_ch: char| -> String {
        if modifier_param == 1 {
            if cursor_keys_app {
                format!("\x1bO{final_ch}")
            } else {
                format!("\x1b[{final_ch}")
            }
        } else {
            format!("\x1b[1;{modifier_param}{final_ch}")
        }
    };
    let tilde = |code: u8| -> String {
        if modifier_param == 1 {
            format!("\x1b[{code}~")
        } else {
            format!("\x1b[{code};{modifier_param}~")
        }
    };
    let special = match key {
        ArrowUp => Some(arrow('A')),
        ArrowDown => Some(arrow('B')),
        ArrowRight => Some(arrow('C')),
        ArrowLeft => Some(arrow('D')),
        Home => Some(arrow('H')),
        End => Some(arrow('F')),
        Insert => Some(tilde(2)),
        Delete => Some(tilde(3)),
        PageUp => Some(tilde(5)),
        PageDown => Some(tilde(6)),
        F1 => Some(if modifier_param == 1 {
            "\x1bOP".into()
        } else {
            format!("\x1b[1;{modifier_param}P")
        }),
        F2 => Some(if modifier_param == 1 {
            "\x1bOQ".into()
        } else {
            format!("\x1b[1;{modifier_param}Q")
        }),
        F3 => Some(if modifier_param == 1 {
            "\x1bOR".into()
        } else {
            format!("\x1b[1;{modifier_param}R")
        }),
        F4 => Some(if modifier_param == 1 {
            "\x1bOS".into()
        } else {
            format!("\x1b[1;{modifier_param}S")
        }),
        F5 => Some(tilde(15)),
        F6 => Some(tilde(17)),
        F7 => Some(tilde(18)),
        F8 => Some(tilde(19)),
        F9 => Some(tilde(20)),
        F10 => Some(tilde(21)),
        F11 => Some(tilde(23)),
        F12 => Some(tilde(24)),
        _ => None,
    };
    if let Some(seq) = special {
        return Some(seq.into_bytes());
    }
    let seq = match key {
        Enter => Some("\r".to_string()),
        Tab => Some("\t".to_string()),
        Backspace => Some("\x7f".to_string()),
        Escape => Some("\x1b".to_string()),
        _ => None,
    };
    let mut bytes = seq?.into_bytes();
    if alt {
        let mut out = vec![0x1b];
        out.append(&mut bytes);
        bytes = out;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{key_to_terminal_bytes, terminal_events_to_bytes};
    use eframe::egui;

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn traduce_teclas_de_control_y_navegacion() {
        assert_eq!(
            key_to_terminal_bytes(egui::Key::C, egui::Modifiers::CTRL),
            Some(vec![0x03])
        );
        assert_eq!(
            key_to_terminal_bytes(egui::Key::ArrowUp, egui::Modifiers::NONE),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes(egui::Key::Enter, egui::Modifiers::ALT),
            Some(b"\x1b\r".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes(egui::Key::A, egui::Modifiers::NONE),
            None
        );
    }

    #[test]
    fn traduce_combinaciones_con_modificadores() {
        use egui::Key::*;
        let ctrl = egui::Modifiers::CTRL;
        let shift = egui::Modifiers::SHIFT;
        let alt = egui::Modifiers::ALT;
        assert_eq!(key_to_terminal_bytes(Tab, shift), Some(b"\x1b[Z".to_vec()));
        assert_eq!(
            key_to_terminal_bytes(ArrowUp, ctrl),
            Some(b"\x1b[1;5A".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes(ArrowRight, shift),
            Some(b"\x1b[1;2C".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes(ArrowLeft, alt),
            Some(b"\x1b[1;3D".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes(Delete, ctrl | shift),
            Some(b"\x1b[3;6~".to_vec())
        );
        assert_eq!(key_to_terminal_bytes(Backspace, ctrl), Some(vec![0x08]));
        assert_eq!(key_to_terminal_bytes(Minus, ctrl), Some(vec![0x1f]));
        assert_eq!(key_to_terminal_bytes(Num2, ctrl), Some(vec![0x00]));
        assert_eq!(
            key_to_terminal_bytes(F5, ctrl),
            Some(b"\x1b[15;5~".to_vec())
        );
        assert_eq!(key_to_terminal_bytes(C, ctrl | shift), Some(vec![0x03]));
    }

    #[test]
    fn convierte_eventos_y_respeta_altgr() {
        let ctrl = egui::Modifiers::CTRL;
        let alt = egui::Modifiers::ALT;
        let events = vec![egui::Event::Copy, egui::Event::Cut, key(egui::Key::C, ctrl)];
        assert_eq!(
            terminal_events_to_bytes(&events, egui::Modifiers::NONE),
            vec![0x03, 0x18, 0x03]
        );

        // Alt+tecla imprimible: el Key no genera bytes y el Text lleva ESC.
        let events = vec![key(egui::Key::A, alt), egui::Event::Text("a".into())];
        assert_eq!(
            terminal_events_to_bytes(&events, egui::Modifiers::NONE),
            b"\x1ba".to_vec()
        );

        // AltGr (Ctrl+Alt) debe escribir el carácter sin prefijo ESC.
        let events = vec![egui::Event::Text("@".into())];
        assert_eq!(terminal_events_to_bytes(&events, ctrl | alt), b"@".to_vec());

        // Ctrl+tecla no duplica el texto que emite el backend de ventana.
        let events = vec![key(egui::Key::C, ctrl), egui::Event::Text("c".into())];
        assert_eq!(terminal_events_to_bytes(&events, ctrl), vec![0x03]);
    }

    #[test]
    fn respeta_modo_decckm_y_bracketed_paste() {
        use super::{key_to_terminal_bytes_with_mode, terminal_events_to_bytes_with_modes};
        assert_eq!(
            key_to_terminal_bytes_with_mode(egui::Key::ArrowUp, egui::Modifiers::NONE, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_to_terminal_bytes_with_mode(egui::Key::ArrowLeft, egui::Modifiers::CTRL, true),
            Some(b"\x1b[1;5D".to_vec())
        );
        let events = vec![egui::Event::Paste("echo 1\r\necho 2".into())];
        assert_eq!(
            terminal_events_to_bytes_with_modes(&events, egui::Modifiers::NONE, false, true),
            b"\x1b[200~echo 1\recho 2\x1b[201~".to_vec()
        );
    }

    #[test]
    fn extrae_solo_pegado_cuando_no_hay_foco() {
        use super::paste_events_to_bytes;
        let events = vec![
            key(egui::Key::A, egui::Modifiers::NONE),
            egui::Event::Text("x".into()),
            egui::Event::Paste("echo hola\r\necho 2".into()),
        ];
        assert_eq!(paste_events_to_bytes(&events, false), b"echo hola\recho 2");
        assert_eq!(
            paste_events_to_bytes(&events, true),
            b"\x1b[200~echo hola\recho 2\x1b[201~"
        );
    }

    #[test]
    fn gestiona_copiar_y_pegar_con_y_sin_seleccion() {
        use super::process_terminal_events;
        let ctrl_shift = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;

        // Ctrl+Shift+C pide copiar sin enviar SIGINT.
        let res = process_terminal_events(
            &[key(egui::Key::C, ctrl_shift)],
            egui::Modifiers::NONE,
            false,
            false,
            false,
        );
        assert!(res.copy);
        assert!(res.bytes.is_empty());

        // Ctrl+Shift+V y Ctrl+V piden pegar sin enviar 0x16.
        let res = process_terminal_events(
            &[key(egui::Key::V, ctrl_shift)],
            egui::Modifiers::NONE,
            false,
            false,
            false,
        );
        assert!(res.paste_request);
        assert!(res.bytes.is_empty());
        let res = process_terminal_events(
            &[key(egui::Key::V, egui::Modifiers::CTRL)],
            egui::Modifiers::NONE,
            false,
            false,
            false,
        );
        assert!(res.paste_request);
        assert!(res.bytes.is_empty());

        // Event::Copy con selección copia; sin selección envía SIGINT (0x03).
        let res_sel = process_terminal_events(
            &[egui::Event::Copy],
            egui::Modifiers::NONE,
            false,
            false,
            true,
        );
        assert!(res_sel.copy);
        assert!(res_sel.bytes.is_empty());

        let res_nosel = process_terminal_events(
            &[egui::Event::Copy],
            egui::Modifiers::NONE,
            false,
            false,
            false,
        );
        assert!(!res_nosel.copy);
        assert_eq!(res_nosel.bytes, vec![0x03]);
    }
}

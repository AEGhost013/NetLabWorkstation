//! Terminal WebSocket para el frontend nativo.
//!
//! Se usa para el shell del laboratorio, el shell de routers netns, el shell
//! del host (con confirmación explícita) y la consola serial de las VMs. El
//! backend habla WebSocket binario sobre el PTY/socket; los bytes se alimentan
//! a un emulador VT/ANSI mínimo (`term_emu`) que mantiene la rejilla y los
//! colores, y el teclado se reenvía como bytes de terminal (incluidas flechas,
//! Tab, Ctrl+tecla y pegado).

use crate::native::api::enc;
use crate::native::app::{DrawerTab, NativeApp, TermCmd, TerminalSession};
use crate::native::term_emu::TermEmu;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

impl NativeApp {
    /// Abre una sesión WebSocket y la asigna como terminal activa.
    pub(super) fn open_terminal(&mut self, ctx: &egui::Context, path: String, title: String) {
        self.close_terminal();
        let client = self.client.clone();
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
        self.terminal = Some(TerminalSession {
            title,
            screen,
            input,
            alive,
        });
    }

    /// Cierra la terminal activa si existe.
    pub(super) fn close_terminal(&mut self) {
        if let Some(term) = self.terminal.take() {
            let _ = term.input.send(TermCmd::Close);
        }
    }

    /// Envía datos a la terminal activa si sigue viva.
    pub(super) fn send_terminal(&self, data: &str) {
        if let Some(term) = &self.terminal {
            if term.alive.load(Ordering::Relaxed) {
                let _ = term.input.send(TermCmd::Data(data.to_string()));
            }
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

    /// Abre la consola serial WebSocket de una VM en marcha.
    pub(super) fn open_vm_serial_ws(&mut self, ctx: &egui::Context, vm: &str) {
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        let path = format!("/ws/labs/{}/vms/{}/serial", enc(&id), enc(vm));
        self.open_terminal(ctx, path, format!("Consola serial · {vm}"));
        self.drawer_tab = DrawerTab::Terminal;
        self.bottom_drawer_visible = true;
    }
}

fn feed_screen(screen: &Arc<Mutex<TermEmu>>, bytes: &[u8], ctx: &egui::Context) {
    if let Ok(mut guard) = screen.lock() {
        guard.feed_bytes(bytes);
    }
    ctx.request_repaint();
}

/// Traduce una tecla egui a los bytes que espera una PTY/PowerShell/serial.
/// Devuelve `None` para teclas de texto imprimible (las cubre `Event::Text`).
pub(in crate::native) fn key_to_terminal_bytes(
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> Option<Vec<u8>> {
    use egui::Key::*;
    let ctrl = modifiers.ctrl || modifiers.command;
    if ctrl {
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
            Space => Some(0x00),
            _ => None,
        } {
            return Some(vec![byte]);
        }
        if matches!(key, OpenBracket) {
            return Some(vec![0x1b]);
        }
        if matches!(key, Backslash) {
            return Some(vec![0x1c]);
        }
        if matches!(key, CloseBracket) {
            return Some(vec![0x1d]);
        }
        if matches!(key, Backtick) {
            return Some(vec![0x1e]);
        }
    }
    let seq = match key {
        Enter => Some("\r".to_string()),
        Tab => Some("\t".to_string()),
        Backspace => Some("\x7f".to_string()),
        Escape => Some("\x1b".to_string()),
        Delete => Some("\x1b[3~".into()),
        Insert => Some("\x1b[2~".into()),
        ArrowUp => Some("\x1b[A".into()),
        ArrowDown => Some("\x1b[B".into()),
        ArrowRight => Some("\x1b[C".into()),
        ArrowLeft => Some("\x1b[D".into()),
        Home => Some("\x1b[H".into()),
        End => Some("\x1b[F".into()),
        PageUp => Some("\x1b[5~".into()),
        PageDown => Some("\x1b[6~".into()),
        F1 => Some("\x1bOP".into()),
        F2 => Some("\x1bOQ".into()),
        F3 => Some("\x1bOR".into()),
        F4 => Some("\x1bOS".into()),
        F5 => Some("\x1b[15~".into()),
        F6 => Some("\x1b[17~".into()),
        F7 => Some("\x1b[18~".into()),
        F8 => Some("\x1b[19~".into()),
        F9 => Some("\x1b[20~".into()),
        F10 => Some("\x1b[21~".into()),
        F11 => Some("\x1b[23~".into()),
        F12 => Some("\x1b[24~".into()),
        _ => None,
    };
    let mut bytes = seq?.into_bytes();
    if modifiers.alt {
        let mut out = vec![0x1b];
        out.append(&mut bytes);
        bytes = out;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::key_to_terminal_bytes;
    use eframe::egui;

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
}

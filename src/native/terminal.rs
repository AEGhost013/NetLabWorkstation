//! Terminal WebSocket sencilla para el frontend nativo.
//!
//! Se usa para el shell del laboratorio, el shell de routers netns, el shell
//! del host (con confirmación explícita) y la consola serial de las VMs. El
//! backend habla WebSocket binario sobre el PTY/socket; aquí se muestra el
//! texto en un área monoespaciada con entrada por línea (sin emulador ANSI
//! completo, pero sí se limpian las secuencias de escape para que sea legible).

use crate::native::api::enc;
use crate::native::app::{NativeApp, TermCmd, TerminalSession};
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
        let output = Arc::new(Mutex::new(String::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let (input, input_rx) = channel::<TermCmd>();
        let out_thread = Arc::clone(&output);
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
                                append_output(&out_thread, &text, &ctx_thread)
                            }
                            Ok(Message::Binary(bytes)) => {
                                let text = String::from_utf8_lossy(&bytes);
                                append_output(&out_thread, &text, &ctx_thread);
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
                    append_output(
                        &out_thread,
                        &format!("\r\n[netlab] no se pudo abrir la terminal: {err}\r\n"),
                        &ctx_thread,
                    );
                }
            }
            alive_thread.store(false, Ordering::SeqCst);
            ctx_thread.request_repaint();
        });
        self.terminal = Some(TerminalSession {
            title,
            output,
            input,
            alive,
        });
        self.term_input.clear();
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

    /// Envía la línea escrita en el campo de entrada (con CR de terminal).
    pub(super) fn submit_terminal_input(&mut self) {
        let line = std::mem::take(&mut self.term_input);
        self.send_terminal(&format!("{line}\r"));
    }

    /// Abre el shell del laboratorio actual.
    pub(super) fn open_lab_shell(&mut self, ctx: &egui::Context) {
        let Some(id) = self.current_lab.clone() else {
            self.toast("Selecciona un laboratorio", true);
            return;
        };
        let path = format!("/ws/labs/{}/shell", enc(&id));
        self.open_terminal(ctx, path, format!("Shell del laboratorio · {id}"));
        self.view = crate::native::app::View::Terminal;
    }

    /// Abre el shell de un router netns del laboratorio actual.
    pub(super) fn open_router_shell(&mut self, ctx: &egui::Context, router: &str) {
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        let path = format!("/ws/labs/{}/routers/{}/shell", enc(&id), enc(router));
        self.open_terminal(ctx, path, format!("Shell del router · {router}"));
        self.view = crate::native::app::View::Terminal;
    }

    /// Abre el shell del host (requiere confirmación explícita en la UI).
    pub(super) fn open_host_shell(&mut self, ctx: &egui::Context) {
        self.open_terminal(
            ctx,
            "/ws/host/shell?confirm=host".into(),
            "Shell del host".into(),
        );
        self.view = crate::native::app::View::Terminal;
    }

    /// Abre la consola serial WebSocket de una VM en marcha.
    pub(super) fn open_vm_serial_ws(&mut self, ctx: &egui::Context, vm: &str) {
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        let path = format!("/ws/labs/{}/vms/{}/serial", enc(&id), enc(vm));
        self.open_terminal(ctx, path, format!("Consola serial · {vm}"));
        self.view = crate::native::app::View::Terminal;
    }
}

fn append_output(output: &Arc<Mutex<String>>, text: &str, ctx: &egui::Context) {
    let clean = strip_ansi(text);
    if clean.is_empty() {
        return;
    }
    if let Ok(mut guard) = output.lock() {
        guard.push_str(&clean);
        const MAX: usize = 240_000;
        if guard.len() > MAX {
            let cut = guard.len() - MAX;
            let boundary = guard
                .char_indices()
                .find(|(idx, _)| *idx >= cut)
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            guard.drain(..boundary);
        }
    }
    ctx.request_repaint();
}

/// Limpia secuencias ANSI (CSI/OSC) y normaliza CRLF para mostrar el texto.
pub(super) fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    out.push('\n');
                }
            }
            '\u{8}' => {
                out.pop();
            }
            other if other >= ' ' || other == '\n' || other == '\t' => out.push(other),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::strip_ansi;

    #[test]
    fn quita_secuencias_y_normaliza_crlf() {
        assert_eq!(strip_ansi("\x1b[31mhola\x1b[0m\r\nmundo"), "hola\nmundo");
        assert_eq!(strip_ansi("abc\x1b]0;titulo\x07def"), "abcdef");
    }
}

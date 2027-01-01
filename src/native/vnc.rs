//! Cliente VNC nativo (RFB 3.8 sobre el WebSocket de QEMU).
//!
//! Negocia el handshake RFB, pide formato de píxel BGRX de 32 bits y codificación
//! `Raw` (sin compresión), y pinta el framebuffer en una textura egui. Los
//! eventos de teclado y ratón se reenvían como mensajes RFB `KeyEvent` y
//! `PointerEvent`, sin depender de un navegador embebido.

use crate::native::api::{enc, ApiClient};
use crate::native::app::NativeApp;
use crate::native::window_layout::WindowKind;
use eframe::egui;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tungstenite::{stream::MaybeTlsStream, Message, WebSocket};

#[derive(Default)]
pub(in crate::native) struct VncFrame {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
    pub version: u64,
    pub error: Option<String>,
}

pub(in crate::native) enum VncCmd {
    Pointer(u8, u16, u16),
    Key(bool, u32),
    Close,
}

pub(in crate::native) struct VncSession {
    pub title: String,
    pub frame: Arc<Mutex<VncFrame>>,
    pub input: Sender<VncCmd>,
    pub alive: Arc<AtomicBool>,
    pub texture: Option<egui::TextureHandle>,
    pub last_pointer: (u8, u16, u16),
    pub mods: egui::Modifiers,
    pub drawn_version: u64,
}

/// Decodifica un píxel BGRX little-endian (formato solicitado con SetPixelFormat)
/// a RGBA opaco.
pub(in crate::native) fn bgrx_to_rgba(raw: &[u8], out: &mut [u8]) {
    let pixels = raw.len() / 4;
    for i in 0..pixels {
        let s = i * 4;
        let d = i * 4;
        out[d] = raw[s + 2];
        out[d + 1] = raw[s + 1];
        out[d + 2] = raw[s];
        out[d + 3] = 255;
    }
}

struct Rfb {
    ws: WebSocket<MaybeTlsStream<std::net::TcpStream>>,
    buf: VecDeque<u8>,
    input: Receiver<VncCmd>,
    alive: Arc<AtomicBool>,
    ctx: egui::Context,
    closed: bool,
}

impl Rfb {
    fn drain_input(&mut self) -> Result<(), String> {
        while let Ok(cmd) = self.input.try_recv() {
            match cmd {
                VncCmd::Close => {
                    self.closed = true;
                    let _ = self.ws.close(None);
                }
                VncCmd::Pointer(mask, x, y) => {
                    let mut msg = [0u8; 6];
                    msg[0] = 5;
                    msg[1] = mask;
                    msg[2..4].copy_from_slice(&x.to_be_bytes());
                    msg[4..6].copy_from_slice(&y.to_be_bytes());
                    self.send(&msg)?;
                }
                VncCmd::Key(down, sym) => {
                    let mut msg = [0u8; 8];
                    msg[0] = 6;
                    msg[1] = u8::from(down);
                    msg[4..8].copy_from_slice(&sym.to_be_bytes());
                    self.send(&msg)?;
                }
            }
        }
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.ws
            .send(Message::Binary(bytes.to_vec().into()))
            .map_err(|e| format!("enviando a VNC: {e}"))
    }

    fn fill(&mut self) -> Result<(), String> {
        self.drain_input()?;
        if self.closed {
            return Err("sesión VNC cerrada".into());
        }
        match self.ws.read() {
            Ok(Message::Binary(data)) => {
                self.buf.extend(data.iter().copied());
                Ok(())
            }
            Ok(Message::Text(text)) => {
                self.buf.extend(text.as_bytes().iter().copied());
                Ok(())
            }
            Ok(Message::Ping(data)) => {
                let _ = self.ws.send(Message::Pong(data));
                Ok(())
            }
            Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => Ok(()),
            Ok(Message::Close(_)) => Err("el servidor VNC cerró la conexión".into()),
            Err(tungstenite::Error::Io(err))
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Ok(())
            }
            Err(err) => Err(format!("leyendo VNC: {err}")),
        }
    }

    fn read_exact(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.buf.len() < n {
            if self.closed || !self.alive.load(Ordering::Relaxed) {
                return Err("sesión VNC cerrada".into());
            }
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.read_exact(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let b = self.read_exact(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn skip(&mut self, mut n: usize) -> Result<(), String> {
        while n > 0 {
            let take = n.min(64 * 1024);
            let _ = self.read_exact(take)?;
            n -= take;
        }
        Ok(())
    }

    /// Completa handshake, ClientInit, ServerInit y negociación de formato.
    fn handshake(&mut self) -> Result<(u16, u16), String> {
        let ver = self.read_exact(12)?;
        let ver = String::from_utf8_lossy(&ver);
        if !ver.starts_with("RFB ") || ver.len() < 12 {
            return Err(format!("respuesta VNC inválida: {ver:?}"));
        }
        let minor: u32 = ver[8..11].parse().unwrap_or(0);
        if minor >= 8 {
            self.send(b"RFB 003.008\n")?;
        } else if minor >= 7 {
            self.send(b"RFB 003.007\n")?;
        } else {
            self.send(b"RFB 003.003\n")?;
        }
        if minor >= 7 {
            let count = self.read_u8()? as usize;
            let types = self.read_exact(count)?;
            if !types.contains(&1) {
                if types.contains(&2) {
                    return Err("VNC con contraseña no soportado".into());
                }
                return Err("VNC sin método de seguridad disponible".into());
            }
            self.send(&[1])?;
            if minor >= 8 {
                let result = self.read_u32()?;
                if result != 0 {
                    let len = self.read_u32()? as usize;
                    let reason = self.read_exact(len.min(4096))?;
                    return Err(format!(
                        "VNC rechazó la conexión: {}",
                        String::from_utf8_lossy(&reason)
                    ));
                }
            }
        } else {
            let sec = self.read_u32()?;
            if sec == 0 {
                let len = self.read_u32()? as usize;
                let reason = self.read_exact(len.min(4096))?;
                return Err(format!(
                    "VNC rechazó la conexión: {}",
                    String::from_utf8_lossy(&reason)
                ));
            } else if sec == 2 {
                return Err("VNC con contraseña no soportado".into());
            } else if sec != 1 {
                return Err(format!("método de seguridad VNC desconocido: {sec}"));
            }
        }
        // ClientInit: shared=1.
        self.send(&[1])?;
        // ServerInit: width, height, 16-byte pixel format, name length y nombre.
        let init = self.read_exact(24)?;
        let width = u16::from_be_bytes([init[0], init[1]]);
        let height = u16::from_be_bytes([init[2], init[3]]);
        let name_len = u32::from_be_bytes([init[20], init[21], init[22], init[23]]) as usize;
        if name_len > 0 {
            self.skip(name_len)?;
        }
        if width == 0 || height == 0 {
            return Err("VNC informó un framebuffer vacío".into());
        }
        if width > 8192 || height > 8192 {
            return Err(format!("resolución VNC no soportada: {width}x{height}"));
        }
        // SetPixelFormat: 32 bpp, depth 24, little-endian, true color, RGB masks
        // con rojo en 16, verde en 8, azul en 0 (BGRX en memoria).
        let spf = [
            0u8, 0, 0, 0, // tipo + padding
            32, 24, 0, 1, // bpp, depth, big_endian, true_color
            0, 255, 0, 255, 0, 255, // max red/green/blue
            16, 8, 0, 0, 0, 0, // shifts red/green/blue + padding
        ];
        self.send(&spf)?;
        // SetEncodings: solo Raw (0).
        self.send(&[2, 0, 0, 1, 0, 0, 0, 0])?;
        Ok((width, height))
    }

    fn request_update(&mut self, incremental: bool, w: u16, h: u16) -> Result<(), String> {
        let mut msg = [0u8; 10];
        msg[0] = 3;
        msg[1] = u8::from(incremental);
        msg[6..8].copy_from_slice(&w.to_be_bytes());
        msg[8..10].copy_from_slice(&h.to_be_bytes());
        self.send(&msg)
    }

    fn read_update(&mut self, width: u16, height: u16, fb: &mut [u8]) -> Result<bool, String> {
        let _pad = self.read_u8()?;
        let rects = self.read_u16()?;
        let mut changed = false;
        for _ in 0..rects {
            let head = self.read_exact(12)?;
            let x = u16::from_be_bytes([head[0], head[1]]) as usize;
            let y = u16::from_be_bytes([head[2], head[3]]) as usize;
            let w = u16::from_be_bytes([head[4], head[5]]) as usize;
            let h = u16::from_be_bytes([head[6], head[7]]) as usize;
            let encoding = i32::from_be_bytes([head[8], head[9], head[10], head[11]]);
            if encoding != 0 {
                return Err(format!("codificación VNC no soportada: {encoding}"));
            }
            let raw = self.read_exact(w.saturating_mul(h).saturating_mul(4))?;
            let max_x = width as usize;
            let max_y = height as usize;
            for row in 0..h {
                let py = y + row;
                if py >= max_y {
                    break;
                }
                let copy_w = w.min(max_x.saturating_sub(x));
                if copy_w == 0 {
                    continue;
                }
                let src = row * w * 4;
                let dst = (py * max_x + x) * 4;
                bgrx_to_rgba(&raw[src..src + copy_w * 4], &mut fb[dst..dst + copy_w * 4]);
                changed = true;
            }
        }
        Ok(changed)
    }

    fn run(&mut self, frame: &Arc<Mutex<VncFrame>>) -> Result<(), String> {
        let (width, height) = self.handshake()?;
        let mut fb = vec![0u8; width as usize * height as usize * 4];
        {
            if let Ok(mut f) = frame.lock() {
                f.width = width;
                f.height = height;
                f.rgba = fb.clone();
                f.version = f.version.wrapping_add(1);
            }
            self.ctx.request_repaint();
        }
        self.request_update(false, width, height)?;
        loop {
            if self.closed || !self.alive.load(Ordering::Relaxed) {
                return Ok(());
            }
            let kind = self.read_u8()?;
            match kind {
                0 => {
                    let changed = self.read_update(width, height, &mut fb)?;
                    if changed {
                        if let Ok(mut f) = frame.lock() {
                            std::mem::swap(&mut f.rgba, &mut fb);
                            f.version = f.version.wrapping_add(1);
                        }
                        self.ctx.request_repaint();
                    }
                    self.request_update(true, width, height)?;
                }
                1 => {
                    // SetColourMapEntries.
                    let _pad = self.read_u8()?;
                    let _first = self.read_u16()?;
                    let count = self.read_u16()? as usize;
                    self.skip(count.saturating_mul(6).min(6 * 65536))?;
                }
                2 => {}
                3 => {
                    let _ = self.read_exact(3)?;
                    let len = self.read_u32()? as usize;
                    self.skip(len.min(16 * 1024 * 1024))?;
                }
                other => return Err(format!("mensaje VNC desconocido: {other}")),
            }
        }
    }
}

fn keysym_for(key: egui::Key) -> Option<u32> {
    use egui::Key::*;
    Some(match key {
        ArrowLeft => 0xff51,
        ArrowUp => 0xff52,
        ArrowRight => 0xff53,
        ArrowDown => 0xff54,
        Escape => 0xff1b,
        Tab => 0xff09,
        Backspace => 0xff08,
        Enter => 0xff0d,
        Space => 0x20,
        Insert => 0xff63,
        Delete => 0xffff,
        Home => 0xff50,
        End => 0xff57,
        PageUp => 0xff55,
        PageDown => 0xff56,
        F1 => 0xffbe,
        F2 => 0xffbf,
        F3 => 0xffc0,
        F4 => 0xffc1,
        F5 => 0xffc2,
        F6 => 0xffc3,
        F7 => 0xffc4,
        F8 => 0xffc5,
        F9 => 0xffc6,
        F10 => 0xffc7,
        F11 => 0xffc8,
        F12 => 0xffc9,
        A => 0x61,
        B => 0x62,
        C => 0x63,
        D => 0x64,
        E => 0x65,
        F => 0x66,
        G => 0x67,
        H => 0x68,
        I => 0x69,
        J => 0x6a,
        K => 0x6b,
        L => 0x6c,
        M => 0x6d,
        N => 0x6e,
        O => 0x6f,
        P => 0x70,
        Q => 0x71,
        R => 0x72,
        S => 0x73,
        T => 0x74,
        U => 0x75,
        V => 0x76,
        W => 0x77,
        X => 0x78,
        Y => 0x79,
        Z => 0x7a,
        Num0 => 0x30,
        Num1 => 0x31,
        Num2 => 0x32,
        Num3 => 0x33,
        Num4 => 0x34,
        Num5 => 0x35,
        Num6 => 0x36,
        Num7 => 0x37,
        Num8 => 0x38,
        Num9 => 0x39,
        _ => return None,
    })
}

fn is_text_key(key: egui::Key) -> bool {
    use egui::Key::*;
    matches!(
        key,
        Space
            | Colon
            | Comma
            | Backslash
            | Slash
            | Pipe
            | Questionmark
            | Exclamationmark
            | OpenBracket
            | CloseBracket
            | OpenCurlyBracket
            | CloseCurlyBracket
            | Backtick
            | Minus
            | Period
            | Plus
            | Equals
            | Semicolon
            | Quote
    ) || matches!(
        key,
        A | B
            | C
            | D
            | E
            | F
            | G
            | H
            | I
            | J
            | K
            | L
            | M
            | N
            | O
            | P
            | Q
            | R
            | S
            | T
            | U
            | V
            | W
            | X
            | Y
            | Z
            | Num0
            | Num1
            | Num2
            | Num3
            | Num4
            | Num5
            | Num6
            | Num7
            | Num8
            | Num9
    )
}

fn send_mods(input: &Sender<VncCmd>, old: &mut egui::Modifiers, new: egui::Modifiers) {
    let pairs = [
        (old.shift, new.shift, 0xffe1u32),
        (old.ctrl, new.ctrl, 0xffe3),
        (old.alt, new.alt, 0xffe9),
        (
            old.mac_cmd || old.command,
            new.mac_cmd || new.command,
            0xffeb,
        ),
    ];
    for (was, is, sym) in pairs {
        if was != is {
            let _ = input.send(VncCmd::Key(is, sym));
        }
    }
    *old = new;
}

fn send_text(input: &Sender<VncCmd>, text: &str) {
    for c in text.chars() {
        let sym = if (c as u32) <= 0xff {
            c as u32
        } else {
            0x0100_0000 + c as u32
        };
        let _ = input.send(VncCmd::Key(true, sym));
        let _ = input.send(VncCmd::Key(false, sym));
    }
}

impl NativeApp {
    /// Abre la pantalla VNC de una VM en marcha como ventana flotante/nativa.
    pub(in crate::native) fn open_vnc(&mut self, ctx: &egui::Context, vm: &str) {
        self.open_terminal_window(ctx, WindowKind::Vnc, vm);
    }
}

/// Crea una sesión VNC (WebSocket RFB en hilo lector) para una VM.
pub(in crate::native) fn connect_vnc(
    client: ApiClient,
    ctx: &egui::Context,
    lab_id: &str,
    vm: &str,
    title: String,
) -> VncSession {
    let url = client.ws_url(&format!("/ws/labs/{}/vms/{}/vnc", enc(lab_id), enc(vm)));
    let frame = Arc::new(Mutex::new(VncFrame::default()));
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = channel::<VncCmd>();
    let frame_thread = Arc::clone(&frame);
    let alive_thread = Arc::clone(&alive);
    let ctx_thread = ctx.clone();
    std::thread::spawn(move || {
        let result = (|| -> Result<(), String> {
            let (ws, _resp) =
                tungstenite::connect(&url).map_err(|e| format!("conectando VNC: {e}"))?;
            if let MaybeTlsStream::Plain(stream) = ws.get_ref() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
            }
            let mut rfb = Rfb {
                ws,
                buf: VecDeque::new(),
                input: rx,
                alive: Arc::clone(&alive_thread),
                ctx: ctx_thread.clone(),
                closed: false,
            };
            rfb.run(&frame_thread)
        })();
        if let Err(err) = result {
            if alive_thread.swap(false, Ordering::SeqCst) {
                if let Ok(mut f) = frame_thread.lock() {
                    f.error = Some(err);
                    f.version = f.version.wrapping_add(1);
                }
            }
        }
        alive_thread.store(false, Ordering::SeqCst);
        ctx_thread.request_repaint();
    });
    VncSession {
        title,
        frame,
        input: tx,
        alive,
        texture: None,
        last_pointer: (0, 0, 0),
        mods: egui::Modifiers::NONE,
        drawn_version: 0,
    }
}

/// Cierra una sesión VNC y avisa a su hilo lector.
pub(in crate::native) fn close_vnc_session(vnc: VncSession) {
    vnc.alive.store(false, Ordering::SeqCst);
    let _ = vnc.input.send(VncCmd::Close);
}

/// Dibuja una sesión VNC reenviando ratón/teclado. Devuelve `true` si el
/// usuario pulsó «Cerrar VNC» en la cabecera de la ventana.
pub(in crate::native) fn draw_vnc_session(ui: &mut egui::Ui, vnc: &mut VncSession) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.strong(&vnc.title);
        let alive = vnc.alive.load(Ordering::Relaxed);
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
        if ui.small_button("Cerrar VNC").clicked() {
            close = true;
        }
    });
    if close {
        return true;
    }
    // Actualización de textura controlada por `last_version` en `progress`.
    let (fw, fh, fver, ferr, pixels) = {
        let f = match vnc.frame.lock() {
            Ok(f) => f,
            Err(_) => return false,
        };
        (
            f.width,
            f.height,
            f.version,
            f.error.clone(),
            if f.width > 0 {
                Some(f.rgba.clone())
            } else {
                None
            },
        )
    };
    if fw > 0 && fh > 0 && fver != vnc.drawn_version {
        if let Some(rgba) = pixels {
            if rgba.len() == fw as usize * fh as usize * 4 {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([fw as usize, fh as usize], &rgba);
                match &mut vnc.texture {
                    Some(tex) => {
                        tex.set(image, egui::TextureOptions::LINEAR);
                    }
                    _ => {
                        vnc.texture = Some(ui.ctx().load_texture(
                            format!("vnc-{}", fver),
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                vnc.drawn_version = fver;
            }
        }
    }
    if let Some(err) = ferr {
        ui.label(egui::RichText::new(err).color(crate::native::app::palette().err));
    }
    let Some(tex) = &vnc.texture else {
        ui.label(
            egui::RichText::new("Conectando con la pantalla VNC…")
                .color(crate::native::app::palette().muted),
        );
        return false;
    };
    let (iw, ih) = (fw.max(1) as f32, fh.max(1) as f32);
    let max_w = ui.available_width().max(160.0);
    let max_h = (ui.available_height() - 90.0).max(180.0);
    let scale = (max_w / iw).min(max_h / ih).max(0.05);
    let size = egui::vec2(iw * scale, ih * scale);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.image(
        tex.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    if response.clicked() {
        response.request_focus();
    }
    // Ratón: reenvía cambios de botón/posición solo mientras el gesto
    // pertenezca a esta pantalla (el `Response` respeta ventanas y capas
    // superiores y mantiene la captura durante un arrastre iniciado aquí).
    let hovered = response.hovered();
    let interacting = response.is_pointer_button_down_on()
        || response.dragged()
        || response.drag_stopped()
        || response.clicked()
        || response.secondary_clicked()
        || response.middle_clicked();
    if hovered || interacting || vnc.last_pointer.0 != 0 {
        let (mask, scroll) = ui.input(|i| {
            let mut mask = 0u8;
            if hovered || interacting {
                if i.pointer.button_down(egui::PointerButton::Primary) {
                    mask |= 1;
                }
                if i.pointer.button_down(egui::PointerButton::Middle) {
                    mask |= 2;
                }
                if i.pointer.button_down(egui::PointerButton::Secondary) {
                    mask |= 4;
                }
            }
            let scroll = if hovered {
                i.smooth_scroll_delta.y
            } else {
                0.0
            };
            (mask, scroll)
        });
        let pointer_pos = if hovered || interacting {
            response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos())
        } else {
            None
        };
        if let Some(pos) = pointer_pos {
            let x = (((pos.x - rect.min.x) / rect.width()) * iw).clamp(0.0, iw - 1.0) as u16;
            let y = (((pos.y - rect.min.y) / rect.height()) * ih).clamp(0.0, ih - 1.0) as u16;
            if (mask, x, y) != vnc.last_pointer {
                let _ = vnc.input.send(VncCmd::Pointer(mask, x, y));
                vnc.last_pointer = (mask, x, y);
            }
        } else if vnc.last_pointer.0 != 0 {
            // El gesto terminó fuera de la pantalla: liberar los botones.
            let (x, y) = (vnc.last_pointer.1, vnc.last_pointer.2);
            let _ = vnc.input.send(VncCmd::Pointer(0, x, y));
            vnc.last_pointer = (0, x, y);
        }
        if scroll.abs() > 0.1 && hovered {
            let (x, y) = (vnc.last_pointer.1, vnc.last_pointer.2);
            let wheel = if scroll > 0.0 { 8 } else { 16 };
            let _ = vnc.input.send(VncCmd::Pointer(wheel, x, y));
            let _ = vnc.input.send(VncCmd::Pointer(mask, x, y));
        }
    }
    // Teclado.
    if !response.has_focus() {
        ui.label(
            egui::RichText::new("Haz clic en la pantalla para enviar teclado y ratón.")
                .color(crate::native::app::palette().muted)
                .small(),
        );
        return false;
    }
    let (events, new_mods) = ui.input(|i| (i.events.clone(), i.modifiers));
    send_mods(&vnc.input, &mut vnc.mods, new_mods);
    for event in events {
        match event {
            egui::Event::Text(text) => {
                if !new_mods.ctrl && !new_mods.command && !new_mods.alt {
                    send_text(&vnc.input, &text);
                }
            }
            egui::Event::Paste(text) => send_text(&vnc.input, &text),
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                if let Some(sym) = keysym_for(key) {
                    if is_text_key(key)
                        && !modifiers.ctrl
                        && !modifiers.command
                        && !modifiers.alt
                        && key != egui::Key::Space
                    {
                        continue;
                    }
                    if key == egui::Key::Space && !modifiers.ctrl && !modifiers.alt {
                        continue; // lo cubre Event::Text
                    }
                    let _ = vnc.input.send(VncCmd::Key(pressed, sym));
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapea_teclas_a_keysyms_x11() {
        assert_eq!(keysym_for(egui::Key::A), Some(0x61));
        assert_eq!(keysym_for(egui::Key::ArrowUp), Some(0xff52));
        assert_eq!(keysym_for(egui::Key::F12), Some(0xffc9));
        assert_eq!(keysym_for(egui::Key::Num9), Some(0x39));
        assert_eq!(keysym_for(egui::Key::F13), None);
    }

    #[test]
    fn envia_texto_como_pulsacion_y_suelta() {
        let (tx, rx) = channel();
        send_text(&tx, "aé€");
        let mut eventos = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let VncCmd::Key(down, sym) = cmd {
                eventos.push((down, sym));
            }
        }
        assert_eq!(
            eventos,
            vec![
                (true, 0x61),
                (false, 0x61),
                (true, 0xe9),
                (false, 0xe9),
                (true, 0x0100_20ac),
                (false, 0x0100_20ac),
            ]
        );
    }

    #[test]
    fn handshake_rfb_y_framebuffer_raw() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let send_bin = |ws: &mut WebSocket<std::net::TcpStream>, data: &[u8]| {
                ws.send(Message::Binary(data.to_vec().into())).unwrap();
            };
            let recv_bin = |ws: &mut WebSocket<std::net::TcpStream>| -> Vec<u8> {
                loop {
                    match ws.read().unwrap() {
                        Message::Binary(data) => return data.to_vec(),
                        Message::Text(text) => return text.as_bytes().to_vec(),
                        Message::Ping(data) => {
                            let _ = ws.send(Message::Pong(data));
                        }
                        Message::Close(_) => panic!("cliente cerró antes de tiempo"),
                        _ => {}
                    }
                }
            };
            send_bin(&mut ws, b"RFB 003.008\n");
            assert_eq!(recv_bin(&mut ws), b"RFB 003.008\n");
            send_bin(&mut ws, &[1, 1]); // un tipo de seguridad: None
            assert_eq!(recv_bin(&mut ws), vec![1]);
            send_bin(&mut ws, &0u32.to_be_bytes()); // SecurityResult OK
            assert_eq!(recv_bin(&mut ws), vec![1]); // ClientInit shared
            let mut init = vec![0, 2, 0, 2];
            init.extend_from_slice(&[0u8; 16]);
            init.extend_from_slice(&3u32.to_be_bytes());
            init.extend_from_slice(b"qem");
            send_bin(&mut ws, &init);
            let spf = recv_bin(&mut ws);
            assert_eq!(spf.len(), 20);
            assert_eq!(spf[0], 0);
            assert_eq!(&spf[4..8], &[32, 24, 0, 1]);
            assert_eq!(&spf[14..17], &[16, 8, 0]);
            let enc = recv_bin(&mut ws);
            assert_eq!(enc, vec![2, 0, 0, 1, 0, 0, 0, 0]);
            let upd = recv_bin(&mut ws);
            assert_eq!(upd, vec![3, 0, 0, 0, 0, 0, 0, 2, 0, 2]);
            let mut update = vec![0, 0, 0, 1];
            update.extend_from_slice(&[0, 0, 0, 0, 0, 2, 0, 2, 0, 0, 0, 0]);
            update.extend_from_slice(&[
                0, 0, 255, 0, // rojo
                0, 255, 0, 0, // verde
                255, 0, 0, 0, // azul
                255, 255, 255, 0, // blanco
            ]);
            send_bin(&mut ws, &update);
            let inc = recv_bin(&mut ws);
            assert_eq!(inc, vec![3, 1, 0, 0, 0, 0, 0, 2, 0, 2]);
            let _ = ws.close(None);
        });

        let (mut ws, _) = tungstenite::connect(format!("ws://{addr}")).unwrap();
        if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        }
        let (_tx, rx) = channel();
        let frame = Arc::new(Mutex::new(VncFrame::default()));
        let mut rfb = Rfb {
            ws,
            buf: VecDeque::new(),
            input: rx,
            alive: Arc::new(AtomicBool::new(true)),
            ctx: egui::Context::default(),
            closed: false,
        };
        assert!(rfb.run(&frame).is_err());
        let frame = frame.lock().unwrap();
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(
            frame.rgba,
            vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,]
        );
        server.join().unwrap();
    }

    #[test]
    fn bgrx_a_rgba_opaco() {
        let raw = [0x10, 0x20, 0x30, 0x00, 0xff, 0x00, 0x80, 0xaa];
        let mut out = [0u8; 8];
        bgrx_to_rgba(&raw, &mut out);
        assert_eq!(out, [0x30, 0x20, 0x10, 0xff, 0x80, 0x00, 0xff, 0xff]);
    }
}

//! Tests de integración con laboratorios descartables.
//!
//! Cada test arranca el binario real con un `NETLAB_HOME` temporal y un puerto
//! libre, habla HTTP crudo por `TcpStream` y usa el token de sesión del archivo
//! `<home>/session.token`, igual que la UI. No requieren root; si el entorno no
//! permite `unshare -Urnm` los tests que necesitan laboratorio se omiten.
//!
//! Cada archivo `tests/<dominio>.rs` es una crate de pruebas independiente que
//! declara `mod common;` y reutiliza estos helpers. Se permite código no usado
//! porque cada crate ejercita solo el subconjunto que necesita.

#![allow(dead_code)]

pub use serde_json::{json, Value};
pub use std::io::{Read, Write};
pub use std::net::{TcpListener, TcpStream};
#[allow(unused_imports)]
pub use std::path::{Path, PathBuf};
pub use std::process::{Child, Command, Stdio};
pub use std::time::{Duration, Instant};

pub const BIN: &str = env!("CARGO_BIN_EXE_netlab-workstation");

/// `(status, cabeceras, cuerpo)` de una respuesta HTTP cruda.
pub type HttpResponse = (u16, Vec<(String, String)>, Vec<u8>);

/// Servidor real de prueba con su `NETLAB_HOME` temporal y su token de sesión.
pub struct Server {
    pub child: Child,
    pub port: u16,
    pub home: PathBuf,
    pub token: String,
    pub keep_home: bool,
}

impl Server {
    pub fn start(tag: &str) -> Server {
        Server::start_with_env(tag, &[])
    }

    pub fn start_with_env(tag: &str, extra_env: &[(&str, String)]) -> Server {
        let home = std::env::temp_dir().join(format!("netlab-it-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("crear home temporal");
        Server::start_in_home(home, extra_env)
    }

    /// Arranca un servidor sobre un `home` existente (para probar la restauración).
    pub fn start_existing(home: PathBuf) -> Server {
        Server::start_in_home(home, &[])
    }

    pub fn start_in_home(home: PathBuf, extra_env: &[(&str, String)]) -> Server {
        let port = free_port();
        // El token rota en cada arranque; evita leer el de la instancia anterior.
        let _ = std::fs::remove_file(home.join("session.token"));
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--port", &port.to_string(), "--no-open"])
            .env("NETLAB_HOME", &home)
            .env("NETLAB_IDLE_SECS", "3600")
            .env("RUST_LOG", "warn");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("lanzar servidor");
        let mut server = Server {
            child,
            port,
            home,
            token: String::new(),
            keep_home: false,
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(token) = std::fs::read_to_string(server.home.join("session.token")) {
                let token = token.trim().to_string();
                if !token.is_empty() {
                    server.token = token;
                    break;
                }
            }
            if Instant::now() > deadline {
                panic!("el servidor no creó session.token a tiempo");
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok((200, _, _)) = server.request("GET", "/api/health", None, None, &[]) {
                break;
            }
            if Instant::now() > deadline {
                panic!("el servidor no respondió /api/health a tiempo");
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        server
    }

    /// Detiene el backend sin borrar el `home`, para simular un reinicio.
    pub fn stop_preserving_home(&mut self) {
        self.keep_home = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Da tiempo a que los supervisores detecten la muerte del padre.
        std::thread::sleep(Duration::from_millis(450));
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::io::Result<HttpResponse> {
        raw_request(self.port, method, path, token, body, headers)
    }

    pub fn api(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let bytes = body.map(|b| b.to_string().into_bytes());
        let extra: &[(&str, &str)] = if bytes.is_some() {
            &[("Content-Type", "application/json")]
        } else {
            &[]
        };
        let (status, _, body) = self
            .request(method, path, Some(&self.token), bytes.as_deref(), extra)
            .expect("petición HTTP");
        let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        (status, value)
    }

    pub fn create_lab(&self, name: &str) -> String {
        let (status, lab) = self.api("POST", "/api/labs", Some(json!({ "name": name })));
        assert_eq!(status, 200, "crear laboratorio: {lab}");
        lab["id"].as_str().expect("id del lab").to_string()
    }

    pub fn wait_lab(&self, id: &str, what: &str, mut pred: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        let path = format!("/api/labs/{id}/state");
        loop {
            let (status, state) = self.api("GET", &path, None);
            if status == 200 && pred(&state) {
                return state;
            }
            if Instant::now() > deadline {
                panic!("tiempo de espera agotado para {what}; último estado: {state}");
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Matar laboratorios primero (mejor esfuerzo) y luego el servidor.
        let _ = self.request("GET", "/api/labs", None, None, &[]);
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Esperar a que los supervisores detecten la muerte del padre.
        std::thread::sleep(Duration::from_millis(250));
        if !self.keep_home {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
    listener.local_addr().expect("addr").port()
}

pub fn raw_request(
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&[u8]>,
    headers: &[(&str, &str)],
) -> std::io::Result<HttpResponse> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let custom_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    if !custom_host {
        head.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    head.push_str("Connection: close\r\n");
    if let Some(token) = token {
        head.push_str(&format!("x-netlab-token: {token}\r\n"));
    }
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if let Some(body) = body {
        stream.write_all(body)?;
    }
    stream.flush()?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| std::io::Error::other("respuesta HTTP sin cabeceras completas"))?;
    let head_text = String::from_utf8_lossy(&buf[..split]).to_string();
    let mut lines = head_text.lines();
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| std::io::Error::other(format!("estado HTTP inválido: {status_line}")))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Ok((status, headers, buf[split + 4..].to_vec()))
}

pub fn userns_available() -> bool {
    Command::new("unshare")
        .args(["-Urnm", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn has_bin(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn temp_file(name: &str, content: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("netlab-it-{}-{name}", std::process::id()));
    std::fs::write(&path, content).expect("escribir archivo temporal");
    path
}

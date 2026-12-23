//! Tests de integración con laboratorios descartables.
//!
//! Cada test arranca el binario real con un `NETLAB_HOME` temporal y un puerto
//! libre, habla HTTP crudo por `TcpStream` y usa el token de sesión del archivo
//! `<home>/session.token`, igual que la UI. No requieren root; si el entorno no
//! permite `unshare -Urnm` los tests que necesitan laboratorio se omiten.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_netlab-workstation");

/// `(status, cabeceras, cuerpo)` de una respuesta HTTP cruda.
type HttpResponse = (u16, Vec<(String, String)>, Vec<u8>);

/// Servidor real de prueba con su `NETLAB_HOME` temporal y su token de sesión.
struct Server {
    child: Child,
    port: u16,
    home: PathBuf,
    token: String,
    keep_home: bool,
}

impl Server {
    fn start(tag: &str) -> Server {
        Server::start_with_env(tag, &[])
    }

    fn start_with_env(tag: &str, extra_env: &[(&str, String)]) -> Server {
        let home = std::env::temp_dir().join(format!("netlab-it-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("crear home temporal");
        Server::start_in_home(home, extra_env)
    }

    /// Arranca un servidor sobre un `home` existente (para probar la restauración).
    fn start_existing(home: PathBuf) -> Server {
        Server::start_in_home(home, &[])
    }

    fn start_in_home(home: PathBuf, extra_env: &[(&str, String)]) -> Server {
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
    fn stop_preserving_home(&mut self) {
        self.keep_home = true;
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Da tiempo a que los supervisores detecten la muerte del padre.
        std::thread::sleep(Duration::from_millis(450));
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::io::Result<HttpResponse> {
        raw_request(self.port, method, path, token, body, headers)
    }

    fn api(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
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

    fn create_lab(&self, name: &str) -> String {
        let (status, lab) = self.api("POST", "/api/labs", Some(json!({ "name": name })));
        assert_eq!(status, 200, "crear laboratorio: {lab}");
        lab["id"].as_str().expect("id del lab").to_string()
    }

    fn wait_lab(&self, id: &str, what: &str, mut pred: impl FnMut(&Value) -> bool) -> Value {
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

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
    listener.local_addr().expect("addr").port()
}

fn raw_request(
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

fn userns_available() -> bool {
    Command::new("unshare")
        .args(["-Urnm", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn has_bin(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn temp_file(name: &str, content: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("netlab-it-{}-{name}", std::process::id()));
    std::fs::write(&path, content).expect("escribir archivo temporal");
    path
}

#[test]
fn auth_and_security_headers() {
    let server = Server::start("auth");

    // La salud es pública; el resto exige token.
    assert_eq!(
        server
            .request("GET", "/api/health", None, None, &[])
            .unwrap()
            .0,
        200
    );
    assert_eq!(
        server
            .request("GET", "/api/labs", None, None, &[])
            .unwrap()
            .0,
        401
    );
    assert_eq!(
        server
            .request("GET", "/api/labs", Some("token-falso"), None, &[])
            .unwrap()
            .0,
        401
    );
    let (status, _, body) = server.request("GET", "/api/labs", None, None, &[]).unwrap();
    let err: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!(status, 401);
    assert_eq!(err["code"], "invalid");

    // Token válido por cabecera y por query.
    assert_eq!(
        server
            .request("GET", "/api/labs", Some(&server.token), None, &[])
            .unwrap()
            .0,
        200
    );
    assert_eq!(
        server
            .request(
                "GET",
                &format!("/api/labs?token={}", server.token),
                None,
                None,
                &[]
            )
            .unwrap()
            .0,
        200
    );

    // CSRF: origen ajeno bloqueado aunque el token sea válido.
    let (status, _, _) = server
        .request(
            "GET",
            "/api/labs",
            Some(&server.token),
            None,
            &[("Origin", "http://evil.example")],
        )
        .unwrap();
    assert_eq!(status, 403);
    let (status, _, _) = server
        .request(
            "GET",
            "/api/labs",
            Some(&server.token),
            None,
            &[("Sec-Fetch-Site", "cross-site")],
        )
        .unwrap();
    assert_eq!(status, 403);
    // Origen loopback permitido.
    let (status, _, _) = server
        .request(
            "GET",
            "/api/labs",
            Some(&server.token),
            None,
            &[("Origin", &format!("http://127.0.0.1:{}", server.port))],
        )
        .unwrap();
    assert_eq!(status, 200);

    // Host no permitido (anti DNS-rebinding).
    let (status, _, _) = server
        .request(
            "GET",
            "/api/health",
            None,
            None,
            &[("Host", "evil.example")],
        )
        .unwrap();
    assert_eq!(status, 403);

    // El terminal del host exige confirmación explícita.
    let (status, _, _) = server
        .request("GET", "/ws/host/shell", Some(&server.token), None, &[])
        .unwrap();
    assert_eq!(status, 403);

    // La página inyecta el token de sesión y cabeceras de seguridad.
    let (status, headers, body) = server.request("GET", "/", None, None, &[]).unwrap();
    assert_eq!(status, 200);
    let html = String::from_utf8_lossy(&body);
    assert!(
        html.contains(&server.token),
        "index.html debe inyectar el token"
    );
    let csp = headers
        .iter()
        .find(|(k, _)| k == "content-security-policy")
        .map(|(_, v)| v.clone())
        .expect("CSP");
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    assert_eq!(
        headers
            .iter()
            .find(|(k, _)| k == "x-frame-options")
            .map(|(_, v)| v.as_str()),
        Some("DENY")
    );

    // Archivos estáticos embebidos disponibles sin token.
    for asset in [
        "/app.js",
        "/core.js",
        "/topology.js",
        "/views.js",
        "/plugins.js",
        "/terminals.js",
        "/vendor/xterm.js",
        "/novnc/core/rfb.js",
    ] {
        assert_eq!(
            server.request("GET", asset, None, None, &[]).unwrap().0,
            200,
            "asset {asset}"
        );
    }
    assert_eq!(
        server
            .request("GET", "/no-existe.js", None, None, &[])
            .unwrap()
            .0,
        404
    );
}

#[test]
fn lab_topology_lifecycle() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let server = Server::start("topo");

    let id = server.create_lab("Integración topo");
    let state = server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });
    assert!(state["interfaces"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "lo"));

    // Red: bridge extra, veth y VLAN.
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/bridges"),
        Some(json!({ "name": "sw1" })),
    );
    assert_eq!(status, 200);
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/links"),
        Some(json!({ "name": "veth-a", "peer": "veth-b" })),
    );
    assert_eq!(status, 200);
    let (status, vlan) = server.api(
        "POST",
        &format!("/api/labs/{id}/vlans"),
        Some(json!({ "parent": "lab0", "id": 20 })),
    );
    assert_eq!(status, 200, "vlan: {vlan}");
    assert_eq!(vlan["name"], "lab0.20");

    // VM con dos NICs, MAC configurable y cloud-init.
    let (status, vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "pc-1",
            "memory_mb": 256,
            "cpus": 1,
            "disk_gb": 1,
            "nics": [
                { "bridge": "lab0", "mac": null },
                { "bridge": "sw1", "mac": "52:54:00:aa:bb:01" }
            ],
            "cloud_init": { "user": "netlab", "password": "secreto-integracion" }
        })),
    );
    assert_eq!(status, 200, "crear VM: {vm}");
    assert_eq!(vm["nics"].as_array().unwrap().len(), 2);
    assert_eq!(vm["nics"][1]["bridge"], "sw1");
    assert_eq!(vm["nics"][1]["mac"], "52:54:00:aa:bb:01");
    assert_eq!(vm["cloud_init"], true);
    let seed = PathBuf::from(vm["disk"].as_str().unwrap()).with_file_name("cloud-init/seed.iso");
    assert!(
        seed.is_file(),
        "seed cloud-init generado en {}",
        seed.display()
    );
    assert!(seed.metadata().unwrap().len() > 2048);
    // cloud-init estándar: contraseña como hash SHA-512, nunca en claro.
    let ci_dir = seed.parent().unwrap();
    let user_data = std::fs::read_to_string(ci_dir.join("user-data")).unwrap();
    assert!(user_data.contains("name: \"netlab\""), "{user_data}");
    assert!(user_data.contains("hashed_passwd: \"$6$"), "{user_data}");
    assert!(
        !user_data.contains("plain_text_passwd") && !user_data.contains("secreto-integracion"),
        "la contraseña no debe escribirse en claro: {user_data}"
    );
    assert!(!user_data.contains("disable_root:"), "{user_data}");

    // Con usuario root se habilita su login (cloud-init lo bloquea por defecto).
    let (status, vm_root) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "pc-root",
            "memory_mb": 256,
            "cpus": 1,
            "disk_gb": 1,
            "nics": [],
            "offline": true,
            "cloud_init": { "user": "root", "password": "otra-clave" }
        })),
    );
    assert_eq!(status, 200, "crear VM root: {vm_root}");
    let root_data = std::fs::read_to_string(
        PathBuf::from(vm_root["disk"].as_str().unwrap()).with_file_name("cloud-init/user-data"),
    )
    .unwrap();
    assert!(root_data.contains("disable_root: false"), "{root_data}");
    assert!(root_data.contains("name: \"root\""), "{root_data}");
    assert!(root_data.contains("hashed_passwd: \"$6$"), "{root_data}");
    assert!(!root_data.contains("otra-clave"), "{root_data}");
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}/vms/pc-root"), None);
    assert_eq!(status, 200);

    // Mover una NIC de bridge desde el inspector.
    let (status, moved) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/pc-1/attach"),
        Some(json!({ "bridge": "sw1", "nic": 0 })),
    );
    assert_eq!(status, 200, "mover NIC: {moved}");
    let state = server.wait_lab(&id, "NIC 0 en sw1", |s| {
        s["vms"][0]["nics"][0]["bridge"] == "sw1"
    });
    assert_eq!(moved["nic"], 0);
    assert_eq!(moved["bridge"], "sw1");
    assert!(state["vms"][0]["nics"][0]["mac"]
        .as_str()
        .unwrap()
        .starts_with("52:54:00:"));

    // Fijar y retirar ISO.
    let iso = temp_file("fake.iso", b"no-es-una-iso-real");
    let iso_str = iso.to_string_lossy().to_string();
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/pc-1/iso"),
        Some(json!({ "iso": iso_str })),
    );
    assert_eq!(status, 200);
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/pc-1/iso"),
        Some(json!({ "iso": null })),
    );
    assert_eq!(status, 200);

    // Export / import.
    let (status, exported) = server.api("GET", &format!("/api/labs/{id}/export"), None);
    assert_eq!(status, 200);
    assert_eq!(exported["config"]["vms"].as_array().unwrap().len(), 1);
    let (status, imported) = server.api(
        "POST",
        "/api/labs/import",
        Some(json!({ "name": "Integración importada", "config": exported["config"] })),
    );
    assert_eq!(status, 200, "import: {imported}");
    let imported_id = imported["lab"]["id"].as_str().unwrap().to_string();
    assert_ne!(imported_id, id);
    let state = server.wait_lab(&imported_id, "VM importada", |s| {
        s["vms"]
            .as_array()
            .map(|v| v.len() == 1 && v[0]["name"] == "pc-1")
            .unwrap_or(false)
    });
    assert_eq!(state["vms"][0]["nics"].as_array().unwrap().len(), 2);

    // Instantáneas de topología: guardar, listar y restaurar en lab nuevo.
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/topology-snapshots"),
        Some(json!({ "name": "base" })),
    );
    assert_eq!(status, 200);
    let (status, list) = server.api("GET", &format!("/api/labs/{id}/topology-snapshots"), None);
    assert_eq!(status, 200);
    assert_eq!(list["snapshots"][0]["name"], "base");
    let (status, restored) = server.api(
        "POST",
        &format!("/api/labs/{id}/topology-snapshots/base/restore"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "restaurar topología: {restored}");
    assert_ne!(restored["lab"]["id"], id);
    assert!(restored["lab"]["name"]
        .as_str()
        .unwrap()
        .contains("restaurado"));
    let restored_id = restored["lab"]["id"].as_str().unwrap().to_string();
    server.wait_lab(&restored_id, "VM de topología restaurada", |s| {
        s["vms"].as_array().map(|v| v.len() == 1).unwrap_or(false)
    });

    // Borrado de labs y limpieza de directorios.
    for lab in [&id, &imported_id, &restored_id] {
        let (status, _) = server.api("DELETE", &format!("/api/labs/{lab}"), None);
        assert_eq!(status, 200);
    }
    let (_, labs) = server.api("GET", "/api/labs", None);
    assert_eq!(labs.as_array().unwrap().len(), 0);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let remaining = std::fs::read_dir(server.home.join("labs"))
            .map(|it| it.count())
            .unwrap_or(0);
        if remaining == 0 {
            break;
        }
        if Instant::now() > deadline {
            panic!("quedaron {remaining} directorios de laboratorio tras borrarlos");
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let _ = std::fs::remove_file(iso);
}

#[test]
fn alpine_qcow2_offline_tiny_cloud() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if !has_bin("qemu-img") {
        eprintln!("omitido: qemu-img no está instalado");
        return;
    }
    let dir = std::env::temp_dir().join(format!("netlab-it-{}-alpine-img", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir imágenes");
    let image = dir.join("alpine-3.25.1-x86_64-limine-tiny-r0.qcow2");
    let out = Command::new("qemu-img")
        .args(["create", "-f", "qcow2"])
        .arg(&image)
        .arg("1M")
        .output()
        .expect("qemu-img create");
    assert!(
        out.status.success(),
        "qemu-img create: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let fake = dir.join("no-es-qcow2.qcow2");
    std::fs::write(&fake, b"esto no es qcow2").unwrap();

    let server = Server::start("alpine");
    // El directorio de ISOs configura también las imágenes qcow2 listadas.
    let (status, saved) = server.api(
        "POST",
        "/api/settings",
        Some(json!({ "iso_dir": dir.to_string_lossy() })),
    );
    assert_eq!(status, 200, "ajustes: {saved}");
    let (status, listing) = server.api("GET", "/api/isos", None);
    assert_eq!(status, 200, "listado: {listing}");
    assert_eq!(
        listing["images"][0]["name"],
        "alpine-3.25.1-x86_64-limine-tiny-r0.qcow2"
    );

    let id = server.create_lab("Integración Alpine");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    // Imagen que no es qcow2: se rechaza sin crear la VM.
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "alpine-malo",
            "disk_image": fake.to_string_lossy(),
            "offline": true,
            "nics": []
        })),
    );
    assert_eq!(status, 400, "imagen inválida debe fallar: {err}");

    // Alpine Cloud offline: copia el qcow2, genera seed Tiny Cloud y no usa NICs.
    let (status, vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "alpine1",
            "memory_mb": 256,
            "cpus": 1,
            "disk_gb": 1,
            "disk_image": image.to_string_lossy(),
            "offline": true,
            "nics": [],
            "cloud_init": {
                "user": "alpine",
                "password": "tupassword",
                "profile": "alpine-tiny"
            }
        })),
    );
    assert_eq!(status, 200, "crear VM Alpine: {vm}");
    assert_eq!(vm["offline"], true);
    assert_eq!(vm["cloud_init"], true);
    assert_eq!(vm["cloud_init_profile"], "alpine-tiny");
    assert!(vm["nics"].as_array().unwrap().is_empty());
    assert!(vm["disk_image"]
        .as_str()
        .unwrap()
        .ends_with("alpine-3.25.1-x86_64-limine-tiny-r0.qcow2"));

    // El disco de la VM es una copia qcow2 y el original sigue intacto.
    let (status, _, disk) = server
        .request(
            "GET",
            &format!("/api/labs/{id}/vms/alpine1/disk?token={}", server.token),
            None,
            None,
            &[],
        )
        .unwrap();
    assert_eq!(status, 200);
    assert_eq!(&disk[..4], b"QFI\xfb");
    assert!(image.is_file());

    // Seed cidata con hashed_passwd para root y alpine (Tiny Cloud no lee chpasswd).
    let vm_dir = server
        .home
        .join("labs")
        .join(&id)
        .join("vms")
        .join("alpine1");
    let user_data = std::fs::read_to_string(vm_dir.join("cloud-init/user-data")).unwrap();
    assert!(user_data.contains("name: root"));
    assert!(user_data.contains("name: alpine"));
    assert!(user_data.contains("hashed_passwd: \"$6$"));
    assert!(user_data.contains("lock_passwd: false"));
    assert!(!user_data.contains("chpasswd:"));
    assert!(user_data.contains("ssh_pwauth: true"));
    let meta = std::fs::read_to_string(vm_dir.join("cloud-init/meta-data")).unwrap();
    assert!(meta.contains("local-hostname: \"alpine1\""));
    assert!(vm_dir.join("cloud-init/seed.iso").is_file());

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn borrar_nodo_vm_elimina_disco_y_no_reutiliza_restos() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if !has_bin("qemu-img") {
        eprintln!("omitido: qemu-img no está instalado");
        return;
    }
    let server = Server::start("stale-disk");
    let id = server.create_lab("Integración disco obsoleto");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });
    let (status, node) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes"),
        Some(json!({
            "name": "server", "kind": "equipment", "backend": "vm",
            "subtype": "cloud", "ports": 1,
            "vm": { "memory_mb": 128, "cpus": 1, "disk_gb": 1 }
        })),
    );
    assert_eq!(status, 200, "crear nodo VM: {node}");
    let disk = server
        .home
        .join("labs")
        .join(&id)
        .join("vms/server/disk.qcow2");
    assert!(disk.is_file(), "el disco debe existir: {}", disk.display());

    // Eliminar el nodo lógico debe borrar también su disco: si no, recrear
    // una VM con el mismo nombre reutilizaría el sistema operativo anterior.
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}/nodes/vm:server"), None);
    assert_eq!(status, 200, "eliminar nodo VM");
    assert!(!disk.exists(), "el disco debe eliminarse al borrar el nodo");

    // Un disco huérfano tampoco se reutiliza en silencio al crear una VM.
    let stale = server.home.join("labs").join(&id).join("vms/huerfana");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join("disk.qcow2"), b"QFI\xfbresto").unwrap();
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({ "name": "huerfana", "disk_gb": 1, "offline": true })),
    );
    assert_eq!(status, 400, "disco huérfano debe rechazarse: {err}");

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

#[test]
fn labs_are_autosaved_and_restored() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let mut server = Server::start("persist");
    let id = server.create_lab("Integración persistente");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    // Topología variada: bridge, veth, VLAN y una VM con dos NICs.
    for (path, body) in [
        (format!("/api/labs/{id}/bridges"), json!({ "name": "sw1" })),
        (
            format!("/api/labs/{id}/links"),
            json!({ "name": "veth-a", "peer": "veth-b" }),
        ),
        (
            format!("/api/labs/{id}/vlans"),
            json!({ "parent": "lab0", "id": 30 }),
        ),
        (
            format!("/api/labs/{id}/vms"),
            json!({
                "name": "pc-persist",
                "memory_mb": 128,
                "cpus": 1,
                "disk_gb": 1,
                "nics": [
                    { "bridge": "lab0", "mac": null },
                    { "bridge": "sw1", "mac": "52:54:00:aa:bb:02" }
                ],
                "cloud_init": null
            }),
        ),
    ] {
        let (status, value) = server.api("POST", &path, Some(body));
        assert_eq!(status, 200, "POST {path}: {value}");
    }

    // El autoguardado se escribe en el directorio del laboratorio.
    let record_path = server.home.join("labs").join(&id).join("lab.json");
    let record: Value =
        serde_json::from_slice(&std::fs::read(&record_path).expect("lab.json autoguardado"))
            .expect("lab.json válido");
    assert_eq!(record["version"], 2);
    assert_eq!(record["id"], id);
    assert_eq!(record["name"], "Integración persistente");
    assert_eq!(record["config"]["bridges"], json!(["sw1"]));
    assert_eq!(record["config"]["veths"][0]["name"], "veth-a");
    assert_eq!(record["config"]["vlans"][0]["id"], 30);
    assert_eq!(record["config"]["vms"][0]["name"], "pc-persist");
    let saved_logical = &record["config"]["logical"];
    assert!(
        saved_logical["nodes"]
            .as_array()
            .is_some_and(|n| n.iter().any(|x| x["id"] == "vm:pc-persist")),
        "la topología lógica debe persistirse: {saved_logical}"
    );
    assert!(
        saved_logical["cables"]
            .as_array()
            .is_some_and(|c| c.iter().any(|x| x["kind"] == "vm_bridge")),
        "los cables lógicos deben persistirse: {saved_logical}"
    );

    // Simula un reinicio del backend conservando el home.
    let home = server.home.clone();
    server.stop_preserving_home();
    let server = Server::start_existing(home);

    let (status, labs) = server.api("GET", "/api/labs", None);
    assert_eq!(status, 200);
    let labs = labs.as_array().expect("lista de laboratorios");
    assert_eq!(labs.len(), 1, "el laboratorio debe reaparecer: {labs:?}");
    assert_eq!(labs[0]["id"], id);
    assert_eq!(labs[0]["name"], "Integración persistente");

    // La topología y la VM vuelven; la VM queda detenida y conserva su disco.
    let state = server.wait_lab(&id, "topología restaurada", |s| {
        s["vms"].as_array().map(|v| v.len() == 1).unwrap_or(false)
            && s["bridges"]
                .as_array()
                .map(|b| b.iter().any(|x| x["name"] == "sw1"))
                .unwrap_or(false)
            && s["interfaces"]
                .as_array()
                .map(|i| {
                    i.iter().any(|x| x["name"] == "veth-a")
                        && i.iter().any(|x| x["name"] == "lab0.30")
                })
                .unwrap_or(false)
    });
    assert_eq!(state["vms"][0]["name"], "pc-persist");
    assert_eq!(state["vms"][0]["state"], "stopped");
    assert_eq!(state["vms"][0]["nics"].as_array().unwrap().len(), 2);
    assert_eq!(state["vms"][0]["nics"][1]["bridge"], "sw1");
    let restored_nodes = state["logical"]["nodes"].as_array().expect("nodos lógicos");
    assert!(restored_nodes.iter().any(|n| n["id"] == "vm:pc-persist"));
    let restored_cables = state["logical"]["cables"]
        .as_array()
        .expect("cables lógicos");
    assert!(
        restored_cables
            .iter()
            .filter(|c| c["kind"] == "vm_bridge" && c["a"]["node"] == "vm:pc-persist")
            .count()
            == 2,
        "la VM restaurada debe conservar sus dos cables: {restored_cables:?}"
    );
    let disk = state["vms"][0]["disk"].as_str().expect("ruta de disco");
    assert!(
        Path::new(disk).is_file(),
        "el disco debe conservarse: {disk}"
    );

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
    assert!(
        !record_path.exists(),
        "lab.json se borra con el laboratorio"
    );
}

#[test]
fn logical_nodes_cables_router_and_layout() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let server = Server::start("logical");
    let id = server.create_lab("Topología lógica");
    let state = server.wait_lab(&id, "nodos base", |s| {
        s["logical"]["nodes"]
            .as_array()
            .is_some_and(|n| n.iter().any(|x| x["id"] == "br:lab0"))
    });
    let nodes = state["logical"]["nodes"].as_array().expect("nodos");
    assert!(
        nodes
            .iter()
            .any(|n| n["kind"] == "internet" && n["backend"] == "uplink"),
        "Internet debe existir desde el inicio: {nodes:?}"
    );

    // Equipo (VM con 2 NICs), router netns y switch bridge.
    let (status, pc) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes"),
        Some(json!({
            "name": "pc1", "kind": "equipment", "backend": "vm",
            "subtype": "pc", "ports": 2,
            "vm": { "memory_mb": 128, "cpus": 1, "disk_gb": 1 }
        })),
    );
    assert_eq!(status, 200, "crear equipo: {pc}");
    assert_eq!(pc["id"], "vm:pc1");
    let (status, router) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes"),
        Some(json!({
            "name": "r1", "kind": "router", "backend": "netns", "ports": 2
        })),
    );
    assert_eq!(status, 200, "crear router netns: {router}");
    assert_eq!(router["id"], "rt:r1");
    let (status, sw1) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes"),
        Some(json!({
            "name": "sw1", "kind": "switch", "backend": "bridge", "ports": 4
        })),
    );
    assert_eq!(status, 200, "crear switch: {sw1}");
    let (status, sw2) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes"),
        Some(json!({
            "name": "sw2", "kind": "switch", "backend": "bridge", "ports": 2
        })),
    );
    assert_eq!(status, 200, "crear switch 2: {sw2}");

    // Cablear VM ↔ switch.
    let (status, cable_vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "vm:pc1", "port": "nic0" },
            "b": { "node": "br:sw1", "port": "p1" }
        })),
    );
    assert_eq!(status, 200, "cable VM-switch: {cable_vm}");
    assert_eq!(cable_vm["kind"], "vm_bridge");
    assert!(cable_vm["if_a"].is_string());

    // Cablear switch ↔ router netns (veth con un extremo dentro del netns).
    let (status, cable_router) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "br:sw1", "port": "p2" },
            "b": { "node": "rt:r1", "port": "p1" }
        })),
    );
    assert_eq!(status, 200, "cable switch-router: {cable_router}");
    assert_eq!(cable_router["kind"], "bridge_router");

    // Cablear VM ↔ router netns (bridge auxiliar + veth).
    let (status, cable_aux) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "vm:pc1", "port": "nic1" },
            "b": { "node": "rt:r1", "port": "p2" }
        })),
    );
    assert_eq!(status, 200, "cable VM-router: {cable_aux}");
    assert_eq!(cable_aux["kind"], "vm_router");
    assert!(cable_aux["aux_bridge"].is_string());

    // Un puerto ya ocupado no se puede reconectar a otro nodo.
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "vm:pc1", "port": "nic0" },
            "b": { "node": "br:sw2", "port": "p1" }
        })),
    );
    assert_eq!(status, 400, "puerto ocupado: {err}");

    // Configurar el router: IPs por puerto, forwarding y gateway.
    let (status, configured) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/rt:r1/config"),
        Some(json!({
            "config": { "forwarding": true, "nat": false, "default_gateway": null, "wan_port": null },
            "ports": [
                { "id": "p1", "ipv4": "10.0.0.1/24" },
                { "id": "p2", "ipv4": "10.0.1.1/24" }
            ]
        })),
    );
    assert_eq!(status, 200, "config router: {configured}");
    assert_eq!(configured["router"]["forwarding"], true);
    assert_eq!(configured["ports"][0]["ipv4"], "10.0.0.1/24");

    // Añadir/quitar NIC a una VM detenida.
    let (status, added) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/rt:r1/ports"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "añadir puerto al router: {added}");
    assert_eq!(added["port"], "p3");
    let (status, _) = server.api(
        "DELETE",
        &format!("/api/labs/{id}/nodes/rt:r1/ports/p3"),
        None,
    );
    assert_eq!(status, 200, "quitar puerto libre del router");

    // Edición «Bajo el capó»: esclavizar los extremos de un veth a dos bridges
    // crea el cable lógico equivalente.
    let (status, veth) = server.api(
        "POST",
        &format!("/api/labs/{id}/links"),
        Some(json!({ "name": "hv1", "peer": "hv2" })),
    );
    assert_eq!(status, 200, "crear veth: {veth}");
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/interfaces/hv1/master"),
        Some(json!({ "master": "sw1" })),
    );
    assert_eq!(status, 200, "esclavizar hv1");
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/interfaces/hv2/master"),
        Some(json!({ "master": "sw2" })),
    );
    assert_eq!(status, 200, "esclavizar hv2");

    let state = server.wait_lab(&id, "cables y configuración", |s| {
        s["logical"]["cables"]
            .as_array()
            .is_some_and(|c| c.iter().any(|x| x["kind"] == "vm_router"))
    });
    let cables = state["logical"]["cables"].as_array().expect("cables");
    assert!(cables.iter().any(|c| c["kind"] == "bridge_bridge"));
    let rnode = state["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "rt:r1")
        .expect("router lógico");
    assert_eq!(rnode["ports"][0]["ipv4"], "10.0.0.1/24");
    assert!(
        rnode["ports"][0]["mac"]
            .as_str()
            .is_some_and(|m| m.contains(':')),
        "el puerto del router debe exponer su MAC: {}",
        rnode["ports"]
    );
    assert!(
        rnode["ports"][0]["addresses"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == "10.0.0.1/24")),
        "el puerto del router debe exponer sus direcciones: {}",
        rnode["ports"]
    );
    let pcnode = state["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "vm:pc1")
        .expect("nodo VM lógico");
    assert!(
        pcnode["ports"][0]["mac"]
            .as_str()
            .is_some_and(|m| m.starts_with("52:54:00:")),
        "el puerto de la VM debe exponer su MAC: {}",
        pcnode["ports"]
    );
    assert_eq!(
        state["vms"][0]["nics"][0]["bridge"], "sw1",
        "la NIC de la VM debe quedar asociada al switch"
    );
    let br_if = cable_router["if_a"].as_str().expect("veth del bridge");
    assert!(
        state["interfaces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == br_if && i["master"] == "sw1"),
        "el veth switch-router debe estar esclavizado al bridge: {}",
        state["interfaces"]
    );

    // Posiciones persistidas en servidor para ambas vistas.
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/layout"),
        Some(json!({ "view": "logical", "positions": { "vm:pc1": { "x": 123.0, "y": 234.0 } } })),
    );
    assert_eq!(status, 200, "layout lógico");
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/layout"),
        Some(json!({ "view": "hood", "positions": { "br:sw1": { "x": 300.0, "y": 400.0 } } })),
    );
    assert_eq!(status, 200, "layout bajo el capó");

    // Desconectar el cable VM ↔ switch libera el puerto y elimina el tap master.
    let (status, _) = server.api(
        "DELETE",
        &format!("/api/labs/{id}/cables/{}", cable_vm["id"].as_str().unwrap()),
        None,
    );
    assert_eq!(status, 200, "desconectar cable");

    // Eliminar un nodo desconecta sus cables y borra su primitiva.
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}/nodes/br:sw2"), None);
    assert_eq!(status, 200, "eliminar switch");

    let state = server.wait_lab(&id, "layout y borrados", |s| {
        s["logical"]["nodes"]
            .as_array()
            .is_some_and(|n| !n.iter().any(|x| x["id"] == "br:sw2"))
    });
    let pc = state["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "vm:pc1")
        .expect("pc1 sigue");
    assert_eq!(pc["x"], 123.0);
    assert_eq!(state["logical"]["hood_positions"]["br:sw1"]["x"], 300.0);
    assert!(state["logical"]["cables"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["id"] != cable_vm["id"]));

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

#[test]
fn vm_console_snapshots_and_disk() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if !has_bin("qemu-system-x86_64") || !has_bin("qemu-img") {
        eprintln!("omitido: QEMU no está instalado");
        return;
    }
    let server = Server::start("vm");
    let id = server.create_lab("Integración VM");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    // ISO opcional: si NETLAB_TEST_ISO apunta a una ISO real se usa para que la
    // consola serial tenga arranque; si no, la VM igualmente enciende con TCG/KVM.
    let iso_arg = std::env::var("NETLAB_TEST_ISO")
        .ok()
        .filter(|p| Path::new(p).is_file())
        .map(|p| json!(p))
        .unwrap_or(Value::Null);
    let (status, vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm1",
            "memory_mb": 192,
            "cpus": 1,
            "disk_gb": 1,
            "iso": iso_arg,
            "nics": [{ "bridge": "lab0", "mac": null }],
            "cloud_init": null
        })),
    );
    assert_eq!(status, 200, "crear VM: {vm}");

    // El disco está en el formato qcow2 y empieza por la firma QFI\xfb.
    let (status, _, disk) = server
        .request(
            "GET",
            &format!("/api/labs/{id}/vms/vm1/disk?token={}", server.token),
            None,
            None,
            &[],
        )
        .unwrap();
    assert_eq!(status, 200);
    assert_eq!(&disk[..4], b"QFI\xfb");

    // Arrancar y comprobar que el proceso QEMU sigue vivo (PDEATHSIG correcto).
    let (status, started) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/start"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "arrancar: {started}");
    let state = server.wait_lab(&id, "VM running", |s| {
        s["vms"]
            .as_array()
            .map(|v| !v.is_empty() && v[0]["state"] == "running")
            .unwrap_or(false)
    });
    assert_eq!(state["vms"][0]["vnc"], true);
    std::thread::sleep(Duration::from_millis(900));
    let state = server.wait_lab(&id, "VM sigue running", |s| {
        s["vms"][0]["state"] == "running"
    });
    assert!(state["vms"][0]["error"].is_null());

    // Consola serial (log y socket del hub).
    let (status, _, serial) = server
        .request(
            "GET",
            &format!("/api/labs/{id}/vms/vm1/serial"),
            Some(&server.token),
            None,
            &[],
        )
        .unwrap();
    assert_eq!(status, 200);
    let serial_text = String::from_utf8_lossy(&serial);
    if iso_arg.is_string() {
        assert!(
            serial_text.contains("ISOLINUX"),
            "la consola serial no muestra el arranque: {serial_text}"
        );
    }

    // Snapshots en caliente (HMP vía QMP).
    let (status, created) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/snapshots"),
        Some(json!({ "name": "snap1" })),
    );
    assert_eq!(status, 200, "crear snapshot: {created}");
    let (status, list) = server.api("GET", &format!("/api/labs/{id}/vms/vm1/snapshots"), None);
    assert_eq!(status, 200, "listar snapshots: {list}");
    let names: Vec<&str> = list["snapshots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["snap1"],
        "solo debe aparecer el snapshot real, no el texto de la cabecera"
    );
    let (status, restored) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/snapshots/snap1/restore"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "restaurar snapshot: {restored}");
    let (status, _) = server.api(
        "DELETE",
        &format!("/api/labs/{id}/vms/vm1/snapshots/snap1"),
        None,
    );
    assert_eq!(status, 200);
    let (_, list) = server.api("GET", &format!("/api/labs/{id}/vms/vm1/snapshots"), None);
    assert_eq!(list["snapshots"].as_array().unwrap().len(), 0);

    // Un disco no se puede restaurar con la VM encendida.
    let (status, _, _) = server
        .request(
            "PUT",
            &format!("/api/labs/{id}/vms/vm1/disk"),
            Some(&server.token),
            Some(&disk),
            &[("Content-Type", "application/octet-stream")],
        )
        .unwrap();
    assert_eq!(status, 400);

    // Detener y restaurar el disco descargado.
    let (status, stopped) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/stop"),
        Some(json!({ "force": true })),
    );
    assert_eq!(status, 200, "detener: {stopped}");
    server.wait_lab(&id, "VM stopped", |s| s["vms"][0]["state"] == "stopped");

    let (status, _, uploaded) = server
        .request(
            "PUT",
            &format!("/api/labs/{id}/vms/vm1/disk"),
            Some(&server.token),
            Some(&disk),
            &[("Content-Type", "application/octet-stream")],
        )
        .unwrap();
    assert_eq!(
        status,
        200,
        "subir disco: {}",
        String::from_utf8_lossy(&uploaded)
    );
    let uploaded: Value = serde_json::from_slice(&uploaded).unwrap_or(Value::Null);
    assert_eq!(uploaded["restored"], true);
    assert_eq!(uploaded["bytes"], disk.len() as u64);

    // Un archivo que no es qcow2 se rechaza sin tocar el disco.
    let (status, _, _) = server
        .request(
            "PUT",
            &format!("/api/labs/{id}/vms/vm1/disk"),
            Some(&server.token),
            Some(b"esto no es un qcow2"),
            &[],
        )
        .unwrap();
    assert_eq!(status, 400);

    // Snapshot en frío (qemu-img) y arranque de nuevo tras restaurar disco.
    let (status, created) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/snapshots"),
        Some(json!({ "name": "frio" })),
    );
    assert_eq!(status, 200, "snapshot en frío: {created}");
    let (_, list) = server.api("GET", &format!("/api/labs/{id}/vms/vm1/snapshots"), None);
    assert_eq!(list["snapshots"], json!(["frio"]));
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/start"),
        Some(json!({})),
    );
    assert_eq!(status, 200);
    server.wait_lab(&id, "VM running de nuevo", |s| {
        s["vms"][0]["state"] == "running"
    });
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/stop"),
        Some(json!({ "force": true })),
    );
    assert_eq!(status, 200);
    server.wait_lab(&id, "VM stopped de nuevo", |s| {
        s["vms"][0]["state"] == "stopped"
    });

    // Borrar VM y laboratorio.
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}/vms/vm1"), None);
    assert_eq!(status, 200);
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

#[test]
fn uplink_without_authorization_fails_cleanly() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    // Si el entorno ya tiene la regla sudoers, el uplink podría funcionar; en ese
    // caso solo comprobamos que la respuesta es coherente y lo limpiamos.
    let server = Server::start("uplink");
    let id = server.create_lab("Integración uplink");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });
    let (status, res) = server.api(
        "POST",
        &format!("/api/labs/{id}/uplink"),
        Some(json!({ "nat": false, "host_if": "nlitest0" })),
    );
    if status == 200 {
        // Autorizado: debe existir la interfaz en el host y el helper responde.
        assert_eq!(res["ok"], true);
    } else {
        // Sin regla sudoers: error claro, sin pánico ni caída del backend.
        assert_eq!(status, 400, "respuesta inesperada del uplink: {res}");
        assert!(
            res["error"].as_str().unwrap_or("").contains("uplink"),
            "el error debe explicar el fallo de uplink: {res}"
        );
        assert_eq!(
            server
                .request("GET", "/api/health", None, None, &[])
                .unwrap()
                .0,
            200
        );
    }
    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

/// Comprueba que «open» prepara una copia sin privilegios de Wireshark y
/// dumpcap cuando el dumpcap del sistema no es ejecutable por el usuario.
#[test]
fn wireshark_plugin_open_uses_private_dumpcap_copy() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    use std::os::unix::fs::PermissionsExt;

    let tag = "ws-open";
    let base = std::env::temp_dir().join(format!("netlab-it-{}-{tag}-plugs", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("directorio temporal del test");

    // Plugin real del repositorio enlazado.
    let wireshark_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins/wireshark");
    std::os::unix::fs::symlink(&wireshark_src, base.join("wireshark")).expect("symlink wireshark");

    // Wireshark falso con un dumpcap hermano legible pero NO ejecutable: el
    // plugin debe copiarlos a su caché y ejecutar el dumpcap copiado (0755).
    let fake_prefix = base.join("fake-wireshark");
    let fake_bin = fake_prefix.join("bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let fake_ws = fake_bin.join("wireshark");
    std::fs::write(
        &fake_ws,
        r#"#!/bin/sh
set -eu
here="$(dirname "$0")"
[ -x "$here/dumpcap" ] || { echo "dumpcap no ejecutable junto a $0" >&2; exit 7; }
if [ "${1:-}" = "--version" ]; then
  echo "Wireshark FAKE"
  exit 0
fi
"$here/dumpcap" --marker >/dev/null 2>&1 || true
printf 'open ok: %s\n' "$*" >> "$NETLAB_TEST_WS_MARKER"
cat >/dev/null
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_ws, std::fs::Permissions::from_mode(0o755)).unwrap();
    let fake_dc = fake_bin.join("dumpcap");
    std::fs::write(
        &fake_dc,
        r#"#!/bin/sh
if [ "${1:-}" = "--marker" ]; then
  printf 'dumpcap-copiado\n' >> "$NETLAB_TEST_WS_MARKER"
fi
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_dc, std::fs::Permissions::from_mode(0o644)).unwrap();

    let marker = base.join("ws-open.marker");
    let orig_path = std::env::var("PATH").unwrap_or_default();
    let path_env = format!("{}:{orig_path}", fake_bin.display());
    let server = Server::start_with_env(
        tag,
        &[
            ("NETLAB_PLUGINS_DIR", base.to_string_lossy().to_string()),
            ("NETLAB_CAPTURE_SECS", "1".to_string()),
            ("PATH", path_env),
            ("DISPLAY", ":99".to_string()),
            (
                "NETLAB_TEST_WS_MARKER",
                marker.to_string_lossy().to_string(),
            ),
        ],
    );

    let id = server.create_lab("Wireshark open");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    let (status, job) = server.api(
        "POST",
        "/api/plugins/wireshark/run",
        Some(json!({
            "action": "open",
            "lab_id": id,
            "target": { "kind": "lab", "name": "" }
        })),
    );
    assert_eq!(status, 200, "lanzar open: {job}");
    let job_id = job["id"].as_str().expect("id de job").to_string();

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(text) = std::fs::read_to_string(&marker) {
            if text.contains("dumpcap-copiado") && text.contains("open ok: -k -i -") {
                break;
            }
        }
        if Instant::now() > deadline {
            let (_, current) = server.api("GET", &format!("/api/plugins/jobs/{job_id}"), None);
            panic!("open no ejecutó Wireshark con el dumpcap copiado; job: {current}");
        }
        std::thread::sleep(Duration::from_millis(80));
    }

    // La captura sigue viva hasta cerrar Wireshark o cancelar el job.
    let (status, _) = server.api(
        "POST",
        &format!("/api/plugins/jobs/{job_id}/cancel"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "cancelar open");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (_, current) = server.api("GET", &format!("/api/plugins/jobs/{job_id}"), None);
        if current["state"] != "running" {
            assert_eq!(
                current["state"], "cancelled",
                "job tras cancelar: {current}"
            );
            break;
        }
        if Instant::now() > deadline {
            panic!("tiempo agotado esperando cancelación; último: {current}");
        }
        std::thread::sleep(Duration::from_millis(80));
    }

    let cache = server.home.join("cache/wireshark-prefix");
    let mut found_copied_dumpcap = false;
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.flatten() {
            let dc = entry.path().join("bin/dumpcap");
            if let Ok(meta) = std::fs::metadata(&dc) {
                if meta.permissions().mode() & 0o111 != 0 {
                    found_copied_dumpcap = true;
                    break;
                }
            }
        }
    }
    assert!(
        found_copied_dumpcap,
        "debe existir una copia ejecutable de dumpcap en {}",
        cache.display()
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn plugin_system_and_wireshark_plugin() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    use std::os::unix::fs::PermissionsExt;

    let tag = "plugins";
    let base = std::env::temp_dir().join(format!("netlab-it-{}-{tag}-plugs", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("dir plugins temporal");

    // Plugin Wireshark real del repositorio (enlazado) + plugins de prueba.
    let wireshark_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins/wireshark");
    std::os::unix::fs::symlink(&wireshark_src, base.join("wireshark")).expect("symlink wireshark");

    let roto = base.join("roto");
    std::fs::create_dir_all(&roto).unwrap();
    std::fs::write(
        roto.join("plugin.json"),
        r#"{ "id": "roto", "name": "Plugin roto", "entry": "../fuera", "targets": ["lab"],
             "actions": [{ "id": "run", "label": "Ejecutar" }] }"#,
    )
    .unwrap();

    let lento = base.join("lento");
    std::fs::create_dir_all(&lento).unwrap();
    std::fs::write(
        lento.join("plugin.json"),
        r#"{ "id": "lento", "name": "Plugin lento", "description": "Prueba de cancelación y timeout",
             "entry": "run", "targets": ["lab"],
             "actions": [
               { "id": "wait", "label": "Esperar", "timeout_secs": 0 },
               { "id": "expire", "label": "Agotar", "timeout_secs": 1 }
             ] }"#,
    )
    .unwrap();
    let lento_run = lento.join("run");
    std::fs::write(
        &lento_run,
        "#!/usr/bin/env bash\nset -euo pipefail\necho \"lento inicio ${NETLAB_PLUGIN_ACTION}\"\nsleep 30 &\nchild=$!\ntrap 'echo lento term; kill \"$child\" 2>/dev/null || true; exit 143' TERM\nwait \"$child\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&lento_run, std::fs::Permissions::from_mode(0o755)).unwrap();

    let server = Server::start_with_env(
        tag,
        &[
            ("NETLAB_PLUGINS_DIR", base.to_string_lossy().to_string()),
            ("NETLAB_CAPTURE_SECS", "1".to_string()),
        ],
    );

    // La API de plugins exige token como el resto.
    let (status, _, _) = server
        .request("GET", "/api/plugins", None, None, &[])
        .unwrap();
    assert_eq!(status, 401);
    let (status, list) = server.api("GET", "/api/plugins", None);
    assert_eq!(status, 200, "listar plugins: {list}");
    assert!(list["dirs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d.as_str() == Some(base.to_string_lossy().as_ref())));

    let plugins = list["plugins"].as_array().expect("plugins");
    let ws = plugins
        .iter()
        .find(|p| p["id"] == "wireshark")
        .expect("plugin wireshark descubierto");
    let reqs_ok = ["python3", "tcpdump", "nsenter"]
        .iter()
        .all(|bin| has_bin(bin));
    if reqs_ok {
        assert_eq!(
            ws["available"], true,
            "wireshark debería estar disponible: {ws}"
        );
        let actions: Vec<&str> = ws["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str())
            .collect();
        assert_eq!(actions, vec!["open", "capture", "diagnose"]);
    } else {
        eprintln!("aviso: faltan requisitos de wireshark; se omite la ejecución del plugin");
    }
    let roto_info = plugins
        .iter()
        .find(|p| p["id"] == "roto")
        .expect("plugin roto");
    assert_eq!(roto_info["available"], false);
    assert!(!roto_info["problems"].as_array().unwrap().is_empty());

    // Errores de lanzamiento.
    let (status, _) = server.api(
        "POST",
        "/api/plugins/no-existe/run",
        Some(json!({ "action": "run", "lab_id": "00000000" })),
    );
    assert_eq!(status, 404);

    let id = server.create_lab("Plugins test");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    let (status, err) = server.api(
        "POST",
        "/api/plugins/roto/run",
        Some(json!({ "action": "run", "lab_id": id, "target": { "kind": "lab", "name": "" } })),
    );
    assert_eq!(status, 400, "plugin no disponible: {err}");
    assert!(err["error"]
        .as_str()
        .unwrap_or("")
        .contains("no disponible"));
    let (status, _) = server.api(
        "POST",
        "/api/plugins/lento/run",
        Some(
            json!({ "action": "no-existe", "lab_id": id, "target": { "kind": "lab", "name": "" } }),
        ),
    );
    assert_eq!(status, 400);
    let (status, _) = server.api(
        "POST",
        "/api/plugins/lento/run",
        Some(json!({ "action": "wait", "lab_id": id, "target": { "kind": "vm", "name": "fantasma" } })),
    );
    assert_eq!(status, 400);

    let wait_job = |job_id: &str, what: &str, pred: &dyn Fn(&Value) -> bool| -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let (status, job) = server.api("GET", &format!("/api/plugins/jobs/{job_id}"), None);
            assert_eq!(status, 200, "job {job_id}: {job}");
            if pred(&job) {
                return job;
            }
            if Instant::now() > deadline {
                panic!("tiempo agotado esperando {what}; último: {job}");
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    };

    // Cancelación de un plugin en ejecución: mata al grupo y marca cancelled.
    let (status, job) = server.api(
        "POST",
        "/api/plugins/lento/run",
        Some(json!({ "action": "wait", "lab_id": id, "target": { "kind": "lab", "name": "" } })),
    );
    assert_eq!(status, 200, "lanzar lento: {job}");
    let job_id = job["id"].as_str().expect("id de job").to_string();
    wait_job(&job_id, "salida inicial del plugin lento", &|j| {
        j["stdout"]
            .as_str()
            .unwrap_or("")
            .contains("lento inicio wait")
    });
    let (status, _) = server.api(
        "POST",
        &format!("/api/plugins/jobs/{job_id}/cancel"),
        Some(json!({})),
    );
    assert_eq!(status, 200);
    let cancelled = wait_job(&job_id, "cancelación", &|j| j["state"] == "cancelled");
    assert!(cancelled["error"]
        .as_str()
        .unwrap_or("")
        .contains("cancelada"));

    // Tiempo límite agotado.
    let (status, job) = server.api(
        "POST",
        "/api/plugins/lento/run",
        Some(json!({ "action": "expire", "lab_id": id, "target": { "kind": "lab", "name": "" } })),
    );
    assert_eq!(status, 200);
    let expire_id = job["id"].as_str().unwrap().to_string();
    let timed_out = wait_job(&expire_id, "timeout", &|j| j["state"] == "timeout");
    assert!(timed_out["error"]
        .as_str()
        .unwrap_or("")
        .contains("tiempo límite"));

    // Plugin Wireshark: diagnóstico y captura de prueba contra el netns real.
    if reqs_ok {
        let (status, job) = server.api(
            "POST",
            "/api/plugins/wireshark/run",
            Some(json!({ "action": "diagnose", "lab_id": id, "target": { "kind": "lab", "name": "" } })),
        );
        assert_eq!(status, 200, "lanzar diagnóstico: {job}");
        let diag_id = job["id"].as_str().unwrap().to_string();
        let diag = wait_job(&diag_id, "diagnóstico wireshark", &|j| {
            j["state"] != "running"
        });
        assert_eq!(diag["state"], "succeeded", "diagnóstico: {diag}");
        let out = diag["stdout"].as_str().unwrap_or("");
        assert!(out.contains("Plugin Wireshark de NetLab"), "salida: {out}");
        assert!(out.contains("Interfaz captura"), "salida: {out}");
        assert!(
            out.contains("lab0"),
            "el diagnóstico debe listar el netns: {out}"
        );

        // Objetivo VM: el plugin resuelve el primer tap del estado del laboratorio.
        if has_bin("qemu-img") {
            let (status, vm) = server.api(
                "POST",
                &format!("/api/labs/{id}/vms"),
                Some(json!({
                    "name": "pc-ws",
                    "memory_mb": 256,
                    "cpus": 1,
                    "disk_gb": 1,
                    "nics": [{ "bridge": "lab0", "mac": null }]
                })),
            );
            assert_eq!(status, 200, "crear VM para plugin: {vm}");
            let tap = vm["nics"][0]["tap"]
                .as_str()
                .expect("tap de la VM")
                .to_string();
            let (status, job) = server.api(
                "POST",
                "/api/plugins/wireshark/run",
                Some(json!({ "action": "diagnose", "lab_id": id, "target": { "kind": "vm", "name": "pc-ws" } })),
            );
            assert_eq!(status, 200, "diagnóstico VM: {job}");
            let vm_diag_id = job["id"].as_str().unwrap().to_string();
            let vm_diag = wait_job(&vm_diag_id, "diagnóstico VM", &|j| j["state"] != "running");
            assert_eq!(vm_diag["state"], "succeeded", "diagnóstico VM: {vm_diag}");
            let vm_out = vm_diag["stdout"].as_str().unwrap_or("");
            assert!(
                vm_out.contains(&format!("Interfaz captura:  {tap}")),
                "salida: {vm_out}"
            );
        }

        let (status, job) = server.api(
            "POST",
            "/api/plugins/wireshark/run",
            Some(json!({ "action": "capture", "lab_id": id, "target": { "kind": "bridge", "name": "lab0" } })),
        );
        assert_eq!(status, 200, "lanzar captura: {job}");
        let cap_id = job["id"].as_str().unwrap().to_string();
        let cap = wait_job(&cap_id, "captura wireshark", &|j| j["state"] != "running");
        assert_eq!(cap["state"], "succeeded", "captura: {cap}");
        let cap_out = cap["stdout"].as_str().unwrap_or("");
        assert!(cap_out.contains("Captura guardada:"), "salida: {cap_out}");
        assert!(
            cap_out.contains("Paquetes capturados:"),
            "salida: {cap_out}"
        );
        let pcap_dir = server
            .home
            .join("labs")
            .join(&id)
            .join("plugin-output/wireshark");
        let entries: Vec<_> = std::fs::read_dir(&pcap_dir)
            .expect("directorio de capturas")
            .filter_map(|e| e.ok())
            .collect();
        assert!(
            !entries.is_empty(),
            "debe existir un .pcap en {}",
            pcap_dir.display()
        );
        assert!(entries
            .iter()
            .all(|e| e.path().extension().map(|x| x == "pcap").unwrap_or(false)));

        // La lista de ejecuciones se filtra por laboratorio.
        let (status, jobs) = server.api("GET", &format!("/api/plugins/jobs?lab_id={id}"), None);
        assert_eq!(status, 200);
        let ids: Vec<&str> = jobs["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|j| j["id"].as_str())
            .collect();
        assert!(ids.contains(&diag_id.as_str()));
        assert!(ids.contains(&cap_id.as_str()));
        assert!(ids.contains(&job_id.as_str()));
        let (status, other) = server.api("GET", "/api/plugins/jobs?lab_id=00000000", None);
        assert_eq!(status, 200);
        assert!(other["jobs"].as_array().unwrap().is_empty());
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_stdio_expone_herramientas_y_habla_con_la_api() {
    use std::io::BufRead;

    let server = Server::start("mcp");
    let mut child = Command::new(BIN)
        .args(["mcp", "--port", &server.port.to_string()])
        .env("NETLAB_HOME", &server.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("lanzar servidor MCP");
    let mut stdin = child.stdin.take().expect("stdin MCP");
    let mut stdout = std::io::BufReader::new(child.stdout.take().expect("stdout MCP"));

    fn exchange(stdin: &mut impl Write, stdout: &mut impl BufRead, message: Value) -> Value {
        let line = format!("{}\n", serde_json::to_string(&message).expect("serializar"));
        stdin.write_all(line.as_bytes()).expect("escribir MCP");
        stdin.flush().expect("flush MCP");
        let mut response = String::new();
        stdout.read_line(&mut response).expect("leer MCP");
        serde_json::from_str(&response).expect("respuesta MCP JSON")
    }

    let init = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "it", "version": "1" } }
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "netlab-workstation");

    // Notificación sin id: no debe haber respuesta; el siguiente id debe responder.
    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .expect("notificación MCP");
    let list = exchange(
        &mut stdin,
        &mut stdout,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    let tools = list["result"]["tools"].as_array().expect("tools");
    assert!(tools.iter().any(|t| t["name"] == "netlab_create_lab"));
    assert!(tools.iter().any(|t| t["name"] == "netlab_add_vm"));

    let call_labs = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "netlab_list_labs", "arguments": {} }
        }),
    );
    assert_eq!(call_labs["result"]["isError"], false);
    let labs: Value = serde_json::from_str(
        call_labs["result"]["content"][0]["text"]
            .as_str()
            .expect("texto"),
    )
    .expect("labs JSON");
    assert!(labs.as_array().expect("array").is_empty());

    let missing = exchange(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "netlab_get_lab", "arguments": {} }
        }),
    );
    assert_eq!(missing["result"]["isError"], true);

    if userns_available() {
        let created = exchange(
            &mut stdin,
            &mut stdout,
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "netlab_create_lab", "arguments": { "name": "MCP Test" } }
            }),
        );
        assert_eq!(created["result"]["isError"], false, "crear lab: {created}");
        let lab: Value = serde_json::from_str(
            created["result"]["content"][0]["text"]
                .as_str()
                .expect("texto"),
        )
        .expect("lab JSON");
        let id = lab["id"].as_str().expect("id lab").to_string();

        let state = server.wait_lab(&id, "bridge lab0", |s| {
            s["bridges"].as_array().is_some_and(|b| !b.is_empty())
        });
        assert_eq!(state["lab_id"], id);

        let deleted = exchange(
            &mut stdin,
            &mut stdout,
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "netlab_delete_lab", "arguments": { "lab_id": id } }
            }),
        );
        assert_eq!(deleted["result"]["isError"], false, "borrar lab: {deleted}");
    }

    drop(stdin);
    let status = child.wait().expect("esperar MCP");
    assert!(
        status.success(),
        "el servidor MCP debe salir limpio al cerrar stdin"
    );
}

#[test]
fn iso_upload_endpoint() {
    let server = Server::start("iso-upload");
    let token = server.token.clone();
    let upload = |name: &str, body: &[u8]| {
        let path = format!("/api/isos/upload?name={name}");
        let (status, _, resp) = server
            .request(
                "POST",
                &path,
                Some(&token),
                Some(body),
                &[("Content-Type", "application/octet-stream")],
            )
            .expect("subida de ISO");
        (status, String::from_utf8_lossy(&resp).to_string())
    };

    // Sin directorio configurado se crea <home>/isos y se guarda el ajuste.
    let (status, body) = upload("debian.iso", b"ISO falsa de prueba");
    assert_eq!(status, 200, "subida ISO: {body}");
    let isos_dir = server.home.join("isos");
    let saved = isos_dir.join("debian.iso");
    assert_eq!(std::fs::read(&saved).unwrap(), b"ISO falsa de prueba");
    let (_, settings) = server.api("GET", "/api/settings", None);
    assert_eq!(
        settings["iso_dir"].as_str(),
        Some(isos_dir.to_string_lossy().as_ref())
    );
    let (_, listing) = server.api("GET", "/api/isos", None);
    assert!(listing["isos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "debian.iso"));

    // Nombres con ruta o extensión no admitida: 400.
    assert_eq!(upload("../fuera.iso", b"x").0, 400);
    assert_eq!(upload("script.sh", b"x").0, 400);

    // Un qcow2 con firma inválida se rechaza sin dejar archivo ni temporal.
    assert_eq!(upload("malo.qcow2", b"esto no es qcow2").0, 400);
    assert!(!isos_dir.join("malo.qcow2").exists());
    assert!(!isos_dir.join(".malo.qcow2.upload").exists());

    // Un qcow2 con firma válida se acepta.
    let (status, body) = upload("base.qcow2", b"QFI\xfb resto");
    assert_eq!(status, 200, "subida qcow2: {body}");

    // No se sobrescribe sin overwrite; con overwrite=true sí.
    assert_eq!(upload("debian.iso", b"otra").0, 400);
    assert_eq!(upload("debian.iso&overwrite=true", b"otra").0, 200);
    assert_eq!(std::fs::read(&saved).unwrap(), b"otra");
}

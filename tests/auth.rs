//! Autenticación, token, CSRF, cabeceras de seguridad y rutas de UI.

mod common;
use common::*;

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

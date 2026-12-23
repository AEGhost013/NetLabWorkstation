//! Uplink autorizado: fallo limpio sin regla sudoers.

mod common;
use common::*;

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

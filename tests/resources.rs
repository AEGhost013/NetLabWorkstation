//! Explorador de recursos: navegación y gestión de la biblioteca local.

mod common;
use common::*;

#[test]
fn navega_y_gestiona_la_biblioteca_de_recursos() {
    let server = Server::start("resources-nav");
    let base = server.home.join("recursos");
    assert!(base.join("isos").is_dir());
    assert!(base.join("discos").is_dir());
    assert!(base.join("topologias").is_dir());
    std::fs::write(base.join("isos/debian.iso"), b"iso").unwrap();

    // Listado de la raíz y de una categoría.
    let (status, root) = server.api("GET", "/api/resources", None);
    assert_eq!(status, 200, "listado raíz: {root}");
    assert_eq!(root["current"], "");
    assert_eq!(
        root["root"],
        base.canonicalize().unwrap().to_string_lossy().as_ref()
    );
    assert_eq!(root["parent"], Value::Null);
    let names: Vec<&str> = root["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["discos", "isos", "topologias"]);

    let (status, isos) = server.api("GET", "/api/resources?path=isos", None);
    assert_eq!(status, 200, "listado isos: {isos}");
    assert_eq!(isos["parent"], "");
    let entry = &isos["entries"][0];
    assert_eq!(entry["name"], "debian.iso");
    assert_eq!(entry["path"], "isos/debian.iso");
    assert_eq!(entry["kind"], "iso");
    assert_eq!(entry["size"], 3);

    let (status, tree) = server.api("GET", "/api/resources/tree", None);
    assert_eq!(status, 200, "árbol: {tree}");
    assert_eq!(tree["tree"].as_array().unwrap().len(), 3);

    // Crear carpeta, renombrar, mover y copiar.
    let (status, dir) = server.api(
        "POST",
        "/api/resources/mkdir",
        Some(json!({ "path": "isos/debian" })),
    );
    assert_eq!(status, 200, "mkdir: {dir}");
    assert_eq!(dir["path"], "isos/debian");
    assert_eq!(dir["kind"], "dir");

    let (status, renamed) = server.api(
        "POST",
        "/api/resources/rename",
        Some(json!({ "path": "isos/debian", "name": "debian-13" })),
    );
    assert_eq!(status, 200, "rename: {renamed}");
    assert_eq!(renamed["path"], "isos/debian-13");

    let (status, moved) = server.api(
        "POST",
        "/api/resources/move",
        Some(json!({ "from": "isos/debian-13", "to": "discos" })),
    );
    assert_eq!(status, 200, "move: {moved}");
    assert_eq!(moved["path"], "discos/debian-13");

    let (status, copied) = server.api(
        "POST",
        "/api/resources/copy",
        Some(json!({ "from": "isos/debian.iso", "to": "discos" })),
    );
    assert_eq!(status, 200, "copy: {copied}");
    assert_eq!(copied["path"], "discos/debian.iso");
    assert!(base.join("discos/debian.iso").is_file());

    // Errores de validación y protección de categorías.
    let (status, err) = server.api(
        "POST",
        "/api/resources/mkdir",
        Some(json!({ "path": "../fuera" })),
    );
    assert_eq!(status, 400, "traversal: {err}");
    assert!(err["error"].as_str().unwrap().contains("inválida"));

    let (status, err) = server.api(
        "POST",
        "/api/resources/delete",
        Some(json!({ "path": "isos" })),
    );
    assert_eq!(status, 400, "proteger isos: {err}");
    assert!(base.join("isos").is_dir());

    let (status, err) = server.api("GET", "/api/resources?path=noexiste", None);
    assert_eq!(status, 404, "no encontrado: {err}");

    // Eliminar archivo y carpeta.
    let (status, _) = server.api(
        "POST",
        "/api/resources/delete",
        Some(json!({ "path": "discos/debian.iso" })),
    );
    assert_eq!(status, 200);
    assert!(!base.join("discos/debian.iso").exists());

    let (status, _) = server.api(
        "POST",
        "/api/resources/delete",
        Some(json!({ "path": "discos/debian-13" })),
    );
    assert_eq!(status, 200);
    assert!(!base.join("discos/debian-13").exists());
}

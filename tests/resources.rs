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
    assert!(base.join("planos").is_dir());
    assert!(base.join("presupuestos").is_dir());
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
    assert_eq!(
        names,
        vec!["discos", "isos", "planos", "presupuestos", "topologias"]
    );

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
    assert_eq!(tree["tree"].as_array().unwrap().len(), 5);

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

#[test]
fn sube_descarga_y_valida_archivos_de_la_biblioteca() {
    let server = Server::start("resources-files");
    let base = server.home.join("recursos");
    let token = server.token.clone();
    let upload = |dir: &str, name: &str, overwrite: bool, body: &[u8]| {
        let path = format!(
            "/api/resources/upload?dir={dir}&name={name}{}",
            if overwrite { "&overwrite=true" } else { "" }
        );
        let (status, _, resp) = server
            .request(
                "POST",
                &path,
                Some(&token),
                Some(body),
                &[("Content-Type", "application/octet-stream")],
            )
            .expect("subida de recurso");
        (status, String::from_utf8_lossy(&resp).to_string())
    };

    // ISO válida en isos/.
    let (status, body) = upload("isos", "debian.iso", false, b"ISO de prueba");
    assert_eq!(status, 200, "subida iso: {body}");
    assert_eq!(
        std::fs::read(base.join("isos/debian.iso")).unwrap(),
        b"ISO de prueba"
    );

    // qcow2: firma inválida rechazada sin dejar temporales; válida aceptada.
    assert_eq!(upload("discos", "malo.qcow2", false, b"no es qcow2").0, 400);
    assert!(!base.join("discos/malo.qcow2").exists());
    assert!(!base.join("discos/.malo.qcow2.upload").exists());
    let (status, _) = upload("discos", "base.qcow2", false, b"QFI\xfbresto");
    assert_eq!(status, 200);
    assert_eq!(
        std::fs::read(base.join("discos/base.qcow2")).unwrap(),
        b"QFI\xfbresto"
    );

    // JSON inválido rechazado; topología válida aceptada.
    assert_eq!(upload("topologias", "rota.json", false, b"{no-json").0, 400);
    assert!(!base.join("topologias/rota.json").exists());
    let (status, _) = upload(
        "topologias",
        "valida.json",
        false,
        br#"{"format":"netlab-lab","config":{"vms":[],"bridges":[],"links":[],"vlans":[]}}"#,
    );
    assert_eq!(status, 200);

    // Extensión no admitida, traversal y sobreescritura.
    assert_eq!(upload("isos", "script.sh", false, b"x").0, 400);
    assert_eq!(upload("../fuera", "x.iso", false, b"x").0, 400);
    assert_eq!(upload("noexiste", "x.iso", false, b"x").0, 404);
    assert_eq!(upload("isos", "debian.iso", false, b"otra").0, 400);
    assert_eq!(upload("isos", "debian.iso", true, b"otra").0, 200);
    assert_eq!(
        std::fs::read(base.join("isos/debian.iso")).unwrap(),
        b"otra"
    );

    // La API de ISOs existente ve las ISOs de la biblioteca.
    let (_, listing) = server.api("GET", "/api/isos", None);
    assert!(listing["isos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "debian.iso"));
    assert!(listing["images"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["name"] == "base.qcow2"));

    // Descarga en streaming y rechazo de traversal.
    let (status, _, bytes) = server
        .request(
            "GET",
            "/api/resources/download?path=isos/debian.iso",
            Some(&token),
            None,
            &[],
        )
        .expect("descarga");
    assert_eq!(status, 200);
    assert_eq!(bytes, b"otra");
    let (status, _, _) = server
        .request(
            "GET",
            "/api/resources/download?path=../session.token",
            Some(&token),
            None,
            &[],
        )
        .unwrap();
    assert_eq!(status, 400);
}

#[test]
fn reubica_subidas_fuera_de_su_categoria() {
    let server = Server::start("resources-categoria");
    let base = server.home.join("recursos");
    let token = server.token.clone();
    let upload = |dir: &str, name: &str, body: &[u8]| {
        let path = format!("/api/resources/upload?dir={dir}&name={name}");
        let (status, _, resp) = server
            .request(
                "POST",
                &path,
                Some(&token),
                Some(body),
                &[("Content-Type", "application/octet-stream")],
            )
            .expect("subida de recurso");
        (
            status,
            serde_json::from_slice::<Value>(&resp).unwrap_or(Value::Null),
        )
    };

    // qcow2 subido en la raíz se ubica en discos/.
    let (status, entry) = upload("", "base.qcow2", b"QFI\xfbresto");
    assert_eq!(status, 200, "qcow2 en raíz: {entry}");
    assert_eq!(entry["path"], "discos/base.qcow2");
    assert!(base.join("discos/base.qcow2").is_file());
    assert!(!base.join("base.qcow2").exists());

    // ISO subida desde otra categoría se ubica en isos/.
    let (status, entry) = upload("discos", "debian.iso", b"ISO");
    assert_eq!(status, 200, "iso en discos: {entry}");
    assert_eq!(entry["path"], "isos/debian.iso");
    assert!(base.join("isos/debian.iso").is_file());

    // JSON desde una carpeta ajena se ubica en topologias/.
    let (status, _) = server.api(
        "POST",
        "/api/resources/mkdir",
        Some(json!({ "path": "varios" })),
    );
    assert_eq!(status, 200);
    let (status, entry) = upload(
        "varios",
        "lab.json",
        br#"{"format":"netlab-lab","config":{}}"#,
    );
    assert_eq!(status, 200, "json en varios: {entry}");
    assert_eq!(entry["path"], "topologias/lab.json");
    assert!(base.join("topologias/lab.json").is_file());

    // Dentro de la categoría correcta se respeta la subcarpeta.
    let (status, _) = server.api(
        "POST",
        "/api/resources/mkdir",
        Some(json!({ "path": "discos/linux" })),
    );
    assert_eq!(status, 200);
    let (status, entry) = upload("discos/linux", "otro.qcow2", b"QFI\xfbresto");
    assert_eq!(status, 200, "qcow2 en subcarpeta: {entry}");
    assert_eq!(entry["path"], "discos/linux/otro.qcow2");
    assert!(base.join("discos/linux/otro.qcow2").is_file());

    // Las colisiones se comprueban en la carpeta de categoría destino.
    let (status, entry) = upload("isos", "base.qcow2", b"QFI\xfbresto");
    assert_eq!(status, 400, "colisión en discos: {entry}");
}

#[test]
fn exporta_e_importa_topologias_desde_la_biblioteca() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let server = Server::start("resources-topo");
    let lab_id = server.create_lab("Origen");
    let (status, err) = server.api(
        "POST",
        "/api/resources/export-lab",
        Some(json!({
            "lab_id": lab_id,
            "path": "topologias/origen.json",
            "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar topología: {err}");
    assert_eq!(err["kind"], "topology");
    assert!(server
        .home
        .join("recursos/topologias/origen.json")
        .is_file());

    // Sin overwrite no se pisa; con overwrite sí.
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-lab",
        Some(json!({ "lab_id": lab_id, "path": "topologias/origen.json" })),
    );
    assert_eq!(status, 400);
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-lab",
        Some(json!({
            "lab_id": lab_id,
            "path": "topologias/origen.json",
            "overwrite": true
        })),
    );
    assert_eq!(status, 200);

    // Importar como laboratorio nuevo.
    let (status, imported) = server.api(
        "POST",
        "/api/resources/import-topology",
        Some(json!({ "path": "topologias/origen.json", "name": "Importado" })),
    );
    assert_eq!(status, 200, "importar topología: {imported}");
    let new_id = imported["lab"]["id"].as_str().unwrap().to_string();
    assert_ne!(new_id, lab_id);
    assert_eq!(imported["lab"]["name"], "Importado");

    // Ruta fuera de la biblioteca rechazada.
    let (status, _) = server.api(
        "POST",
        "/api/resources/import-topology",
        Some(json!({ "path": "../settings.json" })),
    );
    assert_eq!(status, 400);

    let (status, _) = server.api("DELETE", &format!("/api/labs/{new_id}"), None);
    assert_eq!(status, 200);
    let (status, _) = server.api("DELETE", &format!("/api/labs/{lab_id}"), None);
    assert_eq!(status, 200);
}

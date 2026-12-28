//! Laboratorio realista: plano 2D, conectores, presupuesto y persistencia.

mod common;
use common::*;

fn create_realistic_lab(server: &Server, name: &str) -> String {
    let (status, lab) = server.api(
        "POST",
        "/api/labs",
        Some(json!({ "name": name, "lab_type": "realistic" })),
    );
    assert_eq!(status, 200, "crear lab realista: {lab}");
    assert_eq!(lab["lab_type"], "realistic");
    lab["id"].as_str().expect("id del lab").to_string()
}

#[test]
fn plano_realista_conectores_bom_y_persistencia() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let mut server = Server::start("realistic");
    let id = create_realistic_lab(&server, "Plano realista");

    // Dos switches para cablear sin depender de discos de VM.
    for name in ["sw1", "sw2"] {
        let (status, node) = server.api(
            "POST",
            &format!("/api/labs/{id}/nodes"),
            Some(json!({
                "name": name, "kind": "switch", "backend": "bridge", "ports": 2
            })),
        );
        assert_eq!(status, 200, "crear {name}: {node}");
    }
    let (status, cable) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "br:sw1", "port": "p1" },
            "b": { "node": "br:sw2", "port": "p1" }
        })),
    );
    assert_eq!(status, 200, "cable entre switches: {cable}");
    let cable_id = cable["id"].as_str().expect("id del cable").to_string();

    // Conector físico declarado en un puerto (y opción de limpiarlo).
    let (status, updated) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/ports/p1/connector"),
        Some(json!({ "connector": "sfp" })),
    );
    assert_eq!(status, 200, "declarar conector: {updated}");
    assert_eq!(updated["connector"], "sfp");
    let state = server.wait_lab(&id, "conector del puerto", |s| {
        s["logical"]["nodes"].as_array().is_some_and(|nodes| {
            nodes.iter().any(|n| {
                n["id"] == "br:sw1"
                    && n["ports"]
                        .as_array()
                        .is_some_and(|p| p.iter().any(|p| p["connector"] == "sfp"))
            })
        })
    });
    assert!(state["logical"]["realistic"].is_object());

    // Plano válido con escala, sala, paredes, interferencias, equipo, ruta y costos.
    let plan = json!({
        "scale_m_per_cell": 0.5,
        "room_width_m": 12.0,
        "room_height_m": 8.0,
        "walls": [
            { "id": "w1", "label": "Pared norte", "a": { "x": 0.0, "y": 2.0 }, "b": { "x": 12.0, "y": 2.0 }, "kind": "wall" },
            { "id": "d1", "label": "Puerta", "a": { "x": 5.0, "y": 2.0 }, "b": { "x": 6.0, "y": 2.0 }, "kind": "door" }
        ],
        "interference": [
            { "id": "emi1", "label": "Motor", "center": { "x": 4.0, "y": 4.0 }, "radius_m": 1.2 }
        ],
        "equipment": {
            "br:sw1": { "x": 1.0, "y": 1.0 },
            "br:sw2": { "x": 9.0, "y": 3.0 }
        },
        "cables": {
            cable_id.clone(): {
                "medium": "utp_cat6",
                "waypoints": [{ "x": 1.0, "y": 3.0 }, { "x": 9.0, "y": 3.0 }],
                "slack_m": 1.5
            }
        },
        "equipment_costs": {
            "br:sw1": 120.0,
            "br:sw2": 130.0
        }
    });
    let (status, saved) = server.api(
        "POST",
        &format!("/api/labs/{id}/realistic/plan"),
        Some(json!({ "plan": plan })),
    );
    assert_eq!(status, 200, "guardar plan: {saved}");
    assert_eq!(saved["scale_m_per_cell"], 0.5);
    assert_eq!(saved["walls"].as_array().unwrap().len(), 2);
    assert_eq!(saved["cables"][&cable_id]["medium"], "utp_cat6");

    // Validación del plano: escala, pared fuera de la sala y costo negativo.
    for (label, bad) in [
        (
            "escala",
            json!({ "scale_m_per_cell": 0.0, "room_width_m": 10.0, "room_height_m": 8.0 }),
        ),
        (
            "pared fuera",
            json!({
                "scale_m_per_cell": 1.0, "room_width_m": 10.0, "room_height_m": 8.0,
                "walls": [{ "id": "w", "label": "Fuera", "a": { "x": 0.0, "y": 0.0 }, "b": { "x": 20.0, "y": 0.0 }, "kind": "wall" }]
            }),
        ),
        (
            "costo negativo",
            json!({
                "scale_m_per_cell": 1.0, "room_width_m": 10.0, "room_height_m": 8.0,
                "equipment_costs": { "br:sw1": -5.0 }
            }),
        ),
    ] {
        let (status, err) = server.api(
            "POST",
            &format!("/api/labs/{id}/realistic/plan"),
            Some(json!({ "plan": bad })),
        );
        assert_eq!(status, 400, "plan inválido ({label}): {err}");
    }

    // Exportación del presupuesto en CSV, JSON y Markdown a la biblioteca.
    let csv_path = "presupuestos/plano-realista.csv";
    let (status, csv_entry) = server.api(
        "POST",
        "/api/resources/export-bom",
        Some(json!({
            "lab_id": id, "path": csv_path, "format": "csv", "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar CSV: {csv_entry}");
    assert_eq!(csv_entry["kind"], "budget");
    let csv = std::fs::read_to_string(server.home.join("recursos").join(csv_path)).unwrap();
    assert!(csv.contains("UTP Cat6;"), "CSV con cables: {csv}");
    assert!(csv.contains("TOTAL;"), "CSV con total: {csv}");
    assert!(csv.contains("120,00"), "CSV con costo de equipo: {csv}");

    let (status, _) = server.api(
        "POST",
        "/api/resources/export-bom",
        Some(json!({
            "lab_id": id, "path": csv_path, "format": "csv", "overwrite": false
        })),
    );
    assert_eq!(status, 400, "sin overwrite no sobrescribe");

    let md_path = "presupuestos/plano-realista.md";
    let (status, md_entry) = server.api(
        "POST",
        "/api/resources/export-bom",
        Some(json!({
            "lab_id": id, "path": md_path, "format": "markdown", "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar Markdown: {md_entry}");
    let md = std::fs::read_to_string(server.home.join("recursos").join(md_path)).unwrap();
    assert!(md.contains("# Presupuesto — Plano realista"));
    assert!(md.contains("| UTP Cat6 |"));

    let json_path = "presupuestos/plano-realista.json";
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-bom",
        Some(json!({
            "lab_id": id, "path": json_path, "format": "json", "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar JSON");
    let budget: Value = serde_json::from_slice(
        &std::fs::read(server.home.join("recursos").join(json_path)).unwrap(),
    )
    .unwrap();
    assert_eq!(budget["format"], "netlab-budget");
    assert_eq!(budget["lab"], "Plano realista");
    assert!(budget["total_eur"].as_f64().unwrap() > 250.0);

    // Formato/extensión incoherentes se rechazan.
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-bom",
        Some(json!({
            "lab_id": id, "path": "presupuestos/malo.csv", "format": "json", "overwrite": true
        })),
    );
    assert_eq!(status, 400);

    // El export del laboratorio conserva el plano y el conector declarado.
    let (status, exported) = server.api("GET", &format!("/api/labs/{id}/export"), None);
    assert_eq!(status, 200, "export lab");
    assert_eq!(
        exported["config"]["logical"]["realistic"]["scale_m_per_cell"],
        0.5
    );
    assert_eq!(
        exported["config"]["logical"]["realistic"]["cables"][&cable_id]["medium"],
        "utp_cat6"
    );
    let sw1 = exported["config"]["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "br:sw1")
        .unwrap();
    assert_eq!(sw1["ports"][0]["connector"], "sfp");

    // Autoguardado en disco y restauración tras reiniciar el backend.
    let record_path = server.home.join("labs").join(&id).join("lab.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let saved_plan = std::fs::read(&record_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|record| {
                record["config"]["logical"]["realistic"]
                    .as_object()
                    .cloned()
            });
        if saved_plan
            .as_ref()
            .is_some_and(|plan| plan.get("cables").is_some())
        {
            break;
        }
        if Instant::now() > deadline {
            panic!("lab.json no autoguardó el plano realista a tiempo");
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let home = server.home.clone();
    server.stop_preserving_home();
    let server = Server::start_existing(home);
    let state = server.wait_lab(&id, "plano realista restaurado", |s| {
        s["logical"]["realistic"]["scale_m_per_cell"] == 0.5
            && s["logical"]["realistic"]["cables"][&cable_id]["medium"] == "utp_cat6"
    });
    assert_eq!(state["logical"]["realistic"]["room_width_m"], 12.0);
    assert_eq!(state["logical"]["realistic"]["walls"][0]["id"], "w1");
    assert_eq!(
        state["logical"]["realistic"]["interference"][0]["id"],
        "emi1"
    );
    assert_eq!(
        state["logical"]["realistic"]["equipment_costs"]["br:sw1"],
        120.0
    );
    let sw1 = state["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "br:sw1")
        .unwrap();
    assert_eq!(sw1["ports"][0]["connector"], "sfp");

    // Limpiar el conector lo devuelve a «sin declarar».
    let (status, cleared) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/ports/p1/connector"),
        Some(json!({ "connector": null })),
    );
    assert_eq!(status, 200, "limpiar conector: {cleared}");
    assert!(cleared["connector"].is_null());

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

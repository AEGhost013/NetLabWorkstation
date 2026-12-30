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
        Some(json!({ "connector": "sfp_plus" })),
    );
    assert_eq!(status, 200, "declarar conector: {updated}");
    assert_eq!(updated["connector"], "sfp_plus");
    let state = server.wait_lab(&id, "conector del puerto", |s| {
        s["logical"]["nodes"].as_array().is_some_and(|nodes| {
            nodes.iter().any(|n| {
                n["id"] == "br:sw1"
                    && n["ports"]
                        .as_array()
                        .is_some_and(|p| p.iter().any(|p| p["connector"] == "sfp_plus"))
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
            "br:sw2": { "x": 9.0, "y": 1.0 }
        },
        "cables": {
            cable_id.clone(): {
                "medium": "fiber_multimode",
                "waypoints": [{ "x": 4.0, "y": 1.5 }, { "x": 7.0, "y": 1.5 }],
                "slack_m": 1.5,
                "custom": null
            }
        },
        "labor_hours": 2.0,
        "labor_rate_eur": 30.0,
        "discount_percent": 10.0,
        "tax_percent": 21.0,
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
    assert_eq!(saved["cables"][&cable_id]["medium"], "fiber_multimode");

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
    assert!(csv.contains("Fibra Multimodo"), "CSV con cables: {csv}");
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
    assert!(md.contains("Fibra Multimodo"));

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
        "fiber_multimode"
    );
    let sw1 = exported["config"]["logical"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "br:sw1")
        .unwrap();
    assert_eq!(sw1["ports"][0]["connector"], "sfp_plus");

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
            && s["logical"]["realistic"]["cables"][&cable_id]["medium"] == "fiber_multimode"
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
    assert_eq!(sw1["ports"][0]["connector"], "sfp_plus");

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

#[test]
fn plano_realista_forzar_exportar_importar_e_inferir_medio() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let server = Server::start("realistic-plan");
    let id = create_realistic_lab(&server, "Plano importable");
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
    // Conectores RJ45 en ambos extremos: el cable recibe UTP Cat6 automáticamente.
    for (node, port) in [("br:sw1", "p1"), ("br:sw2", "p1")] {
        let (status, updated) = server.api(
            "POST",
            &format!(
                "/api/labs/{id}/nodes/{}/ports/{port}/connector",
                node.replace(':', "%3A")
            ),
            Some(json!({ "connector": "rj45" })),
        );
        assert_eq!(status, 200, "conector {node}:{port}: {updated}");
    }
    let (status, cable) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "br:sw1", "port": "p1" },
            "b": { "node": "br:sw2", "port": "p1" }
        })),
    );
    assert_eq!(status, 200, "cable compatible: {cable}");
    let cable_id = cable["id"].as_str().unwrap().to_string();
    let state = server.wait_lab(&id, "medio inferido", |s| {
        s["logical"]["realistic"]["cables"][&cable_id]["medium"] == "utp_cat6"
    });
    assert_eq!(
        state["logical"]["realistic"]["cables"][&cable_id]["medium"],
        "utp_cat6"
    );

    // Conectores incompatibles entre puertos: se rechaza y no queda cable.
    for (node, port, connector) in [("br:sw1", "p2", "rj45"), ("br:sw2", "p2", "sfp")] {
        let (status, _) = server.api(
            "POST",
            &format!(
                "/api/labs/{id}/nodes/{}/ports/{port}/connector",
                node.replace(':', "%3A")
            ),
            Some(json!({ "connector": connector })),
        );
        assert_eq!(status, 200);
    }
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "br:sw1", "port": "p2" },
            "b": { "node": "br:sw2", "port": "p2" }
        })),
    );
    assert_eq!(status, 400, "conectores incompatibles: {err}");
    let state = server.wait_lab(&id, "sin cable incompatible", |s| {
        s["logical"]["cables"]
            .as_array()
            .is_some_and(|cables| cables.len() == 1)
    });
    assert_eq!(state["logical"]["cables"].as_array().unwrap().len(), 1);

    // Plano con un error crítico (cruce de pared): se rechaza sin force y se
    // admite con force=true, quedando la alerta visible.
    let bad_plan = json!({
        "scale_m_per_cell": 0.5,
        "room_width_m": 10.0,
        "room_height_m": 6.0,
        "walls": [{
            "id": "w1", "label": "Pared central",
            "a": { "x": 5.0, "y": 0.0 }, "b": { "x": 5.0, "y": 6.0 }, "kind": "wall"
        }],
        "equipment": {
            "br:sw1": { "x": 1.0, "y": 1.0 },
            "br:sw2": { "x": 8.0, "y": 1.0 }
        },
        "cables": { cable_id.clone(): { "medium": "utp_cat6" } }
    });
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/realistic/plan"),
        Some(json!({ "plan": bad_plan })),
    );
    assert_eq!(status, 400, "error crítico sin force: {err}");
    let (status, forced) = server.api(
        "POST",
        &format!("/api/labs/{id}/realistic/plan"),
        Some(json!({ "plan": bad_plan, "force": true })),
    );
    assert_eq!(status, 200, "guardar con force: {forced}");
    let state = server.wait_lab(&id, "plano forzado", |s| {
        s["logical"]["realistic"]["walls"][0]["id"] == "w1"
    });
    assert_eq!(state["logical"]["realistic"]["scale_m_per_cell"], 0.5);

    // Exportación del plano aislado en SVG y JSON.
    let (status, svg_entry) = server.api(
        "POST",
        "/api/resources/export-plan",
        Some(json!({
            "lab_id": id, "path": "planos/sala.svg", "format": "svg", "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar SVG: {svg_entry}");
    assert_eq!(svg_entry["kind"], "plan");
    let svg = std::fs::read_to_string(server.home.join("recursos/planos/sala.svg")).unwrap();
    assert!(svg.starts_with("<?xml"));
    assert!(svg.contains("<svg"));
    assert!(svg.contains("Pared central"));

    let (status, json_entry) = server.api(
        "POST",
        "/api/resources/export-plan",
        Some(json!({
            "lab_id": id, "path": "planos/sala.json", "format": "json", "overwrite": false
        })),
    );
    assert_eq!(status, 200, "exportar JSON: {json_entry}");
    assert_eq!(json_entry["kind"], "plan");
    let plan_file: Value = serde_json::from_slice(
        &std::fs::read(server.home.join("recursos/planos/sala.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(plan_file["format"], "netlab-plan");
    assert_eq!(plan_file["plan"]["room_width_m"], 10.0);

    // Formato/extensión incoherentes y rutas fuera de planos/ se rechazan.
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-plan",
        Some(json!({
            "lab_id": id, "path": "planos/malo.svg", "format": "json", "overwrite": true
        })),
    );
    assert_eq!(status, 400);
    let (status, _) = server.api(
        "POST",
        "/api/resources/export-plan",
        Some(json!({
            "lab_id": id, "path": "presupuestos/fuera.svg", "format": "svg", "overwrite": true
        })),
    );
    assert_eq!(status, 400);

    // Importar el JSON exportado reemplaza el plano (los errores críticos del
    // plano importado se rechazan sin force).
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/realistic/plan"),
        Some(json!({
            "plan": {
                "scale_m_per_cell": 1.0, "room_width_m": 8.0, "room_height_m": 6.0
            }
        })),
    );
    assert_eq!(status, 200);
    let (status, err) = server.api(
        "POST",
        "/api/resources/import-plan",
        Some(json!({ "lab_id": id, "path": "planos/sala.json" })),
    );
    assert_eq!(status, 400, "importar plano con errores críticos: {err}");
    let (status, _) = server.api(
        "POST",
        "/api/resources/import-plan",
        Some(json!({ "lab_id": id, "path": "planos/sala.json", "force": true })),
    );
    assert_eq!(status, 200, "importar con force");

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

#[test]
fn netem_real_observado_y_reaplicado_al_cambiar_conector() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if Command::new("tc")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_err()
    {
        eprintln!("omitido: tc no está disponible en este entorno");
        return;
    }

    let server = Server::start("realistic-netem");
    let id = create_realistic_lab(&server, "Netem real");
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
    // Conectores RJ45 compatibles con cobre UTP Cat6.
    for node in ["br:sw1", "br:sw2"] {
        let (status, updated) = server.api(
            "POST",
            &format!(
                "/api/labs/{id}/nodes/{}/ports/p1/connector",
                node.replace(':', "%3A")
            ),
            Some(json!({ "connector": "rj45" })),
        );
        assert_eq!(status, 200, "conector {node}: {updated}");
    }
    let (status, cable) = server.api(
        "POST",
        &format!("/api/labs/{id}/cables"),
        Some(json!({
            "a": { "node": "br:sw1", "port": "p1" },
            "b": { "node": "br:sw2", "port": "p1" }
        })),
    );
    assert_eq!(status, 200, "cable: {cable}");
    let cable_id = cable["id"].as_str().unwrap().to_string();
    let if_a = cable["if_a"].as_str().expect("if_a del cable").to_string();
    let if_b = cable["if_b"].as_str().expect("if_b del cable").to_string();

    // Plano largo con zona EMI: el enlace queda degradado y aplica netem real.
    let plan = json!({
        "scale_m_per_cell": 0.5,
        "room_width_m": 20.0,
        "room_height_m": 8.0,
        "interference": [
            { "id": "emi1", "label": "Motor", "center": { "x": 5.0, "y": 1.0 }, "radius_m": 1.0 }
        ],
        "equipment": {
            "br:sw1": { "x": 1.0, "y": 1.0 },
            "br:sw2": { "x": 15.0, "y": 1.0 }
        },
        "cables": {
            cable_id.clone(): { "medium": "utp_cat6", "waypoints": [], "slack_m": 0.0 }
        }
    });
    let (status, saved) = server.api(
        "POST",
        &format!("/api/labs/{id}/realistic/plan"),
        Some(json!({ "plan": plan })),
    );
    assert_eq!(status, 200, "guardar plano: {saved}");

    let state = server.wait_lab(&id, "netem aplicado y observado", |s| {
        let sims = s["simulations"].as_array();
        sims.is_some_and(|sims| {
            sims.len() >= 2
                && sims.iter().all(|sim| sim["observed"] == true)
                && sims.iter().all(|sim| sim["cable_id"] == cable_id)
                && sims.iter().any(|sim| sim["state"] == "degraded")
                && sims.iter().all(|sim| sim["error"].is_null())
        })
    });
    assert!(
        state["simulations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|sim| sim["qdisc"].as_str().is_some_and(|q| q.contains("netem"))),
        "qdisc observado: {}",
        state["simulations"]
    );
    let ifaces: Vec<&str> = state["simulations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|sim| sim["iface"].as_str())
        .collect();
    assert!(
        ifaces.contains(&if_a.as_str()) && ifaces.contains(&if_b.as_str()),
        "ifaces: {ifaces:?}"
    );

    // La lectura observada proviene de `tc qdisc show` real dentro del netns
    // del laboratorio: debe incluir la línea netem con la pérdida aplicada.
    assert!(
        state["simulations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|sim| sim["qdisc"].as_str().is_some_and(|q| q.contains("loss"))),
        "qdisc observado con pérdida: {}",
        state["simulations"]
    );

    // Conector incompatible (SFP+ en cobre): el enlace pasa a caído y se
    // reaplica netem con pérdida del 100 %.
    let (status, updated) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/ports/p1/connector"),
        Some(json!({ "connector": "sfp_plus" })),
    );
    assert_eq!(status, 200, "cambiar conector: {updated}");
    let state = server.wait_lab(&id, "netem caído tras conector incompatible", |s| {
        s["simulations"].as_array().is_some_and(|sims| {
            sims.len() >= 2
                && sims.iter().all(|sim| sim["state"] == "down")
                && sims.iter().all(|sim| sim["observed"] == true)
                && sims
                    .iter()
                    .all(|sim| sim["qdisc"].as_str().is_some_and(|q| q.contains("100%")))
        })
    });
    assert_eq!(state["simulations"][0]["loss_percent"], 100.0);

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

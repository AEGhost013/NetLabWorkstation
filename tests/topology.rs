//! Ciclo de vida L2, autoguardado/restauración y topología lógica con routers.

mod common;
use common::*;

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
    // Apariencia del nodo lógico (color e icono) con validación y persistencia.
    let (status, invalid) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/appearance"),
        Some(json!({ "color": "rojo", "icon": "cohete" })),
    );
    assert_eq!(status, 400, "apariencia inválida: {invalid}");
    let (status, appearance) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/appearance"),
        Some(json!({ "color": "#22c55e", "icon": "firewall" })),
    );
    assert_eq!(status, 200, "apariencia válida: {appearance}");
    assert_eq!(appearance["color"], "#22C55E");
    assert_eq!(appearance["icon"], "firewall");
    server.wait_lab(&id, "apariencia del nodo", |s| {
        s["logical"]["nodes"].as_array().is_some_and(|nodes| {
            nodes
                .iter()
                .any(|n| n["id"] == "br:sw1" && n["color"] == "#22C55E" && n["icon"] == "firewall")
        })
    });
    // Renombrar nodo lógico con validación y persistencia.
    let (status, invalid) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/rename"),
        Some(json!({ "name": "   " })),
    );
    assert_eq!(status, 400, "nombre vacío: {invalid}");
    let (status, renamed) = server.api(
        "POST",
        &format!("/api/labs/{id}/nodes/br%3Asw1/rename"),
        Some(json!({ "name": "sw-renombrado" })),
    );
    assert_eq!(status, 200, "renombrar nodo: {renamed}");
    assert_eq!(renamed["name"], "sw-renombrado");
    server.wait_lab(&id, "nombre del nodo", |s| {
        s["logical"]["nodes"].as_array().is_some_and(|nodes| {
            nodes
                .iter()
                .any(|n| n["id"] == "br:sw1" && n["name"] == "sw-renombrado")
        })
    });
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
    assert!(exported["config"]["logical"]["nodes"]
        .as_array()
        .is_some_and(|nodes| nodes.iter().any(|n| {
            n["id"] == "br:sw1" && n["color"] == "#22C55E" && n["icon"] == "firewall"
        })));
    let imported_id = imported["lab"]["id"].as_str().unwrap().to_string();
    assert_ne!(imported_id, id);
    let state = server.wait_lab(&imported_id, "VM importada", |s| {
        s["vms"]
            .as_array()
            .map(|v| v.len() == 1 && v[0]["name"] == "pc-1")
            .unwrap_or(false)
    });
    assert_eq!(state["vms"][0]["nics"].as_array().unwrap().len(), 2);
    assert!(state["logical"]["nodes"]
        .as_array()
        .is_some_and(|nodes| nodes.iter().any(|n| {
            n["id"] == "br:sw1" && n["color"] == "#22C55E" && n["icon"] == "firewall"
        })));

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
fn lab_types_are_validated_persisted_and_exported() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    let server = Server::start("lab-types");

    // Sin lab_type el contrato anterior sigue creando laboratorios de alto nivel.
    let (status, legacy) = server.api("POST", "/api/labs", Some(json!({ "name": "Alto nivel" })));
    assert_eq!(status, 200, "crear lab por defecto: {legacy}");
    assert_eq!(legacy["lab_type"], "high_level");

    // Tipo inválido: error de validación 400 en español.
    let (status, invalid) = server.api(
        "POST",
        "/api/labs",
        Some(json!({ "name": "Inválido", "lab_type": "cuantico" })),
    );
    assert_eq!(status, 400, "tipo inválido debe fallar: {invalid}");

    // Bajo nivel: se persiste en LabSummary, LabState, lab.json y exportación.
    let (status, low) = server.api(
        "POST",
        "/api/labs",
        Some(json!({ "name": "Bajo nivel", "lab_type": "low_level" })),
    );
    assert_eq!(status, 200, "crear lab bajo nivel: {low}");
    let low_id = low["id"].as_str().expect("id").to_string();
    assert_eq!(low["lab_type"], "low_level");
    let state = server.wait_lab(&low_id, "lab_type en estado", |s| {
        s["lab_type"] == "low_level"
    });
    assert_eq!(state["lab_type"], "low_level");

    let record_path = server.home.join("labs").join(&low_id).join("lab.json");
    let record: Value =
        serde_json::from_slice(&std::fs::read(&record_path).expect("lab.json")).unwrap();
    assert_eq!(record["lab_type"], "low_level");

    let (status, exported) = server.api("GET", &format!("/api/labs/{low_id}/export"), None);
    assert_eq!(status, 200, "exportar: {exported}");
    assert_eq!(exported["lab_type"], "low_level");

    // Importar conserva el tipo si se indica; sin él vuelve a alto nivel.
    let (status, invalid_import) = server.api(
        "POST",
        "/api/labs/import",
        Some(json!({
            "name": "Importado inválido",
            "lab_type": "cuantico",
            "config": exported["config"].clone()
        })),
    );
    assert_eq!(status, 400, "tipo inválido al importar: {invalid_import}");

    let (status, imported_low) = server.api(
        "POST",
        "/api/labs/import",
        Some(json!({
            "name": "Importado bajo nivel",
            "lab_type": "low_level",
            "config": exported["config"].clone()
        })),
    );
    assert_eq!(status, 200, "importar con tipo: {imported_low}");
    assert_eq!(imported_low["lab"]["lab_type"], "low_level");
    let imported_low_id = imported_low["lab"]["id"].as_str().unwrap().to_string();

    let (status, imported_default) = server.api(
        "POST",
        "/api/labs/import",
        Some(json!({
            "name": "Importado sin tipo",
            "config": exported["config"].clone()
        })),
    );
    assert_eq!(status, 200, "importar sin tipo: {imported_default}");
    assert_eq!(imported_default["lab"]["lab_type"], "high_level");

    // Realista se conserva en listado.
    let (status, realistic) = server.api(
        "POST",
        "/api/labs",
        Some(json!({ "name": "Realista", "lab_type": "realistic" })),
    );
    assert_eq!(status, 200, "crear lab realista: {realistic}");
    assert_eq!(realistic["lab_type"], "realistic");
    let (_, labs) = server.api("GET", "/api/labs", None);
    assert!(labs
        .as_array()
        .unwrap()
        .iter()
        .any(|lab| { lab["id"] == low_id && lab["lab_type"] == "low_level" }));

    for id in [
        low_id,
        imported_low_id,
        imported_default["lab"]["id"].as_str().unwrap().to_string(),
        realistic["id"].as_str().unwrap().to_string(),
    ] {
        let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
        assert_eq!(status, 200, "eliminar {id}");
    }
}

//! VMs QEMU/KVM, cloud-init Alpine, discos, snapshots, consola serial y subida de ISOs.

mod common;
use common::*;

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

    // Entrada a la consola serial: el hub acepta bytes y los reenvía a QEMU.
    let (status, sent) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/serial"),
        Some(json!({ "data": "echo serial-test\n" })),
    );
    assert_eq!(status, 200, "enviar a serial: {sent}");
    assert_eq!(sent["bytes"], 17);
    let (status, empty) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm1/serial"),
        Some(json!({ "data": "" })),
    );
    assert_eq!(status, 400, "entrada vacía debe rechazarse: {empty}");
    let (status, missing) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/noexiste/serial"),
        Some(json!({ "data": "x\n" })),
    );
    assert_eq!(status, 400, "VM inexistente: {missing}");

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
fn vm_shared_folders_virtio_9p() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if !has_bin("qemu-system-x86_64") || !has_bin("qemu-img") {
        eprintln!("omitido: QEMU no está instalado");
        return;
    }
    let server = Server::start("shared-folders");
    let id = server.create_lab("Integración carpetas compartidas");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });

    let docs = server.home.join("carpetas/docs");
    let salida = server.home.join("carpetas/salida");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(&salida).unwrap();
    std::fs::write(docs.join("hola.txt"), "hola").unwrap();

    // Validaciones: ruta inexistente, nombre duplicado/nombre inválido.
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm-mala",
            "disk_gb": 1,
            "offline": true,
            "shared_folders": [{ "name": "docs", "path": server.home.join("no-existe").to_string_lossy() }]
        })),
    );
    assert_eq!(status, 400, "carpeta inexistente debe rechazarse: {err}");
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm-mala",
            "disk_gb": 1,
            "offline": true,
            "shared_folders": [
                { "name": "docs", "path": docs.to_string_lossy() },
                { "name": "docs", "path": salida.to_string_lossy() }
            ]
        })),
    );
    assert_eq!(status, 400, "nombre duplicado debe rechazarse: {err}");
    let (status, err) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm-mala",
            "disk_gb": 1,
            "offline": true,
            "shared_folders": [{ "name": "../fuera", "path": docs.to_string_lossy() }]
        })),
    );
    assert_eq!(status, 400, "nombre inválido debe rechazarse: {err}");

    // Alta con dos carpetas (la primera en solo lectura por defecto).
    let (status, vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm-carpetas",
            "memory_mb": 128,
            "cpus": 1,
            "disk_gb": 1,
            "offline": true,
            "nics": [],
            "shared_folders": [
                { "name": "docs", "path": docs.to_string_lossy() },
                { "name": "salida", "path": salida.to_string_lossy(), "read_only": false }
            ]
        })),
    );
    assert_eq!(status, 200, "crear VM con carpetas: {vm}");
    assert_eq!(vm["shared_folders"][0]["name"], "docs");
    assert_eq!(vm["shared_folders"][0]["read_only"], true);
    assert_eq!(vm["shared_folders"][1]["read_only"], false);
    let docs_canon = docs.canonicalize().unwrap().to_string_lossy().to_string();
    assert_eq!(vm["shared_folders"][0]["path"], docs_canon);

    // GET devuelve la misma lista.
    let (status, list) = server.api(
        "GET",
        &format!("/api/labs/{id}/vms/vm-carpetas/shared-folders"),
        None,
    );
    assert_eq!(status, 200, "listar carpetas: {list}");
    assert_eq!(list["shared_folders"].as_array().unwrap().len(), 2);
    let (status, _) = server.api(
        "GET",
        &format!("/api/labs/{id}/vms/noexiste/shared-folders"),
        None,
    );
    assert_eq!(status, 400, "VM inexistente");

    // PUT con la VM detenida: se aplica al arrancar.
    let (status, updated) = server.api(
        "PUT",
        &format!("/api/labs/{id}/vms/vm-carpetas/shared-folders"),
        Some(json!({
            "folders": [
                { "name": "docs", "path": docs.to_string_lossy(), "read_only": true },
                { "name": "salida", "path": salida.to_string_lossy(), "read_only": false }
            ]
        })),
    );
    assert_eq!(status, 200, "actualizar carpetas: {updated}");
    assert_eq!(updated["restart_required"], false);

    // Arrancar QEMU y comprobar que los argumentos -virtfs llegan al proceso.
    let (status, started) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm-carpetas/start"),
        Some(json!({})),
    );
    assert_eq!(status, 200, "arrancar: {started}");
    let state = server.wait_lab(&id, "VM running", |s| {
        s["vms"]
            .as_array()
            .map(|v| !v.is_empty() && v[0]["state"] == "running")
            .unwrap_or(false)
    });
    let pid = state["vms"][0]["pid"].as_u64().expect("pid de la VM");
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).expect("cmdline de QEMU");
    let cmdline: Vec<String> = cmdline
        .split(|b| *b == 0)
        .map(|part| String::from_utf8_lossy(part).to_string())
        .collect();
    assert!(cmdline.iter().any(|a| a == "-virtfs"), "falta -virtfs");
    assert!(
        cmdline.iter().any(|a| a.contains("mount_tag=netlab_docs")
            && a.contains(&docs_canon)
            && a.contains("readonly=on")),
        "virtfs de docs incorrecto: {cmdline:?}"
    );
    assert!(
        cmdline
            .iter()
            .any(|a| a.contains("mount_tag=netlab_salida") && !a.contains("readonly=on")),
        "virtfs de salida incorrecto: {cmdline:?}"
    );

    // Cambio en caliente: se guarda pero avisa de reinicio.
    let (status, updated) = server.api(
        "PUT",
        &format!("/api/labs/{id}/vms/vm-carpetas/shared-folders"),
        Some(json!({
            "folders": [
                { "name": "salida", "path": salida.to_string_lossy(), "read_only": true }
            ]
        })),
    );
    assert_eq!(status, 200, "actualizar en marcha: {updated}");
    assert_eq!(updated["restart_required"], true);
    assert_eq!(updated["shared_folders"].as_array().unwrap().len(), 1);

    // Persistencia en lab.json.
    let record = std::fs::read_to_string(server.home.join("labs").join(&id).join("lab.json"))
        .expect("lab.json");
    assert!(record.contains("shared_folders"), "lab.json: {record}");
    assert!(record.contains("\"name\": \"salida\""));

    // Detener, rearrancar y verificar los nuevos argumentos (solo salida, ro).
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm-carpetas/stop"),
        Some(json!({ "force": true })),
    );
    assert_eq!(status, 200);
    server.wait_lab(&id, "VM stopped", |s| s["vms"][0]["state"] == "stopped");
    let (status, _) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms/vm-carpetas/start"),
        Some(json!({})),
    );
    assert_eq!(status, 200);
    let state = server.wait_lab(&id, "VM running de nuevo", |s| {
        s["vms"][0]["state"] == "running"
    });
    let pid = state["vms"][0]["pid"].as_u64().expect("pid de la VM");
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).expect("cmdline de QEMU");
    let cmdline = String::from_utf8_lossy(&cmdline);
    assert!(cmdline.contains("mount_tag=netlab_salida"));
    assert!(!cmdline.contains("mount_tag=netlab_docs"));

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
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

    // Sin directorio configurado se usa <home>/recursos/isos y se guarda el ajuste.
    let (status, body) = upload("debian.iso", b"ISO falsa de prueba");
    assert_eq!(status, 200, "subida ISO: {body}");
    let isos_dir = server.home.join("recursos/isos");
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

#[test]
fn settings_apariencia_y_compatibilidad_iso() {
    let server = Server::start("settings-theme");
    let (status, settings) = server.api("GET", "/api/settings", None);
    assert_eq!(status, 200);
    assert_eq!(settings["theme"], json!("dark"));
    assert_eq!(settings["accent"], json!(""));

    // Cambiar solo apariencia no toca el directorio de ISOs existente.
    let dir = std::env::temp_dir().join(format!("netlab-settings-iso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (status, _) = server.api(
        "POST",
        "/api/settings",
        Some(json!({ "iso_dir": dir.to_string_lossy() })),
    );
    assert_eq!(status, 200);
    let (status, saved) = server.api(
        "POST",
        "/api/settings",
        Some(json!({ "theme": "light", "accent": "#38bdf8" })),
    );
    assert_eq!(status, 200, "apariencia: {saved}");
    assert_eq!(saved["theme"], json!("light"));
    assert_eq!(saved["accent"], json!("#38BDF8"));
    assert_eq!(
        saved["iso_dir"].as_str(),
        Some(dir.to_string_lossy().as_ref())
    );

    // Persistencia y vuelta al acento del tema sin perder el tema ni iso_dir.
    let (status, saved) = server.api("POST", "/api/settings", Some(json!({ "accent": "" })));
    assert_eq!(status, 200);
    assert_eq!(saved["theme"], json!("light"));
    assert_eq!(saved["accent"], json!(""));
    assert_eq!(
        saved["iso_dir"].as_str(),
        Some(dir.to_string_lossy().as_ref())
    );
    let (_, settings) = server.api("GET", "/api/settings", None);
    assert_eq!(settings["theme"], json!("light"));
    assert_eq!(settings["accent"], json!(""));
    assert_eq!(
        settings["iso_dir"].as_str(),
        Some(dir.to_string_lossy().as_ref())
    );

    // Validación estricta: tema y acento inválidos no modifican nada.
    for bad in [
        json!({ "theme": "../fuera" }),
        json!({ "theme": "con espacio" }),
        json!({ "accent": "rojo" }),
        json!({ "accent": "#12345" }),
        json!({ "iso_dir": 42 }),
    ] {
        let (status, _) = server.api("POST", "/api/settings", Some(bad.clone()));
        assert_eq!(status, 400, "debe rechazar {bad}");
    }
    let (_, settings) = server.api("GET", "/api/settings", None);
    assert_eq!(settings["theme"], json!("light"));
    assert_eq!(settings["accent"], json!(""));

    // Limpiar iso_dir con null mantiene la apariencia.
    let (status, saved) = server.api("POST", "/api/settings", Some(json!({ "iso_dir": null })));
    assert_eq!(status, 200);
    assert!(saved["iso_dir"].is_null());
    assert_eq!(saved["theme"], json!("light"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vm_config_update_ram_cpus_y_disco() {
    if !userns_available() {
        eprintln!("omitido: unshare -Urnm no está disponible en este entorno");
        return;
    }
    if !has_bin("qemu-img") {
        eprintln!("omitido: qemu-img no está instalado");
        return;
    }
    let server = Server::start("vm-config");
    let id = server.create_lab("Integración configuración de VM");
    server.wait_lab(&id, "bridge lab0", |s| {
        s["bridges"]
            .as_array()
            .map(|b| b.iter().any(|x| x["name"] == "lab0"))
            .unwrap_or(false)
    });
    let (status, vm) = server.api(
        "POST",
        &format!("/api/labs/{id}/vms"),
        Some(json!({
            "name": "vm-config",
            "memory_mb": 128,
            "cpus": 1,
            "disk_gb": 1,
            "offline": true,
            "nics": []
        })),
    );
    assert_eq!(status, 200, "crear VM: {vm}");
    let disk = PathBuf::from(vm["disk"].as_str().unwrap());

    // Cambio parcial: memoria y vCPU conservan el disco actual.
    let (status, updated) = server.api(
        "PUT",
        &format!("/api/labs/{id}/vms/vm-config/config"),
        Some(json!({ "memory_mb": 256, "cpus": 2 })),
    );
    assert_eq!(status, 200, "actualizar RAM/vCPU: {updated}");
    assert_eq!(updated["memory_mb"], 256);
    assert_eq!(updated["cpus"], 2);
    assert_eq!(updated["disk_gb"], 1);

    // Ampliar el disco redimensiona el qcow2 real.
    let (status, updated) = server.api(
        "PUT",
        &format!("/api/labs/{id}/vms/vm-config/config"),
        Some(json!({ "disk_gb": 2 })),
    );
    assert_eq!(status, 200, "ampliar disco: {updated}");
    assert_eq!(updated["memory_mb"], 256);
    assert_eq!(updated["cpus"], 2);
    assert_eq!(updated["disk_gb"], 2);
    let info = Command::new("qemu-img")
        .args(["info", "--output=json"])
        .arg(&disk)
        .output()
        .expect("qemu-img info");
    assert!(info.status.success(), "qemu-img info falló");
    let info: Value = serde_json::from_slice(&info.stdout).expect("json qemu-img");
    assert_eq!(
        info["virtual-size"].as_u64(),
        Some(2 * 1024 * 1024 * 1024),
        "tamaño virtual tras ampliar: {info}"
    );

    // Validaciones: rangos, vacío, reducción de disco y VM inexistente.
    for body in [
        json!({}),
        json!({ "memory_mb": 64 }),
        json!({ "cpus": 0 }),
        json!({ "disk_gb": 513 }),
        json!({ "disk_gb": 1 }),
    ] {
        let (status, err) = server.api(
            "PUT",
            &format!("/api/labs/{id}/vms/vm-config/config"),
            Some(body.clone()),
        );
        assert_eq!(status, 400, "debe rechazar {body}: {err}");
    }
    let (status, _) = server.api(
        "PUT",
        &format!("/api/labs/{id}/vms/noexiste/config"),
        Some(json!({ "memory_mb": 256 })),
    );
    assert_eq!(status, 400, "VM inexistente");

    // Persistencia en lab.json y proyección en el estado.
    let state = server.wait_lab(&id, "configuración persistida", |s| {
        s["vms"][0]["memory_mb"] == 256 && s["vms"][0]["cpus"] == 2 && s["vms"][0]["disk_gb"] == 2
    });
    assert_eq!(state["vms"][0]["memory_mb"], 256);
    let record = std::fs::read_to_string(server.home.join("labs").join(&id).join("lab.json"))
        .expect("lab.json");
    assert!(record.contains("\"memory_mb\": 256"), "lab.json: {record}");
    assert!(record.contains("\"cpus\": 2"), "lab.json: {record}");
    assert!(record.contains("\"disk_gb\": 2"), "lab.json: {record}");

    let (status, _) = server.api("DELETE", &format!("/api/labs/{id}"), None);
    assert_eq!(status, 200);
}

//! Sistema de plugins y plugin de referencia Wireshark.

mod common;
use common::*;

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

//! Tests unitarios del supervisor (helpers puros).
//!
//! Prueban el parseo de salida de `ip`, la generación de cloud-init, la
//! validación de discos qcow2 y los cálculos deterministas de la topología
//! lógica. No levantan laboratorios reales ni tocan la red.

use super::netns::*;
use super::qemu::*;
use crate::protocol::*;
use std::fs;

/// Verifica que el parseo de vecinos normaliza MAC a minúsculas, descarta
/// duplicados, IPv6 link-local y entradas `FAILED`, y tolera JSON inválido.
#[test]
fn parsea_vecinos_arp_sin_duplicados_ni_fallidos() {
    let raw = r#"[
        {"dst":"192.168.50.10","dev":"p1","lladdr":"52:54:00:AA:BB:01","state":"STALE"},
        {"dst":"192.168.50.10","dev":"p1","lladdr":"52:54:00:aa:bb:01","state":"REACHABLE"},
        {"dst":"fe80::1","dev":"p1","lladdr":"52:54:00:aa:bb:02","state":"REACHABLE"},
        {"dst":"192.168.50.20","dev":"p1","lladdr":"52:54:00:aa:bb:03","state":"FAILED"},
        {"dst":"192.168.50.30","dev":"p1","state":"STALE"}
    ]"#;
    let map = parse_neighbor_ips(raw);
    assert_eq!(map.len(), 1);
    assert_eq!(
        map.get("52:54:00:aa:bb:01").map(Vec::as_slice),
        Some(&["192.168.50.10".to_string()][..])
    );
    assert!(parse_neighbor_ips("no-json").is_empty());
}

/// Comprueba que el perfil `alpine-tiny` genera un seed ISO con usuario
/// `alpine`, root con contraseña cifrada y sin bloque `chpasswd`.
#[test]
fn alpine_tiny_cloud_init_genera_seed_sin_red() {
    let dir = std::env::temp_dir().join(format!("netlab-ci-unit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let ci = CloudInit {
        user: "alpine".into(),
        password: Some("tupassword".into()),
        ssh_key: None,
        profile: Some("alpine-tiny".into()),
    };
    let iso = build_cloud_init(&dir, &ci, "alpine-vm").unwrap();
    assert!(iso.is_file());
    let user_data = fs::read_to_string(dir.join("cloud-init/user-data")).unwrap();
    assert!(user_data.contains("users:"));
    assert!(user_data.contains("name: root"));
    assert!(user_data.contains("name: alpine"));
    assert!(user_data.contains("hashed_passwd: \"$6$"));
    assert!(user_data.contains("lock_passwd: false"));
    assert!(!user_data.contains("chpasswd:"));
    assert!(user_data.contains("ssh_pwauth: true"));
    let meta = fs::read_to_string(dir.join("cloud-init/meta-data")).unwrap();
    assert!(meta.contains("local-hostname: \"alpine-vm\""));
    let _ = fs::remove_dir_all(&dir);
}

/// Valida que `normalize_cloud_init` normaliza el perfil a minúsculas, exige
/// contraseña en `alpine-tiny` y rechaza perfiles desconocidos.
#[test]
fn normaliza_perfil_y_exige_password_en_alpine_tiny() {
    let mut ok = CloudInit {
        user: "alpine".into(),
        password: Some("secreto".into()),
        ssh_key: None,
        profile: Some("ALPINE".into()),
    };
    normalize_cloud_init(&mut ok).unwrap();
    assert_eq!(ok.profile.as_deref(), Some("alpine-tiny"));

    let mut bad = CloudInit {
        user: "alpine".into(),
        password: None,
        ssh_key: None,
        profile: Some("alpine-tiny".into()),
    };
    assert!(normalize_cloud_init(&mut bad).is_err());

    let mut unknown = CloudInit {
        user: "netlab".into(),
        password: None,
        ssh_key: None,
        profile: Some("otro".into()),
    };
    assert!(normalize_cloud_init(&mut unknown).is_err());
}

/// Verifica la detección de la firma mágica de un disco qcow2.
#[test]
fn valida_firma_qcow2() {
    let dir = std::env::temp_dir().join(format!("netlab-qcow-unit-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let good = dir.join("good.qcow2");
    let bad = dir.join("bad.qcow2");
    fs::write(&good, b"QFI\xfbresto").unwrap();
    fs::write(&bad, b"no-es-qcow2").unwrap();
    assert!(validate_qcow2(&good).is_ok());
    assert!(validate_qcow2(&bad).is_err());
    let _ = fs::remove_dir_all(&dir);
}

/// Comprueba los cálculos puros de la topología lógica: índices de NIC,
/// puertos, nombres deterministas de veth/cable/bridge auxiliar, orden de
/// backends, puertos automáticos y posición por defecto.
#[test]
fn calcula_puertos_y_nombres_deterministas() {
    use super::logical_model::*;

    assert_eq!(idx_nic_index("nic3"), Some(3));
    assert_eq!(idx_nic_index("p1"), None);
    assert_eq!(idx_nic_label("nic0"), 1);
    assert_eq!(idx_nic_label("p1"), 1);

    let puertos = logical_ports(3, false);
    let ids: Vec<&str> = puertos.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["p1", "p2", "p3"]);
    assert!(puertos.iter().all(|p| p.nic.is_none()));

    let nics = logical_ports(2, true);
    assert_eq!(nics[0].id, "nic0");
    assert_eq!(nics[0].name, "NIC 1");
    assert_eq!(nics[0].nic, Some(0));
    assert_eq!(nics[1].nic, Some(1));

    let (va, vb) = veth_names_for("cable1", "rr");
    assert!(va.starts_with("nlrr") && va.len() <= 15);
    assert!(vb.starts_with("nlrr") && vb.len() <= 15);
    assert_ne!(va, vb);
    assert_eq!((va.clone(), vb.clone()), veth_names_for("cable1", "rr"));

    let a = CableEndpoint {
        node: "vm:vm1".into(),
        port: "nic0".into(),
    };
    let b = CableEndpoint {
        node: "br:lab0".into(),
        port: "p1".into(),
    };
    let id = cable_id_for(&a, &b);
    assert!(id.starts_with('c') && id.len() == 9);
    assert_ne!(id, cable_id_for(&b, &a));
    assert!(aux_bridge_for("semilla").starts_with("nlaux"));

    assert!(backend_rank(NodeBackend::Vm) < backend_rank(NodeBackend::Bridge));
    assert!(backend_rank(NodeBackend::Bridge) < backend_rank(NodeBackend::Netns));
    assert!(backend_rank(NodeBackend::Netns) < backend_rank(NodeBackend::Uplink));
    assert!(is_auto_port("auto") && is_auto_port("new") && is_auto_port(""));
    assert!(!is_auto_port("p1"));
    assert_eq!(auto_pos_for(0), (130.0, 120.0));
    assert_eq!(auto_pos_for(4), (130.0, 270.0));
}

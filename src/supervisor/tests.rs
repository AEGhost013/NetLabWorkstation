//! Tests unitarios del supervisor (helpers puros).

use super::netns::*;
use super::qemu::*;
use crate::protocol::*;
use std::fs;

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

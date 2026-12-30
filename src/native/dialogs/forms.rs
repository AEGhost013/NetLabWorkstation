//! Helpers puros de construcción y validación de formularios nativos.

use crate::native::app::*;
use crate::protocol::*;

pub(super) fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Opciones de subtipo adaptadas al tipo de laboratorio: en bajo nivel no se
/// habla de PC/servidor comerciales sino de VMs genéricas.
pub(super) fn subtype_options_for(
    lab_type: LabType,
    kind: &str,
    backend: &str,
) -> Vec<(&'static str, &'static str)> {
    if kind == "equipment" {
        return if lab_type.uses_commercial_equipment() {
            vec![
                ("pc", "PC Linux"),
                ("server", "Servidor"),
                ("cloud", "Cloud-init (Debian/Ubuntu)"),
                ("alpine", "Alpine Cloud (Tiny Cloud sin red)"),
            ]
        } else {
            vec![
                ("pc", "VM Linux genérica"),
                ("server", "VM servidor"),
                ("cloud", "VM cloud-init (Debian/Ubuntu)"),
                ("alpine", "VM Alpine Cloud (sin red)"),
            ]
        };
    }
    if backend == "vm" {
        return vec![("vm", "VM")];
    }
    if kind == "router" {
        return vec![("netns", "Router ligero (netns)")];
    }
    if kind == "switch" {
        return vec![("bridge", "Switch bridge")];
    }
    if backend == "uplink" || kind == "internet" {
        return vec![("uplink", "Uplink autorizado")];
    }
    vec![("uplink", "Uplink")]
}

pub(super) fn parse_kind(kind: &str) -> NodeKind {
    match kind {
        "router" => NodeKind::Router,
        "switch" => NodeKind::Switch,
        "internet" => NodeKind::Internet,
        _ => NodeKind::Equipment,
    }
}

pub(super) fn parse_backend(backend: &str) -> NodeBackend {
    match backend {
        "netns" => NodeBackend::Netns,
        "bridge" => NodeBackend::Bridge,
        "uplink" => NodeBackend::Uplink,
        _ => NodeBackend::Vm,
    }
}

pub(super) fn build_vm_spec(form: &VmForm) -> Result<VmSpec, String> {
    let name = form.name.trim().to_string();
    crate::validate::validate_vm_name(&name).map_err(|e| format!("Nombre de VM: {e}"))?;
    let nics: Vec<NicSpec> = if form.offline {
        Vec::new()
    } else {
        form.nics
            .iter()
            .filter(|(bridge, _)| !bridge.trim().is_empty())
            .map(|(bridge, mac)| NicSpec {
                bridge: bridge.trim().to_string(),
                mac: non_empty(mac),
            })
            .collect()
    };
    if !form.offline && nics.is_empty() {
        return Err("Añade al menos una NIC o marca «VM aislada sin red»".into());
    }
    let iso = non_empty(&form.iso);
    let disk_image = non_empty(&form.disk_image);
    let mut shared_folders = Vec::with_capacity(form.shared_folders.len());
    let mut folder_names = std::collections::HashSet::new();
    for folder in &form.shared_folders {
        let folder_name = folder.name.trim();
        crate::validate::validate_shared_folder_name(folder_name).map_err(|e| e.to_string())?;
        if !folder_names.insert(folder_name.to_string()) {
            return Err(format!("Carpeta compartida duplicada: {folder_name}"));
        }
        let folder_path = folder.path.trim();
        if folder_path.is_empty() {
            return Err(format!(
                "Indica la ruta de la carpeta compartida {folder_name}"
            ));
        }
        let path = std::path::Path::new(folder_path);
        if !path.is_absolute() {
            return Err(format!(
                "La carpeta compartida {folder_name} debe tener una ruta absoluta del host"
            ));
        }
        if !path.is_dir() {
            return Err(format!(
                "La carpeta compartida {folder_name} no existe o no es un directorio: {folder_path}"
            ));
        }
        shared_folders.push(crate::protocol::SharedFolder {
            name: folder_name.to_string(),
            path: folder_path.to_string(),
            read_only: folder.read_only,
        });
    }
    let cloud_init = if form.cloud_init {
        let profile = if form.ci_profile == "alpine-tiny" {
            "alpine-tiny"
        } else {
            "cloud-init"
        };
        if profile == "alpine-tiny" {
            if form.ci_password.is_empty() {
                return Err("Alpine Tiny Cloud necesita una contraseña para root y alpine".into());
            }
            if disk_image.is_none() {
                return Err("Indica una imagen qcow2 de Alpine Cloud (disco base)".into());
            }
        }
        if profile == "cloud-init" {
            if let Some(image) = &disk_image {
                if image.to_lowercase().contains("nocloud") {
                    return Err("Las imágenes Debian «nocloud» no incluyen cloud-init; usa la variante genericcloud o generic.".into());
                }
            }
        }
        Some(CloudInit {
            user: if form.ci_user.trim().is_empty() {
                "root".into()
            } else {
                form.ci_user.trim().to_string()
            },
            password: if form.ci_password.is_empty() {
                None
            } else {
                Some(form.ci_password.clone())
            },
            ssh_key: non_empty(&form.ci_ssh_key),
            profile: Some(profile.to_string()),
        })
    } else {
        None
    };
    Ok(VmSpec {
        name,
        memory_mb: form.memory_mb.max(128),
        cpus: form.cpus.max(1),
        disk_gb: form.disk_gb.max(1),
        iso,
        bridge: nics.first().map(|n| n.bridge.clone()).unwrap_or_default(),
        mac: nics.first().and_then(|n| n.mac.clone()),
        nics,
        cloud_init,
        disk_image,
        offline: form.offline,
        role: String::new(),
        subtype: String::new(),
        shared_folders,
    })
}

pub(super) fn build_node_request(form: &NodeForm) -> Result<NodeCreateRequest, String> {
    let name = form.name.trim().to_string();
    crate::validate::validate_logical_name(&name).map_err(|e| format!("Nombre de nodo: {e}"))?;
    let kind = parse_kind(&form.kind);
    let backend = parse_backend(&form.backend);
    let vm = if backend == NodeBackend::Vm {
        let cloud_init = if kind == NodeKind::Equipment
            && (form.subtype == "cloud" || form.subtype == "alpine")
        {
            let profile = if form.subtype == "alpine" {
                "alpine-tiny"
            } else {
                "cloud-init"
            };
            if profile == "alpine-tiny" {
                if form.ci_password.is_empty() {
                    return Err(
                        "Alpine Tiny Cloud necesita una contraseña para root y alpine".into(),
                    );
                }
                if non_empty(&form.disk_image).is_none() {
                    return Err("Alpine Cloud necesita una imagen qcow2 base".into());
                }
            }
            Some(CloudInit {
                user: if form.ci_user.trim().is_empty() {
                    "root".into()
                } else {
                    form.ci_user.trim().to_string()
                },
                password: if form.ci_password.is_empty() {
                    None
                } else {
                    Some(form.ci_password.clone())
                },
                ssh_key: non_empty(&form.ci_ssh_key),
                profile: Some(profile.to_string()),
            })
        } else {
            None
        };
        Some(VmSpec {
            name: name.clone(),
            memory_mb: form.memory_mb.max(128),
            cpus: form.cpus.max(1),
            disk_gb: form.disk_gb.max(1),
            iso: non_empty(&form.iso),
            bridge: String::new(),
            mac: None,
            nics: Vec::new(),
            cloud_init,
            disk_image: non_empty(&form.disk_image),
            offline: false,
            role: String::new(),
            subtype: form.subtype.clone(),
            shared_folders: Vec::new(),
        })
    } else {
        None
    };
    Ok(NodeCreateRequest {
        name,
        kind,
        backend,
        subtype: form.subtype.clone(),
        color: form.color.trim().to_ascii_uppercase(),
        icon: form.icon.trim().to_ascii_lowercase(),
        ports: form.ports.clamp(1, 8),
        x: None,
        y: None,
        vm,
    })
}

/// Valida el formulario de uplink y construye la petición al backend.
///
/// Reglas: prefijo /24–/30; modo `bridge` exige interfaz física válida y no
/// admite NAT ni servidor DHCP de NetLab; modo `nat` con cliente DHCP exige
/// servidor DHCP y el prefijo /30 no puede ofrecer DHCP.
pub(super) fn uplink_form_request(form: &UplinkForm) -> Result<UplinkRequest, String> {
    if !(24..=30).contains(&form.prefix) {
        return Err("el prefijo IPv4 debe estar entre /24 y /30".to_string());
    }
    let host_if = non_empty(&form.host_if);
    if let Some(name) = host_if.as_deref() {
        crate::validate::validate_ifname(name)
            .map_err(|_| format!("nombre de interfaz del host inválido: {name}"))?;
    }
    let mode = form.mode;
    let (nat, dhcp_server, dhcp_client) = match mode {
        UplinkMode::Nat => {
            let dhcp_server = form.dhcp_server;
            if dhcp_server && form.prefix == 30 {
                return Err(
                    "el prefijo /30 no permite el servidor DHCP del uplink; usa /29 o mayor"
                        .to_string(),
                );
            }
            let dhcp_client = form.dhcp_client;
            if dhcp_client && !dhcp_server {
                return Err(
                    "para que el router use DHCP debes activar el servidor DHCP de NetLab"
                        .to_string(),
                );
            }
            (form.nat, dhcp_server, dhcp_client)
        }
        UplinkMode::Bridge => {
            if host_if.is_none() {
                return Err(
                    "indica la interfaz física del host para el puente L2 (por ejemplo eth0)"
                        .to_string(),
                );
            }
            (false, false, true)
        }
    };
    Ok(UplinkRequest {
        mode: Some(mode),
        nat: Some(nat),
        l2: Some(true),
        host_if,
        prefix: Some(form.prefix),
        dhcp_server,
        dhcp_client,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm_form() -> VmForm {
        let mut f = VmForm::new("lab0");
        f.name = "cliente".into();
        f.iso = "/isos/debian.iso".into();
        f
    }

    #[test]
    fn vm_spec_normaliza_nics_y_disco() {
        let mut f = vm_form();
        f.nics.push(("lab1".into(), "  ".into()));
        let spec = build_vm_spec(&f).expect("spec válido");
        assert_eq!(spec.name, "cliente");
        assert_eq!(spec.nics.len(), 2);
        assert_eq!(spec.nics[0].bridge, "lab0");
        assert_eq!(spec.nics[1].bridge, "lab1");
        assert_eq!(spec.bridge, "lab0");
        assert_eq!(spec.iso.as_deref(), Some("/isos/debian.iso"));
        assert!(!spec.offline);
    }

    #[test]
    fn vm_aislada_no_tiene_nics() {
        let mut f = vm_form();
        f.offline = true;
        let spec = build_vm_spec(&f).expect("spec válido");
        assert!(spec.nics.is_empty());
        assert!(spec.bridge.is_empty());
    }

    #[test]
    fn vm_incluye_y_valida_carpetas_compartidas() {
        let mut f = vm_form();
        f.shared_folders.push(SharedFolder {
            name: " docs ".into(),
            path: " /tmp ".into(),
            read_only: true,
        });
        let spec = build_vm_spec(&f).expect("spec válido");
        assert_eq!(spec.shared_folders.len(), 1);
        assert_eq!(spec.shared_folders[0].name, "docs");
        assert_eq!(spec.shared_folders[0].path, "/tmp");
        assert!(spec.shared_folders[0].read_only);

        f.shared_folders.push(SharedFolder {
            name: "docs".into(),
            path: "/tmp".into(),
            read_only: false,
        });
        assert!(build_vm_spec(&f).unwrap_err().contains("duplicada"));

        f.shared_folders = vec![SharedFolder {
            name: "docs".into(),
            path: "relativa".into(),
            read_only: true,
        }];
        assert!(build_vm_spec(&f).unwrap_err().contains("absoluta"));

        f.shared_folders = vec![SharedFolder {
            name: "docs".into(),
            path: "/ruta/que/no/existe-netlab".into(),
            read_only: true,
        }];
        assert!(build_vm_spec(&f).unwrap_err().contains("no existe"));

        f.shared_folders = vec![SharedFolder {
            name: "../mala".into(),
            path: "/tmp".into(),
            read_only: true,
        }];
        assert!(build_vm_spec(&f).is_err());
    }

    #[test]
    fn vm_sin_nombre_o_sin_red_falla() {
        let mut f = vm_form();
        f.name = "  ".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("nombre"));
        let mut f = vm_form();
        f.name = "vm con espacios".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("Nombre de VM"));
        let mut f = vm_form();
        f.nics.clear();
        assert!(build_vm_spec(&f).unwrap_err().contains("NIC"));
    }

    #[test]
    fn alpine_tiny_exige_password_e_imagen() {
        let mut f = vm_form();
        f.cloud_init = true;
        f.ci_profile = "alpine-tiny".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("contraseña"));
        f.ci_password = "secreto".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("imagen"));
        f.disk_image = "/isos/alpine.qcow2".into();
        let spec = build_vm_spec(&f).expect("spec válido");
        assert!(spec.cloud_init.is_some());
    }

    #[test]
    fn subtipos_cambian_terminologia_en_bajo_nivel() {
        let high = subtype_options_for(LabType::HighLevel, "equipment", "vm");
        let low = subtype_options_for(LabType::LowLevel, "equipment", "vm");
        assert_eq!(high[0].0, low[0].0);
        assert_eq!(high[0].1, "PC Linux");
        assert_eq!(low[0].1, "VM Linux genérica");
        assert!(low.iter().all(|(_, label)| label.contains("VM")));
    }

    #[test]
    fn node_request_valida_combinaciones() {
        let mut form = NodeForm {
            name: "R1".into(),
            kind: "router".into(),
            backend: "netns".into(),
            subtype: "netns".into(),
            ports: 3,
            ..Default::default()
        };
        let req = build_node_request(&form).expect("nodo válido");
        assert_eq!(req.kind, NodeKind::Router);
        assert_eq!(req.backend, NodeBackend::Netns);
        assert_eq!(req.ports, 3);
        assert_eq!(req.color, "");
        assert_eq!(req.icon, "");
        assert!(req.vm.is_none());

        form.kind = "internet".into();
        form.backend = "uplink".into();
        form.subtype = "uplink".into();
        let req = build_node_request(&form).expect("nodo internet válido");
        assert_eq!(req.kind, NodeKind::Internet);
        assert_eq!(req.backend, NodeBackend::Uplink);

        form.name = "nombre con espacios".into();
        assert!(build_node_request(&form)
            .unwrap_err()
            .contains("Nombre de nodo"));
    }

    #[test]
    fn uplink_nat_por_defecto_es_valido_y_completo() {
        let form = UplinkForm::default();
        let req = uplink_form_request(&form).expect("formulario por defecto válido");
        assert_eq!(req.mode, Some(UplinkMode::Nat));
        assert_eq!(req.nat, Some(true));
        assert_eq!(req.l2, Some(true));
        assert_eq!(req.prefix, Some(24));
        assert_eq!(req.host_if, None);
        assert!(req.dhcp_server);
        assert!(req.dhcp_client);
    }

    #[test]
    fn uplink_nat_valida_prefijo_y_dhcp() {
        let mut form = UplinkForm {
            prefix: 23,
            ..Default::default()
        };
        assert!(uplink_form_request(&form).unwrap_err().contains("prefijo"));

        form.prefix = 30;
        assert!(uplink_form_request(&form).unwrap_err().contains("/30"));

        form.dhcp_server = false;
        form.dhcp_client = true;
        let err = uplink_form_request(&form).unwrap_err();
        assert!(err.contains("servidor DHCP"), "{err}");

        form.dhcp_client = false;
        let req = uplink_form_request(&form).expect("/30 sin DHCP es válido");
        assert_eq!(req.prefix, Some(30));
        assert!(!req.dhcp_server);
        assert!(!req.dhcp_client);

        let form = UplinkForm {
            host_if: "nluplink7".into(),
            nat: false,
            dhcp_server: true,
            dhcp_client: false,
            ..Default::default()
        };
        let req = uplink_form_request(&form).expect("NAT sin masquerade y router estático");
        assert_eq!(req.host_if.as_deref(), Some("nluplink7"));
        assert_eq!(req.nat, Some(false));
        assert!(req.dhcp_server);
        assert!(!req.dhcp_client);
    }

    #[test]
    fn uplink_puente_exige_interfaz_fisica_y_usa_dhcp_cliente() {
        let mut form = UplinkForm {
            mode: UplinkMode::Bridge,
            host_if: String::new(),
            ..Default::default()
        };
        assert!(uplink_form_request(&form)
            .unwrap_err()
            .contains("interfaz física"));
        form.host_if = "lo".into();
        assert!(uplink_form_request(&form).unwrap_err().contains("interfaz"));
        form.host_if = "eth0".into();
        let req = uplink_form_request(&form).expect("puente válido");
        assert_eq!(req.mode, Some(UplinkMode::Bridge));
        assert_eq!(req.nat, Some(false));
        assert!(!req.dhcp_server);
        assert!(req.dhcp_client);
    }
}

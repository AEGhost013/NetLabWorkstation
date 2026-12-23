//! Helpers puros de construcción y validación de formularios nativos.
//!
//! Sin dependencias de egui: reciben las estructuras de formulario y
//! devuelven `Result<..., String>` o valores normalizados. Así la lógica se
//! puede probar con tests unitarios y las vistas solo se encargan de pintar.
//!
//! Convención: `None` representa un campo opcional vacío y los textos se
//! recortan con `trim()` antes de enviarlos al backend.

use crate::native::app::*;
use crate::protocol::*;

/// Devuelve `Some(texto_recortado)` si el campo tiene contenido, o `None` si
/// está vacío o solo contiene espacios.
pub(super) fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Calcula las opciones de subtipo según el tipo de nodo (`kind`) y su
/// backend (`netns`, `vm`, `bridge`, `uplink`).
///
/// Devuelve pares `(valor interno, etiqueta visible)`; la UI y
/// [`build_node_request`] comparten estos mismos códigos.
pub(super) fn subtype_options(kind: &str, backend: &str) -> Vec<(&'static str, &'static str)> {
    if kind == "equipment" {
        return vec![
            ("pc", "PC Linux"),
            ("server", "Servidor"),
            ("cloud", "Cloud-init (Debian/Ubuntu)"),
            ("alpine", "Alpine Cloud (Tiny Cloud sin red)"),
        ];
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

/// Convierte el código textual del tipo de nodo al enum [`NodeKind`].
///
/// Cualquier valor desconocido cae en `Equipment` como opción por defecto.
pub(super) fn parse_kind(kind: &str) -> NodeKind {
    match kind {
        "router" => NodeKind::Router,
        "switch" => NodeKind::Switch,
        "internet" => NodeKind::Internet,
        _ => NodeKind::Equipment,
    }
}

/// Convierte el código textual del backend al enum [`NodeBackend`].
///
/// Cualquier valor desconocido cae en `Vm` como opción por defecto.
pub(super) fn parse_backend(backend: &str) -> NodeBackend {
    match backend {
        "netns" => NodeBackend::Netns,
        "bridge" => NodeBackend::Bridge,
        "uplink" => NodeBackend::Uplink,
        _ => NodeBackend::Vm,
    }
}

/// Construye y valida un [`VmSpec`] a partir del formulario de nueva VM.
///
/// Reglas principales (los mensajes van al usuario tal cual):
/// - el nombre recortado no puede estar vacío;
/// - si la VM no es `offline`, debe quedar al menos una NIC con bridge no vacío
///   (se descartan NICs sin bridge);
/// - el perfil `alpine-tiny` exige contraseña y una imagen qcow2 base;
/// - el perfil `cloud-init` rechaza imágenes «nocloud», que no lo incluyen.
///
/// Errores: `Err(String)` con el primer problema encontrado en orden de
/// validación. Los campos numéricos se sanean con mínimos (128 MiB, 1 CPU,
/// 1 GiB).
pub(super) fn build_vm_spec(form: &VmForm) -> Result<VmSpec, String> {
    let name = form.name.trim().to_string();
    if name.is_empty() {
        return Err("Indica un nombre para la VM".into());
    }
    // Las NICs se normalizan aquí; en modo offline se ignoran por completo.
    let nics: Vec<NicSpec> = if form.offline {
        Vec::new()
    } else {
        form.nics
            .iter()
            // `filter` sobre pares `(bridge, mac)` descarta bridges en blanco.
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
    // `cloud_init` es opcional: solo se rellena si la casilla está marcada.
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
        // Usuario por defecto «root» si el campo está vacío o en blanco.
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
    // El primer NIC se duplica en `bridge`/`mac` por compatibilidad con el
    // formato antiguo de `VmSpec`; `nics` conserva la lista completa.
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
    })
}

/// Construye y valida un [`NodeCreateRequest`] a partir del formulario de nodo.
///
/// - El nombre es obligatorio.
/// - `kind`/`backend` se traducen con [`parse_kind`] y [`parse_backend`].
/// - Solo cuando el backend es VM se embebe un `VmSpec`; los subtipos
///   `cloud`/`alpine` de equipos añaden cloud-init (con las mismas reglas que
///   en [`build_vm_spec`]).
/// - `ports` se acota al rango 1..=8 con `clamp`.
pub(super) fn build_node_request(form: &NodeForm) -> Result<NodeCreateRequest, String> {
    let name = form.name.trim().to_string();
    if name.is_empty() {
        return Err("Indica un nombre para el nodo".into());
    }
    let kind = parse_kind(&form.kind);
    let backend = parse_backend(&form.backend);
    // `vm` es `Option<VmSpec>`: solo Some para backends VM (equipos, routers
    // o switches virtualizados).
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
        })
    } else {
        None
    };
    Ok(NodeCreateRequest {
        name,
        kind,
        backend,
        subtype: form.subtype.clone(),
        // Aunque la UI limite el DragValue, se vuelve a acotar por seguridad.
        ports: form.ports.clamp(1, 8),
        // El backend calcula la posición en la topología; el formulario no la fija.
        x: None,
        y: None,
        vm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Formulario base válido reutilizable por los tests.
    fn vm_form() -> VmForm {
        let mut f = VmForm::new("lab0");
        f.name = "cliente".into();
        f.iso = "/isos/debian.iso".into();
        f
    }

    #[test]
    fn vm_spec_normaliza_nics_y_disco() {
        let mut f = vm_form();
        // MAC en blanco -> None; el segundo NIC es válido.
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
    fn vm_sin_nombre_o_sin_red_falla() {
        let mut f = vm_form();
        f.name = "  ".into();
        assert!(build_vm_spec(&f).unwrap_err().contains("nombre"));
        let mut f = vm_form();
        f.nics.clear();
        assert!(build_vm_spec(&f).unwrap_err().contains("NIC"));
    }

    #[test]
    fn alpine_tiny_exige_password_e_imagen() {
        // Primero falla por falta de contraseña; al añadirla, por imagen.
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
    fn node_request_valida_combinaciones() {
        // Router ligero netns: no debe llevar bloque `vm`.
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
        assert!(req.vm.is_none());

        // Nodo Internet con backend uplink.
        form.kind = "internet".into();
        form.backend = "uplink".into();
        form.subtype = "uplink".into();
        let req = build_node_request(&form).expect("nodo internet válido");
        assert_eq!(req.kind, NodeKind::Internet);
        assert_eq!(req.backend, NodeBackend::Uplink);
    }
}

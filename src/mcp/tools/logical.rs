use super::super::schema;
use super::*;
use crate::client::enc;
use serde_json::{json, Value};

/// Esquemas JSON de las herramientas del dominio.
pub(super) fn schemas() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    vec![
        json!({
            "name": "netlab_list_topology_snapshots",
            "description": "Lista las instantáneas de topología guardadas de un laboratorio.",
            "inputSchema": schema(json!({ "lab_id": lab_id }), &["lab_id"])
        }),
        json!({
            "name": "netlab_save_topology_snapshot",
            "description": "Guarda la topología actual del laboratorio como instantánea con nombre.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre de la instantánea de topología" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_restore_topology_snapshot",
            "description": "Restaura una instantánea de topología creando un laboratorio nuevo.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre de la instantánea de topología" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_create_uplink",
            "description": "Autoriza o actualiza el uplink del laboratorio mediante el helper sudo: modo nat (veth + subred propia y NAT opcional) o bridge (macvlan L2 sobre interfaz física), prefijo configurable y DHCP servidor/cliente. Requiere autorización explícita del usuario y la regla sudoers instalada.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "mode": { "type": "string", "enum": ["nat", "bridge"], "description": "nat: veth host↔lab con subred 10.213.<octeto>.0/<prefijo> y NAT opcional; bridge: macvlan L2 sobre interfaz física (sin tocar la red del host)" },
                "host_if": { "type": "string", "description": "Interfaz del host: nombre del veth en modo nat (por defecto nluplink0) o interfaz física existente en modo bridge (obligatoria)" },
                "nat": { "type": "boolean", "description": "Activar masquerade hacia Internet en modo nat (por defecto true)" },
                "prefix": { "type": "integer", "minimum": 24, "maximum": 30, "description": "Prefijo IPv4 de la subred del uplink en modo nat (por defecto 24)" },
                "dhcp_server": { "type": "boolean", "description": "Servidor DHCP de NetLab (dnsmasq) en el extremo host del uplink en modo nat; requiere /29 o mayor" },
                "dhcp_client": { "type": "boolean", "description": "El router netns obtiene su IP por DHCP (cliente integrado) en lugar de la IP estática .2" },
                "l2": { "type": "boolean", "description": "Compatibilidad: modo L2 sin IP en el netns raíz; con mode presente se conecta siempre al nodo Internet" }
            }), &["lab_id"])
        }),
        json!({
            "name": "netlab_disable_uplink",
            "description": "Desactiva el uplink autorizado: retira la configuración de red del laboratorio y elimina veth/macvlan, NAT y DHCP del host mediante el helper sudo. Acción con impacto en red: confirmar con el usuario.",
            "inputSchema": schema(json!({ "lab_id": lab_id }), &["lab_id"])
        }),
        json!({
            "name": "netlab_create_node",
            "description": "Crea un nodo lógico (equipment/router/switch/internet) y su primitiva real: VM QEMU/KVM, router netns Linux, switch bridge o uplink autorizado. kind: equipment|router|switch|internet; backend: vm|netns|bridge|uplink.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre del nodo" },
                "kind": { "type": "string", "enum": ["equipment", "router", "switch", "internet"] },
                "backend": { "type": "string", "enum": ["vm", "netns", "bridge", "uplink"] },
                "subtype": { "type": "string", "description": "pc, server, cloud, vm, netns, bridge..." },
                "color": { "type": "string", "description": "Color de acento opcional en formato #RRGGBB" },
                "icon": { "type": "string", "description": "Icono opcional: desktop, laptop, server, router, switch, internet, wifi, firewall, database, printer, mobile o terminal" },
                "ports": { "type": "integer", "minimum": 1, "maximum": 32, "description": "Puertos/NICs iniciales" },
                "x": { "type": "number" },
                "y": { "type": "number" },
                "vm": { "type": "object", "description": "Parámetros VmSpec para backend vm (memory_mb, cpus, disk_gb, iso, cloud_init)" }
            }), &["lab_id", "name", "kind", "backend"])
        }),
        json!({
            "name": "netlab_delete_node",
            "description": "Elimina un nodo lógico, sus cables y su primitiva. Acción destructiva: confirmar con el usuario.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "node": { "type": "string", "description": "Id del nodo lógico (vm:nombre, rt:nombre, br:nombre, inet:internet)" }
            }), &["lab_id", "node"])
        }),
        json!({
            "name": "netlab_set_node_appearance",
            "description": "Elige el color y el icono de un nodo lógico. Envía cadena vacía para restablecer el valor predeterminado del tipo de nodo.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "node": { "type": "string", "description": "Id del nodo lógico" },
                "color": { "type": "string", "description": "Color #RRGGBB o vacío para el predeterminado" },
                "icon": { "type": "string", "description": "Clave de icono (desktop, laptop, server, router, switch, internet, wifi, firewall, database, printer, mobile, terminal) o vacío" }
            }), &["lab_id", "node"])
        }),
        json!({
            "name": "netlab_add_node_port",
            "description": "Añade un puerto/NIC lógica a un switch, router netns o VM detenida.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "node": { "type": "string", "description": "Id del nodo lógico" }
            }), &["lab_id", "node"])
        }),
        json!({
            "name": "netlab_delete_node_port",
            "description": "Quita un puerto/NIC lógica liberada (sin cables) de un nodo.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "node": { "type": "string", "description": "Id del nodo lógico" },
                "port": { "type": "string", "description": "Id del puerto/NIC" }
            }), &["lab_id", "node", "port"])
        }),
        json!({
            "name": "netlab_connect_cable",
            "description": "Conecta dos puertos lógicos y materializa el cable (tap al bridge, veth, bridge auxiliar o extremo uplink). Usa puerto \"auto\" para el primer puerto libre del nodo.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "a_node": { "type": "string", "description": "Id del nodo origen" },
                "a_port": { "type": "string", "description": "Puerto/NIC origen (p1, nic0, uplink...)" },
                "b_node": { "type": "string", "description": "Id del nodo destino" },
                "b_port": { "type": "string", "description": "Puerto/NIC destino o auto" }
            }), &["lab_id", "a_node", "a_port", "b_node", "b_port"])
        }),
        json!({
            "name": "netlab_disconnect_cable",
            "description": "Desconecta y elimina un cable lógico y sus primitivas asociadas.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "cable": { "type": "string", "description": "Id del cable lógico" }
            }), &["lab_id", "cable"])
        }),
        json!({
            "name": "netlab_set_nodes_layout",
            "description": "Guarda posiciones de nodos de una vista (logical o hood) en el servidor.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "view": { "type": "string", "enum": ["logical", "hood"] },
                "positions": { "type": "object", "description": "Mapa id/key -> {x, y}" }
            }), &["lab_id", "view", "positions"])
        }),
        json!({
            "name": "netlab_configure_router",
            "description": "Configura un router netns: IPv4 por puerto, forwarding, gateway por defecto y NAT opcional.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre real del router netns" },
                "config": { "type": "object", "description": "RouterConfig: forwarding, nat, default_gateway, wan_port" },
                "ports": { "type": "array", "description": "Lista de {id, ipv4}" }
            }), &["lab_id", "name", "config"])
        }),
        json!({
            "name": "netlab_set_interface_master",
            "description": "Esclaviza una interfaz del netns a un bridge (master string) o la libera (master null).",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "iface": { "type": "string", "description": "Interfaz del netns" },
                "master": { "type": ["string", "null"], "description": "Bridge destino o null" }
            }), &["lab_id", "iface"])
        }),
    ]
}

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_list_topology_snapshots" => {
            let lab = req_str(args, "lab_id")?;
            api.call(
                "GET",
                format!("/api/labs/{}/topology-snapshots", enc(&lab)),
                None,
            )
        }
        "netlab_save_topology_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let snap = req_str(args, "name")?;
            api.call(
                "POST",
                format!("/api/labs/{}/topology-snapshots", enc(&lab)),
                Some(json!({ "name": snap })),
            )
        }
        "netlab_restore_topology_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let snap = req_str(args, "name")?;
            api.call(
                "POST",
                format!(
                    "/api/labs/{}/topology-snapshots/{}/restore",
                    enc(&lab),
                    enc(&snap)
                ),
                None,
            )
        }
        "netlab_create_uplink" => {
            let lab = req_str(args, "lab_id")?;
            let body = body_without(args, &["lab_id"]);
            for (field, allowed) in [("mode", &["nat", "bridge"][..])] {
                if let Some(value) = body.get(field).and_then(Value::as_str) {
                    if !allowed.contains(&value) {
                        return Err(ToolError::Failed(format!(
                            "valor inválido para {field}: {value} (usa nat o bridge)"
                        )));
                    }
                }
            }
            api.call(
                "POST",
                format!("/api/labs/{}/uplink", enc(&lab)),
                Some(body),
            )
        }
        "netlab_disable_uplink" => {
            let lab = req_str(args, "lab_id")?;
            api.call("DELETE", format!("/api/labs/{}/uplink", enc(&lab)), None)
        }
        "netlab_create_node" => {
            let lab = req_str(args, "lab_id")?;
            let mut body = body_without(args, &["lab_id"]);
            let kind = req_str(&body, "kind")?;
            let backend = req_str(&body, "backend")?;
            for (field, allowed) in [
                ("kind", &["equipment", "router", "switch", "internet"][..]),
                ("backend", &["vm", "netns", "bridge", "uplink"][..]),
            ] {
                let value = if field == "kind" { &kind } else { &backend };
                if !allowed.contains(&value.as_str()) {
                    return Err(ToolError::Failed(format!(
                        "valor inválido para {field}: {value}"
                    )));
                }
            }
            body["kind"] = json!(kind);
            body["backend"] = json!(backend);
            api.call("POST", format!("/api/labs/{}/nodes", enc(&lab)), Some(body))
        }
        "netlab_delete_node" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            api.call(
                "DELETE",
                format!("/api/labs/{}/nodes/{}", enc(&lab), enc(&node)),
                None,
            )
        }
        "netlab_set_node_appearance" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            let color = args
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let icon = args.get("icon").and_then(Value::as_str).unwrap_or_default();
            api.call(
                "POST",
                format!("/api/labs/{}/nodes/{}/appearance", enc(&lab), enc(&node)),
                Some(json!({ "color": color, "icon": icon })),
            )
        }
        "netlab_add_node_port" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            api.call(
                "POST",
                format!("/api/labs/{}/nodes/{}/ports", enc(&lab), enc(&node)),
                Some(json!({})),
            )
        }
        "netlab_delete_node_port" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            let port = req_str(args, "port")?;
            api.call(
                "DELETE",
                format!(
                    "/api/labs/{}/nodes/{}/ports/{}",
                    enc(&lab),
                    enc(&node),
                    enc(&port)
                ),
                None,
            )
        }
        "netlab_connect_cable" => {
            let lab = req_str(args, "lab_id")?;
            let a_node = req_str(args, "a_node")?;
            let a_port = req_str(args, "a_port")?;
            let b_node = req_str(args, "b_node")?;
            let b_port = req_str(args, "b_port")?;
            let body = json!({
                "a": { "node": a_node, "port": a_port },
                "b": { "node": b_node, "port": b_port }
            });
            api.call(
                "POST",
                format!("/api/labs/{}/cables", enc(&lab)),
                Some(body),
            )
        }
        "netlab_disconnect_cable" => {
            let lab = req_str(args, "lab_id")?;
            let cable = req_str(args, "cable")?;
            api.call(
                "DELETE",
                format!("/api/labs/{}/cables/{}", enc(&lab), enc(&cable)),
                None,
            )
        }
        "netlab_set_nodes_layout" => {
            let lab = req_str(args, "lab_id")?;
            let view = req_str(args, "view")?;
            if view != "logical" && view != "hood" {
                return Err(ToolError::Failed("view debe ser logical o hood".into()));
            }
            let positions = args.get("positions").cloned().ok_or_else(|| {
                ToolError::Failed("falta el argumento obligatorio «positions»".into())
            })?;
            api.call(
                "POST",
                format!("/api/labs/{}/layout", enc(&lab)),
                Some(json!({ "view": view, "positions": positions })),
            )
        }
        "netlab_configure_router" => {
            let lab = req_str(args, "lab_id")?;
            let name_router = req_str(args, "name")?;
            let config = args.get("config").cloned().ok_or_else(|| {
                ToolError::Failed("falta el argumento obligatorio «config»".into())
            })?;
            let ports = args.get("ports").cloned().unwrap_or_else(|| json!([]));
            api.call(
                "POST",
                format!("/api/labs/{}/nodes/{}/config", enc(&lab), enc(&name_router)),
                Some(json!({ "config": config, "ports": ports })),
            )
        }
        "netlab_set_interface_master" => {
            let lab = req_str(args, "lab_id")?;
            let iface = req_str(args, "iface")?;
            let master = args.get("master").cloned().unwrap_or(Value::Null);
            api.call(
                "POST",
                format!("/api/labs/{}/interfaces/{}/master", enc(&lab), enc(&iface)),
                Some(json!({ "master": master })),
            )
        }
        _ => Err(ToolError::Unknown),
    }
}

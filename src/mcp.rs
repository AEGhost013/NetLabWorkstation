//! Servidor MCP (Model Context Protocol) por stdio para agentes de IA.
//!
//! El subcomando `mcp` habla JSON-RPC 2.0 por stdin/stdout (un mensaje JSON
//! compacto por línea) y traduce cada herramienta a una petición HTTP a la API
//! local del backend (`127.0.0.1:<port>`), autenticándose con el token de
//! `<home>/session.token`, el mismo que usa la UI.
//!
//! Este módulo no ejecuta `ip`, QEMU ni comandos del host por sí mismo: toda
//! acción pasa por la API y conserva sus validaciones, su autenticación y la
//! auditoría del laboratorio. Si la sesión caduca por inactividad y el token
//! rota, el cliente relee el archivo y reintenta una vez.
//!
//! Los errores de protocolo (método o herramienta desconocidos, JSON inválido)
//! se responden como error JSON-RPC; los fallos de ejecución de una
//! herramienta se devuelven como resultado MCP con `isError: true`.

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

/// Versión del protocolo MCP que se anuncia si el cliente no envía una.
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";

/// Ejecuta el bucle stdio del servidor MCP hasta EOF en stdin.
///
/// Lee una línea JSON por mensaje, responde a las peticiones (las
/// notificaciones sin `id` no generan respuesta) y escribe cada respuesta
/// compacta en una sola línea de stdout. Los errores de lectura/escritura se
/// devuelven para terminar el proceso; los de protocolo se responden como
/// JSON-RPC y no cortan el bucle.
pub fn run(home: PathBuf, port: u16) -> Result<()> {
    let client = ApiClient::new(home, port);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.context("leyendo stdin del servidor MCP")?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(err) => {
                let response = rpc_error(Value::Null, -32700, &format!("JSON inválido: {err}"));
                write_message(&mut stdout, &response)?;
                continue;
            }
        };
        let response = if message.is_array() {
            // JSON-RPC batch (no usado por MCP actual, pero aceptado por clientes antiguos).
            let mut out = Vec::new();
            if let Some(items) = message.as_array() {
                for item in items {
                    if let Some(resp) = handle_message(item, &client) {
                        out.push(resp);
                    }
                }
            }
            if out.is_empty() {
                None
            } else {
                Some(Value::Array(out))
            }
        } else {
            handle_message(&message, &client)
        };
        if let Some(response) = response {
            write_message(&mut stdout, &response)?;
        }
    }
    Ok(())
}

/// Escribe una respuesta JSON compacta en una línea y la envía sin demora.
fn write_message(stdout: &mut std::io::Stdout, message: &Value) -> Result<()> {
    let text = serde_json::to_string(message)?;
    stdout.write_all(text.as_bytes())?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

/// Procesa un mensaje JSON-RPC; devuelve `None` si es una notificación.
fn handle_message(message: &Value, client: &ApiClient) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => Ok(initialize_result(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call_tool_message(&params, client),
        "" => Err((-32600, "falta el método JSON-RPC".to_string())),
        other => Err((-32601, format!("método no soportado: {other}"))),
    };
    let id = id?;
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error(id, code, &message),
    })
}

/// Construye la respuesta de `initialize` ecoando la versión pedida por el cliente.
fn initialize_result(params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);
    json!({
        "protocolVersion": requested,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": {
            "name": "netlab-workstation",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Administra NetLab Workstation: crea laboratorios aislados, bridges, veth, VLAN 802.1Q, VMs QEMU/KVM, instantáneas, uplink autorizado y plugins locales. Las acciones destructivas o con privilegios (borrar laboratorios/VMs/nodos/cables, uplink) requieren confirmación explícita del usuario. La API solo escucha en 127.0.0.1 y el backend `serve` debe estar en marcha."
    })
}

/// Crea una respuesta de error JSON-RPC.
fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Resultado de `tools/call`: valida el nombre y envuelve la salida como texto.
fn call_tool_message(params: &Value, client: &ApiClient) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, "falta el nombre de la herramienta".to_string()))?;
    if !tools().iter().any(|t| t["name"] == name) {
        return Err((-32602, format!("herramienta desconocida: {name}")));
    }
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (text, is_error) = match call_tool(name, &args, client) {
        Ok(text) => (text, false),
        Err(ToolError::Failed(message)) => (message, true),
        Err(ToolError::Unknown) => {
            return Err((-32602, format!("herramienta desconocida: {name}")));
        }
    };
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error
    }))
}

/// Error de ejecución de una herramienta.
enum ToolError {
    /// La herramienta no existe en el catálogo.
    Unknown,
    /// Fallo de validación o de la API; se muestra al modelo como texto.
    Failed(String),
}

impl From<anyhow::Error> for ToolError {
    fn from(err: anyhow::Error) -> Self {
        ToolError::Failed(err.to_string())
    }
}

/// Construye un esquema JSON de objeto con las propiedades indicadas.
fn schema(props: Value, required: &[&str]) -> Value {
    let mut value = json!({
        "type": "object",
        "properties": props,
        "additionalProperties": false
    });
    if !required.is_empty() {
        value["required"] = json!(required);
    }
    value
}

/// Catálogo de herramientas MCP expuestas al agente.
fn tools() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    let vm_name = json!({ "type": "string", "description": "Nombre de la VM" });
    let snap = json!({ "type": "string", "description": "Nombre de la instantánea" });
    vec![
        json!({
            "name": "netlab_preflight",
            "description": "Comprueba el entorno (unshare, KVM, QEMU, módulos) y devuelve el resultado de cada check.",
            "inputSchema": schema(json!({}), &[])
        }),
        json!({
            "name": "netlab_list_labs",
            "description": "Lista los laboratorios con su id, nombre y si el supervisor está vivo.",
            "inputSchema": schema(json!({}), &[])
        }),
        json!({
            "name": "netlab_get_lab",
            "description": "Devuelve el estado completo de un laboratorio: interfaces, bridges, VMs, auditoría y marcas de tiempo.",
            "inputSchema": schema(json!({ "lab_id": lab_id }), &["lab_id"])
        }),
        json!({
            "name": "netlab_create_lab",
            "description": "Crea un laboratorio nuevo con su propio netns y el bridge lab0.",
            "inputSchema": schema(json!({
                "name": { "type": "string", "description": "Nombre visible del laboratorio" }
            }), &["name"])
        }),
        json!({
            "name": "netlab_delete_lab",
            "description": "Detiene y elimina un laboratorio, sus VMs, taps y supervisores. Acción destructiva: confirmar con el usuario.",
            "inputSchema": schema(json!({ "lab_id": lab_id }), &["lab_id"])
        }),
        json!({
            "name": "netlab_export_lab",
            "description": "Exporta la configuración lógica (bridges, veth, VLAN, VMs) de un laboratorio como JSON.",
            "inputSchema": schema(json!({ "lab_id": lab_id }), &["lab_id"])
        }),
        json!({
            "name": "netlab_import_lab",
            "description": "Crea un laboratorio nuevo a partir de una configuración exportada (LabConfig).",
            "inputSchema": schema(json!({
                "name": { "type": "string", "description": "Nombre del laboratorio nuevo" },
                "config": { "type": "object", "description": "Configuración LabConfig: bridges, veths, vlans, vms" }
            }), &["config"])
        }),
        json!({
            "name": "netlab_add_bridge",
            "description": "Añade un bridge Linux dentro del netns del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre del bridge (máx. 15 caracteres)" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_delete_bridge",
            "description": "Elimina un bridge del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre del bridge" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_add_link",
            "description": "Crea un par veth dentro del netns del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre de la primera punta veth" },
                "peer": { "type": "string", "description": "Nombre de la segunda punta veth" }
            }), &["lab_id", "name", "peer"])
        }),
        json!({
            "name": "netlab_delete_link",
            "description": "Elimina una interfaz/enlace (veth, VLAN, tap) del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": { "type": "string", "description": "Nombre de la interfaz" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_add_vlan",
            "description": "Crea una subinterfaz VLAN 802.1Q sobre una interfaz padre del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "parent": { "type": "string", "description": "Interfaz padre" },
                "id": { "type": "integer", "minimum": 1, "maximum": 4094, "description": "VLAN id 802.1Q" },
                "name": { "type": "string", "description": "Nombre opcional de la VLAN" }
            }), &["lab_id", "parent", "id"])
        }),
        json!({
            "name": "netlab_add_vm",
            "description": "Crea una VM QEMU/KVM con disco qcow2 (nuevo o copiado de una imagen base), ISO opcional, NICs hacia bridges y cloud-init opcional. Campos compatibles: lab_id, name, memory_mb, cpus, disk_gb, iso, disk_image (ruta a qcow2 base, p. ej. Alpine Cloud tiny), offline (sin NICs, -nic none), bridge, mac, nics (array de {bridge, mac}), cloud_init ({user, password, ssh_key, profile: 'alpine-tiny'}).",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "memory_mb": { "type": "integer", "minimum": 64 },
                "cpus": { "type": "integer", "minimum": 1 },
                "disk_gb": { "type": "integer", "minimum": 1 },
                "iso": { "type": "string", "description": "Ruta absoluta o ISO detectada" },
                "disk_image": { "type": "string", "description": "Ruta absoluta a una imagen qcow2 base (p. ej. Alpine 3.25 x86_64 limine tiny vm); se copia como disco de la VM" },
                "offline": { "type": "boolean", "description": "Arrancar sin red (-nic none, VM aislada)" },
                "bridge": { "type": "string", "description": "Bridge de la primera NIC (compatibilidad)" },
                "mac": { "type": "string", "description": "MAC de la primera NIC (opcional)" },
                "nics": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "bridge": { "type": "string" },
                            "mac": { "type": "string" }
                        },
                        "required": ["bridge"]
                    }
                },
                "cloud_init": {
                    "type": "object",
                    "properties": {
                        "user": { "type": "string" },
                        "password": { "type": "string" },
                        "ssh_key": { "type": "string" },
                        "profile": { "type": "string", "description": "cloud-init (genérico) o alpine-tiny (Alpine Tiny Cloud offline: contraseña para root y alpine)" }
                    }
                }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_delete_vm",
            "description": "Elimina una VM del laboratorio. Acción destructiva: confirmar con el usuario.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "keep_disk": { "type": "boolean", "description": "Conservar el disco qcow2 (por defecto false)" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_start_vm",
            "description": "Arranca una VM QEMU/KVM dentro del netns del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_stop_vm",
            "description": "Detiene una VM del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "force": { "type": "boolean", "description": "Forzar apagado (por defecto false)" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_attach_vm",
            "description": "Mueve una NIC de la VM (por índice, 0 = primera) a un bridge del laboratorio. La VM debe estar detenida.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "bridge": { "type": "string", "description": "Bridge destino" },
                "nic": { "type": "integer", "minimum": 0, "description": "Índice de NIC (por defecto 0)" }
            }), &["lab_id", "name", "bridge"])
        }),
        json!({
            "name": "netlab_set_vm_iso",
            "description": "Asigna o expulsa el ISO de una VM (null o cadena vacía para expulsar).",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "iso": { "type": ["string", "null"], "description": "Ruta del ISO o null" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_get_vm_serial",
            "description": "Lee el final del log de la consola serial de una VM.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "tail": { "type": "integer", "minimum": 1024, "maximum": 200000, "description": "Bytes máximos (por defecto 20000)" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_list_snapshots",
            "description": "Lista las instantáneas de una VM.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_create_snapshot",
            "description": "Crea una instantánea de una VM (en caliente vía QMP o en frío con qemu-img).",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "snapshot": snap
            }), &["lab_id", "name", "snapshot"])
        }),
        json!({
            "name": "netlab_restore_snapshot",
            "description": "Restaura una instantánea de una VM.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "snapshot": snap
            }), &["lab_id", "name", "snapshot"])
        }),
        json!({
            "name": "netlab_delete_snapshot",
            "description": "Elimina una instantánea de una VM.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "snapshot": snap
            }), &["lab_id", "name", "snapshot"])
        }),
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
            "description": "Crea el uplink autorizado del laboratorio (veth host↔netns y NAT opcional) mediante el helper sudo. Requiere autorización explícita del usuario y la regla sudoers instalada.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "nat": { "type": "boolean", "description": "Activar NAT (masquerade) del laboratorio" },
                "host_if": { "type": "string", "description": "Interfaz del host para el uplink (opcional)" },
                "l2": { "type": "boolean", "description": "Modo L2: sin IP ni ruta dentro del lab; el supervisor coloca el extremo según el cable del nodo Internet (por defecto false, flujo L3 histórico)" }
            }), &["lab_id"])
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
        json!({
            "name": "netlab_list_plugins",
            "description": "Lista los plugins de integración disponibles, sus acciones, objetivos y problemas.",
            "inputSchema": schema(json!({}), &[])
        }),
        json!({
            "name": "netlab_run_plugin",
            "description": "Lanza una acción de un plugin contra un laboratorio (objetivo lab/interface/bridge/vm).",
            "inputSchema": schema(json!({
                "plugin_id": { "type": "string", "description": "Id del plugin" },
                "action": { "type": "string", "description": "Acción del plugin" },
                "lab_id": lab_id,
                "target": {
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["lab", "interface", "bridge", "vm"] },
                        "name": { "type": "string" }
                    }
                }
            }), &["plugin_id", "action", "lab_id"])
        }),
        json!({
            "name": "netlab_list_plugin_jobs",
            "description": "Lista las ejecuciones de plugins (opcionalmente filtradas por laboratorio).",
            "inputSchema": schema(json!({
                "lab_id": { "type": "string", "description": "Filtrar por laboratorio (opcional)" }
            }), &[])
        }),
        json!({
            "name": "netlab_get_plugin_job",
            "description": "Consulta el estado, salida y error de una ejecución de plugin.",
            "inputSchema": schema(json!({
                "job_id": { "type": "string", "description": "Id de ejecución" }
            }), &["job_id"])
        }),
        json!({
            "name": "netlab_cancel_plugin_job",
            "description": "Cancela una ejecución de plugin en curso.",
            "inputSchema": schema(json!({
                "job_id": { "type": "string", "description": "Id de ejecución" }
            }), &["job_id"])
        }),
        json!({
            "name": "netlab_get_settings",
            "description": "Devuelve ajustes actuales (directorio de ISOs y número de ISOs recientes).",
            "inputSchema": schema(json!({}), &[])
        }),
        json!({
            "name": "netlab_set_iso_dir",
            "description": "Cambia el directorio configurado de ISOs.",
            "inputSchema": schema(json!({
                "iso_dir": { "type": ["string", "null"], "description": "Ruta del directorio o null" }
            }), &[])
        }),
        json!({
            "name": "netlab_list_isos",
            "description": "Lista las ISOs detectadas y recordadas recientemente.",
            "inputSchema": schema(json!({}), &[])
        }),
    ]
}

/// Extrae un argumento de texto obligatorio.
fn req_str(args: &Value, key: &str) -> Result<String, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ToolError::Failed(format!("falta el argumento obligatorio «{key}»")))
}

/// Extrae un argumento entero obligatorio.
fn req_u64(args: &Value, key: &str) -> Result<u64, ToolError> {
    args.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| ToolError::Failed(format!("falta el argumento entero obligatorio «{key}»")))
}

/// Extrae un booleano opcional con valor por defecto.
fn opt_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// Clona los argumentos como objeto y elimina las claves internas indicadas.
fn body_without(args: &Value, skip: &[&str]) -> Value {
    let mut map = args.as_object().cloned().unwrap_or_default();
    for key in skip {
        map.remove(*key);
    }
    Value::Object(map)
}

/// Ejecuta una herramienta llamando a la API local y devolviendo texto.
fn call_tool(name: &str, args: &Value, client: &ApiClient) -> Result<String, ToolError> {
    let api = |method: &str, path: String, body: Option<Value>| -> Result<String, ToolError> {
        let response = client.request(method, &path, body.as_ref()).map_err(|err| {
            ToolError::Failed(format!(
                "no se pudo contactar con el backend en 127.0.0.1:{}: {err}. ¿Está arrancado `netlab-workstation serve`?",
                client.port
            ))
        })?;
        if (200..300).contains(&response.status) {
            if response.body.is_empty() {
                return Ok("{\"ok\":true}".to_string());
            }
            return Ok(String::from_utf8_lossy(&response.body).into_owned());
        }
        let raw = String::from_utf8_lossy(&response.body);
        let detail = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| raw.trim().to_string());
        Err(ToolError::Failed(format!(
            "la API respondió {} en {method} {path}: {detail}",
            response.status
        )))
    };

    match name {
        "netlab_preflight" => api("GET", "/api/preflight".into(), None),
        "netlab_list_labs" => api("GET", "/api/labs".into(), None),
        "netlab_get_lab" => {
            let lab = req_str(args, "lab_id")?;
            api("GET", format!("/api/labs/{}/state", enc(&lab)), None)
        }
        "netlab_create_lab" => {
            let lab_name = req_str(args, "name")?;
            api(
                "POST",
                "/api/labs".into(),
                Some(json!({ "name": lab_name })),
            )
        }
        "netlab_delete_lab" => {
            let lab = req_str(args, "lab_id")?;
            api("DELETE", format!("/api/labs/{}", enc(&lab)), None)
        }
        "netlab_export_lab" => {
            let lab = req_str(args, "lab_id")?;
            api("GET", format!("/api/labs/{}/export", enc(&lab)), None)
        }
        "netlab_import_lab" => {
            let config = args.get("config").cloned().ok_or_else(|| {
                ToolError::Failed("falta el argumento obligatorio «config»".into())
            })?;
            let mut body = json!({ "config": config });
            if let Some(lab_name) = args.get("name").and_then(Value::as_str) {
                body["name"] = json!(lab_name);
            }
            api("POST", "/api/labs/import".into(), Some(body))
        }
        "netlab_add_bridge" => {
            let lab = req_str(args, "lab_id")?;
            let bridge = req_str(args, "name")?;
            api(
                "POST",
                format!("/api/labs/{}/bridges", enc(&lab)),
                Some(json!({ "name": bridge })),
            )
        }
        "netlab_delete_bridge" => {
            let lab = req_str(args, "lab_id")?;
            let bridge = req_str(args, "name")?;
            api(
                "DELETE",
                format!("/api/labs/{}/bridges/{}", enc(&lab), enc(&bridge)),
                None,
            )
        }
        "netlab_add_link" => {
            let lab = req_str(args, "lab_id")?;
            let link = req_str(args, "name")?;
            let peer = req_str(args, "peer")?;
            api(
                "POST",
                format!("/api/labs/{}/links", enc(&lab)),
                Some(json!({ "name": link, "peer": peer })),
            )
        }
        "netlab_delete_link" => {
            let lab = req_str(args, "lab_id")?;
            let link = req_str(args, "name")?;
            api(
                "DELETE",
                format!("/api/labs/{}/links/{}", enc(&lab), enc(&link)),
                None,
            )
        }
        "netlab_add_vlan" => {
            let lab = req_str(args, "lab_id")?;
            let mut body = body_without(args, &["lab_id"]);
            // `id` debe ser numérico u16; validar aquí para dar un error claro.
            let vlan_id = req_u64(&body, "id")?;
            if !(1..=4094).contains(&vlan_id) {
                return Err(ToolError::Failed(
                    "el id de VLAN debe estar entre 1 y 4094".into(),
                ));
            }
            body["id"] = json!(vlan_id);
            api("POST", format!("/api/labs/{}/vlans", enc(&lab)), Some(body))
        }
        "netlab_add_vm" => {
            let lab = req_str(args, "lab_id")?;
            let _ = req_str(args, "name")?;
            api(
                "POST",
                format!("/api/labs/{}/vms", enc(&lab)),
                Some(body_without(args, &["lab_id"])),
            )
        }
        "netlab_delete_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let keep = opt_bool(args, "keep_disk", false);
            api(
                "DELETE",
                format!("/api/labs/{}/vms/{}?keep_disk={keep}", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_start_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            api(
                "POST",
                format!("/api/labs/{}/vms/{}/start", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_stop_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let force = opt_bool(args, "force", false);
            api(
                "POST",
                format!("/api/labs/{}/vms/{}/stop", enc(&lab), enc(&vm)),
                Some(json!({ "force": force })),
            )
        }
        "netlab_attach_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let bridge = req_str(args, "bridge")?;
            let nic = args.get("nic").and_then(Value::as_u64).unwrap_or(0);
            api(
                "POST",
                format!("/api/labs/{}/vms/{}/attach", enc(&lab), enc(&vm)),
                Some(json!({ "bridge": bridge, "nic": nic })),
            )
        }
        "netlab_set_vm_iso" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let iso = match args.get("iso") {
                Some(Value::Null) | None => Value::Null,
                Some(value) => value.clone(),
            };
            api(
                "POST",
                format!("/api/labs/{}/vms/{}/iso", enc(&lab), enc(&vm)),
                Some(json!({ "iso": iso })),
            )
        }
        "netlab_get_vm_serial" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let path = match args.get("tail").and_then(Value::as_u64) {
                Some(tail) => format!(
                    "/api/labs/{}/vms/{}/serial?tail={tail}",
                    enc(&lab),
                    enc(&vm)
                ),
                None => format!("/api/labs/{}/vms/{}/serial", enc(&lab), enc(&vm)),
            };
            api("GET", path, None)
        }
        "netlab_list_snapshots" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            api(
                "GET",
                format!("/api/labs/{}/vms/{}/snapshots", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_create_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let snapshot = req_str(args, "snapshot")?;
            api(
                "POST",
                format!("/api/labs/{}/vms/{}/snapshots", enc(&lab), enc(&vm)),
                Some(json!({ "name": snapshot })),
            )
        }
        "netlab_restore_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let snapshot = req_str(args, "snapshot")?;
            api(
                "POST",
                format!(
                    "/api/labs/{}/vms/{}/snapshots/{}/restore",
                    enc(&lab),
                    enc(&vm),
                    enc(&snapshot)
                ),
                None,
            )
        }
        "netlab_delete_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let snapshot = req_str(args, "snapshot")?;
            api(
                "DELETE",
                format!(
                    "/api/labs/{}/vms/{}/snapshots/{}",
                    enc(&lab),
                    enc(&vm),
                    enc(&snapshot)
                ),
                None,
            )
        }
        "netlab_list_topology_snapshots" => {
            let lab = req_str(args, "lab_id")?;
            api(
                "GET",
                format!("/api/labs/{}/topology-snapshots", enc(&lab)),
                None,
            )
        }
        "netlab_save_topology_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let snap = req_str(args, "name")?;
            api(
                "POST",
                format!("/api/labs/{}/topology-snapshots", enc(&lab)),
                Some(json!({ "name": snap })),
            )
        }
        "netlab_restore_topology_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let snap = req_str(args, "name")?;
            api(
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
            let mut body = json!({
                "nat": opt_bool(args, "nat", false),
                "l2": opt_bool(args, "l2", false)
            });
            if let Some(host_if) = args.get("host_if").and_then(Value::as_str) {
                body["host_if"] = json!(host_if);
            }
            api(
                "POST",
                format!("/api/labs/{}/uplink", enc(&lab)),
                Some(body),
            )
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
            api("POST", format!("/api/labs/{}/nodes", enc(&lab)), Some(body))
        }
        "netlab_delete_node" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            api(
                "DELETE",
                format!("/api/labs/{}/nodes/{}", enc(&lab), enc(&node)),
                None,
            )
        }
        "netlab_add_node_port" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            api(
                "POST",
                format!("/api/labs/{}/nodes/{}/ports", enc(&lab), enc(&node)),
                Some(json!({})),
            )
        }
        "netlab_delete_node_port" => {
            let lab = req_str(args, "lab_id")?;
            let node = req_str(args, "node")?;
            let port = req_str(args, "port")?;
            api(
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
            api(
                "POST",
                format!("/api/labs/{}/cables", enc(&lab)),
                Some(body),
            )
        }
        "netlab_disconnect_cable" => {
            let lab = req_str(args, "lab_id")?;
            let cable = req_str(args, "cable")?;
            api(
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
            api(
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
            api(
                "POST",
                format!("/api/labs/{}/nodes/{}/config", enc(&lab), enc(&name_router)),
                Some(json!({ "config": config, "ports": ports })),
            )
        }
        "netlab_set_interface_master" => {
            let lab = req_str(args, "lab_id")?;
            let iface = req_str(args, "iface")?;
            let master = args.get("master").cloned().unwrap_or(Value::Null);
            api(
                "POST",
                format!("/api/labs/{}/interfaces/{}/master", enc(&lab), enc(&iface)),
                Some(json!({ "master": master })),
            )
        }
        "netlab_list_plugins" => api("GET", "/api/plugins".into(), None),
        "netlab_run_plugin" => {
            let plugin = req_str(args, "plugin_id")?;
            let action = req_str(args, "action")?;
            let lab = req_str(args, "lab_id")?;
            let mut body = json!({ "action": action, "lab_id": lab });
            if let Some(target) = args.get("target").filter(|v| !v.is_null()) {
                body["target"] = target.clone();
            }
            api(
                "POST",
                format!("/api/plugins/{}/run", enc(&plugin)),
                Some(body),
            )
        }
        "netlab_list_plugin_jobs" => {
            let path = match args.get("lab_id").and_then(Value::as_str) {
                Some(lab) => format!("/api/plugins/jobs?lab_id={}", enc(lab)),
                None => "/api/plugins/jobs".to_string(),
            };
            api("GET", path, None)
        }
        "netlab_get_plugin_job" => {
            let job = req_str(args, "job_id")?;
            api("GET", format!("/api/plugins/jobs/{}", enc(&job)), None)
        }
        "netlab_cancel_plugin_job" => {
            let job = req_str(args, "job_id")?;
            api(
                "POST",
                format!("/api/plugins/jobs/{}/cancel", enc(&job)),
                None,
            )
        }
        "netlab_get_settings" => api("GET", "/api/settings".into(), None),
        "netlab_set_iso_dir" => {
            let iso_dir = args.get("iso_dir").cloned().unwrap_or(Value::Null);
            api(
                "POST",
                "/api/settings".into(),
                Some(json!({ "iso_dir": iso_dir })),
            )
        }
        "netlab_list_isos" => api("GET", "/api/isos".into(), None),
        _ => Err(ToolError::Unknown),
    }
}

/// Codifica un segmento de ruta URL (deja solo caracteres no reservados).
fn enc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Respuesta HTTP cruda del backend local.
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

/// Cliente HTTP mínimo sobre `TcpStream` para la API de loopback.
///
/// Evita depender de un cliente HTTP completo: las peticiones son a
/// `127.0.0.1`, sin TLS ni redirecciones, con `Connection: close`.
struct ApiClient {
    home: PathBuf,
    port: u16,
}

impl ApiClient {
    /// Crea el cliente; no abre conexiones hasta la primera herramienta.
    fn new(home: PathBuf, port: u16) -> Self {
        Self { home, port }
    }

    /// Lee el token de sesión vigente de `<home>/session.token`.
    fn token(&self) -> Result<String> {
        let path = self.home.join("session.token");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("leyendo el token de sesión en {}", path.display()))?;
        let token = text.trim().to_string();
        if token.is_empty() {
            return Err(anyhow!("el archivo {} está vacío", path.display()));
        }
        Ok(token)
    }

    /// Envía una petición y reintenta una vez si el token rotó (401).
    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<HttpResponse> {
        let token = self.token()?;
        let response = self.request_once(method, path, body, &token)?;
        if response.status == 401 {
            // La sesión pudo rotar por inactividad: releer el token y reintentar.
            let fresh = self.token()?;
            if fresh != token {
                return self.request_once(method, path, body, &fresh);
            }
        }
        Ok(response)
    }

    /// Realiza una única petición HTTP/1.1 con `Connection: close`.
    fn request_once(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: &str,
    ) -> Result<HttpResponse> {
        let payload = match body {
            Some(value) => serde_json::to_vec(value)?,
            None => Vec::new(),
        };
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port))
            .with_context(|| format!("conectando a 127.0.0.1:{}", self.port))?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;

        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nx-netlab-token: {token}\r\n",
            self.port
        );
        if body.is_some() {
            head.push_str("Content-Type: application/json\r\n");
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n", payload.len()));
        stream.write_all(head.as_bytes())?;
        if !payload.is_empty() {
            stream.write_all(&payload)?;
        }
        stream.flush()?;

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw)?;
        parse_http_response(&raw)
    }
}

/// Parsea una respuesta HTTP/1.1 (`status`, cabeceras y cuerpo, con chunked).
fn parse_http_response(raw: &[u8]) -> Result<HttpResponse> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("respuesta HTTP sin fin de cabeceras"))?;
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| anyhow!("línea de estado HTTP inválida: {status_line}"))?;
    let mut chunked = false;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }
    let body_raw = &raw[header_end + 4..];
    let body = if chunked {
        decode_chunked(body_raw)?
    } else {
        body_raw.to_vec()
    };
    Ok(HttpResponse { status, body })
}

/// Decodifica un cuerpo HTTP `Transfer-Encoding: chunked`.
fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = input.windows(2).position(|w| w == b"\r\n") else {
            return Err(anyhow!("cuerpo chunked truncado"));
        };
        let size_line = String::from_utf8_lossy(&input[..line_end]);
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .with_context(|| format!("tamaño chunked inválido: {size_text}"))?;
        input = &input[line_end + 2..];
        if size == 0 {
            break;
        }
        if input.len() < size + 2 {
            return Err(anyhow!("chunk incompleto"));
        }
        out.extend_from_slice(&input[..size]);
        input = &input[size + 2..];
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> ApiClient {
        ApiClient::new(PathBuf::from("/tmp/opencode/netlab-mcp-test"), 8787)
    }

    fn rpc(method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
    }

    #[test]
    fn enc_respeta_no_reservados_y_codifica_el_resto() {
        assert_eq!(enc("lab123"), "lab123");
        assert_eq!(enc("vm-1_a.b"), "vm-1_a.b");
        assert_eq!(enc("../a b"), "..%2Fa%20b");
    }

    #[test]
    fn initialize_ecoa_version_y_anuncia_herramientas() {
        let resp = handle_message(
            &rpc("initialize", json!({ "protocolVersion": "2025-03-26" })),
            &client(),
        )
        .expect("respuesta");
        assert_eq!(resp["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(resp["result"]["serverInfo"]["name"], "netlab-workstation");
        assert_eq!(
            resp["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
    }

    #[test]
    fn tools_list_es_un_esquema_valido() {
        let resp = handle_message(&rpc("tools/list", json!({})), &client()).expect("respuesta");
        let tools = resp["result"]["tools"].as_array().expect("array tools");
        assert!(tools.iter().any(|t| t["name"] == "netlab_create_lab"));
        assert!(tools.iter().any(|t| t["name"] == "netlab_add_vm"));
        assert!(tools.iter().any(|t| t["name"] == "netlab_create_node"));
        assert!(tools.iter().any(|t| t["name"] == "netlab_connect_cable"));
        assert!(tools.iter().any(|t| t["name"] == "netlab_run_plugin"));
        for tool in tools {
            assert!(tool["name"].is_string());
            assert!(tool["description"].is_string());
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert!(tool["inputSchema"]["properties"].is_object());
        }
    }

    #[test]
    fn notificaciones_no_generan_respuesta() {
        let msg = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle_message(&msg, &client()).is_none());
    }

    #[test]
    fn metodo_y_herramienta_desconocidos_devuelven_error_jsonrpc() {
        let resp = handle_message(&rpc("no/existe", json!({})), &client()).expect("respuesta");
        assert_eq!(resp["error"]["code"], -32601);

        let resp = handle_message(
            &rpc(
                "tools/call",
                json!({ "name": "no_existe", "arguments": {} }),
            ),
            &client(),
        )
        .expect("respuesta");
        assert_eq!(resp["error"]["code"], -32602);
    }

    #[test]
    fn tool_call_sin_argumentos_requeridos_devuelve_iserror() {
        let resp = handle_message(
            &rpc(
                "tools/call",
                json!({ "name": "netlab_get_lab", "arguments": {} }),
            ),
            &client(),
        )
        .expect("respuesta");
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .contains("lab_id"));
    }

    #[test]
    fn parsea_respuesta_http_y_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}";
        let resp = parse_http_response(raw).expect("respuesta");
        assert_eq!(resp.status, 200);
        assert_eq!(String::from_utf8_lossy(&resp.body), "{\"ok\":true}");

        let chunked = b"HTTP/1.1 400 Bad Request\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"a\":1,\r\n2\r\n }\r\n0\r\n\r\n";
        let resp = parse_http_response(chunked).expect("respuesta chunked");
        assert_eq!(resp.status, 400);
        assert_eq!(String::from_utf8_lossy(&resp.body), "{\"a\":1, }");
    }

    #[test]
    fn body_without_elimina_lab_id() {
        let args = json!({ "lab_id": "abc", "name": "vm1", "cpus": 2 });
        assert_eq!(
            body_without(&args, &["lab_id"]),
            json!({ "name": "vm1", "cpus": 2 })
        );
    }

    #[test]
    fn ruta_de_error_http_incluye_el_mensaje() {
        let raw = b"HTTP/1.1 404 Not Found\r\nContent-Length: 34\r\n\r\n{\"error\":\"laboratorio no encontrado\"}";
        // El parseo devuelve el cuerpo; call_tool es quien extrae `error`.
        let resp = parse_http_response(raw).expect("respuesta");
        assert_eq!(resp.status, 404);
        let value: Value = serde_json::from_slice(&resp.body).expect("json");
        assert_eq!(value["error"], "laboratorio no encontrado");
    }
}

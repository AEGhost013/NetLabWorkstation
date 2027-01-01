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

use crate::client::ApiClient;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

mod tools;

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
    let token_path = home.join("session.token");
    let base = resolve_backend_base(&home, port, &token_path);
    let client = ApiClient::new_lazy(base, token_path);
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

/// `true` si en `base` hay un backend sano que acepta el token de `token_path`.
fn backend_accessible(base: &str, token_path: &std::path::Path) -> bool {
    ApiClient::health_at(base).is_ok() && ApiClient::verify_access(base, token_path).is_ok()
}

/// Elige la URL base del backend: primero el puerto pedido; si no responde o
/// rechaza el token, prueba el puerto publicado en `<home>/backend.port`.
///
/// El backend (`serve` o la GUI con backend embebido) escribe ese archivo al
/// arrancar. Así el MCP sigue encontrando el backend aunque el puerto sea
/// dinámico o el configurado pertenezca a otro `NETLAB_HOME` (por ejemplo, el
/// servicio del sistema en `8787`).
fn resolve_backend_base(home: &std::path::Path, port: u16, token_path: &std::path::Path) -> String {
    let requested = format!("http://127.0.0.1:{port}");
    if backend_accessible(&requested, token_path) {
        return requested;
    }
    if let Some(discovered) = ApiClient::read_backend_port(home) {
        if discovered != port {
            let base = format!("http://127.0.0.1:{discovered}");
            if backend_accessible(&base, token_path) {
                eprintln!(
                    "[netlab mcp] el backend en {requested} no acepta el token de {}; usando {base} según backend.port",
                    token_path.display()
                );
                return base;
            }
        }
    }
    requested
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
        "tools/list" => Ok(json!({ "tools": tools::catalog() })),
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
    if !tools::catalog().iter().any(|t| t["name"] == name) {
        return Err((-32602, format!("herramienta desconocida: {name}")));
    }
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let api = Api { client };
    let (text, is_error) = match tools::call(name, &args, &api) {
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

/// Envoltorio de llamadas a la API local para las herramientas MCP.
pub(super) struct Api<'a> {
    client: &'a ApiClient,
}

impl Api<'_> {
    /// Ejecuta la petición y devuelve el cuerpo como texto MCP, convirtiendo
    /// los códigos no 2xx en errores legibles con el detalle de la API.
    pub(super) fn call(
        &self,
        method: &str,
        path: String,
        body: Option<Value>,
    ) -> Result<String, ToolError> {
        let (status, value) = self.client.send(method, &path, body.as_ref()).map_err(|err| {
            ToolError::Failed(format!(
                "no se pudo contactar con el backend en {}: {err}. ¿Está arrancado `netlab-workstation serve`?",
                self.client.base()
            ))
        })?;
        if (200..300).contains(&status) {
            if value.is_null() {
                return Ok("{\"ok\":true}".to_string());
            }
            return Ok(serde_json::to_string(&value).unwrap_or_else(|_| "{}".into()));
        }
        let detail = match &value {
            Value::Null => String::new(),
            Value::String(text) => text.trim().to_string(),
            other => other
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| other.to_string()),
        };
        Err(ToolError::Failed(format!(
            "la API respondió {status} en {method} {path}: {detail}"
        )))
    }
}

/// Error de ejecución de una herramienta.
pub(super) enum ToolError {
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
pub(super) fn schema(props: Value, required: &[&str]) -> Value {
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

/// Extrae un argumento de texto obligatorio.
pub(super) fn req_str(args: &Value, key: &str) -> Result<String, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ToolError::Failed(format!("falta el argumento obligatorio «{key}»")))
}

/// Extrae un argumento entero obligatorio.
pub(super) fn req_u64(args: &Value, key: &str) -> Result<u64, ToolError> {
    args.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| ToolError::Failed(format!("falta el argumento entero obligatorio «{key}»")))
}

/// Extrae un booleano opcional con valor por defecto.
pub(super) fn opt_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// Clona los argumentos como objeto y elimina las claves internas indicadas.
pub(super) fn body_without(args: &Value, skip: &[&str]) -> Value {
    let mut map = args.as_object().cloned().unwrap_or_default();
    for key in skip {
        map.remove(*key);
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::enc;

    fn client() -> ApiClient {
        ApiClient::new_lazy(
            "http://127.0.0.1:8787",
            PathBuf::from("/tmp/opencode/netlab-mcp-test/session.token"),
        )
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
        assert!(tools
            .iter()
            .any(|t| t["name"] == "netlab_set_node_appearance"));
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
    fn catalogo_tiene_todas_las_herramientas_sin_duplicados() {
        let tools = tools::catalog();
        assert_eq!(tools.len(), 49);
        let mut names = std::collections::HashSet::new();
        for tool in &tools {
            let name = tool["name"].as_str().expect("nombre");
            assert!(
                names.insert(name.to_string()),
                "herramienta duplicada: {name}"
            );
        }
    }

    #[test]
    fn body_without_elimina_lab_id() {
        let args = json!({ "lab_id": "abc", "name": "vm1", "cpus": 2 });
        assert_eq!(
            body_without(&args, &["lab_id"]),
            json!({ "name": "vm1", "cpus": 2 })
        );
    }
}

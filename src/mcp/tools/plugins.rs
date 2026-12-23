//! Herramientas MCP de plugins locales de integración: listado, ejecución de
//! acciones y seguimiento/cancelación de las ejecuciones (jobs).

use super::super::schema;
use super::*;
use crate::client::enc;
use serde_json::{json, Value};

/// Esquemas JSON de las herramientas del dominio.
pub(super) fn schemas() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    vec![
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
    ]
}

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_list_plugins" => api.call("GET", "/api/plugins".into(), None),
        "netlab_run_plugin" => {
            let plugin = req_str(args, "plugin_id")?;
            let action = req_str(args, "action")?;
            let lab = req_str(args, "lab_id")?;
            let mut body = json!({ "action": action, "lab_id": lab });
            // `target` es opcional; si viene null o ausente se omite del cuerpo.
            if let Some(target) = args.get("target").filter(|v| !v.is_null()) {
                body["target"] = target.clone();
            }
            api.call(
                "POST",
                format!("/api/plugins/{}/run", enc(&plugin)),
                Some(body),
            )
        }
        "netlab_list_plugin_jobs" => {
            // Filtro opcional por laboratorio como query string codificado.
            let path = match args.get("lab_id").and_then(Value::as_str) {
                Some(lab) => format!("/api/plugins/jobs?lab_id={}", enc(lab)),
                None => "/api/plugins/jobs".to_string(),
            };
            api.call("GET", path, None)
        }
        "netlab_get_plugin_job" => {
            let job = req_str(args, "job_id")?;
            api.call("GET", format!("/api/plugins/jobs/{}", enc(&job)), None)
        }
        "netlab_cancel_plugin_job" => {
            let job = req_str(args, "job_id")?;
            api.call(
                "POST",
                format!("/api/plugins/jobs/{}/cancel", enc(&job)),
                None,
            )
        }
        _ => Err(ToolError::Unknown),
    }
}

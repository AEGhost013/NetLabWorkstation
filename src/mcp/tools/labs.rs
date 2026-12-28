use super::super::schema;
use super::*;
use crate::client::enc;
use serde_json::{json, Value};

/// Esquemas JSON de las herramientas del dominio.
pub(super) fn schemas() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    vec![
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
            "description": "Crea un laboratorio nuevo con su propio netns y el bridge lab0. El tipo (high_level, low_level o realistic) es opcional y por defecto high_level.",
            "inputSchema": schema(json!({
                "name": { "type": "string", "description": "Nombre visible del laboratorio" },
                "lab_type": {
                    "type": "string",
                    "enum": ["high_level", "low_level", "realistic"],
                    "description": "Tipo de laboratorio: high_level (equipos), low_level (primitivas Linux) o realistic (plano y costos)"
                }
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
    ]
}

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_list_labs" => api.call("GET", "/api/labs".into(), None),
        "netlab_get_lab" => {
            let lab = req_str(args, "lab_id")?;
            api.call("GET", format!("/api/labs/{}/state", enc(&lab)), None)
        }
        "netlab_create_lab" => {
            let lab_name = req_str(args, "name")?;
            let mut body = json!({ "name": lab_name });
            if let Some(lab_type) = args.get("lab_type").and_then(Value::as_str) {
                let parsed = crate::protocol::LabType::parse(lab_type).ok_or_else(|| {
                    ToolError::Failed(
                        "lab_type inválido; usa high_level, low_level o realistic".into(),
                    )
                })?;
                body["lab_type"] = json!(parsed.key());
            }
            api.call("POST", "/api/labs".into(), Some(body))
        }
        "netlab_delete_lab" => {
            let lab = req_str(args, "lab_id")?;
            api.call("DELETE", format!("/api/labs/{}", enc(&lab)), None)
        }
        "netlab_export_lab" => {
            let lab = req_str(args, "lab_id")?;
            api.call("GET", format!("/api/labs/{}/export", enc(&lab)), None)
        }
        "netlab_import_lab" => {
            let config = args.get("config").cloned().ok_or_else(|| {
                ToolError::Failed("falta el argumento obligatorio «config»".into())
            })?;
            let mut body = json!({ "config": config });
            if let Some(lab_name) = args.get("name").and_then(Value::as_str) {
                body["name"] = json!(lab_name);
            }
            api.call("POST", "/api/labs/import".into(), Some(body))
        }
        _ => Err(ToolError::Unknown),
    }
}

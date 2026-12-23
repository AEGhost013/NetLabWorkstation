//! Herramientas MCP del dominio «sistema»: preflight, ajustes e ISOs.
//!
//! `schemas_head` y `schemas_tail` se separan para conservar el orden original
//! del catálogo (estas herramientas van al principio y al final del mismo).

use super::super::schema;
use super::*;
use serde_json::{json, Value};

/// Herramientas del sistema comprobadas al inicio del catálogo.
pub(super) fn schemas_head() -> Vec<Value> {
    vec![json!({
        "name": "netlab_preflight",
        "description": "Comprueba el entorno (unshare, KVM, QEMU, módulos) y devuelve el resultado de cada check.",
        "inputSchema": schema(json!({}), &[])
    })]
}

/// Herramientas de ajustes e ISOs al final del catálogo.
pub(super) fn schemas_tail() -> Vec<Value> {
    vec![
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

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_preflight" => api.call("GET", "/api/preflight".into(), None),
        "netlab_get_settings" => api.call("GET", "/api/settings".into(), None),
        "netlab_set_iso_dir" => {
            // Si el cliente omite `iso_dir`, se envía `null` explícito para
            // limpiar el directorio configurado.
            let iso_dir = args.get("iso_dir").cloned().unwrap_or(Value::Null);
            api.call(
                "POST",
                "/api/settings".into(),
                Some(json!({ "iso_dir": iso_dir })),
            )
        }
        "netlab_list_isos" => api.call("GET", "/api/isos".into(), None),
        _ => Err(ToolError::Unknown),
    }
}

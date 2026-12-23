//! Herramientas MCP de capa 2: bridges, enlaces veth y subinterfaces VLAN
//! dentro del netns aislado del laboratorio.
//!
//! Los identificadores que se insertan en la URL pasan por `enc` para evitar
//! caracteres reservados o rutas mal formadas.

use super::super::schema;
use super::*;
use crate::client::enc;
use serde_json::{json, Value};

/// Esquemas JSON de las herramientas del dominio.
pub(super) fn schemas() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    vec![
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
    ]
}

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_add_bridge" => {
            let lab = req_str(args, "lab_id")?;
            let bridge = req_str(args, "name")?;
            api.call(
                "POST",
                format!("/api/labs/{}/bridges", enc(&lab)),
                Some(json!({ "name": bridge })),
            )
        }
        "netlab_delete_bridge" => {
            let lab = req_str(args, "lab_id")?;
            let bridge = req_str(args, "name")?;
            api.call(
                "DELETE",
                format!("/api/labs/{}/bridges/{}", enc(&lab), enc(&bridge)),
                None,
            )
        }
        "netlab_add_link" => {
            let lab = req_str(args, "lab_id")?;
            let link = req_str(args, "name")?;
            let peer = req_str(args, "peer")?;
            api.call(
                "POST",
                format!("/api/labs/{}/links", enc(&lab)),
                Some(json!({ "name": link, "peer": peer })),
            )
        }
        "netlab_delete_link" => {
            let lab = req_str(args, "lab_id")?;
            let link = req_str(args, "name")?;
            api.call(
                "DELETE",
                format!("/api/labs/{}/links/{}", enc(&lab), enc(&link)),
                None,
            )
        }
        "netlab_add_vlan" => {
            let lab = req_str(args, "lab_id")?;
            // Copiamos los argumentos restantes como cuerpo JSON de la API,
            // pero el id se valida y normaliza aquí antes de enviarlo.
            let mut body = body_without(args, &["lab_id"]);
            // `id` debe ser numérico u16; validar aquí para dar un error claro.
            let vlan_id = req_u64(&body, "id")?;
            if !(1..=4094).contains(&vlan_id) {
                return Err(ToolError::Failed(
                    "el id de VLAN debe estar entre 1 y 4094".into(),
                ));
            }
            body["id"] = json!(vlan_id);
            api.call("POST", format!("/api/labs/{}/vlans", enc(&lab)), Some(body))
        }
        _ => Err(ToolError::Unknown),
    }
}

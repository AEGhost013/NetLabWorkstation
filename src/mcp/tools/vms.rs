use super::super::schema;
use super::*;
use crate::client::enc;
use serde_json::{json, Value};

/// Esquemas JSON de las herramientas del dominio.
pub(super) fn schemas() -> Vec<Value> {
    let lab_id = json!({ "type": "string", "description": "Id alfanumérico del laboratorio" });
    let vm_name = json!({ "type": "string", "description": "Nombre de la VM" });
    let snap = json!({ "type": "string", "description": "Nombre de la instantánea" });
    let shared_folders = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "description": "Nombre corto único (1–32, letras/números/._-); etiqueta 9p netlab_<name>" },
            "path": { "type": "string", "description": "Ruta absoluta de una carpeta existente del host" },
            "read_only": { "type": "boolean", "description": "Solo lectura (por defecto true)" }
        },
        "required": ["name", "path"]
    });
    vec![
        json!({
            "name": "netlab_add_vm",
            "description": "Crea una VM QEMU/KVM con disco qcow2 (nuevo o copiado de una imagen base), ISO opcional, NICs hacia bridges, cloud-init opcional y carpetas compartidas virtio-9p. Campos compatibles: lab_id, name, memory_mb, cpus, disk_gb, iso, disk_image (ruta a qcow2 base, p. ej. Alpine Cloud tiny), offline (sin NICs, -nic none), bridge, mac, nics (array de {bridge, mac}), cloud_init ({user, password, ssh_key, profile: 'alpine-tiny'}), shared_folders (array de {name, path, read_only?}). Cada carpeta se expone como etiqueta 9p netlab_<name> (solo lectura por defecto).",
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
                },
                "shared_folders": shared_folders_schema(&shared_folders)
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_set_vm_config",
            "description": "Actualiza RAM (memory_mb, 128–65536), vCPUs (cpus, 1–64) o tamaño de disco (disk_gb, 1–512) de una VM detenida. Los campos omitidos conservan su valor; el disco solo puede ampliarse (qemu-img resize).",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "memory_mb": { "type": "integer", "minimum": 128, "maximum": 65536, "description": "Memoria RAM en MiB" },
                "cpus": { "type": "integer", "minimum": 1, "maximum": 64, "description": "Número de vCPUs" },
                "disk_gb": { "type": "integer", "minimum": 1, "maximum": 512, "description": "Tamaño de disco en GiB (solo ampliar)" }
            }), &["lab_id", "name"])
        }),
        json!({
            "name": "netlab_set_vm_shared_folders",
            "description": "Reemplaza las carpetas del host compartidas con una VM mediante virtio-9p. Cada carpeta se expone como etiqueta netlab_<name> (read_only=true por defecto). Si la VM está en marcha, los cambios se aplican al reiniciarla. En el invitado: sudo mkdir -p /mnt/<name> && sudo mount -t 9p -o trans=virtio,version=9p2000.L[,ro] netlab_<name> /mnt/<name>.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "folders": shared_folders_schema(&shared_folders)
            }), &["lab_id", "name", "folders"])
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
            "name": "netlab_send_vm_serial",
            "description": "Envía texto a la consola serial de una VM en ejecución (bytes tal cual; incluye \\n para pulsar Enter). Útil para iniciar sesión o ejecutar comandos en la invitada. No registra la entrada en la auditoría del laboratorio.",
            "inputSchema": schema(json!({
                "lab_id": lab_id,
                "name": vm_name,
                "data": { "type": "string", "minLength": 1, "maxLength": 8192, "description": "Texto a enviar a la consola serial (incluye \\n si hace falta)" }
            }), &["lab_id", "name", "data"])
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
    ]
}

/// Esquema de una carpeta compartida reutilizado por alta y edición.
fn shared_folders_schema(item: &Value) -> Value {
    json!({
        "type": "array",
        "maxItems": 16,
        "items": item
    })
}

/// Ejecuta una herramienta de este dominio; devuelve error si no pertenece.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    match name {
        "netlab_add_vm" => {
            let lab = req_str(args, "lab_id")?;
            let _ = req_str(args, "name")?;
            api.call(
                "POST",
                format!("/api/labs/{}/vms", enc(&lab)),
                Some(body_without(args, &["lab_id"])),
            )
        }
        "netlab_delete_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let keep = opt_bool(args, "keep_disk", false);
            api.call(
                "DELETE",
                format!("/api/labs/{}/vms/{}?keep_disk={keep}", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_start_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            api.call(
                "POST",
                format!("/api/labs/{}/vms/{}/start", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_stop_vm" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let force = opt_bool(args, "force", false);
            api.call(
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
            api.call(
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
            api.call(
                "POST",
                format!("/api/labs/{}/vms/{}/iso", enc(&lab), enc(&vm)),
                Some(json!({ "iso": iso })),
            )
        }
        "netlab_set_vm_config" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            api.call(
                "PUT",
                format!("/api/labs/{}/vms/{}/config", enc(&lab), enc(&vm)),
                Some(body_without(args, &["lab_id", "name"])),
            )
        }
        "netlab_set_vm_shared_folders" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let folders = match args.get("folders") {
                Some(value) if value.is_array() => value.clone(),
                _ => {
                    return Err(ToolError::Failed(
                        "el argumento «folders» debe ser un array de {name, path, read_only?}"
                            .into(),
                    ));
                }
            };
            api.call(
                "PUT",
                format!("/api/labs/{}/vms/{}/shared-folders", enc(&lab), enc(&vm)),
                Some(json!({ "folders": folders })),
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
            api.call("GET", path, None)
        }
        "netlab_send_vm_serial" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let data = req_str(args, "data")?;
            if data.is_empty() {
                return Err(ToolError::Failed(
                    "el argumento «data» no puede estar vacío".into(),
                ));
            }
            api.call(
                "POST",
                format!("/api/labs/{}/vms/{}/serial", enc(&lab), enc(&vm)),
                Some(json!({ "data": data })),
            )
        }
        "netlab_list_snapshots" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            api.call(
                "GET",
                format!("/api/labs/{}/vms/{}/snapshots", enc(&lab), enc(&vm)),
                None,
            )
        }
        "netlab_create_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let snapshot = req_str(args, "snapshot")?;
            api.call(
                "POST",
                format!("/api/labs/{}/vms/{}/snapshots", enc(&lab), enc(&vm)),
                Some(json!({ "name": snapshot })),
            )
        }
        "netlab_restore_snapshot" => {
            let lab = req_str(args, "lab_id")?;
            let vm = req_str(args, "name")?;
            let snapshot = req_str(args, "snapshot")?;
            api.call(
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
            api.call(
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
        _ => Err(ToolError::Unknown),
    }
}

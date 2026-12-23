//! Catálogo y despacho de herramientas MCP por dominio.
//!
//! Cada submódulo define los esquemas y las llamadas HTTP de un dominio. El
//! catálogo conserva el orden original de las herramientas y el despacho
//! delega en cada dominio manteniendo intacto el contrato de errores.

mod l2;
mod labs;
mod logical;
mod plugins;
mod system;
mod vms;

pub(super) use super::{body_without, opt_bool, req_str, req_u64, Api, ToolError};
use serde_json::Value;

/// Catálogo completo de herramientas MCP en el orden original.
pub(super) fn catalog() -> Vec<Value> {
    // El orden de extensión importa: define el orden visible en `tools/list`.
    let mut tools = Vec::new();
    tools.extend(system::schemas_head());
    tools.extend(labs::schemas());
    tools.extend(l2::schemas());
    tools.extend(vms::schemas());
    tools.extend(logical::schemas());
    tools.extend(plugins::schemas());
    tools.extend(system::schemas_tail());
    tools
}

/// Despacha una herramienta al dominio correspondiente.
pub(super) fn call(name: &str, args: &Value, api: &Api<'_>) -> Result<String, ToolError> {
    // Cada brazo agrupa los nombres de un dominio y delega en su `call`; ese
    // submódulo devuelve `ToolError::Unknown` si el nombre no le corresponde.
    match name {
        "netlab_preflight" | "netlab_get_settings" | "netlab_set_iso_dir" | "netlab_list_isos" => {
            system::call(name, args, api)
        }
        "netlab_list_labs" | "netlab_get_lab" | "netlab_create_lab" | "netlab_delete_lab"
        | "netlab_export_lab" | "netlab_import_lab" => labs::call(name, args, api),
        "netlab_add_bridge"
        | "netlab_delete_bridge"
        | "netlab_add_link"
        | "netlab_delete_link"
        | "netlab_add_vlan" => l2::call(name, args, api),
        "netlab_add_vm"
        | "netlab_delete_vm"
        | "netlab_start_vm"
        | "netlab_stop_vm"
        | "netlab_attach_vm"
        | "netlab_set_vm_iso"
        | "netlab_get_vm_serial"
        | "netlab_list_snapshots"
        | "netlab_create_snapshot"
        | "netlab_restore_snapshot"
        | "netlab_delete_snapshot" => vms::call(name, args, api),
        "netlab_list_topology_snapshots"
        | "netlab_save_topology_snapshot"
        | "netlab_restore_topology_snapshot"
        | "netlab_create_uplink"
        | "netlab_create_node"
        | "netlab_delete_node"
        | "netlab_add_node_port"
        | "netlab_delete_node_port"
        | "netlab_connect_cable"
        | "netlab_disconnect_cable"
        | "netlab_set_nodes_layout"
        | "netlab_configure_router"
        | "netlab_set_interface_master" => logical::call(name, args, api),
        "netlab_list_plugins"
        | "netlab_run_plugin"
        | "netlab_list_plugin_jobs"
        | "netlab_get_plugin_job"
        | "netlab_cancel_plugin_job" => plugins::call(name, args, api),
        _ => Err(ToolError::Unknown),
    }
}

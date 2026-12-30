# Servidor MCP para agentes de IA

El subcomando `mcp` expone NetLab Workstation como servidor **Model Context
Protocol** por **stdio** (JSON-RPC 2.0, un objeto compacto por línea). No habla
directamente con netns, QEMU ni el host: traduce cada herramienta a la API HTTP
local del backend `serve` en `127.0.0.1:<puerto>` y se autentica con el token de
`<home>/session.token`.

## Requisitos

- El backend `netlab-workstation serve` debe estar arrancado con el mismo
  `NETLAB_HOME` y puerto (por defecto 8787).
- El backend publica su puerto activo en `<home>/backend.port` (también la GUI
  con backend embebido). Si el `--port` configurado no responde o rechaza el
  token del `NETLAB_HOME` (por ejemplo, porque `8787` lo ocupa el servicio del
  sistema con otro usuario/home), el MCP prueba el puerto de `backend.port`
  antes de fallar. Así funciona aunque la GUI haya elegido un puerto libre.
- El proceso MCP debe ejecutarse con el mismo usuario y `NETLAB_HOME` que el
  servicio para poder leer `session.token` (0600).
- Si la sesión caduca y el token rota, el cliente MCP relee el archivo y
  reintenta una vez.

## Configuración del cliente

Ejemplo típico (Claude Desktop, OpenCode, etc.):

```json
{
  "mcpServers": {
    "netlab-workstation": {
      "command": "/ruta/a/netlab-workstation",
      "args": ["mcp", "--port", "8787"],
      "env": { "NETLAB_HOME": "/home/tu-usuario/.netlab-workstation" }
    }
  }
}
```

## Protocolo

- `initialize`: responde con `protocolVersion`, `capabilities.tools` y
  `serverInfo { name: "netlab-workstation", version }`.
- `tools/list`: devuelve todas las herramientas con `name`, `description` e
  `inputSchema` (JSON Schema).
- `tools/call`: valida el nombre de la herramienta, ejecuta la petición HTTP y
  envuelve la salida como contenido de texto. Los fallos de una herramienta
  vuelven como resultado MCP con `isError: true`; los errores de protocolo como
  error JSON-RPC.
- `ping` y notificaciones estándar.

## Herramientas (`netlab_*`)

Todas las que operan sobre un laboratorio reciben `lab_id`.

### Sistema y ajustes

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_preflight` | — | Comprobaciones del entorno |
| `netlab_get_settings` | — | Ajustes actuales (`iso_dir`, `theme`, `accent`) y nº de ISOs recientes |
| `netlab_set_iso_dir` | `iso_dir: string\|null` | Cambia el directorio de ISOs |
| `netlab_list_isos` | — | ISOs detectadas y recientes |

### Laboratorios

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_list_labs` | — | Lista labs con id, nombre y `alive` |
| `netlab_get_lab` | `lab_id` | Estado completo (interfaces, bridges, VMs, auditoría) |
| `netlab_create_lab` | `name`, `lab_type?` | Crea lab con netns y bridge `lab0`; `lab_type` = `high_level` (defecto), `low_level` o `realistic` |
| `netlab_delete_lab` | `lab_id` | **Destructiva**: detiene y elimina lab, VMs, taps y supervisores |
| `netlab_export_lab` | `lab_id` | Exporta `LabConfig` como JSON |
| `netlab_import_lab` | `config`, `name?`, `lab_type?` | Crea lab nuevo desde `LabConfig` |

### Red L2

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_add_bridge` | `lab_id`, `name` | Crea bridge (máx. 15 caracteres) |
| `netlab_delete_bridge` | `lab_id`, `name` | **Destructiva**: elimina bridge |
| `netlab_add_link` | `lab_id`, `name`, `peer` | Crea veth |
| `netlab_delete_link` | `lab_id`, `name` | **Destructiva**: elimina interfaz/enlace |
| `netlab_add_vlan` | `lab_id`, `parent`, `id` (1–4094), `name?` | Crea VLAN 802.1Q |

### VMs

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_add_vm` | `lab_id`, `name`, `memory_mb?`, `cpus?`, `disk_gb?`, `iso?`, `disk_image?`, `offline?`, `bridge?`, `mac?`, `nics?`, `cloud_init?`, `shared_folders?` | Crea VM QEMU/KVM |
| `netlab_set_vm_shared_folders` | `lab_id`, `name`, `folders: {name, path, read_only?}[]` | Reemplaza carpetas compartidas virtio-9p (solo lectura por defecto; si está encendida se aplica al reiniciar) |
| `netlab_delete_vm` | `lab_id`, `name`, `keep_disk?` | **Destructiva**: elimina VM |
| `netlab_start_vm` | `lab_id`, `name` | Arranca VM |
| `netlab_stop_vm` | `lab_id`, `name`, `force?` | Detiene VM (ordenado por defecto) |
| `netlab_attach_vm` | `lab_id`, `name`, `bridge`, `nic?` | Mueve NIC (índice 0 = primera) a un bridge; VM detenida |
| `netlab_set_vm_iso` | `lab_id`, `name`, `iso: string\|null` | Fija o expulsa ISO |
| `netlab_get_vm_serial` | `lab_id`, `name`, `tail?` (1024–200000) | Último tramo del log serial |
| `netlab_send_vm_serial` | `lab_id`, `name`, `data` (1–8192 bytes) | Envía texto a la consola serial de una VM en ejecución (incluye `\n` para Enter) |

### Instantáneas

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_list_snapshots` | `lab_id`, `name` | Lista instantáneas de VM |
| `netlab_create_snapshot` | `lab_id`, `name`, `snapshot` | Crea instantánea (caliente QMP / fría qemu-img) |
| `netlab_restore_snapshot` | `lab_id`, `name`, `snapshot` | Restaura instantánea |
| `netlab_delete_snapshot` | `lab_id`, `name`, `snapshot` | Elimina instantánea |
| `netlab_list_topology_snapshots` | `lab_id` | Lista instantáneas de topología |
| `netlab_save_topology_snapshot` | `lab_id`, `name` | Guarda instantánea de topología |
| `netlab_restore_topology_snapshot` | `lab_id`, `name` | Restaura topología en un lab nuevo |

### Topología lógica y routers

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_create_node` | `lab_id`, `name`, `kind`, `backend`, `subtype?`, `color?`, `icon?`, `ports?` (1–32), `x?`, `y?`, `vm?` | Crea nodo lógico y primitiva real |
| `netlab_delete_node` | `lab_id`, `node` | **Destructiva**: borra nodo, cables y primitiva |
| `netlab_set_node_appearance` | `lab_id`, `node`, `color?`, `icon?` | Cambia color (`#RRGGBB`) e icono del nodo; vacío restablece el predeterminado |
| `netlab_add_node_port` | `lab_id`, `node` | Añade puerto/NIC lógica |
| `netlab_delete_node_port` | `lab_id`, `node`, `port` | Quita puerto libre (sin cables) |
| `netlab_connect_cable` | `lab_id`, `a_node`, `a_port`, `b_node`, `b_port` | Conecta puertos y materializa el cable; `b_port: "auto"` usa el primer puerto libre |
| `netlab_disconnect_cable` | `lab_id`, `cable` | Elimina cable y primitivas |
| `netlab_set_nodes_layout` | `lab_id`, `view` (`logical`\|`hood`), `positions` | Guarda posiciones en el servidor |
| `netlab_configure_router` | `lab_id`, `name`, `config`, `ports?` | Configura router netns (IPv4 por puerto, forwarding, gateway, NAT) |
| `netlab_set_interface_master` | `lab_id`, `iface`, `master: string\|null` | Esclaviza interfaz a bridge o la libera |

Identificadores de nodo lógico: `vm:<nombre>`, `rt:<nombre>`, `br:<nombre>`,
`inet:internet`.

`config` de router: `{ forwarding, nat, default_gateway, wan_port }`;
`ports`: `[{ id, ipv4 }]`.

### Uplink

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_create_uplink` | `lab_id`, `mode?` (`nat`/`bridge`), `host_if?`, `prefix?` (`24`–`30`), `nat?`, `dhcp_server?`, `dhcp_client?`, `l2?` | **Privilegiada**: autoriza o reaplica el uplink mediante helper sudo. `nat`: veth host↔netns con subred `10.213.<octeto>.0/<prefix>`, NAT opcional y servidor DHCP `dnsmasq` opcional; `bridge`: macvlan L2 sobre interfaz física existente sin tocar la red del host, con DHCP externo o estático en las VMs. Requiere autorización explícita y regla sudoers |
| `netlab_disable_uplink` | `lab_id` | **Privilegiada**: desactiva el uplink, limpia direcciones/rutas del lab y elimina veth/macvlan, NAT y DHCP del host mediante helper sudo |

### Plugins

| Herramienta | Argumentos | Uso |
|---|---|---|
| `netlab_list_plugins` | — | Lista plugins, acciones, objetivos y problemas |
| `netlab_run_plugin` | `plugin_id`, `action`, `lab_id`, `target? {kind, name}` | Lanza una acción |
| `netlab_list_plugin_jobs` | `lab_id?` | Lista ejecuciones |
| `netlab_get_plugin_job` | `job_id` | Estado, salida y error |
| `netlab_cancel_plugin_job` | `job_id` | Cancela ejecución en curso |

## Seguridad

- El MCP hereda todas las validaciones y la auditoría de la API.
- Las acciones destructivas o privilegiadas (`netlab_delete_lab`,
  `netlab_delete_vm`, `netlab_delete_bridge`, `netlab_delete_link`,
  `netlab_delete_node`, `netlab_create_uplink`, `netlab_disable_uplink`) solo deben invocarse con
  confirmación explícita del usuario; la descripción de cada herramienta se lo
  indica al modelo.
- Los fallos de herramienta se devuelven como resultado MCP con `isError: true`
  y texto explicativo; los errores de protocolo como error JSON-RPC.


## Estructura interna

El servidor vive en `src/mcp/`: `mod.rs` implementa el bucle JSON-RPC, la
autenticación mediante `crate::client::ApiClient` y los helpers de validación;
`tools/` reparte el catálogo de esquemas y el despacho de llamadas por dominio
(`labs`, `l2`, `vms`, `logical`, `plugins` y `system`). El catálogo conserva
las mismas herramientas y el mismo contrato de errores.

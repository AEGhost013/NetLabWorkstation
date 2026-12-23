# Modelo de datos y persistencia

Tipos definidos en `src/protocol.rs` y persistidos por `src/manager.rs` y
`src/supervisor.rs`.

## Protocolo backend ↔ supervisor

### `Request`

Enum JSON con etiqueta `op` en `snake_case`, enviado por línea al socket de
control del supervisor:

| `op` | Campos | Uso |
|---|---|---|
| `ping` | — | Comprobar vida del supervisor |
| `state` | — | Devolver `LabState` |
| `shutdown` | — | Parar el supervisor y sus recursos |
| `add_bridge` / `del_bridge` | `name` | Gestionar bridges |
| `add_veth` | `name`, `peer` | Crear veth |
| `add_vlan` | `parent`, `id`, `name?` | Crear VLAN 802.1Q |
| `del_link` | `name` | Borrar enlace/interfaz |
| `add_vm` | `spec: VmSpec` | Crear VM |
| `start_vm` / `stop_vm` | `name`, `force: bool` | Arrancar / parar VM |
| `del_vm` | `name`, `keep_disk: bool` | Borrar VM |
| `attach_vm` | `name`, `bridge`, `nic` | Mover NIC a bridge |
| `set_vm_iso` | `name`, `iso?` | Fijar/expulsar ISO |
| `snapshot_vm` / `restore_vm` / `del_snapshot` / `list_snapshots` | `name`, `snapshot` | Instantáneas de VM |
| `create_node` | `spec: NodeCreateRequest` | Crear nodo lógico y primitiva |
| `delete_node` | `id` | Borrar nodo, cables y primitiva |
| `connect_cable` | `a`, `b: CableEndpoint` | Crear cable y primitivas |
| `disconnect_cable` | `id` | Eliminar cable y primitivas |
| `set_positions` | `view`, `positions` | Guardar layout de vista |
| `configure_router` | `name`, `config`, `ports` | Configurar router netns |
| `set_master` | `iface`, `master?` | Esclavizar/liberar interfaz |
| `add_node_port` / `del_node_port` | `node`, `port?` | Añadir/quitar puerto lógico |
| `set_uplink_info` | `info: UplinkInfo` | Registrar uplink del nodo Internet |
| `restore_logical` | `logical: LogicalConfig` | Restaurar topología lógica; si viene vacía, sintetizarla desde L2 |
| `config` | — | Exportar topología lógica |
| `record` | `action`, `ok`, `detail` | Añadir evento de auditoría |

El supervisor responde `RpcResponse { ok, data?, error? }`.

## Tipos principales

### Topología exportable — `LabConfig`

```json
{
  "bridges": ["lab0"],
  "veths": [{ "name": "v0", "peer": "v1" }],
  "vlans": [{ "parent": "lab0", "id": 10, "name": "vlan10" }],
  "vms": [ /* VmSpec[] */ ],
  "logical": { /* LogicalConfig */ }
}
```

### VM — `VmSpec`

Campos: `name`, `memory_mb` (512), `cpus` (1), `disk_gb` (8), `iso`,
`bridge` (compat.), `mac` (compat.), `nics: NicSpec[]`, `cloud_init?`,
`disk_image?`, `offline` (false), `role`, `subtype`.

`NicSpec`: `{ bridge, mac? }`.

`CloudInit`: `{ user: "root", password?, ssh_key?, profile? }`.

`profile`: `null`/`generic`/`cloud-init` → Debian/Ubuntu; `alpine-tiny` →
Alpine Tiny Cloud.

### Nodo lógico — `LogicalNode`

```json
{
  "id": "n1",
  "name": "pc1",
  "kind": "equipment | router | switch | internet",
  "backend": "vm | netns | bridge | uplink",
  "subtype": "pc | server | cloud | alpine | router-netns | router-vm | switch-bridge | switch-vm | internet",
  "ref_name": "pc1",
  "x": 100.0,
  "y": 120.0,
  "ports": [ /* LogicalPort[] */ ],
  "router": { /* RouterConfig */ },
  "status": "up",
  "error": null
}
```

`LogicalPort`: `{ id, name, nic?, ifname?, ipv4?, mac?, addresses: [] }`.

`RouterConfig`: `{ forwarding, nat, default_gateway?, wan_port? }`.

`RouterPortConfig`: `{ id, ipv4? }` (CIDR).

### Cable lógico — `LogicalCable`

```json
{
  "id": "c1",
  "a": { "node": "n1", "port": "p1" },
  "b": { "node": "n2", "port": "p2" },
  "kind": "vm_bridge | vm_vm | vm_router | bridge_bridge | bridge_router | router_router | uplink_bridge | uplink_router | uplink_vm",
  "aux_bridge": "nlaux...",
  "if_a": "tap-...",
  "if_b": "veth-..."
}
```

### Uplink — `UplinkInfo`

```json
{ "host_if": "nluplink0", "host_ip": "10.213.5.1",
  "lab_ip": "10.213.5.2", "subnet": "10.213.5.0/30", "nat": true }
```

### Topología lógica — `LogicalConfig`

```json
{
  "nodes": [ /* LogicalNode[] */ ],
  "cables": [ /* LogicalCable[] */ ],
  "hood_positions": { "iface-o-id": { "x": 0, "y": 0 } },
  "uplink": { /* UplinkInfo | null */ }
}
```

### Estado del laboratorio — `LabState`

```json
{
  "lab_id": "abc123",
  "interfaces": [ /* Iface[] */ ],
  "bridges": [ /* BridgeInfo[] */ ],
  "vms": [ /* VmInfo[] */ ],
  "logical": { /* LogicalConfig */ },
  "events": [ /* AuditEvent[] */ ],
  "generated_at": 1700000000
}
```

- `Iface`: `{ name, kind, state, mac, mtu, addresses, master?, rx_bytes,
  tx_bytes, internal }`.
- `BridgeInfo`: `{ name, state, ports, internal }`.
- `NicInfo`: `{ index, bridge, tap, mac }`.
- `VmInfo`: `name`, `state`, `bridge`, `tap`, `mac`, `memory_mb`, `cpus`,
  `disk_gb`, `disk`, `iso`, `serial_log`, `pid`, `error`, `nics`,
  `cloud_init`, `cloud_init_profile`, `disk_image`, `offline`, `vnc`, `role`,
  `subtype`.
- `AuditEvent`: `{ ts, action, ok, detail }`.
- `LabSummary`: `{ id, name, alive, created_at }`.

## Persistencia de laboratorios (`lab.json`)

- Ruta: `<home>/labs/<id>/lab.json`.
- Permisos: `0600`; escritura atómica (`lab.json.tmp` + rename).
- Versión actual: **2** (`LAB_RECORD_VERSION`). Incluye `logical`.
- Se guarda tras cada cambio de topología (bridges, veth, VLAN, VMs, NICs,
  ISO, cloud-init, nodos lógicos, puertos, cables, configuración de routers y
  posiciones de ambas vistas).
- Incluye la configuración de cloud-init (y la contraseña, si la hay); por eso
  el archivo es 0600 y no se exporta fuera del estado local.
- Versiones antiguas:
  - v1 (sin campo `logical`): se migra al arrancar sintetizando nodos y cables
    a partir de las VMs y bridges existentes.
  - Versión > 2: se rechaza al restaurar.
- Al restaurar se validan id, nombre y coherencia con la carpeta; si falla la
  restauración no se borra el `lab.json` para reintentar.

Estructura aproximada:

```json
{
  "version": 2,
  "id": "abc123",
  "name": "Práctica VLAN",
  "created_at": 1700000000,
  "config": {
    "bridges": ["lab0"],
    "veths": [],
    "vlans": [],
    "vms": [ /* VmSpec con discos existentes */ ],
    "logical": { "nodes": [], "cables": [], "hood_positions": {}, "uplink": null }
  }
}
```

## Instantáneas de topología

- Ruta: `<home>/topology-snapshots/<lab_id>/<name>.json`.
- Guardan `LabConfig` completo (topología L2 + lógica).
- Restaurar crea un **laboratorio nuevo** recreando bridges, veth, VLAN, VMs
  (con discos nuevos, ISO y cloud-init reaplicados cuando procede).
- Resumen: `TopologySnapshotSummary` (nombre y metadatos para la UI).
- Nombres validados como componente seguro.

## Recursos del supervisor en disco

Dentro de `<home>/labs/<id>/`:

- `control.sock`: socket de control JSON por línea.
- `shell.sock`: socket del PTY del shell del lab.
- `supervisor.pid`: PID del supervisor (usado por el uplink helper).
- `supervisor.log`: log del supervisor.
- `routers/<name>/shell.sock`: shell del router netns.
- `vms/<vm>/`:
  - `disk.qcow2`
  - `serial.log` (log de consola serial)
  - `term.sock` (consola serial interactiva)
  - `qemu-serial.sock` (endpoint interno QEMU ↔ hub serial)
  - `qmp.sock` (QMP: snapshots, `system_powerdown`)
  - `vnc.sock` (VNC sobre Unix)
  - `cloud-init/{user-data,meta-data,seed.iso}`

## Ajustes (`settings.json`)

```json
{
  "iso_dir": "/ruta/a/isos",
  "recent_isos": ["/ruta/a/debian.iso"]
}
```

- Escritura atómica.
- Máximo 8 ISOs recientes (`MAX_RECENT`), deduplicadas y normalizadas con
  `canonicalize` cuando es posible.
- `iso_dir` se valida como ruta absoluta, existente, directorio legible y se
  guarda canonicalizada.
- El listado de ISOs incluye `*.iso`, `*.qcow2` (como `images`) y las recientes
  marcando `exists` según el disco actual.

## Auditoría

- En memoria en el supervisor: máximo 120 eventos (`MAX_EVENTS`), expuestos en
  `LabState.events`.
- Cada acción RPC se registra con `ts`, `action`, `ok`, `detail`.
- Los lanzamientos de plugins se registran como `plugin:<id>/<acción>`; el
  uplink como `uplink` (con detalle o error).
- No se persiste entre reinicios (los eventos viejos se pierden al restaurar).

## Constantes relevantes del supervisor

| Constante | Valor | Uso |
|---|---|---|
| `MAX_EVENTS` | 120 | Eventos de auditoría en memoria |
| `SERIAL_RING` | 64 KiB | Buffer circular de consola serial |
| `MAX_NICS` | 8 | NICs máximas por VM |
| `VM_ACPI_SHUTDOWN_WAIT` | 12 s | Espera de apagado ordenado ACPI |
| `VM_TERM_WAIT` | 4 s | Espera tras SIGTERM antes de SIGKILL |

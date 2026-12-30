# Modelo de datos y persistencia

Tipos definidos en `src/protocol.rs` y persistidos por `src/manager.rs` y `src/supervisor/`.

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
| `set_vm_shared_folders` | `name`, `folders: SharedFolder[]` | Reemplazar carpetas compartidas virtio-9p (se aplican al reiniciar) |
| `snapshot_vm` / `restore_vm` / `del_snapshot` / `list_snapshots` | `name`, `snapshot` | Instantáneas de VM |
| `create_node` | `spec: NodeCreateRequest` | Crear nodo lógico y primitiva |
| `delete_node` | `id` | Borrar nodo, cables y primitiva |
| `set_node_appearance` | `node`, `color`, `icon` | Cambiar color e icono del nodo lógico |
| `rename_node` | `node`, `name` | Cambiar el nombre visible del nodo lógico |
| `connect_cable` | `a`, `b: CableEndpoint` | Crear cable y primitivas |
| `disconnect_cable` | `id` | Eliminar cable y primitivas |
| `set_positions` | `view`, `positions` | Guardar layout de vista |
| `configure_router` | `name`, `config`, `ports` | Configurar router netns |
| `set_master` | `iface`, `master?` | Esclavizar/liberar interfaz |
| `add_node_port` / `del_node_port` | `node`, `port?` | Añadir/quitar puerto lógico |
| `set_uplink_info` | `info: UplinkInfo` | Registrar uplink del nodo Internet y colocar su extremo |
| `clear_uplink` | — | Desactivar uplink: detener DHCP cliente, devolver extremo y limpiar direcciones/rutas |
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
`disk_image?`, `offline` (false), `role`, `subtype`, `shared_folders?` (por
defecto `[]`).

`NicSpec`: `{ bridge, mac? }`.

`SharedFolder`: `{ name, path, read_only }` (por defecto `read_only: true`).
`name` es único por VM y define la etiqueta 9p `netlab_<name>`; `path` es una
ruta absoluta existente que se guarda canonicalizada. Se persiste en `lab.json`
y en las exportaciones; al restaurar, las carpetas inexistentes se omiten con
aviso.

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
  "color": "#22c55e",
  "icon": "firewall",
  "ref_name": "pc1",
  "x": 100.0,
  "y": 120.0,
  "ports": [ /* LogicalPort[] */ ],
  "router": { /* RouterConfig */ },
  "status": "up",
  "error": null
}
```

`color` e `icon` son opcionales (cadena vacía = apariencia predeterminada del
tipo de nodo); se persisten en `lab.json` y en las exportaciones.

`LogicalPort`: `{ id, name, nic?, ifname?, ipv4?, mac?, addresses: [], dhcp }`; `dhcp: true` indica que la dirección la gestiona el cliente DHCP del router. `connector` (opcional) se documenta abajo.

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
{
  "host_if": "nluplink0",
  "host_ip": "10.213.5.1",
  "lab_ip": "10.213.5.2",
  "subnet": "10.213.5.0/24",
  "nat": true,
  "mode": "nat",
  "prefix": 24,
  "dhcp_server": true,
  "dhcp_client": true
}
```

`mode` es `nat` o `bridge`. En `bridge`, `host_if` es la interfaz física del
host y `host_ip`/`lab_ip`/`subnet` pueden venir vacíos porque la IP procede del
DHCP externo. Los campos nuevos tienen valores por defecto compatibles con
JSON antiguos (`mode: nat`, `prefix: 24`, DHCP desactivado).

### Topología lógica — `LogicalConfig`

```json
{
  "nodes": [ /* LogicalNode[] */ ],
  "cables": [ /* LogicalCable[] */ ],
  "hood_positions": { "iface-o-id": { "x": 0, "y": 0 } },
  "uplink": { /* UplinkInfo | null */ },
  "realistic": {
    "scale_m_per_cell": 1.0,
    "room_width_m": 20.0,
    "room_height_m": 12.0,
    "walls": [ /* PlanWall[] */ ],
    "interference": [ /* InterferenceZone[] */ ],
    "equipment": { "node-id": { "x": 1.0, "y": 1.0 } },
    "cables": { "cable-id": { "medium": "utp_cat6", "waypoints": [], "slack_m": 0.0 } },
    "equipment_costs": { "node-id": 450.0 }
  }
}
```

- `LogicalPort.connector` (opcional, por defecto ausente/null): conector físico
  declarado (`rj45`, `sfp`, `sfp_plus`, `serial`). `null` significa «sin declarar»
  y no genera alertas de compatibilidad.
- `LogicalConfig.realistic` (`RealisticPlan`) y todos sus campos usan
  `serde(default)` con valores por defecto (escala 1 m/celda, sala 20×12 m,
  sin paredes/rutas/costos), de modo que `lab.json` v2 anteriores, exportaciones
  e instantáneas se leen sin migración. El plano se guarda con
  `POST /api/labs/{id}/realistic/plan` (y `SetRealisticPlan` en el supervisor);
  los conectores con `POST .../ports/{port}/connector` (`SetPortConnector`).
- `PlanWallKind`: `wall`, `partition`, `door`, `cable_tray`, `power_line`; solo
  pared y tabique bloquean cables (`capacity` en bandejas controla cuántos cables
  caben, `0` = sin límite; `power_line` alerta proximidad ≤ 0,2 m o cruce a cables
  con EMI no alta). Cada `PlanWall` lleva `thickness_m` (0,15 m por defecto) y
  `height_m` (2,7 m) retrocompatibles. `RealisticPlan.equipment_sizes` guarda
  `EquipmentSize { width_m, depth_m, height_m }` por nodo; si falta se usa el
  perfil de `equipment_profile(subtype)` con conector por defecto para puertos
  nuevos. `CableMedium`: `utp_cat5e`, `utp_cat6`, `utp_cat6a`,
  `fiber_multimode`, `fiber_singlemode`, `dac_twinax`, `serial_console`, más
  `CableInstall.custom` (`CustomCableSpec`) opcional para sustituir al catálogo.
  `ConnectorKind`: `rj45` (10G), `sfp` (1G), `sfp_plus` (10G), `serial` (1 Mbps);
  `EmiResistance`: `low`, `medium`, `high`.
- `RealisticPlan.cable_waste_percent` y `margin_percent` (0–100 %) añaden
  desperdicio de cable y margen comercial al BOM; el resto de campos económicos
  (`labor_hours`, `labor_rate_eur`, `discount_percent`, `tax_percent`) conserva
  valores por defecto.
- La evaluación física del enlace (`evaluate_link`/`evaluate_links`) produce
  `LinkState` (`ok`, `degraded`, `down`) con longitud, retardo base más
  `0,005 ms/m`, jitter/pérdida extra por EMI o línea eléctrica, pérdida por
  curvatura y bloqueo (`down`, pérdida 100 %) ante errores de validación. El
  supervisor traduce esa evaluación a argumentos `tc netem` y expone la
  observabilidad en `LabState.simulations`.

### Estado del laboratorio — `LabState`

```json
{
  "lab_id": "abc123",
  "lab_type": "high_level | low_level | realistic",
  "interfaces": [ /* Iface[] */ ],
  "bridges": [ /* BridgeInfo[] */ ],
  "vms": [ /* VmInfo[] */ ],
  "logical": { /* LogicalConfig */ },
  "simulations": [ /* LinkSimulation[] */ ],
  "events": [ /* AuditEvent[] */ ],
  "generated_at": 1700000000
}
```

- `simulations`: por cada extremo de cable realista, `LinkSimulation` con
  `cable_id`, `iface`, `state` (`ok`/`degraded`/`down`), parámetros aplicados
  (`delay_ms`, `jitter_ms`, `loss_percent`, `bandwidth_kbit`), la línea `netem`
  realmente observada en `tc qdisc show` (`qdisc`, `observed`) y el último error
  de `tc` (`error`). Es opcional (`serde(default)`) para estados anteriores.

- `Iface`: `{ name, kind, state, mac, mtu, addresses, master?, rx_bytes,
  tx_bytes, internal }`.
- `BridgeInfo`: `{ name, state, ports, internal }`.
- `NicInfo`: `{ index, bridge, tap, mac }`.
- `VmInfo`: `name`, `state`, `bridge`, `tap`, `mac`, `memory_mb`, `cpus`,
  `disk_gb`, `disk`, `iso`, `serial_log`, `pid`, `error`, `nics`,
  `shared_folders`,
  `cloud_init`, `cloud_init_profile`, `disk_image`, `offline`, `vnc`, `role`,
  `subtype`.
- `AuditEvent`: `{ ts, action, ok, detail }`.
- `LabSummary`: `{ id, name, lab_type, alive, created_at }`.
- `LabType`: `high_level` (por defecto), `low_level` o `realistic`. Los JSON
  antiguos sin `lab_type` se interpretan como `high_level`.

## Persistencia de laboratorios (`lab.json`)

- Ruta: `<home>/labs/<id>/lab.json`.
- Permisos: `0600`; escritura atómica (`lab.json.tmp` + rename).
- Versión actual: **2** (`LAB_RECORD_VERSION`). Incluye `logical`.
- Se guarda tras cada cambio de topología (bridges, veth, VLAN, VMs, NICs,
  ISO, cloud-init, nodos lógicos, puertos, cables, conectores declarados,
  configuración de routers, posiciones de ambas vistas y plano realista).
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
  "lab_type": "high_level",
  "created_at": 1700000000,
  "config": {
    "bridges": ["lab0"],
    "veths": [],
    "vlans": [],
    "vms": [ /* VmSpec con discos existentes */ ],
    "logical": { "nodes": [], "cables": [], "hood_positions": {}, "uplink": null,
                 "realistic": { "scale_m_per_cell": 1.0, "room_width_m": 20.0,
                                "room_height_m": 12.0, "walls": [], "interference": [],
                                "equipment": {}, "cables": {}, "equipment_costs": {},
                                "cable_waste_percent": 0.0, "margin_percent": 0.0,
                                "equipment_sizes": {} } }
  }
}
```

## Instantáneas de topología

- Ruta: `<home>/topology-snapshots/<lab_id>/<name>.json`.
- Guardan `LabConfig` completo (topología L2 + lógica) y el `lab_type` del
  laboratorio de origen (opcional; los archivos antiguos usan `high_level`).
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

## Biblioteca de recursos (`<home>/recursos`)

Biblioteca local única y confinada a `<home>/recursos` (constante
`LIBRARY_DIR`). Al abrirla se crean si faltan las carpetas de categoría
protegidas `isos/`, `discos/`, `topologias/`, `planos/` y `presupuestos/`.

### Tipos

- `ResourceKind`: `dir`, `iso`, `qcow2`, `img`, `topology`, `plan`, `budget` u `other`
  (según extensión `.iso`, `.qcow2`, `.img`, `.json`, `.csv`, `.md`, `.svg` y categoría).
- `ResourceEntry`: `{ name, path, kind, size, modified }`; `path` es relativo a
  la raíz de la biblioteca con separador `/` y `modified` son segundos UNIX.
- `ResourceListing`: `{ root, current, absolute, parent?, entries[] }`.
- `ResourceNode`: `{ name, path, children[] }` para el árbol lateral.

### Sandbox y validación

- Todas las rutas de entrada son relativas a la raíz y se normalizan
  componente a componente: sin `..`, sin rutas absolutas, sin componentes
  vacíos ni nombres ocultos/controles; máximo 512 caracteres y 16 niveles.
- Los nombres de archivo/carpeta admiten hasta 120 caracteres; las subidas se
  limitan a extensiones `.iso`, `.img`, `.qcow2` y `.json` (contenido JSON
  válido, máximo 16 MiB; resto hasta el límite de subida de ISOs/disco).
- Se rechazan enlaces simbólicos y se comprueba que la ruta resuelta quede
  dentro de la raíz canónica.
- Las carpetas de primer nivel (`isos`, `discos`, `topologias`, `planos`, `presupuestos`) no se pueden
  renombrar, mover ni eliminar.
- Las operaciones de escritura fallan si el destino ya existe salvo petición
  explícita de sobrescritura (escritura temporal + rename atómico).
- El árbol lateral limita profundidad (6) y número de nodos (1000).

### Operaciones y dominio

- Listar, crear carpeta, renombrar, mover y copiar entradas (sin atravesar la
  raíz ni categorías protegidas).
- Subir archivos en streaming y descargarlos a una ruta local decidida por el
  cliente; si la carpeta indicada al subir no pertenece a la categoría del
  archivo (`.iso`/`.img` → `isos`, `.qcow2` → `discos`, `.json` →
  `topologias`, incluidas sus subcarpetas), se ubica automáticamente en la raíz
  de esa categoría. Exportar la topología de un laboratorio como JSON dentro de
  la biblioteca e importar un JSON de la biblioteca como laboratorio nuevo.
- Instalar una imagen qcow2 de la biblioteca como disco de una VM detenida
  (validación y reemplazo atómico como en la restauración de discos).
- El directorio de ISOs por defecto (`iso_dir`) apunta a
  `<home>/recursos/isos`; la subida de ISOs y el listado `/api/isos` también
  incluyen los discos qcow2 de `discos/`. Ajustes guarda además las ISOs
  recientes.

## Ajustes (`settings.json`)

```json
{
  "iso_dir": "/ruta/a/isos",
  "recent_isos": ["/ruta/a/debian.iso"],
  "theme": "dark",
  "accent": ""
}
```

- Escritura atómica.
- Máximo 8 ISOs recientes (`MAX_RECENT`), deduplicadas y normalizadas con
  `canonicalize` cuando es posible.
- `iso_dir` se valida como ruta absoluta, existente, directorio legible y se
  guarda canonicalizada. Si no hay `iso_dir` configurado se usa
  `<home>/recursos/isos`.
- El listado de ISOs incluye `*.iso`, `*.qcow2` (como `images`) y las recientes
  marcando `exists` según el disco actual.
- `theme` guarda el tema del frontend nativo (`dark` por defecto, `light`, `system`,
  `contrast`, `contrast-dark` o el `id` de un tema personalizado). `accent` está vacío
  para usar el acento propio del tema o contiene un `#RRGGBB` normalizado a mayúsculas.

## Temas personalizados del frontend nativo (`<home>/temas/*.json`)

- Los archivos JSON se cargan al arrancar y con «Recargar temas personalizados» en
  Ajustes; los inválidos o con `id` duplicado se omiten y se muestran como aviso.
- Formato: `{ "id": "bosque", "name": "Bosque", "dark": true, "colors": { ... } }`.
  `id` usa minúsculas, dígitos, `-` o `_` (máx. 48) y no puede coincidir con un tema
  integrado; `dark` (por defecto `true`) elige la paleta base clara u oscura y `base`
  permite heredar explícitamente de `dark`, `light`, `contrast` o `contrast-dark`.
- `colors` sobrescribe tokens por nombre de campo de la paleta (`header_fill`,
  `panel_fill`, `canvas_deep`, `accent`, `text`, `border`, `console_bg`, etc.) con
  valores `#RGB`, `#RRGGBB` o `#RRGGBBAA`; un token desconocido invalida el archivo.

## Preferencias de ventanas del frontend nativo (`native-windows.json`)

- Ruta: `<home>/native-windows.json`; lo gestiona solo el frontend nativo
  (`window_layout.rs`), no la API ni el backend.
- Contiene el modo de ventana (`floating` o `native`), las últimas geometrías
  conocidas por clave (`serial:<lab>/<vm>` o `vnc:<lab>/<vm>`) y la disposición
  personalizada guardada.
- Escritura atómica (`tmp` + rename). Si el archivo falta o está dañado se usan
  los valores por defecto sin impedir el arranque.
- Los cambios durante arrastre/redimensionado se guardan con espera limitada y
  se vuelcan al cerrar ventanas o la aplicación.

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

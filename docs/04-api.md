# API HTTP y WebSockets

Base: `http://127.0.0.1:8787` (o el `--port` configurado). El frontend nativo
y el MCP hablan con esta API.

## Autenticación, CSRF y cabeceras

- **Token**: `<home>/session.token` (0600, 64 hex). El frontend nativo y el MCP
  lo leen del archivo. Toda la API salvo `GET /api/health` exige
  `x-netlab-token: <token>` o `?token=<token>` (descargas y WebSocket).
- **Sesión**: caduca por inactividad (`NETLAB_IDLE_SECS`, 12 h por defecto).
  Al caducar, el backend rota el token y responde con error de sesión caducada;
  los clientes releen el token del archivo. Los `GET` pasivos no renuevan la sesión; los
  `POST`/`PUT`/`DELETE` y la interacción en terminales sí (`auth.touch()`).
- **CSRF**: se valida `Origin` / `Sec-Fetch-Site` (solo loopback y
  same-origin) en peticiones que modifican estado.
- **Host**: se valida la cabecera `Host` (anti DNS-rebinding) contra loopback.
- **Cabeceras de seguridad**: CSP estricta (`default-src 'self'`),
  `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`,
  `Referrer-Policy: no-referrer`, `Cache-Control: no-store`.
- **Errores**: validación → 400; recurso inexistente → 404; conflicto de estado
  (p. ej. VM en marcha o socket ausente) → 409. El cuerpo suele ser texto con
  el mensaje en español. Los errores del supervisor se propagan como 400 con
  el mensaje.

Ejemplo con `curl`:

```bash
TOKEN=$(cat ~/.netlab-workstation/session.token)
curl -s -H "x-netlab-token: $TOKEN" http://127.0.0.1:8787/api/labs | jq .
```

## Validación de identificadores

- `id` de laboratorio, `job_id`: alfanumérico ASCII, 1–64 caracteres.
- Nombre de VM (`safe_vm`): ≤ 24, alfanumérico más `-_.`, sin `/`, `..` ni
  punto inicial.
- Componente de ruta (`safe_component`, routers): ≤ 32, alfanumérico más
  `-_.`, sin `/`, `..`, `-` inicial ni `.`/`..`.
- Interfaces, bridges, VLAN y snapshots: validados en el supervisor (longitud y
  caracteres permitidos) antes de ejecutar `ip`/QEMU.

## Endpoints REST

### Sistema, ajustes e ISOs

| Método | Ruta | Cuerpo / query | Respuesta / notas |
|---|---|---|---|
| `GET` | `/api/health` | — | `{ok, version}`. Sin token. |
| `GET` | `/api/preflight` | — | `{checks: Check[], all_required_ok}` |
| `GET` | `/api/settings` | — | `{iso_dir, recent_count, theme, accent}` |
| `POST` | `/api/settings` | `{iso_dir?: string\|null, theme?: string, accent?: string}` | `{iso_dir, theme, accent}`; los campos ausentes no cambian, `iso_dir: null` lo limpia y los valores no válidos devuelven 400. `iso_dir` se valida como directorio absoluto, existente y legible; `theme` es un slug en minúsculas y `accent` es `#RRGGBB` o vacío (acento del tema). |
| `GET` | `/api/isos` | — | `{iso_dir, isos[], images[], recent[], error?}`; `isos`/`images` son `{name, path, size, exists}` |
| `POST` | `/api/isos/upload?name=<archivo>[&overwrite=true]` | binario | Sube `.iso`/`.img`/`.qcow2` (máx. 64 GiB). Valida nombre y firma `QFI\xfb` en qcow2. Escribe temporal y renombra. Sin directorio configurado crea y guarda `<home>/isos`. |

### Biblioteca de recursos

Biblioteca local sandboxed en `<home>/recursos` con carpetas base protegidas
`isos/`, `discos/`, `topologias/`, `planos/` y `presupuestos/`. Las rutas (`path`, `from`,
`to`, `dir`) son relativas a la raíz con separador `/` (`""` = raíz); se rechazan
`..`, rutas absolutas, componentes vacíos/ocultos, enlaces simbólicos y cualquier
resolución fuera de la raíz. Límites: ruta ≤ 512 caracteres y 16 niveles,
nombre ≤ 120, extensiones `.iso`/`.img`/`.qcow2`/`.json`/`.csv`/`.md`/`.svg`, JSON ≤ 16 MiB.
Las categorías de primer nivel no se pueden renombrar, mover ni eliminar.

| Método | Ruta | Cuerpo / query | Respuesta / notas |
|---|---|---|---|
| `GET` | `/api/resources?path=<rel>` | `path` opcional | `ResourceListing` = `{root, current, absolute, parent?, entries[]}`; `ResourceEntry` = `{name, path, kind, size, modified}`; `kind` ∈ `dir`, `iso`, `qcow2`, `img`, `topology`, `plan`, `budget`, `other` (un `.json` dentro de `presupuestos/` se clasifica como `budget` y dentro de `planos/`, así como `.svg`, como `plan`) |
| `GET` | `/api/resources/tree` | — | `{tree: ResourceNode[]}` (`{name, path, children[]}`); profundidad ≤ 6 y ≤ 1000 nodos |
| `POST` | `/api/resources/mkdir` | `{path}` (ruta completa de la carpeta nueva) | `ResourceEntry` creado |
| `POST` | `/api/resources/rename` | `{path, name}` | `ResourceEntry` renombrado en la misma carpeta |
| `POST` | `/api/resources/move` | `{from, to}` | `ResourceEntry`; `to` es la carpeta destino existente |
| `POST` | `/api/resources/copy` | `{from, to}` | `ResourceEntry`; copia recursiva a carpeta destino |
| `POST` | `/api/resources/delete` | `{path}` | `{ok: true}`; borrado recursivo de carpeta o archivo |
| `POST` | `/api/resources/upload?dir=<rel>&name=<archivo>[&overwrite=true]` | binario | `ResourceEntry`; escribe temporal + rename, valida extensión, JSON parseable y firma `QFI\xfb` en qcow2; sin `overwrite` falla si existe. Si `dir` no pertenece a la categoría del archivo (`.iso`/`.img` → `isos`, `.qcow2` → `discos`, `.json` → `topologias`, `.csv`/`.md` → `presupuestos`) lo guarda en la raíz de esa categoría; si `dir` es la categoría o una subcarpeta suya, conserva la ruta. El `path` devuelto refleja la ubicación final |
| `GET` | `/api/resources/download?path=<rel>&token=…` | — | Binario del archivo con `Content-Disposition`; solo archivos (no carpetas) |
| `POST` | `/api/resources/export-lab` | `{lab_id, path, overwrite?}` | `ResourceEntry` JSON; guarda la topología exportable del lab en `path` (escritura temporal + rename) |
| `POST` | `/api/resources/export-bom` | `{lab_id, path, format, overwrite?}` | `ResourceEntry`; calcula el presupuesto del lab realista y lo guarda en `path` con `format` ∈ `csv`, `json`, `md`/`markdown`. La extensión de `path` debe coincidir con el formato; `csv`/`md` usan `write_text` y `json` usa `write_json` (temporal + rename, sin sobrescribir salvo `overwrite=true`) |
| `POST` | `/api/resources/export-plan` | `{lab_id, path, format, overwrite?}` | `ResourceEntry`; exporta el plano 2D del lab realista a `planos/` en `format` ∈ `svg`, `json` (`{format: "netlab-plan", version, lab_id, lab_name, plan}`) |
| `POST` | `/api/resources/import-plan` | `{lab_id, path, force?}` | `RealisticPlan`; importa un plano `.json` desde la biblioteca de recursos sobre un lab realista existente (rechaza con 400 si hay alertas `Error` y `force=false`) |
| `POST` | `/api/resources/import-topology` | `{path, name?}` | `{lab: LabSummary, warnings: string[]}`; crea un laboratorio nuevo desde el JSON de la biblioteca (nombre del archivo si `name` falta) |
| `POST` | `/api/resources/install-disk` | `{lab, vm, path}` | `{ok: true, …}`; instala la imagen qcow2 de la biblioteca como disco de una VM detenida (reemplazo atómico) |

### Plugins

| Método | Ruta | Cuerpo / query | Respuesta |
|---|---|---|---|
| `GET` | `/api/plugins` | — | `{plugins: PluginInfo[], dirs: string[]}` |
| `POST` | `/api/plugins/{id}/run` | `{action, lab_id, target?: {kind, name}}` | `PluginJob` |
| `GET` | `/api/plugins/jobs?lab_id=<id>` | — | `{jobs: PluginJob[]}` |
| `GET` | `/api/plugins/jobs/{job_id}` | — | `PluginJob` |
| `POST` | `/api/plugins/jobs/{job_id}/cancel` | — | `PluginJob` cancelado |

`target.kind` ∈ `lab`, `interface`, `bridge`, `vm`; `name` debe existir en el
estado real del laboratorio (`lab` ignora el nombre). Lanzar un plugin registra
`plugin:<id>/<acción>` en la auditoría del lab. Ver [08-plugins.md](08-plugins.md).

### Laboratorios

| Método | Ruta | Cuerpo / query | Respuesta |
|---|---|---|---|
| `GET` | `/api/labs` | — | `LabSummary[]` = `{id, name, lab_type, alive, created_at}` |
| `POST` | `/api/labs` | `{name, lab_type?}` | `LabSummary`; `lab_type` es `high_level` (por defecto), `low_level` o `realistic` |
| `DELETE` | `/api/labs/{id}` | — | `{ok: true}`; cancela jobs del lab y limpia uplink |
| `GET` | `/api/labs/{id}/state` | — | `LabState` (lab_type, interfaces, bridges, VMs, logical, simulations con qdiscs `netem` observados, events, generated_at) |
| `GET` | `/api/labs/{id}/export` | — | Descarga JSON (`netlab-<id>.json`) con la topología exportable |
| `POST` | `/api/labs/import` | `{name?, lab_type?, config: LabConfig}` | `{lab: LabSummary, warnings: string[]}` |
| `GET` | `/api/labs/{id}/topology-snapshots` | — | `{snapshots: TopologySnapshotSummary[]}` |
| `POST` | `/api/labs/{id}/topology-snapshots` | `{name}` | `TopologySnapshotSummary` |
| `POST` | `/api/labs/{id}/topology-snapshots/{name}/restore` | — | `{lab, warnings}` (crea lab nuevo) |
| `POST` | `/api/labs/{id}/uplink` | `UplinkRequest` (`mode?`, `host_if?`, `prefix?`, `nat?`, `dhcp_server?`, `dhcp_client?`, `l2?`) | `{ok: true, detail}`; autoriza o reaplica el uplink y registra `uplink` en auditoría |
| `DELETE` | `/api/labs/{id}/uplink` | — | `{ok: true, detail}`; limpia la configuración del lab y los recursos del host; registra `uplink-disable` |

### Topología lógica, cables y routers

| Método | Ruta | Cuerpo | Respuesta / notas |
|---|---|---|---|
| `POST` | `/api/labs/{id}/nodes` | `NodeCreateRequest` | Nodo lógico creado y primitiva (VM, netns, bridge) |
| `DELETE` | `/api/labs/{id}/nodes/{node}` | — | Borra nodo, cables y primitiva |
| `POST` | `/api/labs/{id}/nodes/{node}/appearance` | `{color?, icon?}` | Guarda color (`#RRGGBB` o vacío) e icono (`desktop`, `laptop`, `server`, `router`, `switch`, `internet`, `wifi`, `firewall`, `database`, `printer`, `mobile`, `terminal` o vacío) del nodo; devuelve el nodo actualizado |
| `POST` | `/api/labs/{id}/nodes/{node}/rename` | `{name}` | Cambia el nombre visible del nodo lógico (1–24 caracteres, único en el lab); devuelve el nodo actualizado |
| `POST` | `/api/labs/{id}/nodes/{node}/ports` | — | Añade puerto/NIC lógica |
| `DELETE` | `/api/labs/{id}/nodes/{node}/ports/{port}` | — | Quita puerto libre (sin cables) |
| `POST` | `/api/labs/{id}/nodes/{node}/config` | `{config: RouterConfig, ports: RouterPortConfig[]}` | Configura router netns (IPv4 por puerto, forwarding, gateway, NAT) |
| `POST` | `/api/labs/{id}/cables` | `{a: {node, port}, b: {node, port}}` | Conecta puertos creando tap/veth/bridge auxiliar. En laboratorios realistas infiere el medio por defecto según conectores declarados, guarda la entrada en `realistic.cables`, evalúa el enlace (`Ok`/`Degraded`/`Down`) y aplica `tc netem` con las penalizaciones resultantes; si los conectores son incompatibles desconecta y devuelve 400 |
| `DELETE` | `/api/labs/{id}/cables/{cable}` | — | Elimina cable, sus primitivas y su `tc qdisc` si tenía simulación activa |
| `POST` | `/api/labs/{id}/layout` | `{view: "logical"\|"hood", positions: {id: {x, y}}}` | Guarda posiciones de la vista |
| `POST` | `/api/labs/{id}/realistic/plan` | `{plan: RealisticPlan, force?: bool}` | Valida (escala 0,05–20 m/celda; sala 1–500 m; paredes/puntos/radios dentro de la sala; grosor/altura de pared; huella/altura de equipos; holguras/costos/impuestos/desperdicio/margen en rango) y reemplaza el plano del laboratorio realista. Si `force` es `false` (por defecto) y hay alertas `Error`, rechaza con 400. Reaplica `tc netem` (incluidas penalizaciones y caída) a los cables instalados cuando cambia la firma de geometría/medio/conectores y devuelve el plan guardado |
| `POST` | `/api/labs/{id}/nodes/{node}/ports/{port}/connector` | `{connector?: "rj45"\|"sfp"\|"sfp_plus"\|"serial"\|null}` | Declara o limpia (`null`) el conector físico del puerto; revalida el enlace y reaplica `tc netem` si cambia la compatibilidad/estado, y devuelve `{node, port, connector}` |
| `POST` | `/api/labs/{id}/interfaces/{iface}/master` | `{master: string\|null}` | Esclaviza interfaz a bridge o la libera; sincroniza cables lógicos |

### Red L2 (bridges, veth, VLAN)

| Método | Ruta | Cuerpo | Notas |
|---|---|---|---|
| `POST` | `/api/labs/{id}/bridges` | `{name}` | Crea bridge (y nodo switch lógico) |
| `DELETE` | `/api/labs/{id}/bridges/{name}` | — | Solo si no tiene puertos |
| `POST` | `/api/labs/{id}/links` | `{name, peer}` | Crea veth con dos extremos |
| `DELETE` | `/api/labs/{id}/links/{name}` | — | Borra veth |
| `POST` | `/api/labs/{id}/vlans` | `{parent, id, name?}` | VLAN 802.1Q (id 1–4094) |

### VMs

| Método | Ruta | Cuerpo / query | Notas |
|---|---|---|---|
| `POST` | `/api/labs/{id}/vms` | `VmSpec` | Crea VM; si trae ISO la recuerda en ajustes |
| `DELETE` | `/api/labs/{id}/vms/{name}` | `?keep_disk=true` | Borra VM y, por defecto, su disco |
| `POST` | `/api/labs/{id}/vms/{name}/start` | — | Arranca QEMU |
| `POST` | `/api/labs/{id}/vms/{name}/stop` | `{force?: bool}` | Apagado ordenado ACPI o forzado |
| `POST` | `/api/labs/{id}/vms/{name}/attach` | `{bridge, nic?: usize}` | Mueve una NIC a otro bridge (VM detenida) |
| `POST` | `/api/labs/{id}/vms/{name}/iso` | `{iso: string\|null}` | Fija o expulsa ISO (VM detenida); recuerda ISO |
| `PUT` | `/api/labs/{id}/vms/{name}/config` | `{memory_mb?, cpus?, disk_gb?}` | Actualiza RAM (128–65536 MiB), vCPU (1–64) y/o disco (1–512 GiB) de una VM detenida; los campos omitidos se conservan, el disco solo puede ampliarse (`qemu-img resize`) y devuelve `{name, memory_mb, cpus, disk_gb}` |
| `GET` | `/api/labs/{id}/vms/{name}/shared-folders` | — | `{name, shared_folders: SharedFolder[]}` (carpetas virtio-9p) |
| `PUT` | `/api/labs/{id}/vms/{name}/shared-folders` | `{folders: SharedFolder[]}` | Reemplaza la lista; devuelve `{name, shared_folders, restart_required}`. Si la VM está encendida se aplica al reiniciarla. Valida nombres (≤16, únicos), rutas absolutas existentes (se canonicalizan) y `read_only` (por defecto `true`) |
| `GET` | `/api/labs/{id}/vms/{name}/serial` | `?tail=<n>` (1024–200000, def. 20000) | Texto plano con el log serial |
| `POST` | `/api/labs/{id}/vms/{name}/serial` | JSON `{"data":"texto\n"}` (1–8192 bytes) | Envía texto a la consola serial de la VM en ejecución; devuelve `{"ok":true,"bytes":n}` |
| `GET` | `/api/labs/{id}/vms/{name}/disk` | `?token=…` | Descarga `disk.qcow2`; requiere VM detenida |
| `PUT` | `/api/labs/{id}/vms/{name}/disk` | binario qcow2 | Restaura disco; requiere VM detenida, firma `QFI\xfb`, máx. 600 GiB |
| `GET` | `/api/labs/{id}/vms/{name}/snapshots` | — | Lista instantáneas (QMP en caliente, `qemu-img` en frío) |
| `POST` | `/api/labs/{id}/vms/{name}/snapshots` | `{name}` | Crea instantánea |
| `POST` | `/api/labs/{id}/vms/{name}/snapshots/{snap}/restore` | — | Restaura |
| `DELETE` | `/api/labs/{id}/vms/{name}/snapshots/{snap}` | — | Elimina |

### WebSockets

Todos exigen token por query (`?token=…`) y, salvo que se indique, el
laboratorio existente. Los binarios/texto se reenvían tal cual. En los shells PTY
(`/ws/.../shell`), un frame `Ping` con payload `netlab-resize:<cols>x<rows>` ajusta
el `winsize` de la PTY; el backend traduce esa orden al protocolo de tramas con el
socket Unix del supervisor (`shell.sock`).

| Ruta | Uso | Errores |
|---|---|---|
| `/ws/labs/{id}/shell` | Shell PTY dentro del netns del lab (`shell.sock`) | 404 si no existe el lab |
| `/ws/labs/{id}/routers/{name}/shell` | Shell PTY dentro del netns de un router ligero | 400 parámetros, 409 si no está en ejecución |
| `/ws/labs/{id}/vms/{name}/serial` | Consola serial interactiva de una VM (`term.sock`) | 400/404/409 |
| `/ws/labs/{id}/vms/{name}/vnc` | Proxy VNC/RFB para el cliente nativo (`vnc.sock`) | 400/404/409 |
| `/ws/host/shell?confirm=host&token=…` | Shell del host fuera del netns | Exige `confirm=host` |

El shell del host imprime un aviso de que se ejecuta fuera del netns y mata el
proceso (`SIGHUP` → `SIGKILL` tras 800 ms) al cerrar el WebSocket.

## Cuerpos principales

### `VmSpec`

```json
{
  "name": "pc1",
  "memory_mb": 512,
  "cpus": 1,
  "disk_gb": 8,
  "iso": "/ruta/debian.iso",
  "bridge": "lab0",
  "mac": "52:54:00:12:34:56",
  "nics": [{ "bridge": "lab0", "mac": null }],
  "cloud_init": {
    "user": "root",
    "password": "secreto",
    "ssh_key": "ssh-ed25519 AAAA...",
    "profile": null
  },
  "disk_image": "/ruta/alpine.qcow2",
  "offline": false,
  "role": "equipment",
  "subtype": "pc",
  "shared_folders": [
    { "name": "docs", "path": "/home/usuario/documentos", "read_only": true }
  ]
}
```

- `memory_mb` 512, `cpus` 1, `disk_gb` 8 por defecto.
- Hasta 8 NICs (`MAX_NICS`).
- `bridge`/`mac` son compatibilidad para la primera NIC; `nics` tiene prioridad.
- `cloud_init.profile`: `null`/`generic`/`cloud-init` (Debian/Ubuntu) o
  `alpine-tiny` (Alpine Tiny Cloud).
- `disk_image`: imagen qcow2 base que se copia con `qemu-img convert`.
- `offline: true`: QEMU arranca con `-nic none`.
- `shared_folders`: carpetas del host expuestas con `-virtfs local,...,mount_tag=netlab_<name>,security_model=none` (hasta 16, nombre seguro y único, ruta absoluta de un directorio existente, `read_only` por defecto `true`). En el invitado se montan con `mount -t 9p -o trans=virtio,version=9p2000.L[,ro] netlab_<name> /mnt/<name>`; no se añaden/quitan en caliente (reiniciar la VM).
- `role`: `equipment`, `router_vm`, `switch_vm`.
- `subtype`: `pc`, `server`, `cloud`, `alpine`, `vm`, etc.

### `NodeCreateRequest`

```json
{
  "name": "router1",
  "kind": "equipment | router | switch | internet",
  "backend": "vm | netns | bridge | uplink",
  "subtype": "pc | server | cloud | alpine | router-netns | router-vm | switch-bridge | switch-vm | internet",
  "color": "#22c55e",
  "icon": "firewall",
  "ports": 2,
  "x": 120.0,
  "y": 80.0,
  "vm": { "...VmSpec..." }
}
```

### `CableBody`

```json
{ "a": { "node": "node-id-a", "port": "port-id-a" },
  "b": { "node": "node-id-b", "port": "port-id-b" } }
```

### `RouterConfigBody`

```json
{
  "config": {
    "forwarding": true,
    "nat": true,
    "default_gateway": "10.0.0.1",
    "wan_port": "port-id"
  },
  "ports": [ { "id": "port-id", "ipv4": "10.0.0.2/24" } ]
}
```

### `LayoutBody`

```json
{ "view": "logical", "positions": { "node-id": { "x": 100, "y": 200 } } }
```

### `RealisticPlan` (cuerpo de `/realistic/plan`)

```json
{
  "plan": {
    "scale_m_per_cell": 1.0,
    "room_width_m": 20.0,
    "room_height_m": 12.0,
    "walls": [{ "id": "wall-1", "label": "Pared norte",
                "a": { "x": 0, "y": 2 }, "b": { "x": 12, "y": 2 },
                "kind": "wall | partition | door | cable_tray | power_line",
                "capacity": 0, "thickness_m": 0.15, "height_m": 2.7 }],
    "interference": [{ "id": "emi-1", "label": "Motor",
                       "center": { "x": 4, "y": 4 }, "radius_m": 1.5 }],
    "equipment": { "node-id": { "x": 1, "y": 1 } },
    "equipment_sizes": { "node-id": { "width_m": 0.6, "depth_m": 0.5, "height_m": 0.45 } },
    "cables": { "cable-id": { "medium": "utp_cat6",
                              "waypoints": [{ "x": 2, "y": 3 }],
                              "slack_m": 1.5,
                              "custom": null } },
    "equipment_costs": { "node-id": 120.0 },
    "labor_hours": 0.0,
    "labor_rate_eur": 0.0,
    "discount_percent": 0.0,
    "tax_percent": 0.0,
    "cable_waste_percent": 0.0,
    "margin_percent": 0.0
  },
  "force": false
}
```

`medium` ∈ `utp_cat5e`, `utp_cat6`, `utp_cat6a`, `fiber_multimode`,
`fiber_singlemode`, `dac_twinax`, `serial_console`. Las paredes y tabiques
bloquean cables; puertas, bandejas (`capacity = 0` sin límite) y líneas
eléctricas (`power_line`) permiten paso, aunque estas últimas alertan proximidad
o cruce con cables no inmunes a EMI. `thickness_m` (0,15 m) y `height_m` (2,7 m)
son retrocompatibles; `equipment_sizes` guarda la huella/altura propia de cada
equipo y el resto usa el perfil de su subtipo. Todos los campos del plan tienen
valores por defecto para compatibilidad.

### `UplinkRequest`

```json
{
  "mode": "nat",
  "host_if": "nluplink0",
  "prefix": 24,
  "nat": true,
  "dhcp_server": true,
  "dhcp_client": true
}
```

- `mode`: `nat` (veth host↔lab con subred `10.213.<octeto>.0/<prefix>` y NAT
  opcional) o `bridge` (macvlan L2 sobre `host_if`, sin NAT ni servidor DHCP de
  NetLab; el router actúa como cliente DHCP de la red física).
- `host_if`: opcional en `nat` (por defecto `nluplink0`); obligatoria en
  `bridge` y debe ser una interfaz física existente del host.
- `prefix`: `/24`–`/30` en modo `nat` (por defecto `24`).
- `dhcp_server`: solo `nat`, requiere `/29` o mayor y `dnsmasq`; levanta el
  servidor DHCP en el extremo host del veth.
- `dhcp_client`: el router netns obtiene IP por DHCP (en `nat` exige
  `dhcp_server`; en `bridge` siempre se usa DHCP externo).
- `l2`/`nat` históricos se siguen aceptando; la UI y el MCP envían `mode`,
  `prefix` y los indicadores DHCP. `POST` limpia el uplink anterior antes de
  reaplicar; `DELETE` lo desactiva sin borrar el cable del nodo Internet.

## Errores y respuestas del supervisor

Los endpoints que delegan en el supervisor devuelven el `data` de
`RpcResponse` como JSON (el formato concreto depende de la operación). Las
operaciones síncronas con timeout en el backend pueden devolver error si el
supervisor no responde en 20 s (40 s en snapshots, 10 s en layout).

El estado completo (`LabState`) incluye:

```json
{
  "lab_id": "abc123",
  "interfaces": [
    { "name": "lab0", "kind": "bridge", "state": "up", "mac": "...",
      "mtu": 1500, "addresses": [], "master": null,
      "rx_bytes": 0, "tx_bytes": 0, "internal": false }
  ],
  "bridges": [ { "name": "lab0", "state": "up", "ports": [], "internal": false } ],
  "vms": [ { "name": "pc1", "state": "stopped", "bridge": "lab0",
             "tap": "tap-pc1-0", "mac": "...", "memory_mb": 512,
             "cpus": 1, "disk_gb": 8, "disk": "/.../disk.qcow2",
             "iso": null, "serial_log": "/.../serial.log", "pid": null,
             "error": null, "nics": [], "cloud_init": false,
             "cloud_init_profile": null, "disk_image": null,
             "offline": false, "vnc": false, "role": "", "subtype": "" } ],
  "logical": { "nodes": [], "cables": [], "hood_positions": {}, "uplink": null },
  "simulations": [ { "cable_id": "cable-1", "iface": "tap-pc1-0", "state": "degraded",
                     "delay_ms": 4.2, "jitter_ms": 2.0, "loss_percent": 1.5,
                     "bandwidth_kbit": 1000000,
                     "qdisc": "qdisc netem ... loss 1.5% delay 4.2ms ...",
                     "observed": true, "error": null } ],
  "events": [ { "ts": 0, "action": "add-bridge", "ok": true, "detail": "..." } ],
  "generated_at": 0
}
```

Ver todos los campos en [05-modelo-datos.md](05-modelo-datos.md).

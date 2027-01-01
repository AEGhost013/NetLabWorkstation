# Arquitectura

## Visión general

NetLab Workstation es una aplicación local que crea **laboratorios de red
aislados**. Cada laboratorio es un proceso supervisor propio que vive dentro de
un *user namespace* + *mount namespace* + *network namespace* (`unshare -Urnm`).
Dentro de su netns el laboratorio crea bridges, veth, VLAN 802.1Q y taps, y
lanza VMs **QEMU/KVM** directamente (sin libvirt, Docker ni Podman).

El host (`wlan0`, bridges, taps, rutas del sistema) queda fuera de alcance. La
única vía de salida es el **uplink autorizado**, ejecutado por un helper root
acotado por una regla `sudoers` y bajo petición explícita del usuario.

```
Frontend nativo de escritorio (gui, egui/eframe)
   │  HTTP/JSON + WebSocket (terminales, serial, VNC) con token de sesión
   ▼
Backend Axum (usuario sin privilegios de red en el host)
   ├─ Auth: token de sesión, CSRF, caducidad por inactividad, cabeceras
   ├─ LabManager: laboratorios, ajustes/ISOs, topología, export/import, uplink
   ├─ PluginManager: plugins de integración y jobs en memoria
   ├─ Preflight: namespaces, KVM, QEMU, módulos, xorriso
   └─ Supervisor del laboratorio (unshare -Urnm)
         ├─ sysfs remontado → solo ve sus interfaces
         ├─ bridge lab0 + bridges/veth/VLAN/taps (uno por NIC)
         ├─ QEMU/KVM con -netdev tap × NIC, qcow2, ISO, seed cloud-init
         ├─ consola serial multiplexada (socket) + log
         ├─ QMP (snapshots, apagado) y VNC sobre sockets Unix
         ├─ routers netns anidados (unshare -n -- sleep infinity)
         └─ shell PTY del netns
```

## Componentes

### Backend (`src/`)

| Módulo | Responsabilidad |
|---|---|
| `main.rs` | CLI (`serve`, `gui`, `preflight`, `mcp`, `supervisor`, `uplink-helper`, `dhcp-client`), resolución de `--home` y tracing |
| `server.rs` | Axum: rutas REST, WebSockets, middleware de auth/CSRF/headers, descarga/subida de discos y validación de entrada |
| `auth.rs` | Token de sesión de 256 bits en `<home>/session.token` (0600), caducidad por inactividad y rotación |
| `manager.rs` | Ciclo de vida de laboratorios, persistencia `lab.json`, instantáneas de topología, export/import, ajustes/ISOs y uplink |
| `supervisor/` | Proceso interno por laboratorio, dividido por dominio: `mod.rs` (arranque, RPC, estado y auditoría), `l2.rs` (bridges, veth, VLAN, master), `vms.rs` (ciclo de vida e ISOs de VM), `qemu.rs` (QEMU, QMP/HMP, snapshots, cloud-init y hub serial), `logical.rs` (nodos, puertos, cables y layout) y `logical_model.rs` (cálculos puros), `routers.rs` (routers netns, forwarding y NAT), `uplink.rs` (extremo del uplink, aplicación estática/DHCP y limpieza lógica), `netns.rs` (helpers `ip`/`nsenter`, interfaces y validaciones), `terminal.rs` (shell PTY) y `tests.rs` |
| `uplink.rs` | Helper root ejecutado vía `sudo -n`: veth host↔lab o macvlan L2, subred `/24`–`/30`, NAT opcional, servidor DHCP dnsmasq y limpieza |
| `dhcp.rs` | Cliente DHCPv4 mínimo para el router netns del uplink: descubre/renueva concesión y aplica IP/puerta de enlace dentro de su netns |
| `plugins.rs` | Descubrimiento de plugins, validación de manifiestos, ejecución como jobs, captura de salida, timeout y cancelación |
| `mcp/` | Servidor MCP por stdio (JSON-RPC 2.0) que traduce herramientas a la API HTTP local: `mod.rs` (protocolo y errores) y `tools/` (catálogo y despacho por dominio) |
| `client.rs` | Cliente HTTP local compartido con token y reintento 401, subida/descarga en streaming y operaciones de la biblioteca de recursos; `native/api.rs` lo reexporta |
| `resources.rs` | Biblioteca local `<home>/recursos` (`isos/`, `discos/`, `topologias/`, `presupuestos/`): validación y sandbox de rutas, listado, árbol, gestión de archivos/carpetas, escritura de topologías JSON y de presupuestos CSV/Markdown |
| `realistic.rs` | Datos puros del laboratorio realista: catálogo de cables y medios, perfiles de equipo, geometría del plano (ruta, longitud, cruces, interferencias), validación en vivo, evaluación física `Ok`/`Degraded`/`Down` con penalizaciones `netem`, ruta A*, BOM con desperdicio/margen y exportadores CSV/JSON/Markdown |
| `native/scene3d.rs` | Cámara orbital, proyección/picking y escena 3D pura (suelo, paredes con huecos, equipos, bandejas, EMI, potencia y cables) |
| `validate.rs` | Validadores compartidos de ids, componentes de ruta, nombres y archivos de subida |
| `preflight.rs` | Comprobaciones del entorno sin efectos laterales |
| `settings.rs` | Ajustes persistentes (`settings.json`): `iso_dir`, `recent_isos`, `theme` y `accent`, con validadores de tema y acento |
| `pty.rs` | PTY para shell del laboratorio y del host |
| `protocol.rs` | Tipos compartidos backend ↔ supervisor ↔ UI |
| `native/` | **Frontend único** (egui/eframe): `api.rs` reexporta `client`, `app/` (estado, tema, shell modular del Tema Flat, barra de título/menús, ribbon, bienvenida, explorador, inspector, cajón inferior, barra de estado, tareas, actualización, ayuda contextual (`help.rs`), manual integrado (`manual.rs`), terminología/capacidades por tipo de laboratorio y selectores nativos de archivos en `files.rs`), `views/`, `dialogs/`, `topology.rs` (lienzo lógico), `scene3d.rs` (visor 3D del plano realista), `terminal.rs`, `term_emu.rs`, `vnc.rs`, `window_layout.rs` (plantillas y persistencia de ventanas), `windows.rs` (consolas serial/VNC en ventanas flotantes integradas o nativas del SO), `boot.rs` (arranque en segundo plano y eventos de la pantalla de carga) y `mod.rs` (ventana nativa y coordinación del arranque) |

### Frontend nativo (`src/native/`)

Única interfaz del proyecto. Módulo Rust compilado dentro del mismo binario. No
accede directamente a `LabManager`: usa la API HTTP/WebSocket local para respetar
validaciones, auth, auditoría y contrato (`ApiClient` de `client.rs` lee
`<home>/session.token`, añade `x-netlab-token` y reintenta una vez tras un 401
releyendo el token). La UI se dibuja con egui/eframe (`glow`, X11/Wayland) en el
hilo principal; las peticiones y los terminales WebSocket corren en hilos
separados y devuelven resultados por canal. El subcomando `gui` puede embeber el
backend Axum con `server::run_until` o conectarse a un `serve` existente
(`--connect-only`). Incluye vista «Bajo el capó» con layout `hood` en servidor,
VNC nativo por RFB sobre el WebSocket de QEMU, subida en streaming de ISOs/discos
y emulador de terminal VT/ANSI mínimo. La shell sigue el modelo de
navegación por pestañas del Tema Flat: cabecera azul con acciones rápidas y
pestañas de ribbon (Archivo, Inicio, Topología, Simulación, Diagnóstico, Vista),
cuerpo contextual con grupos e iconos, y pestañas de documento para topología,
máquinas, red y recursos. En **Recursos**, la shell oculta los paneles laterales
del laboratorio, el ribbon muestra su pestaña contextual (navegación con migas,
biblioteca y filtrado/orden) y el centro presenta una cuadrícula responsive de
tarjetas con árbol de carpetas a la izquierda y detalles/acciones a la derecha
(`<home>/recursos`). En el resto del Workspace se componen explorador, inspector,
cajón inferior (shells de terminal, auditoría, «Bajo el capó» o presupuesto del laboratorio realista) y barra de estado; las
consolas seriales y pantallas VNC se abren en ventanas flotantes integradas o nativas del
SO (configurable) con plantillas y disposición persistente en `<home>/native-windows.json`;
Plugins
y Ajustes se abren como destinos temporales, sin cambiar el cliente ni el
contrato HTTP. Los colores, espaciados, estilos y el sistema de temas (integrados,
modo sistema, alto contraste, acento y temas personalizados en `<home>/temas/*.json`)
se centralizan en `app/theme.rs`; la apariencia se persiste en `settings.json` vía la API. La barra de
estado reserva un bloque fijo para tema, zoom unificado (presets y porcentaje exacto
25–400 %), versión y carpeta, truncando la ayuda contextual; el plano realista añade
un visor 3D orbital con picking sincronizado con el inspector.

### Extensiones y pruebas

- `plugins/wireshark/`: plugin de referencia (`plugin.json` + `run`).
- `tests/common/mod.rs`: helpers compartidos de las pruebas E2E (servidor real
  con `NETLAB_HOME` temporal, puerto libre, HTTP crudo y token de sesión).
- `tests/{auth,topology,vms,uplink,plugins,mcp,resources,realistic}.rs`: pruebas de
  integración por dominio; cada una es una crate independiente que declara
  `mod common;`.
- `install.sh`: instalador/desinstalador (binario o servicio systemd).

## Comunicación entre procesos

### Backend → supervisor

- Socket Unix `<home>/labs/<id>/control.sock`.
- Protocolo JSON por línea: el backend envía `Request` (etiquetado con `op` en
  `snake_case`) y el supervisor responde `RpcResponse` (`ok`, `data` o
  `error`).
- Una conexión por petición; el supervisor serializa el estado con un `Mutex`.
- Operaciones con timeout en el backend (`ACTION_TIMEOUT` = 20 s en la API;
  snapshots de VM 40 s; layout 10 s; auditoría 3–4 s).

### Backend → QEMU

Cada VM arranca con:
- discos qcow2 en `<lab_dir>/vms/<vm>/`;
- un tap por NIC conectado al bridge del laboratorio;
- `-qmp unix:<vm_dir>/qmp.sock` para snapshots y apagado ACPI;
- `-vnc unix:<vm_dir>/vnc.sock`;
- consola serial multiplexada en `<vm_dir>/qemu-serial.sock` y
  `<vm_dir>/term.sock`, con log en `serial.log`.

### Frontend → backend

- REST JSON con cabecera `x-netlab-token` (o `?token=` en descargas y
  WebSockets).
- WebSockets para terminal del lab, terminal de router netns, shell del host,
  consola serial de VM y proxy VNC.
- Polling del estado cada 2 s; las ejecuciones de plugins se sondean mientras
  la vista Plugins está activa.

## Flujos principales

### Crear un laboratorio

1. `POST /api/labs {name}` → `LabManager` genera un id alfanumérico.
2. Crea `<home>/labs/<id>/{vms,}`.
3. Lanza el binario con `supervisor --lab <id> --socket ... --dir ...`
   dentro de `unshare -Urnm`. Si el arranque falla o expira, se mata y espera al
   hijo, se limpia el socket y la carpeta vacía del laboratorio, y se muestra
   un error en español con la causa probable y el final del log.
4. El supervisor remonta `sysfs` en un mount namespace privado, levanta `lo`,
   crea el bridge `lab0` y abre `control.sock` y `shell.sock`.
5. El laboratorio se autoguarda en `lab.json`.

### Arrancar una VM

1. `POST /api/labs/{id}/vms/{name}/start` → `Request::StartVm`.
2. El supervisor prepara taps esclavizados a los bridges de cada NIC
   (o `-nic none` si `offline: true`).
3. Si hay cloud-init, genera/inyecta el seed ISO `cidata` (solo lectura) antes
   del arranque.
4. Lanza QEMU desde el hilo persistente `qemu_spawner` con
   `PR_SET_PDEATHSIG`, para que muera con el supervisor.
5. Expone `term.sock` (serial) y `vnc.sock` (VNC).

### Parar una VM

- Por defecto (`force: false`): pide apagado ordenado por ACPI
  (`system_powerdown` vía QMP), espera ~12 s, luego SIGTERM y ~4 s, y por
  último SIGKILL.
- Con `force: true`: mata QEMU sin esperar al invitado.

### Destruir un laboratorio

1. `DELETE /api/labs/{id}` cancela primero los jobs de plugins del lab.
2. El supervisor detiene VMs y recursos, y limpia el uplink si existe.
3. Se elimina el directorio del laboratorio (incluidos discos, logs y
   capturas de plugins).

### Reinicio del backend

- Al arrancar, `LabManager::restore_saved` recorre `<home>/labs/*/lab.json`.
- Recrea supervisores con el mismo id/nombre, topología L2, nodos lógicos,
  cables, routers netns y posiciones.
- Las VMs se restauran **detenidas** aunque estuvieran arrancadas; el uplink
  debe reautorizarse (el nodo Internet y su cable sí se restauran).
- Los `lab.json` de versión 1 (sin `logical`) se migran sintetizando nodos y
  cables desde las NICs y bridges existentes.

## Aislamiento y privilegios

- El backend corre con los permisos del usuario del servicio (o del usuario en
  desarrollo), sin privilegios de red en el host.
- El supervisor vive en un user namespace donde uid 0 es el usuario real; es
  root solo dentro de ese namespace, y está aislado en red por su netns.
- Los QEMU se lanzan desde un hilo persistente con `PR_SET_PDEATHSIG` para no
  sobrevivir al supervisor ni mantener vivo el netns.
- El único proceso root real es `uplink-helper`, invocado con `sudo -n` y
  autorizado por `/etc/sudoers.d/netlab-workstation` exclusivamente para ese
  subcomando. Valida ser root, que el PID sea un supervisor de ese lab, el id
  y el nombre de interfaz.
- Los plugins se ejecutan **fuera** del netns, con los permisos del servicio,
  sin shell y con grupo de procesos propio. Los directorios de plugins deben
  ser de confianza.

## Persistencia y arranque

El estado vive en `<home>` (por defecto `~/.netlab-workstation` en desarrollo,
`/home/netlab/.netlab-workstation` en el servicio):

```
<home>/
├── session.token            # token vigente (0600)
├── settings.json            # iso_dir, recent_isos, theme y accent
├── temas/                   # temas personalizados del frontend nativo (*.json)
├── recursos/                # biblioteca local de recursos (sandbox de rutas)
│   ├── isos/                # directorio de ISOs por defecto
│   ├── discos/              # imágenes qcow2/img
│   ├── topologias/          # topologías JSON exportadas
│   └── presupuestos/        # presupuestos BOM en CSV, JSON o Markdown
├── cache/wireshark-prefix/  # copia sin privilegios de wireshark/dumpcap
├── topology-snapshots/<lab>/<name>.json
└── labs/<id>/
    ├── lab.json             # topología persistida (v2, 0600)
    ├── control.sock         # control supervisor
    ├── shell.sock           # shell del netns
    ├── supervisor.pid
    ├── supervisor.log
    ├── plugin-output/wireshark/...
    ├── routers/<name>/shell.sock
    └── vms/<vm>/
        ├── disk.qcow2
        ├── serial.log
        ├── term.sock / qemu-serial.sock
        ├── qmp.sock
        ├── vnc.sock
        └── cloud-init/{user-data,meta-data,seed.iso}
```

## Mantenimiento de la estructura

La guía operativa para agentes está en `AGENTS.md`; en resumen:

- Un único crate/binario con el frontend nativo compilado dentro y sin pasos de build de frontend ni interfaz web.
- Cada dominio del backend vive en su módulo (`supervisor/`, `mcp/tools/`,
  `validate.rs`, `client.rs`, `logical_model.rs`); no dupliques validadores,
  cliente HTTP ni lógica pura.
- `server.rs`, `manager.rs` y `plugins.rs` siguen como módulos únicos
  cohesivos por decisión actual; si crecen, se extraen submódulos con
  responsabilidad clara sin cambiar contratos.
- Toda la interfaz se amplía en `src/native/` (una vista por archivo en
  `views/`, diálogos en `dialogs/`, estado/mensajes en `app/` y red en
  `client.rs`/`api.rs`).
- Los tests unitarios viven con su módulo y los E2E en `tests/<dominio>.rs`
  sobre `tests/common/mod.rs`.
- Al añadir o mover archivos, actualiza `AGENTS.md`, este documento y la
  documentación del subsistema afectado.

## Decisiones de diseño clave

| Tema | Decisión |
|---|---|
| Unidad de aislamiento | Un supervisor por lab en user+mount+net namespace |
| Comunicación backend↔supervisor | Socket Unix, JSON por línea |
| Red del lab | `ip` (netlink) dentro del netns y `sysfs` remontado |
| Hipervisor | QEMU directo con `-accel kvm:tcg`, un tap por NIC |
| Frontend | Un único binario con frontend nativo egui/eframe; sin Node ni interfaz web |
| Persistencia | Autoguardado `lab.json` v2 + restauración al arrancar |
| Laboratorio realista | Plano 2D/3D (escala, sala, paredes con grosor/altura, EMI, perfiles de equipo, rutas y costos con desperdicio/margen) persistido en `LogicalConfig.realistic` con valores por defecto retrocompatibles; enlace físico `Correcto`/`Degradado`/`Caído` simulado con `tc netem` observable |
| Privilegios | Root solo en instalación y helper de uplink |
| Auth | Loopback + token rotativo + CSRF + cabeceras de seguridad + idle-expiry |
| Extensiones | Plugins locales con manifiesto; MCP por stdio sobre la API |
| Contenedores | Podman rootless **no incluido** (no aprobado) |

Ver [05-modelo-datos.md](05-modelo-datos.md) para el detalle de los tipos y
[06-supervisor-red.md](06-supervisor-red.md) para los mecanismos internos.

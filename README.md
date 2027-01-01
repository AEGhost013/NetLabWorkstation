# NetLab Workstation

Laboratorio de redes local con **aislamiento real**: cada laboratorio corre en su propio
*user namespace* + *network namespace*, y la aplicación solo ve y administra las
interfaces que ella crea. El host (`wlan0`, bridges, VMs del sistema) queda fuera de
alcance salvo autorización explícita de uplink.

- Backend **Rust + Axum** y **frontend nativo** de escritorio en Rust con
  egui/eframe (`gui`), única interfaz y consumidor de la API local.
- VMs **QEMU/KVM** directas dentro del netns, sin libvirt ni Docker/Podman.
- **Tres tipos de laboratorio** seleccionables al crear uno: **alto nivel** (equipos,
  puertos y enlaces simples con router/switch/PC/servidor), **bajo nivel** (VMs QEMU,
  bridges, veth, taps, VLAN y netns sin capa de equipos comerciales) y **realista**
  (plano 2D a escala con paredes e interferencias, catálogo de cables, validación en
  vivo y presupuesto editable). El tipo es retrocompatible: los laboratorios antiguos
  se abren como alto nivel.
- **Nodos lógicos** (equipo, router, switch e Internet) con **cableado puerto a puerto**
  por arrastre o clic origen→destino, router híbrido (VM con ISO propia o router ligero
  en netns Linux sin VM) y switch híbrido (bridge Linux o VM switch).
- **Dos vistas sincronizadas**: **Lógica** (nodos, puertos y cables) y **Bajo el capó**
  (bridges, veth, taps, VLAN e `ip link set master`), ambas editables y guardadas en el
  servidor (`lab.json`, export/import e instantáneas de topología).
- Terminal nativo con emulador VT/ANSI, consola serial por VM y pantalla VNC/RFB; subida
  de ISOs y backup/restauración de discos qcow2.
- **Laboratorio realista**: catálogo comparativo de medios UTP/Fibra/DAC/Serial
  (velocidad, distancia máxima, EMI, conectores y costos), plano 2D/3D a escala con
  sala, paredes/tabiques con grosor y altura, puertas, bandejas, zonas EMI, perfiles de
  equipo, rutas automáticas con puntos de paso y holgura, evaluación física
  (`Correcto`/`Degradado`/`Caído`) con `tc netem` observable, alertas en vivo y
  presupuesto (BOM) con desperdicio, margen, costos editables y exportación
  CSV/JSON/Markdown.
- **Explorador de recursos** en la biblioteca única `<home>/recursos` (`isos/`,
  `discos/`, `topologias/`, `planos/`, `presupuestos/`): árbol de carpetas, navegación en migas, búsqueda y orden
  en el ribbon contextual, cuadrícula responsive de tarjetas con icono grande, panel
  de detalles, nueva carpeta, renombrar, mover/copiar, eliminar con confirmación,
  subir/descargar, arrastrar y soltar archivos, exportar/importar topologías JSON como
  laboratorios y acciones de dominio sobre ISOs y discos qcow2 de las VMs.
- Cloud-init (NoCloud), plantillas de VM, instantáneas de VM (QMP) y de topología.
- **Plugins de integración** locales con manifiesto (`plugin.json`), ejecuciones con
  salida y cancelación, y vista propia; incluye el plugin de prueba **Wireshark**.
- **Servidor MCP** por stdio para agentes de IA sobre la API local.
- Puerto fijo: **http://127.0.0.1:8787**

## Documentación

El README es la guía rápida. El detalle de cada subsistema está en [`docs/`](docs/README.md):

| Documento | Contenido |
|---|---|
| [`docs/01-arquitectura.md`](docs/01-arquitectura.md) | Componentes, flujos y mapa de módulos |
| [`docs/02-instalacion.md`](docs/02-instalacion.md) | Requisitos, instalador y servicio systemd |
| [`docs/03-cli.md`](docs/03-cli.md) | Subcomandos y variables de entorno |
| [`docs/04-api.md`](docs/04-api.md) | REST, WebSockets, auth y cuerpos |
| [`docs/05-modelo-datos.md`](docs/05-modelo-datos.md) | Protocolo supervisor y persistencia |
| [`docs/06-supervisor-red.md`](docs/06-supervisor-red.md) | Netns, L2, VMs, cloud-init, routers y uplink |
| [`docs/07-frontend.md`](docs/07-frontend.md) | Frontend nativo de escritorio (egui/eframe) |
| [`docs/08-plugins.md`](docs/08-plugins.md) | Manifiesto, jobs, API y plugin Wireshark |
| [`docs/09-mcp.md`](docs/09-mcp.md) | Servidor MCP y herramientas `netlab_*` |
| [`docs/10-seguridad.md`](docs/10-seguridad.md) | Modelo de seguridad y validación |
| [`docs/11-tests-desarrollo.md`](docs/11-tests-desarrollo.md) | Tests por dominio, calidad y convenciones |
| [`docs/12-roadmap.md`](docs/12-roadmap.md) | Fases, no objetivos y riesgos |
| [`docs/plan-reorganizacion.md`](docs/plan-reorganizacion.md) | Plan incremental de reorganización |

## Requisitos

- Linux con user namespaces habilitados (`unshare -Urnm true` funciona).
- `ip` (iproute2), `unshare`/`nsenter` (util-linux), `mount`, `socat`.
- `qemu-system-x86_64` y `qemu-img`.
- `xorriso` para generar seeds de cloud-init (opcional; solo si usas cloud-init).
- Módulos `bridge`, `tun`, `veth` y `8021q` (el instalador los precarga).
- `/dev/kvm` para aceleración (si falta, QEMU usa TCG).
- Opcional: `sudo` con la regla sudoers del instalador para el **uplink autorizado**;
  `iptables` para el NAT opcional y `dnsmasq` para el servidor DHCP del uplink.
- Opcional (plugin Wireshark): `tcpdump`, `nsenter`, `python3`, `ip` y `wireshark`.
- Gráficos para el frontend nativo (`DISPLAY` o `WAYLAND_DISPLAY`, X11/Wayland/EGL).
- Rust estable y Cargo (edition 2021), más un enlazador/C instalado
  (por ejemplo `build-essential` y `pkg-config` en Debian/Ubuntu).

Comprueba todo con:

```bash
cargo run --release -- preflight
```

## Compilación y ejecución

Desde la raíz del repositorio:

```bash
# 1. Comprobar el entorno (no modifica el sistema)
cargo run --release -- preflight

# 2. Compilar el binario de release (incluye el backend y la GUI nativa)
cargo build --release

# 3. Ejecutar el frontend nativo con backend embebido y estado aislado
NETLAB_HOME=/tmp/opencode/netlab-dev ./target/release/netlab-workstation gui --port 8787
```

También se puede compilar y ejecutar en un solo paso:

```bash
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --port 8787
```

> **Importante tras cambiar código:** `src/native/` (GUI) y el backend se
> compilan dentro del binario. Cierra cualquier instancia abierta, vuelve a
> ejecutar `cargo build --release` (o `cargo run --release`) y lanza el binario
> recién compilado. Si usas una instalación previa en `/usr/local/bin/netlab-workstation`,
> esa copia no se actualiza sola: vuelve a ejecutar `sudo ./install.sh` o lanza
> directamente `./target/release/netlab-workstation`.

## Uso rápido (desarrollo)

Sin subcomando se abre el frontend nativo (`gui`, puerto 8787 por defecto);
`serve` arranca solo el backend/API local:

```bash
# Frontend nativo (equivale a `gui --port 8787`)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release

# Backend/API local en http://127.0.0.1:8787 (sin interfaz gráfica)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- serve --port 8787

# Frontend nativo explícito: usa un backend en marcha o arranca uno embebido
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --port 8787

# Conéctalo a un `serve` ya en marcha (mismo NETLAB_HOME)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --connect-only --port 8787
```

El frontend nativo cubre selección y alta de labs, topología lógica interactiva, vista
«Bajo el capó», VMs y snapshots, red L2, plano 2D realista con catálogo de cables y
presupuesto, terminales WebSocket con emulador VT/ANSI (lab, host con confirmación,
routers y serial), pantalla VNC nativa, explorador de recursos para ISOs, discos,
topologías y presupuestos, backup/descarga de discos, auditoría, plugins y
ajustes/preflight. Al cerrar la ventana, el backend embebido se apaga de forma ordenada.

El estado se guarda en `~/.netlab-workstation` (cámbialo con `--home` o
`NETLAB_HOME`). Cada laboratorio se **autoguarda** en `<home>/labs/<id>/lab.json`
(0600) tras cada cambio de topología (bridges, veth, VLAN, VMs, configuración de recursos, NICs, ISO, cloud-init,
nodos lógicos, puertos, cables, configuración de routers, conectores declarados,
posiciones de ambas vistas y plano realista): al arrancar el backend se restauran con su mismo id y nombre, la topología L2 y las VMs
con sus discos existentes. Las VMs se restauran **detenidas** (aunque estuvieran
arrancadas) y el uplink autorizado debe reautorizarse; los discos, ajustes, ISOs
recordadas, instantáneas de topología y backups también quedan en disco, junto con la
biblioteca de recursos en `<home>/recursos` (`isos/`, `discos/`, `topologias/`,
`presupuestos/`). Los `lab.json`
de versión 1 (sin campo `logical`) se migran al arrancar sintetizando nodos y cables a
partir de las VMs y los bridges existentes.

## Recorrido por la interfaz

1. **Crear laboratorio**: levanta un supervisor en su propio netns y crea el bridge
   `lab0`. El laboratorio se autoguarda y reaparece tras reiniciar el backend.
2. **Nueva VM**: plantillas (PC mínimo, servidor, cloud-init y Alpine Cloud), nombre,
   memoria, vCPUs, disco, ISO e imágenes qcow2, y **varias NICs** (hasta 8) con bridge y
   MAC opcional. El campo ISO ofrece las ISOs del directorio configurado y las recientes.
   Después, con la VM detenida, **Configuración…** permite editar RAM, vCPUs y ampliar
   el tamaño del disco qcow2.
3. **Conectar VMs**: cada NIC se conecta a un bridge; desde el inspector puedes mover
   cualquier NIC a otro bridge (con la VM detenida) o añadir bridges.
4. **Arrancar y ver**: *Arrancar* lanza QEMU con KVM/TCG. El inspector ofrece *Consola
   serial*, *Pantalla VNC* (cliente RFB nativo) e *Instantáneas*. Cada terminal o
   pantalla se abre en su propia ventana.
5. **Terminal**: shell interactivo dentro del netns del laboratorio y, con confirmación
   explícita, shell del host; también shell de routers netns y consola serial por VM.
6. **Topología**: vista *Lógica* para nodos, puertos, cables, routers netns y uplink;
   vista *Bajo el capó* para las primitivas reales del netns. En ambas se arrastran
   nodos, se hace zoom/paneo y se guarda la disposición en el servidor
   (`POST /api/labs/{id}/layout`); ⟲ restablece la disposición de la vista activa.
   En un laboratorio **realista**, la vista Lógica se sustituye por el **plano 2D a
   escala** (ver más abajo).
7. **Red**: bridges, veth, VLAN 802.1Q y uplink autorizado L2/L3.
8. **Recursos**: explorador clásico de la biblioteca local (`Ctrl+R`). Oculta los
   paneles laterales del laboratorio para ocupar todo el ancho, con árbol de carpetas a
   la izquierda y detalles a la derecha; la navegación (subir, migas, actualizar),
   búsqueda, orden (Nombre/Tamaño/Modificado) y acciones (nueva carpeta, subir archivo,
   exportar lab) viven en la pestaña contextual **Recursos** del ribbon. El centro es
   una cuadrícula responsive de tarjetas con icono grande y nombre; un clic selecciona,
   doble clic abre carpetas y el panel derecho permite renombrar, mover, copiar,
   eliminar con confirmación, descargar, abrir en el gestor del sistema y ejecutar
   acciones de dominio sobre ISOs, discos qcow2 y topologías JSON. También admite
   arrastrar y soltar archivos para subirlos.
9. **Ajustes**: preflight del entorno, rutas del workspace y conexión local.

El cliente nativo añade **menús contextuales con clic derecho** en Topología (nodos,
cables y lienzo vacío), Bajo el capó, Máquinas, Red y Recursos, reutilizando las mismas
acciones y confirmaciones que los botones. Los atajos globales (`Ctrl+F` búsqueda,
`Ctrl+1..5` y `Ctrl+RePág/AvPág` documentos, `Ctrl++/-/0` zoom, `V`/`C`/`W`/`D`/`B`/`E`/`L`
herramientas del plano realista, `Supr` eliminar con confirmación, `F2` renombrar recurso
y `Esc` cancelar/deseleccionar) se documentan en Ayuda → Atajos de teclado y en
[`docs/07-frontend.md`](docs/07-frontend.md).

El cliente nativo incluye un **sistema de temas**: `dark` (Tema Flat oscuro por
defecto), `light` (Tema Flat claro), `system` (sigue al SO), `contrast`, `contrast-dark` y temas
personalizados en `<home>/temas/*.json`; el color de acento se puede cambiar o
restablecer al del tema. La apariencia se elige en **Ajustes → Apariencia**, en el
menú **Ver → Tema**, en el selector rápido de la barra de estado o con
`Ctrl+Mayús+T`, y se guarda en `<home>/settings.json` (`theme`, `accent`).

El detalle de vistas y estructura interna del frontend nativo está en
[`docs/07-frontend.md`](docs/07-frontend.md).

### Topología lógica, router netns y «Bajo el capó»

- **Vista Lógica**: nodos **Equipo** (VM PC/servidor/cloud-init), **Router** (VM con ISO
  propia o router ligero en netns Linux sin VM), **Switch** (bridge Linux o VM switch) e
  **Internet** (siempre presente; representa el uplink autorizado). El inspector muestra
  MAC/IP por puerto (observadas en el netns del lab y en los routers) y, en VMs,
  *Cambiar ISO* (deshabilitado en marcha). Desde la cabecera del inspector se renombra
  el nodo in-place (Intro/Esc) y se eligen **color** e **icono** al instante; también se
  puede abrir el editor desde el clic derecho o el alta de nodo. La apariencia se guarda
  en `lab.json` y se conserva en exportaciones e instantáneas.
- **Cableado**: arrastra de puerto a puerto (o a un switch/router para usar su primer
  puerto libre), o toca origen→destino. Cada cable se materializa con primitivas reales:
  tap esclavizado al bridge (`vm_bridge`), veth entre switches o routers y **bridge
  auxiliar** `nlaux…` para cables directos VM↔VM, VM↔router o VM↔Internet. Un puerto
  admite un cable; Internet solo uno. Para borrar un cable usa *Eliminar cable* en el
  inspector, el botón × del puerto o la tecla **Supr** (con confirmación).
- **Router netns**: proceso `unshare -n -- sleep infinity` persistente en el lab; ofrece
  shell interactivo y modal para IPv4 por puerto, forwarding (`ip_forward`), ruta por
  defecto y NAT opcional (`MASQUERADE` en el puerto WAN). Los puertos sin IPv4 quedan L2.
- **Vista Bajo el capó**: muestra y edita las primitivas reales (bridges, taps, veth,
  VLAN, VMs e interfaces). Permite crear/quitar bridges, veth y VLAN y cambiar el
  **Master L2** de una interfaz (`POST .../interfaces/{iface}/master`), manteniendo los
  cables lógicos equivalentes. Las VLAN 802.1Q se editan por ahora solo aquí.
- La topología lógica sale en `GET /api/labs/{id}/state` (`logical`), se guarda en
  `lab.json`, se exporta/importa y entra en las instantáneas de topología.

### Laboratorio realista: plano 2D/3D, cables y presupuesto

- **Catálogo comparativo** (`src/realistic.rs`): UTP Cat5e/Cat6/Cat6a, fibra multimodo
  OM3/OM4, fibra monomodo OS2, DAC/Twinax y Serial/Consola, con velocidad máxima,
  distancia máxima, resistencia EMI, ventajas/desventajas, conectores compatibles
  (RJ45, SFP, SFP+, Serial) y coste por metro y por conector. Se consulta desde
  *Catálogo de cables* en la vista realista o en el inspector de un cable; sus tarjetas
  incluyen miniaturas y **Seleccionar** aplica el medio al cable activo o lo prepara
  para un enlace nuevo. Los colores por medio se personalizan en **Ajustes** y se
  guardan en `settings.json`.
- **Plano 2D y visor 3D**: la vista dibuja la sala a escala configurable
  (`scale_m_per_cell`, `room_width_m`, `room_height_m`), con paredes/tabiques con
  grosor y altura editables (bloquean cables), puertas/pasos, bandejas con capacidad
  configurable, líneas eléctricas (`PowerLine`), zonas EMI, equipos con perfil y
  dimensiones propias (`equipment_sizes`) arrastrables con snap a rejilla, y rutas con
  vértices arrastrables o generadas con **Ruta automática** (A* prefiere puertas/pasos,
  evita o penaliza EMI y líneas eléctricas y suaviza codos en fibra). El ribbon de
  Topología actúa como barra unificada de herramientas (`Seleccionar/Mover`,
  `Dibujar cable`, `Dibujar pared`, `Colocar puerta/paso`, `Dibujar bandeja`,
  `Dibujar interferencia EMI`, `Dibujar línea eléctrica`, catálogo y editor de plano)
  con atajos `V`, `C`, `W`, `D`, `B`, `E`, `L`; arrastra en el lienzo para dibujar el
  elemento activo. Los cables se dibujan con curvas Bézier cúbicas (`CubicBezierShape`)
  ancladas exactamente a los puertos y pasan por cada waypoint. Haz doble clic sobre un
  cable (máx. 8 px) para insertar un waypoint con snap, arrastra sus vértices y
  elimínalos con clic derecho. *Editar plano…* ajusta
  escala, sala, elementos constructivos, zonas EMI, costes de equipos, desperdicio,
  margen, mano de obra, descuento e impuestos, con deshacer/rehacer (`Ctrl+Z`/`Ctrl+Y`)
  y confirmación para forzar errores. El conmutador **2D | 3D** abre el visor 3D
  nativo: arrastre derecho orbita, botón central o `Mayús`+derecho desplaza, la rueda
  comparte zoom con el 2D y los botones **Isométrica**/**Superior**/**Frontal**/**Centrar**
  recolocan la cámara; el clic selecciona equipos o cables y sincroniza el inspector.
- **Evaluación física, validación y simulación real**: la longitud real suma los tramos
  de la ruta entre equipos y sus waypoints más la holgura (`slack_m`). El plano avisa de distancia
  máxima, cruce de pared/tabique, radio de curvatura, capacidad de bandeja, proximidad a
  EMI o línea eléctrica en medios no inmunes y conector incompatible o lento. Cada
  enlace se evalúa como `Correcto`, `Degradado` o `Caído`: los errores bloqueantes lo
  dejan sin tráfico (`netem` con 100 % de pérdida), mientras que las penalizaciones
  (longitud, EMI, cruce de línea eléctrica, curvatura) añaden retardo, jitter y pérdida.
  El supervisor aplica `tc qdisc replace ... netem` sobre los cables realistas
  (incluidos medios personalizados), expone en el estado los qdiscs `netem` realmente
  observados y los errores de `tc`, y revalida/reaplica la simulación al cambiar el
  conector de un puerto. Al conectar un cable nuevo infiere el medio según los
  conectores declarados.
- **Persistencia, exportación e importación**: todos los campos de `RealisticPlan`
  (incluidos grosor/altura de paredes, `equipment_sizes`, desperdicio y margen) y
  `LogicalPort.connector` usan valores por defecto (`serde(default)`), por lo que
  `lab.json`, exportaciones e instantáneas anteriores se abren sin migración. Los
  planos pueden exportarse como SVG o JSON a `<home>/recursos/planos/` e importarse
  desde JSON sobre un laboratorio realista.
- **Presupuesto (BOM)**: la pestaña de documento **Presupuesto** (en laboratorios
  realistas) muestra el desglose completo con desperdicio de cable configurable,
  conectores/transceptores, metros y cables por medio (o personalizado), costes de
  equipos, margen comercial, mano de obra, descuento, base imponible, impuestos y total
  general, con edición rápida de costos/márgenes y exportación CSV/JSON (o Markdown) a
  `<home>/recursos/presupuestos/` (csv con separador `;`, coma decimal; JSON
  autodescriptivo `format: netlab-budget`; valida extensión y sobrescritura).

Detalle de red, nodos y persistencia: [`docs/06-supervisor-red.md`](docs/06-supervisor-red.md).

### ISOs, cloud-init y plantillas

- La biblioteca única es `<home>/recursos` (`isos/`, `discos/`, `topologias/`,
  `planos/`, `presupuestos/`); las carpetas base no se renombran, mueven ni eliminan y todas las
  rutas se validan dentro de esa raíz. El directorio de ISOs por defecto es `<home>/recursos/isos` y las
  `*.iso`/`*.qcow2` se listan en `GET /api/isos`; cada ISO usada se recuerda en
  `<home>/settings.json` (`recent_isos`).
- El modal de VM permite elegir ISO o escribir una ruta absoluta. Los archivos se suben
  en streaming a la biblioteca (`POST /api/resources/upload`, `.iso`/`.img`/`.qcow2`/
  `.json`/`.csv`/`.md`, firma `QFI\xfb` en qcow2, sin sobrescribir salvo
  `overwrite=true`); si la carpeta actual no corresponde a la categoría del archivo,
  se guarda automáticamente en la raíz de su categoría (`isos/`, `discos/`,
  `topologias/` o `presupuestos/`). Desde *Recursos* pueden descargarse, abrirse en el
  gestor del sistema o usarse en VMs.
- Las topologías se exportan a `topologias/<nombre>.json` e importan como laboratorio
  nuevo desde *Recursos*; el JSON también se puede descargar a una ruta local.
- **Cloud-init estándar (Debian/Ubuntu)**: seed NoCloud `cidata` con `xorriso` y
  `hashed_passwd` SHA-512; exige una imagen que incluya cloud-init (rechaza nombres
  `nocloud`). Las credenciales solo se aplican en el primer arranque.
- **Alpine Cloud offline (`alpine-tiny`)**: copia la imagen qcow2 oficial con
  `qemu-img convert`, genera `users` con `hashed_passwd` para `root` y `alpine`,
  `ssh_pwauth`, seed en CD-ROM de solo lectura (`xorriso`/`openssl`) y marca la VM sin
  red (`offline: true`, `nics: []`, QEMU `-nic none`). Exige contraseña.
- **Plantillas**: PC mínimo, PC con dos NICs, Servidor cloud-init y Alpine Cloud.
- **Apagado ordenado**: *Detener* y el cierre del backend piden `system_powerdown` ACPI
  antes de SIGTERM/SIGKILL; *Detener forzado* no espera al invitado.
- **Instantáneas y backups**: snapshots de VM en caliente (QMP→HMP) o en frío
  (`qemu-img snapshot`); instantáneas de topología que restauran en un lab nuevo; en el
  inspector de una VM detenida, descarga (`GET .../disk?token=…`) y restauración
  (`PUT .../disk`, firma qcow2, límite 600 GiB, escritura temporal + rename).

Detalle de cloud-init, QEMU y persistencia: [`docs/06-supervisor-red.md`](docs/06-supervisor-red.md)
y [`docs/05-modelo-datos.md`](docs/05-modelo-datos.md).

### Uplink autorizado (host / Internet)

Por defecto un laboratorio no tiene salida. En *Red* o en el inspector del nodo
**Internet** se autoriza, actualiza o desactiva el uplink de forma explícita: el backend
ejecuta `sudo -n netlab-workstation uplink-helper …` (regla sudoers instalada por
`install.sh`), el helper valida root, PID del supervisor, id, modo, prefijo e interfaz y
crea los recursos del host. El estado root vive en `/run/netlab-uplink/<lab>.json` y se
limpia al desactivar el uplink, borrar el laboratorio o desinstalar. Sin la regla sudoers
el endpoint devuelve un error claro y no toca el host.

Modos seleccionables:

- **NAT al host** (`mode: "nat"`): veth host↔netns con subred propia configurable
  `10.213.<hash>.0/<prefijo>` (`/24`–`/30`, por defecto `/24`), puerta de enlace `.1` y
  NAT opcional hacia la interfaz de salida por defecto del host. El router netns puede
  usar IP estática `.2` o pedir DHCP; opcionalmente NetLab levanta un servidor DHCP
  (`dnsmasq`) ligado solo al extremo host del veth para VMs, switches y routers.
- **Puente L2** (`mode: "bridge"`): macvlan en modo puente sobre una interfaz física
  existente del host, movida al netns del laboratorio. Comparte segmento L2 con esa red
  sin cambiar la IP, las rutas ni los bridges del host; el direccionamiento viene del DHCP
  externo (el router netns actúa como cliente DHCP) o se configura estáticamente en las
  VMs.

El extremo del laboratorio se conecta al nodo **Internet** y admite las tres topologías:
router netns, switch/bridge y VM. Reaplicar limpia el uplink anterior y crea el nuevo con
los cambios; *Desactivar uplink* retira la configuración del lab y los recursos del host.

Detalle L2/L3, DHCP y limpieza: [`docs/06-supervisor-red.md`](docs/06-supervisor-red.md)
y [`docs/10-seguridad.md`](docs/10-seguridad.md).

### Plugins de integración y plugin Wireshark

Un plugin es un directorio con `plugin.json` (`id`, `name`, `entry` relativo y
ejecutable, `targets` ∈ `lab`/`interface`/`bridge`/`vm`, `requires` y `actions[]` con
`timeout_secs`, `0` = sin límite) y un ejecutable. Se buscan en `NETLAB_PLUGINS_DIR` (si
está definida sustituye a los demás), `<home>/plugins` y `plugins/` del cwd; el backend
los lanza sin shell, con contexto JSON por `stdin` y variables `NETLAB_*`, salida
capturada (64 KiB por flujo), jobs en memoria (máx. 60), timeout y cancelación por grupo
de procesos. La lista se recalcula en cada consulta.

El plugin de prueba `plugins/wireshark` ofrece **Abrir en Wireshark** (con sesión gráfica
y `tcpdump` por `stdin`), **Captura de prueba** de 5 s (`.pcap` en
`<lab_dir>/plugin-output/wireshark/`) y **Diagnóstico**. Si `dumpcap` del sistema no es
ejecutable por el usuario, prepara una copia sin privilegios en
`<home>/cache/wireshark-prefix/`. Los plugins corren **fuera** del netns con los permisos
del usuario del servicio: son código local de confianza.

Manifiesto completo, contexto, API (`/api/plugins`, `/api/plugins/jobs`), ejemplo con
`curl` y cómo crear tu propio plugin: [`docs/08-plugins.md`](docs/08-plugins.md).

### Servidor MCP para agentes de IA

El subcomando `mcp` expone NetLab Workstation por **stdio** (JSON-RPC 2.0) y traduce
cada herramienta `netlab_*` a la API HTTP local en `127.0.0.1:<puerto>`, autenticándose
con `<home>/session.token`. Requiere un backend `serve` (o la GUI con backend
embebido) arrancado con el mismo `NETLAB_HOME` y usuario, y relee el token si rota
(reintento único tras 401). El backend publica su puerto activo en
`<home>/backend.port`; si `--port` no corresponde (puerto ocupado por otro home o
puerto dinámico de la GUI), el MCP usa ese archivo automáticamente.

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

Las herramientas cubren sistema/ajustes, laboratorios, red L2, VMs y snapshots,
topología lógica y routers, uplink autorizado y plugins. Las acciones destructivas o
privilegiadas exigen confirmación explícita del usuario. Lista completa y seguridad:
[`docs/09-mcp.md`](docs/09-mcp.md).

## Instalación

```bash
cargo build --release
sudo ./install.sh
```

El instalador interactivo (o con `INSTALL_MODE=binario|servicio` y
`SERVICE_START=arranque|menu`) ofrece:

- **Solo binario**: copia `/usr/local/bin/netlab-workstation`, plugins en
  `/usr/local/share/netlab-workstation/plugins` y lanzador de menú que abre el
  frontend nativo (`gui`) con estado en `~/.netlab-workstation`. No crea usuario
  `netlab`, servicio ni sudoers.
- **Servicio del sistema** (por defecto): crea usuario `netlab` (o reutiliza uno
  existente), su home `/home/netlab/.netlab-workstation`, el servicio systemd, la
  regla sudoers limitada a `uplink-helper`, plugins en `<estado>/plugins` y
  `<estado>/isos`, y precarga los módulos de red. El arranque puede ser al inicio del
  sistema o al hacer clic en el lanzador (regla polkit) según `SERVICE_START`; el
  lanzador avisa si el servicio no responde.

Variables útiles: `PORT`, `BIN_SRC`, `ISO_SRC` (copia `*.iso` a `<estado>/isos`),
`INSTALL_MODE`, `SERVICE_START`; `./install.sh --help` muestra la ayuda.
Desinstalación conservando datos: `sudo ./install.sh --uninstall` (solo borra el
usuario `netlab` si lo creó el instalador).

El servicio aplica hardening (`ProtectSystem=strict`, `ProtectHome=read-only`,
`PrivateTmp`, `RestrictNamespaces=user net mnt`, `RestrictAddressFamilies` con
`AF_PACKET` para `tcpdump`, `UMask=0077`, `NoNewPrivileges=no` solo para el `sudo -n`
del helper, etc.). Detalle del flujo, hardening y grupo `wireshark`:
[`docs/02-instalacion.md`](docs/02-instalacion.md).

## Cómo funciona

```
Frontend nativo de escritorio (gui, egui/eframe)
   │  HTTP/JSON + WebSocket (terminales, serial, VNC) con token de sesión
   ▼
Backend Axum (usuario sin privilegios de red en el host)
   ├─ Auth: token de sesión, CSRF, idle-expiry, cabeceras de seguridad
   ├─ LabManager: labs, ajustes/ISOs, topología, export/import, uplink
   ├─ PluginManager: plugins locales y jobs en memoria
   ├─ Preflight: namespaces, KVM, QEMU, módulos, xorriso
   └─ Supervisor del lab (unshare -Urnm)
         ├─ sysfs remontado → solo ve sus interfaces
         ├─ bridge lab0 + bridges/veth/VLAN/taps (uno por NIC)
         ├─ QEMU/KVM con -netdev tap × NIC, qcow2, ISO, seed cloud-init
         ├─ consola serial multiplexada (socket) + log
         ├─ QMP (snapshots) y VNC sobre sockets Unix
         ├─ routers netns anidados y shell PTY del netns
         └─ uplink autorizado (solo vía helper root acotado)
```

- El backend habla con cada supervisor por un socket Unix con JSON por línea.
- Cada laboratorio se autoguarda en `<home>/labs/<id>/lab.json` tras cada cambio de
  topología; al arrancar el backend se lanza un supervisor nuevo por cada `lab.json` y se
  recrean bridges, veth, VLAN y VMs (detenidas) con sus discos.
- Los QEMU se lanzan desde un hilo lanzador persistente con `PR_SET_PDEATHSIG`, así que
  no sobreviven al supervisor ni mantienen vivo el netns.
- La UI nunca llama a `ip` ni a QEMU: todo pasa por el supervisor del laboratorio.
- No hay daemon de Docker, Podman ni conexión a libvirt.

### Seguridad

- Bind exclusivo en `127.0.0.1` y validación de `Host` (anti DNS-rebinding).
- **Token de sesión** en `<home>/session.token` (0600), exigido en `x-netlab-token` o
  `?token=` salvo `/api/health`; caduca por inactividad (12 h por defecto) y rota.
- CSRF con `Origin`/`Sec-Fetch-Site`; CSP estricta, `X-Frame-Options: DENY`, `nosniff`,
  `no-referrer`, `no-store`.
- Validación estricta de ids, nombres de interfaces, VMs, bridges, instantáneas y rutas;
  subidas de ISOs/discos con límite, firma qcow2 y escritura temporal + rename.
- El shell del host exige confirmación explícita en la UI y `confirm=host` en el backend;
  las acciones destructivas piden confirmación.
- Los plugins son código local de confianza, se lanzan sin shell y fuera del netns; el
  único proceso root real es `uplink-helper` bajo `sudo -n` acotado por sudoers.
- El shell del lab es root solo dentro del user namespace y comparte el sistema de
  archivos del usuario del servicio (no es sandbox de archivos).

Modelo de amenazas y reglas completas: [`docs/10-seguridad.md`](docs/10-seguridad.md).

### API principal

La API REST/WebSocket completa (autenticación, validación, cuerpos, errores y rutas de
labs, topología, red, VMs, plugins, ISOs, discos y WebSockets) está en
[`docs/04-api.md`](docs/04-api.md). Ejemplo rápido:

```bash
TOKEN=$(cat ~/.netlab-workstation/session.token)
curl -s -H "x-netlab-token: $TOKEN" http://127.0.0.1:8787/api/labs | jq .
```

## Tests, calidad y desarrollo

Comprobaciones obligatorias antes de dar por bueno un cambio:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
bash -n install.sh plugins/wireshark/run
```

- **Tests unitarios** (`#[cfg(test)]` dentro de los módulos): validadores compartidos,
  cliente HTTP con subida/descarga en streaming, protocolo MCP, plugins, cloud-init y
  supervisor, y lógica pura del **frontend nativo** (emulador VT/ANSI, teclado, cliente
  VNC/RFB, disposición de «Bajo el capó», formato y formularios).
- **Tests de integración** (`tests/`): `tests/common/mod.rs` concentra los helpers
  (`Server` con el binario real, `NETLAB_HOME` temporal, HTTP crudo y token de sesión) y
  cada dominio es una crate independiente: `auth.rs`, `topology.rs`, `vms.rs`,
  `uplink.rs`, `plugins.rs`, `mcp.rs`, `resources.rs` y `realistic.rs`. Cubren
  autenticación/CSRF/cabeceras, ciclo de vida L2, autoguardado/restauración, topología
  lógica con routers, VM real con serial y snapshots, subida de ISOs, biblioteca de
  recursos (sandbox, gestión, streaming, export/import e instalación de discos), plano
  realista/conectores/presupuesto, uplink sin autorización, plugins/Wireshark y MCP. Si faltan
  `unshare -Urnm`, QEMU/KVM o requisitos del plugin Wireshark, los casos afectados se
  omiten o avisan. `NETLAB_TEST_ISO=/ruta/iso` verifica el arranque por consola serial.
- **Frontend nativo**: es la única interfaz y el foco de mantenimiento; sus mejoras y
  pruebas nuevas van en `src/native/`.
- Guía completa de tests, variables y convenciones: [`docs/11-tests-desarrollo.md`](docs/11-tests-desarrollo.md)
  y [`AGENTS.md`](AGENTS.md).

## Limitaciones conocidas

- Al reiniciar el backend las VMs se restauran **detenidas** y el uplink debe
  reautorizarse; los `lab.json` v1 se migran, pero laboratorios sin `lab.json` no se
  restauran (sus discos siguen en `<home>/labs/<id>/vms`).
- Las VLAN 802.1Q se editan solo en «Bajo el capó»; el cableado access/trunk lógico sobre
  VLAN queda pendiente.
- Un router netns no tiene SO propio; para enrutado avanzado usa un router VM con ISO.
- Los cables lógicos no admiten bucles ni más de un cable por puerto; Internet solo uno.
- El emulador de terminal nativo es mínimo (colores, cursor, pantalla alternativa, scroll;
  sin scrollback completo ni bracketed paste). VNC usa `Raw` sin compresión, sin
  portapapeles bidireccional ni barra de progreso en subidas/descargas.
- `lab.json` incluye la configuración de cloud-init (contraseña incluida) con permisos
  0600; no se exporta fuera del estado local.
- El instalador está validado en sintaxis y tests, pero no probado en una instalación
  real como root en esta máquina; el uplink requiere la regla sudoers.
- Los jobs de plugins viven en memoria y su salida se trunca a 64 KiB por flujo. «Abrir
  en Wireshark» necesita sesión gráfica en el backend; el servicio systemd no la tiene.
- Contenedores rootless (Podman) **no incluidos**.
- El shell del laboratorio comparte el sistema de archivos del usuario del servicio; no
  es un sandbox de archivos.

Lista completa y riesgos: [`docs/12-roadmap.md`](docs/12-roadmap.md) y
[`roadmap.md`](roadmap.md).

## Licencia

NetLab Workstation se distribuye bajo la **GNU Affero General Public License v3.0 o
posterior** (`AGPL-3.0-or-later`). El texto completo está en [LICENSE](LICENSE).

Copyright (C) 2026 andyequinteroo@gmail.com.

Esto significa, en resumen:

- Puedes usar, estudiar, modificar y hacer *fork* del proyecto, también en GitHub u
  otras plataformas de proyectos abiertos.
- Si distribuyes una versión modificada, o la ofreces como servicio de red (por
  ejemplo, una instancia alojada de la UI/API), debes publicar el código fuente
  completo de esa versión bajo la misma licencia y conservar los avisos de autoría.
- No se permite crear una versión privativa o de código cerrado a partir de este
  trabajo: cualquier obra derivada que se distribuya o se preste como servicio debe
  seguir siendo open source bajo AGPL.
- La licencia **no prohíbe** el uso o la modificación estrictamente privados e
  internos (sin distribución ni servicio a terceros), porque eso es parte de la
  definición de open source; tampoco puede impedir por sí sola el uso de IA sobre el
  código. Si una obra derivada generada con IA se distribuye o se ofrece como
  servicio, le aplican las mismas obligaciones de copyleft en la medida en que la ley
  la considere una obra derivada.

## Estructura

```
src/
  main.rs        # CLI: serve / gui / preflight / mcp / supervisor / uplink-helper
  server.rs      # Axum, API REST, WebSockets, auth y cabeceras de seguridad
  mcp/           # servidor MCP por stdio (JSON-RPC) que usa la API local
    mod.rs       # protocolo, sesión, errores y helpers de herramientas
    tools/       # catálogo y despacho por dominio (labs, l2, vms, logical, plugins, system)
  client.rs      # cliente HTTP local con token, subida/descarga y API de recursos (MCP y frontend nativo)
  resources.rs   # biblioteca local <home>/recursos sandboxed (listado, árbol, gestión, JSON y texto)
  realistic.rs   # catálogo de cables, geometría/validación del plano 2D, BOM y exportadores
  validate.rs    # validadores compartidos de ids, nombres y rutas
  native/        # frontend nativo egui/eframe (subcomando gui)
    mod.rs       # arranque del backend embebido o conexión a un serve existente
    api.rs       # reexportación fina del cliente HTTP compartido
    app/         # estado, tareas, actualización, formato, terminología y bucle eframe
    views/       # una vista por archivo (hood, máquinas, red, terminal, auditoría, plugins, recursos, realista, ajustes)
    dialogs/     # diálogos por familia (incl. catálogo/plano/ruta/presupuesto realistas) y helpers puros
    topology.rs  # vista de topología lógica interactiva
    scene3d.rs   # cámara orbital, proyección/picking y escena 3D pura del plano realista
    terminal.rs  # terminal WebSocket del cliente nativo
    term_emu.rs  # emulador VT/ANSI mínimo (colores, cursor, pantalla alternativa)
    vnc.rs       # cliente VNC/RFB nativo sobre el WebSocket de QEMU
  auth.rs        # token de sesión y caducidad por inactividad
  manager.rs     # ciclo de vida de labs, ajustes/ISOs, topología, uplink
  plugins.rs     # plugins de integración: manifiestos, ejecución, jobs, cancelación
  supervisor/    # netns, L2, VMs/QEMU, serial/VNC, snapshots, shell, lógica, routers
    mod.rs       # Sup, arranque, despacho RPC, auditoría y estado
    l2.rs        # bridges, veth, VLAN, master y enlaces L2
    vms.rs       # alta, arranque, parada, NICs, ISO y snapshots de VM
    qemu.rs      # QEMU, QMP/HMP, cloud-init y hub serial
    logical.rs   # nodos lógicos, puertos, cables, layout y estado lógico
    logical_model.rs # cálculos puros de puertos, ids, veth, bridges auxiliares y posiciones
    routers.rs   # routers netns, puertos, forwarding y NAT
    uplink.rs    # extremo del uplink dentro del netns
    netns.rs     # helpers ip/nsenter, interfaces y validaciones
    terminal.rs  # shell del laboratorio y de routers por PTY
    tests.rs     # tests unitarios de helpers puros
  uplink.rs      # helper root de uplink y NAT
  settings.rs    # ajustes persistentes (iso_dir, ISOs recientes)
  pty.rs         # shell PTY del laboratorio / host
  protocol.rs    # tipos compartidos
  preflight.rs   # comprobaciones del sistema
assets/
  netlab-workstation.svg  # icono de la aplicación para el instalador y el menú
plugins/
  wireshark/     # plugin de prueba: plugin.json + run (tcpdump en el netns → Wireshark)
tests/
  common/mod.rs  # helpers compartidos de integración (Server, HTTP crudo, token)
  auth.rs, topology.rs, vms.rs, uplink.rs, plugins.rs, mcp.rs, resources.rs, realistic.rs  # E2E por dominio
docs/            # documentación por subsistema (ver índice arriba)
install.sh       # usuario netlab + systemd + sudoers del helper de uplink + plugins
.editorconfig    # estilo de indentación/finales de línea por tipo de archivo
.gitattributes   # normaliza texto a LF y marca binarios
.gitignore       # excluye target/, estado local, capturas, logs, claves SSH y editores
AGENTS.md        # guía para agentes de código (seguridad, comandos, convenciones)
CLAUDE.md        # punto de entrada para Claude Code (importa AGENTS.md)
.cursor/rules/   # reglas equivalentes para Cursor
.github/         # instrucciones para GitHub Copilot
LICENSE          # GNU AGPL v3.0 (texto completo de la licencia)
roadmap.md       # histórico completo de fases; resumen en docs/12-roadmap.md
```

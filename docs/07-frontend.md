# Frontend: nativo principal y UI web legacy

El cliente **activo y mantenido** es el **frontend nativo** (`src/native/`,
egui/eframe) descrito en la segunda mitad de este documento. La **UI web
embebida** (`assets/*.js`, sin build, con xterm.js/noVNC vendorizados) queda
como **legacy congelada**: se conserva como respaldo contra la misma API, pero
no se refactoriza ni recibe funcionalidades nuevas (solo seguridad,
compatibilidad o fallos bloqueantes).

## UI web legacy (`assets/`)

La UI legacy se sirve desde el binario (assets embebidos con `rust-embed`). No
hay Node/React ni paso de compilación: cada archivo de `assets/*.js` es un IIFE
en modo estricto que amplía `window.NL`. Los assets vendorizados
(`assets/vendor/` y `assets/novnc/`) no se editan salvo actualización
deliberada.

### Carga de módulos

Orden en `assets/index.html`:

1. `core.js` — estado `window.NL.state`, utilidades, API, modales, ISOs.
2. `panels.js` — paneles flotantes.
3. `topology.js` — SVG de topología e inspector «Bajo el capó».
4. `logical.js` — vista Lógica, nodos, puertos, cables, routers y modales.
5. `views.js` — tablas y vistas (Máquinas, Red, Terminal, Auditoría, Ajustes).
6. `plugins.js` — vista Plugins.
7. `terminals.js` — xterm.js y noVNC.
8. `app.js` — orquestación, polling, arrastre y arranque.

### Convenciones

- Todo dato dinámico pasa por `NL.esc()` antes de insertarse como HTML.
- Las URLs se construyen con `encodeURIComponent`/`NL.enc`.
- La API se llama con `NL.api` (añade el token y gestiona sesión caducada).
- Los WebSockets usan `NL.wsUrl` para incluir el token.
- Textos, comentarios y errores en español.
- Sin frameworks; cada acción llama a la función de render correspondiente.

### Estado global (`core.js`)

`window.NL.state` actúa como único store (no reactivo):
- `labs`, `currentLabId`, `lab`, `data` (último `LabState`);
- `vb` (viewBox del SVG), nodos/posiciones, selección e inspector;
- `plugins: { list, dirs, jobs, error, timer }`;
- estado de vistas, modales y paneles.

`core.js` también expone:
- helpers de DOM (`NL.$`, `NL.$$`, `esc`, `truncate`, `stateLabel`);
- `NL.api` con manejo de 401/sesión caducada (aviso para recargar);
- toasts, apertura/cierre de modales y desplegables de ISOs.

### Vistas

| Vista (`data-view`) | Contenido |
|---|---|
| `topology` | Topología SVG con conmutador **Lógica / Bajo el capó**, zoom, centrar, restablecer disposición ⟲, inspector lateral |
| `machines` | Tabla de VMs con acciones (arrancar/parar, consola, VNC, snapshots, ISO, eliminar) |
| `network` | Bridges, creación de veth y VLAN, tabla de interfaces, master L2, uplink autorizado (NAT/host_if) |
| `terminal` | Botones para shell del lab, shell del host (con casilla de confirmación) y consolas de VMs |
| `audit` | Tabla de eventos de auditoría del laboratorio |
| `plugins` | Plugins descubiertos, requisitos, selector de objetivo, acciones y ejecuciones con Cancelar |
| `settings` | Preflight, export/import, instantáneas de topología, directorio de ISOs y subida, eliminar laboratorio |

En pantallas estrechas la sidebar se convierte en cajón deslizable (botón ☰);
tarjetas, tablas y modales se apilan. Los modales atrapan el foco, se cierran
con Escape y devuelven el foco al botón que los abrió. Hay enlace «Saltar al
contenido» y foco visible. Con `prefers-reduced-motion` se desactivan las
animaciones.

### Gestor de paneles flotantes (`panels.js`)

- Cada panel es un `<section class="float-panel">` dentro de `#panelLayer`.
- Cabecera arrastrable, asa de redimensionado y API (`setStatus`, `setTitle`,
  `close`, callbacks `onResize`/`onClose`).
- Ids con formato `tipo:labId[:vm]` para cerrar los del lab al cambiarlo
  (`closeLabPanels`); el shell del host se conserva.
- Z-index incremental y recolocación al redimensionar la ventana.
- Tamaños mínimos 300×160.
- La disposición de los paneles se guarda en `localStorage` del navegador (a
  diferencia de las posiciones de nodos, que viven en el servidor).

### Topología (`topology.js` y `logical.js`)

#### Vista Bajo el capó (`topology.js`)

- Dibuja bridges, taps, veth, VLAN, VMs e interfaces del `LabState`.
- Zoom con rueda e botones (−, +, ⌖), vista movible y nodos arrastrables.
- Posiciones libres por laboratorio persistidas en el servidor vía
  `POST /api/labs/{id}/layout` (`view: "hood"`), con fallback local.
- Inspector de nodo/interfaz: estado, MAC, direcciones, tráfico
  (`rx_bytes`/`tx_bytes`), master L2 y acciones L2.
- Botón ⟲ restablece la disposición guardada de la vista activa.

#### Vista Lógica (`logical.js`)

- Nodos: **Equipo**, **Router**, **Switch**, **Internet** con iconos y estados.
- Puertos visibles por nodo; el inspector muestra MAC, IP y direcciones
  observadas por puerto.
- **Cableado**: arrastrar de puerto a puerto (o a un nodo switch/router para
  usar su primer puerto libre), o tocar origen→destino para táctil/teclado.
  Cada puerto admite un cable; Internet solo uno.
- Eliminación de cable: clic sobre el cable (zona ampliada) + **Eliminar
  cable**, botón × en el puerto conectado, o tecla **Supr**; con confirmación.
- Router netns: abrir shell interactivo y modal de configuración (IPv4 por
  puerto, forwarding, ruta por defecto, NAT y puerto WAN).
- Cambiar ISO de VM (deshabilitado si está en marcha).
- Modal de nuevo nodo con subtipos (PC Linux, servidor, cloud-init, Alpine
  Cloud, router netns, router VM, switch bridge, switch VM, Internet).
- Layout guardado en el servidor (`view: "logical"`).

### Terminales y pantallas remotas (`terminals.js`)

- xterm.js 5.5 + addon-fit.
- Paneles para:
  - shell del laboratorio (PTY en el netns, `/ws/labs/{id}/shell`);
  - shell del host (PTY fuera del netns, `/ws/host/shell?confirm=host`);
  - consola serial de cada VM (`/ws/labs/{id}/vms/{name}/serial`);
  - pantalla VNC con noVNC 1.7.0 (`/ws/labs/{id}/vms/{name}/vnc`).
- Tema oscuro fijo; entradas abiertas en `NL.termEntries`.
- Los paneles siguen al cambiar de vista; al cambiar de laboratorio se cierran
  los del lab anterior y se conserva el del host.

### Orquestación (`app.js`)

- Carga y selección de laboratorios; polling del estado cada 2 s y botón
  **Refrescar**.
- Cambio de vistas y títulos de cabecera.
- Manejadores de topología: arrastre de nodos, selección, zoom, drag de
  puertos para cablear.
- Arranque (`init`), atajos de teclado (Escape, Supr), carril de refresco.
- La vista Plugins sondea sus ejecuciones cada 1,2 s mientras está activa.

### Plantillas de VM (`views.js`)

| Clave | Nombre | Memoria | CPUs | Disco | cloud-init |
|---|---|---|---|---|---|
| `custom` | Personalizado | 512 | 1 | 8 | No |
| `linux` | Linux ligero | 512 | 1 | 8 | No |
| `cloud` | Debian/Ubuntu cloud | 1024 | 1 | 10 | Sí |
| `alpine` | Alpine Cloud (qcow2 Tiny Cloud sin red) | 1024 | 2 | 2 | Sí (`alpine-tiny`) |
| `router` | Router / firewall | 512 | 2 | 4 | No |
| `server` | Servidor | 2048 | 2 | 20 | No |

El campo ISO es un `<datalist>` con las ISOs del directorio configurado y las
recientes; admite escribir una ruta absoluta.

### Cambios y recarga

- Editar `assets/*.js`: recompilar (`cargo build --release`) y reiniciar el
  backend para servir los assets nuevos.
- Comprobar sintaxis JS:

```bash
for f in assets/*.js; do node --check "$f"; done
```


## Frontend nativo de escritorio (`src/native/`) — cliente principal

El binario incluye el frontend activo y mantenido en Rust con **egui/eframe 0.38**
(`glow`, X11 y Wayland; sin wgpu). La UI web embebida queda como **legacy/congelada**
(respaldo mientras el nativo alcanza la paridad). Ambos consumen la misma API
REST/WebSocket local con el token de `<home>/session.token`, así que ven los mismos
laboratorios, topología y auditoría.

### Tema oscuro y UX

- Tema oscuro único y refinado (sin variante clara): superficies azul-grisáceas con
  contraste legible, bordes sutiles, tarjetas con esquinas redondeadas y estados
  semánticos (correcto, aviso, error, información).
- Barra de menús estándar (**Archivo, Editar, Ver, Laboratorio, Ayuda**) con
  atajos visibles: nuevo/abrir/cerrar laboratorio, importar/exportar, nueva VM/nodo,
  refrescar, ajustes, salir, nivel de detalle, pestañas abiertas, panel de detalles y
  ayuda (`F1`).
- Área de trabajo con **pestañas** (`View`: Resumen, Topología, Bajo el capó, Máquinas,
  Red, Terminal, Recursos, Auditoría, Plugins y Ajustes). Se abren desde el menú «Ver»,
  el submenú «Laboratorio», el botón `＋` de la barra de pestañas o los atajos
  `Ctrl+1…0`; `Ctrl+W` cierra la pestaña activa y las pestañas se pueden cerrar con `×`.
- **Panel lateral derecho** global con los detalles de la VM seleccionada (recursos,
  red, consolas, acciones de ciclo de vida, NICs y backup), reutilizando el inspector de
  VM. También aloja el inspector contextual de Topología y Bajo el capó. Se alterna en
  «Ver → Panel de detalles de VM» (`Ctrl+Alt+D`).
- **Menú «Ver»** con conmutador intuitivo entre **Vista de alto nivel** (Resumen,
  Máquinas, Red, Recursos y Ajustes; `Ctrl+Alt+1`) y **Vista detallada** (añade
  Topología, Bajo el capó, Terminal, Auditoría y Plugins; `Ctrl+Alt+2`).
- **Arranque sin laboratorio abierto**: el área de trabajo aparece vacía con una vista
  de bienvenida y **proyectos recientes** ordenados por fecha; al abrir uno se crea la
  pestaña «Resumen». No se selecciona automáticamente ningún laboratorio.
- **Ajustes categorizados** (Apariencia, Entorno, Importar/exportar, Instantáneas y
  Zona peligrosa) con navegación lateral propia en lugar de un único panel largo.
- Acento visual configurable en **Ajustes → Apariencia** (neutro por defecto, azul,
  cian, verde, violeta o ámbar). Se persiste en `<home>/settings.json` como
  `ui_accent` y se aplica a botones, selección, barra activa y elementos de los lienzos.
- Búsqueda/filtros en VMs, interfaces, recursos, auditoría, plugins y ejecuciones,
  estados vacíos y de carga, tooltips, confirmaciones antes de acciones destructivas y
  modal de atajos con `F1`.

### Arranque

```bash
netlab-workstation gui --port 8787
netlab-workstation gui --connect-only --port 8787
```

- Si `GET /api/health` ya responde en `127.0.0.1:<port>` y `GET /api/labs` acepta el
  token de `<home>/session.token`, se conecta a ese backend. Si responde pero el token
  no coincide (otro `--home`/usuario en el puerto), arranca un backend embebido en un
  puerto libre salvo que se use `--connect-only`, que falla con un error claro.
- Si no, y no se indica `--connect-only`, arranca `LabManager`/`Auth` y un servidor Axum
  embebido con `server::run_until`, espera a que responda y abre la ventana. Al cerrarla
  apaga el servidor ordenadamente y llama a `shutdown_all`.
- La sesión se renueva al recibir 401 releyendo el archivo de token y reintentando una
  vez (rotación por inactividad).

### Estructura

- `theme.rs`: sistema visual oscuro del frontend nativo (paleta `BG`/`PANEL`/`SURFACE`/
  `BORDER`, colores semánticos, acentos configurables `Neutral`/`Blue`/`Teal`/`Green`/
  `Violet`/`Amber`), instalación de `egui::Visuals` y helpers reutilizables (tarjetas,
  cabeceras de página, insignias de estado, banners, estados vacíos, botones
  jerarquizados, modal, selector de acento). El acento activo se guarda en un atómico
  para que los lienzos pintados con `egui::Painter` lo consulten sin propagar el valor.
- `api.rs`: reexportación fina de `crate::client`; helpers tipados bloqueantes para
  labs, VMs, snapshots, red, nodos/cables, router, layout, plugins, ajustes, preflight,
  export/import y `ws_url`.
- `app/`:
  - `mod.rs`: reexporta los tipos y helpers de estado/formato.
  - `state.rs`: `NativeApp`, `View` (incluida `Hood`), `Msg`, formularios, confirmaciones
    y sesión de terminal/VNC; canal `mpsc` para resultados de tareas en hilos.
  - `tasks.rs`: lanzamiento de tareas en segundo plano y polling del estado cada 2 s,
    labs cada 5 s, jobs de plugins cada 1,2 s en la vista Plugins.
  - `update.rs`: manejo de mensajes, selección de laboratorio, toasts, confirmaciones y
    ejecución de acciones destructivas.
  - `format.rs`: etiquetas de estado/tipo/backend, tamaños, rutas, horas y colores.
  - `ui.rs`: bucle `eframe::App`, barra de menús estándar (Archivo, Editar, Ver,
    Laboratorio, Ayuda), barra de pestañas del área de trabajo, panel lateral derecho de
    detalles (VM seleccionada o inspector contextual), barra de estado, panel central,
    bienvenida con proyectos recientes, toasts estilizados, atajos globales (`Ctrl+1…0`
    vistas, `Ctrl+Alt+1/2` nivel de detalle, `Ctrl+W` cerrar pestaña, `Ctrl+Alt+D` panel
    de detalles, `Ctrl+R`, `Ctrl+N`, `Ctrl+,`, `F1`) y apertura de formularios.
- `topology.rs`: lienzo lógico interactivo con `egui::Painter` (nodos, puertos, cables,
  zoom con rueda, paneo con botón central), arrastre libre de nodos (sigue al puntero
  aunque salga del lienzo) con persistencia vía `POST /layout` (`view: "logical"`), clic
  en dos puertos para cablear y botón ⟲ para restablecer la disposición. El inspector
  muestra puertos, MAC/IP/direcciones, acciones
  de VM (iniciar/detener/serial), configuración/shell del router netns, uplink y borrado.
- `views/`: un archivo por vista — `overview.rs` (vista «Resumen» de alto nivel con
  métricas, VMs seleccionables, red, accesos rápidos y actividad reciente),
  `details.rs` (panel lateral derecho de la VM seleccionada, que reutiliza el inspector
  de `hood.rs`), `hood.rs` (vista «Bajo el capó»: bridges, VMs, taps,
  veth/VLAN, disposición automática o `hood_positions` con arrastre, zoom/paneo, guardado
  `POST /layout` `view: "hood"`, inspector con acciones de VM, NIC, master L2, backup de
  disco y borrado), `machines.rs` (VM, snapshots, ISO, adjuntar NIC, VNC, subida/descarga
  de disco qcow2, borrado con confirmación y opción de conservar disco), `network.rs`
  (bridges, veth, VLAN, master L2, uplink autorizado), `terminal.rs` (shell del lab/host
  con casilla de confirmación, routers, serial de VMs y pantalla VNC), `audit.rs`,
  `plugins.rs` (objetivos, acciones, ejecuciones y cancelar), `resources.rs` (vista
  «Recursos»: directorio de ISOs/imágenes, listado de `*.iso`/`*.qcow2`, recientes y
  subida en streaming de `.iso`/`.img`/`.qcow2`, con botón «Examinar…» que abre el
  selector nativo de archivos vía portal XDG (`rfd`), disponible como pestaña sin
  depender de que el estado del laboratorio haya cargado) y
  `settings.rs` (ajustes categorizados: selector de acento visual con guardado inmediato
  vía `POST /api/settings`, preflight, export/import a archivo, instantáneas de
  topología y zona peligrosa).
- `dialogs/`: `lab.rs` (alta de laboratorio), `vm.rs` (VM, instantáneas e ISO),
  `node.rs` (nodo lógico y router netns), `network.rs` (uplink y primitivas L2),
  `confirm.rs` (confirmación de acciones destructivas), `mod.rs` (orquestación y modal de
  atajos `F1`) y `forms.rs` (builders puros de `VmSpec`/`NodeCreateRequest` con tests
  unitarios). Todos usan el marco y los botones de `theme`.
- `terminal.rs`: WebSocket cliente con `tungstenite`, tiempo de lectura corto y hilo
  dedicado; alimenta bytes (UTF-8 troceado incluido) a `term_emu.rs`, que mantiene
  rejilla, cursor visible, pantalla alternativa, región de scroll, SGR 16/256/true color
  y secuencias CSI habituales. El teclado se reenvía directo al PTY (texto, flechas,
  Tab, Enter, Backspace, Supr, Home/End, F1–F12, Ctrl+tecla y Alt) con foco al hacer clic
  en la pantalla; botones rápidos Ctrl+C/D/L, Tab y Esc.
- `vnc.rs`: cliente RFB 3.8 mínimo sobre el WebSocket `/ws/labs/{id}/vms/{name}/vnc`
  con codificación `Raw`, formato de píxel BGRX de 32 bits y textura egui; reenvía ratón
  (botones, rueda) y teclado (keysyms X11, modificadores y pegado). Sustituye a noVNC en
  la ventana nativa.
- `mod.rs`: detección de backend existente, arranque embebido, bucle `eframe::run_native`
  y registro de `term_emu`/`vnc`.

#### Alcance y limitaciones

- Cubre la paridad funcional: labs, topología lógica, «Bajo el capó», VMs/snapshots, red
  L2, VNC nativo, terminal VT/ANSI, subida de ISOs, descarga/subida de discos, auditoría,
  plugins y ajustes/preflight.
- El emulador de terminal es deliberadamente mínimo: cubre shell, editores y programas
  con colores/cursor/pantalla alternativa, pero no implementa todos los modos DEC/xterm
  (ratón en la aplicación, bracketed paste, reflow al redimensionar, etc.).
- VNC usa `Raw` sin compresión y sin autenticación RFB (el socket de QEMU es local y va
  tras el WebSocket autenticado del backend); no hay escalado remoto ni portapapeles
  bidireccional. La subida de ISOs/discos y la descarga no muestran barra de progreso:
  se ejecutan en hilo y avisan con toast al terminar.
- Los textos y errores están en español y las acciones destructivas piden confirmación
  explícita (borrar lab/VM/nodo/bridge/veth/cable, restaurar/borrar snapshots).
- Los terminales usan la API `/ws/...` con `?token=`; el shell del host solo se ofrece
  tras marcar la casilla de confirmación, y el backend sigue validando `confirm=host`.
- No sustituye al backend en ejecución: si se edita código nativo hay que recompilar el
  binario y relanzar la GUI desde el binario actualizado (revisa `type -a
  netlab-workstation`: `~/.local/bin` puede preceder a `/usr/local/bin` y seguir
  ejecutando una copia antigua); si se edita algún asset de la UI web legacy hay que
  recompilar y reiniciar el backend para servirlos.

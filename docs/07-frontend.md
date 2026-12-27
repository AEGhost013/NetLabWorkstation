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
| `machines` | Tabla de VMs con acciones (arrancar/parar, consola, VNC, snapshots, ISO, eliminar); las carpetas compartidas se gestionan en el frontend nativo |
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

- `api.rs`: reexportación fina de `crate::client`; helpers tipados bloqueantes para
  labs, VMs, snapshots, red, nodos/cables, router, layout, plugins, ajustes, preflight,
  export/import y `ws_url`.
- `app/`:
  - `mod.rs`: reexporta los tipos y helpers de estado, formato y tema.
  - `state.rs`: `NativeApp`, `View` (Inicio, documentos, Recursos y destinos temporales),
    pestañas de ribbon/cajón, visibilidad de paneles, `Msg`, formularios, confirmaciones,
    sesión de terminal del cajón, ventanas abiertas de consola serial/VNC y preferencias
    de ventana; canal `mpsc` para resultados de tareas en hilos.
  - `tasks.rs`: lanzamiento de tareas en segundo plano y polling del estado cada 2 s,
    labs cada 5 s, jobs de plugins cada 1,2 s en la vista Plugins, refresco de
    listado/árbol de la biblioteca de recursos y acciones masivas sobre VMs con las
    operaciones existentes.
  - `update.rs`: manejo de mensajes, selección explícita de laboratorio, toasts,
    confirmaciones y ejecución de acciones destructivas.
  - `format.rs`: etiquetas de estado/tipo/backend, tamaños, rutas, horas y recorte de
    etiquetas largas.
  - `files.rs`: botones «Examinar…» con las ventanas nativas del sistema (`rfd`,
    backend XDG Portal) para cargar archivos existentes o elegir destino de guardado,
    con filtros por extensión y punto de partida derivado de la ruta escrita.
  - `theme.rs`: sistema de temas y paleta semántica en tiempo de ejecución
    (`palette()` devuelve la `ThemePalette` activa), tokens de espaciado/medidas,
    temas integrados (`dark`, `light`, `system`, `contrast`, `contrast-dark`), carga y
    validación de temas personalizados (`<home>/temas/*.json`), acento configurable,
    aplicación de `Visuals`/tipografía a todos los estilos de egui y helpers de
    botones de cabecera (incluidos los controles de ventana del ribbon), ribbon,
    primario, peligro y filas de menú contextual (`menu_item`/`danger_menu_item`),
    además del cálculo puro del borde de redimensionado (`window_resize_direction`).
  - `ui.rs`: bucle `eframe::App`, toasts, apertura de formularios y detección del borde
    para redimensionar la ventana sin decoraciones nativas.
  - `shell.rs`: composición de la cabecera azul (título + pestañas), cuerpo del ribbon,
    pestañas de documento, paneles, vista central y mapa único `SHORTCUTS` de atajos
    globales que alimenta tanto el manejador como el diálogo «Atajos de teclado».
  - `menu_bar.rs`: barra de título con acciones rápidas/estado, botones de ventana
    (minimizar, maximizar/restaurar y cerrar) integrados en el ribbon, arrastre por la
    cabecera con doble clic para maximizar/restaurar y menús «Archivo», «Ventanas»,
    «Ver» (temas, acento y visibilidad de paneles) y «Ayuda».
  - `ribbon.rs`: pestañas del ribbon (Archivo, Inicio, Topología, Simulación, Diagnóstico,
    Vista), cuerpo contextual con grupos e iconos grandes (incluido el grupo «Ventanas»
    de la pestaña Vista), pestañas contextuales propias de Recursos, Ajustes y Plugins
    (que sustituyen a las del laboratorio) y pestañas de documento (las vistas
    temporales Ajustes/Plugins muestran solo su pestaña y «Volver al espacio de trabajo»).
  - `welcome.rs`, `explorer.rs`, `inspector.rs`, `bottom_drawer.rs` y `status_bar.rs`:
    módulos de presentación de cada zona de la shell; Inicio consume la lista real y el
    preflight, y el Workspace solo inventaría el laboratorio seleccionado.
- `topology.rs`: lienzo lógico interactivo con `egui::Painter` (nodos, puertos, cables,
  zoom con rueda, paneo con botón central), arrastre de nodos con persistencia vía
  `POST /layout` (`view: "logical"`), clic en dos puertos para cablear y cables curvos
  anclados a sus puertos. El inspector muestra puertos, MAC/IP/direcciones, acciones
  de VM (iniciar/detener/serial/VNC/instantáneas/ISO), configuración/shell del router
  netns, uplink y borrado. La cabecera del Inspector permite **renombrar el nodo
  in-place** (clic en el nombre, lápiz al pasar el ratón; `Intro` o perder el foco
  confirma y `Esc` cancela, sin permitir nombres vacíos). Justo debajo hay un selector
  compacto de **color de acento** (7 muestras planas y restablecer al del tipo) y una
  grilla de **12 iconos** Phosphor que se aplican al instante; el mismo editor de
  apariencia sigue disponible en el menú contextual y en el alta de nodo, y el modelo
  visual resuelve `custom_color`/`custom_icon` con respaldo por tipo de nodo. El menú
  contextual del lienzo (clic derecho) distingue nodo, cable o fondo vacío y reutiliza
  esas mismas acciones con confirmación. El verde `#22c55e` se reserva a VMs/nodos en
  ejecución y enlaces activos; sin color personalizado los tipos usan acentos neutros y
  las VMs detenidas se atenúan con `OFF`; el lienzo y el explorador izquierdo reflejan
  el icono y el color elegidos.
- `views/`: un archivo por vista — `hood.rs` (vista «Bajo el capó»: bridges, VMs, taps,
  veth/VLAN, disposición automática o `hood_positions` con arrastre, zoom/paneo, guardado
  `POST /layout` `view: "hood"`, inspector con acciones de VM, NIC, master L2, backup de
  disco y borrado; menú contextual sobre VM, bridge, interfaz o fondo), `machines.rs`
  (VM, snapshots, ISO, carpetas compartidas virtio-9p, adjuntar NIC, VNC,
  subida/descarga de disco qcow2, borrado con confirmación, opción de conservar disco y
  menú contextual de tarjeta),
  `network.rs` (bridges, veth, VLAN, master L2, uplink autorizado y menús contextuales
  de fila), `terminal.rs` (shell del lab/host
  con casilla de confirmación y routers netns; las consolas seriales y pantallas VNC se
  abren como ventanas), `audit.rs`,
  `plugins.rs` (objetivos, acciones, ejecuciones y cancelar), `resources.rs`
  (explorador clásico de la biblioteca: árbol lateral, cuadrícula responsive de
  tarjetas, panel de detalles/acciones y ribbon contextual con navegación, filtrado y
  acciones), `settings.rs` (preflight y datos de ajustes) y `views/mod.rs`
  (helper de estado de carga compartido).
- `dialogs/`: `lab.rs` (alta de laboratorio), `vm.rs` (VM, instantáneas, ISO y
  carpetas compartidas virtio-9p; el alta de VM y el diálogo «Carpetas compartidas…»
  comparten un editor con nombre, ruta del host o desplegable de la biblioteca,
  casilla «Solo lectura» y el comando `mount -t 9p` listo para copiar; los
  campos de ISO e imagen qcow2, la edición de ISO y la subida/descarga de discos en
  `views/machines.rs` usan el selector nativo «Examinar…» o de carpetas),
  `node.rs` (nodo lógico y router netns), `network.rs` (uplink y primitivas L2),
  `topology.rs` (instantáneas de topología: guardar y restaurar como lab nuevo),
  `resources.rs` (nueva carpeta, renombrar, mover/copiar, subir con selector nativo de
  archivo, descargar con selector nativo de guardado, exportar lab, importar topología,
  asignar ISO/instalar disco en VM y abrir en gestor del sistema),
  `confirm.rs` (`egui::Modal` de confirmación de acciones destructivas), helpers comunes
  en `mod.rs` (`Escape` uniforme y pie de acciones primario/secundario) y `forms.rs`
  (builders puros de `VmSpec`/`NodeCreateRequest` con tests unitarios).
- `terminal.rs`: WebSocket cliente con `tungstenite`, tiempo de lectura corto y hilo
  dedicado (`connect_terminal`); alimenta bytes (UTF-8 troceado incluido) a `term_emu.rs`,
  que mantiene rejilla, cursor visible, pantalla alternativa, región de scroll, SGR
  16/256/true color y secuencias CSI habituales. `draw_terminal_session` dibuja tanto los
  shells del cajón inferior (lab/host/router) como las ventanas de consola serial. El
  teclado se reenvía directo al PTY sin depender de los botones: texto, flechas, Tab,
  Shift+Tab (backtab), Enter, Backspace, Supr, Home/End, F1–F12, Ctrl+tecla (incluidos
  `^@`, `^[`, `^\`, `^]`, `^^`, `^_` y Ctrl+Retroceso), Alt+tecla y combinaciones con
  Shift/Alt/Ctrl en flechas, navegación y funciones (parámetros xterm); `Copy`/`Cut`
  del backend de ventana se traducen a Ctrl+C/Ctrl+X, Ctrl+V pega y AltGr escribe
  caracteres. La sesión toma el foco al abrirse y al pulsar un botón rápido
  (Ctrl+C/D/L, Tab y Esc) vuelve a enfocar la pantalla; hacer clic en ella también
  la enfoca.
- `vnc.rs`: cliente RFB 3.8 mínimo sobre el WebSocket `/ws/labs/{id}/vms/{name}/vnc`
  con codificación `Raw`, formato de píxel BGRX de 32 bits y textura egui
  (`connect_vnc`/`draw_vnc_session`); reenvía ratón (botones, rueda) y teclado (keysyms
  X11, modificadores y pegado). Sustituye a noVNC en la ventana nativa.
- `window_layout.rs`: cálculos puros de geometrías y plantillas de disposición
  (mosaico/cuadrícula, columnas, filas y cascada), ajuste al espacio de trabajo y
  persistencia atómica en `<home>/native-windows.json` (modo de ventana, últimas
  geometrías por clave y disposición personalizada guardada), con tests unitarios.
- `windows.rs`: apertura, foco, cierre y dibujo de las ventanas de consola serial y VNC
  en modo flotante integrado (`egui::Window`) o nativo del SO (`show_viewport_immediate`
  con `ViewportBuilder`/`ViewportCommand`) y acciones de plantillas/guardado/aplicación
  de disposición usadas por el menú y el ribbon.
- `mod.rs`: detección de backend existente, arranque embebido, bucle `eframe::run_native`
  con la ventana principal sin decoraciones nativas (los controles viven en el ribbon) y
  registro de `term_emu`, `vnc`, `window_layout` y `windows`.

#### Menús contextuales y atajos de teclado (frontend nativo)

- **Clic derecho**: abre menús contextuales con las mismas acciones y confirmaciones
  que los botones visibles. Cada acción destructiva sigue pasando por `ConfirmAction` y
  `ConfirmDialog` (`Supr` muestra el atajo en la fila).
  - **Topología**: nodo (inspeccionar, color e icono; en VM iniciar/detener/forzar,
    serial, VNC, instantáneas, ISO; en router netns terminal y configuración; eliminar
    nodo), cable
    (desconectar con confirmación) y lienzo vacío (nuevo nodo, bridge, veth, VLAN y
    centrar).
  - **Bajo el capó**: VM, bridge, interfaz (aplicar/quitar master y eliminar veth/VLAN)
    y fondo (crear bridge/veth/VLAN, centrar y restablecer disposición).
  - **Máquinas**: tarjeta de VM (arrancar/detener/forzar, consola serial, VNC,
    instantáneas, cambiar ISO, carpetas compartidas y eliminar con confirmación).
  - **Red**: fila de bridge (eliminar) y de interfaz (aplicar/quitar master y eliminar
    veth/VLAN); loopback no ofrece acciones destructivas.
  - **Recursos**: tarjetas y nodos del árbol (abrir carpeta, descargar, acciones de
    ISO/disco/topología, abrir en el gestor, renombrar con `F2`, mover/copiar y eliminar
    con confirmación); las carpetas base `isos/`, `discos/` y `topologias/` quedan
    protegidas y el menú solo informa de ello.
- **Atajos globales** (`SHORTCUTS` en `app/shell.rs`, única fuente para el manejador y
  el diálogo «Atajos de teclado»): `Ctrl+H` Inicio, `Ctrl+N` nuevo laboratorio,
  `Ctrl+B`/`Ctrl+I`/`Ctrl+J` explorador/inspector/cajón, `Ctrl+F1` ribbon, `Ctrl+,`
  Ajustes, `Ctrl+R` Recursos, `Ctrl+F` enfocar búsqueda de Recursos o Inicio,
  `Ctrl+RePág`/`Ctrl+AvPág` documento anterior/siguiente, `Ctrl+1..5` documento directo,
  `F5`/`Shift+F5` iniciar/detener todas las VMs, `Ctrl++`/`Ctrl+-`/`Ctrl+0` zoom del
  lienzo activo, `Supr` eliminar la selección con confirmación, `F2` renombrar recurso,
  `Ctrl+Mayús+T` siguiente tema y `Esc` cancelar cableado, cerrar un menú/diálogo o
  deseleccionar. Los atajos no se disparan mientras se escribe en un campo, terminal o
  hay un diálogo/menú abierto.

#### Temas y apariencia

- Temas integrados: **Oscuro (Office 2013)** por defecto, **Claro (Office 2013)**,
  **Sistema** (alterna claro/oscuro siguiendo `egui::Context::system_theme()`),
  **Alto contraste** y **Alto contraste oscuro**.
- Toda la interfaz nativa (shell, vistas, diálogos, lienzos, consola y barra de estado)
  lee los colores de `palette()`; no hay literales de color fuera de `app/theme.rs`
  salvo en el emulador VNC/terminal y los preajustes de nodos.
- La **barra superior** (cabecera, pestañas, ribbon y pestañas de documento) y la
  **barra de estado inferior** usan `header_fill`, `header_dark`, `header_text`,
  `ribbon_fill`, `menu_fill` y `status_fill`, que cambian con cada tema: los temas
  claros y el alto contraste claro usan superficies claras con texto oscuro, mientras
  el oscuro y el alto contraste oscuro mantienen superficies oscuras y texto claro.
- **Acento**: color `#RRGGBB` que sobrescribe `palette.accent`; vacío usa el acento
  propio del tema. Se edita en Ajustes → Apariencia con selector de color, preajustes
  y botón «Usar acento del tema».
- **Acceso**: Ajustes → Apariencia (selector, vista previa y diagnóstico de temas
  personalizados), menú **Ver → Tema**, selector rápido en la barra de estado y atajo
  `Ctrl+Mayús+T` (siguiente tema del catálogo).
- **Persistencia**: el cambio se aplica al instante y se guarda con un pequeño
  debounce en `<home>/settings.json` vía `POST /api/settings` (`theme`, `accent`); al
  cerrar la ventana se guarda de forma síncrona si quedaba algún cambio pendiente.
- **Temas personalizados**: archivos JSON en `<home>/temas/*.json` con `id`, `name`,
  `dark` o `base` (`dark`/`light`/`contrast`/`contrast-dark`) y `colors` con overrides
  de la paleta. Los archivos inválidos o con `id` duplicado no rompen la UI y se
  listan como avisos en Ajustes.

#### Explorador de recursos (`views/resources.rs` y `dialogs/resources.rs`)

- Biblioteca única `<home>/recursos` con tres carpetas base protegidas:
  `isos/`, `discos/` y `topologias/`. Todas las peticiones pasan por
  `client.rs`; ninguna vista hace HTTP ni E/S bloqueante.
- Mientras la vista activa es **Recursos** (igual que en **Ajustes** y **Plugins**),
  la shell oculta los paneles laterales del laboratorio (explorador izquierdo e
  inspector derecho) para que el árbol de carpetas quede pegado al borde izquierdo y
  el panel de detalles al borde derecho.
- El ribbon muestra una pestaña contextual **Recursos** (en lugar de las pestañas
  del laboratorio) con tres grupos:
  - **Navegación**: subir a la carpeta superior, migas desplazables desde
    «Biblioteca» y botón de actualizar (con indicador de carga).
  - **Biblioteca**: nueva carpeta, subir archivo y exportar el laboratorio activo.
  - **Filtrado**: búsqueda por nombre o ruta, selector de orden
    (Nombre/Tamaño/Modificado) y sentido ascendente/descendente.
- El área central queda despejada: en lugar de una lista/tabla muestra una
  cuadrícula responsive de tarjetas calculada según el ancho disponible (mínimo
  118 px, máximo 190 px). Cada tarjeta tiene icono grande centrado (carpeta,
  ISO, disco qcow2/img, topología o archivo) y nombre debajo, con estados de
  hover, selección y tooltip. Un clic selecciona la entrada para el panel de
  detalles; doble clic en carpeta navega a ella; el clic derecho abre el menú
  contextual de la tarjeta o del nodo del árbol.
- Panel derecho de detalles con tipo, tamaño, fechas, ruta, ubicación absoluta y
  acciones contextuales: descargar; abrir en el gestor del sistema (`xdg-open` en
  segundo plano); renombrar, mover, copiar y eliminar (con confirmación) salvo en
  carpetas base; asignar ISO a una VM o crear una VM precargada con ISO/qcow2;
  instalar disco qcow2 en una VM detenida; importar una topología JSON como
  laboratorio nuevo.
- Arrastrar y soltar archivos sobre la vista sube cada archivo a la carpeta
  actual en segundo plano (sin sobrescribir). Acceso desde pestaña de documento
  Recursos, ribbon Inicio (grupos Biblioteca y Espacio de trabajo), menú
  Archivo → Recursos `Ctrl+R` y botón Inicio.
- Estados explícitos de carga, error con reintento y carpeta vacía/búsqueda sin
  resultados. Los toasts de las acciones refrescan listado y árbol.
- Rutas por defecto: exportar el lab activo a `topologias/<nombre>.json` y
  descargar a `<home>/descargas/<nombre>`.
- **Ajustes** y **Plugins** son vistas temporales con la misma adaptación al contexto:
  ocultan los paneles laterales del laboratorio, muestran una pestaña contextual
  propia en el ribbon (Ajustes: apariencia, preflight y navegación; Plugins: refresco
  de plugins/ejecuciones y navegación) y en la barra de documentos dejan solo su
  pestaña activa junto a «Volver al espacio de trabajo».

#### Ventanas de consola serial y VNC (`windows.rs`, `window_layout.rs`)

- **Todas las VMs del laboratorio** (incluidos routers y switches virtualizados, que son
  VMs en `lab_state.vms`) pueden abrir su consola serial y, si tienen salida VNC, su
  pantalla en ventanas independientes. Se abre desde el menú **Ventanas** de la cabecera
  (submenú por equipo, «Abrir todas las consolas seriales en marcha» y «Abrir todas las
  pantallas VNC en marcha»), desde el grupo **Ventanas** del ribbon **Vista** o desde los
  botones de Máquinas, Bajo el capó y Topología. Cada tipo/equipo tiene una sola ventana
  (`serial:<lab>/<vm>` o `vnc:<lab>/<vm>`); volver a abrirla la enfoca.
- **Modo configurable y persistente**: *Flotantes integradas* usa `egui::Window` dentro
  de la app; *Ventanas nativas del SO* usa viewports inmediatos de egui/eframe con
  `ViewportBuilder` y `ViewportCommand::Focus`. El modo se elige en el menú Ventanas o
  con el botón «Integradas/Nativas SO» del ribbon Vista y se guarda en
  `<home>/native-windows.json`.
- **Disposición**: el menú ofrece las plantillas Mosaico (cuadrícula), Columnas, Filas y
  Cascada, además de **Guardar disposición actual**, **Aplicar disposición guardada** y
  **Restablecer en cascada**. Las geometrías se ajustan al área de la app (modo flotante)
  o al monitor (modo nativo), se guardan por ventana y se aplican al reabrir; los cambios
  durante arrastre/redimensionado se persisten de forma atómica (tmp + rename) con espera
  limitada y se vuelcan al cerrar ventanas o la aplicación. Un archivo ausente o dañado
  vuelve a los valores por defecto sin romper el arranque.
- **Aislamiento del cajón**: el cajón inferior (pestaña Terminal) solo muestra los shells
  del laboratorio, del host (con confirmación explícita) y de routers netns; ya no
  incrusta serial ni VNC. Al cambiar de laboratorio, retirar el lab actual o cerrar la
  app se cierran todas las ventanas y se envía `Close` a sus sesiones WebSocket.
- Las plantillas, el ajuste al espacio, la persistencia y las claves de ventana tienen
  tests unitarios en `window_layout.rs` y `windows.rs`.

#### Alcance y limitaciones

- Cubre la paridad funcional: labs, topología lógica, «Bajo el capó», VMs/snapshots, red
  L2, VNC nativo, terminal VT/ANSI, subida de ISOs, descarga/subida de discos con
  ventanas nativas de selección de archivos, auditoría, plugins y ajustes/preflight.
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
  binario; si se edita algún asset de la UI web legacy hay que recompilar y reiniciar el
  backend para servirlos.

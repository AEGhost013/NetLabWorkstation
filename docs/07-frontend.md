# Frontend nativo (`src/native/`)

El binario incluye el frontend de escritorio en Rust con **egui/eframe 0.38**
(`glow`, X11 y Wayland; sin wgpu). Es la única interfaz y consume la API
REST/WebSocket local con el token de `<home>/session.token`.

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
  apaga el servidor ordenadamente y llama a `shutdown_all`; si el backend no llega a
  estar listo o el puerto está ocupado, también se apaga y se limpia sin dejar procesos
  ni laboratorios restaurados a medias, mostrando un error en español.
- La sesión se renueva al recibir 401 releyendo el archivo de token y reintentando una
  vez (rotación por inactividad).
- **Pantalla de carga**: la ventana se abre de inmediato con el tema/acento leído de
  `settings.json` y un hilo de arranque propio (`boot.rs`) ejecuta los pasos reales:
  preflight del entorno, conexión a un `serve` existente o inicio del backend embebido,
  autenticación del token y carga inicial de laboratorios. Cada paso muestra su estado
  y detalle; al terminar hay un fundido breve hacia la interfaz. Si un paso falla o
  expira (preflight obligatorio, backend que no responde, token inválido, etc.) la
  misma pantalla muestra el motivo y los botones **Reintentar**, **Ver diagnóstico
  preflight** y **Cerrar**, sin dejar el spinner indefinido.

### Estructura

- `api.rs`: reexportación fina de `crate::client`; helpers tipados bloqueantes para
  labs, VMs, snapshots, red, nodos/cables, router, layout, plugins, ajustes, preflight,
  export/import y `ws_url`.
- `boot.rs`: tipos de la pantalla de carga (`BootUi`, pasos y eventos) y el hilo de
  arranque que mantiene el backend embebido hasta el cierre ordenado.
- `app/`:
  - `mod.rs`: reexporta los tipos y helpers de estado, formato y tema.
  - `state.rs`: `NativeApp`, `View` (Inicio, documentos, Recursos y destinos temporales),
    pestañas de ribbon/cajón (incluida **Presupuesto**), visibilidad de paneles, `Msg`,
    formularios (incluidos el editor del plano realista, la ruta de cable y la
    exportación del presupuesto), confirmaciones, sesión de terminal del cajón,
    ventanas abiertas de consola serial/VNC y preferencias de ventana; canal `mpsc`
    para resultados de tareas en hilos.
  - `tasks.rs`: lanzamiento de tareas en segundo plano y polling del estado cada 2 s,
    labs cada 5 s, jobs de plugins cada 1,2 s en la vista Plugins, refresco de
    listado/árbol de la biblioteca de recursos y acciones masivas sobre VMs con las
    operaciones existentes.
  - `update.rs`: manejo de mensajes, selección explícita de laboratorio, toasts,
    confirmaciones y ejecución de acciones destructivas.
  - `format.rs`: etiquetas de estado/tipo/backend, tamaños, rutas, horas y recorte de
    etiquetas largas.
  - `terminology.rs`: tarjetas del selector de tipo de laboratorio
    (`high_level`, `low_level`, `realistic`), etiquetas y capacidades por tipo
    (`LabCapabilities`: equipos comerciales, primitivas Linux y herramientas
    realistas de plano 2D/cables/costos) usadas por bienvenida,
    explorador, inspector, ribón, lienzo y diálogos.
  - `help.rs`: ayuda contextual y modo «¿Qué es esto?». Mantiene en memoria temporal
    de egui el aviso de hover, el estado del modo y el popup pendiente; registra
    descripciones breves y explicaciones detalladas para botones/paneles, intercepta
    clics en modo ayuda (incluido el lienzo) y construye el botón `(i)` de las fichas
    de cable.
  - `manual.rs`: manual de usuario integrado en el binario con `include_str!` de
    `README.md` y los documentos de `docs/`, índice lateral filtrable y visor Markdown
    ligero (títulos, listas, tablas, citas, separadores, código y formato inline).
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
    módulos de presentación de cada zona de la shell; Inicio consume la lista real de
    laboratorios con desplazamiento vertical y muestra la salud del entorno en una
    grilla de dos columnas con insignias explícitas `OK`/`WARN`/`FALLO`, y el Workspace
    solo inventaría el laboratorio seleccionado. El explorador incluye el botón
    «Cambiar» para volver a Inicio y el inspector ofrece un único botón
    «← Resumen del lab» cuando hay nodo o cable seleccionado. Las tarjetas
    de Inicio y la barra de estado muestran una insignia con el tipo del laboratorio y
    adaptan el inventario y los títulos («Equipos»/«Puertos»/«Enlaces» en alto nivel;
    «Recursos Linux»/«Interfaces»/«Veth y enlaces» y VMs QEMU, bridges, netns en bajo
    nivel). La barra de estado reserva ancho fijo a la derecha (tema, zoom,
    versión y carpeta) y trunca la ayuda contextual con elipsis junto a `INFO`;
    el zoom activo (`-`, porcentaje clicable con presets 25–200 % y entrada
    exacta 25–400 %, `+`, ajustar) es único y se retiró de ribbon/plano. El
    resumen del inspector (sin nodo seleccionado) muestra el nombre y la
    insignia del modo y cambia según la pestaña central activa: en Topología/Inicio
    ofrece tres mini-bloques (VMs, bridges e interfaces) con listas planas de ancho
    completo para equipos (LED de estado, icono, nombre y tipo/subtipo) y enlaces
    (icono, `Nodo:puerto <-> Nodo:puerto` y estado `UP`/`OFF` o aviso vacío); en
    Máquinas muestra VMs activas, vCPUs totales y RAM asignada con tarjetas por VM
    (estado, RAM, vCPU y disco qcow2); en Red resume bridges activos, interfaces UP y
    tráfico total, con RX/TX por interfaz. La selección directa de un nodo o cable
    mantiene el inspector del elemento.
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
  el icono y el color elegidos. La terminología del lienzo, leyenda, menús y vacíos se
  adapta al tipo de laboratorio; en alto nivel «Bajo el capó» queda como inspección
  técnica secundaria en Diagnóstico y el cajón. En un laboratorio realista,
  `view_topology` delega en `views/realistic.rs`: plano 2D editable (cables con curvas
  Bézier cúbicas ancladas a los puertos exactos y puntos de ruta arrastrables, con doble
  clic para insertar y clic derecho para eliminar) y visor 3D
  conmutable (`2D | 3D`) con cámara orbital (arrastre derecho), paneo (botón
  central o `Mayús`+derecho), zoom de rueda compartido con el 2D, botones
  **Isométrica**/**Superior**/**Frontal**/**Centrar** y picking de equipos/cables
  sincronizado con el inspector. El ribbon de Topología actúa como barra
  unificada de herramientas (`Seleccionar/Mover`, `Dibujar cable`, `Dibujar
  pared`, `Colocar puerta/paso`, `Dibujar bandeja`, `Dibujar interferencia EMI`,
  `Dibujar línea eléctrica`, catálogo y editor de plano) con atajos `V`, `C`,
  `W`, `D`, `B`, `E`, `L`; arrastrar en el lienzo dibuja el elemento activo. El
  inspector del cable muestra ficha, estado físico (`Correcto`/`Degradado`/
  `Caído`), alertas, qdisc `netem` observado/error, y el inspector de nodo incluye
  un selector de conector físico por puerto (`set_port_connector`). El documento
  **Presupuesto** (no una pestaña del cajón) muestra el desglose completo con
  desperdicio configurable, margen comercial, edición rápida de costos y
  exportación CSV/JSON/Markdown.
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
  acciones), `realistic.rs` (plano 2D y visor 3D orbital con picking, inspector de
  cable y presupuesto), `settings.rs` (preflight y datos de ajustes) y `views/mod.rs`
  (helper de estado de carga compartido).
- `scene3d.rs`: módulo puro del visor 3D realista con `Vec3`, `Camera3D` y presets,
  proyección perspectiva, picking rayo-caja/rayo-segmento, generación de quads de
  cajas/prismas y escena (`Scene3D`) con suelo/rejilla, paredes con huecos de
  puertas, bandejas, líneas eléctricas, zonas EMI, equipos con estado y cables con
  subidas verticales. No accede a HTTP ni a egui salvo `Pos2`/`Rect`.
- `dialogs/`: `lab.rs` (alta de laboratorio con selector en tarjetas de los tres tipos,
  explicando diferencias y terminología antes de crear), `vm.rs` (VM, instantáneas, ISO,
  configuración de recursos RAM/vCPU/disco con ampliación de disco y
  carpetas compartidas virtio-9p; los formularios validan en tiempo real con
  `crate::validate` y muestran el motivo concreto (nombres de lab/VM/nodo/instantánea);
  los toasts de error permanecen más tiempo que los informativos; el alta de VM y el diálogo «Carpetas compartidas…»
  comparten un editor con nombre, ruta del host o desplegable de la biblioteca,
  casilla «Solo lectura» y el comando `mount -t 9p` listo para copiar; los
  campos de ISO e imagen qcow2, la edición de ISO y la subida/descarga de discos en
  `views/machines.rs` usan el selector nativo «Examinar…» o de carpetas),
  `node.rs` (nodo lógico y router netns; en bajo nivel los tipos y subtipos se
  presentan como VM QEMU, bridge Linux, router netns y uplink, sin capa comercial),
  `network.rs` (uplink y primitivas L2),
  `topology.rs` (instantáneas de topología: guardar y restaurar como lab nuevo),
  `resources.rs` (nueva carpeta, renombrar, mover/copiar, subir con selector nativo de
  archivo, descargar con selector nativo de guardado, exportar lab, importar topología,
  asignar ISO/instalar disco en VM y abrir en gestor del sistema),
  `realistic.rs` (catálogo comparativo de cables, editor de escala/sala/paredes/bandejas/
  líneas eléctricas/EMI/costos/mano de obra/descuento/impuestos del plano con
  deshacer/rehacer y confirmación para forzar errores, editor de medio/medio
  personalizado/ruta automática/holgura de un cable y exportación/importación de
  planos SVG/JSON y exportación del presupuesto CSV/JSON/Markdown a la biblioteca),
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
  caracteres. El pegado funciona con Ctrl+V, Ctrl+Shift+V, el botón «Pegar» y el
  menú contextual (la petición de pegado pendiente se consume aunque el foco de
  teclado llegue en el frame siguiente); `eframe` se compila con la feature
  `clipboard` para leer y escribir el portapapeles del sistema (X11/Wayland).
  La rejilla se adapta al ancho y alto de
  la ventana o del cajón: recalcula columnas y filas, conserva el contenido al
  cambiar de tamaño y avisa al PTY del shell (lab, router y host) para aplicar el
  nuevo `winsize`. La sesión toma el foco al abrirse y al pulsar un botón rápido
  (Ctrl+C/D/L, Tab y Esc) vuelve a enfocar la pantalla; hacer clic en ella también
  la enfoca.
- `vnc.rs`: cliente RFB 3.8 mínimo sobre el WebSocket `/ws/labs/{id}/vms/{name}/vnc`
  con codificación `Raw`, formato de píxel BGRX de 32 bits y textura egui
  (`connect_vnc`/`draw_vnc_session`); reenvía ratón (botones, rueda) y teclado (keysyms
  X11, modificadores y pegado).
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
    instantáneas, configuración de RAM/vCPU/disco con la VM detenida, cambiar ISO,
    carpetas compartidas y eliminar con confirmación).
  - **Red**: fila de bridge (eliminar) y de interfaz (aplicar/quitar master y eliminar
    veth/VLAN); loopback no ofrece acciones destructivas.
  - **Recursos**: tarjetas y nodos del árbol (abrir carpeta, descargar, acciones de
    ISO/disco/topología, abrir en el gestor, renombrar con `F2`, mover/copiar y eliminar
    con confirmación); las carpetas base `isos/`, `discos/`, `topologias/`, `planos/` y
    `presupuestos/` quedan protegidas y el menú solo informa de ello.
- **Atajos globales** (`SHORTCUTS` en `app/shell.rs`, única fuente para el manejador y
  el diálogo «Atajos de teclado»): `Ctrl+H` Inicio, `Ctrl+N` nuevo laboratorio,
  `Ctrl+B`/`Ctrl+I`/`Ctrl+J` explorador/inspector/cajón, `Ctrl+F1` ribbon, `Ctrl+,`
  Ajustes, `Ctrl+R` Recursos, `Ctrl+F` enfocar búsqueda de Recursos o Inicio,
  `Ctrl+RePág`/`Ctrl+AvPág` documento anterior/siguiente, `Ctrl+1..5` documento directo,
  `F5`/`Shift+F5` iniciar/detener todas las VMs, `Ctrl++`/`Ctrl+-`/`Ctrl+0` zoom del
  lienzo activo, `V`/`C`/`W`/`D`/`B`/`E`/`L` herramientas del plano realista,
  `Supr` eliminar la selección con confirmación, `F2` renombrar recurso,
  `Ctrl+Mayús+T` siguiente tema, `Shift+F1` activar/desactivar el modo «¿Qué es esto?»
  y `Esc` cancelar cableado, salir del modo ayuda, cerrar un menú/diálogo o
  deseleccionar. Los atajos no se disparan mientras se escribe en un campo, terminal o
  hay un diálogo/menú abierto.

#### Temas y apariencia

- Temas integrados: **Oscuro (Tema Flat)** por defecto, **Claro (Tema Flat)**,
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
- **Estilo Flat y «Acerca de»**: radios de esquina de 0–2 px, jerarquía tonal plana
  por zonas, barra de menús continua sin bordes de botón y diálogos movibles
  (`movable(true)`/`collapsible(false)`). La barra de estado muestra solo la versión
  (`v2.0.0`) y el diálogo **Ayuda → Acerca de** incluye el logotipo vectorial, la versión,
  una descripción breve y el autor (`andyequinteroo@gmail.com`).

#### Explorador de recursos (`views/resources.rs` y `dialogs/resources.rs`)

- Biblioteca única `<home>/recursos` con cinco carpetas base protegidas:
  `isos/`, `discos/`, `topologias/`, `planos/` y `presupuestos/`. Todas las peticiones pasan por
  `client.rs`; ninguna vista hace HTTP ni E/S bloqueante. Los archivos `.csv`, `.md` y
  los `.json` dentro de `presupuestos/` se muestran como `Budget` («Presupuesto»), y
  los `.svg` o `.json` dentro de `planos/` como `Plan` («Plano»).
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
  limitada y se vuelcan al cerrar ventanas o la aplicación. La última geometría usada
  tiene prioridad sobre una disposición guardada antigua, y recuperar el foco de una
  ventana de consola mantiene el foco de teclado en su terminal. Un archivo ausente o
  dañado vuelve a los valores por defecto sin romper el arranque.
- **Aislamiento del cajón**: el cajón inferior (pestaña Terminal) solo muestra los shells
  del laboratorio, del host (con confirmación explícita) y de routers netns; ya no
  incrusta serial ni VNC. Al cambiar de laboratorio, retirar el lab actual o cerrar la
  app se cierran todas las ventanas y se envía `Close` a sus sesiones WebSocket.
- Las plantillas, el ajuste al espacio, la persistencia y las claves de ventana tienen
  tests unitarios en `window_layout.rs` y `windows.rs`.

#### Ayuda contextual, manual integrado y fichas de cables

- **Ayuda contextual**: `NativeApp::status_hint` se limpia al inicio de cada frame y
  recoge el aviso breve del control bajo el cursor; la barra de estado lo trunca con
  elipsis junto al icono `INFO` (con el texto completo al pasar el ratón). Ribbon,
  cabecera, menús, explorador, inspector, controles del lienzo (topología lógica, plano
  2D y visor 3D realista) y botones de catálogo registran su descripción.
  La insignia del tipo de laboratorio en la barra de estado separa icono y etiqueta
  usando un glifo Phosphor válido (sin el glifo roto `▯`).
- **Modo «¿Qué es esto?» (`Shift+F1` o Ayuda → ¿Qué es esto?)**: cambia el cursor a
  `Help`, muestra en la barra de estado el aviso «Modo ¿Qué es esto?: haz clic en un
  botón o panel para ver su descripción (Esc para salir)», intercepta el siguiente clic
  sobre un control o el lienzo sin ejecutar su acción, abre una `egui::Window` movible
  con la explicación detallada y desactiva el modo. `Esc` sale del modo; los menús
  contextuales y los botones deshabilitados no se interceptan.
- **Manual de usuario** (Ayuda → Manual de usuario): ventana movible y redimensionable
  con índice lateral filtrable y visor Markdown limpio; los documentos (`README.md`,
  `docs/README.md`, `docs/01`–`12`, `plan-reorganizacion.md` y `roadmap.md`) se
  incrustan en el binario con `include_str!`, sin dependencia adicional ni acceso a
  disco en tiempo de ejecución.
- **Fichas técnicas de cables**: botón `(i)` (`egui_phosphor::regular::INFO`) junto a
  cada medio en el catálogo comparativo, en el selector de medio/ruta, en el inspector
  del cable realista y en el inspector de cables de los laboratorios de alto/bajo nivel.
  Abre una ventana con datos de velocidad, alcance, EMI y conector, y dos bloques
  separados: **En el simulador** (`CableSpec::simulator`) y **En la vida real**
  (`CableSpec::real_world`).

#### Alcance y limitaciones

- Cubre la paridad funcional: labs, topología lógica, «Bajo el capó», VMs/snapshots, red
  L2, VNC nativo, terminal VT/ANSI, subida de ISOs, descarga/subida de discos con
  ventanas nativas de selección de archivos, auditoría, plugins y ajustes/preflight.
- El visor 3D realista es un pintor de primitivas sin sombras, texturas ni mallas
  complejas (suficiente para plano, paredes, equipos, zonas y cables con picking); no
  sustituye al editor 2D, que sigue siendo la vía para dibujar y mover elementos.
- El emulador de terminal es deliberadamente mínimo: cubre shell, editores y programas
  con colores/cursor/pantalla alternativa, redimensiona la rejilla y el PTY al tamaño de
  la ventana, pero no implementa todos los modos DEC/xterm (ratón en la aplicación,
  reflow de líneas al redimensionar, etc.).
- VNC usa `Raw` sin compresión y sin autenticación RFB (el socket de QEMU es local y va
  tras el WebSocket autenticado del backend); no hay escalado remoto ni portapapeles
  bidireccional. La subida de ISOs/discos y la descarga no muestran barra de progreso:
  se ejecutan en hilo y avisan con toast al terminar.
- Los textos y errores están en español y las acciones destructivas piden confirmación
  explícita (borrar lab/VM/nodo/bridge/veth/cable, restaurar/borrar snapshots).
- Los terminales usan la API `/ws/...` con `?token=`; el shell del host solo se ofrece
  tras marcar la casilla de confirmación, y el backend sigue validando `confirm=host`.
- No sustituye al backend en ejecución: si se edita código nativo hay que recompilar el
  binario y reiniciar la instancia.

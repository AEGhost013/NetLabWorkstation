# AGENTS.md — guía para agentes de código

Este archivo describe cómo trabajar en **NetLab Workstation** sin romper el
aislamiento de red, el estado del usuario ni los tests. Aplica a cualquier
agente (OpenCode, Codex, Claude Code, Copilot, Cursor, etc.). Si una
instrucción del usuario contradice este documento, gana el usuario; si algo no
está claro, pregunta antes de ejecutar acciones destructivas.

## Qué es el proyecto

Aplicación local para crear **laboratorios de red aislados**: cada laboratorio
es un proceso supervisor dentro de `unshare -Urnm` (user + mount + net
namespace) que crea bridges, veth, VLAN y taps, y lanza VMs **QEMU/KVM
directamente** (sin libvirt). El backend es Rust/Axum y la interfaz es el
**frontend nativo de escritorio** en Rust con egui/eframe (`gui`), que consume
la API local. Escucha **solo en `127.0.0.1:8787`**.

No hay Node/React ni interfaz web: toda la UI vive en `src/native/` y el
backend sirve únicamente la API REST/WebSocket local.

## Mapa del código

| Ruta | Responsabilidad |
|---|---|
| `src/main.rs` | CLI (`serve`, `preflight`, `mcp`, `supervisor`, `uplink-helper`, `dhcp-client`), arranque y tracing |
| `src/server.rs` | Axum, rutas REST, WebSockets, auth/CSRF y cabeceras de seguridad |
| `src/mcp/` | Servidor MCP por stdio (JSON-RPC) en `mod.rs`; catálogo y despacho de herramientas por dominio en `tools/` (`labs`, `l2`, `vms`, `logical`, `plugins`, `system`) |
| `src/client.rs` | Cliente HTTP local compartido (token, reintento 401, `send`/`request`, subida/descarga en streaming y operaciones de la biblioteca de recursos), reexportado por el frontend nativo |
| `src/resources.rs` | Biblioteca local de recursos (`<home>/recursos` con `isos/`, `discos/`, `topologias/`, `planos/` y `presupuestos/`): sandbox de rutas, validación, listado, árbol de carpetas, crear/renombrar/mover/copiar/eliminar, exportar JSON/topologías/planos SVG y texto (CSV/Markdown) con tests unitarios |
| `src/realistic.rs` | Datos puros del laboratorio realista: catálogo de cables/medios y medios personalizados, perfiles de equipo, geometría y validación del plano (longitud, paredes con grosor/altura, bandejas, línea eléctrica, curvatura, EMI, conectores/velocidad, distancia), evaluación física `Ok`/`Degraded`/`Down` con penalizaciones `netem`, ruta automática A*, generación SVG, presupuesto (BOM) con desperdicio/margen y exportadores CSV/JSON/Markdown con tests unitarios |
| `src/native/scene3d.rs` | Matemática pura del visor 3D realista: cámara orbital y presets, proyección perspectiva, picking por rayo sobre equipos/cables, primitivas de cajas/prismas y escena 3D (suelo, paredes con huecos de puertas, bandejas, líneas eléctricas, zonas EMI, equipos y cables con subidas verticales) con tests unitarios |
| `src/validate.rs` | Validadores compartidos de ids, componentes de ruta, nombres de VM/nodo/interfaz/instantánea y archivos de subida |
| `src/native/` | **Frontend principal y mantenido** egui/eframe (`gui`); estructura detallada abajo |
| `src/auth.rs` | Token de sesión, caducidad por inactividad y rotación |
| `src/manager.rs` | Ciclo de vida de labs, autoguardado/restauración (`labs/<id>/lab.json`), RPC al supervisor, ajustes/ISOs, topologías, uplink |
| `src/supervisor/` | Netns, L2 (`l2.rs`), VMs/QEMU (`vms.rs`, `qemu.rs`), serial y terminales (`terminal.rs`), nodos lógicos/cables (`logical.rs` y cálculos puros en `logical_model.rs`), routers netns (`routers.rs`), uplink (`uplink.rs`) y helpers (`netns.rs`); `mod.rs` concentra arranque, RPC y estado |
| `src/uplink.rs` | Helper root (vía `sudo -n`) para uplink NAT o puente L2 (veth/macvlan), prefijo configurable, servidor DHCP dnsmasq, NAT y limpieza |
| `src/dhcp.rs` | Cliente DHCPv4 mínimo (DISCOVER/OFFER/REQUEST/ACK y renovación) ejecutado dentro del router netns para el uplink |
| `src/settings.rs` | Ajustes persistentes (`<home>/settings.json`): `iso_dir`, ISOs recientes, `theme` y `accent` |
| `src/pty.rs` | PTY para shell del laboratorio y del host |
| `src/protocol.rs` | Tipos compartidos backend ↔ supervisor ↔ UI |
| `src/preflight.rs` | Comprobaciones del entorno (unshare, KVM, módulos, QEMU...) |
| `src/plugins.rs` | Descubrimiento, validación y ejecución de plugins de integración |
| `assets/netlab-workstation.svg` | Icono de la aplicación usado por el instalador y el menú del escritorio |
| `tests/common/mod.rs` | Helpers compartidos de las pruebas E2E (servidor real, HTTP crudo, token, `Server`) |
| `tests/*.rs` | Tests E2E por dominio (`auth`, `topology`, `vms`, `uplink`, `plugins`, `mcp`, `resources`, `realistic`) con labs descartables |
| `plugins/wireshark/` | Plugin de referencia (captura en el netns) |
| `install.sh` | Instalación como servicio systemd, usuario `netlab` y sudoers |
| `docs/` | Detalle por subsistema (`README.md` raíz es la guía rápida; índice en `docs/README.md`) |

Estructura del frontend nativo (`src/native/`):

- `mod.rs`: lanza la ventana nativa y delega el arranque en `boot.rs`; registra `term_emu`, `vnc`, `window_layout`, `windows` y submódulos.
- `boot.rs`: hilo/runtime de arranque (preflight, backend embebido o conexión a `serve`, autenticación y carga inicial) con eventos para la pantalla de carga.
- `api.rs`: **solo** reexporta `crate::client` y helpers tipados; no dupliques aquí HTTP, token ni validaciones.
- `app/`: `mod.rs` (reexportaciones), `state.rs` (`NativeApp`, navegación, paneles, formularios, sesión y ventanas abiertas),
  `tasks.rs` (hilos, polling y acciones masivas existentes), `update.rs` (mensajes y selección de lab),
  `format.rs` (etiquetas/tamaños/rutas), `terminology.rs` (tarjetas, capacidades y textos por tipo de laboratorio),
  `help.rs` (ayuda contextual, modo «¿Qué es esto?» y botón `(i)` de fichas de cable),
  `manual.rs` (manual integrado y renderizador Markdown ligero),
  `files.rs` (botones «Examinar…» con ventanas nativas `rfd`),
  `theme.rs` (paleta, tokens de espaciado,
  estilos, botones Office 2013 y filas de menú contextual), `ui.rs` (bucle eframe y toasts) y
  `shell.rs` (composición de la cabecera azul, paneles y mapa `SHORTCUTS` de atajos y su ayuda). La presentación se divide en
  `menu_bar.rs` (barra de título y menús Archivo/Ventanas/Ayuda), `ribbon.rs` (pestañas del
  ribbon, cuerpo de grupos y pestañas de documento), `welcome.rs`, `explorer.rs`,
  `inspector.rs`, `bottom_drawer.rs` y `status_bar.rs`.
- `views/`: un archivo por vista registrado en `mod.rs` — `hood.rs` («Bajo el capó»),
  `machines.rs`, `network.rs`, `terminal.rs` (solo shells del cajón), `audit.rs`, `plugins.rs`, `resources.rs`
  (explorador clásico de la biblioteca), `realistic.rs` (plano 2D y visor 3D conmutable, inspector de cable y panel de presupuesto) y `settings.rs`.
- `dialogs/`: un archivo por familia (`lab.rs`, `vm.rs`, `node.rs`, `network.rs`,
  `topology.rs`, `resources.rs`, `realistic.rs` con catálogo/editor de plano/ruta/exportación de presupuesto,
  `confirm.rs`) y `forms.rs` con builders puros y sus tests.
- `topology.rs`: lienzo lógico interactivo; `scene3d.rs`: cámara orbital, proyección,
  picking y geometría 3D pura del plano realista; `terminal.rs`: WebSocket/PTY, teclado y dibujo
  reutilizable de sesiones seriales; `term_emu.rs`: emulador VT/ANSI mínimo; `vnc.rs`:
  cliente RFB/VNC nativo y dibujo reutilizable; `window_layout.rs`: plantillas,
  geometrías y persistencia `<home>/native-windows.json`; `windows.rs`: ventanas
  flotantes integradas o nativas del SO para serial/VNC de todas las VMs (routers y
  switches virtualizados incluidos).

## Estructura y cómo mantenerla

Objetivo: que el código siga siendo navegable y que cada cambio vaya al módulo
que ya tiene esa responsabilidad. No rehagas la estructura para una mejora
pequeña ni cambies contratos (API REST/WebSocket, `lab.json` v2, sockets,
protocolo supervisor o subcomandos) al reorganizar.

- **Un solo crate y un solo binario** (`netlab-workstation`) con el frontend
  nativo compilado dentro y subcomandos. No introduzcas Node/React, interfaz
  web, pasos de build de frontend, un workspace de Cargo ni daemons externos
  (Docker/Podman/libvirt).
- **Backend ya dividido por dominio**: `supervisor/` (L2, VMs/QEMU, lógica,
  routers, uplink, netns, terminal y pruebas), `mcp/` + `mcp/tools/` por dominio,
  `validate.rs` como única fuente de validadores, `client.rs` como único cliente
  HTTP con token y `supervisor/logical_model.rs` para cálculos puros. Añade
  lógica nueva en el submódulo correspondiente; no crees copias locales de
  validadores ni otro cliente HTTP.
- **`server.rs`, `manager.rs` y `plugins.rs`** se mantienen como módulos únicos
  cohesivos por decisión actual (no están «a medio dividir»). Si crecen, extrae
  helpers puros o submódulos con responsabilidad clara sin cambiar sus
  contratos; no los trocees solo por número de líneas.
- **Frontend nativo modular**: una vista nueva va en `src/native/views/<vista>.rs`
  registrada en `views/mod.rs` y enrutada desde `app/ui.rs`; un diálogo nuevo va
  en `dialogs/` y sus cálculos puros/pruebas en `forms.rs` o en un submódulo;
  el estado y los mensajes van en `app/state.rs`/`app/update.rs`; el repintado y
  la navegación en `app/ui.rs`; el acceso a la API en `client.rs`/`api.rs`.
  No mezcles HTTP bloqueante en las vistas ni lógica de red en el cliente nativo
  fuera de `client.rs`.
- **Interfaz única nativa**: toda mejora funcional y de presentación va en
  `src/native/`; no se mantiene ni reintroduce una UI web paralela.
- **Tests por dominio**: los unitarios van en `#[cfg(test)]` del módulo dueño
  (incluido el frontend nativo); los E2E van en `tests/<dominio>.rs` junto a
  `tests/common/mod.rs`, sin recrear un `tests/integration.rs` monolítico. Los
  helpers nuevos de E2E van en `common` solo si los usan varios dominios.
- **Documentación sincronizada**: `README.md` es la guía rápida con enlaces;
  `docs/` contiene el detalle por subsistema; `roadmap.md` es el histórico
  completo y `docs/12-roadmap.md` su resumen; `docs/plan-reorganizacion.md`
  registra el plan y su estado. Al añadir/mover un módulo, archivo de vista,
  diálogo o dominio de tests, actualiza el mapa de este archivo y
  `docs/01-arquitectura.md` (y la doc del subsistema afectado).
- **Límites conocidos documentados**: el emulador VT/ANSI y el cliente VNC
  nativos son deliberadamente mínimos (sin scrollback completo/bracketed paste
  ni compresión/portapapeles bidireccional); no los presentes como pendientes
  de refactor sino como alcance actual en `docs/07-frontend.md`.

## Reglas de seguridad (no negociables)

- **No tocar la red del host**: nunca modificar `wlan0`, `br0`, bridges, taps o
  rutas del host. Todo el L2 del laboratorio debe quedar dentro de su netns.
- **Sin Docker, Podman ni libvirt**: el diseño es netns nativo + QEMU directo.
  No añadir dependencias de daemons o contenedores.
- **Uplink solo con autorización explícita** del usuario y a través de
  `src/uplink.rs` con `sudo -n`; nunca ejecutar reglas `iptables`/`ip` del host
  desde el backend directamente.
- **No leer ni modificar estado real del usuario** para pruebas: usa
  `NETLAB_HOME` temporal (por ejemplo `/tmp/opencode/netlab-test-*`). No borres
  `~/.netlab-workstation`, discos qcow2 ni capturas sin permiso.
- **No matar procesos ajenos**: si hay un backend en `8787` o supervisores/QEMU
  en ejecución, avisa y pide permiso antes de detenerlos.
- **Secretos**: el token de sesión vive en `<home>/session.token` (0600) y se
  inyecta en la página; no lo imprimas en logs, no lo commitees y no lo añadas
  a ejemplos con un valor real.
- **Rutas**: valida ids, nombres de VM/interfaz/snapshot y componentes de ruta;
  no introduzcas traversal (`..`, rutas absolutas) al aceptar entrada externa.
- Los plugins se ejecutan **fuera** del netns, con los permisos del usuario del
  servicio; trátalos como código local de confianza y documenta sus riesgos.

## Comandos de desarrollo

```bash
# Compilar y ejecutar en desarrollo con estado aislado
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- serve --port 8787

# Comprobaciones obligatorias antes de terminar un cambio
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
bash -n install.sh plugins/wireshark/run

# Binario de release (incluye backend y frontend nativo)
cargo build --release

# Frontend nativo (backend embebido o conexión a un serve existente)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --port 8787

# Preflight del entorno sin arrancar la UI
cargo run --release -- preflight
```

Notas:

- `cargo test` ejecuta tests unitarios (incluidos los del frontend nativo en
  `src/native/` y la lógica pura de `src/realistic.rs`) y de integración por dominio
  (`tests/[auth|topology|vms|uplink|plugins|mcp|resources|realistic].rs`
  sobre `tests/common/mod.rs`). Los de integración arrancan el binario real en
  un puerto libre con `NETLAB_HOME` temporal y crean labs descartables (bridges,
  veth, VLAN, VMs, snapshots y plugins). Si faltan `unshare -Urnm`, QEMU/KVM o
  requisitos del plugin Wireshark, los casos afectados se omiten o avisan; no
  los des por fallidos sin leer el motivo.
- `NETLAB_TEST_ISO=/ruta/iso` hace que el test de VM verifique el arranque por
  consola serial.
- `NETLAB_PLUGINS_DIR` (rutas separadas por `:`) permite probar plugins sin
  tocar `<home>/plugins`; si está definida sustituye a los demás directorios.
- Los tests de plugins usan `NETLAB_CAPTURE_SECS=1` para acortar la captura.
- El frontend nativo se compila dentro del binario (`gui`): recompilar tras
  editar `src/native/` y reiniciar la instancia en ejecución.

## Convenciones de código

### Rust

- Documenta cada módulo con `//!` y los elementos públicos con `///`,
  explicando contrato, errores y efectos laterales (procesos, red, archivos).
- `rustfmt` y `clippy -D warnings` deben quedar limpios; evita `unwrap()` en
  rutas de ejecución y usa `anyhow`/`Context` con mensajes en español.
- La API convierte errores de validación en 400 y «no encontrado» en 404 en
  `server.rs`; mantén ese contrato si añades rutas.
- El estado mutable del supervisor va protegido por su `Mutex`; no bloquees
  durante operaciones largas si puedes preparar el trabajo antes.
- Los procesos hijos importantes deben morir con el padre (`PR_SET_PDEATHSIG`)
  y los QEMU se lanzan desde el hilo persistente (`qemu_spawner`) por ese motivo.
- Cierra descriptores y elimina sockets/taps en rutas de error y de parada.

### Frontend

- El **frontend nativo** (`src/native/`, egui/eframe) es la única interfaz;
  añade mejoras funcionales y pruebas ahí.
- La red y el estado se manejan en `client.rs`/`api.rs` y los hilos de tareas;
  no hagas HTTP bloqueante dentro de las vistas ni dupliques validadores.
- Mantén la UI, los textos, los comentarios y los mensajes de error en español.

### Plugins

- Manifiesto: `plugins/<id>/plugin.json` con `id`, `name`, `entry` relativo y
  ejecutable, `targets` (`lab`/`interface`/`bridge`/`vm`), `requires` y
  `actions[].timeout_secs` (`0` = sin límite).
- El ejecutable recibe el contexto por `stdin` (JSON) y variables `NETLAB_*`; no
  asumas una shell ni un `cwd` concreto.
- Valida el objetivo contra el estado real del lab y limita la salida (64 KiB
  por flujo). Documenta requisitos y seguridad en README.

## Licencia

- El proyecto es open source bajo `AGPL-3.0-or-later` (ver `LICENSE` y `Cargo.toml`).
- No cambies `Cargo.toml` a otra licencia, no elimines `LICENSE` ni los avisos de
  autoría, y no añadas dependencias incompatibles con AGPL-3.0 (MIT, Apache-2.0,
  BSD, ISC y MPL-2.0 suelen ser compatibles; GPL-2.0-only no lo es).
- Cualquier contribución aceptada se entiende licenciada bajo los mismos términos,
  salvo pacto escrito con el titular.

## Git y estilo

- **Versionado por rama:** en cada nueva rama o cambio de funcionalidad,
  incrementar en +1 el último dígito (patch) de `version` en `Cargo.toml` (por
  ejemplo, `1.2.0` → `1.2.1`).
- Trabaja siempre en una rama separada de `main` (`feat/...` o `fix/...`); no
  commitees directamente en `main`.
- Al terminar, sube la rama a `origin` (`git push -u origin <rama>`) y abre un
  pull request hacia `main`; si `gh` no está disponible, deja la URL de
  comparación en la respuesta. No hagas push directo a `main`.
- Commits atómicos y en español, con cuerpo si el cambio no es trivial.
- Finales de línea LF (`.gitattributes` + `core.autocrlf=false`); respeta
  `.editorconfig` (4 espacios en Rust, 2 en JS/HTML/CSS/JSON/shell).
- No commitear `target/`, `.netlab-workstation/`, `*.pcap`, `plugin-output/`,
  logs ni temporales. Comprueba `git status --porcelain` antes de commitear.
- No reescribas historia ni hagas `git push --force` salvo petición explícita.

## Seguimiento de tareas (`TODO.md`)

- Al empezar un trabajo, crea (si no existe) o actualiza `TODO.md` en la raíz
  con tareas concretas y verificables en formato checklist (`- [ ]`).
- Al completar cada tarea, marca su casilla como hecha (`- [x]`) **en el mismo
  commit** en el que entregas el código o la documentación de esa tarea; no
  marques una tarea sin su commit correspondiente.
- Haz un commit atómico por tarea completada, con mensaje en español que
  describa el cambio. No agrupes varias tareas en un solo commit salvo que
  sean inseparables para compilar o pasar las pruebas.
- Si una tarea se divide o aparecen nuevas, actualiza `TODO.md` en el commit
  que corresponda para que la lista refleje siempre el estado real.

## Definición de «terminado»

1. El cambio compila y los comandos de la sección de calidad pasan.
2. Los tests nuevos cubren la lógica añadida (y los existentes siguen pasando).
3. La documentación afectada (`README.md`, `roadmap.md`, este archivo y los
   comentarios `//!`/`///`/JSDoc) está actualizada.
4. `git status --porcelain` queda limpio tras el commit y no se ha incluido
   ningún artefacto generado.
5. La rama de trabajo está subida a `origin` y se ha abierto el pull request
   (o se ha dejado su URL si `gh` no está disponible).
6. Si el cambio afecta al backend o a la GUI en ejecución, avisa de que hay que
   recompilar y reiniciar la instancia.

## Reglas de UI/UX y Verificación Automática (eframe/egui)

1. **Estilo Flat Design (Office 2013):**
   - Mantener `CornerRadius` en `0.0`–`2.0` (evitar cápsulas o bordes muy redondeados).
   - Usar jerarquía tonal plana por zonas (`Menu/Ribbon Tabs`, `Ribbon Body`, `SidePanels`, `CentralPanel`, `StatusBar` con color de acento).
   - Prohibido usar caracteres Unicode sin soporte de fuente (evitar glifos `▯`); usar siempre `egui_phosphor::regular::*` o dibujo vectorial con `Painter`.

2. **Patrones obligatorios de `egui`:**
   - Todos los `egui::Window` de diálogo deben tener `.movable(true)` (y `.anchor(Align2::CENTER_CENTER, Vec2::ZERO)` si son ventanas de arranque o modales).
   - No usar `.max_height(...)` fijo en `ScrollArea` principales (deben expandirse con `ui.available_height()`).
   - En paneles redimensionables (`TopBottomPanel::bottom`), usar `Id` estable, `.resizable(true)` y `.min_height(...)` sin sobrescribir la altura en cada frame.
   - **Hit-testing:** en lienzos o áreas con `Painter`, usar `Response` (`clicked()`, `double_clicked()`, `dragged()`) y nunca leer `ctx.input(|i| i.pointer.primary_clicked())` o `interact_pos()` globalmente sin validar oclusión de capas, para evitar que los clics traspasen diálogos o paneles.

3. **Protocolo de verificación rápida antes de terminar (bajo consumo de tokens):**
   - Ejecutar búsquedas rápidas con `rg` en `src/native/` para detectar antipatrones (`max_height\(`, `interact_pos`, `primary_clicked`).
   - Ejecutar `cargo check` y `cargo test` (incluyendo tests headless de UI si existen).
   - Responder de forma breve reportando solo los cambios realizados y si algún check falló.

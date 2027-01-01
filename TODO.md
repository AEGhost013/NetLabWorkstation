# TODO — Seguimiento de tareas

## Checklist de Verificación Final — NetLab Workstation v2.0.0

- [x] Versión `2.0.0` en `Cargo.toml`/`Cargo.lock`, barra de estado solo con `v2.0.0`, y diálogo `Acerca de` con logotipo, versión, descripción y autor.
- [x] Nomenclatura y estilo `Tema Flat` (`Oscuro (Tema Flat)`/`Claro (Tema Flat)`), sin referencias a «Office»; radios 0–2 px, jerarquía tonal, barra de menús continua y sin glifos rotos.
- [x] Cabecera en orden menús → ribbon (contraíble) → pestañas de documento; abrir laboratorio desde Inicio cambia el ribbon a Topología; etiquetas de grupo centradas y Topología/Simulación separadas; cajón inferior redimensionable con `Id` estable y diálogos movibles.
- [x] `Inicio`: lista completa de laboratorios con scroll y salud del entorno en dos columnas con insignias explícitas `OK`/`WARN`/`FALLO`.
- [x] `Explorador` solo con inventario del laboratorio activo, botón «Cambiar» a Inicio y terminología adaptada al tipo de laboratorio; `Inspector` con un único botón `← Resumen del lab`, resúmenes contextuales y edición in-place de nombre, color e icono.
- [x] `Recursos` separado de `Ajustes`; colores estándar por tipo de cable configurables y persistentes en Ajustes.
- [x] Catálogo de cables con miniaturas, botón «Seleccionar» por tarjeta y ficha `(i)` dividida entre simulador y vida real.
- [x] Plano 2D realista con cables en curvas Bézier cúbicas ancladas exactamente a los puertos y waypoints por doble clic, arrastre y clic derecho.
- [x] Descripciones de hover en la barra de estado, modo «¿Qué es esto?» (`Shift+F1`) y manual integrado sobre los `.md` del repositorio.
- [x] Verificación completa: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo check`, `cargo test`, `bash -n install.sh plugins/wireshark/run` y búsqueda de antipatrones de UI.

## Terminal: pegado y tamaño dinámico

- [x] Pegado fiable en consolas seriales y shells (Ctrl+V, Ctrl+Shift+V, botón y menú contextual, consumiendo el pegado pendiente aunque cambie el foco).
- [x] Rejilla adaptativa al tamaño de la ventana/cajón con conservación de contenido y aviso de `winsize` a las PTY (lab, router y host).
- [x] Pruebas unitarias, documentación sincronizada y verificación completa.

## Corrección de autorización de uplink

- [x] Corregir la regla sudoers de uplink en instalación de solo binario y mejorar el diagnóstico del error de autorización.
- [x] Sincronizar documentación de instalación/uplink y verificar formato, lint, tests y scripts.

## Edición de configuración de VM (RAM, vCPU y disco)

- [x] Backend, supervisor, API, cliente, MCP y pruebas: `Request::SetVmConfig`, `PUT /api/labs/{id}/vms/{name}/config` con cambios parciales, ampliación de disco vía `qemu-img resize` solo con la VM detenida, persistencia y `netlab_set_vm_config`.
- [x] Frontend nativo: diálogo «Configuración…» para RAM, vCPUs y disco desde Máquinas, menú contextual, Bajo el capó y la topología.
- [x] Documentación sincronizada (`README.md`, `docs/04-api.md`, `docs/07-frontend.md`) y verificación completa.

## Uplink autorizado: modos NAT/puente, subred configurable y DHCP

- [x] Modelo y protocolo retrocompatibles: `UplinkMode`, prefijo `/24`–`/30`, `dhcp_server`/`dhcp_client` en `UplinkInfo`, `LogicalPort.dhcp`, `Request::ClearUplink` y `UplinkRequest` de API.
- [x] Helper root (`src/uplink.rs`): modo `nat` (veth, subred configurable, NAT, servidor DHCP `dnsmasq`) y modo `bridge` (macvlan L2 sobre interfaz física), validaciones y limpieza de estado/recursos.
- [x] Cliente DHCPv4 mínimo (`src/dhcp.rs` y subcomando oculto `dhcp-client`): DISCOVER/OFFER/REQUEST/ACK, aplicación de IP/ruta y renovación dentro del netns del router.
- [x] Backend y supervisor: autorizar/reaplicar/desactivar uplink (`POST`/`DELETE /api/labs/{id}/uplink`), limpieza previa, colocación del extremo en router/bridge/VM, IP estática con prefijo o DHCP y preservación de configuración DHCP en `sync_router_node`.
- [x] Cliente HTTP y MCP: `create_uplink`/`disable_uplink` y herramientas `netlab_create_uplink` (nuevos parámetros) y `netlab_disable_uplink`.
- [x] Frontend nativo: diálogo de uplink con selector de modo y descripciones, prefijo, NAT, DHCP servidor/cliente, reaplicar, desactivar con confirmación, y resúmenes en vista de red e inspector.
- [x] Documentación sincronizada (`README.md`, `AGENTS.md`, `docs/`) y pruebas unitarias/E2E de validación y parseo.
- [x] Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, `bash -n install.sh plugins/wireshark/run`).

---

## Laboratorio realista: UX, visor 3D y núcleo físico P0/P1

- [x] A1. Barra de estado: reservar ancho fijo a la derecha, truncar la ayuda contextual con elipsis, mover zoom (`-`, porcentaje editable con presets, `+`, ajustar) a la esquina derecha y retirar zoom duplicado de ribbon/plano.
- [x] A2. Ribbon de Topología en modo Realista como barra de herramientas unificada (`Seleccionar/Mover`, `Dibujar cable`, `Dibujar pared`, `Colocar puerta/paso`, `Dibujar bandeja`, `Dibujar interferencia EMI`, `Dibujar línea eléctrica`, catálogo y editor de plano) con herramientas activas dibujables en el lienzo y barra interna del plano simplificada.
- [x] A3. Pestaña de documento `Presupuesto` para laboratorios realistas: desglose completo con desperdicio configurable, conectores/transceptores, equipos, edición rápida de costos/márgenes y exportación CSV/JSON; retirar la pestaña duplicada del cajón y actualizar textos del inspector.
- [x] B1. Módulo `src/native/scene3d.rs` con matemática pura de cámara orbital, proyección/picking, geometría 3D de la escena (suelo, paredes con huecos de puertas, equipos, bandejas, EMI, líneas eléctricas y cables) y tests unitarios.
- [x] C1. Evaluación física del enlace (`Ok`/`Degraded`/`Down`) en `src/realistic.rs` acoplada a geometría/validación y aplicación de `tc netem` con penalizaciones (retardo por longitud, pérdida/jitter por EMI, caída con errores bloqueantes), incluida `shaping_signature` completa y tests unitarios.
- [x] C2. Observabilidad de simulación en el estado (`LabState`: enlaces y qdiscs `netem` observados), errores de `tc` no silenciados, `set_port_connector` con revalidación/reaplicación y test E2E real de `tc` en `tests/realistic.rs`.
- [x] C3. Modelo retrocompatible de espesor/altura de pared, huella/altura y perfiles de equipo con conectores por defecto, y A* que prefiere puertas, evita EMI/línea eléctrica y suaviza codos.
- [x] B2. Visor/editor 3D integrado en la vista realista con conmutador `2D | 3D`, cámara orbital/pan/zoom, botones `Isométrica`/`Superior`/`Frontal`/`Centrar` y picking sincronizado con el inspector.
- [x] D. Documentación sincronizada (`AGENTS.md`, `README.md`, `docs/`) y verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `bash -n install.sh plugins/wireshark/run`).

---

## Fase 4 — Laboratorio Realista ampliado (simulación, alertas, edición y exportación)

- [x] Frontend nativo: colores configurables de cables, miniaturas y selección de medio en el catálogo, flujo de agregar cable en Inspector y etiquetas de hover con estado/longitud.
- [x] Protocolo, núcleo realista (`src/realistic.rs`) y biblioteca de recursos (`src/resources.rs`): parámetros de simulación (`tc netem`), conectores con velocidad mínima, radio de curvatura, capacidad de bandejas, línea eléctrica, cable personalizado, BOM con mano de obra/descuento/impuestos, ruta automática A*, exportación SVG y categoría `planos/`.
- [x] Backend, supervisor y cliente (`src/supervisor/`, `src/server.rs`, `src/client.rs`): aplicación/limpieza best-effort de `tc qdisc netem`, `SetRealisticPlan` con `force`, inferencia de medio al conectar cables, endpoints `/api/resources/export-plan` e `/api/resources/import-plan` y tests E2E.
- [x] Frontend nativo (`src/native/`): capacidad de bandejas, línea eléctrica, mano de obra/descuento/impuestos, undo/redo (`Ctrl+Z`/`Ctrl+Y`), arrastre directo de vértices, snap a rejilla, ruta automática, cable personalizado, confirmación para forzar errores y diálogo de exportar/importar plano.
- [x] Frontend nativo: doble clic en segmentos de cable para insertar waypoints con snap, arrastre para moldear el recorrido y clic derecho para eliminarlos.
- [x] Documentación sincronizada (`README.md`, `AGENTS.md`, `docs/`) y verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `bash -n install.sh plugins/wireshark/run`).

---

## Fase 3 — Laboratorio Realista (plano 2D, cables y costos)

- [x] Catálogo de cables y medios con ficha comparativa (velocidad, distancia, EMI, ventajas/desventajas, conectores y costos).
- [x] Plano 2D a escala con paredes, canaletas, interferencias, posiciones, puntos de paso y longitud real; validación en vivo de distancia, EMI y compatibilidad de puerto.
- [x] Calculador de costos (BOM) en el inspector con costos de equipos editables y exportación CSV/JSON/Markdown a `<home>/recursos`.
- [x] Documentación sincronizada y verificación completa de la fase.

---

## Fase 2 — Base de los 3 tipos de laboratorio

- [x] Modelo retrocompatible `lab_type` (`high_level`, `low_level`, `realistic`) en `lab.json` v2, API REST, cliente, MCP, export/import, instantáneas y pruebas.
- [x] Selector de tipo al crear laboratorio con tarjetas explicativas de diferencias y terminología.
- [x] Adaptación de terminología y vistas a alto nivel, bajo nivel (VMs, bridges, veth, taps, VLAN, netns) y realista (capacidades de plano 2D, catálogo de cables y costos).
- [x] Documentación sincronizada y verificación completa de la fase.

---

## Fase 1 — Pantalla de carga + pulido de UI nativa

- [x] Pantalla de carga nativa ligada a pasos reales: ajustes locales/tema, preflight y conexión o arranque del backend embebido, autenticación y carga inicial de laboratorios.
- [x] Arranque en hilo/runtime aparte sin congelar la ventana, con backend embebido y limpieza ordenada al cerrar o cancelar.
- [x] Estados de error accionables en la propia pantalla de carga (Reintentar, Ver diagnóstico preflight, Cerrar), con timeout del preflight y del backend y mensajes en español.
- [x] Transición suave (fundido) a la pantalla de bienvenida y conservación del tema/acento local mientras carga.
- [x] Pruebas unitarias del estado de carga, documentación sincronizada y verificación completa.

---

## Fase 0 — Revisión preliminar de bugs y fallos de UX

- [x] Ciclo de vida y errores: esperar al supervisor muerto, evitar huérfanos por `PDEATHSIG`, limpiar carpeta/socket si falla el arranque, apagar el backend embebido si falla el arranque o el cliente, y mostrar en español los errores de puerto ocupado y de contacto con el backend.
- [x] UX nativa: evitar peticiones duplicadas y tormentas de refresco de ajustes/ISOs/plugins, y mantener los toasts de error más tiempo.
- [x] Ventanas y teclado: respetar la última geometría usada sobre disposiciones antiguas, conservar el foco de la terminal al enfocar su ventana y no perder cambios pendientes al cerrar sin ventanas.
- [x] Diálogos: validación en tiempo real con `crate::validate` para nombres de laboratorio, VM, nodo e instantánea, corregir Escape en el editor de ISO y ampliar el bloqueo de atajos tras diálogos modales.
- [x] Documentación sincronizada, pruebas y verificación completa de la fase.

---

## Apariencia de nodos de la topología (color e icono) y edición in-place

- [x] Backend, supervisor, API, cliente y MCP: campos `color`/`icon` en `LogicalNode`, validación, `Request::SetNodeAppearance`, `POST /api/labs/{id}/nodes/{node}/appearance`, `netlab_set_node_appearance`, persistencia y tests.
- [x] Frontend nativo: controles de color e icono en el alta de nodo y diálogo de apariencia desde el inspector y el menú contextual; dibujo del lienzo y explorador con icono/color personalizados.
- [x] Renombrado in-place en la cabecera del Inspector (lápiz al hover, `TextEdit` con foco, Intro/perder foco confirma, Esc cancela, valida no vacío) con `Request::RenameNode`, `POST .../rename` y persistencia.
- [x] Modelo visual `NodeVisual` (`custom_color: Option<Color32>`, `custom_icon: Option<NodeIcon>`) y selectores compactos de muestras de color e iconos en el Inspector, aplicados al instante en lienzo y explorador.
- [x] Documentación sincronizada (`README.md`, `docs/`) y verificación completa.

---

# TODO — Explorador de recursos

> Seguimiento del trabajo en curso. Cada tarea completada se marca como hecha
> **en el mismo commit** en el que se entrega. Ver la regla en `AGENTS.md`.
>
> Decisiones acordadas con el usuario:
> - Biblioteca única `<home>/recursos` con `isos/`, `discos/` y `topologias/`.
> - Las topologías son exportes JSON de laboratorio (importar crea un lab).
> - Acceso vía API REST local sandboxed; el frontend nativo sólo usa `client.rs`.
> - Vista «Recursos» estilo explorador clásico: árbol, ruta/migas, búsqueda,
>   cuadrícula de tarjetas, panel de detalles/acciones y estados vacío/carga/error.
> - Operaciones: navegar/buscar/ordenar, nueva carpeta, renombrar, mover,
>   copiar, eliminar (con confirmación), subir, descargar, arrastrar y soltar,
>   abrir en el gestor del sistema y acciones de dominio sobre ISOs/discos/topologías.

## Tareas

- [x] 1. Crear rama de trabajo, `TODO.md` y regla de seguimiento en `AGENTS.md`.
- [x] 2. Backend: módulo de biblioteca de recursos con validación/sandbox de rutas, listado, árbol de carpetas y tests unitarios.
- [x] 3. Backend: API REST de navegación y gestión (listar, árbol, crear carpeta, renombrar, mover, copiar, eliminar) con tests E2E.
- [x] 4. Backend: subida/descarga en streaming, exportar/importar topologías, instalar disco qcow2 en VM y sincronización con `/api/isos` y ajustes.
- [x] 5. Cliente HTTP (`src/client.rs`) y tipos para todas las operaciones del explorador, con tests unitarios.
- [x] 6. Frontend nativo: estado, mensajes, tareas y refresco del explorador de recursos.
- [x] 7. Frontend nativo: vista «Recursos» estilo explorador (árbol, migas, búsqueda/orden, tabla, panel de detalles y estados).
- [x] 8. Frontend nativo: diálogos y acciones (nueva carpeta, renombrar, mover/copiar, eliminar, subir, descargar, abrir en sistema, importar/exportar topología y acciones sobre VMs).
- [x] 9. Frontend nativo: arrastrar y soltar archivos, integración con ribbon/menú/Inicio y retirada de la vista antigua de Recursos.
- [x] 10. Documentación sincronizada: `README.md`, `docs/` y mapa de `AGENTS.md`.
- [x] 11. Verificación completa (`cargo fmt --check`, `cargo clippy`, `cargo test`, `node --check`, `bash -n`), limpieza y subida de rama.
- [x] 12. Layout de «Recursos»: ocultar paneles laterales del laboratorio, llevar navegación/búsqueda/orden/acciones al ribbon contextual y sustituir la lista por cuadrícula de tarjetas.
- [x] 13. Sincronizar documentación y verificar la nueva vista.
- [x] 14. Backend: al subir un recurso desde una carpeta que no corresponde a su categoría, ubicarlo automáticamente en la raíz de su categoría (`isos/`, `discos/` o `topologias/`) con tests y documentación.

## Ventanas flotantes de consola serial y VNC

> Decisiones acordadas con el usuario:
> - Las consolas serial y las pantallas VNC de todas las VMs (incluidos routers y
>   switches virtualizados) se abren como ventanas emergentes, no en el cajón.
> - Modo configurable: ventanas flotantes integradas en la app o ventanas nativas
>   del sistema (viewport de egui), persistente entre sesiones.
> - Menú «Ventanas» en la cabecera (junto a Archivo) y grupo en el ribbon Vista.
> - Plantillas de disposición (mosaico, columnas, filas, cascada) más guardar,
>   aplicar y persistir una disposición personalizada.

- [x] 1. Layout de ventanas: geometrías, plantillas, persistencia en `<home>/native-windows.json`, carga/guardado y tests unitarios.
- [x] 2. Desacoplar el dibujo de sesiones de terminal y VNC para reutilizarlo en ventanas múltiples sin afectar al cajón de shells.
- [x] 3. Ventanas flotantes integradas y nativas para serial/VNC de todas las VMs, con apertura, foco, cierre y limpieza al cambiar de laboratorio.
- [x] 4. Menú «Ventanas» en cabecera y ribbon Vista: abrir consolas/pantallas, disposición, guardar/aplicar layout y modo de ventana; retirar serial/VNC del cajón Terminal.
- [x] 5. Documentación sincronizada (`docs/07-frontend.md`, `docs/01-arquitectura.md`, `AGENTS.md`) y verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`).

## Menús contextuales y atajos de teclado

> Decisiones acordadas con el usuario:
> - Menús contextuales (clic derecho) reutilizando las mismas acciones y
>   confirmaciones que los botones de cada vista.
> - Mapa centralizado de atajos que alimente tanto el manejo de teclado como
>   el diálogo «Atajos de teclado», sin duplicar listas.
> - Atajos nuevos: `Escape` (cancelar cableado/deseleccionar), `Supr` (eliminar
>   la selección contextual con confirmación), `F2` (renombrar recurso),
>   `Ctrl+F` (enfocar búsqueda), `Ctrl+1..5` y `Ctrl+RePág/AvPág` (pestañas de
>   documento) y zoom `Ctrl++`/`Ctrl+-`/`Ctrl+0` en los lienzos.

- [x] 1. Centralizar los atajos globales en `shell.rs`, añadir los atajos nuevos y enfocar las búsquedas de Recursos/Inicio.
- [x] 2. Añadir menús contextuales reutilizables en Topología (nodos, cables y lienzo vacío), Máquinas, Red, Bajo el capó y Recursos.
- [x] 3. Tests unitarios de navegación/atajos y documentación sincronizada (`docs/07-frontend.md`, `AGENTS.md` si cambia el mapa).
- [x] 4. Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `node --check`, `bash -n`) y limpieza.

## Teclado directo en la terminal (TTY)

- [x] 1. Traducir combinaciones directamente desde el teclado (Ctrl+tecla incluido Copy/Cut del backend, Alt+tecla/AltGr, Shift+Tab, parámetros xterm para flechas/navegación/F1–F12 con Shift/Alt/Ctrl y Ctrl+Retroceso).
- [x] 2. Enfocar automáticamente la sesión al abrirse, recuperar el foco tras los botones rápidos y añadir tests unitarios de la traducción de eventos.
- [x] 3. Actualizar la documentación del terminal (`docs/07-frontend.md`).

## MCP: backend activo y consola serial

- [x] 1. Publicar el puerto del backend activo en `<home>/backend.port` y hacer que el MCP lo descubra si `--port` no responde o rechaza el token; tests y documentación.
- [x] 2. Añadir `POST /api/labs/{id}/vms/{name}/serial` y la herramienta MCP `netlab_send_vm_serial` para enviar entrada a la consola serial; tests y documentación.
- [x] 3. Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`) y diagnóstico en `test_mcp.md`.

## Botones de ventana en el ribbon

- [x] 1. Retirar las decoraciones nativas de la ventana principal y añadir minimizar, maximizar/restaurar y cerrar en la cabecera azul del ribbon, con arrastre, doble clic y redimensionado por bordes.
- [x] 2. Tests unitarios de la geometría de redimensionado y de los glifos de los botones.
- [x] 3. Documentar la cabecera personalizada en `docs/07-frontend.md`.
- [x] 4. Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `node --check`, `bash -n`) y limpieza.

## Instalador

- [x] 1. Instalación atómica del binario, plugins, unidad systemd y sudoers (temporales con limpieza y validación con `visudo`), y comprobación de `systemd` en modo servicio.
- [x] 2. Corregir el hardening del servicio (`HOME`, `NETLAB_HOME`, grupo real del usuario, `AF_PACKET` para `tcpdump` del plugin Wireshark) y los avisos de dependencias/user namespaces.
- [x] 3. Mejorar lanzadores y menú: frontend nativo (`gui`) en modo binario y espera/diagnóstico con error visible en el lanzador de servicio.
- [x] 4. Desinstalación segura (marcador de usuario creado, respeto de usuario preexistente, limpieza de `/run/netlab-uplink`), opciones `--help`/error de argumento y documentación sincronizada.
- [x] 5. Verificación (`bash -n install.sh plugins/wireshark/run`, pruebas de ayuda/argumentos, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `node --check assets/*.js`).

## Sistema de temas del frontend nativo

> Decisiones acordadas con el usuario:
> - Temas integrados: `dark` (Tema Flat oscuro), `light` (Tema Flat claro), `system` (sigue al
>   SO), `contrast` (alto contraste claro) y `contrast-dark` (alto contraste oscuro).
> - Temas personalizados en JSON (`<home>/temas/*.json`), sin editor de paleta en UI.
> - Personalización de tema y color de acento, persistida en `<home>/settings.json`.
> - Acceso desde Ajustes → Apariencia, menú Ver, atajo `Ctrl+Mayús+T` y selector
>   rápido de la barra de estado.

- [x] 1. Backend: `Settings` con `theme`/`accent`, validadores, `update_settings` atómico, API `/api/settings` compatible con `iso_dir`, `SettingsResponse`/cliente y tests unitarios/E2E.
- [x] 2. Frontend: paleta runtime con `palette()`, temas integrados y modo Sistema, carga validada de temas personalizados, acento y tests de contraste WCAG.
- [x] 3. Frontend: migración de tokens/colores literales, persistencia con debounce, sección Apariencia en Ajustes, menú Ver, selector en barra de estado y atajo `Ctrl+Mayús+T`.
- [x] 4. Documentación sincronizada (`README.md`, `docs/`, `AGENTS.md`).
- [x] 5. Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `node --check`, `bash -n`) y limpieza.
- [x] 6. Hacer que las barras superior (cabecera/ribbon) e inferior (estado) cambien de color con cada tema, incluidos los temas claros y de alto contraste, con pruebas de contraste.

## Contexto de paneles y pestañas

- [x] 1. Ocultar los paneles laterales del laboratorio en Recursos, Ajustes y Plugins; mostrar pestañas contextuales propias en el ribbon y en la barra de documentos de las vistas temporales, con ribbon contextual para Ajustes y Plugins y documentación/tests actualizados.

## Migración definitiva al frontend nativo y versión 1.2

- [x] 1. Retirar la UI web legacy: borrar `assets/` web (HTML/CSS/JS, xterm.js y noVNC), `src/assets.rs`, rutas estáticas, inyección de token en HTML y dependencias `rust-embed`/`mime_guess`; conservar solo el icono de la app.
- [x] 2. Adaptar backend, CLI, pruebas e instalador para operar solo con el frontend nativo (`gui`) y el backend/API (`serve` sin navegador ni `--no-open`).
- [x] 3. Sincronizar documentación y reglas de agentes eliminando todas las referencias a la interfaz legacy.
- [x] 4. Promover la versión del proyecto a `1.2.0`.
- [x] 5. Verificación completa (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `bash -n install.sh plugins/wireshark/run`) y limpieza.

## Ayuda contextual, manual integrado y fichas de cables

- [x] 1. Añadir `status_hint` al estado y descripciones breves al pasar el cursor por Ribbon, menús, explorador, inspector y controles del lienzo; mostrar el aviso en la barra de estado y corregir el icono del tipo de laboratorio.
- [x] 2. Implementar el modo «¿Qué es esto?» (`Shift+F1`) con cursor de ayuda, aviso en la barra de estado, intercepción de clics y ventana flotante con la explicación detallada.
- [x] 3. Integrar un «Manual de usuario» en el menú Ayuda con índice lateral y visor Markdown ligero sobre los documentos `.md` del repositorio.
- [x] 4. Añadir botón `(i)` por tipo de cable en catálogo, selector de medio e inspector con ventana dividida entre «En el simulador» y «En la vida real».
- [x] 5. Tests unitarios, documentación sincronizada y verificación (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo check`).

## Conexión de nodos en modo realista y Ctrl+arrastre

- [x] 1. Mostrar puertos, permitir cableado por clic en puertos y fallback visual de ruta para equipos aún sin posición guardada en el plano 2D realista (`src/native/views/realistic.rs`).
- [x] 2. Permitir conectar nodos automáticamente arrastrando con `Ctrl` en la topología lógica y en el plano realista, con vista previa de enlace y selección automática de puerto libre/`auto`.

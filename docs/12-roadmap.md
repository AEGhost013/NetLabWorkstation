# Roadmap, no objetivos y riesgos conocidos

Resumen de `roadmap.md` (fuente completa en el repositorio).

## Visión

Estación de trabajo para prácticas de redes con:
- VMs KVM dentro de un netns aislado por laboratorio,
- topología visual en vivo,
- L2 real (bridges, veth, VLAN 802.1Q, taps),
- terminal y consolas dentro del laboratorio.

## Decisiones de arquitectura

| Tema | Decisión |
|---|---|
| Aislamiento | Un supervisor por laboratorio en user+mount+net namespace |
| Comunicación | Backend ⇄ supervisor por socket Unix con JSON por línea |
| Red | `ip` (netlink), `sysfs` remontado para no filtrar nombres del host |
| Hipervisor | `qemu-system-x86_64` con `-accel kvm:tcg`, tap por NIC, serial multiplexado, QMP y VNC por sockets Unix |
| Frontend | Un único binario con frontend nativo de escritorio egui/eframe (`gui`); sin interfaz web |
| Persistencia | `lab.json` por lab con restauración al arrancar + discos, ajustes, ISOs recientes y snapshots de topología en `<home>` |
| Privilegios | Root solo en instalación y helper de uplink (`sudo -n` acotado por sudoers) |
| Auth | Loopback + token rotativo, CSRF, CSP estricta, idle-expiry |
| Consolas | Terminal nativo VT/ANSI y VNC/RFB sobre PTY/WebSocket en ventanas nativas |
| Plugins | Directorios locales con `plugin.json` + ejecutable; sin shell, timeout/cancelación por grupo, nunca desde la red |
| Contenedores | Podman rootless **no incluido** (Fase 3 «si se aprueba», no aprobado) |

## Fases

### Fase 0 — MVP (implementado; pendiente probar el instalador en una instalación real)

- Backend Axum con API REST y WebSockets.
- Supervisor por laboratorio (`unshare -Urnm`, sysfs fresco, `lo`).
- Bridge por defecto `lab0`, creación de bridges, veth y VLAN 802.1Q.
- VMs KVM: alta por ISO, disco qcow2, arranque/parada, tap al bridge.
- Conexión de VMs al mismo bridge (L2).
- Topología SVG en vivo (polling 2 s) + inspector.
- Consola serial (lectura del log), preflight.
- Pendiente: probar `install.sh` en una instalación real como root.

### Fase 1 — L2 completo y operación (parcial)

Implementado:
- Persistencia y restauración de laboratorios (`lab.json`), discos sin tocar.
- Múltiples bridges y conexión de VM a bridge desde el inspector.
- Veth entre bridges, VLAN trunks.
- Autoguardado y migración de `lab.json` v1.

Pendiente (extras):
- Estadísticas de tráfico (bytes/paquetes, sparklines).
- Tabla de rutas, vecinos ARP y DNS del lab.
- Plantillas de nodos adicionales.
- Consola serial mejorada (auto-scroll, descarga, expulsar ISO).
- Auditoría persistente.

### Fase 2 — Uplink, terminal y seguridad (implementada)

- Uplink autorizado con helper root y sudoers, NAT opcional.
- Terminal del lab y del host con confirmación explícita.
- Token de sesión rotativo, CSRF, CSP, validación de entrada.

### Fase 3 — Laboratorio avanzado (implementada; contenedores no aprobados)

- Cloud-init NoCloud, plantillas de VM, snapshots de VM (QMP/qemu-img) y de
  topología, backup/restauración de disco.
- Uplink L2 conectado al nodo Internet.
- **Podman rootless dentro del netns: no incluido** (no aprobado).

### Fase 3.1 — Paneles flotantes y nodos movibles (implementada)

- Paneles flotantes (mover, redimensionar, cerrar, z-order) para terminales,
  serial y VNC.
- Nodos arrastrables con posición libre por laboratorio.

### Fase 3.2 — Plugins de integración (implementada)

- Manifiesto `plugin.json`, descubrimiento local, jobs con salida/cancelación,
  vista Plugins y plugin de prueba Wireshark.

### Fase 3.3 — Calidad, documentación y git (implementada)

- Tests unitarios e integración, documentación (`README`, `roadmap`,
  `AGENTS.md`), convenciones Git.

### Fase 3.4 — Mejora de la interfaz (implementada)

- Accesibilidad de modales, foco visible y navegación por teclado en el
  frontend nativo.

### Fase 3.5 — Servidor MCP para agentes de IA (implementada)

- Subcomando `mcp` por stdio que traduce herramientas a la API local.

### Fase 3.6 — Nodos lógicos, cableado puerto a puerto y vista «Bajo el capó» (implementada)

- Nodos equipo/router/switch/Internet, puertos y cables con primitivas reales.
- Router netns con shell y configuración IPv4/forwarding/gateway/NAT.
- Vista Bajo el capó editable y sincronizada; master L2.
- Layout en servidor, export/import e instantáneas con topología lógica.

### Fase 3.7 — Frontend nativo principal (implementado)

- Subcomando `gui` con egui/eframe que consume la misma API local y token de sesión.
- Backend embebido con apagado ordenado o conexión a un `serve` existente
  (`--connect-only`).
- Vistas nativas para labs, topología lógica interactiva, «Bajo el capó», VMs/snapshots,
  red L2, terminales WebSocket con emulador VT/ANSI, pantalla VNC nativa (RFB), subida de
  ISOs y discos, auditoría, plugins y ajustes/preflight.

### Fase 3.8 — Reorganización modular, tests y documentación (implementada)

- Supervisor, validadores, cliente HTTP, MCP y cálculos puros del supervisor separados
  en módulos de dominio sin cambiar contrato ni comportamiento.
- Frontend nativo modularizado en `app/`, `views/` y `dialogs/`, con pruebas unitarias
  propias.
- Tests de integración divididos en `tests/common/mod.rs` y archivos por dominio
  (`auth`, `topology`, `vms`, `uplink`, `plugins`, `mcp`).
- README reorganizado como guía rápida con el detalle en `docs/`; documentación e
  instrucciones de agentes alineadas con el frontend nativo.
- Plan detallado: `docs/plan-reorganizacion.md`.

## No objetivos

- Docker, Podman o libvirt como base del diseño.
- Contenedores rootless dentro del netns (no aprobados).
- Exponer la UI/API fuera de loopback.
- Añadir remotos Git o publicar sin URL explícita.
- Plugins descargados de la red.

## Riesgos y limitaciones conocidas

- Al reiniciar el backend las VMs se restauran **detenidas** y el uplink debe
  reautorizarse (nodo Internet y cable sí se restauran).
- Laboratorios antiguos sin `lab.json` no se restauran; sus discos siguen en
  `<home>/labs/<id>/vms`.
- VLAN 802.1Q solo se editan en «Bajo el capó»; el cableado access/trunk
  lógico sobre VLAN queda pendiente.
- Un router netns no tiene SO propio; para enrutado avanzado usar router VM.
- Cables lógicos sin bucles ni más de un cable por puerto; Internet solo un
  cable.
- `lab.json` incluye la configuración de cloud-init (contraseña incluida) con
  permisos 0600; no se exporta fuera del estado local.
- Instalador validado en sintaxis pero no probado en instalación real como root
  en esta máquina; el uplink requiere la regla sudoers.
- ISO sin consola serial → usar VNC.
- Posiciones de nodos y layout de ventanas nativas en el servidor/estado local.
- El frontend nativo es la única interfaz (VNC, «Bajo el capó», ISOs/discos y
  terminal VT/ANSI). Sus límites: emulador de terminal mínimo sin scrollback
  completo/bracketed paste y VNC `Raw` sin compresión ni portapapeles bidireccional.
- Jobs de plugins en memoria, salida truncada a 64 KiB por flujo, no
  persistentes; la captura de prueba queda como `.pcap` en el lab.
- «Abrir en Wireshark» requiere sesión gráfica en el backend; el servicio
  systemd no la tiene (usar captura de prueba).
- El shell del lab comparte el sistema de archivos del usuario del servicio; el
  user namespace aísla privilegios y red, no el home.

### Fase 4 actual — Laboratorio realista ampliado (implementada)

- Simulación real del medio en el netns mediante `tc qdisc replace ... netem`
  (ancho de banda, latencia y pérdida, best-effort y limpio al desconectar) solo
  sobre cables con entrada en `realistic.cables`; evaluación física
  `Correcto`/`Degradado`/`Caído` con penalizaciones, `shaping_signature`,
  observabilidad de qdiscs `netem` y errores `tc` en `LabState.simulations`, y
  revalidación/reaplicación al cambiar el conector de un puerto.
- Validación estricta con opción de forzar (`force`), límites de velocidad en
  conectores (`SFP` 1G vs `SFP+` 10G), inferencia automática del medio al conectar
  cables, radio de curvatura, capacidad de bandejas y proximidad/cruce con línea
  eléctrica (`PowerLine`).
- Medios personalizados por cable (`CustomCableSpec`), presupuesto ampliado con
  desperdicio de cable, margen comercial, mano de obra, descuento e impuestos en
  pestaña de documento propia con edición rápida y exportación CSV/JSON/Markdown,
  ruta automática A* que prefiere puertas, evita EMI/potencia y suaviza codos,
  paredes con grosor/altura y perfiles de equipo con tamaños propios, edición con
  deshacer/rehacer, arrastre de vértices y snap a rejilla, y exportación/importación
  de planos SVG/JSON en `<home>/recursos/planos/`.
- Barra de estado con bloque derecho fijo y zoom unificado (presets y porcentaje
  exacto 25–400 %), ayuda contextual truncada, ribbon realista unificado con
  herramientas de dibujo directas y atajos, y visor 3D orbital integrado con
  conmutador `2D | 3D`, presets de cámara, zoom compartido y picking sincronizado
  con el inspector.

### Fase 3 — Laboratorio realista (implementada)

- Catálogo comparativo de cables y medios: UTP Cat5e/Cat6/Cat6a, fibra multimodo
  OM3/OM4, fibra monomodo OS2, DAC/Twinax y Serial/Consola, con velocidad, alcance,
  EMI, conectores compatibles, ventajas/desventajas y costos por metro/conector.
- Plano 2D a escala con sala configurable, paredes, tabiques, puertas y bandejas,
  zonas de interferencia EMI, equipos arrastrables, rutas con puntos de paso y
  holgura, longitud real y alertas en vivo de distancia máxima, cruce de pared, EMI
  y conector incompatible.
- Persistencia retrocompatible en `LogicalConfig.realistic` y
  `LogicalPort.connector`, con actualización vía API/supervisor, export/import e
  instantáneas.
- Presupuesto (BOM) en el cajón «Presupuesto»: metros/cables/conectores por medio,
  costes de cables/conectores y de equipos editables, total general y exportación
  CSV/JSON/Markdown a `<home>/recursos/presupuestos/`.

### Fase 2 — Tipos de laboratorio (base implementada)

- Modelo retrocompatible `lab_type` (`high_level`, `low_level`, `realistic`) en
  `lab.json`, API, MCP, export/import e instantáneas.
- Selector de tipo con tarjetas explicativas al crear laboratorio y terminología
  adaptada en lienzo, explorador, inspector, ribbon, diálogos y bienvenida.
- Capacidades del laboratorio realista completadas en la Fase 3.

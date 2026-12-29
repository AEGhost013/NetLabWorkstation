# NetLab Workstation — Roadmap

> Laboratorio de redes local con aislamiento real: cada laboratorio vive en su propio
> *user namespace + network namespace*. La aplicación solo ve y administra las
> interfaces que ella crea. El host no se toca salvo autorización explícita.

## Visión

Una estación de trabajo para prácticas de redes con VMs KVM, topología visual en vivo,
L2 real (bridges, veth, VLAN 802.1Q, taps) y terminal dentro del laboratorio.

- **Stack:** Rust + Axum y frontend nativo egui/eframe en el mismo binario.
- **Puerto:** `127.0.0.1:8787`.
- **Estado:** `~/.netlab-workstation` (en producción: `/home/netlab/.netlab-workstation`).
- **Aislamiento:** `unshare -Urnm` por laboratorio; supervisor propio por lab.
- **VMs:** QEMU directo dentro del netns (sin libvirt ni virt-manager).
- **Sin Docker:** el daemon y el grupo `docker` quedan fuera del diseño.

## Decisiones de arquitectura

| Tema | Decisión |
|---|---|
| Unidad de aislamiento | Un supervisor por laboratorio dentro de user+net+mount namespace |
| Comunicación | Backend ⇄ supervisor por socket Unix con JSON por línea |
| Interfaz de red | `ip` (netlink), `sysfs` remontado para no filtrar nombres del host |
| Hipervisor | `qemu-system-x86_64` con `-accel kvm:tcg`, un tap por NIC, serial multiplexado, QMP y VNC sobre sockets Unix |
| Frontend | Un solo binario con frontend nativo de escritorio egui/eframe (`gui`); topología con nodos arrastrables y posición persistida en el servidor (`lab.json`) |
| Persistencia | Autoguardado por defecto de cada laboratorio en `labs/<id>/lab.json` y restauración al arrancar + discos qcow2, ajustes, ISOs recientes e instantáneas de topología en `~/.netlab-workstation` |
| Privilegios | Root solo en instalación y en el helper de uplink (`sudo -n` acotado por sudoers) |
| Auth | Bind localhost + token de sesión rotativo, CSRF, cabeceras de seguridad y caducidad por inactividad |
| Consolas | Terminal nativo VT/ANSI y pantalla VNC/RFB sobre PTY/WebSocket en ventanas nativas |
| Plugins | Directorios locales con `plugin.json` + ejecutable; el backend los lanza sin shell con contexto JSON/env, captura salida, impone timeout/cancelación por grupo de procesos y los expone por API y vista propia; nunca se descargan de la red |
| Contenedores | Podman rootless **no incluido** (Fase 3 «si se aprueba»; no aprobado) |

## Fase 0 — MVP (implementado; pendiente probar el instalador en una instalación real)

Objetivo: crear labs aislados, conectar VMs entre sí y ver los nodos.

- [x] Roadmap y estructura del proyecto
- [x] Backend Axum con API REST y WebSockets
- [x] Supervisor por laboratorio (`unshare -Urnm`, sysfs fresco, `lo`)
- [x] Bridge por defecto `lab0` y creación de bridges
- [x] Veth y VLAN 802.1Q dentro del lab
- [x] VMs KVM: alta por ISO, disco qcow2, arranque/parada, tap al bridge
- [x] Conexión de VMs al mismo bridge (comunicación L2)
- [x] Topología SVG en vivo (polling 2 s) + inspector de nodos
- [x] Consola serial de la VM (lectura del log)
- [x] Preflight del sistema (unshare, KVM, qemu, módulos)
- [x] Instalador systemd con usuario `netlab` (script `install.sh`, probado en instalación real)
- [x] README y guía de uso

Criterios de aceptación del MVP:

1. `cargo run -- serve` arranca en `127.0.0.1:8787` sin privilegios.
2. Crear un lab levanta un supervisor y la UI no muestra interfaces del host.
3. Crear dos VMs y conectarlas a `lab0` las deja en la misma L2. _(verificado a nivel de taps esclavizados al mismo bridge; falta prueba con un ISO arrancando invitados)_
4. La topología refleja bridges, VMs y enlaces en ≤ 2 s. _(verificado con polling de 2 s en la UI)_
5. Detener/eliminar el lab no deja QEMU, taps ni netns vivos.

## Fase 1 — L2 completo y operación (parcial)

> Lo esencial de L2 (múltiples bridges, veth, VLAN, conexión de VM a bridge desde el
> inspector) está operativo, igual que el autoguardado y la restauración de laboratorios
> entre reinicios del backend. El resto de extras (estadísticas, rutas/ARP/DNS,
> plantillas de nodos, auditoría persistente) siguen pendientes.

- [x] Persistencia de laboratorios entre reinicios del backend: autoguardado en
      `labs/<id>/lab.json` tras cada cambio de topología y restauración automática al
      arrancar con los mismos ids/nombres, la topología L2 y las VMs detenidas con sus
      discos; el uplink debe reautorizarse y los discos de VMs arrancadas no se tocan.
      (No reconcilia procesos viejos: al parar el backend los supervisores mueren y el
      siguiente arranque crea supervisores nuevos.)
- Múltiples bridges y conexión de VM a bridge desde el inspector.
- Veth entre bridges, VLAN trunks, puertos trunk/access.
- Estadísticas de tráfico (bytes/paquetes, sparklines).
- Tabla de rutas, vecinos ARP y DNS del lab.
- Plantillas de nodos: router, switch, PC Linux.
- Consola serial mejorada (auto-scroll, descarga, expulsar ISO).
- Auditoría persistente y visor de eventos.

## Fase 2 — Uplink, terminal y seguridad (implementada)

- [x] Uplink autorizado: subcomando oculto `uplink-helper` ejecutado con `sudo -n`; crea
      veth host↔netns (`10.213.<hash>.0/30`), ruta por defecto en el lab y NAT opcional
      (iptables masquerade/forward). Valida root, PID del supervisor del lab, id e ifname.
      Estado en `/run/netlab-uplink/<lab>.json`; se limpia al borrar el lab.
- [x] Regla sudoers `NOPASSWD` limitada a `uplink-helper *` (instalada por `install.sh`).
- [x] Terminal PTY interactiva del lab (`/ws/labs/{id}/shell`) y del host
      (`/ws/host/shell?confirm=host`, con casilla + confirmación en la UI).
- [x] Token de sesión por arranque en `<home>/session.token` (0600), leído por el
      frontend nativo y el MCP; CSRF (`Origin`/`Sec-Fetch-Site`), CSP estricta,
      `X-Frame-Options`, `nosniff`, `no-store`; caducidad por inactividad con rotación de token.
- [x] Hardening systemd (`ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp`,
      `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`,
      `RestrictNamespaces=user net mnt` (allow-list: los labs necesitan user/net/mnt;
      `~` sería deny-list), `ProtectKernelTunables=no` para el
      `ip_forward` del uplink y los routers netns, `ProtectKernelModules/Logs`,
      `ProtectControlGroups`, `ProtectClock`, `UMask=0077`; `NoNewPrivileges=no` solo
      por el `sudo -n` del helper). El instalador crea `<estado>/isos`, valida la unidad
      con `systemd-analyze`, comprueba dependencias y reinicia el servicio con `restart`.
- [x] Export/import de laboratorios (JSON, con avisos) y backup/restauración de discos
      qcow2 desde el inspector (descarga con token, subida validando firma qcow2).
- [x] ISOs recordadas entre reinicios + directorio configurable con desplegable.

## Fase 3 — Laboratorio avanzado (implementada; contenedores no aprobados)

- [x] Múltiples NICs por VM (hasta 8) con bridge y MAC configurables; mover NICs entre
      bridges desde el inspector; un tap por NIC.
- [x] VNC: QEMU expone `-vnc unix:<vm>/vnc.sock` y el backend lo proxa por WebSocket
      para el cliente VNC nativo.
- [x] Cloud-init NoCloud (seed `cidata` con `xorriso`) y plantillas de VM (PC mínimo,
      doble NIC, servidor cloud-init).
- [x] Instantáneas de VM: en caliente vía QMP→HMP (`savevm`/`loadvm`/`delvm`) y en frío
      con `qemu-img snapshot`; gestor en el inspector.
- [x] Instantáneas de topología: guardar/listar/restaurar en un laboratorio nuevo.
- [x] Tests de integración (`tests/`, hoy divididos por dominio) con laboratorios descartables.
- [ ] Contenedores rootless (Podman) dentro del netns: **no incluido**; requiere
      aprobación explícita y no se ha aprobado.

## Fase 3.1 — Paneles flotantes y nodos movibles (implementada)

- [x] Terminales (shell del lab, shell del host, consola serial y VNC) como paneles
      flotantes independientes: arrastre por cabecera, redimensionado, z-order al
      enfocar, cierre con × y varios abiertos a la vez.
- [x] Los paneles siguen visibles al cambiar de vista; al cambiar de laboratorio se
      cierran los paneles del lab anterior (lab/serial/VNC) y se conserva el shell del host.
- [x] Nodos de topología (VMs, bridges e interfaces) arrastrables con posiciones libres
      por laboratorio, aristas que siguen al nodo, clic sin arrastre para seleccionar,
      persistencia en `localStorage` y botón ⟲ para restablecer la disposición.
- [x] Pan/zoom del lienzo y polling de 2 s siguen funcionando sin devolver los nodos a
      su posición automática.

## Fase 3.2 — Plugins de integración (implementada)

- [x] Sistema de plugins en `src/plugins.rs`: descubrimiento en `NETLAB_PLUGINS_DIR`,
      `<home>/plugins` y `plugins/` del cwd; manifiesto `plugin.json` con `id`, `name`,
      `version`, `description`, `entry`, `targets` (`lab`/`interface`/`bridge`/`vm`),
      `requires` (comandos en `PATH`) y `actions` con `timeout_secs` (`0` = sin límite).
- [x] Validación de manifiestos y del `entry` (relativo, dentro del plugin, ejecutable);
      plugins inválidos o con requisitos ausentes se listan como no disponibles con sus
      problemas.
- [x] Ejecución como proceso hijo sin shell, en sesión/grupo propio (`setsid`), con
      contexto JSON por stdin y variables `NETLAB_*`; salida stdout/stderr capturada
      (64 KiB por flujo, con marca de truncado), jobs en memoria (máx. 60) y estados
      `running`/`succeeded`/`failed`/`timeout`/`cancelled`.
- [x] Cancelación por grupo de procesos (SIGTERM → SIGKILL tras 1,5 s), cancelación de
      los jobs del laboratorio al borrarlo y de todos al apagar el backend; registro en
      auditoría del lab (`plugin:<id>/<acción>`).
- [x] API autenticada: `GET /api/plugins`, `POST /api/plugins/{id}/run`,
      `GET /api/plugins/jobs[?lab_id=]`, `GET /api/plugins/jobs/{job_id}`,
      `POST /api/plugins/jobs/{job_id}/cancel`.
- [x] Vista *Plugins* en la UI: tarjetas con descripción, requisitos, selector de
      objetivo, acciones, ejecuciones del laboratorio con salida en vivo, cancelación y
      refresco de objetivos al cambiar la topología.
- [x] Plugin de prueba `plugins/wireshark`: `open` (tcpdump en el netns vía
      `nsenter -U -n --preserve-credentials` → `wireshark -k -i -`), `capture`
      (captura de 5 s a `.pcap` en el lab) y `diagnose` (herramientas, sesión gráfica,
      enlaces del netns y taps de VM); objetivos lab/interface/bridge/vm. Si `dumpcap`
      del sistema no es ejecutable por el usuario, `open` prepara en
      `<home>/cache/wireshark-prefix` una copia 0755 de `wireshark`+`dumpcap` sin setuid
      ni capabilities (solo lee `stdin`); `diagnose` informa del estado de `dumpcap`.
- [x] `install.sh` copia los plugins del repo a `/home/netlab/.netlab-workstation/plugins`
      y añade al grupo `wireshark` (si existe) a `netlab` y al usuario que invoca `sudo`.
- [x] Tests de integración del sistema de plugins y del plugin Wireshark; documentación
      en README (manifiesto, API, seguridad y limitaciones de la GUI en systemd).
- [ ] Firma/hashes y aislamiento sandbox de plugins (no incluido: los plugins locales
      confían en el usuario del servicio, igual que el shell del host).

## Fase 3.3 — Calidad, documentación y git (implementada)

- [x] Documentación de módulo y elementos públicos en todos los módulos Rust
      (`//!`/`///`) y comentarios JSDoc en los módulos JS del frontend.
- [x] `cargo fmt` y `cargo clippy --all-targets -- -D warnings` limpios; simplificación de
      `sort_by` a `sort_by_key`, eliminación de `let _ =` innecesarios, extracción de
      `router()`, `resolve_plugin_target()` y `spawn_supervisor()` en helpers legibles.
- [x] Tests unitarios nuevos de plugins (límite de salida y UTF-8, validación de ids y
      comandos, carga de manifiestos válidos/inválidos) y alias de tipos en los tests de
      integración.
- [x] Configuración git del repositorio: rama `main`, `core.autocrlf=false`,
      `core.eol=lf`, `merge.conflictStyle=zdiff3`, `diff.algorithm=histogram`,
      `rerere.enabled=true`, `pull.rebase=true`; `.gitattributes`, `.editorconfig` y
      `.gitignore` (sin `target/`, estado local, capturas ni logs).
- [x] README con flujo de calidad (fmt/clippy/tests/`bash -n`),
      convenciones y guía breve para crear plugins.

## Fase 3.4 — Mejora de la interfaz (implementada)

- [x] Pulido visual: jerarquía de tipografía, tarjetas de estadísticas con acento por
      métrica, superficies de cristal, foco visible, selección de texto y scrollbars
      consistentes.
- [x] Topología más legible: nodos con degradado, etiquetas de enlace con contorno,
      aristas del nodo seleccionado resaltadas y lienzo adaptado a la altura de la vista.
- [x] Ajustes en dos columnas (preflight, exportar/importar e instantáneas frente a ISOs
      y zona de peligro).
- [x] Diseño adaptable con cajón lateral en móvil, tarjetas y tablas compactas; modales
      con scroll interno, foco atrapado, cierre con Escape y foco devuelto al abridor;
      toasts descartables con clic; auditoría con detalle ajustado.
- [x] Accesibilidad: enlace «Saltar al contenido», `aria-current` en la navegación,
      regiones `aria-live` para estado y avisos, etiquetas en botones de icono y
      animaciones reducidas si el sistema lo solicita.

## Fase 3.5 — Servidor MCP para agentes de IA (implementada)

- [x] Subcomando `mcp` (`src/mcp.rs`) que expone NetLab como servidor Model
      Context Protocol por stdio (JSON-RPC 2.0 en una línea por mensaje):
      `initialize`, `ping`, `tools/list` y `tools/call`, con notificaciones sin
      respuesta y errores de protocolo JSON-RPC (-32700/-32601/-32602) frente a
      fallos de herramienta con `isError: true`.
- [x] Cliente HTTP mínimo sobre `TcpStream` hacia `127.0.0.1:<puerto>` con el
      token de `<home>/session.token` y reintento único si el token rotó (401);
      toda acción pasa por la API existente con sus validaciones y auditoría.
- [x] Herramientas `netlab_*` para preflight, laboratorios (listar, estado,
      crear, borrar, exportar, importar), bridges, veth, VLAN, VMs (alta, baja,
      arranque, parada, attach, ISO, serial), instantáneas de VM y topología,
      uplink autorizado, plugins y sus ejecuciones, y ajustes/ISOs.
- [x] Tests unitarios del protocolo/HTTP/chunked y test de integración con el
      binario real (stdio → API → laboratorio descartable).
- [x] Documentación en README con configuración de cliente MCP y avisos de
      seguridad para acciones destructivas o con privilegios.

## Fase 3.6 — Nodos lógicos, cableado puerto a puerto y vista «Bajo el capó» (implementada)

- [x] Nodos lógicos canónicos en backend/supervisor: **equipo** (VM con subtipo PC,
      servidor o cloud-init), **router híbrido** (VM con ISO propia o router ligero en
      netns Linux sin VM), **switch híbrido** (bridge Linux o VM switch) e **Internet**
      (nodo uplink autorizado, presente desde el inicio).
- [x] Cableado puerto a puerto por arrastre o clic origen→destino; cada cable se
      materializa con tap/bridge, veth, veth movido a netns o bridge auxiliar
      (`nlaux…`) cuando un extremo es VM o Internet; limpieza al eliminar un cable
  (desde el inspector del cable, el puerto conectado o la tecla Supr, con confirmación)
  o al borrar un nodo.
- [x] Router netns con shell interactivo por WebSocket dentro de su netns y
      configuración de IPv4 por puerto, forwarding, ruta por defecto y NAT opcional.
- [x] Uplink autorizado en modo L2 (`--l2`): sin IP ni ruta impuestas en el lab; el
      supervisor asigna IP/ruta o esclaviza el extremo según el cable Internet.
- [x] Vista **Lógica** y vista **Bajo el capó** sincronizadas, ambas editables: crear
      bridges/veth/VLAN, esclavizar interfaces (`master`) y mantener los cables lógicos
      equivalentes. Las VLAN se mantienen de momento solo en «Bajo el capó».
- [x] Persistencia en `lab.json` v2 (`logical`: nodos, puertos, cables, roles,
      configuración de router y posiciones de ambas vistas), export/import,
      instantáneas de topología y síntesis compatible de lab.json v1.
- [x] API REST/WS, herramientas MCP, modales/acciones en español, tests unitarios e
      integración E2E del ciclo completo (nodos, cables, router, layout, restauración).
- [x] Inspector enriquecido: acción «Cambiar ISO» (modal) en las vistas Lógica y
      Bajo el capó, estados en español y telemetría de red por puerto/nodo (MAC e IP
      observadas en el netns del lab y en los routers netns; `LogicalPort.mac` y
      `LogicalPort.addresses`).

- [x] Imágenes qcow2 propias para VMs cloud: Alpine Cloud `tiny` offline con copia del
      qcow2 base, seed `cidata` (`hashed_passwd` SHA-512 para root/alpine, `lock_passwd: false`, `ssh_pwauth`) en CD-ROM y
      arranque sin NICs (`-nic none`); listado de `*.qcow2` en el directorio de ISOs.
- [x] Persistencia con apagado ordenado: *Detener* y el cierre del backend piden
      `system_powerdown` por ACPI para que el invitado sincronice archivos y
      configuración antes de salir, con SIGTERM/SIGKILL de respaldo.

## Fase 3.7 — Frontend nativo principal (implementado)

- [x] Subcomando `gui` con egui/eframe 0.38 (`glow`, X11/Wayland) en el mismo binario.
- [x] Cliente de la misma API REST/WebSocket con token de `<home>/session.token` y
      reintento tras 401; backend embebido con `run_until` y apagado ordenado, o
      conexión a un `serve` existente (`--connect-only`).
- [x] Vistas nativas: labs, topología lógica interactiva (arrastre, cableado, inspector,
      router netns), VMs/snapshots, red L2, terminales WebSocket (lab/host/routers/serial),
      auditoría, plugins y ajustes/preflight; confirmaciones en acciones destructivas.
- [x] VNC nativo RFB 3.8 sobre el WebSocket de QEMU, vista «Bajo el capó» con
      disposición automática y layout `hood` en servidor, subida en streaming de ISOs y
      discos/descarga atómica, y emulador de terminal VT/ANSI mínimo con teclado
      interactivo (`TERM=xterm-256color`).
- [x] Modularización del frontend nativo: `app/`, `views/` y `dialogs/` por archivo, con
      `api.rs` como reexportación fina de `crate::client` y pruebas unitarias propias.

## Fase 3.8 — Reorganización modular, tests y documentación (implementada)

Plan incremental en `docs/plan-reorganizacion.md`, sin cambios de comportamiento, API,
`lab.json` ni arquitectura de binario único:

- [x] Supervisor dividido en submódulos por dominio (`src/supervisor/`).
- [x] Validadores compartidos (`src/validate.rs`), cliente HTTP único (`src/client.rs`),
      MCP dividido por dominios (`src/mcp/tools/`) y cálculos puros separados
      (`src/supervisor/logical_model.rs`).
- [x] Frontend nativo modularizado y única interfaz del proyecto (fase 3.7).
- [x] Tests de integración divididos en `tests/common/mod.rs` + un archivo por dominio
      (`auth`, `topology`, `vms`, `uplink`, `plugins`, `mcp`), con pruebas unitarias del
      frontend nativo.
- [x] Documentación reorganizada: README como guía rápida, detalle por subsistema en
      `docs/`, e instrucciones de agentes (`AGENTS.md`, `CLAUDE.md`, Cursor y Copilot)
      alineadas con el frontend nativo.

## Fase 4 — Laboratorio realista ampliado (implementada)

- Catálogo de cables/medios, plano 2D y visor 3D orbital con conmutador `2D | 3D`,
  cámara con presets, zoom compartido y picking sincronizado con el inspector.
- Modelo retrocompatible de grosor/altura de pared, huella/altura y perfiles de
  equipo, ruta automática A* que prefiere puertas, evita EMI/potencia y suaviza
  codos, y herramientas de dibujo directas en ribbon con atajos.
- Evaluación física `Correcto`/`Degradado`/`Caído` con penalizaciones, simulación
  `tc netem` observable en `LabState.simulations`, errores `tc` expuestos y
  revalidación/reaplicación al cambiar conectores de puerto.
- Presupuesto en pestaña de documento propia con desperdicio de cable, margen
  comercial, edición rápida de costos y exportación CSV/JSON/Markdown; barra de
  estado con zoom unificado y ayuda truncada.

## No objetivos

- Tocar `wlan0`, `br0` o las VMs del host.
- Usar el daemon de Docker o libvirt del sistema.
- Depender de internet para la UI (fuentes del sistema).
- Exponer la API fuera de `127.0.0.1`.

## Riesgos conocidos

- Userns deshabilitados o módulos `veth`/`8021q` ausentes → preflight lo detecta.
- ISO sin soporte de consola serial → se requerirá VNC en fase 3.
- Un QEMU huérfano mantendría el netns vivo → `PR_SET_PDEATHSIG` (desde un hilo lanzador
  persistente, no desde el hilo efímero de la petición) + parada explícita.
- `NoNewPrivileges=yes` impediría que `sudo -n` ejecutase el helper de uplink; el
  servicio lo deja en `no` y compensa con usuario sin privilegios, `ProtectSystem=strict`
  y una regla sudoers limitada al subcomando `uplink-helper`.
- El hardening del servicio no debe bloquear `/proc/sys` (`ProtectKernelTunables=no`)
  ni usar el prefijo `~` en `RestrictNamespaces` (es una deny-list y bloquearía
  `unshare -Urnm`); debe ser `RestrictNamespaces=user net mnt`.
- Kernel actualizado sin reiniciar → módulos no coinciden (el preflight avisa).

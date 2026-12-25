# Documentación de NetLab Workstation

Documentación completa del proyecto **NetLab Workstation**: laboratorios de red
aislados con VMs QEMU/KVM y topología en vivo.

El README raíz (`../README.md`) es la guía rápida; esta carpeta profundiza en
cada subsistema del código y de la operación.

## Índice

| Documento | Contenido |
|---|---|
| [01-arquitectura.md](01-arquitectura.md) | Visión general, componentes, flujos, decisiones de diseño y mapa de módulos |
| [02-instalacion.md](02-instalacion.md) | Requisitos, uso en desarrollo, `install.sh`, servicio systemd y desinstalación |
| [03-cli.md](03-cli.md) | Subcomandos (`serve`, `gui`, `preflight`, `mcp`, `supervisor`, `uplink-helper`) y variables de entorno |
| [04-api.md](04-api.md) | API REST y WebSockets: autenticación, CSRF, errores, rutas y cuerpos |
| [05-modelo-datos.md](05-modelo-datos.md) | Tipos del protocolo, `lab.json`, layout del estado en disco y versiones |
| [06-supervisor-red.md](06-supervisor-red.md) | Supervisor por laboratorio, netns, L2, nodos lógicos, cables, routers, uplink, QEMU y snapshots |
| [07-frontend.md](07-frontend.md) | Frontend nativo principal (egui/eframe) y UI web legacy congelada |
| [08-plugins.md](08-plugins.md) | Manifiesto `plugin.json`, ciclo de vida de ejecuciones, API y plugin Wireshark |
| [09-mcp.md](09-mcp.md) | Servidor MCP por stdio, herramientas `netlab_*`, cliente y seguridad |
| [10-seguridad.md](10-seguridad.md) | Modelo de amenazas, aislamiento, tokens, CSRF, CSP, validación y límites |
| [11-tests-desarrollo.md](11-tests-desarrollo.md) | Tests unitarios y de integración por dominio, comandos de calidad, convenciones y Git |
| [12-roadmap.md](12-roadmap.md) | Fases implementadas, no objetivos y riesgos conocidos |
| [plan-reorganizacion.md](plan-reorganizacion.md) | Plan incremental de reorganización de módulos, tests y documentación |

## Resumen ejecutivo

- **Backend**: Rust 2021 + Axum 0.8 + Tokio; un único binario
  `netlab-workstation`.
- **Frontend**: cliente nativo de escritorio en Rust con **egui/eframe** (`gui`),
  activo y mantenido; consume la misma API local. La UI web HTML/CSS/JS embebida
  con `rust-embed` (xterm.js y noVNC vendorizados) queda como **legacy congelada**
  de respaldo.
- **Aislamiento**: un proceso supervisor por laboratorio dentro de
  `unshare -Urnm` (user + mount + net namespace). El host no se toca.
- **Virtualización**: `qemu-system-x86_64` directo dentro del netns, sin
  libvirt, Docker ni Podman.
- **Red**: bridges, veth, VLAN 802.1Q, taps por NIC, router ligero en netns
  anidado y uplink autorizado L2/L3 mediante helper root acotado por sudoers.
- **Persistencia**: `<home>/labs/<id>/lab.json` (versión 2, 0600) con
  autoguardado y restauración al arrancar; discos qcow2, instantáneas de
  topología, ajustes e ISOs recientes en `<home>`.
- **Interfaz**: dos vistas sincronizadas (**Lógica** y **Bajo el capó**),
  topología movible, terminal VT/ANSI y VNC nativos, explorador clásico de la
  biblioteca de recursos (`<home>/recursos`), subida de ISOs y backups de discos.
- **Extensiones**: plugins locales con manifiesto y servidor MCP por stdio.
- **Seguridad**: bind solo en `127.0.0.1`, token de sesión 0600, CSRF, CSP
  estricta, caducidad por inactividad y validación de nombres/rutas.
- **Tests**: unitarios por módulo (incluido el frontend nativo) e integración
  E2E divididos por dominio en `tests/` sobre `tests/common/mod.rs`.
- **Licencia**: AGPL-3.0-or-later.

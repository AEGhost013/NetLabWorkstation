# Plan de reorganización de NetLab Workstation

Plan incremental para reducir el tamaño de los módulos monolíticos y mejorar la
navegabilidad del código **sin cambiar comportamiento, contrato de la API,
formato de `lab.json` ni la arquitectura de un único binario**.

> **Decisión de producto (frontend):** el **frontend nativo** `gui`
> (`src/native/`, egui/eframe) es la única interfaz y el foco de mantenimiento
> y evolución del proyecto.

## Diagnóstico

| Área | Volumen | Observación |
|---|---|---|
| Rust backend + nativo | ~17.500 líneas en 24 archivos | Un solo crate, un binario con subcomandos |
| Tests | ~37 unitarios + 12 E2E | Todos los E2E en un único `tests/integration.rs` (2.086 líneas) |
| Docs | README 780 + 13 docs (~3.500) | Duplicación entre README, `roadmap.md`, `docs/` y reglas de agentes |

Puntos calientes:

1. `src/supervisor.rs` (4.764 líneas): un único `impl Sup` con ~59 métodos que
   mezcla L2, QEMU/QMP/VNC, nodos lógicos, cables, routers netns, uplink,
   validación y auditoría.
2. `src/server.rs` (1.845 líneas): router, seguridad, handlers REST, discos y
   WebSockets en un mismo archivo.
3. `src/manager.rs` (1.160 líneas): ciclo de vida, RPC, persistencia,
   snapshots de topología, export/import, ISOs y uplink.
4. Duplicación: validadores de componentes en `server.rs`, `manager.rs` y
   `supervisor.rs`; dos clientes HTTP con token (`mcp.rs` y `native/api.rs`);
   `mcp.rs` con herramientas y despacho en bloques de ~400 líneas.
5. Frontend nativo (**única interfaz**): `app.rs`, `dialogs.rs` y `views.rs`
   son monolitos por área; es el objetivo de mantenimiento y evolución.
6. Tests: `tests/integration.rs` mezcla helpers y 12 escenarios largos.
7. Docs: `roadmap.md` y `docs/12-roadmap.md` divergen; README asume detalles
   que ya están en `docs/`.
8. Higiene: mantener las claves SSH (`github`, `github.pub`) fuera del control
   de versiones; nunca commitear la clave privada.

## Restricciones

- Cero cambios de comportamiento, API REST, formato de `lab.json`, nombres de
  sockets o contrato con el supervisor/frontend nativo.
- No introducir crates, Node, pasos de build ni interfaz web.
- No crear un workspace de Cargo: el binario único es una decisión deliberada.
- Cada fase en su rama y PR, con `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test` y `bash -n` verdes.

## Fases

### Fase 0 — Higiene previa (1 PR pequeño)

- Sacar `github`/`github.pub` del árbol de trabajo o ignorarlos en
  `.gitignore`; no commitear jamás la clave privada.
- Definir la fuente de verdad de docs (`roadmap.md` como histórico completo y
  `docs/12-roadmap.md` como resumen enlazado, o fusionarlos) y actualizar
  `AGENTS.md`, `CLAUDE.md`, reglas de Cursor y Copilot sobre esa base.

### Fase 1 — Módulos de dominio en el backend (solo mover código)

Estructura objetivo:

```
src/
  supervisor/
    mod.rs        # Sup, run(), dispatch(), mutex y auditoría
    l2.rs         # bridges, veth, VLAN, taps, master, links
    vms.rs        # alta/arranque/parada, NICs, discos, cloud-init
    qemu.rs       # spawn, QMP, HMP, VNC, snapshots de VM
    logical.rs    # nodos lógicos, puertos, cables, layout, estado
    routers.rs    # routers netns, IPs, forwarding, NAT
    uplink.rs     # integración del uplink en el supervisor
    netns.rs      # helpers ip/nsenter/sysfs/validación de interfaz
  server/
    mod.rs        # run(), AppState, router()
    middleware.rs # auth, CSRF, headers, Host/Origin
    handlers/     # labs, vms, network, logical, plugins, isos, ws
  manager/
    mod.rs        # LabManager y API pública
    lifecycle.rs  # crear/borrar/restaurar/spawn supervisor
    persist.rs    # lab.json, autoguardado, topología
    snapshots.rs  # instantáneas de topología
    isos.rs       # export/import, ISOs, ajustes
  validate.rs     # validadores compartidos (ids, nombres, rutas)
  client.rs       # cliente HTTP+tóken con reintento 401, compartido por mcp y native
  plugins/        # mod, manifest, runner, manager
  mcp/            # mod, rpc, tools (esquemas), dispatch
```

- `supervisor/*` accede a los campos privados de `Sup` por ser submódulo hijo;
  no hace falta exponer nada interno.
- Los `#[cfg(test)]` se mueven con su código.
- Verificación: diff mecánico; no cambia lógica.

### Fase 2 — Romper acoplamientos internos

- Unificar validación en `src/validate.rs` y eliminar copias locales.
- Unificar el cliente HTTP (`mcp.rs` y `native/api.rs`).
- Dividir `mcp::tools()` y `call_tool` por dominios.
- Separar en `logical.rs` los cálculos puros de los efectos de red/nsenter.
- Añadir tests unitarios para funciones puras y validadores compartidos.

### Fase 3 — Frontend nativo (única interfaz)

Objetivo: mantener y evolucionar `src/native/` como única interfaz del
proyecto.

- `app.rs`: separar estado/`Msg`/canal de polling del bucle `eframe::App`
  (`app/mod.rs` + submódulos por área).
- `views.rs`: un submódulo por vista (labs, máquinas/snapshots, red, terminal,
  auditoría, plugins, ajustes).
- `dialogs.rs`: un archivo por diálogo o familia de diálogos.
- Mantener `api.rs` como reexportación fina de `crate::client` y no duplicar
  lógica de red, auth ni validaciones en el cliente.
- Completar la paridad funcional: VNC nativo, vista «Bajo el capó», subida de
  ISOs/discos y emulador de terminal.
- Añadir pruebas propias del cliente nativo (lógica pura de estado/formato de
  respuestas y, si es viable, pruebas de integración del subcomando `gui`).

### Fase 4 — Interfaz nativa única

- No existe una segunda interfaz web: toda mejora funcional y de presentación
  va al frontend nativo (`src/native/`).
- El backend sirve únicamente la API REST/WebSocket local.

### Fase 5 — Tests y documentación

- `tests/integration.rs` → `tests/common/mod.rs` + `tests/<dominio>.rs`.
- Reorganizar README y mover detalle a `docs/`; reflejar el frontend nativo
  como única interfaz.
- Actualizar `docs/01-arquitectura.md` y `AGENTS.md` con el nuevo árbol y la
  política de mantenimiento del frontend nativo.
- Todas las pruebas nuevas de interfaz se orientan al frontend nativo.

## Orden y entregables

| PR | Contenido | Riesgo | Estado |
|---|---|---|---|
| 1 | Higiene repo + docs base | Muy bajo | Hecho (`.gitignore` de claves SSH, docs base) |
| 2 | `supervisor/` (solo movimiento) | Medio (archivo grande, mecánico) | Hecho (`refactor/supervisor-modular`) |
| 3 | `server/`, `manager/`, `validate.rs`, `client.rs` | Bajo/medio | Hecho: validadores, cliente y `logical_model`; `server.rs`/`manager.rs` se mantienen únicos y cohesivos |
| 4 | `plugins/`, `mcp/` | Bajo | Hecho: `mcp/` dividido por dominios; `plugins.rs` se mantiene único |
| 5 | Frontend nativo: modularización (`app/views/dialogs`) | Bajo/medio | Hecho (`refactor/native-frontend-modular`) |
| 6 | Paridad nativa: VNC, «Bajo el capó», ISOs/discos, terminal | Medio | Hecho (misma rama) |
| 7 | Tests + docs (enfoque nativo; web solo no-regresión) | Bajo | Hecho (`refactor/tests-docs`) |
| 8 | Interfaz nativa única y versión 1.2 | Bajo | Hecho |

Cada PR debe compilar y pasar la batería completa. Si un movimiento exige
cambiar lógica, se parte en un PR aparte para que el diff siga siendo
revisable.

## Riesgos y decisiones

- Mover `supervisor.rs` en un solo PR produce un diff grande; alternativa:
  partirlo en 3 PRs (L2+helpers, VMs/QEMU, lógica/routers) con imports
  temporales.
- No trocear en crates, no introducir traits/abstracciones nuevas ni
  reescribir la lógica de cables/netns. El objetivo es navegabilidad.
- Los cambios en el frontend nativo requieren recompilar el binario y reiniciar
  la instancia; los tests E2E cubren API y red, no la UI.
- Partir de una rama `refactor/...`; las claves SSH no forman parte del repo.
- `server.rs`, `manager.rs` y `plugins.rs` permanecen como módulos únicos
  cohesivos por decisión de esta iteración: no son una división pendiente.
  Si crecen, se extraerán helpers o submódulos concretos sin cambiar contratos.
- El emulador VT/ANSI y el cliente VNC nativos son funcionales pero mínimos
  (alcance documentado en `docs/07-frontend.md`); no requieren una reescritura
  para mantener la estructura modular. Tampoco hay pruebas E2E del subcomando
  `gui` en esta iteración: la cobertura nativa es unitaria y la API se prueba
  con los E2E por dominio.

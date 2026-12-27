# Tests, calidad y desarrollo

## Comandos obligatorios antes de terminar un cambio

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
for f in assets/*.js; do node --check "$f"; done
bash -n install.sh plugins/wireshark/run
```

Y para actualizar el binario con assets embebidos:

```bash
cargo build --release
```

El frontend activo y mantenido es el **nativo** (`src/native/`, egui/eframe);
sus pruebas unitarias viven en `#[cfg(test)]` dentro de sus módulos. La **UI web**
(`assets/*.js`) es legacy y está congelada: `node --check` se mantiene solo como
comprobación de no-regresión de sintaxis, no como objetivo de refactor o de
pruebas nuevas de interfaz.

## Tests unitarios

Están en `#[cfg(test)]` dentro de los módulos. Cubren, entre otros:

- **validación compartida** (`validate.rs`): ids, componentes de ruta, nombres de
  VM/nodo/interfaz/instantánea y archivos de subida;
- **ajustes/ISOs** (`settings.rs`): directorio, listado de `*.iso`/`*.qcow2`,
  recuerdo y deduplicación de ISOs recientes;
- **cliente HTTP compartido** (`client.rs`): cabecera de token, URLs de
  WebSocket, reintento 401, subida en streaming de ISOs/discos y descarga atómica
  con servidor HTTP local de prueba;
- **MCP** (`mcp/`): protocolo JSON-RPC, inicialización, catálogo de herramientas,
  validación de argumentos y errores;
- **plugins** (`plugins.rs`): límites de salida sin partir UTF-8, ids/comandos
  válidos, carga de manifiestos (incluidos `entry` con `..` y JSON inválido),
  requisitos;
- **cloud-init y supervisor** (`supervisor/`): seed `alpine-tiny`, normalización
  de perfiles y contraseña obligatoria, MAC/nombres, parseo HMP, firma qcow2,
  puertos/nombres deterministas y ARP;
- **frontend nativo** (`src/native/`): emulador VT/ANSI (`term_emu.rs`), teclado
  del terminal (`terminal.rs`), cliente RFB/VNC con handshake y framebuffer `Raw`
  (`vnc.rs`), disposición automática de «Bajo el capó» (`views/hood.rs`),
  formateadores de estado/tamaños/rutas (`app/format.rs`), paletas/tokens, contraste
  WCAG de los temas integrados, resolución de Sistema/acento y carga de temas
  personalizados (`app/theme.rs`), pestañas y verbos de confirmación (`app/state.rs`)
  y builders puros de formularios (`dialogs/forms.rs`). Los ajustes de tema/acento y
  su compatibilidad con `iso_dir` se cubren en `src/settings.rs` y `tests/vms.rs`.

## Tests de integración (`tests/`)

Cada archivo de dominio es una crate de pruebas independiente que declara
`mod common;`. Los helpers compartidos viven en `tests/common/mod.rs`:

| Archivo | Cobertura principal |
|---|---|
| `tests/auth.rs` | Autenticación, token, CSRF, cabeceras de seguridad y rutas de la UI web |
| `tests/topology.rs` | Ciclo de vida L2 (bridges, veth, VLAN, multi-NIC), autoguardado/restauración en `lab.json` v2 y topología lógica con routers netns, cables y layout |
| `tests/vms.rs` | VM real QEMU/KVM, cloud-init Alpine sin red, borrado de VM/nodo sin restos, consola serial, snapshots en caliente/frío y backup/restauración de disco |
| `tests/uplink.rs` | Fallo limpio del uplink sin autorización/regla sudoers |
| `tests/plugins.rs` | Sistema de plugins (manifiestos, objetivo inválido, cancelación, timeout) y plugin Wireshark (diagnóstico, objetivo VM, captura de 1 s y copia privada de `dumpcap`) |
| `tests/mcp.rs` | Servidor MCP por stdio contra la API real |

Los tests de integración arrancan el **binario real**
(`CARGO_BIN_EXE_netlab-workstation`) con:
- `NETLAB_HOME` temporal (`netlab-it-<pid>-<tag>`),
- puerto TCP libre,
- `serve --port <p> --no-open`,
- `NETLAB_IDLE_SECS=3600`, `RUST_LOG=warn`.

Hablan HTTP crudo por `TcpStream` (método, ruta, token, cuerpo, cabeceras) y
leen el token de `<home>/session.token`, igual que la UI. No requieren root.
Si el entorno no permite `unshare -Urnm`, QEMU/KVM o los requisitos del plugin
Wireshark, los casos afectados se omiten o avisan (leer el motivo antes de
darlos por fallidos).

Variables útiles en tests:

| Variable | Efecto |
|---|---|
| `NETLAB_TEST_ISO=/ruta/iso` | El test de VM verifica el arranque por consola serial |
| `NETLAB_CAPTURE_SECS=1` | Acorta la captura de prueba del plugin Wireshark |
| `NETLAB_PLUGINS_DIR=...` | Sustituye los directorios de plugins (los tests de plugins lo usan para plugins sintéticos) |

### Helpers de `tests/common/mod.rs`

- `Server::start(tag)` / `start_with_env(tag, env)` crea un `NETLAB_HOME`
  temporal y arranca el servidor; espera `session.token` y `/api/health`.
- `Server::start_existing(home)` reutiliza un home (para probar restauración
  tras reinicio).
- `stop_preserving_home()` mata el proceso sin borrar el home y espera a que
  los supervisores detecten la muerte del padre.
- Helpers `api(method, path, body)`, `request(...)` y `raw_request(...)` para
  peticiones crudas.
- Los laboratorios creados son descartables y se limpian al terminar.

## Convenciones de código

### Rust

- Documentar cada módulo con `//!` y los elementos públicos con `///`
  explicando contrato, errores y efectos laterales.
- `rustfmt` y `clippy -D warnings` limpios.
- Evitar `unwrap()` en rutas de ejecución; usar `anyhow`/`Context` con mensajes
  en español.
- La API convierte errores de validación en 400 y «no encontrado» en 404 en
  `server.rs`.
- Estado mutable del supervisor protegido por `Mutex`; no bloquear en
  operaciones largas si se puede preparar el trabajo antes.
- Procesos hijos importantes deben morir con el padre (`PR_SET_PDEATHSIG`);
  los QEMU se lanzan desde el hilo persistente `qemu_spawner`.
- Cerrar descriptores y eliminar sockets/taps en rutas de error y parada.

### Frontend

- El **frontend nativo** (`src/native/`, egui/eframe) es el cliente activo y el
  foco de mantenimiento; añade mejoras funcionales y pruebas ahí.
- La **UI web** (`assets/*.js`) es **legacy y está congelada**: no refactorizar
  su estructura ni añadir funcionalidades. Solo tocar por seguridad,
  compatibilidad con la API existente o fallos bloqueantes.
- Cada archivo web es un IIFE en modo estricto que amplía `window.NL`; no añadas
  frameworks ni pasos de compilación.
- Todo dato dinámico de la UI web debe pasar por `NL.esc()` antes de insertarse
  como HTML, y las URLs por `encodeURIComponent`/`NL.enc`; la API se llama con
  `NL.api` y los WebSockets con `NL.wsUrl`.
- Mantén la UI, los textos, los comentarios y los mensajes de error en español.
- No edites `assets/vendor/` ni `assets/novnc/` salvo que actualices la versión
  vendorizada de forma deliberada y lo documentes.

### Shell / instalador

- `install.sh` y `plugins/wireshark/run` con sintaxis Bash válida (`bash -n`).
- Indentación de 2 espacios en JS/HTML/CSS/JSON/shell y 4 en Rust
  (`.editorconfig`).

## Git y estilo

- Trabaja siempre en una rama separada de `main` (`feat/...` o `fix/...`); no
  commitees directamente en `main`.
- Al terminar, sube la rama a `origin` (`git push -u origin <rama>`) y abre un
  pull request hacia `main`; si `gh` no está disponible, deja la URL de
  comparación en la respuesta. No hagas push directo a `main`.
- Commits atómicos y en español, con cuerpo si el cambio no es trivial.
- LF para todo el texto (`.gitattributes`, `core.autocrlf=false`).
- No commitear `target/`, `.netlab-workstation/`, `*.pcap`, `plugin-output/`,
  logs, temporales ni las claves SSH locales (`github`, `github.pub`).
  Comprobar `git status --porcelain` antes de commitear.
- No reescribir historia ni hacer `git push --force` salvo petición explícita.

## Documentación

Mantener actualizados los documentos afectados por un cambio:
`README.md`, `roadmap.md`, `AGENTS.md`, `docs/` y los comentarios
`//!`/`///`/JSDoc. El plan de reorganización incremental está en
[plan-reorganizacion.md](plan-reorganizacion.md).

## Licencia

Proyecto open source bajo **AGPL-3.0-or-later** (ver `LICENSE` y `Cargo.toml`).
No cambiar la licencia ni añadir dependencias incompatibles; los avisos de
`assets/vendor/` y `assets/novnc/` se conservan. Cualquier contribución
aceptada se entiende licenciada bajo los mismos términos salvo pacto escrito
con el titular.

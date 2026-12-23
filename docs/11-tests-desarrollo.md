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

## Tests unitarios

Están en `#[cfg(test)]` dentro de los módulos. Cubren, entre otros:

- ajustes/ISOs: validación de directorio, listado de `*.iso`/`*.qcow2`,
  recuerdo y deduplicación de ISOs recientes (`settings.rs`);
- plugins: límites de salida sin partir UTF-8, ids/comandos válidos, carga de
  manifiestos (incluidos `entry` con `..` y JSON inválido), requirements;
- cloud-init: generación del seed `alpine-tiny` (usuarios `root`/`alpine`,
  `hashed_passwd`, `ssh_pwauth`, sin `chpasswd`), normalización de perfiles y
  exigencia de contraseña en Alpine Tiny;
- validación de nombres de subida de ISOs (`iso_upload_name`);
- helpers del supervisor (MAC, nombres, parseo de snapshots HMP, etc.).

## Tests de integración (`tests/integration.rs`)

Arrancan el **binario real** (`CARGO_BIN_EXE_netlab-workstation`) con:
- `NETLAB_HOME` temporal (`netlab-it-<pid>-<tag>`),
- puerto TCP libre,
- `serve --port <p> --no-open`,
- `NETLAB_IDLE_SECS=3600`, `RUST_LOG=warn`.

Hablan HTTP crudo por `TcpStream` (método, ruta, token, cuerpo, cabeceras) y
leen el token de `<home>/session.token`, igual que la UI. No requieren root.
Si el entorno no permite `unshare -Urnm`, QEMU/KVM o los requisitos del plugin
Wireshark, los casos afectados se omiten o avisan (leer el motivo antes de
darlos por fallidos).

Cobertura principal:

- autenticación, CSRF, cabeceras de seguridad;
- ciclo de vida de topología: bridges, veth, VLAN, multi-NIC, cloud-init,
  export/import, instantáneas de topología;
- autoguardado en `lab.json` v2 con `logical` y restauración tras reiniciar el
  backend (nodos lógicos, cables, routers netns, posiciones, configuración de
  router con IPv4 por puerto, master L2);
- VM real: arranque, consola serial, snapshots en caliente y en frío,
  backup/restauración de disco;
- fallo limpio del uplink sin autorización;
- plugins: descubrimiento, manifiestos inválidos, plugin no disponible,
  cancelación, timeout y plugin Wireshark (diagnóstico, objetivo VM y captura
  de prueba de 1 s) contra un netns real.

Variables útiles en tests:

| Variable | Efecto |
|---|---|
| `NETLAB_TEST_ISO=/ruta/iso` | El test de VM verifica el arranque por consola serial |
| `NETLAB_CAPTURE_SECS=1` | Acorta la captura de prueba del plugin Wireshark |
| `NETLAB_PLUGINS_DIR=...` | Sustituye los directorios de plugins (los tests de plugins lo usan para plugins sintéticos) |

## Estructura de los tests de integración

- `Server::start(tag)` / `start_with_env(tag, env)` crea un `NETLAB_HOME`
  temporal y arranca el servidor; espera `session.token` y `/api/health`.
- `Server::start_existing(home)` reutiliza un home (para probar restauración
  tras reinicio).
- `stop_preserving_home()` mata el proceso sin borrar el home y espera a que
  los supervisores detecten la muerte del padre.
- Helpers `api(method, path, body)` y `request(...)` para peticiones crudas.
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

- Cada archivo es un IIFE en modo estricto que amplía `window.NL`; sin
  frameworks ni build.
- Todo dato dinámico pasa por `NL.esc()`; URLs con `encodeURIComponent`/`NL.enc`.
- API con `NL.api`; WebSockets con `NL.wsUrl`.
- UI, textos, comentarios y errores en español.
- No editar `assets/vendor/` ni `assets/novnc/` salvo actualización deliberada
  y documentada.

### Shell / instalador

- `install.sh` y `plugins/wireshark/run` con sintaxis Bash válida
  (`bash -n`).
- Indentación de 2 espacios en JS/HTML/CSS/JSON/shell y 4 en Rust
  (`.editorconfig`).

## Git y estilo

- Rama `main`; no hay remoto configurado. **No añadir un remoto** sin URL del
  usuario.
- Commits atómicos y en español, con cuerpo si el cambio no es trivial.
- LF para todo el texto (`.gitattributes`, `core.autocrlf=false`).
- No commitear `target/`, `.netlab-workstation/`, `*.pcap`, `plugin-output/`,
  logs ni temporales.
- Comprobar `git status --porcelain` antes de commitear.
- No reescribir historia ni hacer `git push` salvo petición explícita.

## Documentación

Mantener actualizados los documentos afectados por un cambio:
`README.md`, `roadmap.md`, `AGENTS.md`, `docs/` y los comentarios
`//!`/`///`/JSDoc.

## Licencia

Proyecto open source bajo **AGPL-3.0-or-later** (ver `LICENSE` y `Cargo.toml`).
No cambiar la licencia ni añadir dependencias incompatibles; los avisos de
`assets/vendor/` y `assets/novnc/` se conservan. Cualquier contribución
aceptada se entiende licenciada bajo los mismos términos salvo pacto escrito
con el titular.

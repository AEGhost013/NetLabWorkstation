# NetLab Workstation — instrucciones para Claude Code

@AGENTS.md

Este repositorio usa `AGENTS.md` como fuente única de instrucciones para
agentes. Léelo antes de tocar código: contiene el mapa del proyecto, las reglas
de aislamiento de red, los comandos de calidad y las convenciones de Rust,
frontend, plugins y git.

Resumen mínimo:

- No tocar la red del host (`wlan0`, `br0`, bridges/taps del host) ni usar
  Docker/Podman/libvirt.
- Probar siempre con `NETLAB_HOME` temporal; no borrar estado real del usuario.
- Antes de terminar: `cargo fmt --check`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test`, `node --check` de `assets/*.js` y `bash -n` de los
  scripts.
- Mantén la estructura modular actual (ver «Estructura y cómo mantenerla» en
  `AGENTS.md`): frontend nativo en `src/native/`, UI web congelada, tests por
  dominio y documentación sincronizada.
- UI, comentarios, documentación y commits en español.

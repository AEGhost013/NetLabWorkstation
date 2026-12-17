# Instrucciones para GitHub Copilot

La guía completa para agentes está en [`AGENTS.md`](../AGENTS.md). Léela antes
de proponer cambios.

Puntos imprescindibles:

- NetLab Workstation crea laboratorios aislados con `unshare -Urnm`, netns
  nativo y QEMU directo. No introduzcas Docker, Podman ni libvirt, y no toques
  las interfaces del host (`wlan0`, `br0`, bridges o taps ajenos).
- Backend Rust/Axum + frontend HTML/CSS/JS sin build (IIFE que amplían
  `window.NL`, assets embebidos con `rust-embed`). Textos y comentarios en
  español.
- Escapa todo dato dinámico con `NL.esc()` en el frontend y valida ids/rutas en
  el backend.
- Pruebas con `NETLAB_HOME` temporal; no uses ni borres el estado real del
  usuario.
- Antes de dar un cambio por bueno: `cargo fmt --check`, `cargo clippy
  --all-targets -- -D warnings`, `cargo test`, `node --check assets/*.js` y
  `bash -n install.sh plugins/wireshark/run`.

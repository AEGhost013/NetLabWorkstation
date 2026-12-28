# Instrucciones para GitHub Copilot

La guía completa para agentes está en [`AGENTS.md`](../AGENTS.md). Léela antes
de proponer cambios.

Puntos imprescindibles:

- NetLab Workstation crea laboratorios aislados con `unshare -Urnm`, netns
  nativo y QEMU directo. No introduzcas Docker, Podman ni libvirt, y no toques
  las interfaces del host (`wlan0`, `br0`, bridges o taps ajenos).
- Backend Rust/Axum y frontend nativo egui/eframe (`src/native/`), ambos en el
  mismo binario. No hay UI web ni assets JS. Textos y comentarios en español.
- Añade mejoras y pruebas al frontend nativo; valida ids/rutas en el backend.
- Mantén la estructura modular actual (ver «Estructura y cómo mantenerla» en
  `AGENTS.md`): nuevas vistas/diálogos/tests en su archivo, sin duplicar
  validadores ni cliente HTTP y actualizando el mapa de docs al añadir módulos.
- Pruebas con `NETLAB_HOME` temporal; no uses ni borres el estado real del
  usuario.
- Antes de dar un cambio por bueno: `cargo fmt --check`, `cargo clippy
  --all-targets -- -D warnings`, `cargo test` y `bash -n install.sh
  plugins/wireshark/run`.

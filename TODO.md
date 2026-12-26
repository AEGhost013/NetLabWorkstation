# TODO

- [x] Bloquear la navegación de foco de `egui` (`Tab`, flechas y `Esc`) cuando la terminal tiene foco y añadir soporte DECCKM (`CSI ? 1 h/l`) y bracketed paste (`CSI ? 2004 h/l`) en `TermEmu`.
- [ ] Añadir selección de texto con ratón (arrastre, doble clic y menú contextual), copia (`Ctrl+Shift+C`, `Ctrl+C` con selección, botón Copiar) y pegado (`Ctrl+V`, `Ctrl+Shift+V`, botón Pegar) en la terminal nativa.
- [ ] Añadir pruebas unitarias y verificar `cargo fmt`, `cargo clippy` y `cargo test`.

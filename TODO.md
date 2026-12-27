# TODO — Seguimiento de tareas

## Apariencia de nodos de la topología (color e icono) y edición in-place

- [x] Backend, supervisor, API, cliente y MCP: campos `color`/`icon` en `LogicalNode`, validación, `Request::SetNodeAppearance`, `POST /api/labs/{id}/nodes/{node}/appearance`, `netlab_set_node_appearance`, persistencia y tests.
- [x] Frontend nativo: controles de color e icono en el alta de nodo y diálogo de apariencia desde el inspector y el menú contextual; dibujo del lienzo y explorador con icono/color personalizados.
- [x] Renombrado in-place en la cabecera del Inspector (lápiz al hover, `TextEdit` con foco, Intro/perder foco confirma, Esc cancela, valida no vacío) con `Request::RenameNode`, `POST .../rename` y persistencia.
- [x] Modelo visual `NodeVisual` (`custom_color: Option<Color32>`, `custom_icon: Option<NodeIcon>`) y selectores compactos de muestras de color e iconos en el Inspector, aplicados al instante en lienzo y explorador.
- [x] Documentación sincronizada (`README.md`, `docs/`) y verificación completa.

---

# TODO — Explorador de recursos

- [x] Backend y supervisor: modelo `SharedFolder`, validación, virtfs 9p en QEMU, RPC y API REST (`GET`/`PUT /api/labs/{id}/vms/{name}/shared-folders`), persistencia/restauración/exportación.
- [x] Cliente Rust y frontend nativo: campos en «Nueva VM», diálogo «Carpetas compartidas…» en VM existentes, selector de biblioteca/carpeta del host y ayuda con el comando de montaje 9p.
- [x] Servidor MCP: `netlab_add_vm` con `shared_folders` y herramienta `netlab_set_vm_shared_folders`.
- [x] Tests unitarios y E2E (validación, args QEMU, API/persistencia, proceso QEMU con `-virtfs`) y documentación sincronizada.

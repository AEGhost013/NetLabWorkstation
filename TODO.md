# TODO — Carpetas compartidas en VMs (virtio-9p)

- [x] Backend y supervisor: modelo `SharedFolder`, validación, virtfs 9p en QEMU, RPC y API REST (`GET`/`PUT /api/labs/{id}/vms/{name}/shared-folders`), persistencia/restauración/exportación.
- [x] Cliente Rust y frontend nativo: campos en «Nueva VM», diálogo «Carpetas compartidas…» en VM existentes, selector de biblioteca/carpeta del host y ayuda con el comando de montaje 9p.
- [ ] Servidor MCP: `netlab_add_vm` con `shared_folders` y herramienta `netlab_set_vm_shared_folders`.
- [ ] Tests unitarios y E2E (validación, args QEMU, API/persistencia, proceso QEMU con `-virtfs`) y documentación sincronizada.

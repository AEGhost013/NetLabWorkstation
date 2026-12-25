# Diagnóstico del laboratorio de pruebas vía MCP de NetLab

Fecha: 2026-12-25

## Estado de los problemas del MCP

Los problemas que afectaban al uso del MCP quedaron corregidos:

1. **Backend/puerto incorrecto en la configuración del cliente.**
   - La configuración de OpenCode se actualizó para usar
     `NETLAB_HOME=/tmp/opencode/netlab-dev` y el puerto del backend activo
     (`--port 34349`), que es el que sirve «Laboratorio de pruebas».
   - Además, el backend (`serve` y la GUI con backend embebido) publica ahora su
     puerto activo en `<home>/backend.port`, y el servidor MCP lo usa como
     alternativa si el `--port` configurado no responde o rechaza el token de
     ese `NETLAB_HOME`. Esto evita que un puerto `8787` ocupado por el servicio
     del sistema (otro usuario/home) deje al MCP en `401`.
   - Hay que reiniciar la sesión/cliente que tenga arrancado el proceso MCP
     antiguo para que cargue la nueva configuración y el binario recompilado.

2. **Argumento de `netlab_get_lab`: es `lab_id`, no `id`.**
   No era un defecto del MCP: todas las herramientas de laboratorio usan
   `lab_id` (el `id` que devuelve `netlab_list_labs` se pasa como `lab_id`).
   El esquema y la documentación mantienen ese contrato.

3. **Falta de escritura en la consola serial.**
   Se añadió la herramienta MCP `netlab_send_vm_serial`
   (`lab_id`, `name`, `data` de 1–8192 bytes) y la ruta
   `POST /api/labs/{id}/vms/{name}/serial`. Envía los bytes tal cual al
   `term.sock` de la VM en ejecución (incluir `\n` para Enter). No registra la
   entrada en la auditoría del laboratorio, igual que la terminal interactiva.

## Diagnóstico del laboratorio (no modificado)

El laboratorio **«Laboratorio de pruebas»** (`lab_id: b5a6a585`) está arrancado y
su enlace L2 está operativo, pero **la conectividad IP entre las VMs no funciona
por errores de configuración dentro de las invitadas**:

- `alpine` tiene `10.10.10.10/32` en `eth0`, sin máscara `/24` ni ruta al otro equipo.
- `pc-2` (Debian) intentó configurar `eth0`, interfaz que no existe (allí se llama
  `enp0s2`), y acabó añadiendo `10.10.10.20/32` a `enp0s2`, también sin máscara `/24`.
- Además, `lo` está caída en `alpine` (`state DOWN`).

Consecuencia: `alpine` solo llega a sí misma con `/32` y `pc-2` responde
`Network is unreachable` al hacer `ping 10.10.10.10`.

## Evidencia obtenida vía MCP

`netlab_list_labs`:

```json
[{"alive":true,"created_at":1798202942,"id":"b5a6a585","name":"Laboratorio de pruebas"}]
```

`netlab_get_lab`:

- `alpine` y `pc-2`: `status: "running"`, sin `error`.
- Cable lógico `vm:pc-2:nic0 <-> vm:alpine:nic0` activo sobre el bridge auxiliar
  `nlauxfcaf3365`.
- Taps `nl12ea1a55` (`alpine`) y `nlc4cbca48` (`pc-2`) presentes en
  `nlauxfcaf3365` con estado `up` y tráfico `rx_bytes`/`tx_bytes`, por lo que
  el plano L2 y el cableado funcionan.
- `netlab_preflight`: todas las comprobaciones obligatorias en `ok`.

Consola serial de `alpine` (`netlab_get_vm_serial`):

```text
ip addr add 10.10.10.10 dev eth0
2: eth0: ... state UP
    inet 10.10.10.10/32 scope global eth0
ping 10.10.10.10
2 packets transmitted, 0 received, 100% packet loss
```

Consola serial de `pc-2` (`netlab_get_vm_serial`):

```text
2: enp0s2: <BROADCAST,MULTICAST,UP,LOWER_UP> ... link/ether 52:54:00:cb:ca:48 ...
ip addr add 10.10.10.20 dev eth0
Cannot find device "eth0"
ip addr add 10.10.10.20 dev enp0s2
ping 10.10.10.10
ping: connect: Network is unreachable
```

## Corrección recomendada dentro de las invitadas

En `alpine`:

```sh
ip link set lo up
ip addr add 10.10.10.10/24 dev eth0
ip link set eth0 up
```

En `pc-2`:

```sh
ip link set lo up
ip addr add 10.10.10.20/24 dev enp0s2
ip link set enp0s2 up
```

Después, `ping 10.10.10.20` desde `alpine` y `ping 10.10.10.10` desde `pc-2`
deberían responder. No se aplicó el cambio: es un problema de configuración de
las invitadas, no del MCP.

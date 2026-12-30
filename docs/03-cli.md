# CLI y variables de entorno

Binario: `netlab-workstation`. Todos los subcomandos aceptan la opción global
`--home <dir>` (o la variable `NETLAB_HOME`) para fijar el directorio de estado;
sin ella se usa `~/.netlab-workstation`. Sin subcomando se abre el frontend
nativo (`gui`) en el puerto 8787; `serve` queda para arrancar solo el
backend/API local.

## Subcomandos

### `serve`

```bash
netlab-workstation serve [--port 8787]
```

Arranca el backend y la API REST/WebSocket en `127.0.0.1:<port>` sin abrir
interfaz gráfica.

- `--port <u16>`: puerto TCP en loopback (por defecto `8787`).

Al arrancar:
1. Inicializa logs (`RUST_LOG`, nivel `info` por defecto).
2. Crea `LabManager` con el home resuelto.
3. Restaura los laboratorios guardados (`restore_saved`).
4. Crea `Auth` con caducidad `NETLAB_IDLE_SECS` (por defecto 12 h).
5. Lanza el servidor Axum; al terminar ejecuta `shutdown_all` (apagado
   ordenado de VMs y supervisores).

### `gui`

```bash
netlab-workstation gui [--port 8787] [--connect-only]
```

Abre el frontend nativo de escritorio (egui/eframe) en Rust. Habla con la API
REST/WebSocket local y usa el mismo `<home>/session.token`.

- Si ya hay un backend sano en `127.0.0.1:<port>` **y acepta el token** de
  `<home>/session.token`, se conecta a él.
- Si el puerto está ocupado por un backend de otro `--home`/usuario (por ejemplo el
  servicio `netlab`), o si no hay backend, se arranca uno embebido con el home actual:
  usa el puerto pedido si está libre o busca otro puerto loopback libre y lo anuncia.
- En ese caso (y si no se pasa `--connect-only`), crea `LabManager`/`Auth`, restaura los
  laboratorios guardados y lanza un backend Axum embebido en el mismo proceso. Al
  cerrar la ventana envía el apagado ordenado y ejecuta `shutdown_all`.
- `--connect-only`: exige un `serve` previo en ese puerto y `NETLAB_HOME`; falla con
  mensaje claro si no está escuchando.
- `--port <u16>`: puerto TCP en loopback (por defecto `8787`).

Requiere sesión gráfica (`DISPLAY`/`WAYLAND_DISPLAY`) y las bibliotecas de ventana
(X11/Wayland/EGL). El binario se compila con las features `glow`, `x11` y `wayland`
de `eframe` (sin `wgpu`).

### `preflight`

```bash
netlab-workstation preflight
```

Ejecuta las comprobaciones del entorno y las imprime en formato
`[OK  ]`/`[FAIL]`. Sale con código 1 si alguna comprobación obligatoria falla.
No requiere el backend en marcha ni modifica el sistema.

### `mcp`

```bash
netlab-workstation mcp [--port 8787]
```

Servidor MCP (Model Context Protocol) por stdio, JSON-RPC 2.0 con un objeto
compacto por línea. No toca netns, QEMU ni el host: traduce cada herramienta a
peticiones HTTP a la API local del backend `serve` en
`127.0.0.1:<port>` y usa el token de `<home>/session.token`.

- Requiere que `serve` (o la GUI con backend embebido) esté arrancado con el
  mismo `NETLAB_HOME`. Si `--port` no responde o rechaza el token, prueba el
  puerto publicado en `<home>/backend.port` y usa el que sea accesible.
- Debe ejecutarse con el mismo usuario que el servicio para poder leer
  `session.token` (0600). Si el token rota, relee el archivo y reintenta una
  vez.

Ver [09-mcp.md](09-mcp.md).

### `supervisor` (interno, oculto)

```bash
netlab-workstation supervisor --lab <id> --socket <ruta> --dir <dir> [--parent-pid <pid>]
```

Proceso que administra un laboratorio dentro de su netns. Lo lanza el backend
con `unshare -Urnm`; no está pensado para invocarse a mano. Recibe el id de
laboratorio, la ruta del socket de control, el directorio del lab y el PID del
padre (`PR_SET_PDEATHSIG`). Atiende `control.sock` y `shell.sock`.

### `uplink-helper` (interno, oculto, root vía sudo)

```bash
sudo netlab-workstation uplink-helper \
  [--lab-pid <pid>] [--lab-id <id>] [--host-if nluplink0] \
  [--mode nat|bridge] [--prefix 24] \
  [--nat] [--dhcp-server] [--l2] [--cleanup]
```

Único proceso root real. Lo invoca el backend con `sudo -n` (regla sudoers
instalada por `install.sh`). Debe ejecutarse como root.

- `--lab-pid`: PID del supervisor (obligatorio salvo con `--cleanup`).
- `--lab-id`: id del laboratorio (obligatorio).
- `--host-if`: nombre de la interfaz en el host: veth del lado host en modo
  `nat` (por defecto `nluplink0`) o interfaz física existente en modo `bridge`.
- `--mode nat|bridge`: `nat` (por defecto) crea veth host↔lab con subred
  propia; `bridge` crea una macvlan en modo puente sobre `--host-if` (sin tocar
  la configuración IP ni las rutas del host; no admite `--nat` ni
  `--dhcp-server`).
- `--prefix <24..30>`: prefijo IPv4 de la subred del uplink en modo `nat`
  (por defecto `24`). El rango DHCP se calcula automáticamente.
- `--nat`: añade masquerade/forward hacia la ruta por defecto del host para la
  subred del uplink (solo modo `nat`).
- `--dhcp-server`: arranca `dnsmasq` ligado solo a `host_if` en el host para
  repartir IP, puerta de enlace y DNS a las VMs/routers del segmento (solo
  modo `nat`; requiere prefijo `/29` o mayor y `dnsmasq` instalado).
- `--l2`: modo L2 (sin IP ni ruta en el netns raíz del lab); deja `nluplink-l`
  para que el supervisor lo conecte según el nodo Internet.
- `--cleanup`: detiene el DHCP del lab, elimina veth/macvlan, reglas NAT y
  estado de `/run/netlab-uplink/<lab_id>.json`.

Valida: ser root, `lab_id` seguro, modo y prefijo admitidos, nombre de interfaz
y que la interfaz física exista en modo `bridge`, que el PID pertenece a un
supervisor de ese lab (línea de comandos y propietario), que el netns existe
y que la interfaz del host no exista ya en modo `nat`. Subred determinista:
`10.213.<fnv1a(lab_id) % 250 + 1>.0/<prefijo>`; host `.1` y lab `.2`.

### `dhcp-client` (interno, oculto)

```bash
netlab-workstation dhcp-client --iface nluplink-l
```

Cliente DHCPv4 mínimo que el supervisor lanza dentro del netns de un router
conectado al nodo Internet cuando el uplink usa DHCP (modo `nat` con cliente
DHCP, o modo `bridge`). Realiza DISCOVER/OFFER/REQUEST/ACK, configura IP,
prefijo y ruta por defecto con `ip` y renueva la concesión hasta que el
supervisor lo detiene al desactivar o reaplicar el uplink. No modifica
`/etc/resolv.conf` ni archivos del host.

## Variables de entorno

| Variable | Uso | Por defecto |
|---|---|---|
| `NETLAB_HOME` | Directorio de estado (equivale a `--home`) | `~/.netlab-workstation` |
| `NETLAB_IDLE_SECS` | Segundos de inactividad antes de rotar el token | `43200` (12 h) |
| `RUST_LOG` | Filtro de tracing del backend | `info` |
| `NETLAB_PLUGINS_DIR` | Directorios de plugins separados por `:`; si se define, sustituye a los demás | — |
| `NETLAB_CAPTURE_SECS` | Duración de la captura de prueba del plugin Wireshark (los tests usan `1`) | `5` |
| `NETLAB_TEST_ISO` | Ruta de ISO para el test de arranque de VM por consola serial | — |
| `DISPLAY` / `WAYLAND_DISPLAY` | Sesión gráfica para «Abrir en Wireshark» | — |

## Notas de operación

- El backend solo escucha en `127.0.0.1`; no hay opción para exponerlo en otra
  interfaz.
- Los supervisores mueren con el backend (`PR_SET_PDEATHSIG`).
- Tras editar `src/native/` hay que recompilar el binario y reiniciar la
  instancia en ejecución.
- Si hay un backend en el puerto 8787 o supervisores/QEMU en ejecución, no se
  deben matar procesos ajenos sin permiso del usuario.

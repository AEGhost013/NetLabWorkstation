# Supervisor, red y máquinas virtuales

El supervisor (`src/supervisor/`, con `mod.rs` como punto de entrada) es el
proceso que administra un laboratorio
dentro de `unshare -Urnm`. Es el único componente que ejecuta `ip`, `qemu-img`,
`qemu-system-x86_64`, `xorriso`, `nsenter` y `iptables` (dentro del lab) para
su laboratorio.

## Arranque del supervisor

1. El backend lanza el binario con `unshare -Urnm -- netlab-workstation
   supervisor --lab <id> --socket <dir>/control.sock --dir <dir>
   --parent-pid <pid>`.
2. El supervisor fija `PR_SET_PDEATHSIG` para morir si el backend muere.
3. Remonta `sysfs` en un mount namespace privado para que solo se vean las
   interfaces del laboratorio (nunca las del host).
4. Levanta `lo` y crea el bridge por defecto `lab0`.
5. Atiende el socket de control (una conexión por petición, estado protegido
   por `Mutex`) y el listener de `shell.sock`.
6. Garantiza el nodo lógico `Internet` (`inet:internet`, backend `uplink`).

## L2 dentro del laboratorio

- **Bridges**: `ip link add <name> type bridge`; `lab0` se crea al arrancar.
  Un bridge con puertos no se puede eliminar hasta vaciarlo.
- **veth**: `ip link add <name> type veth peer name <peer>`.
- **VLAN 802.1Q**: `ip link add link <parent> name <name> type vlan id <id>`
  (id 1–4094).
- **Taps**: uno por NIC de VM
  (`ip tuntap add dev <tap> mode tap`), esclavizado al bridge de esa NIC
  (`ip link set <tap> master <bridge>`).
- **Master L2**: cualquier interfaz puede esclavizarse a un bridge o liberarse;
  al hacerlo se actualizan los cables lógicos equivalentes.
- La vista «Bajo el capó» expone y edita estas primitivas reales.

## Máquinas virtuales

### Comando QEMU

- Binario: `qemu-system-x86_64`.
- Máquina: `-machine q35,accel=kvm:tcg`.
- Discos qcow2: `<lab_dir>/vms/<vm>/disk.qcow2`.
- Por NIC: `-netdev tap,id=net<i>,ifname=<tap>,script=no,downscript=no` y
  `-device virtio-net-pci,netdev=net<i>,mac=<mac>`.
- Sin NICs u `offline: true`: `-nic none`.
- `-qmp unix:<vm_dir>/qmp.sock,server=on,wait=off`.
- `-vnc unix:<vm_dir>/vnc.sock`.
- Consola serial: chardev conectado a `<vm_dir>/qemu-serial.sock`.
- El proceso se lanza desde el hilo persistente `qemu_spawner` con
  `PR_SET_PDEATHSIG`, porque la señal de muerte por padre está ligada al hilo
  que hace `fork()`.

### MAC y NICs

- Hasta 8 NICs (`MAX_NICS`).
- `bridge` y `mac` en `VmSpec` son compatibilidad para la primera NIC; se
  normalizan a partir de `nics`.
- Si una NIC no tiene bridge, se permite; si indica uno, debe existir.
- MAC opcional: si falta se genera una determinista a partir del nombre e
  índice de NIC.

### Ciclo de vida

- **Alta** (`AddVm`): valida nombre, memoria, CPUs, disco, NICs, ISO, cloud-init
  e imagen base; crea el disco (`qemu-img create` o `qemu-img convert` desde
  `disk_image`), prepara el seed de cloud-init si procede y registra el nodo
  lógico y sus cables iniciales. No arranca la VM.
- **Arranque**: crea taps, prepara cloud-init, arranca QEMU, inicia el hub
  serial.
- **Parada**:
  - `force: false`: `system_powerdown` por QMP (ACPI), espera hasta 12 s,
    SIGTERM y hasta 4 s, luego SIGKILL. Así el invitado sincroniza el sistema
    de archivos.
  - `force: true`: mata QEMU sin esperar al invitado (puede perder datos).
- **Baja**: detiene la VM, borra taps, conserva o elimina el disco según
  `keep_disk` (por defecto lo elimina).

### Consola serial y VNC

- **Serial**: `SerialHub` multiplexa la salida de QEMU entre el log
  `serial.log` (buffer circular de 64 KiB), un buffer de historial y los
  clientes conectados a `term.sock` (WebSocket `/ws/.../serial`). Expone el log
  vía `GET .../serial?tail=`.
- **Shell PTY**: la entrada cliente → `shell.sock` viaja en tramas con longitud
  (datos de teclado/pegado y redimensionado `cols`/`rows`), de modo que el
  supervisor aplica `TIOCSWINSZ` al maestro de la PTY y el kernel envía
  `SIGWINCH` al shell.
- **VNC**: QEMU escucha en `vnc.sock`; el backend hace de proxy WebSocket ↔
  socket Unix para el cliente VNC nativo.

### Snapshots

- **En caliente** (VM en marcha): QMP → HMP `savevm`, `loadvm`, `delvm`,
  `info snapshots`.
- **En frío** (VM detenida): `qemu-img snapshot -c/-a/-d` y lectura de
  `qemu-img info --output=json`.

### Backup/restauración de disco

- Descarga: `GET /api/labs/{id}/vms/{name}/disk` (solo VM detenida) devuelve
  el `disk.qcow2` crudo.
- Restauración: `PUT` con el archivo como cuerpo, solo con la VM detenida;
  límite 600 GiB; valida la firma qcow2 `QFI\xfb`; escribe un temporal y
  reemplaza el disco.

## Cloud-init

- Se genera un seed NoCloud `cidata` con `user-data` y `meta-data` usando
  `xorriso` en `<vm_dir>/cloud-init/seed.iso`, montado como disco de solo
  lectura. Se inyecta al arrancar y también se genera para VMs existentes si se
  añade cloud-init después.
- Validación de campos: usuario con minúsculas/números/`_`/`-` empezando por
  letra o `_`; contraseña sin caracteres inválidos; clave SSH en una sola línea
  sin caracteres de control.

### Perfil estándar (Debian/Ubuntu)

- `user-data` incluye `hostname`, `ssh_pwauth: true`, el usuario indicado con
  `sudo: ALL=(ALL) NOPASSWD:ALL`, `lock_passwd: false`.
- Si hay contraseña se emite `hashed_passwd` con SHA-512 crypt
  (`openssl passwd -6`), nunca en claro.
- Si el usuario es `root` se añade `disable_root: false`.
- La imagen qcow2 base **debe incluir cloud-init**: en Debian Cloud sirven
  `genericcloud` y `generic`, pero **no** `nocloud` (se publica sin cloud-init
  y ignora el seed). El modal de VM rechaza crear una VM cloud-init con una
  imagen cuyo nombre contenga `nocloud`.
- Las credenciales solo se aplican en el **primer arranque**; si se reutiliza
  un disco ya inicializado hay que cambiar la contraseña desde dentro o partir
  de un disco nuevo.

### Perfil `alpine-tiny`

- Pensado para Alpine Cloud `tiny` (qcow2 oficial, p. ej.
  `alpine-3.25.1-x86_64-limine-tiny-r0.qcow2`).
- Valida la firma qcow2 y copia la imagen como `disk.qcow2` con
  `qemu-img convert` sin modificar el original.
- Tiny Cloud no implementa `chpasswd`: genera `users` con `hashed_passwd`
  (SHA-512 crypt) y `lock_passwd: false` para `root` y `alpine` (misma
  contraseña) y `ssh_pwauth: true`. Exige contraseña.
- El seed se conecta como CD-ROM de solo lectura (requiere `xorriso` y
  `openssl`).
- Marca la VM como aislada sin red (`offline: true`, `nics: []`), con lo que
  QEMU arranca con `-nic none`.

## Topología lógica

### Nodos

| `kind` | `backend` | Primitiva |
|---|---|---|
| `equipment` | `vm` | VM QEMU/KVM (PC, servidor, cloud-init, Alpine) |
| `router` | `vm` | VM router con ISO propia (`router_vm`) |
| `router` | `netns` | Proceso `unshare -n -- sleep infinity` persistente en el lab |
| `switch` | `bridge` | Bridge Linux |
| `switch` | `vm` | VM actuando de switch (`switch_vm`) |
| `internet` | `uplink` | Nodo fijo `inet:internet` que representa el uplink autorizado |

- Cada nodo tiene puertos (`LogicalPort`) con id, nombre, NIC/interfaz real,
  IPv4 (routers), MAC y direcciones observadas.
- El inspector de nodo muestra MAC e IP observadas en el netns del lab y en el
  de cada router; en VMs permite **Cambiar ISO** (deshabilitado en marcha) y
  consola/VNC/snapshots.
- Cada nodo puede personalizar su **color de acento** (`#RRGGBB`) y su **icono**
  (catálogo de claves en `validate::NODE_ICONS`); vacío usa el predeterminado del
  tipo. Se cambia con `Request::SetNodeAppearance` / `POST .../appearance`, se
  valida en el supervisor y se conserva al guardar, exportar e importar.
- El **nombre visible** del nodo se edita con `Request::RenameNode` /
  `POST .../rename`; se valida con `validate_logical_name`, no admite duplicados
  y no renombra la primitiva de backend (VM, bridge o router).

### Cables

Un cable conecta dos puertos lógicos y se materializa con primitivas reales:

| `kind` | Extremos | Primitiva |
|---|---|---|
| `vm_bridge` | VM ↔ switch bridge | Tap esclavizado al bridge |
| `bridge_bridge` | switch ↔ switch | veth entre bridges |
| `bridge_router` | switch ↔ router netns | veth con un extremo en el netns del router |
| `router_router` | router netns ↔ router netns | veth entre netns |
| `vm_router` | VM ↔ router netns | Bridge auxiliar `nlaux…` + veth/tap |
| `vm_vm` | VM ↔ VM | Bridge auxiliar `nlaux…` |
| `uplink_bridge` | Internet ↔ switch | Extremo del uplink en el bridge |
| `uplink_router` | Internet ↔ router netns | Extremo del uplink en el router (IP estática `.2/<prefijo>` con puerta `.1`, o cliente DHCP del uplink) |
| `uplink_vm` | Internet ↔ VM | Bridge auxiliar hacia el tap de la VM |

Reglas:
- Un puerto solo admite un cable.
- El nodo Internet solo admite un cable; para reconectarlo hay que
  desconectarlo antes (el extremo se reubica al reconectar).
- No se admiten bucles en cables lógicos.
- Al borrar un cable se eliminan sus primitivas y el bridge auxiliar.
- Al borrar un nodo se borran también sus cables.
- Los bridges auxiliares tienen nombres `nlaux<8 hex>` y se marcan como
  `internal`.

### Router netns

- Proceso persistente `unshare -n -- sleep infinity` dentro del netns del lab;
  muere con el supervisor.
- Shell interactivo en `/ws/labs/{id}/routers/{name}/shell` (socket
  `routers/<name>/shell.sock`).
- Configuración por puerto: IPv4 en CIDR (`RouterPortConfig`); puertos sin IPv4
  quedan solo L2 (p. ej. trunk).
- `RouterConfig`: `forwarding` (`ip_forward`), `nat`, `default_gateway`,
  `wan_port` (puerto de salida para MASQUERADE si `nat` está activo).
- No tiene sistema operativo propio; para enrutado avanzado usar un router VM
  con ISO.

## Uplink autorizado

Por defecto un laboratorio no tiene salida a Internet. El flujo es:

1. `POST /api/labs/{id}/uplink {mode, host_if?, prefix?, nat?, dhcp_server?, dhcp_client?, l2?}`.
   Si el laboratorio ya tiene uplink, primero lo retira (supervisor y helper) y
   después aplica la nueva configuración. `DELETE /api/labs/{id}/uplink` lo
   desactiva sin borrar el cable del nodo Internet.
2. El backend ejecuta `sudo -n /usr/local/bin/netlab-workstation
   uplink-helper` como root.
3. El helper valida ser root, modo, prefijo `/24`–`/30`, DHCP, interfaz, que el
   PID pertenece a un supervisor de ese laboratorio, el id y que el netns
   existe. En modo `bridge` exige que `host_if` sea una interfaz física real y
   rechaza NAT o servidor DHCP de NetLab.
4. En modo **`nat`** crea un veth entre el host (`host_if`, por defecto
   `nluplink0`) y el netns del lab (extremo `nluplink-l`), con subred
   determinista `10.213.<octeto>.0/<prefijo>` (`octeto = fnv1a(lab_id) % 250 +
   1`), host `.1` y lab `.2`. El prefijo por defecto es `/24`.
5. En modo **`bridge`** crea una macvlan en modo puente sobre la interfaz física
   `host_if` del host y la mueve al netns del lab; no toca la IP, las rutas ni
   los bridges del host. Comparte el segmento L2 físico y el direccionamiento
   procede del DHCP externo o de configuración estática en las VMs.
6. En modo `nat` y con `--nat`, activa NAT (`iptables` masquerade + forward)
   hacia la salida por defecto del host. Con `--dhcp-server` arranca `dnsmasq`
   ligado solo al extremo host del veth (rango desde `.3` hasta la última IP
   útil; no permitido con `/30`).
7. Guarda estado root en `/run/netlab-uplink/<lab_id>.json` para limpiarlo al
   desactivar el uplink, borrar el laboratorio o desinstalar.

### Topologías y DHCP

El extremo `nluplink-l` se coloca según el cable del nodo Internet:

- **Router netns** (`uplink_router`): con IP estática usa
  `10.213.x.2/<prefijo>` y ruta por defecto vía `.1`. Con cliente DHCP (`nat` +
  `dhcp_server` + `dhcp_client`, o modo `bridge`) el supervisor lanza
  `netlab-workstation dhcp-client --iface nluplink-l` dentro del netns del
  router, que aplica dirección, prefijo y ruta por defecto y renueva la
  concesión. Los puertos con `dhcp: true` se omiten al reaplicar direcciones y
  rutas estáticas en `sync_router_node`.
- **Switch/bridge** (`uplink_bridge`): `nluplink-l` se esclaviza al bridge; las
  VMs del segmento obtienen IP del servidor DHCP de NetLab (modo `nat`) o del
  DHCP externo (modo `bridge`).
- **VM** (`uplink_vm`): se conecta al bridge auxiliar de la NIC de la VM; el
  invitado usa DHCP o IP estática de la red expuesta.

Reaplicar o desactivar limpia el estado del supervisor (detiene el cliente
DHCP, devuelve `nluplink-l` al netns raíz del lab si estaba en un router y
restablece direcciones/rutas) y ejecuta `uplink-helper --cleanup`, que elimina
veth/macvlan, reglas NAT, `dnsmasq` y el JSON de `/run/netlab-uplink`.

Sin la regla sudoers instalada, el endpoint devuelve un error claro y no toca
el host. Tanto el modo binario como el modo servicio del instalador configuran
la regla para la identidad que ejecuta el backend (el usuario de escritorio
en modo binario, `netlab` en modo servicio). En modo binario, ejecuta
`sudo ./install.sh` desde la misma cuenta que abre la aplicación; sin
`SUDO_USER` el instalador no puede configurar ese permiso. El resultado (éxito o
error) se registra como evento `uplink` (o `uplink-disable`) en la auditoría
del laboratorio.

## Exportar e importar

- **Exportar**: `GET /api/labs/{id}/export` obtiene `LabConfig` (bridges, veth,
  VLAN, VMs, topología lógica) y lo descarga como `netlab-<id>.json`.
- **Importar**: `POST /api/labs/import {name, config}` crea un laboratorio
  nuevo recreando la topología. Devuelve `warnings` si algo no se pudo recrear
  (p. ej. rutas de ISO inexistentes o primitivas fallidas).
- Las instantáneas de topología usan el mismo camino y crean un laboratorio
  nuevo.

## Simulación física de enlaces realistas

- `realistic::evaluate_link`/`evaluate_links` calcula por cable
  `LinkState` (`ok`/`degraded`/`down`), longitud real, retardo base más
  propagación (`0,005 ms/m`), jitter y pérdida adicionales por EMI/línea
  eléctrica, penalización por curvatura y bloqueo con pérdida del 100 % cuando
  hay errores bloqueantes (conector incompatible, pared sin paso, distancia
  máxima, etc.). `link_shaping_args` traduce la evaluación a argumentos
  `tc qdisc replace ... netem` y `shaping_signature` resume geometría, zonas,
  paredes, medios y conectores para decidir si hace falta reaplicar.
- El supervisor ejecuta `tc` dentro del netns del lab (`netns::tc_show` y
  `nsenter_tc_show`), registra los errores de `tc` como avisos y los expone por
  extremo; `LabState.simulations` (`simulations_snapshot`) incluye los qdiscs
  `netem` realmente observados en `tc qdisc show`, sus parámetros, `observed` y
  el último `error`. Al desconectar un cable se limpia su qdisc.
- `set_realistic_plan` reaplica la simulación cuando cambia la firma;
  `set_port_connector` revalida el enlace y reaplica `tc netem` (por ejemplo,
  pasar de `rj45` a `sfp_plus` puede llevar el enlace a `down` con 100 % de
  pérdida). La UI muestra el estado físico, el qdisc observado y los errores en
  el inspector del cable.

## Limitaciones del supervisor

- Un bridge con puertos no se elimina hasta vaciarlo.
- Las VLAN 802.1Q solo se editan en «Bajo el capó»; el cableado access/trunk
  lógico sobre VLAN queda para una fase posterior.
- Los cables lógicos no admiten bucles ni más de un cable por puerto.
- Tras reiniciar el backend las VMs se restauran detenidas y el uplink debe
  reautorizarse.
- ISO sin soporte de consola serial → usar VNC.
- El shell del lab comparte el sistema de archivos del usuario del backend; el
  user namespace aísla privilegios y red, no el home.

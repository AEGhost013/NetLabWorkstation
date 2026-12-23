# NetLab Workstation

Laboratorio de redes local con **aislamiento real**: cada laboratorio corre en su propio
*user namespace* + *network namespace*, y la aplicación solo ve y administra las
interfaces que ella crea. El host (`wlan0`, bridges, VMs del sistema) queda fuera de
alcance salvo autorización explícita de uplink.

- Backend **Rust + Axum** y **frontend nativo principal** de escritorio en Rust con
  egui/eframe (`gui`), que consume la API local. La UI web HTML/CSS/JS embebida (sin
  CDN) queda como **legacy/congelada** mientras el nativo alcanza la paridad funcional.
- VMs **QEMU/KVM** directas dentro del netns, sin libvirt ni Docker.
- **Nodos lógicos** (equipo, router, switch e Internet) con **cableado puerto a puerto**
  por arrastre (o clic origen→destino), router híbrido (VM con ISO propia o router ligero
  en netns Linux sin VM) y switch híbrido (bridge Linux o VM switch).
- **Dos vistas sincronizadas**: **Lógica** (nodos, puertos y cables) y **Bajo el capó**
  (bridges, veth, taps, VLAN e `ip link set master`), ambas editables; la topología
  lógica, los cables y las posiciones se guardan en el servidor (`lab.json`, export/import
  e instantáneas de topología).
- Topología SVG en vivo con **nodos movibles** (posición libre por laboratorio guardada
  en el servidor) e inspector de nodos, cables, routers y puertos, multi-NIC y MAC configurables.
- **Paneles flotantes** para terminal del laboratorio, terminal del host, consola serial por VM y pantalla VNC (noVNC): se mueven por la cabecera, se redimensionan y se cierran con ×.
- Cloud-init (NoCloud), plantillas de VM, instantáneas de VM (QMP) y de topología.
- **Plugins de integración** locales con manifiesto (`plugin.json`), ejecuciones con salida y cancelación, y vista propia en la UI; incluye el plugin de prueba **Wireshark**.
- Puerto fijo: **http://127.0.0.1:8787**

## Requisitos

- Linux con user namespaces habilitados (`unshare -Urnm true` funciona).
- `ip` (iproute2), `unshare` (util-linux), `nsenter` (util-linux), `mount`, `socat`.
- `qemu-system-x86_64` y `qemu-img`.
- `xorriso` para generar el seed de cloud-init (opcional; solo si usas cloud-init).
- Módulos `bridge`, `tun`, `veth` y `8021q` (el instalador los precarga).
- `/dev/kvm` para aceleración (si falta, QEMU usa TCG).
- Opcional: `sudo` con la regla sudoers del instalador para el **uplink autorizado**;
  `iptables` para el NAT opcional.
- Opcional (plugin de prueba Wireshark): `tcpdump`, `nsenter`, `python3`, `ip` y
  `wireshark` (paquete p. ej. `wireshark-qt`). Sin Wireshark instalado, el plugin sigue
  disponible para diagnóstico y capturas `.pcap`; sin `tcpdump`/`nsenter`/`python3`
  aparece como «no disponible» con el requisito que falta.

Comprueba todo con:

```bash
cargo run --release -- preflight
```

## Uso rápido (desarrollo)

```bash
cargo run --release -- serve --port 8787
# abre http://127.0.0.1:8787 con el token de sesión ya inyectado

# Frontend nativo principal (arranca un backend embebido si no hay uno en el puerto)
cargo run --release -- gui --port 8787

# O conéctalo a un `serve` ya en marcha (mismo NETLAB_HOME)
cargo run --release -- gui --connect-only --port 8787
```

La UI web legacy y el frontend nativo comparten backend, token de sesión, validaciones y
laboratorios: puedes alternar entre ambos sin migrar estado. El frontend nativo es el
cliente mantenido y cubre
selección/alta de labs, topología lógica interactiva (arrastre, cableado, inspector,
router netns), vista «Bajo el capó», VMs y snapshots, red L2, terminales WebSocket con
emulador VT/ANSI (lab, host con confirmación, routers y consola serial), pantalla VNC
nativa (RFB sobre WebSocket, sin navegador), subida de ISOs y backup de discos qcow2,
auditoría, plugins y ajustes/preflight. Al cerrar la ventana, el backend embebido se
apaga de forma ordenada.

El estado se guarda en `~/.netlab-workstation` (cámbialo con `--home` o
`NETLAB_HOME`). Cada laboratorio se **autoguarda** en `<home>/labs/<id>/lab.json`
(0600) tras cada cambio de topología (bridges, veth, VLAN, VMs, NICs, ISO, cloud-init,
nodos lógicos, puertos, cables, configuración de routers y posiciones de ambas vistas):
al arrancar el backend se restauran automáticamente con su mismo id y nombre, la
topología L2 y las VMs con sus discos existentes. Las VMs se restauran **detenidas**
(aunque estuvieran arrancadas) y el uplink autorizado debe reautorizarse; los discos,
ajustes, ISOs recordadas, instantáneas de topología y backups también quedan en disco.
Los `lab.json` de versión 1 (sin campo `logical`) se migran al arrancar sintetizando
nodos y cables a partir de las VMs y los bridges existentes.

### Recorrido por la interfaz

1. **Crear laboratorio**: levanta un supervisor en su propio netns y crea el bridge `lab0`.
   El laboratorio se autoguarda y reaparece tras reiniciar el backend.
2. **Nueva VM**: plantillas (PC / servidor / cloud-init), nombre, memoria, vCPUs, disco,
   ISO y **varias NICs** (hasta 8) con bridge y MAC opcional. El campo ISO tiene
   desplegable con las ISOs detectadas en el directorio configurado y las usadas
   recientemente (se recuerdan entre reinicios).
3. **Conectar VMs**: cada NIC se conecta a un bridge; desde el inspector puedes mover
   cualquier NIC a otro bridge (detenida la VM) o añadir bridges.
4. **Arrancar y ver**: *Arrancar* lanza QEMU con KVM/TCG. El inspector ofrece
   *Consola serial* (xterm.js interactivo sobre el puerto serial de la VM), *Pantalla VNC*
   (noVNC embebido, para instaladores gráficos) y *Instantáneas*. Cada consola se abre
   en su propio panel flotante, tantos a la vez como se quieran.
5. **Terminal**: vista *Terminal* para abrir el shell interactivo dentro del netns del
   laboratorio y, con confirmación explícita, el shell del host. Ambos se abren como
   paneles flotantes que siguen al cambiar de vista; al cambiar de laboratorio se
   cierran los paneles del laboratorio anterior (el shell del host se conserva). El
   shell del host exige marcar la casilla y confirmar; el backend valida `confirm=host`.
6. **Instantáneas**: en caliente (HMP `savevm`/`loadvm` vía QMP) o en frío con la VM
   detenida (`qemu-img snapshot`). La topología completa se guarda como instantánea en
   *Ajustes* y se restaura creando un laboratorio nuevo.
7. **Red**: bridges, veth, VLAN 802.1Q, y **uplink autorizado** (ver abajo).
8. **Ajustes**: directorio de ISOs, preflight, instantáneas de topología, export/import.
9. **Exportar / Importar**: el laboratorio (topología, VMs) se exporta como JSON y se
   importa como laboratorio nuevo, con avisos si algo no se pudo recrear.
10. **Plugins**: vista *Plugins* para lanzar integraciones del host (Wireshark, etc.)
    contra el netns del laboratorio, con objetivo (lab, interfaz, bridge o VM), salida en
    vivo y botón *Cancelar*. Ver «Plugins de integración» abajo.

La topología se refresca cada 2 s; también puedes pulsar *Refrescar*. El selector
**Lógica / Bajo el capó** cambia entre las dos vistas sin perder el estado del
laboratorio: en ambas se arrastran los nodos para colocarlos (la posición se guarda en
el servidor vía `POST /api/labs/{id}/layout`), se hace clic sin arrastre para
seleccionar y el lienzo vacío permite mover la vista con rueda de zoom. El botón ⟲
restablece la disposición guardada de la vista activa.

### Topología lógica, router netns y vista «Bajo el capó»

- **Vista Lógica**: muestra nodos de tipo **Equipo** (VM con subtipo PC Linux,
  servidor o cloud-init), **Router** (VM con ISO propia o router ligero en un netns
  Linux dentro del lab, sin VM), **Switch** (bridge Linux o VM switch) e **Internet**
  (siempre presente; representa el uplink autorizado). El inspector de cada nodo
  muestra **MAC e IP** por puerto (observadas en el netns del lab y en el de cada
  router: `mac` y `addresses` en `logical.nodes[].ports[]`) y, si el nodo es una VM,
  la acción **Cambiar ISO** abre un modal para elegir una ISO reciente o del
  directorio configurado (o escribir una ruta); con la VM en marcha la acción queda
  deshabilitada. En las VMs se muestran su MAC, tap y las IP observadas por
  ARP/NDP en el netns del lab o de los routers (así como las direcciones configuradas
  en bridges, routers y uplink).
- **Cableado**: arrastra de un puerto a otro puerto (o a un nodo switch/router para
  usar su primer puerto libre), o toca el puerto origen y luego el destino para
  dispositivos táctiles o teclado. Cada cable se materializa con primitivas reales:
  tap esclavizado al bridge del switch (`vm_bridge`), veth entre switches
  (`bridge_bridge`), veth con un extremo dentro del netns del router (`bridge_router`,
  `router_router`, `vm_router`) y **bridge auxiliar** (`nlaux…`) para cables directos
  VM↔VM, VM↔router o VM↔Internet, porque un veth no puede entrar en una VM.
  Un puerto solo admite un cable; el nodo Internet solo admite un cable (elimínalo
  antes de moverlo). Para **borrar un cable** haz clic sobre él (zona de pulsación
  ampliada) y usa **Eliminar cable** en el inspector, el botón **×** del puerto
  conectado en el inspector del nodo o la tecla **Supr**; se pide confirmación y se
  eliminan sus primitivas y el bridge auxiliar. Al borrar un nodo también se eliminan
  sus cables.
- **Router netns**: el nodo se crea con un proceso `unshare -n -- sleep infinity`
  persistente dentro del lab (muere con el supervisor vía `PR_SET_PDEATHSIG`). El
  inspector abre un **shell interactivo** dentro de su netns
  (`/ws/labs/{id}/routers/{name}/shell`) y un modal para fijar IPv4 por puerto,
  forwarding (`ip_forward`), ruta por defecto y NAT opcional (`MASQUERADE` en el puerto
  WAN con NAT activado en el modal). Los puertos sin IPv4 quedan solo L2 (p. ej. trunk).
- **Vista Bajo el capó**: muestra y edita las primitivas reales del netns (bridges, taps,
  veth, VLAN, VMs e interfaces). Se pueden crear/quitar bridges, veth y VLAN, y cambiar
  el **Master L2** de una interfaz (`POST /api/labs/{id}/interfaces/{iface}/master`):
  esclavizar un tap o ambos extremos de un veth a bridges de usuario actualiza los
  cables lógicos equivalentes; liberarlo los quita. Las VLAN 802.1Q se gestionan por
  ahora solo en esta vista.
- La misma topología lógica se expone en `GET /api/labs/{id}/state` (`logical`),
  se guarda en `lab.json`, se exporta/importa y se incluye en las instantáneas de
  topología.

La interfaz es adaptable: en pantallas estrechas el menú lateral se convierte en un
cajón deslizable (botón ☰) y las tarjetas, tablas y modales se apilan. Los modales
atrapan el foco, se cierran con Escape y devuelven el foco al botón que los abrió; hay
enlace «Saltar al contenido» y foco visible para navegación por teclado. Si el sistema
pide reducir movimiento (`prefers-reduced-motion`), se desactivan las animaciones.

### ISOs recordadas y directorio configurable

- Cada ISO usada al crear una VM o asignar a una VM existente se guarda en
  `~/.netlab-workstation/settings.json` (`recent_isos`) y aparece en el desplegable.
- En *Ajustes → Directorio de ISOs* puedes indicar una carpeta: se listan sus `*.iso`
  y sus imágenes de disco `*.qcow2` (`images` en `GET /api/isos`), que alimentan los
  desplegables de ISO e imagen base del modal de VM.
- Si no existe `settings.json`, se usa por defecto `<estado>/isos` si la carpeta
  existe (el instalador la crea al instalar el servicio).
- El desplegable del modal de VM es un `<datalist>`: puedes elegir una entrada o escribir
  una ruta absoluta.
- Los botones *Subir ISO…* / *Subir qcow2…* (en el modal de VM y en
  *Ajustes → Directorio de ISOs*) suben el archivo desde el navegador a ese directorio
  (`POST /api/isos/upload?name=…`) y rellenan el campo con la ruta resultante. Es la
  forma recomendada si el servicio corre como `netlab`: el backend solo puede leer
  rutas a las que ese usuario tenga permiso de travesía, no `~` de otro usuario. Si no
  hay directorio configurado, la primera subida crea y guarda `<home>/isos`. Se
  admiten `.iso`, `.img` y `.qcow2` (este último con firma `QFI\xfb`); no se
  sobrescribe un archivo existente salvo `&overwrite=true`.

### Cloud-init y plantillas

- Al crear una VM con cloud-init se genera un seed NoCloud (`cidata`) con `user-data`
  y `meta-data` (usuario, por defecto `root`, contraseña o clave SSH) usando `xorriso`, y se añade como
  disco de solo lectura. Se inyecta al arrancar; también se genera para VMs existentes
  si se les añade más adelante.
- Plantillas en el modal de VM: *PC mínimo*, *PC con dos NICs*, *Servidor cloud-init* y
  **Alpine Cloud (qcow2 + Tiny Cloud sin red)**.
- **cloud-init estándar (Debian/Ubuntu)**: `user-data` incluye `hostname`,
  `ssh_pwauth: true`, el usuario indicado con `sudo: ALL=(ALL) NOPASSWD:ALL`,
  `lock_passwd: false` y, si hay contraseña, `hashed_passwd` con SHA-512 crypt
  (generado con `openssl passwd -6`; no se escribe la contraseña en claro). Si el
  usuario es `root` se añade `disable_root: false` para permitir su login. La imagen
  qcow2 base **debe incluir cloud-init**: en Debian Cloud sirven las variantes
  `genericcloud` y `generic`, pero **no** `nocloud` (esa variante se publica sin
  cloud-init, así que ignora el seed y no aplica usuario ni contraseña). El modal de
  VM rechaza crear una VM cloud-init con una imagen cuyo nombre contenga `nocloud`.
  Las credenciales solo se aplican en el **primer arranque**: si reutilizas un disco
  ya inicializado, cambia la contraseña desde dentro de la VM o parte de un disco
  nuevo.
- **Alpine Cloud offline con qcow2 propio**: en el modal de VM elige la plantilla
  Alpine (o rellena a mano) e indica la ruta de una imagen qcow2 oficial, p. ej.
  `alpine-3.25.1-x86_64-limine-tiny-r0.qcow2` (`x86_64 • limine • tiny • vm`). La app:
  - valida la firma qcow2 y copia la imagen como `disk.qcow2` de la VM con `qemu-img
    convert` (el archivo original no se modifica);
  - genera `user-data`/`meta-data` y `seed.iso` con volumen `cidata` para Tiny Cloud:
    `users` con `hashed_passwd` (SHA-512 crypt generado con `openssl passwd -6`) y
    `lock_passwd: false` para `root` y `alpine` (la misma contraseña), y
    `ssh_pwauth: true`. Tiny Cloud no implementa `chpasswd`, por eso se usan hashes;
    el seed se conecta como CD-ROM de solo lectura (requiere `xorriso` y `openssl`);
  - marca **VM aislada sin red** (`offline: true`, `nics: []`), con lo que QEMU arranca
    con `-nic none` y la VM queda 100 % sin conexión.
  En la API son los campos `disk_image`, `offline` y `cloud_init.profile =
  "alpine-tiny"` de `POST /api/labs/{id}/vms` (también disponibles en la herramienta
  MCP `netlab_add_vm` y en el modal de nodo lógico con subtipo *Alpine Cloud*).
- **Persistencia y apagado ordenado**: los archivos y la configuración que se crean
  dentro de la VM (usuarios, contraseñas, red, paquetes) viven en su `disk.qcow2` y se
  conservan tras parar/arrancar la VM y tras reiniciar el backend. *Detener* —y el
  apagado del backend— pide primero al invitado un apagado ordenado por ACPI
  (`system_powerdown` vía QMP) para que sincronice el sistema de archivos; si no
  responde en unos segundos recurre a SIGTERM y luego a SIGKILL. *Detener forzado*
  (`force: true`) mata QEMU sin esperar al invitado, por lo que puede perder los
  últimos cambios sin sincronizar. En Alpine Tiny Cloud el seed de cloud-init se aplica
  en el primer arranque y sus datos quedan en el disco; el seed es de solo lectura.

### Instantáneas y backups

- **Instantáneas de VM**: `GET/POST /api/labs/{id}/vms/{name}/snapshots`,
  `POST .../snapshots/{snap}/restore` y `DELETE .../snapshots/{snap}`. Con la VM
  encendida se usa QMP → HMP (`savevm`, `loadvm`, `delvm`, `info snapshots`); detenida se
  usa `qemu-img snapshot`.
- **Instantáneas de topología**: `GET/POST /api/labs/{id}/topology-snapshots` y
  `POST .../{name}/restore`. Se guardan en
  `~/.netlab-workstation/topology-snapshots/<lab>/<name>.json`; restaurar crea un
  laboratorio nuevo con la misma topología, discos nuevos y las ISO/cloud-init
  reaplicadas cuando procede.
- **Backup/restauración de disco**: en el inspector de una VM detenida,
  *Descargar qcow2* (`GET /api/labs/{id}/vms/{name}/disk?token=…`) y
  *Restaurar qcow2* (`PUT` con el archivo como cuerpo). La subida valida la firma qcow2
  (`QFI\xfb`) y escribe a un temporal antes de reemplazar el disco. Límite 600 GiB.

### Uplink autorizado (host / Internet)

Por defecto un laboratorio no tiene salida. En *Red → Uplink autorizado* se pide
explícitamente un uplink:

1. El backend ejecuta `sudo -n /usr/local/bin/netlab-workstation uplink-helper …` como
   root (regla sudoers instalada por `install.sh`).
2. El helper valida que es root, que el PID pertenece a un supervisor de *ese*
   laboratorio (línea de comandos y propietario), el id y el nombre de interfaz.
3. Crea un veth entre el host y el netns del laboratorio, con subred
   `10.213.<hash>.0/30` y ruta por defecto dentro del lab. Opcionalmente activa NAT
   (iptables masquerade + forward) hacia la interfaz de salida del host. La UI pide el
   modo **L2** (`l2: true` en el cuerpo): el helper no asigna IP ni ruta dentro del
   lab y deja el extremo `nluplink-l` para que el supervisor lo coloque según el cable
   del nodo **Internet** en la vista Lógica (a un router netns le asigna IP
   `10.213.x.2/30` y ruta por defecto vía `10.213.x.1`; a un switch o VM lo conecta como
   extremo L2). Sin `l2` se conserva el flujo L3 histórico (IP y ruta en el lab).
4. El estado root se guarda en `/run/netlab-uplink/<lab>.json` y se limpia al borrar
   el laboratorio o al desinstalar.

Al autorizar el uplink, conecta el nodo **Internet** en la vista Lógica a un router o
switch (el nodo avisa si aún no hay cable); el extremo se reubica al reconectar el
cable (desconectando antes el existente).

Sin la regla sudoers el endpoint devuelve un error claro y no toca el host.

### Plugins de integración y plugin de prueba Wireshark

La vista **Plugins** lista los plugins disponibles, sus requisitos y acciones, y las
ejecuciones del laboratorio actual. Un plugin es un directorio con `plugin.json` y un
ejecutable de entrada; el backend lo lanza directamente (sin shell) con el contexto del
laboratorio.

**Dónde se buscan.** Por orden: `NETLAB_PLUGINS_DIR` (directorios separados por `:`; si
está definida sustituye a los demás), `<home>/plugins` y `plugins/` del directorio de
trabajo del backend. En desarrollo, `cargo run --release` desde el repo encuentra
`plugins/wireshark`; en la instalación, `install.sh` copia los plugins del repo a
`/home/netlab/.netlab-workstation/plugins`. Un `id` repetido se resuelve por el primer
directorio encontrado.

**Manifiesto (`plugin.json`).**

```json
{
  "id": "wireshark",
  "name": "Wireshark (captura del laboratorio)",
  "version": "0.1.0",
  "description": "Captura tráfico del netns y lo abre en Wireshark",
  "entry": "run",
  "targets": ["lab", "interface", "bridge", "vm"],
  "requires": ["python3", "tcpdump", "nsenter"],
  "actions": [
    { "id": "open", "label": "Abrir en Wireshark", "description": "…", "timeout_secs": 0 },
    { "id": "capture", "label": "Captura de prueba (5 s)", "description": "…", "timeout_secs": 25 },
    { "id": "diagnose", "label": "Diagnóstico", "description": "…", "timeout_secs": 15 }
  ]
}
```

- `entry` debe ser una ruta relativa dentro del plugin y ser ejecutable.
- `targets`: subconjunto de `lab`, `interface`, `bridge`, `vm`. La UI solo ofrece
  objetivos válidos del laboratorio actual y el backend valida que existan.
- `requires`: comandos que deben estar en `PATH`; si falta alguno el plugin se muestra
  como «no disponible» con el problema y no se puede lanzar.
- `actions[].timeout_secs`: `0` = sin tiempo límite (hasta cerrar o cancelar).
- Si el manifiesto es inválido o el `entry` no es ejecutable, el plugin aparece en la
  lista como no disponible con la lista de problemas.

**Ejecución.** El backend arranca el `entry` en su propia sesión/grupo de procesos
(`setsid`), con `stdin` = contexto JSON (`plugin`, `action`, `home`, `target`, `lab` con
`supervisor_pid` y `netns`, y `state` con la topología del lab), y variables de entorno
`NETLAB_PLUGIN_ID`, `NETLAB_PLUGIN_ACTION`, `NETLAB_LAB_ID`, `NETLAB_LAB_NAME`,
`NETLAB_LAB_DIR`, `NETLAB_SUPERVISOR_PID`, `NETLAB_NETNS`, `NETLAB_TARGET_KIND`,
`NETLAB_TARGET_NAME`, `NETLAB_HOME` y `NETLAB_PLUGIN_DIR`.

- `stdout` y `stderr` se capturan por flujo (hasta 64 KiB cada uno, con marca de
  truncado) y se consultan mientras el job corre.
- Estados: `running`, `succeeded`, `failed`, `timeout` (se envía SIGTERM al grupo, y
  SIGKILL 1,5 s después si no termina) y `cancelled` (mismo procedimiento desde la UI o
  la API).
- Los jobs viven en memoria (máximo 60, los terminados más antiguos se descartan); al
  borrar un laboratorio se cancelan sus jobs en curso y al apagar el backend se cancelan
  todos. Cada lanzamiento queda registrado en la auditoría del laboratorio como
  `plugin:<id>/<acción>`.
- La API exige token de sesión y CSRF igual que el resto (los `POST` también renuevan la
  sesión).

**Plugin de prueba `plugins/wireshark`.** Demuestra una integración real con el netns:

- Entra en el netns del laboratorio con
  `nsenter -t $NETLAB_SUPERVISOR_PID -U -n --preserve-credentials -- …`, ejecuta
  `tcpdump -i <interfaz> -U -s 0 -w -` y transmite el pcap a `wireshark -k -i -`.
  Funciona porque el backend corre con el mismo usuario que creó el user namespace del
  supervisor (el usuario del servicio, o el usuario de desarrollo); no requiere root.
- Objetivos: `lab` captura en `any`; `interface` y `bridge` usan su nombre; `vm` usa el
  tap de la primera NIC de la VM.
- Acciones:
  - **Abrir en Wireshark** (`open`, sin timeout): necesita `wireshark` en `PATH` y que el
    entorno del backend tenga `DISPLAY` o `WAYLAND_DISPLAY`. Cerrar Wireshark o pulsar
    *Cancelar* termina también `tcpdump`. En el servicio systemd no hay sesión gráfica
    por defecto; en ese caso usar la captura de prueba.
  - **Captura de prueba (5 s)** (`capture`): guarda el `.pcap` en
    `<lab_dir>/plugin-output/wireshark/captura-AAAAMMDD-HHMMSS.pcap`, muestra el número
    de paquetes y las primeras líneas; no necesita Wireshark ni sesión gráfica.
  - **Diagnóstico** (`diagnose`): comprueba herramientas, sesión gráfica, acceso al
    netns (lista enlaces e interfaces que ve el laboratorio) y taps de las VMs.
- El pcap se escribe dentro del directorio del laboratorio, así que se borra con él.
- Wireshark busca `dumpcap` junto a su ejecutable y lo usa incluso cuando la
  captura llega por `stdin`. Si el `dumpcap` del sistema no es ejecutable por el usuario
  (habitual en paquetes Linux: `root:wireshark 0754`), el plugin crea en
  `<home>/cache/wireshark-prefix/` una copia propia de `wireshark` y `dumpcap` con modo
  `0755`, sin setuid ni capabilities: la copia de `dumpcap` solo lee el pcap que llega por
  `stdin` y no abre interfaces del host. Así «Abrir en Wireshark» funciona sin `sudo` ni
  modificar el sistema; «Diagnóstico» indica si `dumpcap` es ejecutable y qué ruta se usa.
- Opcionalmente se puede usar el `dumpcap` del sistema añadiendo el usuario al grupo
  `wireshark` (`sudo usermod -aG wireshark "$USER"` y volver a iniciar sesión).
  `install.sh` añade al grupo `wireshark`, si existe, al usuario del servicio (`netlab`) y
  al que invoca `sudo`.
- `NETLAB_CAPTURE_SECS` permite acortar la captura de prueba (los tests usan `1`).

**Crear un plugin propio.** Crea `plugins/<id>/plugin.json` con `entry` apuntando a un
ejecutable relativo (por ejemplo `run` con `chmod +x`), declara `targets` y `requires`, y
lee el contexto JSON de `stdin` o las variables `NETLAB_*`. El backend no necesita
reiniciarse para plugins nuevos en directorios ya buscados: la lista se recalcula en cada
consulta. Prueba primero una acción con `timeout_secs` corto y usa el objetivo `lab`; si
el script falla, el job queda en `failed` con su `stderr` en la UI.

**Seguridad de los plugins.** Un plugin es código local que se ejecuta como proceso hijo
del backend, con los permisos del usuario del servicio y **fuera** del aislamiento del
netns del laboratorio (igual que el shell del host). Por eso solo debe escribir en los
directorios de plugins quien administre el servicio: en la instalación real
`<home>/plugins` es propiedad de `netlab`, y el usuario de escritorio no puede modificarlo;
en desarrollo, cualquiera que pueda escribir en `plugins/` o `NETLAB_PLUGINS_DIR` puede
ejecutar código como el backend. El backend no descarga plugins de la red y valida
nombres, rutas de `entry`, objetivos y acciones. Para inspeccionar solo tráfico del
laboratorio, los plugins pueden usar el netns como hace Wireshark; para tocar el host
necesitan los permisos del usuario del servicio, no root.

**API de plugins.**

| Método | Ruta | Uso |
|---|---|---|
| `GET` | `/api/plugins` | lista plugins, requisitos, acciones y directorios buscados |
| `POST` | `/api/plugins/{id}/run` | lanza una acción: `{ action, lab_id, target: { kind, name } }` |
| `GET` | `/api/plugins/jobs?lab_id={lab}` | ejecuciones (opcionalmente filtradas por laboratorio) |
| `GET` | `/api/plugins/jobs/{job_id}` | estado, salida y error de una ejecución |
| `POST` | `/api/plugins/jobs/{job_id}/cancel` | cancela una ejecución en curso (SIGTERM → SIGKILL al grupo) |

Ejemplo con `curl` (token de `~/.netlab-workstation/session.token`):

```bash
TOKEN=$(cat ~/.netlab-workstation/session.token)
curl -s -H "x-netlab-token: $TOKEN" http://127.0.0.1:8787/api/plugins | jq .
curl -s -H "x-netlab-token: $TOKEN" -H 'Content-Type: application/json' \
  -d '{"action":"diagnose","lab_id":"<id>","target":{"kind":"lab","name":""}}' \
  http://127.0.0.1:8787/api/plugins/wireshark/run | jq .
```

### Servidor MCP para agentes de IA

El subcomando `mcp` expone NetLab Workstation como servidor **Model Context
Protocol** por stdio (JSON-RPC 2.0, un objeto compacto por línea). No habla
directamente con netns, QEMU ni el host: traduce cada herramienta a la API HTTP
local del backend `serve` en `127.0.0.1:<puerto>` y se autentica con el token de
`<home>/session.token` (el mismo de la UI; si la sesión caduca y el token rota,
relee el archivo y reintenta una vez).

Requisitos:

- El backend `netlab-workstation serve` debe estar arrancado en el mismo
  `NETLAB_HOME` y puerto (por defecto `8787`).
- El proceso MCP se ejecuta con el mismo usuario y `NETLAB_HOME` que el servicio
  para poder leer `session.token` (0600).

Configuración típica en un cliente MCP (Claude Desktop, OpenCode, etc.):

```json
{
  "mcpServers": {
    "netlab-workstation": {
      "command": "/ruta/a/netlab-workstation",
      "args": ["mcp", "--port", "8787"],
      "env": { "NETLAB_HOME": "/home/tu-usuario/.netlab-workstation" }
    }
  }
}
```

Herramientas disponibles (prefijo `netlab_`): preflight; listar, consultar,
crear, borrar, exportar e importar laboratorios; bridges, veth y VLAN;
alta/baja/arranque/parada de VMs, attach de NICs, ISO y consola serial;
nodos lógicos (crear, borrar, añadir/quitar puertos), cables (conectar,
desconectar), disposición de nodos (`netlab_set_nodes_layout`), configuración
de routers netns (`netlab_configure_router`) y master L2 de interfaces
(`netlab_set_interface_master`); instantáneas de VM y de topología; uplink
autorizado (con `l2`); plugins y sus ejecuciones; y ajustes/ISOs.

Seguridad: el MCP hereda todas las validaciones y la auditoría de la API. Las
acciones destructivas o privilegiadas (`netlab_delete_lab`, `netlab_delete_vm`,
`netlab_delete_bridge`/`link`, `netlab_create_uplink`) solo deben invocarse con
confirmación explícita del usuario; la descripción de cada herramienta lo
indica al modelo. Los fallos de una herramienta vuelven como resultado MCP con
`isError: true` y los errores de protocolo como error JSON-RPC.

## Instalación

```bash
cargo build --release
sudo ./install.sh
```

El instalador es interactivo y pregunta:

1. **Qué instalar**: *solo el binario* o *servicio del sistema* (opción por defecto).
   - **Solo binario**: copia `/usr/local/bin/netlab-workstation`, los plugins en
     `/usr/local/share/netlab-workstation/plugins` y un lanzador en el menú
     (`/usr/local/bin/netlab-workstation-launch`) que ejecuta la aplicación en la sesión
     del usuario con estado en `~/.netlab-workstation`. No crea usuario `netlab`, servicio
     systemd ni helper de uplink autorizado.
   - **Servicio del sistema**: crea el usuario `netlab`, su home
     `/home/netlab/.netlab-workstation`, el servicio `netlab-workstation.service`, la
     regla `/etc/sudoers.d/netlab-workstation` (solo para `uplink-helper`), copia los
     plugins en `<estado>/plugins`, crea `<estado>/isos` para tus ISOs y precarga los
     módulos de red (incluidos los de NAT).
2. **Cuándo iniciar el servicio** (solo en modo servicio):
   - **Al arrancar el sistema** (opción por defecto): `systemctl enable` + `restart`.
   - **Al hacer clic en la aplicación del menú**: el servicio no se habilita al arranque;
     el lanzador del menú lo inicia (`systemctl start`) y después abre el navegador.
     Para ello se instala la regla polkit
     `/etc/polkit-1/rules.d/50-netlab-workstation.rules`, que permite a usuarios locales
     activos iniciar/detener únicamente `netlab-workstation.service` sin contraseña.

El instalador comprueba antes las dependencias obligatorias (`ip`, `unshare`,
`nsenter`, `qemu-system-x86_64`, `qemu-img`) y avisa si falta `iptables` (necesario para
el NAT del uplink y de los routers netns). Si el puerto del servicio ya está ocupado por
otro proceso, aborta con un mensaje claro en lugar de entrar en un bucle de reinicios.

En ambos modos se añade el acceso directo
`/usr/share/applications/netlab-workstation.desktop` con icono en
`/usr/share/icons/hicolor/scalable/apps/netlab-workstation.svg`; las categorías son
`Development` y `Network` (esta última es la categoría estándar de freedesktop que los
escritorios suelen mostrar como **Desarrollo** e **Internet**).

- En entornos no interactivos (sin TTY) o para automatizar la instalación se puede fijar
  la elección con `INSTALL_MODE=binario|servicio` y `SERVICE_START=arranque|menu`
  (por defecto sin TTY: servicio con arranque al inicio).
- `PORT` y `BIN_SRC` se pueden sobrescribir al instalar:
  `sudo PORT=8790 BIN_SRC=./netlab-workstation ./install.sh`.
- En modo servicio, `ISO_SRC=/ruta/iso-o-carpeta` copia las `*.iso` indicadas a
  `<estado>/isos` (la carpeta por defecto de la UI):
  `sudo ISO_SRC=/home/aeghost/lab_redes/iso ./install.sh`.
- La UI queda en `http://127.0.0.1:$PORT`.
- Si existe el grupo del sistema `wireshark`, el instalador añade a él los usuarios
  `netlab` (en modo servicio) y `SUDO_USER` para que `dumpcap` sea ejecutable; el plugin
  también funciona sin ese permiso con su copia sin privilegios en la caché del estado.

```bash
sudo ./install.sh --uninstall   # desinstala (conserva los datos)
```

La desinstalación elimina los artefactos de ambos modos (binario, lanzador, servicio,
regla sudoers, regla polkit, plugins del sistema, lanzador del menú e icono) y conserva
los datos de los laboratorios.

Hardening systemd: `ProtectSystem=strict`, `ProtectHome=read-only`,
`ReadWritePaths` limitado al estado, `RuntimeDirectory=netlab-uplink`,
`PrivateTmp`, `ProtectKernelTunables=no` (necesario para que el helper y los
routers netns activen `ip_forward`), `ProtectKernelModules/Logs`,
`ProtectControlGroups`, `ProtectClock`, `ProtectHostname`,
`RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`,
`RestrictNamespaces=user net mnt`, `RestrictSUIDSGID`, `RestrictRealtime`,
`LockPersonality`, `UMask=0077`, `NoNewPrivileges=no` (necesario para que `sudo -n`
pueda ejecutar el helper de uplink; el resto de la operación corre sin privilegios).

## Cómo funciona

```
Browser (127.0.0.1:8787, token de sesión)
   │  HTTP/JSON + WebSocket (terminales, serial, VNC)
Axum backend (usuario netlab, sin privilegios de red en el host)
   ├─ Auth: token por sesión, CSRF, idle-expiry, CSP
   ├─ LabManager: labs, ajustes/ISOs, topología, export/import, uplink
   ├─ Preflight: namespaces, KVM, QEMU, módulos, xorriso
   └─ Supervisor del lab (unshare -Urnm)
         ├─ sysfs remontado → solo ve sus interfaces
         ├─ bridge lab0 + bridges/veth/VLAN/taps (uno por NIC)
         ├─ QEMU/KVM con -netdev tap × NIC, qcow2, ISO, seed cloud-init
         ├─ consola serial multiplexada (socket) + log
         ├─ QMP (snapshots) y VNC sobre socket Unix
         └─ shell PTY del netns
```

- El backend habla con cada supervisor por un socket Unix con JSON por línea.
- Cada laboratorio se autoguarda en `<home>/labs/<id>/lab.json` tras cada cambio de
  topología; al arrancar el backend se lanza un supervisor nuevo por cada `lab.json` y se
  recrean bridges, veth, VLAN y VMs (detenidas) con sus discos.
- Los QEMU se lanzan desde un hilo lanzador persistente con `PR_SET_PDEATHSIG`, así
  que no sobreviven al supervisor ni mantienen vivo el netns.
- La UI nunca llama a `ip` ni a QEMU: todo pasa por el supervisor del laboratorio.
- No hay daemon de Docker, Podman ni conexión a libvirt.

### Seguridad

- Bind exclusivo en `127.0.0.1` y validación del header `Host` (anti DNS-rebinding).
- **Token por sesión** en `<home>/session.token` (0600), inyectado en `index.html` y
  exigido en `x-netlab-token` (o `?token=` para descargas y WebSocket) en toda la API
  salvo `/api/health`.
- La sesión caduca por inactividad (12 h por defecto, `NETLAB_IDLE_SECS`); el token
  rota y la UI muestra un aviso para recargar.
- CSRF: se valida `Origin`/`Sec-Fetch-Site` (solo loopback/same-origin).
- CSP estricta (`default-src 'self'`, sin scripts inline), `X-Frame-Options: DENY`,
  `nosniff`, `no-referrer`, `Cache-Control: no-store`.
- Validación estricta de nombres de interfaces, VMs, bridges, instantáneas y rutas.
- El terminal del host exige confirmación explícita en la UI y `confirm=host` en el backend.
- Las acciones destructivas piden confirmación en la UI.
- Los plugins se cargan solo de directorios locales, nunca de la red; su ejecución exige
  token/CSRF y sus procesos se lanzan sin shell, con `entry` relativo al plugin y grupos
  de procesos propios para poder cancelarlos. Corren con el usuario del servicio fuera del
  netns del lab, así que los directorios de plugins deben ser de confianza (ver arriba).
- El shell del laboratorio es `root` **solo dentro del user namespace** (uid 0 asignado
  al usuario sin privilegios del servicio) y está aislado en red por el netns; no es
  root del host. Comparte el sistema de archivos del usuario que ejecuta el backend, así
  que puede leer y escribir lo que ese usuario pueda (incluido el estado de NetLab).
  Para aislar el estado, ejecuta el servicio con el usuario dedicado `netlab`.

### API principal

| Método | Ruta | Uso |
|---|---|---|
| `GET` | `/api/health` | salud (sin token) |
| `GET` | `/api/preflight` | comprobaciones del sistema |
| `GET/POST` | `/api/settings` | ajustes (`iso_dir`) |
| `GET` | `/api/isos` | ISOs del directorio y recientes |
| `POST` | `/api/isos/upload?name=…` | subir `.iso`/`.img`/`.qcow2` al directorio (`&overwrite=true`) |
| `GET` | `/api/plugins` | plugins de integración y requisitos |
| `POST` | `/api/plugins/{id}/run` | lanzar acción de un plugin sobre un laboratorio |
| `GET` | `/api/plugins/jobs` | ejecuciones de plugins (`?lab_id=`) |
| `GET` | `/api/plugins/jobs/{job_id}` | estado y salida de una ejecución |
| `POST` | `/api/plugins/jobs/{job_id}/cancel` | cancelar una ejecución en curso |
| `GET/POST` | `/api/labs` | listar / crear laboratorio |
| `DELETE` | `/api/labs/{id}` | destruir laboratorio (y limpiar uplink) |
| `GET` | `/api/labs/{id}/state` | topología, VMs, interfaces, auditoría |
| `GET` | `/api/labs/{id}/export` | exportar topología JSON |
| `POST` | `/api/labs/import` | importar topología como lab nuevo |
| `GET/POST` | `/api/labs/{id}/topology-snapshots` | listar / guardar instantánea de topología |
| `POST` | `/api/labs/{id}/topology-snapshots/{name}/restore` | restaurar en lab nuevo |
| `POST` | `/api/labs/{id}/uplink` | veth + ruta L3 o modo L2 (`l2: true`) (+ NAT opcional) autorizado |
| `POST` | `/api/labs/{id}/nodes` | crear nodo lógico (equipo/router/switch/internet) y su primitiva |
| `DELETE` | `/api/labs/{id}/nodes/{node}` | borrar nodo lógico, sus cables y su primitiva |
| `POST` | `/api/labs/{id}/nodes/{node}/ports` | añadir puerto/NIC lógica |
| `DELETE` | `/api/labs/{id}/nodes/{node}/ports/{port}` | quitar puerto libre (sin cables) |
| `POST` | `/api/labs/{id}/nodes/{node}/config` | configurar router netns (IPv4 por puerto, forwarding, gateway, NAT) |
| `POST` | `/api/labs/{id}/cables` | conectar dos puertos lógicos (`{a:{node,port},b:{node,port}}`) |
| `DELETE` | `/api/labs/{id}/cables/{cable}` | eliminar cable y limpiar sus primitivas |
| `POST` | `/api/labs/{id}/layout` | guardar posiciones de nodos (`view`: `logical` o `hood`) |
| `POST` | `/api/labs/{id}/interfaces/{iface}/master` | esclavizar interfaz a bridge o liberarla (`master: null`) |
| `POST` | `/api/labs/{id}/bridges` | crear bridge (y nodo switch lógico) |
| `DELETE` | `/api/labs/{id}/bridges/{name}` | borrar bridge sin puertos |
| `POST` | `/api/labs/{id}/links` | crear veth (`{name, peer}`) |
| `DELETE` | `/api/labs/{id}/links/{name}` | borrar veth |
| `POST` | `/api/labs/{id}/vlans` | crear VLAN 802.1Q |
| `POST` | `/api/labs/{id}/vms` | crear VM (`nics`, `mac`, `iso`, `cloud_init`, `role`, `subtype`) |
| `DELETE` | `/api/labs/{id}/vms/{name}` | borrar VM y su disco |
| `POST` | `/api/labs/{id}/vms/{name}/start\|stop\|attach\|iso` | arrancar, parar, mover NIC, fijar ISO |
| `GET` | `/api/labs/{id}/vms/{name}/serial` | log serial |
| `GET/PUT` | `/api/labs/{id}/vms/{name}/disk` | descargar / restaurar disco qcow2 |
| `GET/POST` | `/api/labs/{id}/vms/{name}/snapshots` | listar / crear instantánea |
| `POST` | `/api/labs/{id}/vms/{name}/snapshots/{snap}/restore` | restaurar instantánea |
| `DELETE` | `/api/labs/{id}/vms/{name}/snapshots/{snap}` | borrar instantánea |
| `WS` | `/ws/labs/{id}/shell` | shell PTY en el netns del lab |
| `WS` | `/ws/labs/{id}/routers/{name}/shell` | shell PTY dentro del netns de un router ligero |
| `WS` | `/ws/labs/{id}/vms/{name}/serial` | consola serial interactiva |
| `WS` | `/ws/labs/{id}/vms/{name}/vnc` | proxy VNC (RFB nativo en `gui`; noVNC en la UI web legacy) |
| `WS` | `/ws/host/shell?confirm=host` | shell del host (con confirmación) |

## Tests, calidad y desarrollo

Comprobaciones antes de dar por bueno un cambio (todas deben pasar):

```bash
cargo fmt --check                         # formato Rust (rustfmt)
cargo clippy --all-targets -- -D warnings # lints sin avisos
cargo test                                # tests unitarios + integración
for f in assets/*.js; do node --check "$f"; done  # sintaxis del frontend
bash -n install.sh plugins/wireshark/run  # sintaxis de los scripts de shell
```

- **Tests unitarios** (`#[cfg(test)]` en los módulos): validación de ajustes/ISOs,
  límites de salida de plugins sin partir UTF-8, ids/comandos válidos y carga de
  manifiestos (incluidos `entry` con `..` y JSON inválido).
- **Tests de integración** (`tests/integration.rs`): arrancan el binario real con un
  `NETLAB_HOME` temporal y un puerto libre, hablan HTTP crudo y crean **laboratorios
  descartables**: autenticación, CSRF, cabeceras, ciclo de vida de topología (bridges,
  veth, VLAN, multi-NIC, cloud-init, export/import, instantáneas de topología),
  autoguardado en `lab.json` (versión 2 con `logical`) y restauración tras reiniciar el
  backend con sus nodos lógicos, cables, routers netns y posiciones (equipo VM,
  router netns, switches bridge, veth, configuración de router con IPv4 por puerto,
  esclavizado L2 desde «Bajo el capó»), VM real
  (arranque, serial, snapshots en caliente y en frío, backup/restauración de disco),
  fallo limpio del uplink sin autorización y **plugins**: descubrimiento, manifiestos
  inválidos, plugin no disponible, cancelación y timeout, y el plugin Wireshark
  (diagnóstico, objetivo VM y captura de prueba de 1 s) contra un netns real. Si
  `unshare -Urnm`, QEMU o los requisitos de Wireshark no están disponibles, los tests
  afectados se omiten o avisan. `NETLAB_TEST_ISO=/ruta/iso` opcional hace que el test de
  VM verifique el arranque por consola serial.

### Convenciones de código y git

- **Rust**: documentación de módulo (`//!`) y de elementos públicos (`///`) explicando el
  contrato y los efectos laterales; `rustfmt` y `clippy -D warnings` limpios. Estado
  compartido con `Mutex`/`RwLock`; los errores de validación se convierten en 400 y los de
  recurso inexistente en 404 en `server.rs`.
- **Frontend**: JS sin framework, cada archivo es un IIFE que amplía `window.NL`; los
  comentarios JSDoc de cabecera describen la responsabilidad del módulo y las funciones
  documentan parámetros/estado que manejan. Todo texto dinámico pasa por `esc()` antes de
  insertarse como HTML.
- **Git**: rama `main` (sin remoto configurado), commits en español y atómicos; LF para
  todo el texto (`.gitattributes` + `core.autocrlf=false`), estilo de indentación en
  `.editorconfig`. `target/` y el estado local/artefactos (`.netlab-workstation/`,
  `*.pcap`, `*.log`, `plugin-output/`) están ignorados en `.gitignore`; nunca se commitean
  binarios de compilación. El repositorio no contiene credenciales ni claves.

## Limitaciones conocidas

- Al reiniciar el backend los laboratorios se restauran con la topología y sus VMs
  **detenidas**: las que estaban arrancadas no se encienden solas (pulsa *Arrancar*) y
  el uplink autorizado no se conserva (debe reautorizarse; su nodo Internet y su cable
  sí se restauran, y el extremo se recoloca al autorizar). Los laboratorios creados con
  versiones anteriores (sin `lab.json`) no se pueden restaurar; sus discos siguen en
  `<home>/labs/<id>/vms`. Los `lab.json` versión 1 (sin `logical`) se migran al
  sintetizar nodos y cables a partir de las NICs conectadas.
- Las VLAN 802.1Q se editan solo en la vista «Bajo el capó»; el cableado access/trunk
  lógico sobre VLAN queda para una fase posterior.
- Un router netns no tiene sistema operativo propio: ofrece shell dentro de su netns y
  configuración IPv4/forwarding/gateway/NAT; para enrutado avanzado usa un router VM con
  ISO propia. Los cables lógicos no admiten bucles ni más de un cable por puerto.
- Un nodo Internet solo admite un cable; para reconectarlo hay que desconectar el cable
  anterior. El uplink en modo L2 no asigna IP ni ruta en el laboratorio hasta que el
  extremo se conecta a un router netns (a un switch/VM queda como extremo L2).
- `lab.json` incluye la configuración de cloud-init (incluida la contraseña, si la hay):
  vive con permisos 0600 dentro del estado local y no se exporta fuera de él.
- **Contenedores rootless (Podman) dentro del netns**: no incluidos. Estaban planteados
  en la Fase 3 «si se aprueba» y no se ha aprobado su inclusión.
- Un bridge con puertos no se puede eliminar hasta vaciarlo.
- El instalador (`install.sh`) está validado en sintaxis pero no se ha probado en una
  instalación real como root en esta máquina; el uplink requiere esa regla sudoers.
- ISO sin soporte de consola serial → usar la pantalla VNC.
- Las posiciones personalizadas de los nodos (view lógica y bajo el capó) se guardan en
  el servidor, viajan en `lab.json`/export/import y se restauran con la topología; la
  disposición de los paneles flotantes sigue viviendo en el `localStorage` del navegador.
- Las ejecuciones de plugins viven en memoria del backend y su salida se trunca a 64 KiB
  por flujo; no se persisten entre reinicios ni se pueden descargar aparte (la captura de
  prueba queda como `.pcap` en el directorio del laboratorio).
- La acción «Abrir en Wireshark» necesita que el backend tenga una sesión gráfica
  (`DISPLAY`/`WAYLAND_DISPLAY`); el servicio systemd no la tiene, así que desde la
  instalación como servicio usa «Captura de prueba» y abre el `.pcap` desde el host (o
  ejecuta el backend en tu sesión gráfica para desarrollo).
- El shell del laboratorio comparte el sistema de archivos del usuario del servicio
  (el user namespace aísla privilegios y red, no el home). No lo uses como sandbox de
  archivos; el aislamiento fuerte de archivos requeriría un montaje propio para el lab.

Consulta [roadmap.md](roadmap.md) para el detalle de fases.

## Licencia

NetLab Workstation se distribuye bajo la **GNU Affero General Public License v3.0 o
posterior** (`AGPL-3.0-or-later`). El texto completo está en [LICENSE](LICENSE).

Copyright (C) 2026 andyequinteroo@gmail.com.

Esto significa, en resumen:

- Puedes usar, estudiar, modificar y hacer *fork* del proyecto, también en GitHub u
  otras plataformas de proyectos abiertos.
- Si distribuyes una versión modificada, o la ofreces como servicio de red (por
  ejemplo, una instancia alojada de la UI/API), debes publicar el código fuente
  completo de esa versión bajo la misma licencia y conservar los avisos de autoría.
- No se permite crear una versión privativa o de código cerrado a partir de este
  trabajo: cualquier obra derivada que se distribuya o se preste como servicio debe
  seguir siendo open source bajo AGPL.
- La licencia **no prohíbe** el uso o la modificación estrictamente privados e
  internos (sin distribución ni servicio a terceros), porque eso es parte de la
  definición de open source; tampoco puede impedir por sí sola el uso de IA sobre el
  código. Si una obra derivada generada con IA se distribuye o se ofrece como
  servicio, le aplican las mismas obligaciones de copyleft en la medida en que la ley
  la considere una obra derivada.

Las librerías de terceros incluidas en `assets/vendor/` y `assets/novnc/` conservan
sus licencias originales (véanse sus archivos `LICENSE`/`*LICENSE*`).

## Estructura

```
src/
  main.rs        # CLI: serve / gui / preflight / mcp / supervisor / uplink-helper
  server.rs      # Axum, API REST, WebSockets, auth, CSP
  mcp/           # servidor MCP por stdio (JSON-RPC) que usa la API local
    mod.rs       # protocolo, sesión, errores y helpers de herramientas
    tools/       # catálogo y despacho por dominio (labs, l2, vms, logical, plugins, system)
  client.rs      # cliente HTTP local con token y reintento 401 (MCP y frontend nativo)
  validate.rs    # validadores compartidos de ids, nombres y rutas
  native/        # frontend principal egui/eframe (subcomando gui)
    mod.rs       # arranque del backend embebido o conexión a un serve existente
    api.rs       # reexportación fina del cliente HTTP compartido
    app/         # estado, tareas, actualización, formato y bucle eframe
    views/       # una vista por archivo (hood, máquinas, red, terminal, auditoría, plugins, ajustes)
    dialogs/     # diálogos por familia y helpers puros de formularios
    topology.rs  # vista de topología lógica interactiva
    terminal.rs  # terminal WebSocket del cliente nativo
    term_emu.rs  # emulador VT/ANSI mínimo (colores, cursor, pantalla alternativa)
    vnc.rs       # cliente VNC/RFB nativo sobre el WebSocket de QEMU
  auth.rs        # token de sesión y caducidad por inactividad
  manager.rs     # ciclo de vida de labs, ajustes/ISOs, topología, uplink
  plugins.rs     # plugins de integración: manifiestos, ejecución, jobs, cancelación
  supervisor/    # netns, L2, VMs/QEMU, serial/VNC, snapshots, shell, lógica, routers
    mod.rs       # Sup, arranque, despacho RPC, auditoría y estado
    l2.rs        # bridges, veth, VLAN, master y enlaces L2
    vms.rs       # alta, arranque, parada, NICs, ISO y snapshots de VM
    qemu.rs      # QEMU, QMP/HMP, cloud-init y hub serial
    logical.rs   # nodos lógicos, puertos, cables, layout y estado lógico
    logical_model.rs # cálculos puros de puertos, ids, veth, bridges auxiliares y posiciones
    routers.rs   # routers netns, puertos, forwarding y NAT
    uplink.rs    # extremo del uplink dentro del netns
    netns.rs     # helpers ip/nsenter, interfaces y validaciones
    terminal.rs  # shell del laboratorio y de routers por PTY
    tests.rs     # tests unitarios de helpers puros
  uplink.rs      # helper root de uplink y NAT
  settings.rs    # ajustes persistentes (iso_dir, ISOs recientes)
  pty.rs         # shell PTY del laboratorio / host
  protocol.rs    # tipos compartidos
  preflight.rs   # comprobaciones del sistema
assets/
  index.html     # UI (sidebar, vistas, modales)
  core.js        # estado, API con token, modales, ISOs
  panels.js      # gestor de paneles flotantes (arrastre, resize, z-order, cierre)
  topology.js    # SVG de topología, posiciones libres por lab e inspector
  logical.js     # vista lógica, nodos/puertos/cables, router netns y modales
  views.js       # máquinas, red, terminal, auditoría, ajustes, modales
  plugins.js     # vista de plugins de integración y ejecuciones
  terminals.js   # paneles xterm.js (lab/host/serial) y noVNC
  app.js         # orquestación, polling, arrastre de nodos y acciones
  app.css
  vendor/        # xterm.js 5.5 + addon-fit 0.10 (vendorizado)
  novnc/         # noVNC 1.7.0 (vendorizado)
  netlab-workstation.svg  # icono del lanzador del menú de aplicaciones
plugins/
  wireshark/     # plugin de prueba: plugin.json + run (tcpdump en el netns → Wireshark)
tests/
  integration.rs # tests de integración con labs descartables
install.sh       # usuario netlab + systemd + sudoers del helper de uplink + plugins
.editorconfig    # estilo de indentación/finales de línea por tipo de archivo
.gitattributes   # normaliza texto a LF y marca binarios
.gitignore       # excluye target/, estado local, capturas, logs y editores
AGENTS.md        # guía para agentes de código (seguridad, comandos, convenciones)
CLAUDE.md        # punto de entrada para Claude Code (importa AGENTS.md)
.cursor/rules/   # reglas equivalentes para Cursor
.github/         # instrucciones para GitHub Copilot
LICENSE          # GNU AGPL v3.0 (texto completo de la licencia)
roadmap.md
```

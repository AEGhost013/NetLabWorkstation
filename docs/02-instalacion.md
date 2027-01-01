# Instalación y operación

## Requisitos

- Linux con **user namespaces** habilitados (`unshare -Urnm true` funciona).
- `ip` (iproute2), `unshare` (util-linux), `nsenter` (util-linux), `mount`,
  `socat`.
- `qemu-system-x86_64` y `qemu-img`.
- `xorriso` para generar seeds de cloud-init (opcional; solo si se usa
  cloud-init).
- Módulos `bridge`, `tun`, `veth` y `8021q` (el instalador los precarga).
- `/dev/kvm` para aceleración; si falta, QEMU usa TCG (lento).
- Opcional: `sudo` con la regla sudoers del instalador para el uplink
  autorizado; `iptables` para el NAT opcional y `dnsmasq` para el servidor DHCP
  del uplink.
- Opcional (plugin Wireshark): `tcpdump`, `nsenter`, `python3`, `ip` y
  `wireshark` (paquete p. ej. `wireshark-qt`). Sin Wireshark el plugin sigue
  disponible para diagnóstico y capturas `.pcap`.
- Rust estable y Cargo (edition 2021), más un enlazador/C instalado
  (por ejemplo `build-essential` y `pkg-config` en Debian/Ubuntu).

Comprobación del entorno:

```bash
cargo run --release -- preflight
```

`preflight` ejecuta comprobaciones sin modificar el sistema:

| Comprobación | Obligatoria | Qué verifica |
|---|---|---|
| `unshare` | Sí | util-linux disponible |
| `User namespaces` | Sí | `unshare -Ur true` |
| `L2 aislado (bridge + veth + VLAN)` | Sí | `unshare -Urnm` crea bridge, veth y VLAN 802.1Q |
| `Netns anidado (router netns)` | Sí | `unshare -n` funciona dentro del netns del lab |
| `nsenter` | Sí | util-linux; necesario para routers netns y plugins |
| `KVM` | No | `/dev/kvm` accesible (si no, TCG) |
| `TAP/TUN` | Sí | `/dev/net/tun` existe |
| `QEMU` | Sí | `qemu-system-x86_64 --version` |
| `qemu-img` | Sí | `qemu-img --version` |
| `xorriso` | No | Necesario para cloud-init |
| `Módulos del kernel` | Sí | `/lib/modules/<kernel>` existe |
| `iproute2` | Sí | `ip -V` |

El subcomando sale con código 1 si falla alguna comprobación obligatoria.

## Desarrollo

El estado debe aislarse con `NETLAB_HOME` temporal para no tocar datos reales:

```bash
# Comprobar el entorno sin modificar el sistema
cargo run --release -- preflight

# Compilar el binario de release (backend y GUI nativa)
cargo build --release

# Ejecutar el frontend nativo con backend embebido y estado aislado
NETLAB_HOME=/tmp/opencode/netlab-dev ./target/release/netlab-workstation gui --port 8787

# Equivalente en un solo paso (recompila si hay cambios)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --port 8787

# Backend/API local en desarrollo con estado aislado (sin interfaz gráfica)
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- serve --port 8787
```

Tras editar `src/native/` hay que recompilar y reiniciar el binario en
ejecución; una copia instalada en `/usr/local/bin/netlab-workstation` no se
actualiza hasta volver a ejecutar `sudo ./install.sh`.

`serve` expone solo la API REST/WebSocket en `http://127.0.0.1:8787` (la usan
el frontend nativo y el MCP). La interfaz de usuario es siempre el frontend
nativo:

```bash
NETLAB_HOME=/tmp/opencode/netlab-dev cargo run --release -- gui --port 8787
```

## Instalación con `install.sh`

```bash
cargo build --release
sudo ./install.sh
```

El instalador es interactivo y debe ejecutarse como root (`./install.sh --help`
muestra la ayuda y las variables; las opciones desconocidas fallan con código 2):

1. **Qué instalar**:
   - **Solo binario**: copia `/usr/local/bin/netlab-workstation`, los plugins
     en `/usr/local/share/netlab-workstation/plugins` y un lanzador en el menú
     (`/usr/local/bin/netlab-workstation-launch`) que abre el frontend nativo
     (`gui`, con backend embebido) en la sesión del usuario con estado en
     `~/.netlab-workstation`. No crea usuario `netlab` ni servicio systemd.
     Si se ejecuta con `sudo` desde una cuenta normal, instala
     `/etc/sudoers.d/netlab-workstation` autorizando solo a esa cuenta a invocar
     `/usr/local/bin/netlab-workstation uplink-helper` sin contraseña. Así puede
     autorizar uplinks desde la aplicación sin ejecutar el backend como root.
   - **Servicio del sistema** (opción por defecto): crea el usuario `netlab`
     (o reutiliza uno existente respetando su home), su estado
     `/home/netlab/.netlab-workstation`, el servicio
     `netlab-workstation.service`, la regla
     `/etc/sudoers.d/netlab-workstation` (solo para `uplink-helper`), copia los
     plugins en `<estado>/plugins` y precarga los módulos de red. Requiere
     systemd en ejecución.
2. **Cuándo iniciar el servicio** (solo en modo servicio):
   - **Al arrancar el sistema** (por defecto): se habilita con systemd; el
     lanzador del menú comprueba que el puerto responda y abre el frontend
     nativo, avisando si el servicio no está activo.
   - **Al hacer clic en la aplicación del menú**: no se habilita al arranque;
     el lanzador del menú hace `systemctl start`, espera a que el puerto
     responda y abre el frontend nativo; si falla muestra el error y sugiere
     revisar el journal. Se instala la regla polkit
     `/etc/polkit-1/rules.d/50-netlab-workstation.rules`, que permite a usuarios
     locales activos iniciar/detener únicamente `netlab-workstation.service`
     sin contraseña.

En ambos casos el lanzador del menú usa `/usr/local/bin/netlab-workstation-launch`.

El binario se instala de forma atómica (archivo temporal + `mv`), igual que la
unidad systemd y la regla sudoers (validada con `visudo -cf` antes de colocarla),
para poder reinstalar sin fallos si el servicio está en marcha y sin dejar
archivos a medias si algo falla. Los plugins se copian de forma atómica por
directorio.

Para habilitar el uplink, instala o reinstala desde la sesión de la cuenta que
ejecuta la aplicación con `sudo ./install.sh`. Si se inicia el instalador desde
una sesión root que no proporciona `SUDO_USER`, no puede asociar la regla al
usuario de escritorio y avisa que el uplink no quedará autorizado. La opción
«solo binario» también necesita esa regla: `sudo -n` no solicita ni acepta una
contraseña durante la autorización del uplink. Inicia la app desde el launcher
instalado para que `sudoers` autorice la misma ruta de binario; ejecutar una
copia de desarrollo con `cargo run` usa otra ruta y no hereda ese permiso.

Si el usuario que invocó `sudo` (`SUDO_USER`) tiene una copia antigua en
`~/.local/bin/netlab-workstation` o `~/bin/netlab-workstation`, esa ruta suele ir
antes que `/usr/local/bin` en `PATH` y hace que `netlab-workstation` siga
ejecutando la versión vieja. Si el archivo es un binario de NetLab Workstation,
el instalador lo sustituye por un enlace simbólico a `/usr/local/bin/netlab-workstation`
(y solo elimina ese enlace al desinstalar); si es otro archivo, avisa sin tocarlo.

En ambos modos se añade:
- `/usr/share/applications/netlab-workstation.desktop`
- `/usr/share/icons/hicolor/scalable/apps/netlab-workstation.svg`
- Categorías `Development` y `Network`.

### Variables del instalador

- `INSTALL_MODE=binario|servicio` (por defecto sin TTY: `servicio`).
- `SERVICE_START=arranque|menu` (por defecto sin TTY: `arranque`).
- `PORT` (por defecto `8787`).
- `BIN_SRC` (por defecto `target/release/netlab-workstation`).
- `ISO_SRC` (solo modo servicio: copia `*.iso` a `<estado>/isos`).

Antes de instalar se comprueban las dependencias obligatorias (`ip`, `unshare`,
`nsenter`, `qemu-system-x86_64`, `qemu-img`) y se avisa de user namespaces,
`/dev/net/tun`, `/dev/kvm`, `iptables`, `dnsmasq`, `modprobe` o `xorriso` si faltan.

Ejemplo:

```bash
sudo PORT=8790 BIN_SRC=./netlab-workstation ./install.sh
```

### Hardening del servicio systemd

`ProtectSystem=strict`, `ProtectHome=read-only`, `ReadWritePaths` limitado al
estado, `PrivateTmp`, `ProtectKernelTunables`, `ProtectKernelModules`,
`ProtectKernelLogs`, `ProtectControlGroups`, `ProtectClock`,
`ProtectHostname`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
AF_NETLINK AF_PACKET` (`AF_PACKET` es necesario para `tcpdump` dentro del
netns en el plugin Wireshark), `RestrictNamespaces=user net mnt`,
`RestrictSUIDSGID`, `RestrictRealtime`, `LockPersonality`, `UMask=0077`,
`NoNewPrivileges=no` (necesario para que `sudo -n` ejecute el helper de uplink;
el resto corre sin privilegios). La unidad fija `HOME` y `NETLAB_HOME` al home
del usuario del servicio.

### Grupo Wireshark

Si existe el grupo del sistema `wireshark`, el instalador añade a él los
usuarios `netlab` (modo servicio) y `SUDO_USER` para que `dumpcap` sea
ejecutable. Aun así, el plugin funciona sin ese permiso usando una copia sin
privilegios en `<home>/cache/wireshark-prefix/`.

## Desinstalación

```bash
sudo ./install.sh --uninstall
```

Elimina los artefactos de ambos modos (binario, lanzador, servicio, regla
sudoers, regla polkit, plugins del sistema, lanzador del menú, icono, módulos
precargados y `/run/netlab-uplink`) y **conserva** los datos de los
laboratorios (`/home/netlab/.netlab-workstation`). El usuario del sistema se
elimina solo si lo creó el instalador (marca
`/var/lib/netlab-workstation/created-user`); si ya existía antes, se conserva.

## Estado y rutas

- Estado en desarrollo: `~/.netlab-workstation` o `NETLAB_HOME` o `--home`.
- Estado en el servicio: `/home/netlab/.netlab-workstation`.
- Estado del uplink (root): `/run/netlab-uplink/<lab_id>.json`; se limpia al
  borrar el laboratorio o desinstalar.
- Socket y PID del supervisor: `<home>/labs/<id>/control.sock` y
  `supervisor.pid`.
- Las ejecuciones de plugins viven en memoria del backend y no se persisten
  entre reinicios.

## Primer uso

1. Abrir NetLab Workstation desde el menú o ejecutar `netlab-workstation gui`.
2. Crear un laboratorio (levanta supervisor + bridge `lab0`).
3. Crear VMs con plantillas o parámetros propios, conectar NICs a bridges.
4. Arrancar VMs y abrir consola serial o VNC desde paneles flotantes.
5. Opcional: cablear nodos en la vista Lógica, configurar router netns,
   autorizar uplink, lanzar plugins.

Ver la guía detallada en [06-supervisor-red.md](06-supervisor-red.md) y
[07-frontend.md](07-frontend.md).

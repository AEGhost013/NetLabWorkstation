# Seguridad

## Principios

1. **No tocar la red del host**: todo el L2 de laboratorio queda dentro de su
   netns. El backend nunca ejecuta `ip`, `iptables` ni rutas del host.
2. **Sin daemons de contenedores**: no Docker, Podman ni libvirt.
3. **Uplink solo con autorización explícita** y a través de `uplink-helper` con
   `sudo -n`.
4. **Mínimo privilegio**: el backend corre sin privilegios de red en el host;
   el supervisor es root solo dentro de su user namespace.
5. **Estado y credenciales locales**: `session.token` y `lab.json` con permisos
   0600; nunca se commitean ni se imprimen en logs.

## Superficie de red

- Bind exclusivo en `127.0.0.1` (no configurable a otra interfaz).
- Validación de la cabecera `Host` contra loopback (anti DNS-rebinding).
- Validación de `Origin`/`Sec-Fetch-Site` (CSRF): solo loopback y same-origin
  en peticiones que modifican estado.
- CORS no habilitado; el frontend nativo y el MCP usan la API local.

## Autenticación de sesión

- Al arrancar se genera un token aleatorio de 256 bits (`/dev/urandom`, con
  fallback a dos UUID v4) y se escribe en `<home>/session.token` (0600,
  escritura atómica tmp+rename).
- El frontend nativo y el MCP leen el token de `<home>/session.token` y lo
  envían en `x-netlab-token` o `?token=`; se exige en toda la API salvo
  `/api/health`.
- **Caducidad por inactividad**: `NETLAB_IDLE_SECS` (por defecto 12 h). Los
  `GET` pasivos no renuevan; las operaciones que modifican estado y las
  terminales llaman a `touch()`. Al expirar, el token rota y los clientes lo
  releen del archivo para renovar la sesión.
- El token no se imprime en logs ni se incluye en ejemplos reales.

## Cabeceras y contenido

- CSP estricta con `default-src 'self'` y `frame-ancestors 'none'` como
  defensa adicional de la API local.
- `X-Frame-Options: DENY`.
- `X-Content-Type-Options: nosniff`.
- `Referrer-Policy: no-referrer`.
- `Cache-Control: no-store`.
- El backend no sirve archivos estáticos ni HTML; el frontend nativo dibuja con
  egui sin evaluar scripts del laboratorio.

## Aislamiento de laboratorios

- Cada laboratorio corre en `unshare -Urnm` (user + mount + net namespace).
- `sysfs` se remonta de forma privada en el mount namespace para que el
  supervisor solo vea sus interfaces.
- Los QEMU se lanzan desde un hilo persistente con `PR_SET_PDEATHSIG`, por lo
  que mueren con el supervisor y no mantienen vivo el netns.
- **Carpetas compartidas virtio-9p**: el invitado solo ve las carpetas que el
  usuario añade explícitamente a la VM (hasta 16, ruta absoluta existente
  canonicalizada y nombre validado). Se montan con `security_model=none` y
  `readonly=on` por defecto; activar la escritura permite a la VM modificar
  archivos del host en esa carpeta con los permisos del usuario del servicio.
  Los cambios no se aplican en caliente: requieren reiniciar la VM.
- El shell del laboratorio es `root` **solo dentro del user namespace** (uid 0
  mapeado al usuario sin privilegios del servicio) y está aislado en red. No es
  root del host. Comparte el sistema de archivos del usuario del backend, así
  que puede leer/escribir lo que ese usuario pueda, incluido el estado de
  NetLab. Para aislar el estado se recomienda el usuario dedicado `netlab`.
- El terminal del host se ejecuta fuera del netns; exige confirmación explícita
  en la UI y `confirm=host` en el backend.

## Uplink autorizado

- Único proceso root real: `uplink-helper`, invocado con `sudo -n` y acotado
  por `/etc/sudoers.d/netlab-workstation` únicamente a ese subcomando.
- El helper valida:
  - que se ejecuta como root (`geteuid() == 0`);
  - que `lab_id` y `host_if` son seguros;
  - que el PID pertenece a un supervisor de *ese* laboratorio (línea de
    comandos y propietario);
  - que existe `/proc/<pid>/ns/net`;
  - en modo `nat`, que la interfaz del host no existe ya; en modo `bridge`,
    que `host_if` existe, es una interfaz física y que no se pide NAT ni
    servidor DHCP de NetLab;
  - que el prefijo está entre `/24` y `/30` y que la combinación DHCP es
    coherente (`/30` no admite servidor DHCP; cliente DHCP en `nat` exige
    servidor de NetLab).
- Subred determinista `10.213.<octeto>.0/<prefijo>` en modo `nat`, sin
  colisión práctica dentro del rango. En modo `bridge` se usa una macvlan en
  modo puente sobre la interfaz física elegida, sin modificar su IP, rutas ni
  bridges del host.
- NAT opcional con `iptables` masquerade/forward solo para esa subred.
- Servidor DHCP opcional (`dnsmasq`) ligado exclusivamente al extremo host del
  veth, con opciones de puerta de enlace y DNS no locales.
- Cliente DHCP propio ejecutado dentro del netns del router; no lee ni
  modifica `/etc/resolv.conf` ni archivos del host.
- Estado root en `/run/netlab-uplink/<lab_id>.json`; se limpia al desactivar o
  reaplicar el uplink, borrar el laboratorio o desinstalar.
- Sin la regla sudoers el endpoint devuelve error claro y no toca el host.

## Validación de entrada

- `require_id`: id de laboratorio y `job_id` alfanuméricos de 1–64.
- `safe_vm`: nombre de VM ≤ 24, sin `/`, `..`, punto inicial; solo
  alfanuméricos, `-`, `_`, `.`.
- `safe_component`: ≤ 32, sin `/`, `..`, `-` inicial ni `.`/`..`.
- `iso_upload_name`: un único componente sin rutas ni punto inicial, extensión
  `.iso`/`.img`/`.qcow2`, máx. 160 caracteres.
- Nombres de interfaces, bridges, VLAN y snapshots validados antes de usarlos
  en `ip`/QEMU; nunca se pasa entrada del usuario a una shell.
- Subidas de ISOs/Imágenes: límite 64 GiB, temporal `.upload` + rename, firma
  `QFI\xfb` para qcow2, sin sobrescritura salvo `overwrite=true`.
- Subidas de disco: límite 600 GiB, solo VM detenida, firma `QFI\xfb`,
  temporal + rename.
- Descarga de disco: solo VM detenida y nombre validado.
- Plugins: `entry` relativo dentro del plugin y ejecutable; sin `..` ni rutas
  absolutas; lanzamiento sin shell; objetivos validados contra el estado real.

## Plugins

- Se cargan solo de directorios locales; nunca de la red.
- La ejecución exige token y CSRF.
- Se lanzan sin shell, en sesión/grupo de procesos propio (`setsid`) para poder
  cancelarlos (SIGTERM → SIGKILL 1,5 s).
- Capturan como máximo 64 KiB por flujo.
- Corren con el usuario del servicio **fuera** del netns del lab: un plugin es
  código local de confianza. En producción `<home>/plugins` pertenece a
  `netlab`; en desarrollo, cualquiera con escritura en `plugins/` o
  `NETLAB_PLUGINS_DIR` puede ejecutar código como el backend.
- La copia sin privilegios de `dumpcap` en
  `<home>/cache/wireshark-prefix/` no lleva setuid ni capabilities y solo lee
  el pcap recibido por `stdin`.

## Servicio systemd

- `ProtectSystem=strict`, `ProtectHome=read-only`, `ReadWritePaths` limitado
  al estado, `PrivateTmp`, `ProtectKernel*`, `ProtectControlGroups`,
  `ProtectClock`, `ProtectHostname`.
- `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`.
- `RestrictNamespaces=user net mnt`.
- `RestrictSUIDSGID`, `RestrictRealtime`, `LockPersonality`, `UMask=0077`.
- `NoNewPrivileges=no` únicamente para permitir `sudo -n` al helper de uplink;
  el resto de la operación corre sin privilegios.

## Reglas para agentes y desarrolladores

- No modificar `wlan0`, `br0`, bridges, taps o rutas del host.
- No leer ni modificar estado real del usuario en pruebas: usar `NETLAB_HOME`
  temporal (p. ej. `/tmp/opencode/netlab-test-*`).
- No borrar `~/.netlab-workstation`, discos qcow2 ni capturas sin permiso.
- No matar procesos ajenos (backend en 8787, supervisores/QEMU en ejecución)
  sin avisar y pedir permiso.
- No imprimir ni commitear `session.token` ni credenciales de cloud-init.
- No añadir dependencias incompatibles con AGPL-3.0 ni cambiar la licencia.

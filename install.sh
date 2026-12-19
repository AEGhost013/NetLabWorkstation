#!/usr/bin/env bash
# Instalador interactivo de NetLab Workstation (una sola ejecución como root).
#
#   cargo build --release
#   sudo ./install.sh
#
# Pregunta qué instalar:
#   1. Solo el binario: copia el ejecutable, los plugins y un lanzador en el
#      menú que ejecuta la aplicación en la sesión del usuario (sin servicio).
#   2. Servicio del sistema: crea el usuario `netlab`, su home de estado, el
#      servicio systemd, el helper de uplink por sudoers y precarga los módulos
#      de red. Además pregunta si el servicio debe arrancar con el sistema o
#      solo al hacer clic en la aplicación del menú.
#
# En entornos no interactivos (sin TTY) o con variables de entorno se puede
# fijar la elección:
#   INSTALL_MODE=binario|servicio  SERVICE_START=arranque|menu
# Por defecto sin TTY: INSTALL_MODE=servicio y SERVICE_START=arranque.
#
# La aplicación se ejecuta sin privilegios y solo administra sus propios
# network namespaces.
set -euo pipefail

SERVICE=netlab-workstation
USER_NAME=netlab
HOME_DIR=/home/netlab
STATE_DIR="$HOME_DIR/.netlab-workstation"
BIN_SRC="${BIN_SRC:-$(cd "$(dirname "$0")" && pwd)/target/release/netlab-workstation}"
ISO_SRC="${ISO_SRC:-}"
BIN_DST=/usr/local/bin/netlab-workstation
LAUNCHER_DST=/usr/local/bin/netlab-workstation-launch
PLUGINS_SYSTEM_DIR=/usr/local/share/netlab-workstation/plugins
PORT="${PORT:-8787}"
DESKTOP_FILE=/usr/share/applications/netlab-workstation.desktop
ICON_DST=/usr/share/icons/hicolor/scalable/apps/netlab-workstation.svg
ICON_SRC="$(cd "$(dirname "$0")" && pwd)/assets/netlab-workstation.svg"
POLKIT_RULE=/etc/polkit-1/rules.d/50-netlab-workstation.rules
SUDOERS_FILE=/etc/sudoers.d/$SERVICE

if ! [[ "$PORT" =~ ^[0-9]+$ ]] || ((PORT < 1 || PORT > 65535)); then
  echo "PORT inválido: $PORT" >&2
  exit 1
fi

if [[ ${EUID} -ne 0 ]]; then
  echo "Ejecuta este instalador con sudo." >&2
  exit 1
fi

# --- Utilidades tempranas ---------------------------------------------------

# `true` si algo escucha en el puerto configurado en loopback.
port_in_use() {
  (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null
}

# Comprueba dependencias del entorno antes de instalar. Las obligatorias
# abortan la instalación con un mensaje claro; iptables es necesario para el
# NAT del uplink/router y se avisa si falta.
check_dependencies() {
  local missing=() cmd
  for cmd in ip unshare nsenter qemu-system-x86_64 qemu-img; do
    command -v "$cmd" >/dev/null 2>&1 || missing+=("$cmd")
  done
  if (( ${#missing[@]} > 0 )); then
    echo "Faltan dependencias obligatorias: ${missing[*]}" >&2
    echo "Instálalas (iproute2, util-linux, qemu) y vuelve a ejecutar el instalador." >&2
    exit 1
  fi
  if ! command -v iptables >/dev/null 2>&1; then
    echo "Aviso: no se encontró iptables; el NAT del uplink y de los routers netns no funcionará." >&2
  fi
  if ! command -v modprobe >/dev/null 2>&1; then
    echo "Aviso: no se encontró modprobe; asegúrate de tener cargados bridge, tun, veth y 8021q." >&2
  fi
}

# Desinstalación: elimina todos los artefactos de ambos modos y conserva los
# datos de los laboratorios.
if [[ "${1:-}" == "--uninstall" ]]; then
  systemctl disable --now "$SERVICE.service" 2>/dev/null || true
  rm -f "/etc/systemd/system/$SERVICE.service"
  rm -f "/etc/modules-load.d/$SERVICE.conf"
  rm -f "$SUDOERS_FILE"
  rm -f "$POLKIT_RULE"
  rm -f "$LAUNCHER_DST"
  rm -f "$DESKTOP_FILE"
  rm -f "$ICON_DST"
  rm -rf /usr/local/share/netlab-workstation
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  fi
  systemctl daemon-reload
  rm -f "$BIN_DST"
  if id "$USER_NAME" >/dev/null 2>&1; then
    if [[ -d "$STATE_DIR" ]]; then
      echo "Conservando $STATE_DIR (borra manualmente si quieres eliminar los laboratorios)."
    fi
    userdel "$USER_NAME" 2>/dev/null || true
  fi
  echo "NetLab Workstation desinstalado."
  exit 0
fi

if [[ ! -x "$BIN_SRC" ]]; then
  echo "No encuentro el binario: $BIN_SRC" >&2
  echo "Compila primero con: cargo build --release" >&2
  exit 1
fi

check_dependencies

# --- Elección del modo de instalación --------------------------------------

INSTALL_MODE="${INSTALL_MODE:-}"
SERVICE_START="${SERVICE_START:-}"

choose_install_mode() {
  local opt
  while true; do
    echo
    echo "¿Qué quieres instalar?"
    echo "  1) Solo el binario (sin servicio; se ejecuta al abrir el acceso del menú)"
    echo "  2) Servicio del sistema (recomendado; usuario netlab + systemd + uplink)"
    read -r -p "Opción [2]: " opt
    opt="${opt:-2}"
    case "$opt" in
      1|binario|binary) INSTALL_MODE=binario; return 0 ;;
      2|servicio|service) INSTALL_MODE=servicio; return 0 ;;
      *) echo "Opción no válida: $opt" >&2 ;;
    esac
  done
}

choose_service_start() {
  local opt
  while true; do
    echo
    echo "¿Cuándo debe iniciarse el servicio?"
    echo "  1) Al arrancar el sistema (se habilita systemd)"
    echo "  2) Al hacer clic en la aplicación del menú (sin habilitar al arranque)"
    read -r -p "Opción [1]: " opt
    opt="${opt:-1}"
    case "$opt" in
      1|arranque|boot) SERVICE_START=arranque; return 0 ;;
      2|menu|click) SERVICE_START=menu; return 0 ;;
      *) echo "Opción no válida: $opt" >&2 ;;
    esac
  done
}

case "$INSTALL_MODE" in
  ""|binario|binary|servicio|service) ;;
  *) echo "INSTALL_MODE inválido: $INSTALL_MODE (usa binario o servicio)" >&2; exit 1 ;;
esac
case "$SERVICE_START" in
  ""|arranque|boot|menu|click) ;;
  *) echo "SERVICE_START inválido: $SERVICE_START (usa arranque o menu)" >&2; exit 1 ;;
esac
[[ "$INSTALL_MODE" == binary ]] && INSTALL_MODE=binario
[[ "$INSTALL_MODE" == service ]] && INSTALL_MODE=servicio
[[ "$SERVICE_START" == boot ]] && SERVICE_START=arranque
[[ "$SERVICE_START" == click ]] && SERVICE_START=menu

if [[ -t 0 ]]; then
  [[ -n "$INSTALL_MODE" ]] || choose_install_mode
  if [[ "$INSTALL_MODE" == servicio && -z "$SERVICE_START" ]]; then
    choose_service_start
  fi
else
  if [[ -z "$INSTALL_MODE" ]]; then
    INSTALL_MODE=servicio
    echo "Sin terminal interactiva: se instala el servicio del sistema."
  fi
  if [[ "$INSTALL_MODE" == servicio && -z "$SERVICE_START" ]]; then
    SERVICE_START=arranque
  fi
fi
if [[ "$INSTALL_MODE" == binario && -z "$SERVICE_START" ]]; then
  SERVICE_START=arranque
fi

echo
echo "Modo de instalación: $INSTALL_MODE"
if [[ "$INSTALL_MODE" == servicio ]]; then
  echo "Inicio del servicio: $SERVICE_START"
  # Si el puerto está ocupado por otro proceso (p. ej. un backend de
  # desarrollo), el servicio entraría en bucle de reinicios. Si lo ocupa el
  # propio servicio activo, el restart posterior lo liberará.
  if port_in_use && ! systemctl is-active --quiet "$SERVICE.service"; then
    echo "El puerto $PORT ya está en uso por otro proceso." >&2
    echo "Detenlo antes de instalar o usa otro puerto: sudo PORT=8790 ./install.sh" >&2
    exit 1
  fi
fi

# --- Utilidades ------------------------------------------------------------

# Permisos de dumpcap: en paquetes Linux suele ser root:wireshark 0754 y
# Wireshark lo necesita incluso para leer una captura por stdin. Si existe el
# grupo wireshark añadimos al usuario del servicio y al que invocó sudo; el
# plugin además crea su propia copia sin privilegios cuando hace falta.
add_dumpcap_group() {
  local acct="$1"
  [[ -n "$acct" && "$acct" != "root" ]] || return 0
  id "$acct" >/dev/null 2>&1 || return 0
  getent group wireshark >/dev/null 2>&1 || return 0
  if ! id -nG "$acct" | tr ' ' '\n' | grep -qx wireshark; then
    usermod -aG wireshark "$acct"
    echo "Usuario $acct añadido al grupo wireshark (permisos de dumpcap)."
  fi
}

# Módulos necesarios para L2 dentro de namespaces sin privilegios.
install_network_modules() {
  cat >"/etc/modules-load.d/$SERVICE.conf" <<'EOF'
bridge
tun
veth
8021q
EOF
  for mod in bridge tun veth 8021q nf_nat iptable_nat; do
    modprobe "$mod" 2>/dev/null || true
  done
}

# Plugins de integración incluidos en el repositorio (p. ej. Wireshark):
# se copian para que la aplicación los descubra sin depender del directorio de
# trabajo. Solo root instala plugins; el binario no los descarga de la red.
# Uso: copy_plugins <dir_destino> <owner>
copy_plugins() {
  local dest="$1" owner="$2" pdir pname
  local src="$(cd "$(dirname "$0")" && pwd)/plugins"
  [[ -d "$src" ]] || return 0
  install -d -o "$owner" -g "$owner" -m 0755 "$dest"
  for pdir in "$src"/*/; do
    [[ -f "$pdir/plugin.json" ]] || continue
    pname="$(basename "$pdir")"
    rm -rf "${dest:?}/$pname"
    cp -R "$pdir" "$dest/$pname"
    chown -R "$owner:$owner" "$dest/$pname"
    chmod 0755 "$dest/$pname"
    [[ -f "$dest/$pname/plugin.json" ]] && chmod 0644 "$dest/$pname/plugin.json"
    [[ -f "$dest/$pname/run" ]] && chmod 0755 "$dest/$pname/run"
  done
}

install_icon_and_menu() {
  if [[ -f "$ICON_SRC" ]]; then
    install -Dm644 "$ICON_SRC" "$ICON_DST"
  else
    echo "Aviso: no encuentro el icono $ICON_SRC; el acceso directo usará el icono genérico." >&2
  fi
  install -d -m 0755 /usr/share/applications
  cat >"$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=NetLab Workstation
Comment=Laboratorios de red aislados con VMs y topología en vivo
Comment[es]=Laboratorios de red aislados con VMs y topología en vivo
Exec=$1
Icon=netlab-workstation
Terminal=false
Categories=Development;Network;
Keywords=netlab;network;lab;qemu;kvm;virtualization;red;laboratorio;
StartupNotify=true
EOF
  chmod 0644 "$DESKTOP_FILE"
  if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$DESKTOP_FILE" >/dev/null || echo "Aviso: desktop-file-validate reportó avisos en $DESKTOP_FILE" >&2
  fi
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  fi
}

# --- Instalación común -----------------------------------------------------

install -Dm755 "$BIN_SRC" "$BIN_DST"
install_network_modules
add_dumpcap_group "${SUDO_USER:-}"

# --- Modo 1: solo binario --------------------------------------------------

if [[ "$INSTALL_MODE" == binario ]]; then
  # Si había un servicio instalado de antes, lo retiramos para no dejar dos
  # servidores compitiendo por el puerto.
  if [[ -f "/etc/systemd/system/$SERVICE.service" ]]; then
    systemctl disable --now "$SERVICE.service" 2>/dev/null || true
    rm -f "/etc/systemd/system/$SERVICE.service" "$SUDOERS_FILE" "$POLKIT_RULE"
    systemctl daemon-reload
    echo "Servicio previo retirado; ahora se instala solo el binario."
  fi
  copy_plugins "$PLUGINS_SYSTEM_DIR" root

  # Lanzador de sesión: si ya hay algo en el puerto abre el navegador; si no,
  # arranca la app en primer plano con los plugins del sistema y del usuario.
  cat >"$LAUNCHER_DST" <<EOF
#!/usr/bin/env bash
set -euo pipefail
PORT=$PORT
if (exec 3<>/dev/tcp/127.0.0.1/\$PORT) 2>/dev/null; then
  exec xdg-open "http://127.0.0.1:\$PORT/"
fi
export NETLAB_PLUGINS_DIR="$PLUGINS_SYSTEM_DIR:\${HOME}/.netlab-workstation/plugins"
exec "$BIN_DST" serve --port "\$PORT"
EOF
  chmod 0755 "$LAUNCHER_DST"
  install_icon_and_menu "$LAUNCHER_DST"

  echo
  echo "NetLab Workstation instalado (solo binario)."
  echo "  Binario:  $BIN_DST"
  echo "  Menú:     NetLab Workstation (Desarrollo e Internet)"
  echo "  Estado:   ~/.netlab-workstation"
  echo "  Plugins:  $PLUGINS_SYSTEM_DIR"
  echo "  Nota:     sin servicio del sistema ni helper de uplink autorizado;"
  echo "            el uplink L2/L3 requiere instalar en modo servicio."
  echo
  echo "Desinstalar: sudo ./install.sh --uninstall"
  exit 0
fi

# --- Modo 2: servicio del sistema ------------------------------------------

if ! id "$USER_NAME" >/dev/null 2>&1; then
  useradd --system --create-home --home-dir "$HOME_DIR" --shell /usr/sbin/nologin "$USER_NAME"
  echo "Usuario de sistema $USER_NAME creado."
fi
add_dumpcap_group "$USER_NAME"

install -d -o "$USER_NAME" -g "$USER_NAME" -m 0750 "$STATE_DIR"
install -d -o "$USER_NAME" -g "$USER_NAME" -m 0750 "$STATE_DIR/labs"
# Directorio por defecto para ISOs del laboratorio. La app lo usa
# automáticamente si no hay settings.json (ver src/settings.rs).
install -d -o "$USER_NAME" -g "$USER_NAME" -m 0750 "$STATE_DIR/isos"
if [[ -n "$ISO_SRC" ]]; then
  if [[ -d "$ISO_SRC" ]]; then
    iso_files=()
    for f in "$ISO_SRC"/*; do
      [[ -f "$f" && "${f,,}" == *.iso ]] && iso_files+=("$f")
    done
  elif [[ -f "$ISO_SRC" ]]; then
    iso_files=("$ISO_SRC")
  else
    echo "ISO_SRC no existe: $ISO_SRC" >&2
    exit 1
  fi
  if (( ${#iso_files[@]} == 0 )); then
    echo "Aviso: no se encontraron archivos *.iso en $ISO_SRC" >&2
  fi
  for f in "${iso_files[@]}"; do
    install -o "$USER_NAME" -g "$USER_NAME" -m 0644 "$f" "$STATE_DIR/isos/"
  done
fi
copy_plugins "$STATE_DIR/plugins" "$USER_NAME"

# Uplink autorizado: el usuario netlab solo puede ejecutar el subcomando oculto
# `uplink-helper` como root y sin contraseña. El helper valida el PID (debe ser
# el supervisor de ese laboratorio), el id del lab y el nombre de la interfaz,
# y se niega a ejecutarse sin root.
cat >"$SUDOERS_FILE" <<EOF
# NetLab Workstation: helper de uplink (veth host<->lab y NAT opcional).
netlab ALL=(root) NOPASSWD: $BIN_DST uplink-helper *
EOF
chmod 0440 "$SUDOERS_FILE"
if command -v visudo >/dev/null 2>&1; then
  visudo -cf "$SUDOERS_FILE" >/dev/null || { echo "Regla sudoers inválida" >&2; rm -f "$SUDOERS_FILE"; exit 1; }
fi

# Nota: NoNewPrivileges se deja desactivado a propósito porque el helper de
# uplink se invoca con `sudo -n` (setuid root); el resto de la operación sigue
# sin privilegios. ProtectSystem=strict y el usuario netlab limitan el daño.
# Escribimos la unidad en un temporal y la instalamos solo si el heredoc se
# expande sin errores: si algo falla nunca se trunca la unidad existente.
UNIT_TMP="$(mktemp)"
cat >"$UNIT_TMP" <<EOF
[Unit]
Description=NetLab Workstation (laboratorios de red aislados)
After=network.target

[Service]
Type=simple
User=$USER_NAME
Group=$USER_NAME
WorkingDirectory=$HOME_DIR
Environment=NETLAB_HOME=$STATE_DIR
ExecStart=$BIN_DST serve --port $PORT --no-open
Restart=on-failure
RestartSec=2
NoNewPrivileges=no
ProtectSystem=strict
ProtectHome=read-only
ReadWritePaths=$STATE_DIR
RuntimeDirectory=netlab-uplink
RuntimeDirectoryMode=0755
PrivateTmp=yes
PrivateDevices=no
RestrictSUIDSGID=yes
LockPersonality=yes
RestrictRealtime=yes
# ProtectKernelTunables debe quedar en no: el helper de uplink (y el router
# netns del laboratorio) escriben net.ipv4.ip_forward en /proc/sys; con yes
# esa escritura falla con Read-only file system incluso como root.
ProtectKernelTunables=no
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
# Sin tilde: es una lista de permitidos (con ~ sería de denegados). Los
# laboratorios solo necesitan crear namespaces user, net y mnt.
RestrictNamespaces=user net mnt
SystemCallArchitectures=native
UMask=0077

[Install]
WantedBy=multi-user.target
EOF
install -m 0644 "$UNIT_TMP" "/etc/systemd/system/$SERVICE.service"
rm -f "$UNIT_TMP"

if [[ "$SERVICE_START" == menu ]]; then
  # Sin habilitar al arranque: el lanzador del menú arranca el servicio a
  # petición. La regla polkit permite a sesiones locales activas iniciarlo y
  # detenerlo sin contraseña (solo para esta unidad).
  install -d -m 0755 /etc/polkit-1/rules.d
  cat >"$POLKIT_RULE" <<EOF
// NetLab Workstation: permite a usuarios locales activos gestionar solo
// $SERVICE.service desde el lanzador del menú.
polkit.addRule(function(action, subject) {
  if (action.id == "org.freedesktop.systemd1.manage-units" &&
      action.lookup("unit") == "$SERVICE.service" &&
      subject.local && subject.active &&
      (action.lookup("verb") == "start" || action.lookup("verb") == "stop")) {
    return polkit.Result.YES;
  }
});
EOF
  chmod 0644 "$POLKIT_RULE"

  cat >"$LAUNCHER_DST" <<EOF
#!/usr/bin/env bash
set -euo pipefail
PORT=$PORT
SERVICE=$SERVICE
if command -v systemctl >/dev/null 2>&1 && ! systemctl is-active --quiet "\$SERVICE.service"; then
  systemctl start "\$SERVICE.service" || true
fi
for _ in \$(seq 1 50); do
  if (exec 3<>/dev/tcp/127.0.0.1/\$PORT) 2>/dev/null; then
    break
  fi
  sleep 0.2
done
exec xdg-open "http://127.0.0.1:\$PORT/"
EOF
  chmod 0755 "$LAUNCHER_DST"
  install_icon_and_menu "$LAUNCHER_DST"
else
  rm -f "$POLKIT_RULE"
  install_icon_and_menu "xdg-open http://127.0.0.1:$PORT/"
fi

if command -v systemd-analyze >/dev/null 2>&1; then
  analyze_out="$(systemd-analyze verify "/etc/systemd/system/$SERVICE.service" 2>&1 || true)"
  if [[ -n "$analyze_out" ]]; then
    echo "$analyze_out" >&2
  fi
  if [[ "$analyze_out" == *"Failed to parse"* ]]; then
    echo "La unidad systemd generada contiene opciones inválidas." >&2
    exit 1
  fi
fi

systemctl daemon-reload
if [[ "$SERVICE_START" == menu ]]; then
  systemctl disable "$SERVICE.service" 2>/dev/null || true
else
  systemctl enable "$SERVICE.service" >/dev/null
fi
# `restart` aplica también los cambios cuando se reinstala sobre un servicio
# ya activo (no basta con `enable --now`).
systemctl restart "$SERVICE.service"
for _ in $(seq 1 50); do
  if port_in_use; then
    break
  fi
  sleep 0.2
done
if ! systemctl is-active --quiet "$SERVICE.service" || ! port_in_use; then
  echo "El servicio no quedó activo en el puerto $PORT." >&2
  systemctl status "$SERVICE.service" --no-pager >&2 || true
  exit 1
fi

echo
if [[ "$SERVICE_START" == menu ]]; then
  echo "NetLab Workstation instalado (servicio, inicio al hacer clic en el menú)."
else
  echo "NetLab Workstation instalado y habilitado al arranque."
fi
echo "  UI:       http://127.0.0.1:$PORT"
echo "  Menú:     NetLab Workstation (Desarrollo e Internet)"
echo "  Estado:   $STATE_DIR"
echo "  ISOs:     $STATE_DIR/isos (copia aquí tus *.iso)"
echo "  Servicio: systemctl status $SERVICE"
echo "  Logs:     journalctl -u $SERVICE -f"
echo
echo "Desinstalar: sudo ./install.sh --uninstall"

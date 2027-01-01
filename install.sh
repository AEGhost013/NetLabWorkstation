#!/usr/bin/env bash
# Instalador interactivo de NetLab Workstation (una sola ejecución como root).
#
#   cargo build --release
#   sudo ./install.sh
#
# Pregunta qué instalar:
#   1. Solo el binario: copia el ejecutable, los plugins, un lanzador en el
#      menú y una regla sudoers acotada al usuario que invocó sudo para uplink.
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
BIN_SRC="${BIN_SRC:-$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/target/release/netlab-workstation}"
ISO_SRC="${ISO_SRC:-}"
BIN_DST=/usr/local/bin/netlab-workstation
LAUNCHER_DST=/usr/local/bin/netlab-workstation-launch
PLUGINS_SYSTEM_DIR=/usr/local/share/netlab-workstation/plugins
PORT="${PORT:-8787}"
DESKTOP_FILE=/usr/share/applications/netlab-workstation.desktop
ICON_DST=/usr/share/icons/hicolor/scalable/apps/netlab-workstation.svg
ICON_SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/assets/netlab-workstation.svg"
POLKIT_RULE=/etc/polkit-1/rules.d/50-netlab-workstation.rules
SUDOERS_FILE=/etc/sudoers.d/$SERVICE
# Marca de que el usuario del sistema lo creó este instalador (para no borrar
# un usuario `netlab` que ya existiera antes).
MARKER_DIR=/var/lib/netlab-workstation
USER_MARKER="$MARKER_DIR/created-user"

usage() {
  cat <<EOF
Instalador de NetLab Workstation.

Uso:
  sudo ./install.sh              Instala (interactivo si hay terminal)
  sudo ./install.sh --uninstall  Desinstala y conserva los datos de laboratorios
  ./install.sh --help            Muestra esta ayuda

Variables:
  INSTALL_MODE=binario|servicio  Modo de instalación (sin TTY: servicio)
  SERVICE_START=arranque|menu    Inicio del servicio (sin TTY: arranque)
  PORT=8787                      Puerto local del backend
  BIN_SRC=ruta                   Binario a instalar (target/release/... por defecto)
  ISO_SRC=ruta                   Copia *.iso a <estado>/isos (solo modo servicio)

Opciones:
  -h, --help                     Muestra esta ayuda
  --uninstall                    Elimina binario, servicio y lanzadores;
                                 conserva <home>/.netlab-workstation
EOF
}

ACTION=instalar
case "${1:-}" in
  -h|--help) usage; exit 0 ;;
  --uninstall) ACTION=desinstalar ;;
  "") ;;
  *) echo "Opción desconocida: $1 (usa --help)" >&2; exit 2 ;;
esac
if (( $# > 1 )); then
  echo "Demasiados argumentos (usa --help)" >&2
  exit 2
fi

if ! [[ "$PORT" =~ ^[0-9]+$ ]] || ((PORT < 1 || PORT > 65535)); then
  echo "PORT inválido: $PORT" >&2
  exit 1
fi

if [[ ${EUID} -ne 0 ]]; then
  echo "Ejecuta este instalador con sudo." >&2
  exit 1
fi

# Directorio de estado del usuario del servicio; si el usuario ya existe con
# otro home se respeta el suyo en lugar de asumir /home/netlab.
STATE_DIR="$HOME_DIR/.netlab-workstation"
resolve_service_user() {
  local passwd_home
  if id "$USER_NAME" >/dev/null 2>&1; then
    passwd_home="$(getent passwd "$USER_NAME" | cut -d: -f6)"
    [[ -n "$passwd_home" ]] && HOME_DIR="$passwd_home"
    STATE_DIR="$HOME_DIR/.netlab-workstation"
  fi
}

TMP_FILES=()
cleanup_tmp() {
  local f
  for f in "${TMP_FILES[@]:-}"; do
    if [[ -n "$f" ]]; then
      rm -f -- "$f" 2>/dev/null || true
    fi
  done
}
trap cleanup_tmp EXIT

# --- Utilidades tempranas ---------------------------------------------------

# `true` si algo escucha en el puerto configurado en loopback.
port_in_use() {
  (exec 3<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null
}

# Comprueba dependencias del entorno antes de instalar. Las obligatorias
# abortan la instalación con un mensaje claro; el resto solo avisa.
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
  if ! unshare -Ur true 2>/dev/null; then
    echo "Aviso: 'unshare -Ur true' falló; los laboratorios necesitan user namespaces habilitados." >&2
  fi
  if [[ ! -e /dev/net/tun ]]; then
    echo "Aviso: no existe /dev/net/tun; las VMs y bridges del laboratorio no podrán usar taps." >&2
  fi
  if [[ ! -e /dev/kvm ]]; then
    echo "Aviso: no existe /dev/kvm; las VMs usarán emulación TCG (mucho más lenta)." >&2
  fi
  if ! command -v iptables >/dev/null 2>&1; then
    echo "Aviso: no se encontró iptables; el NAT del uplink y de los routers netns no funcionará." >&2
  fi
  if ! command -v dnsmasq >/dev/null 2>&1; then
    echo "Aviso: no se encontró dnsmasq; el servidor DHCP del uplink en modo NAT no estará disponible." >&2
  fi
  if ! command -v modprobe >/dev/null 2>&1; then
    echo "Aviso: no se encontró modprobe; asegúrate de tener cargados bridge, tun, veth y 8021q." >&2
  fi
  if ! command -v xorriso >/dev/null 2>&1; then
    echo "Aviso: no se encontró xorriso; cloud-init no podrá generar su seed ISO." >&2
  fi
}

# Algunos usuarios tienen una copia antigua en ~/.local/bin o ~/bin, que suele
# ir antes que /usr/local/bin en PATH y tapa la versión instalada. Si es un
# binario de NetLab Workstation, se sustituye por un enlace a la instalada para
# que futuras actualizaciones se reflejen solas; si es otro archivo, se avisa.
refresh_user_command_copies() {
  local user="${SUDO_USER:-}" passwd_home group cand tmp target
  [[ -n "$user" && "$user" != "root" ]] || return 0
  id "$user" >/dev/null 2>&1 || return 0
  passwd_home="$(getent passwd "$user" | cut -d: -f6)"
  group="$(id -gn "$user")"
  [[ -n "$passwd_home" && "$passwd_home" != "/" ]] || return 0
  for cand in "$passwd_home/.local/bin/netlab-workstation" "$passwd_home/bin/netlab-workstation"; do
    [[ -e "$cand" || -L "$cand" ]] || continue
    if [[ "$cand" -ef "$BIN_DST" ]]; then
      continue
    fi
    if [[ -L "$cand" ]]; then
      target="$(readlink -f "$cand" 2>/dev/null || true)"
      if [[ "$target" != "$BIN_DST" ]]; then
        echo "Aviso: $cand es un enlace a ${target:-otro destino} y puede tapar $BIN_DST." >&2
      fi
      continue
    fi
    if [[ -f "$cand" && -x "$cand" ]] && grep -aqm1 "NetLab Workstation" "$cand" 2>/dev/null; then
      tmp="${cand}.new.$$"
      TMP_FILES+=("$tmp")
      rm -f -- "$tmp"
      ln -s "$BIN_DST" "$tmp"
      chown -h "$user:$group" "$tmp"
      mv -T -f -- "$tmp" "$cand"
      echo "Copia local $cand actualizada como enlace a $BIN_DST."
    else
      echo "Aviso: existe $cand y puede tapar la versión instalada en $BIN_DST; actualízala o elimínala." >&2
    fi
  done
}

# Elimina solo los enlaces creados por refresh_user_command_copies; nunca borra
# copias o scripts propios del usuario que no apunten a BIN_DST.
remove_user_command_copies() {
  local user="${SUDO_USER:-}" passwd_home cand target bin_real
  [[ -n "$user" && "$user" != "root" ]] || return 0
  id "$user" >/dev/null 2>&1 || return 0
  passwd_home="$(getent passwd "$user" | cut -d: -f6)"
  [[ -n "$passwd_home" && "$passwd_home" != "/" ]] || return 0
  bin_real="$(readlink -f "$BIN_DST" 2>/dev/null || printf '%s' "$BIN_DST")"
  for cand in "$passwd_home/.local/bin/netlab-workstation" "$passwd_home/bin/netlab-workstation"; do
    [[ -L "$cand" ]] || continue
    target="$(readlink -f "$cand" 2>/dev/null || true)"
    if [[ "$target" == "$bin_real" || "$target" == "$BIN_DST" ]]; then
      rm -f -- "$cand"
    fi
  done
}

install_uplink_sudoers() {
  local run_as_user="$1" passwd_user
  if ! id "$run_as_user" >/dev/null 2>&1; then
    echo "No existe el usuario '$run_as_user'; no se puede instalar la regla sudoers de uplink." >&2
    return 1
  fi
  passwd_user="$(getent passwd "$run_as_user" | cut -d: -f1)"
  if [[ -z "$passwd_user" || ! "$passwd_user" =~ ^[a-zA-Z_][a-zA-Z0-9_-]*\$?$ ]]; then
    echo "Nombre de usuario no válido para la regla sudoers de uplink." >&2
    return 1
  fi

  install -d -m 0750 /etc/sudoers.d
  local sudoers_tmp
  sudoers_tmp="$(mktemp "/etc/sudoers.d/.$SERVICE.XXXXXX")"
  TMP_FILES+=("$sudoers_tmp")
  cat >"$sudoers_tmp" <<EOF
# NetLab Workstation: helper de uplink (veth host<->lab y NAT opcional).
$passwd_user ALL=(root) NOPASSWD: $BIN_DST uplink-helper *
EOF
  chmod 0440 "$sudoers_tmp"
  if command -v visudo >/dev/null 2>&1; then
    if ! visudo -cf "$sudoers_tmp" >/dev/null; then
      echo "Regla sudoers inválida" >&2
      return 1
    fi
  fi
  mv -f -- "$sudoers_tmp" "$SUDOERS_FILE"
}

# Desinstalación: elimina todos los artefactos de ambos modos y conserva los
# datos de los laboratorios.
if [[ "$ACTION" == desinstalar ]]; then
  if command -v systemctl >/dev/null 2>&1; then
    systemctl disable --now "$SERVICE.service" 2>/dev/null || true
  fi
  rm -f "/etc/systemd/system/$SERVICE.service"
  rm -f "/etc/modules-load.d/$SERVICE.conf"
  rm -f "$SUDOERS_FILE"
  rm -f "$POLKIT_RULE"
  rm -f "$LAUNCHER_DST"
  rm -f "$DESKTOP_FILE"
  rm -f "$ICON_DST"
  rm -rf /usr/local/share/netlab-workstation
  rm -rf /run/netlab-uplink
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  fi
  if command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload || true
  fi
  remove_user_command_copies
  rm -f "$BIN_DST"
  resolve_service_user
  if id "$USER_NAME" >/dev/null 2>&1; then
    if [[ -d "$STATE_DIR" ]]; then
      echo "Conservando $STATE_DIR (borra manualmente si quieres eliminar los laboratorios)."
    fi
    if [[ -f "$USER_MARKER" ]]; then
      userdel "$USER_NAME" 2>/dev/null || true
    else
      echo "Se conserva el usuario $USER_NAME porque no lo creó este instalador."
    fi
  fi
  rm -rf "$MARKER_DIR"
  echo "NetLab Workstation desinstalado."
  exit 0
fi

if [[ ! -f "$BIN_SRC" || ! -x "$BIN_SRC" ]]; then
  echo "No encuentro un binario ejecutable en: $BIN_SRC" >&2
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
    read -r -p "Opción [2]: " opt || { echo; echo "Entrada cancelada." >&2; exit 1; }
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
    read -r -p "Opción [1]: " opt || { echo; echo "Entrada cancelada." >&2; exit 1; }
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
if [[ "$INSTALL_MODE" == binario ]]; then
  if [[ -n "$SERVICE_START" && "$SERVICE_START" != arranque ]]; then
    echo "Aviso: SERVICE_START no se aplica en modo binario; se ignora." >&2
  fi
  SERVICE_START=arranque
fi

echo
echo "Modo de instalación: $INSTALL_MODE"
if [[ "$INSTALL_MODE" == servicio ]]; then
  if ! command -v systemctl >/dev/null 2>&1 || [[ ! -d /run/systemd/system ]]; then
    echo "El modo servicio necesita systemd en ejecución (systemctl no disponible)." >&2
    echo "Usa INSTALL_MODE=binario para instalar solo el binario." >&2
    exit 1
  fi
  if ! command -v useradd >/dev/null 2>&1 || ! command -v getent >/dev/null 2>&1; then
    echo "Faltan utilidades del sistema (useradd/getent) para crear el usuario $USER_NAME." >&2
    exit 1
  fi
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
    if usermod -aG wireshark "$acct"; then
      echo "Usuario $acct añadido al grupo wireshark (permisos de dumpcap; requiere nuevo inicio de sesión)."
    else
      echo "Aviso: no se pudo añadir $acct al grupo wireshark." >&2
    fi
  fi
}

# Copia el binario de forma atómica (temp + rename) para poder reinstalar
# aunque el servicio o el lanzador estén ejecutando la versión anterior; copiar
# directamente sobre el destino puede fallar con «Text file busy».
install_binary() {
  local tmp
  install -d -m 0755 "$(dirname "$BIN_DST")"
  tmp="$(mktemp "${BIN_DST}.XXXXXX")"
  TMP_FILES+=("$tmp")
  install -m 0755 "$BIN_SRC" "$tmp"
  mv -f -- "$tmp" "$BIN_DST"
}

# Módulos necesarios para L2 dentro de namespaces sin privilegios.
install_network_modules() {
  install -d -m 0755 /etc/modules-load.d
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
  local dest="$1" owner="$2" group pdir pname tmp
  local src="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/plugins"
  [[ -d "$src" ]] || return 0
  group="$(id -gn "$owner")"
  install -d -o "$owner" -g "$group" -m 0755 "$dest"
  for pdir in "$src"/*/; do
    [[ -f "$pdir/plugin.json" ]] || continue
    pname="$(basename "$pdir")"
    tmp="$dest/.$pname.tmp.$$"
    rm -rf "$tmp"
    cp -a "$pdir" "$tmp"
    chown -R "$owner:$group" "$tmp"
    chmod 0755 "$tmp"
    [[ -f "$tmp/plugin.json" ]] && chmod 0644 "$tmp/plugin.json"
    [[ -f "$tmp/run" ]] && chmod 0755 "$tmp/run"
    rm -rf "${dest:?}/$pname"
    mv -T "$tmp" "$dest/$pname"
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

install_binary
refresh_user_command_copies
install_network_modules
add_dumpcap_group "${SUDO_USER:-}"

# --- Modo 1: solo binario --------------------------------------------------

if [[ "$INSTALL_MODE" == binario ]]; then
  # Si había un servicio instalado de antes, lo retiramos para no dejar dos
  # servidores compitiendo por el puerto.
  if [[ -f "/etc/systemd/system/$SERVICE.service" ]]; then
    if command -v systemctl >/dev/null 2>&1; then
      systemctl disable --now "$SERVICE.service" 2>/dev/null || true
    fi
    rm -f "/etc/systemd/system/$SERVICE.service" "$SUDOERS_FILE" "$POLKIT_RULE"
    if command -v systemctl >/dev/null 2>&1; then
      systemctl daemon-reload || true
    fi
    echo "Servicio previo retirado; ahora se instala solo el binario."
  fi
  copy_plugins "$PLUGINS_SYSTEM_DIR" root
  if [[ -n "$ISO_SRC" ]]; then
    echo "Aviso: ISO_SRC solo se aplica en modo servicio; no se copió ninguna ISO." >&2
  fi

  # Lanzador de sesión: abre el frontend nativo (egui) con backend embebido y
  # los plugins del sistema y del usuario. Si ya hay un backend sano de este
  # mismo home en el puerto, `gui` se conecta a él.
  cat >"$LAUNCHER_DST" <<EOF
#!/usr/bin/env bash
set -euo pipefail
export NETLAB_PLUGINS_DIR="$PLUGINS_SYSTEM_DIR:\${HOME}/.netlab-workstation/plugins"
exec "$BIN_DST" gui --port "$PORT"
EOF
  chmod 0755 "$LAUNCHER_DST"
  install_icon_and_menu "$LAUNCHER_DST"

  if [[ -n "${SUDO_USER:-}" && "$SUDO_USER" != root ]] && id "$SUDO_USER" >/dev/null 2>&1; then
    install_uplink_sudoers "$SUDO_USER"
  fi

  echo
  echo "NetLab Workstation instalado (solo binario)."
  echo "  Binario:  $BIN_DST"
  echo "  Menú:     NetLab Workstation (Desarrollo e Internet)"
  echo "  Estado:   ~/.netlab-workstation"
  echo "  Plugins:  $PLUGINS_SYSTEM_DIR"
  if [[ -n "${SUDO_USER:-}" && "$SUDO_USER" != root ]] && id "$SUDO_USER" >/dev/null 2>&1; then
    echo "  Uplink:   helper autorizado para el usuario $SUDO_USER."
  else
    echo "  Aviso:    no se identificó un usuario normal que invocara sudo."
    echo "            el uplink requiere reinstalar con: sudo ./install.sh"
  fi
  echo
  echo "Desinstalar: sudo ./install.sh --uninstall"
  exit 0
fi

# --- Modo 2: servicio del sistema ------------------------------------------

if ! id "$USER_NAME" >/dev/null 2>&1; then
  useradd --system --user-group --no-create-home --home-dir "$HOME_DIR" --shell /usr/sbin/nologin "$USER_NAME"
  install -d -m 0755 "$MARKER_DIR"
  : >"$USER_MARKER"
  echo "Usuario de sistema $USER_NAME creado."
fi
resolve_service_user
USER_GROUP="$(id -gn "$USER_NAME")"
add_dumpcap_group "$USER_NAME"

install -d -o "$USER_NAME" -g "$USER_GROUP" -m 0750 "$HOME_DIR"
install -d -o "$USER_NAME" -g "$USER_GROUP" -m 0750 "$STATE_DIR"
install -d -o "$USER_NAME" -g "$USER_GROUP" -m 0750 "$STATE_DIR/labs"
# Directorio por defecto para ISOs del laboratorio. La app lo usa
# automáticamente si no hay settings.json (ver src/settings.rs).
install -d -o "$USER_NAME" -g "$USER_GROUP" -m 0750 "$STATE_DIR/isos"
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
    install -o "$USER_NAME" -g "$USER_GROUP" -m 0644 "$f" "$STATE_DIR/isos/"
  done
fi
copy_plugins "$STATE_DIR/plugins" "$USER_NAME"

# El helper solo está permitido para el usuario del servicio; valida que el
# PID, el laboratorio y la interfaz correspondan a una petición válida.
install_uplink_sudoers "$USER_NAME"

# Nota: NoNewPrivileges se deja desactivado a propósito porque el helper de
# uplink se invoca con `sudo -n` (setuid root); el resto de la operación sigue
# sin privilegios. ProtectSystem=strict y el usuario netlab limitan el daño.
# Escribimos la unidad en un temporal y la instalamos solo si el heredoc se
# expande sin errores: si algo falla nunca se trunca la unidad existente.
install -d -m 0755 /etc/systemd/system
UNIT_TMP="$(mktemp "/etc/systemd/system/.$SERVICE.service.XXXXXX")"
TMP_FILES+=("$UNIT_TMP")
cat >"$UNIT_TMP" <<EOF
[Unit]
Description=NetLab Workstation (laboratorios de red aislados)
After=network.target

[Service]
Type=simple
User=$USER_NAME
Group=$USER_GROUP
WorkingDirectory=$HOME_DIR
Environment=HOME=$HOME_DIR
Environment=NETLAB_HOME=$STATE_DIR
ExecStart=$BIN_DST serve --port $PORT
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
# AF_PACKET es necesario para tcpdump dentro del netns (plugin Wireshark) y
# para algunas operaciones de QEMU sobre taps; el resto de familias no.
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK AF_PACKET
# Sin tilde: es una lista de permitidos (con ~ sería de denegados). Los
# laboratorios solo necesitan crear namespaces user, net y mnt.
RestrictNamespaces=user net mnt
SystemCallArchitectures=native
UMask=0077

[Install]
WantedBy=multi-user.target
EOF
chmod 0644 "$UNIT_TMP"
mv -f -- "$UNIT_TMP" "/etc/systemd/system/$SERVICE.service"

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
show_error() {
  echo "NetLab Workstation: \$1" >&2
  if [[ -n "\${DISPLAY:-}\${WAYLAND_DISPLAY:-}" ]] && command -v zenity >/dev/null 2>&1; then
    zenity --error --title="NetLab Workstation" --no-markup --text="\$1" >/dev/null 2>&1 || true
  elif command -v notify-send >/dev/null 2>&1; then
    notify-send -u critical "NetLab Workstation" "\$1" >/dev/null 2>&1 || true
  fi
}
if ! command -v systemctl >/dev/null 2>&1; then
  show_error "No se encontró systemctl para iniciar \$SERVICE.service."
  exit 1
fi
if ! systemctl is-active --quiet "\$SERVICE.service"; then
  if ! systemctl start "\$SERVICE.service" 2>/dev/null; then
    show_error "No se pudo iniciar \$SERVICE.service. Revisa: journalctl -u \$SERVICE -n 30"
    exit 1
  fi
fi
for _ in \$(seq 1 75); do
  if (exec 3<>/dev/tcp/127.0.0.1/\$PORT) 2>/dev/null; then
    break
  fi
  sleep 0.2
done
if ! (exec 3<>/dev/tcp/127.0.0.1/\$PORT) 2>/dev/null; then
  show_error "\$SERVICE.service no respondió en el puerto \$PORT. Revisa: journalctl -u \$SERVICE -n 30"
  exit 1
fi
exec "$BIN_DST" gui --port "\$PORT"
EOF
  chmod 0755 "$LAUNCHER_DST"
  install_icon_and_menu "$LAUNCHER_DST"
else
  rm -f "$POLKIT_RULE"
  cat >"$LAUNCHER_DST" <<EOF
#!/usr/bin/env bash
set -euo pipefail
PORT=$PORT
SERVICE=$SERVICE
show_error() {
  echo "NetLab Workstation: \$1" >&2
  if [[ -n "\${DISPLAY:-}\${WAYLAND_DISPLAY:-}" ]] && command -v zenity >/dev/null 2>&1; then
    zenity --error --title="NetLab Workstation" --no-markup --text="\$1" >/dev/null 2>&1 || true
  elif command -v notify-send >/dev/null 2>&1; then
    notify-send -u critical "NetLab Workstation" "\$1" >/dev/null 2>&1 || true
  fi
}
if ! (exec 3<>/dev/tcp/127.0.0.1/\$PORT) 2>/dev/null; then
  show_error "\$SERVICE.service no responde en el puerto \$PORT. Inícialo con: sudo systemctl start \$SERVICE"
  exit 1
fi
exec "$BIN_DST" gui --port "\$PORT"
EOF
  chmod 0755 "$LAUNCHER_DST"
  install_icon_and_menu "$LAUNCHER_DST"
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
  if command -v journalctl >/dev/null 2>&1; then
    echo "--- Últimas líneas del journal ---" >&2
    journalctl -u "$SERVICE.service" -n 20 --no-pager >&2 || true
  fi
  exit 1
fi

echo
if [[ "$SERVICE_START" == menu ]]; then
  echo "NetLab Workstation instalado (servicio, inicio al hacer clic en el menú)."
else
  echo "NetLab Workstation instalado y habilitado al arranque."
fi
echo "  API:      http://127.0.0.1:$PORT"
echo "  Menú:     NetLab Workstation (Desarrollo e Internet)"
echo "  Estado:   $STATE_DIR"
echo "  ISOs:     $STATE_DIR/isos (copia aquí tus *.iso)"
echo "  Servicio: systemctl status $SERVICE"
echo "  Logs:     journalctl -u $SERVICE -f"
echo
echo "Desinstalar: sudo ./install.sh --uninstall"

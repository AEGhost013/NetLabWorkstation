#!/usr/bin/env bash
# Instalador de NetLab Workstation (una sola ejecución como root).
#
#   cargo build --release
#   sudo ./install.sh
#
# Crea el usuario de sistema `netlab`, su home de estado, el servicio systemd
# y precarga los módulos de red necesarios. La aplicación se ejecuta después
# sin privilegios y solo administra sus propios network namespaces.
set -euo pipefail

SERVICE=netlab-workstation
USER_NAME=netlab
HOME_DIR=/home/netlab
STATE_DIR="$HOME_DIR/.netlab-workstation"
BIN_SRC="${BIN_SRC:-$(cd "$(dirname "$0")" && pwd)/target/release/netlab-workstation}"
BIN_DST=/usr/local/bin/netlab-workstation
PORT="${PORT:-8787}"

if [[ ${EUID} -ne 0 ]]; then
  echo "Ejecuta este instalador con sudo." >&2
  exit 1
fi

if [[ "${1:-}" == "--uninstall" ]]; then
  systemctl disable --now "$SERVICE.service" 2>/dev/null || true
  rm -f "/etc/systemd/system/$SERVICE.service"
  rm -f "/etc/modules-load.d/$SERVICE.conf"
  rm -f "/etc/sudoers.d/$SERVICE"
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

if ! id "$USER_NAME" >/dev/null 2>&1; then
  useradd --system --create-home --home-dir "$HOME_DIR" --shell /usr/sbin/nologin "$USER_NAME"
  echo "Usuario de sistema $USER_NAME creado."
fi

install -Dm755 "$BIN_SRC" "$BIN_DST"
install -d -o "$USER_NAME" -g "$USER_NAME" -m 0750 "$STATE_DIR"
install -d -o "$USER_NAME" -g "$USER_NAME" -m 0750 "$STATE_DIR/labs"

# Plugins de integración incluidos en el repositorio (p. ej. Wireshark):
# se copian a <estado>/plugins para que el servicio los descubra sin depender
# del directorio de trabajo. Solo root instala plugins; el binario no los
# descarga de la red.
PLUGIN_SRC="$(cd "$(dirname "$0")" && pwd)/plugins"
if [[ -d "$PLUGIN_SRC" ]]; then
  install -d -o "$USER_NAME" -g "$USER_NAME" -m 0755 "$STATE_DIR/plugins"
  for pdir in "$PLUGIN_SRC"/*/; do
    [[ -f "$pdir/plugin.json" ]] || continue
    pname="$(basename "$pdir")"
    rm -rf "$STATE_DIR/plugins/$pname"
    cp -R "$pdir" "$STATE_DIR/plugins/$pname"
    chown -R "$USER_NAME:$USER_NAME" "$STATE_DIR/plugins/$pname"
    chmod 0755 "$STATE_DIR/plugins/$pname"
    [[ -f "$STATE_DIR/plugins/$pname/plugin.json" ]] && chmod 0644 "$STATE_DIR/plugins/$pname/plugin.json"
    [[ -f "$STATE_DIR/plugins/$pname/run" ]] && chmod 0755 "$STATE_DIR/plugins/$pname/run"
  done
fi

# Módulos necesarios para L2 dentro de namespaces sin privilegios.
cat >"/etc/modules-load.d/$SERVICE.conf" <<'EOF'
bridge
tun
veth
8021q
EOF
for mod in bridge tun veth 8021q; do
  modprobe "$mod" 2>/dev/null || true
done

# Uplink autorizado: el usuario netlab solo puede ejecutar el subcomando oculto
# `uplink-helper` como root y sin contraseña. El helper valida el PID (debe ser
# el supervisor de ese laboratorio), el id del lab y el nombre de la interfaz,
# y se niega a ejecutarse sin root.
SUDOERS_FILE="/etc/sudoers.d/$SERVICE"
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
cat >"/etc/systemd/system/$SERVICE.service" <<EOF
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
PrivateTmp=yes
PrivateDevices=no
RestrictSUIDSGID=yes
LockPersonality=yes
RestrictRealtime=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
RestrictNamespaces=~user net mount
SystemCallArchitectures=native
UMask=0077

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable --now "$SERVICE.service"

echo
echo "NetLab Workstation instalado y arrancado."
echo "  UI:       http://127.0.0.1:$PORT"
echo "  Estado:   $STATE_DIR"
echo "  Servicio: systemctl status $SERVICE"
echo "  Logs:     journalctl -u $SERVICE -f"
echo
echo "Desinstalar: sudo ./install.sh --uninstall"

/**
 * NetLab Workstation — terminales y pantallas remotas: paneles xterm.js para
 * shell del laboratorio, shell del host y consola serial por WebSocket, y
 * visor noVNC para la pantalla gráfica de las VMs.
 */
/* NetLab Workstation — paneles flotantes de terminal (lab/host/serial) y VNC */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, state, enc } = NL;

  const TERM_THEME = {
    background: '#050810',
    foreground: '#d7e3f4',
    cursor: '#38bdf8',
    cursorAccent: '#050810',
    selectionBackground: 'rgba(56,189,248,.28)',
    black: '#0b1220', red: '#f87171', green: '#34d399', yellow: '#fbbf24',
    blue: '#60a5fa', magenta: '#c084fc', cyan: '#22d3ee', white: '#e2e8f0',
    brightBlack: '#64748b', brightRed: '#fca5a5', brightGreen: '#6ee7b7', brightYellow: '#fde68a',
    brightBlue: '#93c5fd', brightMagenta: '#d8b4fe', brightCyan: '#67e8f9', brightWhite: '#f8fafc',
  };

  const encoder = new TextEncoder();
  /** Entradas xterm abiertas, por id de panel. */
  const entries = new Map();
  NL.termEntries = entries;

  /** URL `ws(s)://` absoluta con el token de sesión y parámetros extra. */
  function wsUrl(path, params = {}) {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const q = new URLSearchParams({ token: NL.TOKEN, ...params });
    return `${proto}//${location.host}${path}?${q.toString()}`;
  }
  NL.wsUrl = wsUrl;

  /** Instancia un xterm.js con addon-fit, tema oscuro y `fit()` diferido. */
  function newTerminal(container, { fontSize = 13 } = {}) {
    const term = new window.Terminal({
      cursorBlink: true,
      convertEol: false,
      scrollback: 3000,
      fontFamily: 'ui-monospace, "JetBrains Mono", "Cascadia Code", Menlo, Consolas, monospace',
      fontSize,
      theme: TERM_THEME,
    });
    const fit = new window.FitAddon.FitAddon();
    term.loadAddon(fit);
    term.open(container);
    const doFit = () => {
      try {
        fit.fit();
        term.refresh(0, term.rows - 1);
      } catch { /* contenedor oculto o sin tamaño */ }
    };
    requestAnimationFrame(doFit);
    return { term, fit, doFit };
  }

  /** Reajusta la terminal si su contenedor está visible. */
  function fitEntry(entry) {
    if (!entry) return;
    try {
      if (entry.host && entry.host.offsetParent !== null) entry.doFit();
    } catch { /* ignorar */ }
  }

  /** Reajusta todas las terminales abiertas (p. ej. al redimensionar). */
  NL.fitVisibleTerms = () => {
    for (const entry of entries.values()) fitEntry(entry);
  };

  /* ---------------- panel de terminal genérico ---------------- */

  /**
   * Abre (o enfoca) un panel flotante con una terminal xterm.js conectada por
   * WebSocket a `wsPath`. Reconecta con espera creciente mientras el panel esté
   * abierto, muestra el estado en la cabecera y libera socket/terminal al cerrar.
   */
  function termPanel({ id, title, subtitle, wsPath, params, width = 760, height = 440, fontSize = 13 }) {
    if (NL.hasPanel(id)) {
      NL.focusPanel(id);
      return NL.panelById(id);
    }
    let entry = null;
    let observer = null;
    let closed = false;

    const api = NL.openPanel({
      id,
      title,
      subtitle,
      kind: 'term',
      width,
      height,
      content: (body, panel) => {
        const host = document.createElement('div');
        host.className = 'panel-term';
        body.appendChild(host);
        entry = newTerminal(host, { fontSize });
        entry.host = host;
        entry.api = panel;
        entries.set(id, entry);

        const ws = new WebSocket(wsUrl(wsPath, params));
        ws.binaryType = 'arraybuffer';
        entry.ws = ws;
        panel.setStatus('conectando…');

        entry.term.onData((data) => {
          if (!closed && ws.readyState === WebSocket.OPEN) ws.send(encoder.encode(data));
        });
        ws.onopen = () => {
          if (closed || !entry) return;
          entry.term.clear();
          panel.setStatus('conectado', true);
          requestAnimationFrame(() => { if (!closed) fitEntry(entry); });
          entry.term.focus();
        };
        ws.onmessage = (ev) => {
          if (closed || !entry) return;
          if (typeof ev.data === 'string') entry.term.write(ev.data);
          else entry.term.write(new Uint8Array(ev.data));
        };
        ws.onerror = () => {
          if (closed || !entry) return;
          panel.setStatus('error');
          entry.term.writeln('\r\n\x1b[31m[netlab] no se pudo abrir la conexión (¿token caducado?)\x1b[0m');
        };
        ws.onclose = () => {
          if (closed || !entry) return;
          panel.setStatus('cerrado');
          entry.term.writeln('\r\n\x1b[38;5;244m[netlab] sesión cerrada\x1b[0m');
        };

        observer = new ResizeObserver(() => fitEntry(entry));
        observer.observe(host);
      },
      onResize: () => fitEntry(entry),
      onClose: () => {
        closed = true;
        entries.delete(id);
        if (observer) {
          try { observer.disconnect(); } catch { /* */ }
          observer = null;
        }
        if (entry) {
          const ws = entry.ws;
          if (ws) {
            ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null;
            try { ws.close(); } catch { /* */ }
          }
          try { entry.term.dispose(); } catch { /* */ }
          entry = null;
        }
      },
    });
    return api;
  }

  /* ---------------- shell del laboratorio ---------------- */

  /** Abre el shell interactivo dentro del netns del laboratorio actual. */
  NL.openLabShell = () => {
    if (!state.currentLabId) {
      NL.toast('Selecciona un laboratorio', 'err');
      return null;
    }
    const id = state.currentLabId;
    return termPanel({
      id: `lab:${id}:shell`,
      title: 'Shell del laboratorio',
      subtitle: `PTY interactiva dentro del netns aislado · ${id}`,
      wsPath: `/ws/labs/${enc(id)}/shell`,
      width: 780,
      height: 450,
    });
  };

  /** Abre el shell interactivo dentro del netns de un router ligero. */
  NL.openRouterShell = (routerName) => {
    if (!state.currentLabId) {
      NL.toast('Selecciona un laboratorio', 'err');
      return null;
    }
    const id = state.currentLabId;
    return termPanel({
      id: `router:${id}:${routerName}`,
      title: `Shell del router · ${routerName}`,
      subtitle: `Netns anidado del router · ${id}`,
      wsPath: `/ws/labs/${enc(id)}/routers/${enc(routerName)}/shell`,
      width: 780,
      height: 450,
    });
  };

  /* ---------------- shell del host (con confirmación) ---------------- */

  /** `true` si la casilla de confirmación para el shell del host está marcada. */
  function hostConfirmed() {
    const confirmBox = $('#hostConfirm');
    if (confirmBox && !confirmBox.checked) {
      NL.toast('Confirmación requerida', 'err', 'Marca la casilla para autorizar el shell del host');
      return false;
    }
    return true;
  }

  /**
   * Abre el shell del host (fuera del aislamiento) con `?confirm=host`.
   * Sin `force`, exige marcar antes la casilla `#hostConfirm`.
   */
  NL.openHostShell = (force = false) => {
    if (!force && !hostConfirmed()) return null;
    return termPanel({
      id: 'host:shell',
      title: 'Shell del host',
      subtitle: 'Se ejecuta en el host, fuera del aislamiento · uso explícito',
      wsPath: '/ws/host/shell',
      params: { confirm: 'host' },
      width: 780,
      height: 450,
      fontSize: 12.5,
    });
  };

  // Compatibilidad con llamadas antiguas.
  NL.connectHostShell = () => NL.openHostShell();
  NL.connectLabShell = () => NL.openLabShell();

  /** Cierra paneles de terminal de un tipo (lab/host) para el laboratorio actual. */
  NL.disconnectTerm = (kind) => {
    if (kind === 'host') {
      NL.closePanel('host:shell');
      return;
    }
    if (state.currentLabId) NL.closePanel(`lab:${state.currentLabId}:shell`);
  };

  /* ---------------- consola serial interactiva ---------------- */

  /** Abre la consola serial interactiva de una VM en ejecución. */
  NL.openSerial = (vmName) => {
    if (!state.currentLabId) return null;
    const vm = (state.data?.vms || []).find((v) => v.name === vmName);
    if (!vm || vm.state !== 'running') {
      NL.toast('La VM no está en ejecución', 'err', `Inicia ${vmName} para abrir su consola serial`);
      return null;
    }
    return termPanel({
      id: `serial:${state.currentLabId}:${vmName}`,
      title: `Consola serial · ${vmName}`,
      subtitle: 'xterm.js interactivo sobre la consola serial de QEMU',
      wsPath: `/ws/labs/${enc(state.currentLabId)}/vms/${enc(vmName)}/serial`,
      width: 820,
      height: 470,
    });
  };

  /* ---------------- pantalla VNC (noVNC 1.7 vendorizado) ---------------- */

  /** Conecta noVNC a la pantalla VNC de una VM en ejecución vía WebSocket. */
  NL.openVnc = async (vmName) => {
    if (!state.currentLabId) return null;
    const vm = (state.data?.vms || []).find((v) => v.name === vmName);
    if (!vm || vm.state !== 'running' || !vm.vnc) {
      NL.toast('VNC no disponible', 'err', `Inicia ${vmName} para abrir su pantalla VNC`);
      return null;
    }
    const id = `vnc:${state.currentLabId}:${vmName}`;
    if (NL.hasPanel(id)) {
      NL.focusPanel(id);
      return NL.panelById(id);
    }

    let rfb = null;
    let closed = false;

    const api = NL.openPanel({
      id,
      title: `Pantalla VNC · ${vmName}`,
      subtitle: 'noVNC sobre el socket VNC de QEMU, tunelizado por WebSocket autenticado',
      kind: 'vnc',
      width: 1000,
      height: 640,
      content: (body, panel) => {
        body.classList.add('panel-vnc-body');
        body.innerHTML = `<div class="vnc-wrap"><div class="vnc-screen" data-vnc-screen></div><div class="vnc-status" data-vnc-status>Conectando a la pantalla de ${NL.esc(vmName)}…</div></div>`;
        const screen = body.querySelector('[data-vnc-screen]');
        const status = body.querySelector('[data-vnc-status]');
        panel.setStatus('conectando…');

        (async () => {
          try {
            const mod = await import('/novnc/core/rfb.js');
            if (closed || !document.body.contains(screen)) return;
            const RFB = mod.default;
            const url = wsUrl(`/ws/labs/${enc(state.currentLabId)}/vms/${enc(vmName)}/vnc`);
            rfb = new RFB(screen, url, { wsProtocols: [] });
            rfb.scaleViewport = true;
            rfb.resizeSession = false;
            rfb.focusOnClick = true;
            rfb.viewOnly = false;
            rfb.background = '#050810';
            rfb.addEventListener('connect', () => {
              if (closed) return;
              panel.setStatus('conectado', true);
              status.textContent = 'Conectado · clic para enfocar teclado/ratón';
              status.classList.add('ok');
            });
            rfb.addEventListener('disconnect', (ev) => {
              if (closed) return;
              panel.setStatus('desconectado');
              status.textContent = ev.detail && ev.detail.clean ? 'Sesión VNC cerrada' : 'VNC desconectado';
              status.classList.remove('ok');
            });
            rfb.addEventListener('securityfailure', (ev) => {
              if (closed) return;
              const reason = ev.detail && ev.detail.reason ? ev.detail.reason : 'fallo de seguridad';
              panel.setStatus('error');
              status.textContent = `VNC rechazado: ${reason}`;
            });
            rfb.addEventListener('credentialsrequired', () => {
              if (closed) return;
              status.textContent = 'VNC pide contraseña (no configurada en este laboratorio)';
            });
          } catch (err) {
            if (!closed && status) status.textContent = `No se pudo cargar noVNC: ${err.message || err}`;
          }
        })();
      },
      onClose: () => {
        closed = true;
        if (rfb) {
          try { rfb.disconnect(); } catch { /* */ }
          rfb = null;
        }
      },
    });
    return api;
  };

  /* ---------------- sincronización con el estado del laboratorio ---------------- */

  /** Cierra paneles de VM cuya consola ya no está disponible. */
  NL.syncVmPanels = (data) => {
    if (!data) return;
    for (const id of NL.panelIds()) {
      const parts = id.split(':');
      if (parts[0] !== 'serial' && parts[0] !== 'vnc') continue;
      if (parts[1] !== data.lab_id) continue;
      const vm = (data.vms || []).find((v) => v.name === parts.slice(2).join(':'));
      const close = !vm || vm.state !== 'running' || (parts[0] === 'vnc' && !vm.vnc);
      if (close) NL.closePanel(id);
    }
  };

  /* ---------------- arranque ---------------- */

  /** Engancha los botones de shell del lab y del host; se llama una vez al arrancar. */
  NL.initTerminals = () => {
    const labBtn = $('#labShellBtn');
    if (labBtn) labBtn.addEventListener('click', () => NL.openLabShell());
    const confirmBox = $('#hostConfirm');
    const hostBtn = $('#hostShellBtn');
    if (confirmBox && hostBtn) {
      confirmBox.addEventListener('change', () => {
        hostBtn.disabled = !confirmBox.checked;
      });
      hostBtn.addEventListener('click', () => NL.openHostShell());
    }
  };
})();

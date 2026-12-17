/**
 * NetLab Workstation — gestor de paneles flotantes.
 *
 * Un panel es un `<section class="float-panel">` dentro de `#panelLayer` con
 * cabecera arrastrable, asa de redimensionado y API propia (`setStatus`,
 * `setTitle`, `close`, callbacks `onResize`/`onClose`). Los ids siguen el
 * formato `tipo:labId[:vm]` para que `closeLabPanels` cierre los del lab.
 * Los paneles se apilan con z-index incremental y se recolocan al redimensionar
 * la ventana.
 */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, state } = NL;

  const MIN_W = 300;
  const MIN_H = 160;
  let zTop = 90;
  let cascade = 0;

  function layer() {
    return $('#panelLayer');
  }

  function clamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }

  function elFor(id) {
    const root = layer();
    if (!root) return null;
    return Array.from(root.querySelectorAll('.float-panel')).find((el) => el.dataset.panel === id) || null;
  }

  /** API del panel `id` (`setStatus`, `setTitle`, `close`, ...) o `null` si no existe. */
  NL.panelById = (id) => {
    const el = elFor(id);
    return el ? el._panelApi || null : null;
  };
  /** `true` si el panel `id` está abierto. */
  NL.hasPanel = (id) => !!elFor(id);

  /** Ids de los paneles abiertos, en orden DOM. */
  NL.panelIds = () => {
    const root = layer();
    if (!root) return [];
    return Array.from(root.querySelectorAll('.float-panel')).map((el) => el.dataset.panel);
  };

  /** Sube el panel `id` al frente y lo marca como enfocado. */
  NL.focusPanel = (id) => {
    const el = elFor(id);
    if (!el) return;
    zTop += 1;
    el.style.zIndex = String(zTop);
    Array.from(layer().querySelectorAll('.float-panel')).forEach((p) => {
      p.classList.toggle('focused', p === el);
    });
  };

  /** Cierra un panel ejecutando su callback `onClose` (p. ej. cerrar WebSocket/PTY). */
  NL.closePanel = (id) => {
    const el = elFor(id);
    if (!el) return;
    const api = el._panelApi;
    if (api && typeof api.onClose === 'function') {
      try { api.onClose(); } catch { /* */ }
    }
    el.remove();
  };

  /** Cierra todos los paneles cuyo id cumpla `predicate(id)`. */
  NL.closePanels = (predicate) => {
    const root = layer();
    if (!root) return;
    Array.from(root.querySelectorAll('.float-panel'))
      .map((el) => el.dataset.panel)
      .filter((id) => predicate(id))
      .forEach((id) => NL.closePanel(id));
  };

  /** Cierra los paneles atados a un laboratorio (shell, serial y VNC). */
  NL.closeLabPanels = (labId) => {
    if (!labId) return;
    NL.closePanels((id) => {
      const parts = id.split(':');
      return (parts[0] === 'lab' || parts[0] === 'serial' || parts[0] === 'vnc') && parts[1] === labId;
    });
  };

  /** Cierra todos los paneles flotantes. */
  NL.closeAllPanels = () => NL.closePanels(() => true);

  /**
   * Abre (o enfoca, si ya existe) un panel flotante movible y redimensionable.
   *
   * @param {object} opts
   * @param {string} opts.id           Id único (convención `tipo:labId[:extra]`).
   * @param {string} opts.title        Título de la cabecera.
   * @param {string} [opts.subtitle]   Subtítulo de la cabecera.
   * @param {string} [opts.kind]       Clase CSS `kind-<kind>` (term, vnc, ...).
   * @param {number} [opts.width]
   * @param {number} [opts.height]
   * @param {(body: HTMLElement, api: object) => void} [opts.content]  Rellena el cuerpo.
   * @param {(size: {width:number,height:number}) => void} [opts.onResize]
   * @param {() => void} [opts.onClose]
   * @param {boolean} [opts.autoFocus]
   * @returns {object|null} API del panel.
   */
  NL.openPanel = (opts) => {
    const root = layer();
    if (!root) return null;
    const {
      id,
      title,
      subtitle = '',
      kind = '',
      width = 720,
      height = 430,
      content,
      onResize,
      onClose,
      autoFocus = true,
    } = opts;

    const existing = elFor(id);
    if (existing) {
      if (autoFocus) NL.focusPanel(id);
      return existing._panelApi;
    }

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const w = clamp(width, MIN_W, Math.max(MIN_W, vw - 24));
    const h = clamp(height, MIN_H, Math.max(MIN_H, vh - 90));

    // Cascada para que varios paneles no se tapen por completo.
    const step = (cascade++ % 8) * 26;
    let left = Math.round((vw - w) / 2) - 60 + step;
    let top = Math.round((vh - h) / 2) - 30 + step;
    left = clamp(left, 8, Math.max(8, vw - w - 8));
    top = clamp(top, 54, Math.max(54, vh - h - 8));

    const el = document.createElement('section');
    el.className = `float-panel ${kind ? `kind-${kind}` : ''}`;
    el.dataset.panel = id;
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.style.width = `${w}px`;
    el.style.height = `${h}px`;
    el.innerHTML = `
      <header class="float-head">
        <span class="float-grip" aria-hidden="true">::::</span>
        <div class="float-title">
          <strong>${NL.esc(title)}</strong>
          <small>${NL.esc(subtitle)}</small>
        </div>
        <span class="float-status" data-panel-status></span>
        <button type="button" class="float-close" data-panel-close title="Cerrar panel" aria-label="Cerrar panel">×</button>
      </header>
      <div class="float-body"></div>
      <div class="float-resize" data-panel-resize title="Redimensionar" aria-hidden="true"></div>`;

    const body = el.querySelector('.float-body');
    const statusEl = el.querySelector('[data-panel-status]');
    const titleEl = el.querySelector('.float-title strong');
    const subEl = el.querySelector('.float-title small');

    const api = {
      id,
      el,
      body,
      setStatus(text, ok = false) {
        statusEl.textContent = text || '';
        statusEl.classList.toggle('ok', !!ok);
      },
      setTitle(nextTitle, nextSubtitle) {
        if (nextTitle !== undefined) titleEl.textContent = nextTitle;
        if (nextSubtitle !== undefined) subEl.textContent = nextSubtitle;
      },
      close: () => NL.closePanel(id),
      onResize: null,
      onClose: null,
    };
    if (onResize) api.onResize = onResize;
    if (onClose) api.onClose = onClose;
    el._panelApi = api;

    root.appendChild(el);
    if (autoFocus) NL.focusPanel(id);
    if (typeof content === 'function') content(body, api);

    bindDrag(el, api);
    bindResize(el, api);
    return api;
  };

  /** Permite arrastrar el panel desde su cabecera (salvo botones). */
  function bindDrag(el, api) {
    const head = el.querySelector('.float-head');
    head.addEventListener('pointerdown', (e) => {
      if (e.button !== 0 || e.target.closest('button')) return;
      e.preventDefault();
      NL.focusPanel(api.id);
      const rect = el.getBoundingClientRect();
      const start = { x: e.clientX, y: e.clientY, left: rect.left, top: rect.top };
      try { head.setPointerCapture(e.pointerId); } catch { /* */ }
      const move = (ev) => {
        const vw = window.innerWidth;
        const vh = window.innerHeight;
        const left = clamp(start.left + (ev.clientX - start.x), -rect.width + 120, vw - 90);
        const top = clamp(start.top + (ev.clientY - start.y), 0, vh - 46);
        el.style.left = `${Math.round(left)}px`;
        el.style.top = `${Math.round(top)}px`;
      };
      const up = (ev) => {
        head.removeEventListener('pointermove', move);
        head.removeEventListener('pointerup', up);
        head.removeEventListener('pointercancel', up);
        try { head.releasePointerCapture(ev.pointerId); } catch { /* */ }
      };
      head.addEventListener('pointermove', move);
      head.addEventListener('pointerup', up);
      head.addEventListener('pointercancel', up);
    });
  }

  /** Permite redimensionar el panel desde la esquina inferior derecha. */
  function bindResize(el, api) {
    const handle = el.querySelector('[data-panel-resize]');
    let raf = 0;
    handle.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      NL.focusPanel(api.id);
      const rect = el.getBoundingClientRect();
      const start = { x: e.clientX, y: e.clientY, w: rect.width, h: rect.height };
      try { handle.setPointerCapture(e.pointerId); } catch { /* */ }
      const move = (ev) => {
        const vw = window.innerWidth;
        const vh = window.innerHeight;
        const maxW = vw - rect.left - 6;
        const maxH = vh - rect.top - 6;
        const w = clamp(start.w + (ev.clientX - start.x), MIN_W, Math.max(MIN_W, maxW));
        const h = clamp(start.h + (ev.clientY - start.y), MIN_H, Math.max(MIN_H, maxH));
        el.style.width = `${Math.round(w)}px`;
        el.style.height = `${Math.round(h)}px`;
        if (api.onResize) {
          cancelAnimationFrame(raf);
          raf = requestAnimationFrame(() => api.onResize({ width: w, height: h }));
        }
      };
      const up = (ev) => {
        handle.removeEventListener('pointermove', move);
        handle.removeEventListener('pointerup', up);
        handle.removeEventListener('pointercancel', up);
        try { handle.releasePointerCapture(ev.pointerId); } catch { /* */ }
        if (api.onResize) api.onResize({ width: el.offsetWidth, height: el.offsetHeight });
      };
      handle.addEventListener('pointermove', move);
      handle.addEventListener('pointerup', up);
      handle.addEventListener('pointercancel', up);
    });
  }

  // Mantener los paneles dentro de la ventana al cambiar de tamaño.
  let resizeTimer = 0;
  window.addEventListener('resize', () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const root = layer();
      if (!root) return;
      Array.from(root.querySelectorAll('.float-panel')).forEach((el) => {
        const rect = el.getBoundingClientRect();
        el.style.left = `${clamp(rect.left, -rect.width + 120, vw - 90)}px`;
        el.style.top = `${clamp(rect.top, 0, vh - 46)}px`;
        el.style.width = `${Math.min(rect.width, vw - 12)}px`;
        el.style.height = `${Math.min(rect.height, vh - 12)}px`;
        const api = el._panelApi;
        if (api && api.onResize) api.onResize({ width: el.offsetWidth, height: el.offsetHeight });
      });
    }, 120);
  });

  // Al pulsar dentro del panel, subirlo por encima del resto.
  document.addEventListener('pointerdown', (e) => {
    const panel = e.target.closest && e.target.closest('.float-panel');
    if (panel && panel.dataset.panel) NL.focusPanel(panel.dataset.panel);
  });

  // Cerrar con el botón ×, delegado en el contenedor.
  const rootEl = $('#panelLayer');
  if (rootEl) {
    rootEl.addEventListener('click', (e) => {
      const close = e.target.closest('[data-panel-close]');
      if (!close) return;
      const panel = close.closest('.float-panel');
      if (panel) NL.closePanel(panel.dataset.panel);
    });
  }
})();

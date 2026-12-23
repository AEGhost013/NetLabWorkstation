/**
 * NetLab Workstation — núcleo del frontend.
 *
 * Responsabilidades:
 * - Estado compartido en `window.NL.state` (el único store de la UI).
 * - Utilidades de escape/formato y helpers de DOM (`NL.$`, `NL.esc`, ...).
 * - Cliente de la API (`NL.api`) con token de sesión y recarga al caducar.
 * - Toasts, modales genéricos y desplegables de ISOs.
 *
 * El resto de módulos (panels, topology, views, plugins, terminals, app)
 * amplían el espacio de nombres `window.NL` y se cargan después de este.
 */
(() => {
  'use strict';

  const NL = (window.NL = window.NL || {});
  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
  const enc = encodeURIComponent;
  const TOKEN = document.querySelector('meta[name="netlab-token"]')?.content || '';

  /**
   * Estado global de la UI. Se muta desde los distintos módulos; no hay
   * framework reactivo, cada acción llama a la función de render que toque.
   */
  const state = (NL.state = {
    labs: [],
    currentLabId: null,
    lab: null,
    data: null,
    view: 'topology',
    selected: null,
    loading: false,
    lastOk: 0,
    timer: null,
    drag: null,
    positions: {},
    canvas: 'logical',
    portPick: null,
    vb: { x: 0, y: 0, w: 820, h: 670 },
    settings: { iso_dir: null },
    isos: { iso_dir: null, isos: [], recent: [], error: null },
    topoSnaps: [],
    snapshots: { vm: null, list: [], loading: false, error: null },
    plugins: { list: [], dirs: [], jobs: [], error: null, timer: null },
    term: { lab: null, host: null, serial: null },
  });

  NL.$ = $;
  NL.$$ = $$;
  NL.enc = enc;
  NL.TOKEN = TOKEN;
  NL.BASE_VB = { x: 0, y: 0, w: 820, h: 670 };

  /** Escapa texto para insertarlo con seguridad en HTML (`& < > " '`). */
  NL.esc = (value) =>
    String(value ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');

  /** Recorta `text` a `max` caracteres añadiendo «…» si se pasa. */
  NL.truncate = (text, max) => {
    const s = String(text ?? '');
    return s.length > max ? `${s.slice(0, max - 1)}…` : s;
  };

  /** Formatea un instante Unix (segundos) como hora local; `—` si es 0 o inválido. */
  NL.fmtTime = (ts) => {
    if (!ts) return '—';
    try {
      return new Date(ts * 1000).toLocaleTimeString('es-ES', { hour12: false });
    } catch {
      return String(ts);
    }
  };

  /** Formatea un tamaño en bytes con unidad binaria (B, KiB, MiB, GiB). */
  NL.fmtBytes = (n) => {
    const v = Number(n) || 0;
    if (v < 1024) return `${v} B`;
    if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KiB`;
    if (v < 1024 * 1024 * 1024) return `${(v / (1024 * 1024)).toFixed(1)} MiB`;
    return `${(v / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
  };

  /** Último componente de una ruta (o `—` si está vacía). */
  NL.baseName = (path) => {
    if (!path) return '—';
    const clean = String(path).replace(/\/+$/, '');
    return clean.split('/').pop() || clean;
  };

  /** Etiquetas en español para los estados técnicos que devuelve la API. */
  const STATE_LABELS = {
    running: 'en marcha',
    stopped: 'detenida',
    starting: 'arrancando',
    stopping: 'deteniéndose',
    paused: 'pausada',
    error: 'error',
    missing: 'no encontrada',
    up: 'activa',
    down: 'caída',
    active: 'activo',
    inactive: 'inactivo',
  };

  /**
   * Traduce un estado de la API (`running`, `stopped`, `up`, ...) a una
   * etiqueta legible en español; si no se conoce, devuelve el valor original.
   */
  NL.stateLabel = (value) => {
    const raw = String(value ?? '');
    return STATE_LABELS[raw.toLowerCase()] || raw || '—';
  };

  /** Directorio padre de una ruta (raíz `/` si no tiene). */
  NL.dirName = (path) => {
    if (!path) return '';
    const clean = String(path).replace(/\/+$/, '');
    const idx = clean.lastIndexOf('/');
    return idx > 0 ? clean.slice(0, idx) : '/';
  };

  NL.q = (key, value) => `${enc(key)}=${enc(value)}`;

  /**
   * Llama a la API con el token de sesión. Si la sesión expiró por
   * inactividad, recarga una sola vez para obtener un token nuevo.
   */
  async function api(path, options = {}) {
    const opts = { ...options, headers: { ...(options.headers || {}) } };
    opts.headers['x-netlab-token'] = TOKEN;
    if (opts.body !== undefined && typeof opts.body !== 'string' && !(opts.body instanceof Blob) && !(opts.body instanceof ArrayBuffer)) {
      opts.headers['content-type'] = 'application/json';
      opts.body = JSON.stringify(opts.body);
    }
    const res = await fetch(path, opts);
    const contentType = res.headers.get('content-type') || '';
    const data = contentType.includes('json') ? await res.json().catch(() => null) : await res.text();
    if (!res.ok) {
      const message = data && typeof data === 'object' && data.error ? data.error : data || `HTTP ${res.status}`;
      if (res.status === 401 && data && data.code === 'expired') {
        NL.handleExpiredSession(message);
      }
      const err = new Error(String(message));
      err.status = res.status;
      throw err;
    }
    return data;
  }
  NL.api = api;

  let reloading = false;
  /** Avisa de la sesión caducada y recarga la página una sola vez para renovar el token. */
  NL.handleExpiredSession = (message) => {
    if (reloading) return;
    reloading = true;
    toast('Sesión expirada', 'err', message || 'Recargando para renovar el token');
    setTimeout(() => location.reload(), 900);
  };

  /**
   * Muestra una notificación efímera (4,6 s).
   * @param {string} title  Título en negrita.
   * @param {'ok'|'err'} [kind]  Estilo (`ok` verde, `err` rojo).
   * @param {string} [detail]  Texto secundario opcional.
   */
  NL.toast = (title, kind = 'ok', detail = '') => {
    const root = $('#toastRoot');
    if (!root) return;
    const el = document.createElement('div');
    el.className = `toast ${kind}`;
    el.title = 'Clic para cerrar';
    el.innerHTML = `<span class="t-mark" aria-hidden="true">${kind === 'ok' ? '✓' : '!'}</span><div class="t-text"><strong>${NL.esc(title)}</strong>${detail ? `<span>${NL.esc(detail)}</span>` : ''}</div>`;
    root.appendChild(el);
    const dismiss = () => {
      clearTimeout(el._timer);
      el.style.transition = 'opacity .2s ease, transform .2s ease';
      el.style.opacity = '0';
      el.style.transform = 'translateY(4px)';
      setTimeout(() => el.remove(), 220);
    };
    el.addEventListener('click', dismiss);
    el._timer = setTimeout(dismiss, 4600);
  };

  /* ---------------- modal genérico ---------------- */

  let modalAbort = null;
  let modalReturnFocus = null;
  let modalSeq = 0;

  /** Cierra el modal abierto, cancela sus listeners y devuelve el foco. */
  NL.closeModal = () => {
    const root = $('#modalRoot');
    const hadModal = !!(root && root.firstChild);
    if (modalAbort) {
      modalAbort.abort();
      modalAbort = null;
    }
    if (root) root.innerHTML = '';
    if (hadModal && modalReturnFocus && typeof modalReturnFocus.focus === 'function') {
      modalReturnFocus.focus({ preventScroll: true });
    }
    modalReturnFocus = null;
  };

  /**
   * Abre el modal genérico con un formulario. `onSubmit(data, form)` puede ser
   * async: si lanza, el error se muestra en el propio modal y éste sigue abierto;
   * si termina bien, el modal se cierra. Escape y clic en el fondo cierran.
   *
   * @param {object} opts
   * @param {string} opts.title
   * @param {string} [opts.desc]
   * @param {string} [opts.body] HTML del cuerpo (el llamador debe escaparlo).
   * @param {string} [opts.submitLabel]
   * @param {string} [opts.cancelLabel]
   * @param {boolean} [opts.danger]
   * @param {boolean} [opts.wide]
   * @param {(data: Record<string,string>, form: HTMLFormElement) => Promise<void>|void} opts.onSubmit
   * @returns {HTMLFormElement}
   */
  NL.openModal = ({ title, desc = '', body = '', submitLabel = 'Guardar', cancelLabel = 'Cancelar', danger = false, wide = false, onSubmit }) => {
    const opener = document.activeElement;
    NL.closeModal();
    modalReturnFocus = opener;
    modalAbort = new AbortController();
    const signal = modalAbort.signal;
    const root = $('#modalRoot');
    const titleId = `modal-title-${++modalSeq}`;
    root.innerHTML = `
      <div class="modal-backdrop">
        <form class="modal ${wide ? 'modal-wide' : ''}" autocomplete="off" role="dialog" aria-modal="true" aria-labelledby="${titleId}">
          <div class="modal-head">
            <div><h3 id="${titleId}">${NL.esc(title)}</h3>${desc ? `<p>${NL.esc(desc)}</p>` : ''}</div>
            <button type="button" class="modal-close" data-modal-close aria-label="Cerrar">×</button>
          </div>
          <div class="modal-body">${body}<p class="err-text modal-error" data-modal-error></p></div>
          <div class="modal-foot">
            <button type="button" class="btn btn-ghost" data-modal-close>${NL.esc(cancelLabel)}</button>
            <button type="submit" class="btn ${danger ? 'btn-danger' : 'btn-primary'}" data-modal-submit>${NL.esc(submitLabel)}</button>
          </div>
        </form>
      </div>`;

    const form = $('.modal', root);
    const errorEl = $('[data-modal-error]', root);
    const submitBtn = $('[data-modal-submit]', root);
    $('.modal-backdrop', root).addEventListener('mousedown', (e) => {
      if (e.target === e.currentTarget) NL.closeModal();
    }, { signal });
    $$('[data-modal-close]', root).forEach((btn) => btn.addEventListener('click', NL.closeModal, { signal }));
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        NL.closeModal();
        return;
      }
      if (e.key === 'Tab') {
        // Retén el foco dentro del modal mientras está abierto.
        const focusables = $$('button, input, select, textarea, a[href]', form)
          .filter((el) => !el.disabled && el.offsetParent !== null);
        if (!focusables.length) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    }, { signal });

    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      errorEl.textContent = '';
      submitBtn.disabled = true;
      const data = Object.fromEntries(new FormData(form).entries());
      try {
        await onSubmit(data, form);
        NL.closeModal();
      } catch (err) {
        errorEl.textContent = err.message || String(err);
        submitBtn.disabled = false;
      }
    }, { signal });

    setTimeout(() => {
      const first = form.querySelector('input:not([type=checkbox]):not([type=hidden]), select, textarea');
      if (first) first.focus();
    }, 40);
    return form;
  };

  /* ---------------- ISOs: desplegables ---------------- */

  /**
   * Agrupa las ISOs disponibles sin duplicados: primero las recientes y luego
   * las del directorio configurado. Devuelve también el error de listado.
   */
  NL.isoEntries = () => {
    const listing = state.isos || {};
    const seen = new Set();
    const recent = [];
    const dir = [];
    for (const item of listing.recent || []) {
      if (item && item.path && !seen.has(item.path)) {
        seen.add(item.path);
        recent.push(item);
      }
    }
    for (const item of listing.isos || []) {
      if (item && item.path && !seen.has(item.path)) {
        seen.add(item.path);
        dir.push(item);
      }
    }
    return { recent, dir, error: listing.error || null, iso_dir: listing.iso_dir || null };
  };

  /** HTML de `<option>`/`<optgroup>` para elegir ISO, con `selected` marcada. */
  NL.isoOptions = (selected) => {
    const { recent, dir } = NL.isoEntries();
    const esc = NL.esc;
    const current = selected || '';
    let html = '<option value="">— Sin ISO (arranque desde disco) —</option>';
    const has = (list) => list.some((i) => i.path === current);
    const extra = current && !has(recent) && !has(dir) ? [{ name: `${NL.baseName(current)} (actual)`, path: current }] : [];
    const group = (label, list) => {
      if (!list.length) return '';
      return `<optgroup label="${esc(label)}">${list.map((i) => `<option value="${esc(i.path)}" ${i.path === current ? 'selected' : ''}>${esc(i.name)}${i.exists === false ? ' (no encontrada)' : ''}</option>`).join('')}</optgroup>`;
    };
    html += group('ISO actual', extra) + group('Recientes', recent) + group('Directorio de ISOs', dir);
    return html;
  };

  /** Imágenes qcow2 del directorio configurado (p. ej. Alpine Cloud tiny). */
  NL.imageEntries = () => (state.isos?.images || []);

  /** HTML de `<option>` de un `<datalist>` con las imágenes qcow2 conocidas. */
  NL.imageDatalistHtml = () => NL.imageEntries()
    .map((i) => `<option value="${NL.esc(i.path)}" label="${NL.esc(`${i.name} · qcow2 · ${NL.fmtBytes(i.size)}`)}"></option>`)
    .join('');

  /** Vuelca las imágenes qcow2 en todos los `#imageDatalist` presentes. */
  NL.renderImageDatalist = () => {
    const html = NL.imageDatalistHtml();
    document.querySelectorAll('#imageDatalist').forEach((dl) => { dl.innerHTML = html; });
  };

  /** HTML de `<option>` de un `<datalist>` con las ISOs conocidas y su origen. */
  NL.isoDatalistHtml = () => {
    const { recent, dir } = NL.isoEntries();
    const seen = new Set();
    const opts = [];
    const add = (list, tag) => {
      for (const item of list) {
        if (!item || !item.path || seen.has(item.path)) continue;
        seen.add(item.path);
        opts.push(`<option value="${NL.esc(item.path)}" label="${NL.esc(`${item.name} · ${tag}`)}"></option>`);
      }
    };
    add(recent, 'reciente');
    add(dir, 'directorio');
    return opts.join('');
  };

  /** Vuelca las ISOs conocidas en `#isoDatalist`. */
  NL.renderIsoDatalist = () => {
    const dl = $('#isoDatalist');
    if (dl) dl.innerHTML = NL.isoDatalistHtml();
  };

  /* ---------------- Red: telemetría de interfaces ---------------- */

  /** Interfaz del netns del laboratorio por nombre (o `null`). */
  NL.findIface = (name) =>
    (state.data?.interfaces || []).find((i) => i.name === name) || null;

  /**
   * Junta direcciones IP de puertos/interfaces sin duplicados y omitiendo
   * IPv6 link-local (`fe80::`) para que no tapen las IPv4.
   */
  NL.displayAddresses = (...lists) => {
    const out = [];
    const add = (value) => {
      const s = String(value || '').trim();
      if (!s || /^fe80:/i.test(s) || out.includes(s)) return;
      out.push(s);
    };
    for (const list of lists) {
      if (!list) continue;
      if (Array.isArray(list)) list.forEach(add);
      else add(list);
    }
    return out;
  };
})();

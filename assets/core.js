/* NetLab Workstation — núcleo del frontend (utilidades, estado, API y modales) */
(() => {
  'use strict';

  const NL = (window.NL = window.NL || {});
  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
  const enc = encodeURIComponent;
  const TOKEN = document.querySelector('meta[name="netlab-token"]')?.content || '';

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
    vb: { x: 0, y: 0, w: 820, h: 670 },
    settings: { iso_dir: null },
    isos: { iso_dir: null, isos: [], recent: [], error: null },
    topoSnaps: [],
    snapshots: { vm: null, list: [], loading: false, error: null },
    term: { lab: null, host: null, serial: null },
  });

  NL.$ = $;
  NL.$$ = $$;
  NL.enc = enc;
  NL.TOKEN = TOKEN;
  NL.BASE_VB = { x: 0, y: 0, w: 820, h: 670 };

  NL.esc = (value) =>
    String(value ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');

  NL.truncate = (text, max) => {
    const s = String(text ?? '');
    return s.length > max ? `${s.slice(0, max - 1)}…` : s;
  };

  NL.fmtTime = (ts) => {
    if (!ts) return '—';
    try {
      return new Date(ts * 1000).toLocaleTimeString('es-ES', { hour12: false });
    } catch {
      return String(ts);
    }
  };

  NL.fmtBytes = (n) => {
    const v = Number(n) || 0;
    if (v < 1024) return `${v} B`;
    if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KiB`;
    if (v < 1024 * 1024 * 1024) return `${(v / (1024 * 1024)).toFixed(1)} MiB`;
    return `${(v / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
  };

  NL.baseName = (path) => {
    if (!path) return '—';
    const clean = String(path).replace(/\/+$/, '');
    return clean.split('/').pop() || clean;
  };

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
  NL.handleExpiredSession = (message) => {
    if (reloading) return;
    reloading = true;
    toast('Sesión expirada', 'err', message || 'Recargando para renovar el token');
    setTimeout(() => location.reload(), 900);
  };

  NL.toast = (title, kind = 'ok', detail = '') => {
    const root = $('#toastRoot');
    if (!root) return;
    const el = document.createElement('div');
    el.className = `toast ${kind}`;
    el.innerHTML = `<span class="t-mark">${kind === 'ok' ? '✓' : '!'}</span><div class="t-text"><strong>${NL.esc(title)}</strong>${detail ? `<span>${NL.esc(detail)}</span>` : ''}</div>`;
    root.appendChild(el);
    setTimeout(() => {
      el.style.transition = 'opacity .2s ease, transform .2s ease';
      el.style.opacity = '0';
      el.style.transform = 'translateY(4px)';
      setTimeout(() => el.remove(), 220);
    }, 4600);
  };

  /* ---------------- modal genérico ---------------- */

  let modalAbort = null;

  NL.closeModal = () => {
    if (modalAbort) {
      modalAbort.abort();
      modalAbort = null;
    }
    const root = $('#modalRoot');
    if (root) root.innerHTML = '';
  };

  NL.openModal = ({ title, desc = '', body = '', submitLabel = 'Guardar', cancelLabel = 'Cancelar', danger = false, wide = false, onSubmit }) => {
    NL.closeModal();
    modalAbort = new AbortController();
    const signal = modalAbort.signal;
    const root = $('#modalRoot');
    root.innerHTML = `
      <div class="modal-backdrop">
        <form class="modal ${wide ? 'modal-wide' : ''}" autocomplete="off">
          <div class="modal-head">
            <div><h3>${NL.esc(title)}</h3>${desc ? `<p>${NL.esc(desc)}</p>` : ''}</div>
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
      if (e.key === 'Escape') NL.closeModal();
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

  NL.renderIsoDatalist = () => {
    const dl = $('#isoDatalist');
    if (dl) dl.innerHTML = NL.isoDatalistHtml();
  };
})();

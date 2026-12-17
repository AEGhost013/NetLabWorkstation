/**
 * NetLab Workstation — vista «Plugins»: plugins de integración descubiertos
 * por el backend, selector de objetivo, lanzamiento de acciones y lista de
 * ejecuciones del laboratorio actual con sondeo periódico (1,2 s) mientras la
 * vista está activa.
 */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, esc, state, api, enc } = NL;

  // `state.plugins` se define en core.js: { list, dirs, jobs, error, timer }.

  const targetSelector = (id) =>
    `[data-plugin-target="${window.CSS && CSS.escape ? CSS.escape(id) : id}"]`;
  const KIND_LABEL = { lab: 'Laboratorio', interface: 'Interfaz', bridge: 'Bridge', vm: 'VM' };
  const JOB_STATE = {
    running: ['running', 'en ejecución'],
    succeeded: ['up', 'correcto'],
    failed: ['error', 'fallido'],
    timeout: ['error', 'tiempo agotado'],
    cancelled: ['stopped', 'cancelado'],
  };

  /** Opciones de objetivo válidas para `plugin` según el laboratorio actual. */
  function targetOptions(plugin) {
    const targets = new Set(plugin.targets || ['lab']);
    const opts = [];
    if (targets.has('lab')) {
      opts.push({ value: 'lab|', label: 'Laboratorio completo (any)' });
    }
    const data = state.data;
    if (data && targets.has('interface')) {
      for (const i of data.interfaces || []) {
        opts.push({ value: `interface|${i.name}`, label: `Interfaz · ${i.name} (${i.kind})` });
      }
    }
    if (data && targets.has('bridge')) {
      for (const b of data.bridges || []) {
        opts.push({ value: `bridge|${b.name}`, label: `Bridge · ${b.name}` });
      }
    }
    if (data && targets.has('vm')) {
      for (const vm of data.vms || []) {
        const tap = (vm.nics && vm.nics[0] && vm.nics[0].tap) || vm.tap || 'sin tap';
        opts.push({ value: `vm|${vm.name}`, label: `VM · ${vm.name} → ${tap}` });
      }
    }
    return opts;
  }

  /** HTML de las opciones de objetivo de `plugin`. */
  function optionsHtml(plugin) {
    return targetOptions(plugin)
      .map((o) => `<option value="${esc(o.value)}">${esc(o.label)}</option>`)
      .join('');
  }

  /** Pinta las tarjetas de plugins con requisitos, problemas y acciones. */
  function renderPlugins() {
    const box = $('#pluginList');
    if (!box) return;
    const { list, dirs, error } = state.plugins;
    if (error) {
      box.innerHTML = `<p class="plugin-empty err-text">No se pudieron cargar los plugins: ${esc(error)}</p>`;
      return;
    }
    if (!list.length) {
      const where = (dirs && dirs[0]) || '~/.netlab-workstation/plugins';
      box.innerHTML = `<p class="plugin-empty">No hay plugins instalados. Coloca un directorio con <code>plugin.json</code> y un ejecutable en <code>${esc(where)}</code> o en <code>plugins/</code> del proyecto.</p>`;
      return;
    }
    box.innerHTML = list.map((p) => {
      const reqs = (p.requirements || []).map((r) =>
        `<span class="plugin-req ${r.found ? 'ok' : 'miss'}">${r.found ? '✓' : '✕'} ${esc(r.name)}</span>`).join('');
      const problems = (p.problems || []).map((x) =>
        `<div class="plugin-problem">✕ ${esc(x)}</div>`).join('');
      const actions = (p.actions || []).map((a) =>
        `<button type="button" class="btn btn-primary btn-sm" data-plugin-action="${esc(a.id)}" data-plugin="${esc(p.id)}"
           title="${esc(a.description || '')}" ${p.available ? '' : 'disabled'}>${esc(a.label)}</button>`).join('');
      return `<article class="plugin-card ${p.available ? '' : 'broken'}" data-plugin-card="${esc(p.id)}">
        <div class="plugin-main">
          <div class="plugin-head">
            <strong>${esc(p.name)}</strong>
            <span class="tag">${esc(p.id)}${p.version ? ` · ${esc(p.version)}` : ''}</span>
            <span class="badge ${p.available ? 'up' : 'error'}">${p.available ? 'disponible' : 'no disponible'}</span>
          </div>
          <p class="plugin-desc">${esc(p.description || 'Sin descripción.')}</p>
          <div class="plugin-meta">${reqs}${problems}</div>
        </div>
        <div class="plugin-run">
          <label class="field">Objetivo
            <select data-plugin-target="${esc(p.id)}" aria-label="Objetivo de ${esc(p.name)}">${optionsHtml(p)}</select>
          </label>
          <div class="plugin-actions">${actions || '<span class="form-hint">El plugin no declara acciones.</span>'}</div>
        </div>
      </article>`;
    }).join('');
  }

  /**
   * Refresca las opciones de objetivo cuando cambia la topología del laboratorio,
   * conservando la elección del usuario si sigue existiendo. Evita reescribir
   * el `<select>` si el HTML generado no ha cambiado.
   */
  NL.syncPluginTargets = () => {
    for (const p of state.plugins.list || []) {
      const sel = document.querySelector(targetSelector(p.id));
      if (!sel) continue;
      const html = optionsHtml(p);
      if (sel.dataset.options === html) continue;
      const prev = sel.value;
      sel.innerHTML = html;
      sel.dataset.options = html;
      if (Array.from(sel.options).some((o) => o.value === prev)) sel.value = prev;
    }
  };

  /** Pinta las ejecuciones de plugins del laboratorio (salida combinada, estado y Cancelar). */
  NL.renderPluginJobs = () => {
    const box = $('#pluginJobs');
    if (!box) return;
    const jobs = state.plugins.jobs || [];
    if (!jobs.length) {
      box.innerHTML = '<p class="plugin-empty">Sin ejecuciones todavía en este laboratorio.</p>';
      return;
    }
    box.innerHTML = jobs.map((job) => {
      const [cls, label] = JOB_STATE[job.state] || ['stopped', job.state];
      const target = job.target_kind === 'lab'
        ? 'laboratorio completo'
        : `${KIND_LABEL[job.target_kind] || job.target_kind} ${job.target_name}`;
      const when = NL.fmtTime(Math.floor((job.started_at || 0) / 1000));
      const dur = job.duration_ms != null ? `${(job.duration_ms / 1000).toFixed(1)} s` : '—';
      const out = [job.stdout, job.stderr].filter((s) => s && s.length).join('\n');
      const shown = out ? esc(NL.truncate(out, 12000)) + (job.truncated || out.length > 12000 ? '\n… salida truncada' : '') : '';
      return `<article class="plugin-job" data-job="${esc(job.id)}">
        <header class="plugin-job-head">
          <div class="plugin-job-title">
            <strong>${esc(job.plugin_id)} · ${esc(job.action)}</strong>
            <span class="muted">${esc(target)} · ${esc(when)} · ${esc(dur)}${job.exit_code != null ? ` · código ${job.exit_code}` : ''}</span>
          </div>
          <div class="plugin-job-side">
            <span class="badge ${cls}">${esc(label)}</span>
            ${job.state === 'running' ? `<button type="button" class="btn btn-ghost btn-sm" data-plugin-cancel="${esc(job.id)}">Cancelar</button>` : ''}
          </div>
        </header>
        ${job.error ? `<div class="plugin-job-error">${esc(job.error)}</div>` : ''}
        ${shown ? `<pre class="plugin-output">${shown}</pre>` : (job.state === 'running' ? '<p class="plugin-wait">Esperando salida…</p>' : '')}
      </article>`;
    }).join('');
  };

  /** Consulta `GET /api/plugins/jobs?lab_id=` y repinta la lista; ignora respuestas de otro lab. */
  NL.refreshPluginJobs = async () => {
    const id = state.currentLabId;
    if (!id) {
      state.plugins.jobs = [];
      NL.renderPluginJobs();
      return;
    }
    try {
      const res = await api(`/api/plugins/jobs?lab_id=${enc(id)}`);
      if (state.currentLabId !== id) return;
      state.plugins.jobs = res.jobs || [];
    } catch (err) {
      if (state.currentLabId === id && state.view === 'plugins') {
        NL.toast('No se pudieron leer las ejecuciones', 'err', err.message);
      }
    }
    NL.renderPluginJobs();
  };

  /** Carga plugins y ejecuciones del laboratorio actual y pinta la vista. */
  NL.loadPlugins = async () => {
    try {
      const res = await api('/api/plugins');
      state.plugins.list = res.plugins || [];
      state.plugins.dirs = res.dirs || [];
      state.plugins.error = null;
    } catch (err) {
      state.plugins.error = err.message;
    }
    renderPlugins();
    NL.syncPluginTargets();
    await NL.refreshPluginJobs();
  };

  /** Arranca el sondeo de ejecuciones (idempotente; solo consulta si la vista está visible). */
  NL.startPluginPolling = () => {
    if (state.plugins.timer) return;
    state.plugins.timer = setInterval(() => {
      if (state.view === 'plugins' && !document.hidden) NL.refreshPluginJobs();
    }, 1200);
  };

  /** Detiene el sondeo de ejecuciones si estaba activo. */
  NL.stopPluginPolling = () => {
    if (state.plugins.timer) {
      clearInterval(state.plugins.timer);
      state.plugins.timer = null;
    }
  };

  /** Limpia el estado de plugins al cambiar o cerrar el laboratorio. */
  NL.resetPluginView = () => {
    NL.stopPluginPolling();
    state.plugins.jobs = [];
    NL.renderPluginJobs();
  };

  /** Lanza `action` del plugin con el objetivo seleccionado y refresca las ejecuciones. */
  function runPlugin(pluginId, action, btn) {
    if (!state.currentLabId) {
      NL.toast('Selecciona un laboratorio', 'err');
      return;
    }
    const sel = document.querySelector(targetSelector(pluginId));
    let target = { kind: 'lab', name: '' };
    if (sel && sel.value) {
      const cut = sel.value.indexOf('|');
      target = { kind: sel.value.slice(0, cut), name: sel.value.slice(cut + 1) };
    }
    btn.disabled = true;
    (async () => {
      try {
        const job = await api(`/api/plugins/${enc(pluginId)}/run`, {
          method: 'POST',
          body: { action, lab_id: state.currentLabId, target },
        });
        NL.toast('Plugin lanzado', 'ok', `${pluginId} · ${action} · ${job.state === 'running' ? 'en ejecución' : job.state}`);
        await NL.refreshPluginJobs();
        NL.startPluginPolling();
      } catch (err) {
        NL.toast('No se pudo lanzar el plugin', 'err', err.message);
      } finally {
        if (btn.isConnected) btn.disabled = false;
      }
    })();
  }
  NL.runPlugin = runPlugin;

  /** Solicita cancelar una ejecución en curso (SIGTERM → SIGKILL en el backend). */
  NL.cancelPluginJob = async (jobId, btn) => {
    if (btn) btn.disabled = true;
    try {
      const job = await api(`/api/plugins/jobs/${enc(jobId)}/cancel`, { method: 'POST', body: {} });
      NL.toast('Cancelación solicitada', 'ok', job.state === 'running' ? 'terminando el grupo de procesos…' : `estado: ${job.state}`);
    } catch (err) {
      NL.toast('No se pudo cancelar la ejecución', 'err', err.message);
    }
    await NL.refreshPluginJobs();
  };
})();

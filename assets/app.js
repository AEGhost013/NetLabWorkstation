/**
 * NetLab Workstation — orquestación de la interfaz: carga de laboratorios,
 * selección, sondeo periódico, cambio de vistas, manejadores de topología y
 * arranque (`init`).
 */
/* NetLab Workstation — orquestación de la interfaz */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, $$, esc, state, api, enc } = NL;

  /** Título de cabecera para cada vista (clave = `data-view` del menú). */
  const VIEW_TITLES = {
    topology: 'Topología',
    machines: 'Máquinas',
    network: 'Red',
    terminal: 'Terminal',
    audit: 'Auditoría',
    plugins: 'Plugins',
    settings: 'Ajustes',
  };

  /* ---------------- navegación lateral (drawer en móvil) ---------------- */

  /** Abre el menú lateral en pantallas estrechas. */
  function openSidebar() {
    const sidebar = $('#sidebar');
    if (!sidebar) return;
    sidebar.classList.add('open');
    $('#sidebarBackdrop')?.classList.add('open');
    $('#sidebarOpen')?.setAttribute('aria-expanded', 'true');
    document.body.classList.add('drawer-open');
    sidebar.querySelector('.nav-item.active, button')?.focus({ preventScroll: true });
  }

  /** Cierra el menú lateral y devuelve el foco al botón que lo abrió. */
  function closeSidebar({ restoreFocus = false } = {}) {
    const sidebar = $('#sidebar');
    if (!sidebar || !sidebar.classList.contains('open')) return;
    sidebar.classList.remove('open');
    $('#sidebarBackdrop')?.classList.remove('open');
    $('#sidebarOpen')?.setAttribute('aria-expanded', 'false');
    document.body.classList.remove('drawer-open');
    if (restoreFocus) $('#sidebarOpen')?.focus({ preventScroll: true });
  }

  /* ---------------- laboratorios ---------------- */

  /** Pinta la lista lateral de laboratorios y su estado vacío. */
  function renderLabs() {
    const list = $('#labList');
    const empty = $('#labsEmpty');
    if (!list) return;
    if (!state.labs.length) {
      list.innerHTML = '';
      empty.classList.remove('hidden');
      return;
    }
    empty.classList.add('hidden');
    list.innerHTML = state.labs.map((lab) => `
      <li>
        <button class="lab-item ${lab.id === state.currentLabId ? 'active' : ''}" data-lab="${esc(lab.id)}" title="${esc(lab.name)}">
          <span class="lab-dot" style="${lab.alive ? '' : 'background:#64748b;box-shadow:none'}"></span>
          <span class="lab-name">${esc(lab.name)}</span>
          <span class="lab-count">${esc(lab.id)}</span>
        </button>
      </li>`).join('');
  }

  async function refreshLabs() {
    let labs;
    try {
      labs = await api('/api/labs');
    } catch (err) {
      NL.toast('No se pudieron cargar los laboratorios', 'err', err.message);
      return;
    }
    state.labs = labs;
    const current = state.labs.find((l) => l.id === state.currentLabId);
    if (state.currentLabId && !current) {
      resetCurrentLab();
    }
    if (current) state.lab = current;
    renderLabs();
    updateHeader();
  }

  /** Limpia el laboratorio seleccionado, sus paneles y la vista de trabajo. */
  function resetCurrentLab() {
    if (state.currentLabId) NL.closeLabPanels(state.currentLabId);
    NL.resetPluginView();
    state.currentLabId = null;
    state.lab = null;
    state.data = null;
    state.selected = null;
    state.positions = {};
    state.lastOk = 0;
    NL.closeModal();
    showLabView(false);
    updateChip();
    updateHeader();
  }

  /** Alterna entre el estado vacío y el área de trabajo del laboratorio. */
  function showLabView(show) {
    $('#emptyState').classList.toggle('hidden', show);
    $('#labView').classList.toggle('hidden', !show);
  }

  /**
   * Selecciona un laboratorio: cierra paneles del anterior, carga posiciones,
   * muestra la topología, refresca su estado y arranca el sondeo periódico.
   */
  async function selectLab(id) {
    // Los paneles del laboratorio anterior (shell, serial, VNC) se cierran;
    // el shell del host es independiente del laboratorio y se conserva.
    if (state.currentLabId && state.currentLabId !== id) NL.closeLabPanels(state.currentLabId);
    NL.resetPluginView();
    state.currentLabId = id;
    state.lab = state.labs.find((l) => l.id === id) || null;
    state.data = null;
    state.selected = null;
    state.positions = {};
    state.lastOk = 0;
    state.drag = null;
    NL.loadPositions(id);
    NL.closeModal();
    NL.resetView();
    renderLabs();
    showLabView(true);
    updateHeader();
    if (state.view !== 'topology') setView('topology');
    await refreshState(false);
    ensureTimer();
  }

  NL.refreshLabs = refreshLabs;
  NL.selectLab = selectLab;

  /* ---------------- refresco periódico ---------------- */

  /** Arranca (una vez) el intervalo de refresco del estado del laboratorio. */
  function ensureTimer() {
    if (state.timer) return;
    state.timer = setInterval(async () => {
      updateChip();
      if (state.currentLabId && !state.loading && !document.hidden) {
        await refreshState(true);
      }
    }, 2000);
  }

  async function refreshState(quiet = false) {
    const id = state.currentLabId;
    if (!id || state.loading) return;
    state.loading = true;
    const chip = $('#refreshChip');
    if (!quiet) $('#refreshText').textContent = 'actualizando…';
    try {
      const data = await api(`/api/labs/${enc(id)}/state`);
      if (state.currentLabId !== id) return;
      state.data = data;
      state.lastOk = Date.now();
      chip.classList.remove('stale');
      NL.syncVmPanels(data);
      ensureSelection();
      NL.renderStats();
      if (!state.drag) NL.renderTopology();
      NL.renderMachines();
      NL.renderNetwork();
      NL.renderTerminalVms();
      NL.renderAudit();
      if (state.view === 'plugins') NL.syncPluginTargets();
      const active = document.activeElement;
      const typing = active && $('#inspectorBody').contains(active);
      if (!typing) NL.renderInspector();
    } catch (err) {
      if (state.currentLabId !== id) return;
      chip.classList.add('stale');
      if (!quiet) NL.toast('No se pudo leer el laboratorio', 'err', err.message);
    } finally {
      state.loading = false;
      updateChip();
    }
  }
  /**
   * Refresca `GET /api/labs/:id/state`, sincroniza paneles/terminales y
   * repinta la vista activa. Ignora respuestas si el laboratorio cambió.
   * Con `quiet = true` no muestra toast de error (sondeo de fondo).
   */
  NL.refreshState = refreshState;

  /** Descarta la selección si el nodo seleccionado ya no existe. */
  function ensureSelection() {
    const data = state.data;
    const sel = state.selected;
    if (!data || !sel) return;
    let exists = false;
    if (sel.kind === 'vm') {
      const vm = (data.vms || []).find((v) => v.name === sel.name);
      exists = !!vm;
    }
    if (sel.kind === 'bridge') exists = (data.bridges || []).some((b) => b.name === sel.name);
    if (sel.kind === 'iface') exists = (data.interfaces || []).some((i) => i.name === sel.name);
    if (!exists) state.selected = null;
  }

  /** Actualiza el indicador «actualizado hace Ns» y lo marca caducado si > 6 s. */
  function updateChip() {
    const text = $('#refreshText');
    const chip = $('#refreshChip');
    if (!text || !chip) return;
    if (!state.currentLabId || !state.lastOk) {
      text.textContent = 'sin datos';
      chip.classList.remove('stale');
      return;
    }
    const secs = Math.max(0, Math.floor((Date.now() - state.lastOk) / 1000));
    text.textContent = secs <= 1 ? 'actualizado ahora' : `actualizado hace ${secs}s`;
    chip.classList.toggle('stale', secs > 6);
  }

  /** Actualiza título, subtítulo y botones de la cabecera según lab y vista. */
  function updateHeader() {
    $('#pageTitle').textContent = VIEW_TITLES[state.view] || 'Topología';
    const lab = state.lab;
    $('#eyebrow').textContent = lab ? `LABORATORIO AISLADO · ${lab.id}` : 'NETLAB WORKSTATION';
    $('#pageSub').textContent = lab
      ? `${lab.name} · bridges, VMs multi-NIC y enlaces dentro de su propio netns`
      : 'Crea un laboratorio para empezar';
    $('#addVmBtn').disabled = !lab;
  }

  /** Cambia la vista activa, carga sus datos y pinta lo necesario. */
  function setView(view) {
    state.view = view;
    $$('.nav-item').forEach((btn) => {
      const active = btn.dataset.view === view;
      btn.classList.toggle('active', active);
      if (active) btn.setAttribute('aria-current', 'page');
      else btn.removeAttribute('aria-current');
    });
    closeSidebar();
    $$('.view').forEach((el) => el.classList.toggle('hidden', el.id !== `view-${view}`));
    updateHeader();
    if (view === 'topology' && state.data) NL.renderTopology();
    if (view === 'settings' && state.currentLabId) {
      NL.loadSettings();
      NL.loadPreflight();
      NL.renderTopologySnaps();
    }
    if (view === 'terminal') setTimeout(() => { NL.renderTerminalVms(); NL.fitVisibleTerms(); }, 30);
    if (view === 'plugins') {
      NL.loadPlugins();
      NL.startPluginPolling();
    } else {
      NL.stopPluginPolling();
    }
  }

  /* ---------------- acciones ---------------- */

  async function withButton(btn, fn, okTitle, okDetail = '') {
    if (btn) btn.disabled = true;
    try {
      await fn();
      if (okTitle) NL.toast(okTitle, 'ok', okDetail);
      await refreshState(false);
    } catch (err) {
      NL.toast('La acción falló', 'err', err.message);
      if (btn) btn.disabled = false;
      await refreshState(false);
    }
  }

  async function runAction(action, el) {
    const id = state.currentLabId;
    if (!id) return;
    const name = el.dataset.name || '';
    const vmUrl = `/api/labs/${enc(id)}/vms/${enc(name)}`;

    switch (action) {
      case 'vm-start':
        return withButton(el, () => api(`${vmUrl}/start`, { method: 'POST', body: {} }), `${name} iniciada`);
      case 'vm-stop':
        return withButton(el, () => api(`${vmUrl}/stop`, { method: 'POST', body: { force: false } }), `${name} detenida`);
      case 'vm-force-stop':
        return withButton(el, () => api(`${vmUrl}/stop`, { method: 'POST', body: { force: true } }), `${name} detenida (forzado)`);
      case 'vm-delete':
        return NL.confirmDeleteVm(name);
      case 'vm-serial':
        return NL.openSerial(name);
      case 'vm-vnc':
        return NL.openVnc(name);
      case 'vm-snapshots':
        return NL.openSnapshots(name);
      case 'bridge-delete':
        return NL.confirmDeleteBridge(name);
      case 'link-delete':
        return NL.confirmDeleteIface(name);
      case 'new-vm-here':
        return NL.openVmModal(name);
      case 'insp-attach': {
        const nic = Number(el.dataset.nic || 0);
        const select = $(`#inspectorBody .nic-bridge[data-nic="${nic}"]`);
        const bridge = select ? select.value : '';
        if (!bridge) {
          NL.toast('Elige un bridge', 'err');
          return;
        }
        return withButton(el, () => api(`${vmUrl}/attach`, { method: 'POST', body: { bridge, nic } }), `NIC ${nic} de ${name} movida`, `→ ${bridge}`);
      }
      case 'insp-iso': {
        const select = $('#inspIsoSelect');
        const iso = select ? select.value : '';
        return withButton(
          el,
          async () => {
            await api(`${vmUrl}/iso`, { method: 'POST', body: { iso: iso || null } });
            await NL.refreshIsos();
          },
          iso ? 'ISO actualizada' : 'ISO retirada',
          iso ? NL.baseName(iso) : name
        );
      }
      case 'snap-restore': {
        const snap = el.dataset.snap;
        const vm = el.dataset.vm;
        el.disabled = true;
        try {
          await api(`/api/labs/${enc(id)}/vms/${enc(vm)}/snapshots/${enc(snap)}/restore`, { method: 'POST', body: {} });
          NL.toast('Instantánea restaurada', 'ok', `${vm} · ${snap}`);
        } catch (err) {
          NL.toast('No se pudo restaurar', 'err', err.message);
        }
        await NL.loadSnapshotList(vm);
        await refreshState(true);
        return;
      }
      case 'snap-delete': {
        const snap = el.dataset.snap;
        const vm = el.dataset.vm;
        el.disabled = true;
        try {
          await api(`/api/labs/${enc(id)}/vms/${enc(vm)}/snapshots/${enc(snap)}`, { method: 'DELETE' });
          NL.toast('Instantánea borrada', 'ok', `${vm} · ${snap}`);
        } catch (err) {
          NL.toast('No se pudo borrar', 'err', err.message);
        }
        await NL.loadSnapshotList(vm);
        await refreshState(true);
        return;
      }
      case 'topo-restore': {
        el.disabled = true;
        try {
          const res = await api(`/api/labs/${enc(id)}/topology-snapshots/${enc(name)}/restore`, { method: 'POST', body: {} });
          NL.toast('Topología restaurada en un laboratorio nuevo', 'ok', res.lab.name);
          await refreshLabs();
          await selectLab(res.lab.id);
          setView('topology');
          if (res.warnings && res.warnings.length) {
            NL.toast('Avisos al restaurar', 'err', res.warnings.join(' · '));
          }
        } catch (err) {
          NL.toast('No se pudo restaurar la topología', 'err', err.message);
          el.disabled = false;
        }
        return;
      }
      default:
        return;
    }
  }

  /* ---------------- topología: selección, pan y zoom ---------------- */

  /** Enlaza pan/zoom, arrastre de nodos y clic en la topología SVG. */
  function bindTopology() {
    const svg = $('#topology');
    const wrap = $('#canvasWrap');
    if (!svg || !wrap) return;

    const pointOf = (e) => {
      const pt = svg.createSVGPoint();
      pt.x = e.clientX;
      pt.y = e.clientY;
      const ctm = svg.getScreenCTM();
      if (!ctm) return { x: 0, y: 0 };
      const loc = pt.matrixTransform(ctm.inverse());
      return { x: loc.x, y: loc.y };
    };

    const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

    svg.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      const nodeEl = e.target.closest('.topo-node');
      state.drag = {
        mode: nodeEl ? 'node' : 'pan',
        startX: e.clientX,
        startY: e.clientY,
        vb: { ...state.vb },
        loc: pointOf(e),
        node: nodeEl
          ? {
              kind: nodeEl.dataset.kind,
              name: nodeEl.dataset.name,
              x: Number(nodeEl.dataset.x) || NL.BASE_VB.w / 2,
              y: Number(nodeEl.dataset.y) || NL.BASE_VB.h / 2,
            }
          : null,
        moved: false,
        raf: 0,
      };
      try { svg.setPointerCapture(e.pointerId); } catch { /* */ }
    });

    svg.addEventListener('pointermove', (e) => {
      const d = state.drag;
      if (!d) return;
      const dxPx = e.clientX - d.startX;
      const dyPx = e.clientY - d.startY;
      if (!d.moved && Math.hypot(dxPx, dyPx) < 4) return;
      d.moved = true;

      if (d.mode === 'node' && d.node) {
        const loc = pointOf(e);
        const W = NL.BASE_VB.w;
        const H = NL.BASE_VB.h;
        const x = clamp(d.node.x + (loc.x - d.loc.x), 72, W - 72);
        const y = clamp(d.node.y + (loc.y - d.loc.y), 42, H - 42);
        state.positions[`${d.node.kind}:${d.node.name}`] = { x, y };
        svg.classList.add('dragging-node');
        cancelAnimationFrame(d.raf);
        d.raf = requestAnimationFrame(() => NL.renderTopology());
        return;
      }

      const rect = svg.getBoundingClientRect();
      if (!rect.width || !rect.height) return;
      const scale = Math.max(state.vb.w / rect.width, state.vb.h / rect.height);
      state.vb.x = d.vb.x - dxPx * scale;
      state.vb.y = d.vb.y - dyPx * scale;
      NL.applyViewBox();
    });

    const finishDrag = (e) => {
      const d = state.drag;
      if (!d) return;
      state.drag = null;
      cancelAnimationFrame(d.raf);
      svg.classList.remove('dragging-node');
      try { svg.releasePointerCapture(e.pointerId); } catch { /* */ }
      if (d.mode === 'node' && d.node) {
        if (d.moved) {
          NL.savePositions();
        } else {
          NL.selectNode(d.node.kind, d.node.name);
        }
      }
    };
    svg.addEventListener('pointerup', finishDrag);
    svg.addEventListener('pointercancel', () => {
      const d = state.drag;
      if (d) cancelAnimationFrame(d.raf);
      state.drag = null;
      svg.classList.remove('dragging-node');
    });

    wrap.addEventListener('wheel', (e) => {
      e.preventDefault();
      const rect = svg.getBoundingClientRect();
      if (!rect.width || !rect.height) return;
      const vb = state.vb;
      const px = vb.x + ((e.clientX - rect.left) / rect.width) * vb.w;
      const py = vb.y + ((e.clientY - rect.top) / rect.height) * vb.h;
      NL.zoomBy(e.deltaY > 0 ? 1.12 : 0.89, px, py);
    }, { passive: false });

    $('#zoomInBtn').addEventListener('click', () => NL.zoomBy(0.82));
    $('#zoomOutBtn').addEventListener('click', () => NL.zoomBy(1.22));
    $('#zoomFitBtn').addEventListener('click', () => NL.resetView());
    const resetLayout = $('#resetLayoutBtn');
    if (resetLayout) {
      resetLayout.addEventListener('click', () => {
        NL.clearPositions();
        NL.toast('Disposición restablecida', 'ok', 'Los nodos vuelven a su posición automática');
      });
    }
  }

  /* ---------------- exportar / importar / ajustes / red ---------------- */

  async function exportLab() {
    if (!state.currentLabId) return;
    try {
      const res = await fetch(`/api/labs/${enc(state.currentLabId)}/export`, { headers: { 'x-netlab-token': NL.TOKEN } });
      if (!res.ok) throw new Error((await res.text()) || `HTTP ${res.status}`);
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `netlab-${state.currentLabId}.json`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1500);
      NL.toast('Laboratorio exportado', 'ok', `${NL.baseName(state.lab?.name)} · ${state.currentLabId}.json`);
    } catch (err) {
      NL.toast('No se pudo exportar', 'err', err.message);
    }
  }

  async function importLabFile(file) {
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text());
      const config = parsed && parsed.config ? parsed.config : parsed;
      if (!config || !Array.isArray(config.vms)) throw new Error('El JSON no contiene una topología NetLab válida');
      const base = parsed && typeof parsed.name === 'string' && parsed.name.trim() ? parsed.name.trim() : 'Laboratorio importado';
      const name = NL.truncate(`${base} (importado)`, 48);
      const res = await api('/api/labs/import', { method: 'POST', body: { name, config } });
      NL.toast('Laboratorio importado', 'ok', res.lab.name);
      if (res.warnings && res.warnings.length) {
        NL.toast('Avisos de importación', 'err', res.warnings.join(' · '));
      }
      await refreshLabs();
      await selectLab(res.lab.id);
    } catch (err) {
      NL.toast('No se pudo importar', 'err', err.message);
    }
  }

  async function saveSettings(clear = false) {
    const input = $('#isoDirInput');
    const isoDir = clear ? null : input.value.trim();
    try {
      const res = await api('/api/settings', { method: 'POST', body: { iso_dir: isoDir } });
      input.value = res.iso_dir || '';
      NL.toast(isoDir ? 'Directorio de ISOs guardado' : 'Directorio de ISOs retirado', 'ok', res.iso_dir || '');
      await NL.refreshIsos();
    } catch (err) {
      NL.toast('No se pudo guardar el ajuste', 'err', err.message);
    }
  }

  async function createVeth() {
    const a = $('#vethA').value.trim();
    const b = $('#vethB').value.trim();
    if (!a || !b) {
      NL.toast('Indica los dos extremos del veth', 'err');
      return;
    }
    if (a === b) {
      NL.toast('Los extremos deben ser distintos', 'err');
      return;
    }
    try {
      await api(`/api/labs/${enc(state.currentLabId)}/links`, { method: 'POST', body: { name: a, peer: b } });
      $('#vethA').value = '';
      $('#vethB').value = '';
      NL.toast('Enlace veth creado', 'ok', `${a} ↔ ${b}`);
      await refreshState(false);
    } catch (err) {
      NL.toast('No se pudo crear el veth', 'err', err.message);
    }
  }

  async function createVlan() {
    const parent = $('#vlanParent').value.trim();
    const id = Number($('#vlanId').value);
    if (!parent || !Number.isInteger(id) || id < 1 || id > 4094) {
      NL.toast('Indica interfaz padre y VLAN ID (1–4094)', 'err');
      return;
    }
    try {
      const res = await api(`/api/labs/${enc(state.currentLabId)}/vlans`, { method: 'POST', body: { parent, id, name: null } });
      $('#vlanId').value = '';
      NL.toast('VLAN creada', 'ok', res.name || `${parent}.${id}`);
      await refreshState(false);
    } catch (err) {
      NL.toast('No se pudo crear la VLAN', 'err', err.message);
    }
  }

  async function createUplink() {
    const btn = $('#uplinkBtn');
    const nat = $('#uplinkNat').checked;
    const hostIf = $('#uplinkHostIf').value.trim() || 'nluplink0';
    btn.disabled = true;
    try {
      const res = await api(`/api/labs/${enc(state.currentLabId)}/uplink`, { method: 'POST', body: { nat, host_if: hostIf } });
      NL.toast('Uplink autorizado', 'ok', res.detail || hostIf);
      await refreshState(false);
    } catch (err) {
      NL.toast('Uplink no autorizado o falló', 'err', err.message);
    } finally {
      btn.disabled = false;
    }
  }

  /* ---------------- cableado ---------------- */

  /** Enlaza botones, formularios y delegación global de clics; arranque de la UI. */
  function bindStatic() {
    $('#sidebarOpen')?.addEventListener('click', openSidebar);
    $('#sidebarClose')?.addEventListener('click', () => closeSidebar({ restoreFocus: true }));
    $('#sidebarBackdrop')?.addEventListener('click', () => closeSidebar({ restoreFocus: true }));
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') closeSidebar({ restoreFocus: true });
    });
    // El menú lateral se cierra al elegir un laboratorio en móvil.
    $('#labList')?.addEventListener('click', () => closeSidebar());
    $('#newLabBtn').addEventListener('click', () => NL.openNewLabModal());
    $('#emptyCreateBtn').addEventListener('click', () => NL.openNewLabModal());
    $('#refreshBtn').addEventListener('click', async () => {
      await refreshLabs();
      if (state.currentLabId) await refreshState(false);
    });
    ['addVmBtn', 'canvasCreateVm', 'machinesAddVm'].forEach((id) => {
      const btn = $(`#${id}`);
      if (btn) btn.addEventListener('click', () => NL.openVmModal());
    });
    $('#networkAddBridge').addEventListener('click', () => NL.openBridgeModal());
    $('#createVethBtn').addEventListener('click', createVeth);
    $('#createVlanBtn').addEventListener('click', createVlan);
    $('#uplinkBtn').addEventListener('click', createUplink);
    const pluginsRefreshBtn = $('#pluginsRefreshBtn');
    if (pluginsRefreshBtn) pluginsRefreshBtn.addEventListener('click', () => NL.loadPlugins());

    $('#preflightBtn').addEventListener('click', () => NL.loadPreflight());
    $('#isoDirSaveBtn').addEventListener('click', () => saveSettings(false));
    $('#isoDirClearBtn').addEventListener('click', () => saveSettings(true));
    $('#isoDirInput').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        saveSettings(false);
      }
    });
    $('#exportLabBtn').addEventListener('click', exportLab);
    $('#importLabInput').addEventListener('change', async (e) => {
      const file = e.target.files && e.target.files[0];
      e.target.value = '';
      await importLabFile(file);
    });
    $('#saveTopoSnapBtn').addEventListener('click', async () => {
      const input = $('#topoSnapName');
      const name = input.value.trim();
      if (!name) {
        NL.toast('Indica un nombre para la instantánea', 'err');
        return;
      }
      try {
        await api(`/api/labs/${enc(state.currentLabId)}/topology-snapshots`, { method: 'POST', body: { name } });
        input.value = '';
        NL.toast('Topología guardada', 'ok', name);
        await NL.renderTopologySnaps();
      } catch (err) {
        NL.toast('No se pudo guardar la topología', 'err', err.message);
      }
    });
    $('#deleteLabBtn').addEventListener('click', () => {
      const lab = state.lab;
      if (!lab) return;
      NL.openModal({
        title: `Eliminar laboratorio ${lab.name}`,
        desc: 'Se detendrán todas las VMs y se borrarán el netns, los bridges, los taps, los discos qcow2 y el posible uplink autorizado.',
        body: `<p class="form-hint">Esta acción no se puede deshacer. El id del laboratorio es <code>${esc(lab.id)}</code>.</p>`,
        submitLabel: 'Eliminar laboratorio',
        danger: true,
        onSubmit: async () => {
          await api(`/api/labs/${enc(lab.id)}`, { method: 'DELETE' });
          NL.clearPositions(lab.id);
          NL.toast('Laboratorio eliminado', 'ok', lab.name);
          resetCurrentLab();
          await refreshLabs();
        },
      });
    });

    $$('.nav-item').forEach((btn) => btn.addEventListener('click', () => {
      if (!state.currentLabId) {
        NL.toast('Selecciona o crea un laboratorio', 'err');
        return;
      }
      setView(btn.dataset.view);
    }));

    // Delegación global: nodos de topología, acciones de tablas/inspector y snapshots.
    document.addEventListener('click', async (e) => {
      const labBtn = e.target.closest('#labList [data-lab]');
      if (labBtn) {
        if (labBtn.dataset.lab !== state.currentLabId) await selectLab(labBtn.dataset.lab);
        return;
      }
      const pluginAction = e.target.closest('[data-plugin-action]');
      if (pluginAction && !pluginAction.disabled) {
        e.preventDefault();
        NL.runPlugin(pluginAction.dataset.plugin, pluginAction.dataset.pluginAction, pluginAction);
        return;
      }
      const pluginCancel = e.target.closest('[data-plugin-cancel]');
      if (pluginCancel && !pluginCancel.disabled) {
        e.preventDefault();
        await NL.cancelPluginJob(pluginCancel.dataset.pluginCancel, pluginCancel);
        return;
      }
      const actionEl = e.target.closest('[data-action]');
      if (actionEl && !actionEl.disabled) {
        e.preventDefault();
        await runAction(actionEl.dataset.action, actionEl);
      }
    });

    document.addEventListener('change', (e) => {
      if (e.target && e.target.id === 'diskUploadInput') {
        const file = e.target.files && e.target.files[0];
        const vm = e.target.dataset.vm;
        e.target.value = '';
        NL.uploadDisk(vm, file);
      }
    });

    window.addEventListener('resize', () => {
      clearTimeout(bindStatic._t);
      bindStatic._t = setTimeout(() => NL.fitVisibleTerms(), 120);
    });
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden && state.currentLabId) refreshState(true);
    });
  }

  async function init() {
    bindStatic();
    bindTopology();
    NL.initTerminals();
    await refreshLabs();
    await NL.refreshIsos();
    ensureTimer();
    updateHeader();
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();

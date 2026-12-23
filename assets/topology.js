/**
 * NetLab Workstation — vista de topología: dibujo SVG de nodos y enlaces,
 * zoom/encuadre, posiciones libres por laboratorio (`localStorage`),
 * estadísticas e inspector del nodo seleccionado.
 */
/* NetLab Workstation — topología SVG, estadísticas e inspector */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, esc, truncate, state } = NL;

  /** Iconos SVG de los nodos de la topología (VM, bridge, interfaz). */
  const ICONS = {
    vm: '<svg viewBox="0 0 20 20" fill="none"><rect x="2" y="3" width="16" height="11" rx="2" stroke="currentColor" stroke-width="1.4"/><path d="M6.5 17h7M10 14v3" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>',
    bridge: '<svg viewBox="0 0 20 20" fill="none"><rect x="2" y="5" width="16" height="10" rx="2" stroke="currentColor" stroke-width="1.4"/><path d="M5 8.5h10M5 11.5h10" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>',
    iface: '<svg viewBox="0 0 20 20" fill="none"><path d="M3 10h14M6 6l-3 4 3 4M14 6l3 4-3 4" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  };
  NL.ICONS = ICONS;

  /** Aplica `state.vb` como `viewBox` del SVG de topología. */
  NL.applyViewBox = () => {
    const svg = $('#topology');
    if (!svg) return;
    const vb = state.vb;
    svg.setAttribute('viewBox', `${vb.x} ${vb.y} ${vb.w} ${vb.h}`);
  };

  /** Zoom multiplicativo `factor` manteniendo fijo el punto (cx, cy) en pantalla. */
  NL.zoomBy = (factor, cx, cy) => {
    const vb = state.vb;
    const base = NL.BASE_VB;
    const nw = Math.min(1800, Math.max(380, vb.w * factor));
    const nh = nw * (base.h / base.w);
    const px = cx ?? vb.x + vb.w / 2;
    const py = cy ?? vb.y + vb.h / 2;
    const rx = (px - vb.x) / vb.w;
    const ry = (py - vb.y) / vb.h;
    vb.x = px - rx * nw;
    vb.y = py - ry * nh;
    vb.w = nw;
    vb.h = nh;
    NL.applyViewBox();
  };

  /** Restaura el encuadre inicial de la topología y repinta. */
  NL.resetView = () => {
    state.vb = { ...NL.BASE_VB };
    NL.applyViewBox();
  };

  /* ---------------- posiciones libres de los nodos ---------------- */

  const posKey = (labId) => `netlab.positions.${labId}`;

  NL.loadPositions = (labId) => {
    state.positions = {};
    if (!labId) return;
    try {
      const raw = JSON.parse(localStorage.getItem(posKey(labId)) || '{}');
      for (const [key, value] of Object.entries(raw || {})) {
        if (value && Number.isFinite(value.x) && Number.isFinite(value.y)) {
          state.positions[key] = { x: value.x, y: value.y };
        }
      }
    } catch { /* almacenamiento no disponible o JSON corrupto */ }
  };

  NL.savePositions = (labId = state.currentLabId) => {
    if (!labId) return;
    try {
      localStorage.setItem(posKey(labId), JSON.stringify(state.positions));
    } catch { /* almacenamiento no disponible */ }
  };

  NL.clearPositions = (labId = state.currentLabId) => {
    state.positions = {};
    if (labId) {
      try { localStorage.removeItem(posKey(labId)); } catch { /* */ }
    }
    if (NL.renderActiveCanvas) NL.renderActiveCanvas();
    else NL.renderTopology();
  };

  /** Pinta las tarjetas de estadísticas (VMs activas, bridges, NICs, aislamiento). */
  NL.renderStats = () => {
    const data = state.data;
    if (!data) return;
    const vms = data.vms || [];
    const running = vms.filter((v) => v.state === 'running').length;
    const nicCount = vms.reduce((n, v) => n + ((v.nics && v.nics.length) || 1), 0);
    const snaps = vms.filter((v) => v.cloud_init).length;
    $('#statsRow').innerHTML = `
      <div class="stat green">
        <div><div class="label">VMs activas</div><div class="value">${running}<span style="color:var(--muted-2);font-size:13px"> / ${vms.length}</span></div><div class="hint">QEMU dentro del netns</div></div>
        <div class="glyph">${ICONS.vm}</div>
      </div>
      <div class="stat">
        <div><div class="label">Bridges</div><div class="value">${(data.bridges || []).length}</div><div class="hint">Switches L2 del laboratorio</div></div>
        <div class="glyph">${ICONS.bridge}</div>
      </div>
      <div class="stat indigo">
        <div><div class="label">NICs virtuales</div><div class="value">${nicCount}</div><div class="hint">${snaps ? `${snaps} con cloud-init · ` : ''}visibles solo en el netns</div></div>
        <div class="glyph">${ICONS.iface}</div>
      </div>
      <div class="stat amber">
        <div><div class="label">Aislamiento</div><div class="value" style="font-size:17px;padding-top:4px">NETNS</div><div class="hint">Host fuera de alcance</div></div>
        <div class="glyph"><svg viewBox="0 0 24 24" fill="none"><path d="M12 3 5 6v5c0 4.4 2.9 8.3 7 9.5 4.1-1.2 7-5.1 7-9.5V6l-7-3Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/><path d="m9 12 2.2 2.2L15.2 10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg></div>
      </div>`;
  };

  /**
   * Punto donde el rayo centro→(tx, ty) corta el rectángulo del nodo
   * (centro `cx,cy`, semiancho `hw`, semialto `hh`); se usa para unir enlaces
   * al borde de cada caja.
   */
  function rectAnchor(cx, cy, hw, hh, tx, ty) {
    const dx = tx - cx;
    const dy = ty - cy;
    if (!dx && !dy) return { x: cx, y: cy };
    const sx = dx === 0 ? Infinity : hw / Math.abs(dx);
    const sy = dy === 0 ? Infinity : hh / Math.abs(dy);
    const s = Math.min(sx, sy);
    return { x: cx + dx * s, y: cy + dy * s };
  }

  /** Dibuja la topología SVG completa: enlaces (veth/VLAN/NIC), nodos y selección. */
  NL.renderTopology = () => {
    const svg = $('#topology');
    const data = state.data;
    const empty = $('#canvasEmpty');
    if (!svg) return;
    if (!data) {
      svg.innerHTML = '';
      return;
    }

    const W = NL.BASE_VB.w;
    const H = NL.BASE_VB.h;
    const vms = data.vms || [];
    const bridges = data.bridges || [];
    const vmTaps = new Set();
    vms.forEach((v) => {
      (v.nics || []).forEach((n) => vmTaps.add(n.tap));
      if (v.tap) vmTaps.add(v.tap);
    });
    const extraIfaces = (data.interfaces || []).filter(
      (i) => !['lo', 'bridge'].includes(i.kind) && !vmTaps.has(i.name)
    );

    empty.classList.toggle('hidden', !(vms.length === 0 && bridges.length <= 1 && extraIfaces.length === 0));

    const nb = Math.max(bridges.length, 1);
    const margin = nb > 1 ? 105 : 0;
    const slot = (W - margin * 2) / nb;
    const bridgePos = new Map();
    bridges.forEach((b, i) => bridgePos.set(b.name, { x: margin + slot * (i + 0.5), y: 325 }));

    const attached = new Map(bridges.map((b) => [b.name, []]));
    const loose = [];
    vms.forEach((v) => {
      const primary = (v.nics && v.nics[0] && v.nics[0].bridge) || v.bridge;
      if (attached.has(primary)) attached.get(primary).push(v);
      else loose.push(v);
    });

    const vmPos = new Map();
    attached.forEach((list, bridgeName) => {
      const bp = bridgePos.get(bridgeName);
      const n = list.length;
      if (!n) return;
      const spread = Math.min(238, 62 * n);
      const half = ((spread / 2) * Math.PI) / 180;
      const maxX = Math.max(58, Math.min(bp.x, W - bp.x) - 86);
      const R = Math.min(188, maxX / Math.max(0.24, Math.sin(half)));
      list.forEach((v, k) => {
        const deg = n === 1 ? 270 : 270 - spread / 2 + (k / (n - 1)) * spread;
        const rad = (deg * Math.PI) / 180;
        vmPos.set(v.name, {
          x: bp.x + Math.cos(rad) * R,
          y: bp.y + Math.sin(rad) * R * 0.92,
        });
      });
    });
    loose.forEach((v, k) => {
      vmPos.set(v.name, {
        x: W / 2 + (k - (loose.length - 1) / 2) * Math.min(160, 640 / Math.max(loose.length, 1)),
        y: 500,
      });
    });

    const ifacePos = new Map();
    const ni = Math.max(extraIfaces.length, 1);
    extraIfaces.forEach((i, k) => {
      const x = ni === 1 ? W / 2 : 72 + (k * (W - 144)) / (ni - 1);
      ifacePos.set(i.name, { x, y: 592 });
    });

    // Posiciones colocadas a mano por el usuario (se guardan por laboratorio).
    const applyCustom = (map, kind) => {
      map.forEach((p, name) => {
        const custom = state.positions[`${kind}:${name}`];
        if (custom) {
          p.x = custom.x;
          p.y = custom.y;
        }
      });
    };
    applyCustom(bridgePos, 'bridge');
    applyCustom(vmPos, 'vm');
    applyCustom(ifacePos, 'iface');

    const parts = [];
    parts.push(`
      <defs>
        <pattern id="grid" width="40" height="40" patternUnits="userSpaceOnUse">
          <path d="M 40 0 L 0 0 0 40" fill="none" stroke="rgba(148,163,184,.065)" stroke-width="1"/>
        </pattern>
        <linearGradient id="nodeBg" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#14233d"/>
          <stop offset="1" stop-color="#0c1628"/>
        </linearGradient>
        <linearGradient id="edgeGrad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#34d399" stop-opacity=".75"/>
          <stop offset="1" stop-color="#38bdf8" stop-opacity=".55"/>
        </linearGradient>
        <filter id="glow" x="-30%" y="-30%" width="160%" height="160%">
          <feGaussianBlur stdDeviation="4" result="b"/>
          <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
        </filter>
        <filter id="dotGlow" x="-120%" y="-120%" width="340%" height="340%">
          <feGaussianBlur stdDeviation="2.2" result="b"/>
          <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
        </filter>
      </defs>
      <rect width="${W}" height="${H}" fill="url(#grid)"/>
    `);

    // Aristas VM -> bridge, una por NIC
    vms.forEach((v) => {
      const p = vmPos.get(v.name);
      if (!p) return;
      const live = v.state === 'running';
      const nics = (v.nics && v.nics.length) ? v.nics : [{ bridge: v.bridge, tap: v.tap, mac: v.mac, index: 0 }];
      nics.forEach((nic, i) => {
        const bp = bridgePos.get(nic.bridge);
        if (!bp) return;
        const target = { x: bp.x + (i - (nics.length - 1) / 2) * 14, y: bp.y };
        const a = rectAnchor(p.x, p.y, 78, 30, target.x, target.y);
        const b = rectAnchor(target.x, target.y, 78, 28, p.x, p.y);
        const mx = (a.x + b.x) / 2;
        const my = (a.y + b.y) / 2;
        const hot = (state.selected?.kind === 'vm' && state.selected.name === v.name) ||
          (state.selected?.kind === 'bridge' && state.selected.name === nic.bridge);
        parts.push(`<line class="topo-edge ${live ? 'live' : ''} ${hot ? 'hot' : ''}" x1="${a.x.toFixed(1)}" y1="${a.y.toFixed(1)}" x2="${b.x.toFixed(1)}" y2="${b.y.toFixed(1)}"/>`);
        parts.push(`<text class="topo-edge-label" x="${mx.toFixed(1)}" y="${(my - 5).toFixed(1)}" text-anchor="middle" opacity="${live ? '.8' : '.45'}">${esc(truncate(`${nics.length > 1 ? `nic${i} · ` : ''}${nic.tap}`, 24))}</text>`);
      });
    });

    // Aristas de interfaces extra -> master
    extraIfaces.forEach((i) => {
      const p = ifacePos.get(i.name);
      const bp = i.master ? bridgePos.get(i.master) : null;
      if (!p || !bp) return;
      const hot = (state.selected?.kind === 'iface' && state.selected.name === i.name) ||
        (state.selected?.kind === 'bridge' && state.selected.name === i.master);
      parts.push(`<line class="topo-edge ${hot ? 'hot' : ''}" x1="${p.x.toFixed(1)}" y1="${(p.y - 18).toFixed(1)}" x2="${bp.x.toFixed(1)}" y2="${(bp.y + 27).toFixed(1)}"/>`);
    });

    bridges.forEach((b) => {
      const p = bridgePos.get(b.name);
      const selected = state.selected?.kind === 'bridge' && state.selected.name === b.name;
      parts.push(`
        <g class="topo-node bridge ${selected ? 'selected' : ''}" transform="translate(${p.x.toFixed(1)},${p.y.toFixed(1)})" data-kind="bridge" data-name="${esc(b.name)}" data-x="${p.x.toFixed(1)}" data-y="${p.y.toFixed(1)}">
          <title>${esc(b.name)} · bridge · ${esc(b.state)}</title>
          <rect class="node-bg" x="-78" y="-28" width="156" height="56" rx="13"/>
          <rect class="bridge-icon-bg" x="-67" y="-21" width="30" height="30" rx="9"/>
          <g transform="translate(-58,-12)" fill="none" stroke="#38bdf8" stroke-width="1.4" stroke-linecap="round">
            <rect x="0" y="0" width="16" height="12" rx="2"/>
            <path d="M3 4h10M3 8h10"/>
          </g>
          <text class="node-title" x="-29" y="-1">${esc(truncate(b.name, 13))}</text>
          <text class="node-sub" x="-29" y="14">${esc(truncate(`${b.ports.length} puerto${b.ports.length === 1 ? '' : 's'} · ${b.state}`, 21))}</text>
          <circle class="node-status ${b.state === 'up' ? 'up' : ''}" cx="68" cy="-20" r="4"/>
        </g>`);
    });

    vms.forEach((v) => {
      const p = vmPos.get(v.name);
      if (!p) return;
      const selected = state.selected?.kind === 'vm' && state.selected.name === v.name;
      const nics = (v.nics && v.nics.length) ? v.nics : [{ bridge: v.bridge }];
      const bridgesTxt = [...new Set(nics.map((n) => n.bridge).filter(Boolean))].join(', ');
      const sub = `${bridgesTxt || 'sin bridge'} · ${v.state}`;
      parts.push(`
        <g class="topo-node vm ${esc(v.state)} ${selected ? 'selected' : ''}" transform="translate(${p.x.toFixed(1)},${p.y.toFixed(1)})" data-kind="vm" data-name="${esc(v.name)}" data-x="${p.x.toFixed(1)}" data-y="${p.y.toFixed(1)}">
          <title>${esc(v.name)} · ${esc(v.state)} · ${esc(bridgesTxt || 'sin bridge')}${v.cloud_init ? ' · cloud-init' : ''}</title>
          <rect class="node-bg" x="-78" y="-30" width="156" height="60" rx="13"/>
          <rect class="vm-icon-bg" x="-67" y="-22" width="30" height="30" rx="9"/>
          <g transform="translate(-58,-13)" fill="none" stroke="#34d399" stroke-width="1.4" stroke-linecap="round">
            <rect x="0" y="0" width="16" height="11" rx="2"/>
            <path d="M5 15h6M8 11v4"/>
          </g>
          <text class="node-title" x="-29" y="-2">${esc(truncate(v.name, 15))}</text>
          <text class="node-sub" x="-29" y="14">${esc(truncate(sub, 22))}</text>
          <circle class="node-status ${v.state === 'running' ? 'running' : v.state === 'error' ? 'error' : ''}" cx="68" cy="-20" r="4"/>
        </g>`);
    });

    extraIfaces.forEach((i) => {
      const p = ifacePos.get(i.name);
      const selected = state.selected?.kind === 'iface' && state.selected.name === i.name;
      parts.push(`
        <g class="topo-node iface ${selected ? 'selected' : ''}" transform="translate(${p.x.toFixed(1)},${p.y.toFixed(1)})" data-kind="iface" data-name="${esc(i.name)}" data-x="${p.x.toFixed(1)}" data-y="${p.y.toFixed(1)}">
          <title>${esc(i.name)} · ${esc(i.kind)} · ${esc(i.state)}</title>
          <rect class="node-bg" x="-60" y="-18" width="120" height="36" rx="10"/>
          <text class="node-title" x="0" y="-2" text-anchor="middle" style="font-size:10.5px">${esc(truncate(i.name, 15))}</text>
          <text class="node-sub" x="0" y="10" text-anchor="middle">${esc(truncate(i.kind, 16))}</text>
        </g>`);
    });

    svg.innerHTML = parts.join('');
    NL.applyViewBox();
  };

  /** Selecciona un nodo (`vm`, `bridge` o `iface`), repinta y actualiza el inspector. */
  NL.selectNode = (kind, name) => {
    if (kind === 'vm') state.selected = { kind, name };
    else if (kind === 'bridge') state.selected = { kind, name };
    else state.selected = { kind: 'iface', name };
    NL.renderTopology();
    NL.renderInspector();
  };

  /** Opciones `<option>` de los bridges del laboratorio, con `selected` marcado. */
  function bridgeOptions(selected) {
    return (state.data?.bridges || [])
      .map((b) => `<option value="${esc(b.name)}" ${b.name === selected ? 'selected' : ''}>${esc(b.name)}</option>`)
      .join('');
  }

  /** Pinta el inspector lateral del nodo seleccionado con sus datos y acciones. */
  NL.renderInspector = () => {
    const body = $('#inspectorBody');
    if (!body) return;
    const data = state.data;
    const sel = state.selected;
    if (!data || !sel) {
      body.innerHTML = `
        <div class="inspector-empty">
          <svg viewBox="0 0 24 24" fill="none"><path d="M5 3h9l5 5v13H5z" stroke="currentColor" stroke-width="1.3"/><path d="M14 3v6h6" stroke="currentColor" stroke-width="1.3"/><path d="M8 13h8M8 17h5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>
          <p>Haz clic en una VM, un bridge o una interfaz para ver sus detalles y acciones.</p>
        </div>`;
      return;
    }

    if (sel.kind === 'vm') {
      const vm = data.vms.find((v) => v.name === sel.name);
      if (!vm) {
        state.selected = null;
        NL.renderInspector();
        return;
      }
      const running = vm.state === 'running';
      const nics = vm.offline ? [] : ((vm.nics && vm.nics.length) ? vm.nics : [{ index: 0, bridge: vm.bridge, tap: vm.tap, mac: vm.mac }]);
      const lnode = (data.logical?.nodes || []).find((n) => n.id === `vm:${vm.name}`);
      const nicRows = nics.map((nic, i) => {
        const live = NL.findIface(nic.tap);
        const lport = (lnode?.ports || []).find((p) => p.nic === (nic.index ?? i));
        const ips = NL.displayAddresses(lport?.addresses, lport?.ipv4, live?.addresses);
        return `
        <div class="nic-row">
          <div class="nic-head">
            <strong>NIC ${i}</strong>
            <span class="mono" title="MAC">${esc(nic.mac || '—')}</span>
            <span class="mono muted" title="tap">${esc(nic.tap || '—')}</span>
            ${live ? `<span class="badge ${esc(live.state)}" title="${esc(live.state)}">${esc(NL.stateLabel(live.state))}</span>` : ''}
          </div>
          <div class="nic-net">
            <span class="port-net-label">IP</span>
            <span class="mono" title="Direcciones observadas en el tap">${ips.length ? esc(ips.join(', ')) : '—'}</span>
          </div>
          <div class="field-row">
            <select class="nic-bridge" data-nic="${i}" aria-label="Bridge de NIC ${i}">${bridgeOptions(nic.bridge)}</select>
            <button type="button" class="btn btn-ghost btn-sm" data-action="insp-attach" data-name="${esc(vm.name)}" data-nic="${i}" ${data.bridges.length ? '' : 'disabled'}>Mover</button>
          </div>
        </div>`; }).join('');

      body.innerHTML = `
        <div class="insp-header">
          <div class="insp-icon vm">${ICONS.vm}</div>
          <div class="insp-title"><h4>${esc(vm.name)}</h4><span>Máquina virtual · ${esc(NL.stateLabel(vm.state))}</span></div>
        </div>
        <dl class="kv">
          <dt>Estado</dt><dd><span class="badge ${esc(vm.state)}" title="${esc(vm.state)}">${esc(NL.stateLabel(vm.state))}</span></dd>
          <dt>Recursos</dt><dd>${vm.memory_mb} MiB · ${vm.cpus} vCPU · ${vm.disk_gb} GiB</dd>
          <dt>Disco</dt><dd title="${esc(vm.disk_image || vm.disk)}">${vm.disk_image ? `${esc(NL.baseName(vm.disk_image))} (copiada)` : esc(NL.baseName(vm.disk))}</dd>
          <dt>ISO</dt><dd title="${esc(vm.iso || 'Sin ISO de arranque')}">${vm.iso ? esc(NL.baseName(vm.iso)) : '<span class="muted">sin ISO</span>'}</dd>
          <dt>Red</dt><dd>${vm.offline ? 'aislada (-nic none)' : `${(vm.nics || []).length} NIC(s)`}</dd>
          <dt>Cloud-init</dt><dd>${vm.cloud_init ? (vm.cloud_init_profile === 'alpine-tiny' ? 'Alpine Tiny Cloud (offline)' : 'seed NoCloud activo') : '—'}</dd>
          <dt>PID</dt><dd>${vm.pid ?? '—'}</dd>
          <dt>Consolas</dt><dd>serial ${running ? '● viva' : '○ detenida'} · VNC ${vm.vnc ? '● activo' : '○ no disponible'}</dd>
        </dl>
        ${vm.error ? `<p class="err-text">${esc(vm.error)}</p>` : ''}
        <div class="insp-section">
          <h5>Acciones</h5>
          <div class="insp-actions">
            ${running
              ? `<button class="btn btn-ghost btn-sm" data-action="vm-stop" data-name="${esc(vm.name)}">Detener</button>
                 <button class="btn btn-ghost btn-sm" data-action="vm-force-stop" data-name="${esc(vm.name)}">Forzar</button>`
              : `<button class="btn btn-primary btn-sm" data-action="vm-start" data-name="${esc(vm.name)}">Iniciar</button>`}
            <button class="btn btn-ghost btn-sm" data-action="vm-serial" data-name="${esc(vm.name)}" ${running ? '' : 'disabled title="Inicia la VM para abrir la consola serial"'}>Consola serial</button>
            <button class="btn btn-ghost btn-sm" data-action="vm-vnc" data-name="${esc(vm.name)}" ${running && vm.vnc ? '' : 'disabled title="Inicia la VM para abrir VNC"'}>Pantalla VNC</button>
            <button class="btn btn-ghost btn-sm" data-action="vm-snapshots" data-name="${esc(vm.name)}">Instantáneas</button>
            <button class="btn btn-ghost btn-sm" data-action="vm-iso" data-name="${esc(vm.name)}" ${running ? 'disabled title="Detén la VM para cambiar la ISO"' : ''}>Cambiar ISO</button>
            <button class="btn btn-danger btn-sm" data-action="vm-delete" data-name="${esc(vm.name)}">Eliminar</button>
          </div>
        </div>
        <div class="insp-section">
          <h5>Red · ${vm.offline ? 'sin NICs (-nic none)' : `${nics.length} NIC${nics.length === 1 ? '' : 's'}`}</h5>
          <div class="nic-list">${nicRows}</div>
          <p class="form-hint">${vm.offline ? 'VM aislada: QEMU arranca con -nic none y no tiene interfaces de red.' : '«Mover» reasigna el tap de esa NIC a otro bridge en caliente. Cada NIC conserva su MAC. La IP del invitado se muestra cuando el host la observa por ARP/NDP o en el tap.'}</p>
        </div>
        <div class="insp-section">
          <h5>Backup del disco</h5>
          <div class="insp-actions">
            ${running
              ? '<span class="btn btn-ghost btn-sm" aria-disabled="true" style="opacity:.45;cursor:not-allowed">Descargar qcow2</span>'
              : `<a class="btn btn-ghost btn-sm" href="/api/labs/${encodeURIComponent(state.currentLabId)}/vms/${encodeURIComponent(vm.name)}/disk?token=${encodeURIComponent(NL.TOKEN)}" download="${esc(vm.name)}.qcow2">Descargar qcow2</a>
                 <label class="btn btn-ghost btn-sm file-label">Restaurar qcow2<input type="file" id="diskUploadInput" data-vm="${esc(vm.name)}" accept=".qcow2,.img,application/octet-stream" hidden></label>`}
          </div>
          <p class="form-hint">${running ? 'Detén la VM para descargar o restaurar su disco.' : 'La restauración valida la cabecera qcow2 y reemplaza el disco de forma atómica.'}</p>
        </div>`;
      return;
    }

    if (sel.kind === 'bridge') {
      const br = data.bridges.find((b) => b.name === sel.name);
      if (!br) {
        state.selected = null;
        NL.renderInspector();
        return;
      }
      const brIface = NL.findIface(br.name);
      const brIps = NL.displayAddresses(brIface?.addresses);
      body.innerHTML = `
        <div class="insp-header">
          <div class="insp-icon">${ICONS.bridge}</div>
          <div class="insp-title"><h4>${esc(br.name)}</h4><span>Bridge L2 · ${esc(NL.stateLabel(br.state))}</span></div>
        </div>
        <dl class="kv">
          <dt>Estado</dt><dd><span class="badge ${esc(br.state)}" title="${esc(br.state)}">${esc(NL.stateLabel(br.state))}</span></dd>
          <dt>MAC</dt><dd>${esc(brIface?.mac || '—')}</dd>
          <dt>Direcciones</dt><dd>${brIps.length ? esc(brIps.join(', ')) : '—'}</dd>
          <dt>Puertos</dt><dd>${br.ports.length ? esc(br.ports.join(', ')) : '—'}</dd>
        </dl>
        <div class="insp-section">
          <h5>Acciones</h5>
          <div class="insp-actions">
            <button class="btn btn-primary btn-sm" data-action="new-vm-here" data-name="${esc(br.name)}">Nueva VM aquí</button>
            <button class="btn btn-danger btn-sm" data-action="bridge-delete" data-name="${esc(br.name)}" ${br.ports.length ? 'disabled title="Quita primero los puertos"' : ''}>Eliminar bridge</button>
          </div>
          ${br.ports.length ? '<p class="form-hint">Un bridge con puertos (taps, veth, VLAN) no se puede eliminar.</p>' : ''}
        </div>`;
      return;
    }

    if (sel.kind === 'iface') {
      const iface = data.interfaces.find((i) => i.name === sel.name);
      if (!iface) {
        state.selected = null;
        NL.renderInspector();
        return;
      }
      const canDelete = !['loopback', 'tap', 'bridge', 'ethernet'].includes(iface.kind);
      body.innerHTML = `
        <div class="insp-header">
          <div class="insp-icon">${ICONS.iface}</div>
          <div class="insp-title"><h4>${esc(iface.name)}</h4><span>Interfaz · ${esc(iface.kind)}</span></div>
        </div>
        <dl class="kv">
          <dt>Estado</dt><dd><span class="badge ${esc(iface.state)}" title="${esc(iface.state)}">${esc(NL.stateLabel(iface.state))}</span></dd>
          <dt>Tipo</dt><dd>${esc(iface.kind)}</dd>
          <dt>Master</dt><dd>${esc(iface.master || '—')}</dd>
          <dt>MAC</dt><dd>${esc(iface.mac || '—')}</dd>
          <dt>MTU</dt><dd>${iface.mtu}</dd>
          <dt>Direcciones</dt><dd>${iface.addresses.length ? esc(iface.addresses.join(', ')) : '—'}</dd>
          <dt>Tráfico</dt><dd>↓ ${NL.fmtBytes(iface.rx_bytes)} · ↑ ${NL.fmtBytes(iface.tx_bytes)}</dd>
        </dl>
        ${['loopback', 'bridge'].includes(iface.kind) ? '' : `
        <div class="insp-section">
          <h5>Master L2</h5>
          <div class="field-row">
            <select id="inspMasterSelect" aria-label="Bridge master de ${esc(iface.name)}">
              <option value="" ${!iface.master ? 'selected' : ''}>— sin master —</option>
              ${(data.bridges || []).map((b) => `<option value="${esc(b.name)}" ${b.name === iface.master ? 'selected' : ''}>${esc(b.name)}</option>`).join('')}
            </select>
            <button class="btn btn-ghost btn-sm" data-action="iface-master" data-name="${esc(iface.name)}">Aplicar</button>
          </div>
          <p class="form-hint">Esclavizar un tap/veth a un bridge actualiza el cableado lógico equivalente.</p>
        </div>`}
        ${canDelete ? `
        <div class="insp-section">
          <h5>Acciones</h5>
          <div class="insp-actions">
            <button class="btn btn-danger btn-sm" data-action="link-delete" data-name="${esc(iface.name)}">Eliminar interfaz</button>
          </div>
        </div>` : ''}`;
    }
  };
})();

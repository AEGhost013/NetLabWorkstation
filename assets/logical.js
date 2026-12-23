/**
 * NetLab Workstation — vista lógica y sincronización con la vista «Bajo el
 * capó»: nodos (equipo, router, switch, internet), puertos, cables, router
 * netns, layout en servidor y edición de primitivas L2.
 *
 * Todo dato dinámico se inserta con `NL.esc()` y las URLs con `NL.enc`.
 */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, esc, truncate, state, api, enc } = NL;

  const KIND_LABEL = {
    equipment: 'Equipo',
    router: 'Router',
    switch: 'Switch',
    internet: 'Internet',
  };
  const BACKEND_LABEL = {
    vm: 'VM QEMU/KVM',
    netns: 'Netns Linux',
    bridge: 'Bridge Linux',
    uplink: 'Uplink autorizado',
  };
  const SUBTYPE_LABEL = {
    pc: 'PC Linux',
    server: 'Servidor',
    cloud: 'Cloud-init',
    alpine: 'Alpine Cloud (Tiny Cloud)',
    netns: 'Router ligero (netns)',
    bridge: 'Switch bridge',
    vm: 'VM',
    uplink: 'Uplink',
  };
  const CABLE_LABEL = {
    vm_bridge: 'NIC ↔ switch',
    vm_vm: 'VM ↔ VM',
    vm_router: 'VM ↔ router',
    bridge_bridge: 'switch ↔ switch',
    bridge_router: 'switch ↔ router',
    router_router: 'router ↔ router',
    uplink_bridge: 'Internet ↔ switch',
    uplink_router: 'Internet ↔ router',
    uplink_vm: 'Internet ↔ VM',
  };

  const kindLabel = (k) => KIND_LABEL[k] || k || 'Nodo';
  const backendLabel = (b) => BACKEND_LABEL[b] || b || '';
  const subtypeLabel = (s) => SUBTYPE_LABEL[s] || s || '';

  /** Iconos SVG interiores (20×20) para cada tipo de nodo lógico. */
  const NODE_ICONS = {
    equipment: '<rect x="2" y="3" width="16" height="11" rx="2"/><path d="M6.5 17h7M10 14v3"/>',
    router: '<circle cx="10" cy="10" r="6.5"/><path d="M3.8 8h12.4M3.8 12h12.4M10 3.5v13M7.6 5.6h4.8M7.6 14.4h4.8"/>',
    switch: '<rect x="2" y="5" width="16" height="10" rx="2"/><path d="M5 8.5h10M5 11.5h10"/>',
    internet: '<circle cx="10" cy="10" r="7"/><path d="M3.2 10h13.6M10 3c2.4 2.3 3.6 4.6 3.6 7s-1.2 4.7-3.6 7c-2.4-2.3-3.6-4.6-3.6-7S7.6 5.3 10 3Z"/>',
  };
  const ICON_COLOR = {
    equipment: '#34d399',
    router: '#818cf8',
    switch: '#38bdf8',
    internet: '#fbbf24',
  };

  const nodesOf = () => state.data?.logical?.nodes || [];
  const cablesOf = () => state.data?.logical?.cables || [];
  const findNode = (id) => nodesOf().find((n) => n.id === id);
  const findPort = (node, portId) => (node?.ports || []).find((p) => p.id === portId);
  const cableOnPort = (nodeId, portId) => cablesOf().find((c) => (c.a.node === nodeId && c.a.port === portId) || (c.b.node === nodeId && c.b.port === portId));

  /** Coordenada SVG del puerto `portId` de un nodo lógico. */
  NL.logicalPortPoint = (node, portId) => {
    const ports = node?.ports || [];
    const n = Math.max(ports.length, 1);
    const idx = Math.max(0, ports.findIndex((p) => p.id === portId));
    const span = n > 1 ? Math.min(124, (n - 1) * 18) : 0;
    const offset = n > 1 ? -span / 2 + (span * idx) / (n - 1) : 0;
    return { x: (node?.x ?? 0) + offset, y: (node?.y ?? 0) + 31 };
  };

  /** Pinta la vista lógica completa (nodos, puertos y cables) en el SVG activo. */
  NL.renderLogical = () => {
    const svg = $('#topology');
    if (!svg) return;
    const cfg = state.data?.logical;
    const empty = $('#canvasEmpty');
    if (!cfg) {
      svg.innerHTML = '';
      return;
    }
    const nodes = cfg.nodes || [];
    const cables = cfg.cables || [];
    const W = NL.BASE_VB.w;
    const H = NL.BASE_VB.h;
    const sel = state.selected;
    const pick = state.portPick;

    if (empty) {
      empty.classList.toggle('hidden', nodes.length > 0);
      const strong = empty.querySelector('strong');
      const span = empty.querySelector('span');
      if (strong) strong.textContent = 'Sin nodos lógicos';
      if (span) span.textContent = 'Crea un nodo para empezar a cablear.';
    }

    const parts = [];
    parts.push(`
      <defs>
        <pattern id="gridLogical" width="40" height="40" patternUnits="userSpaceOnUse">
          <path d="M 40 0 L 0 0 0 40" fill="none" stroke="rgba(148,163,184,.065)" stroke-width="1"/>
        </pattern>
        <linearGradient id="nodeBgLogical" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#14233d"/>
          <stop offset="1" stop-color="#0c1628"/>
        </linearGradient>
        <linearGradient id="cableGrad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#38bdf8" stop-opacity=".8"/>
          <stop offset="1" stop-color="#34d399" stop-opacity=".65"/>
        </linearGradient>
        <filter id="glowLogical" x="-30%" y="-30%" width="160%" height="160%">
          <feGaussianBlur stdDeviation="4" result="b"/>
          <feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge>
        </filter>
      </defs>
      <rect width="${W}" height="${H}" fill="url(#gridLogical)"/>
    `);

    const nodeStatus = (n) => {
      if (n.backend === 'vm') {
        const vm = (state.data.vms || []).find((v) => v.name === n.ref_name);
        return vm?.state || n.status || 'stopped';
      }
      return n.status || (n.backend === 'uplink' ? (cfg.uplink ? 'active' : 'inactive') : 'stopped');
    };

    cables.forEach((c) => {
      const na = findNode(c.a.node);
      const nb = findNode(c.b.node);
      if (!na || !nb) return;
      const a = NL.logicalPortPoint(na, c.a.port);
      const b = NL.logicalPortPoint(nb, c.b.port);
      const c1y = Math.min(H - 12, Math.max(a.y, b.y) + 62);
      const c2y = Math.min(H - 12, Math.max(a.y, b.y) + 62);
      const d = `M ${a.x.toFixed(1)} ${a.y.toFixed(1)} C ${a.x.toFixed(1)} ${c1y.toFixed(1)}, ${b.x.toFixed(1)} ${c2y.toFixed(1)}, ${b.x.toFixed(1)} ${b.y.toFixed(1)}`;
      const mx = (a.x + b.x) / 2;
      const my = (a.y + b.y) / 2 + 34;
      const isSel = sel?.kind === 'cable' && sel.id === c.id;
      const live = ['running', 'up', 'active'].includes(nodeStatus(na)) || ['running', 'up', 'active'].includes(nodeStatus(nb));
      const title = `${na.name}:${c.a.port} ↔ ${nb.name}:${c.b.port} · ${CABLE_LABEL[c.kind] || c.kind || 'cable'}`;
      parts.push(`<path class="topo-cable-hit" d="${d}" data-cable-id="${esc(c.id)}"></path>`);
      parts.push(`<path class="topo-cable ${live ? 'live' : ''} ${isSel ? 'selected' : ''}" d="${d}" data-cable-id="${esc(c.id)}"><title>${esc(title)}</title></path>`);
      if (CABLE_LABEL[c.kind]) {
        parts.push(`<text class="topo-cable-mid" x="${mx.toFixed(1)}" y="${my.toFixed(1)}" text-anchor="middle">${esc(truncate(CABLE_LABEL[c.kind], 18))}</text>`);
      }
    });

    nodes.forEach((n) => {
      const status = nodeStatus(n);
      const isSel = sel?.kind === 'lnode' && sel.id === n.id;
      const ports = n.ports || [];
      const sub = `${subtypeLabel(n.subtype) || backendLabel(n.backend)} · ${ports.length} pto${ports.length === 1 ? '' : 's'} · ${NL.stateLabel(status)}`;
      const dotClass = ['running', 'up', 'active'].includes(status) ? 'running' : status === 'error' || status === 'missing' ? 'error' : '';
      const portsHtml = ports.map((p) => {
        const point = NL.logicalPortPoint(n, p.id);
        const relX = point.x - n.x;
        const connected = !!cableOnPort(n.id, p.id);
        const picked = pick && pick.node === n.id && pick.port === p.id;
        const tip = `${n.name} · ${p.name || p.id}${p.ipv4 ? ` · ${p.ipv4}` : ''}${p.ifname ? ` · ${p.ifname}` : ''}${connected ? ' · conectado' : ' · libre'}`;
        return `<g class="topo-port ${connected ? 'connected' : ''} ${picked ? 'picked' : ''}" data-node-id="${esc(n.id)}" data-port="${esc(p.id)}" transform="translate(${relX.toFixed(1)},31)">
          <title>${esc(tip)}</title>
          <circle class="port-hit" cx="0" cy="0" r="11"/>
          <circle class="port-dot" cx="0" cy="0" r="4.6"/>
          <text class="port-label" x="0" y="13" text-anchor="middle">${esc(truncate(p.id, 5))}</text>
        </g>`;
      }).join('');
      const title = `${n.name} · ${kindLabel(n.kind)} · ${backendLabel(n.backend)} · ${NL.stateLabel(status)}`;
      parts.push(`<g class="topo-node logical-node kind-${esc(n.kind)} ${isSel ? 'selected' : ''}" transform="translate(${(n.x ?? 0).toFixed(1)},${(n.y ?? 0).toFixed(1)})" data-node-id="${esc(n.id)}" data-x="${n.x ?? 0}" data-y="${n.y ?? 0}">
        <title>${esc(title)}</title>
        <rect class="node-bg" x="-78" y="-29" width="156" height="58" rx="13" fill="url(#nodeBgLogical)"/>
        <rect class="logical-icon-bg" x="-67" y="-21" width="30" height="30" rx="9"/>
        <g transform="translate(-58,-12)" fill="none" stroke="${ICON_COLOR[n.kind] || '#38bdf8'}" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round">${NODE_ICONS[n.kind] || NODE_ICONS.equipment}</g>
        <text class="node-kind" x="-29" y="-10">${esc(kindLabel(n.kind))}</text>
        <text class="node-title" x="-29" y="4">${esc(truncate(n.name, 16))}</text>
        <text class="node-sub" x="-29" y="17">${esc(truncate(sub, 22))}</text>
        <circle class="node-status ${dotClass}" cx="68" cy="-18" r="4"/>
        ${portsHtml}
      </g>`);
    });

    svg.innerHTML = parts.join('');
    NL.applyViewBox();
  };

  /** Pinta la vista activa (lógica o bajo el capó). */
  NL.renderActiveCanvas = () => {
    if (state.canvas === 'logical') NL.renderLogical();
    else NL.renderTopology();
  };

  /** Cambia entre la vista «Lógica» y «Bajo el capó». */
  NL.setCanvas = (mode) => {
    state.canvas = mode === 'hood' ? 'hood' : 'logical';
    state.selected = null;
    state.portPick = null;
    const logical = state.canvas === 'logical';
    document.querySelectorAll('[data-canvas]').forEach((btn) => {
      const active = btn.dataset.canvas === state.canvas;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-selected', active ? 'true' : 'false');
    });
    $('#logicalTools')?.classList.toggle('hidden', !logical);
    $('#hoodTools')?.classList.toggle('hidden', logical);
    const title = $('#canvasTitle');
    if (title) title.textContent = logical ? 'Topología lógica' : 'Bajo el capó';
    const sub = $('#topologySub');
    if (sub) {
      sub.textContent = logical
        ? 'Arrastra los nodos para moverlos · arrastra de un puerto a otro (o toca origen y destino) para cablear · rueda para zoom'
        : 'Interfaces reales del netns: bridges, taps, veth y VLAN. Arrastra para colocar · rueda para zoom';
    }
    const legend = $('#canvasLegend');
    if (legend) {
      legend.innerHTML = logical
        ? '<span><i class="lg vm"></i>Equipo</span><span><i class="lg bridge"></i>Switch / Bridge</span><span><i class="lg iface"></i>Router / Internet</span>'
        : '<span><i class="lg vm"></i>VM</span><span><i class="lg bridge"></i>Bridge</span><span><i class="lg iface"></i>Interfaz</span>';
    }
    NL.renderActiveCanvas();
    NL.renderInspector();
  };

  /** Guarda posiciones en el servidor (`POST /layout`). */
  NL.saveLayout = async (view, positions) => {
    if (!state.currentLabId) return;
    try {
      await api(`/api/labs/${enc(state.currentLabId)}/layout`, { method: 'POST', body: { view, positions } });
    } catch (err) {
      NL.toast('No se pudo guardar la disposición', 'err', err.message);
    }
  };

  /** Selecciona un nodo lógico y refresca la vista/inspector. */
  NL.selectLogicalNode = (id) => {
    state.selected = { kind: 'lnode', id };
    state.portPick = null;
    NL.renderLogical();
    NL.renderInspector();
  };

  /** Selecciona un cable lógico y refresca vista/inspector. */
  NL.selectCable = (id) => {
    state.selected = { kind: 'cable', id };
    state.portPick = null;
    NL.renderLogical();
    NL.renderInspector();
  };

  /** Conecta dos puertos lógicos y recarga el estado. */
  NL.connectPorts = async (a, b) => {
    if (!state.currentLabId) return;
    if (!a || !b) return;
    if (a.node === b.node) {
      NL.toast('No se puede conectar un nodo consigo mismo', 'err', 'Elige un puerto de otro nodo');
      return;
    }
    const na = findNode(a.node);
    const nb = findNode(b.node);
    const label = `${na?.name || a.node}:${a.port || 'auto'} ↔ ${nb?.name || b.node}:${b.port || 'auto'}`;
    try {
      await api(`/api/labs/${enc(state.currentLabId)}/cables`, { method: 'POST', body: { a, b } });
      state.portPick = null;
      NL.toast('Cable conectado', 'ok', label);
      await NL.refreshState(false);
    } catch (err) {
      NL.toast('No se pudo conectar el cable', 'err', err.message);
      state.portPick = null;
      NL.renderLogical();
    }
  };

  /** Inspector para nodos y cables de la vista lógica. */
  function renderLogicalInspector() {
    const body = $('#inspectorBody');
    if (!body) return;
    const cfg = state.data?.logical;
    const sel = state.selected;
    if (!cfg || !sel || (sel.kind !== 'lnode' && sel.kind !== 'cable')) {
      body.innerHTML = `
        <div class="inspector-empty">
          <svg viewBox="0 0 24 24" fill="none"><path d="M4 7h16M4 12h16M4 17h16" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="8" cy="7" r="2" fill="currentColor"/><circle cx="16" cy="12" r="2" fill="currentColor"/><circle cx="10" cy="17" r="2" fill="currentColor"/></svg>
          <p>Haz clic en un nodo lógico o en un cable para ver sus detalles, configurar el router o eliminarlo.</p>
        </div>`;
      return;
    }

    if (sel.kind === 'cable') {
      const cable = (cfg.cables || []).find((c) => c.id === sel.id);
      if (!cable) {
        state.selected = null;
        NL.renderLogical();
        NL.renderInspector();
        return;
      }
      const na = findNode(cable.a.node);
      const nb = findNode(cable.b.node);
      const pa = findPort(na, cable.a.port);
      const pb = findPort(nb, cable.b.port);
      const epText = (n, p, ep) => `${n?.name || ep.node} · ${p?.name || ep.port} (${ep.port})`;
      body.innerHTML = `
        <div class="insp-header">
          <div class="insp-icon">${NL.ICONS.iface}</div>
          <div class="insp-title"><h4>Cable lógico</h4><span>${esc(CABLE_LABEL[cable.kind] || cable.kind || 'cable')}</span></div>
        </div>
        <dl class="kv">
          <dt>Extremo A</dt><dd>${esc(epText(na, pa, cable.a))}${pa?.ifname ? `<div class="mono muted">${esc(pa.ifname)}</div>` : ''}</dd>
          <dt>Extremo B</dt><dd>${esc(epText(nb, pb, cable.b))}${pb?.ifname ? `<div class="mono muted">${esc(pb.ifname)}</div>` : ''}</dd>
          <dt>Tipo</dt><dd><span class="cable-kind">${esc(cable.kind || '—')}</span></dd>
          <dt>Bridge auxiliar</dt><dd class="mono">${esc(cable.aux_bridge || '—')}</dd>
          <dt>ID</dt><dd class="mono">${esc(cable.id)}</dd>
        </dl>
        <div class="insp-section">
          <h5>Acciones</h5>
          <div class="insp-actions">
            <button class="btn btn-danger btn-sm" data-action="cable-delete" data-id="${esc(cable.id)}">Eliminar cable</button>
          </div>
          <p class="form-hint">Al eliminar el cable se retiran el veth, tap o bridge auxiliar asociados; las NICs y puertos quedan libres. También puedes seleccionarlo y pulsar <kbd>Supr</kbd>.</p>
        </div>`;
      return;
    }

    const node = findNode(sel.id);
    if (!node) {
      state.selected = null;
      NL.renderLogical();
      NL.renderInspector();
      return;
    }
    const status = node.backend === 'vm'
      ? ((state.data.vms || []).find((v) => v.name === node.ref_name)?.state || node.status)
      : node.status;
    const vm = node.backend === 'vm' ? (state.data.vms || []).find((v) => v.name === node.ref_name) : null;
    const running = vm?.state === 'running';
    const ports = node.ports || [];
    const portsHtml = ports.length ? ports.map((p) => {
      const cable = cableOnPort(node.id, p.id);
      let other = '';
      if (cable) {
        const oep = cable.a.node === node.id && cable.a.port === p.id ? cable.b : cable.a;
        const on = findNode(oep.node);
        const op = findPort(on, oep.port);
        other = `${on?.name || oep.node}:${op?.name || oep.port}`;
      }
      const live = NL.findIface(p.ifname);
      const ips = NL.displayAddresses(p.ipv4, p.addresses, live?.addresses);
      const vmMac = node.backend === 'vm' && vm && p.nic != null
        ? (vm.nics || []).find((n) => n.index === p.nic)?.mac
        : '';
      const mac = p.mac || vmMac || live?.mac || '';
      const ifaceHtml = p.ifname
        ? `<span class="mono port-if" title="Interfaz">${esc(p.ifname)}</span>${live ? ` <span class="port-link ${esc(live.state)}" title="Estado del enlace">${esc(NL.stateLabel(live.state))}</span>` : ''}`
        : '<span class="muted">sin interfaz asignada</span>';
      return `<div class="port-row">
        <span class="port-id">${esc(p.id)}</span>
        <div class="port-meta">
          <div class="port-name"><strong>${esc(truncate(p.name || p.id, 26))}</strong> ${ifaceHtml}</div>
          <div class="port-net">
            <span><span class="port-net-label">IP</span> <span class="mono">${ips.length ? esc(ips.join(', ')) : '—'}</span></span>
            <span><span class="port-net-label">MAC</span> <span class="mono">${mac ? esc(mac) : '—'}</span></span>
          </div>
          <span class="port-state ${cable ? '' : 'free'}" title="${cable ? `Conectado a ${esc(other)}` : 'Puerto libre'}">${cable ? `→ ${esc(truncate(other, 28))}` : 'libre'}</span>
        </div>
        ${cable
          ? `<button class="icon-btn icon-btn-danger" type="button" title="Eliminar cable hacia ${esc(other)}" aria-label="Eliminar cable hacia ${esc(other)}" data-action="cable-delete" data-id="${esc(cable.id)}">×</button>`
          : node.backend !== 'uplink'
            ? `<button class="icon-btn" type="button" title="Quitar puerto ${esc(p.id)}" aria-label="Quitar puerto ${esc(p.id)}" data-action="node-port-del" data-node="${esc(node.id)}" data-port="${esc(p.id)}">×</button>`
            : ''}
      </div>`;
    }).join('') : '<p class="form-hint">Sin puertos.</p>';

    const isRouterNetns = node.backend === 'netns';
    const rr = node.router;
    const uplink = node.backend === 'uplink' ? cfg.uplink : null;
    const nodeIface = node.backend === 'bridge' || node.backend === 'uplink'
      ? NL.findIface(node.backend === 'uplink' ? 'nluplink-l' : node.ref_name)
      : null;
    const nodeIps = NL.displayAddresses(nodeIface?.addresses);
    const statusClass = ['running', 'up', 'active'].includes(status) ? 'running' : status === 'error' || status === 'missing' ? 'error' : 'stopped';
    body.innerHTML = `
      <div class="insp-header">
        <div class="insp-icon">${NL.ICONS.vm}</div>
        <div class="insp-title"><h4>${esc(node.name)}</h4><span>${esc(kindLabel(node.kind))} · ${esc(backendLabel(node.backend))}</span></div>
      </div>
      <dl class="kv">
        <dt>Estado</dt><dd><span class="badge ${statusClass}" title="${esc(status || '')}">${esc(NL.stateLabel(status))}</span></dd>
        <dt>Subtipo</dt><dd>${esc(subtypeLabel(node.subtype) || '—')}</dd>
        ${node.error ? `<dt>Error</dt><dd class="err-text">${esc(node.error)}</dd>` : ''}
        <dt>Primitiva</dt><dd class="mono">${esc(node.ref_name || '—')}</dd>
        ${vm ? `<dt>Recursos</dt><dd>${vm.memory_mb} MiB · ${vm.cpus} vCPU · ${vm.disk_gb} GiB</dd>
        <dt>Disco</dt><dd title="${esc(vm.disk_image || vm.disk)}">${vm.disk_image ? `${esc(NL.baseName(vm.disk_image))} (copiada)` : esc(NL.baseName(vm.disk))}</dd>
        <dt>ISO</dt><dd title="${esc(vm.iso || 'Sin ISO de arranque')}">${vm.iso ? esc(NL.baseName(vm.iso)) : '<span class="muted">sin ISO</span>'}</dd>
        <dt>Red</dt><dd>${vm.offline ? 'aislada (-nic none)' : `${(vm.nics || []).length} NIC(s)`}</dd>
        <dt>Cloud-init</dt><dd>${vm.cloud_init ? (vm.cloud_init_profile === 'alpine-tiny' ? 'Alpine Tiny Cloud (offline)' : 'seed NoCloud activo') : '—'}</dd>` : ''}
        ${rr ? `<dt>Forwarding</dt><dd>${rr.forwarding ? 'activado' : 'desactivado'}</dd>
        <dt>NAT</dt><dd>${rr.nat ? 'activado' : 'desactivado'}</dd>
        <dt>Gateway</dt><dd class="mono">${esc(rr.default_gateway || '—')}</dd>
        <dt>WAN</dt><dd class="mono">${esc(rr.wan_port || '—')}</dd>` : ''}
        ${node.backend === 'uplink' ? (uplink
          ? `<dt>Uplink host</dt><dd class="mono">${esc(uplink.host_if)} · ${esc(uplink.host_ip)}</dd>
             <dt>Extremo del lab</dt><dd class="mono">${esc(uplink.lab_ip)} · ${esc(uplink.subnet)}</dd>
             <dt>NAT</dt><dd>${uplink.nat ? 'activado (host)' : 'desactivado'}</dd>`
          : '<dt>Uplink</dt><dd>Sin autorizar · configúralo en <strong>Red</strong></dd>') : ''}
        ${nodeIface ? `<dt>MAC</dt><dd>${esc(nodeIface.mac || '—')}</dd>
        <dt>Direcciones</dt><dd>${nodeIps.length ? esc(nodeIps.join(', ')) : '—'}</dd>` : ''}
      </dl>
      <div class="insp-section">
        <h5>Acciones</h5>
        <div class="insp-actions">
          ${vm ? (running
            ? `<button class="btn btn-ghost btn-sm" data-action="vm-stop" data-name="${esc(vm.name)}">Detener</button>
               <button class="btn btn-ghost btn-sm" data-action="vm-serial" data-name="${esc(vm.name)}">Serial</button>
               <button class="btn btn-ghost btn-sm" data-action="vm-vnc" data-name="${esc(vm.name)}" ${vm.vnc ? '' : 'disabled title="VNC no disponible"'}>VNC</button>`
            : `<button class="btn btn-primary btn-sm" data-action="vm-start" data-name="${esc(vm.name)}">Iniciar</button>`)
            + `<button class="btn btn-ghost btn-sm" data-action="vm-iso" data-name="${esc(vm.name)}" ${running ? 'disabled title="Detén la VM para cambiar la ISO"' : ''}>Cambiar ISO</button>
               <button class="btn btn-ghost btn-sm" data-action="vm-snapshots" data-name="${esc(vm.name)}">Instantáneas</button>` : ''}
          ${isRouterNetns ? `<button class="btn btn-primary btn-sm" data-action="router-shell" data-name="${esc(node.ref_name)}">Shell del router</button>
            <button class="btn btn-ghost btn-sm" data-action="router-config" data-node="${esc(node.id)}">Configurar router</button>` : ''}
          ${node.backend === 'uplink' ? `<button class="btn btn-primary btn-sm" data-action="open-network">Ir a Red · autorizar uplink</button>` : `<button class="btn btn-ghost btn-sm" data-action="node-port-add" data-node="${esc(node.id)}">${node.backend === 'vm' ? 'Añadir NIC' : 'Añadir puerto'}</button>`}
          <button class="btn btn-danger btn-sm" data-action="node-delete" data-node="${esc(node.id)}" ${node.id === 'br:lab0' ? 'disabled title="El bridge base lab0 no se puede eliminar"' : ''}>Eliminar nodo</button>
        </div>
        ${isRouterNetns ? '<p class="form-hint">El shell abre una terminal interactiva dentro del netns del router. La configuración fija IPs por puerto, forwarding, ruta por defecto y NAT opcional.</p>' : ''}
        ${node.backend === 'uplink' ? '<p class="form-hint">Autoriza el uplink en <strong>Red</strong> (modo L2) y cablea este nodo a un router o switch. El extremo nluplink-l se coloca según ese cable.</p>' : ''}
      </div>
      <div class="insp-section">
        <h5>Puertos · ${ports.length}</h5>
        <div class="port-list">${portsHtml}</div>
        <p class="form-hint">Arrastra de un puerto a otro para cablear. IP y MAC se actualizan con el sondeo; en VMs la IP aparece cuando el host la observa por ARP/NDP.</p>
      </div>`;
  }

  // Envuelve el inspector existente (que cubre la vista «Bajo el capó»).
  const baseRenderInspector = NL.renderInspector;
  NL.renderInspector = () => {
    if (state.canvas === 'logical') return renderLogicalInspector();
    return baseRenderInspector();
  };

  /* ---------------- modales y acciones lógicas ---------------- */

  function subtypeOptions(kind, backend) {
    if (kind === 'equipment') {
      return [['pc', 'PC Linux'], ['server', 'Servidor'], ['cloud', 'Cloud-init (Debian/Ubuntu)'], ['alpine', 'Alpine Cloud (Tiny Cloud sin red)']];
    }
    if (backend === 'vm') return [['vm', 'VM']];
    if (kind === 'router') return [['netns', 'Router ligero (netns)']];
    if (kind === 'switch') return [['bridge', 'Switch bridge']];
    return [['uplink', 'Uplink']];
  }

  /** Modal para crear un nodo lógico (equipo, router híbrido o switch). */
  NL.openNodeModal = async () => {
    if (!state.currentLabId) return;
    try { await NL.refreshIsos(); } catch { /* lista disponible con lo que haya */ }
    const body = `
      <div class="form-grid">
        <label class="field">Tipo de nodo
          <select name="kind" id="nodeKind">
            <option value="equipment">Equipo (VM)</option>
            <option value="router">Router (VM o netns Linux)</option>
            <option value="switch">Switch (bridge Linux o VM)</option>
          </select>
        </label>
        <label class="field">Nombre<input name="name" required maxlength="32" placeholder="ej. r1, sw1, pc1" autocomplete="off"></label>
        <label class="field">Implementación<select name="backend" id="nodeBackend"></select></label>
        <label class="field">Subtipo<select name="subtype" id="nodeSubtype"></select></label>
        <label class="field">Puertos / NICs<input name="ports" id="nodePorts" type="number" min="1" max="8" value="1" required></label>
      </div>
      <div class="modal-section" id="nodeVmFields">
        <div class="modal-section-head"><h4>Recursos de la VM</h4></div>
        <div class="form-grid">
          <label class="field">Memoria (MiB)<input name="memory_mb" id="nodeMem" type="number" min="128" max="65536" step="64" value="512"></label>
          <label class="field">vCPUs<input name="cpus" id="nodeCpus" type="number" min="1" max="64" value="1"></label>
          <label class="field">Disco (GiB)<input name="disk_gb" id="nodeDisk" type="number" min="1" max="512" value="8"></label>
          <div class="field full">
            <label for="nodeIso">ISO de arranque (opcional)</label>
            <div class="field-row">
              <input name="iso" id="nodeIso" list="isoDatalist" placeholder="/home/netlab/isos/debian.iso" autocomplete="off" spellcheck="false">
              <button type="button" class="btn btn-ghost btn-sm" data-iso-upload="nodeIso" title="Subir un archivo .iso/.img al directorio de ISOs">Subir ISO…</button>
            </div>
            <datalist id="isoDatalist">${NL.isoDatalistHtml()}</datalist>
          </div>
          <div class="field full">
            <label for="nodeDiskImage">Imagen qcow2 base (opcional, Alpine Cloud tiny)</label>
            <div class="field-row">
              <input name="disk_image" id="nodeDiskImage" list="imageDatalist" placeholder="/home/netlab/isos/alpine-3.25.1-x86_64-limine-tiny-r0.qcow2" autocomplete="off" spellcheck="false">
              <button type="button" class="btn btn-ghost btn-sm" data-iso-upload="nodeDiskImage" title="Subir una imagen .qcow2 al directorio de ISOs">Subir qcow2…</button>
            </div>
            <datalist id="imageDatalist">${NL.imageDatalistHtml()}</datalist>
          </div>
        </div>
        <div class="form-grid hidden" id="nodeCloudFields">
          <label class="field" id="nodeCiUserField">Usuario cloud-init<input name="ci_user" id="nodeCiUser" value="root" maxlength="32" autocomplete="off" spellcheck="false"></label>
          <label class="field">Contraseña<span id="nodeCiPassReq" class="muted"> (opcional)</span><input name="ci_password" id="nodeCiPassword" type="password" maxlength="128" autocomplete="new-password"></label>
          <label class="field full" id="nodeCiKeyField">Clave SSH pública (opcional)<textarea name="ci_ssh_key" id="nodeCiKey" rows="2" maxlength="4096" placeholder="ssh-ed25519 AAAA…" spellcheck="false"></textarea></label>
          <p class="form-hint full" id="nodeCiHint">El perfil Alpine Tiny Cloud genera un seed cidata con hashed_passwd (SHA-512 crypt) y lock_passwd: false para root y alpine (ssh_pwauth: true) y arranque desatendido.</p>
        </div>
      </div>
      <p class="form-hint" id="nodeHint">El equipo es una VM QEMU/KVM con rol de equipo. El router puede ser VM (ISO propia) o router ligero en un netns Linux sin VM. El switch puede ser un bridge Linux o una VM switch.</p>`;

    const form = NL.openModal({
      title: 'Nuevo nodo lógico',
      desc: 'Se crea el nodo y su primitiva real dentro del netns del laboratorio.',
      body,
      submitLabel: 'Crear nodo',
      wide: true,
      onSubmit: async (_data, formEl) => {
        const kind = $('#nodeKind', formEl).value;
        const backend = $('#nodeBackend', formEl).value;
        const name = $('input[name="name"]', formEl).value.trim();
        if (!name) throw new Error('Indica un nombre para el nodo');
        const subtype = $('#nodeSubtype', formEl).value;
        const ports = Number($('#nodePorts', formEl).value);
        const payload = { name, kind, backend, subtype, ports };
        if (backend === 'vm') {
          payload.vm = {
            name,
            memory_mb: Number($('#nodeMem', formEl).value) || 512,
            cpus: Number($('#nodeCpus', formEl).value) || 1,
            disk_gb: Number($('#nodeDisk', formEl).value) || 8,
            iso: $('#nodeIso', formEl).value.trim() || null,
            disk_image: $('#nodeDiskImage', formEl).value.trim() || null,
            cloud_init: kind === 'equipment' && (subtype === 'cloud' || subtype === 'alpine') ? {
              user: $('#nodeCiUser', formEl).value.trim() || 'root',
              password: $('#nodeCiPassword', formEl).value || null,
              ssh_key: $('#nodeCiKey', formEl).value.trim() || null,
              profile: subtype === 'alpine' ? 'alpine-tiny' : 'cloud-init',
            } : null,
          };
          if (subtype === 'alpine') {
            if (!payload.vm.disk_image) throw new Error('Alpine Cloud necesita una imagen qcow2 base');
            if (!payload.vm.cloud_init.password) throw new Error('Alpine Tiny Cloud necesita una contraseña para root y alpine');
          }
        }
        const res = await api(`/api/labs/${enc(state.currentLabId)}/nodes`, { method: 'POST', body: payload });
        NL.toast('Nodo creado', 'ok', `${name} · ${kindLabel(kind)} · ${backendLabel(backend)}`);
        if (payload.vm) await NL.refreshIsos();
        state.selected = res.id ? { kind: 'lnode', id: res.id } : null;
        await NL.refreshState(false);
      },
    });

    const syncFields = () => {
      const kind = $('#nodeKind', form).value;
      const backendSel = $('#nodeBackend', form);
      const prevBackend = backendSel.value;
      const backends = kind === 'equipment'
        ? [['vm', 'VM QEMU/KVM']]
        : kind === 'router'
          ? [['netns', 'Router ligero (netns Linux)'], ['vm', 'VM router (ISO propia)']]
          : [['bridge', 'Switch bridge (Linux)'], ['vm', 'Switch VM (ISO propia)']];
      backendSel.innerHTML = backends.map(([v, l]) => `<option value="${v}">${l}</option>`).join('');
      if (backends.some(([v]) => v === prevBackend)) backendSel.value = prevBackend;
      const backend = backendSel.value;
      const subs = subtypeOptions(kind, backend);
      const subSel = $('#nodeSubtype', form);
      const prevSub = subSel.value;
      subSel.innerHTML = subs.map(([v, l]) => `<option value="${v}">${l}</option>`).join('');
      if (subs.some(([v]) => v === prevSub)) subSel.value = prevSub;
      const ports = $('#nodePorts', form);
      if (!ports.dataset.touched) {
        ports.value = kind === 'equipment' ? '1' : kind === 'router' ? '2' : '4';
      }
      ports.max = backend === 'bridge' ? '32' : '8';
      $('#nodeVmFields', form).classList.toggle('hidden', backend !== 'vm');
      if (backend !== 'vm') {
        $('#nodeIso', form).value = '';
        $('#nodeDiskImage', form).value = '';
      }
      const sub = $('#nodeSubtype', form).value;
      const cloudLike = backend === 'vm' && kind === 'equipment' && (sub === 'cloud' || sub === 'alpine');
      const alpine = sub === 'alpine';
      $('#nodeCloudFields', form).classList.toggle('hidden', !cloudLike);
      $('#nodeCiUserField', form).classList.toggle('hidden', alpine);
      $('#nodeCiKeyField', form).classList.toggle('hidden', alpine);
      $('#nodeCiPassReq', form).textContent = alpine ? ' (obligatoria)' : ' (opcional)';
      if (sub === 'alpine' || sub === 'cloud') $('#nodeCiUser', form).value = 'root';
    };
    $('#nodeKind', form).addEventListener('change', () => {
      $('#nodePorts', form).dataset.touched = '';
      syncFields();
    });
    $('#nodeBackend', form).addEventListener('change', syncFields);
    $('#nodeSubtype', form).addEventListener('change', syncFields);
    $('#nodePorts', form).addEventListener('input', (e) => { e.target.dataset.touched = '1'; });
    syncFields();
  };

  /** Modal para configurar un router netns (IPs por puerto, forwarding, NAT, gateway). */
  NL.openRouterConfigModal = (nodeId) => {
    const node = findNode(nodeId);
    if (!node || node.backend !== 'netns') return;
    const cfg = node.router || { forwarding: true, nat: false, default_gateway: null, wan_port: null };
    const portInputs = (node.ports || []).map((p) => `
      <label class="field">${esc(p.name || p.id)} <span class="muted">(${esc(p.id)})</span>
        <input name="ip_${esc(p.id)}" data-port-ip="${esc(p.id)}" placeholder="10.0.0.1/24" value="${esc(p.ipv4 || '')}" autocomplete="off" spellcheck="false">
      </label>`).join('');
    const wanOptions = (node.ports || []).map((p) => `<option value="${esc(p.id)}" ${p.id === cfg.wan_port ? 'selected' : ''}>${esc(p.name || p.id)} (${esc(p.id)})</option>`).join('');
    const body = `
      <div class="form-grid">
        <label class="field full">Puertos e IPv4 (CIDR)<div class="form-grid">${portInputs || '<p class="form-hint">Sin puertos.</p>'}</div></label>
        <label class="inline-check"><input type="checkbox" name="forwarding" ${cfg.forwarding ? 'checked' : ''}> Activar reenvío IPv4 (ip_forward)</label>
        <label class="inline-check"><input type="checkbox" name="nat" ${cfg.nat ? 'checked' : ''}> Activar NAT (MASQUERADE) en el puerto WAN</label>
        <label class="field">Puerto WAN<select name="wan_port"><option value="">— ninguno —</option>${wanOptions}</select></label>
        <label class="field">Ruta por defecto (gateway)<input name="default_gateway" value="${esc(cfg.default_gateway || '')}" placeholder="10.213.x.1" autocomplete="off" spellcheck="false"></label>
      </div>
      <p class="form-hint">Se aplica dentro del netns del router. Los puertos sin IPv4 quedan solo L2 (por ejemplo, un trunk). El NAT usa iptables dentro del netns del router.</p>`;
    NL.openModal({
      title: `Configurar router ${node.name}`,
      desc: 'Direcciones IPv4 por puerto, forwarding, ruta por defecto y NAT opcional.',
      body,
      submitLabel: 'Aplicar configuración',
      wide: true,
      onSubmit: async (_data, formEl) => {
        const ports = (node.ports || []).map((p) => {
          const input = formEl.querySelector(`[data-port-ip="${p.id}"]`);
          return { id: p.id, ipv4: input && input.value.trim() ? input.value.trim() : null };
        });
        const config = {
          forwarding: $('input[name="forwarding"]', formEl).checked,
          nat: $('input[name="nat"]', formEl).checked,
          default_gateway: $('input[name="default_gateway"]', formEl).value.trim() || null,
          wan_port: $('select[name="wan_port"]', formEl).value || null,
        };
        await api(`/api/labs/${enc(state.currentLabId)}/nodes/${enc(node.ref_name)}/config`, { method: 'POST', body: { config, ports } });
        NL.toast('Router configurado', 'ok', node.name);
        await NL.refreshState(false);
      },
    });
  };

  /** Confirma y elimina un nodo lógico (y su primitiva/cables). */
  NL.confirmDeleteNode = (nodeId) => {
    const node = findNode(nodeId);
    if (!node) return;
    NL.openModal({
      title: `Eliminar nodo ${node.name}`,
      desc: 'Se desconectan sus cables y se elimina su primitiva (VM, router netns o bridge).',
      body: `<p class="form-hint">Tipo: <strong>${esc(kindLabel(node.kind))}</strong> · implementación: <strong>${esc(backendLabel(node.backend))}</strong>.</p>`,
      submitLabel: 'Eliminar nodo',
      danger: true,
      onSubmit: async () => {
        await api(`/api/labs/${enc(state.currentLabId)}/nodes/${enc(nodeId)}`, { method: 'DELETE' });
        state.selected = null;
        NL.toast('Nodo eliminado', 'ok', node.name);
        await NL.refreshState(false);
      },
    });
  };

  /** Añade un puerto/NIC al nodo y refresca. */
  NL.addNodePort = async (nodeId) => {
    try {
      const res = await api(`/api/labs/${enc(state.currentLabId)}/nodes/${enc(nodeId)}/ports`, { method: 'POST', body: {} });
      NL.toast('Puerto añadido', 'ok', res.port || '');
      await NL.refreshState(false);
    } catch (err) {
      NL.toast('No se pudo añadir el puerto', 'err', err.message);
    }
  };

  /** Confirma y quita un puerto libre del nodo. */
  NL.deleteNodePort = (nodeId, portId) => {
    const node = findNode(nodeId);
    const port = findPort(node, portId);
    NL.openModal({
      title: `Quitar puerto ${portId}`,
      desc: `${node?.name || nodeId}: se elimina el puerto lógico${port?.ifname ? ` y su interfaz ${port.ifname}` : ''}.`,
      submitLabel: 'Quitar puerto',
      danger: true,
      onSubmit: async () => {
        await api(`/api/labs/${enc(state.currentLabId)}/nodes/${enc(nodeId)}/ports/${enc(portId)}`, { method: 'DELETE' });
        NL.toast('Puerto eliminado', 'ok', portId);
        await NL.refreshState(false);
      },
    });
  };

  /** Confirma y elimina un cable lógico, liberando sus primitivas y puertos. */
  NL.confirmDeleteCable = (cableId) => {
    const cable = cablesOf().find((c) => c.id === cableId);
    if (!cable) return;
    const na = findNode(cable.a.node);
    const nb = findNode(cable.b.node);
    const label = `${na?.name || cable.a.node}:${cable.a.port} ↔ ${nb?.name || cable.b.node}:${cable.b.port}`;
    NL.openModal({
      title: 'Eliminar cable',
      desc: `${label}: se retiran el veth, tap o bridge auxiliar asociados; las NICs y puertos quedan libres.`,
      submitLabel: 'Eliminar cable',
      danger: true,
      onSubmit: async () => {
        await api(`/api/labs/${enc(state.currentLabId)}/cables/${enc(cableId)}`, { method: 'DELETE' });
        if (state.selected?.kind === 'cable' && state.selected.id === cableId) state.selected = null;
        NL.toast('Cable eliminado', 'ok', label);
        await NL.refreshState(false);
      },
    });
  };

  /* ---------------- edición «Bajo el capó» (veth / VLAN) ---------------- */

  NL.openVethModal = () => {
    if (!state.currentLabId) return;
    NL.openModal({
      title: 'Nuevo enlace veth',
      desc: 'Crea un par veth dentro del netns del laboratorio.',
      body: `<div class="form-grid">
        <label class="field">Extremo A<input name="name" required maxlength="15" placeholder="veth-a" autocomplete="off"></label>
        <label class="field">Extremo B<input name="peer" required maxlength="15" placeholder="veth-b" autocomplete="off"></label>
      </div>`,
      submitLabel: 'Crear veth',
      onSubmit: async (data) => {
        await api(`/api/labs/${enc(state.currentLabId)}/links`, { method: 'POST', body: { name: data.name.trim(), peer: data.peer.trim() } });
        NL.toast('Enlace veth creado', 'ok', `${data.name.trim()} ↔ ${data.peer.trim()}`);
        await NL.refreshState(false);
      },
    });
  };

  NL.openVlanModal = () => {
    if (!state.currentLabId) return;
    const ifaces = state.data?.interfaces || [];
    const opts = ifaces.map((i) => `<option value="${esc(i.name)}">${esc(i.name)} (${esc(i.kind)})</option>`).join('');
    NL.openModal({
      title: 'Nueva VLAN 802.1Q',
      desc: 'Crea una subinterfaz VLAN sobre una interfaz del netns.',
      body: `<div class="form-grid">
        <label class="field">Interfaz padre<select name="parent" required>${opts}</select></label>
        <label class="field">VLAN ID<input name="id" type="number" min="1" max="4094" required placeholder="100"></label>
      </div>`,
      submitLabel: 'Crear VLAN',
      onSubmit: async (data) => {
        const id = Number(data.id);
        await api(`/api/labs/${enc(state.currentLabId)}/vlans`, { method: 'POST', body: { parent: data.parent, id, name: null } });
        NL.toast('VLAN creada', 'ok', `${data.parent}.${id}`);
        await NL.refreshState(false);
      },
    });
  };
})();

/**
 * NetLab Workstation — vistas de contenido (Máquinas, Red, Terminal,
 * Auditoría, Ajustes) y modales de laboratorio, bridge, VM, snapshots e ISO.
 */
/* NetLab Workstation — vistas (máquinas, red, terminal, auditoría, ajustes) y modales */
(() => {
  'use strict';

  const NL = window.NL;
  const { $, $$, esc, state, api, enc, ICONS } = NL;

  /** Plantillas de VM ofrecidas en el modal de creación (valores por defecto). */
  const VM_TEMPLATES = {
    custom: { label: 'Personalizado', memory_mb: 512, cpus: 1, disk_gb: 8, ci: false, user: 'root' },
    linux: { label: 'Linux ligero', memory_mb: 512, cpus: 1, disk_gb: 8, ci: false, user: 'root' },
    cloud: { label: 'Debian/Ubuntu cloud (cloud-init)', memory_mb: 1024, cpus: 1, disk_gb: 10, ci: true, user: 'root' },
    alpine: { label: 'Alpine Cloud (qcow2 + Tiny Cloud sin red)', memory_mb: 1024, cpus: 2, disk_gb: 2, ci: true, alpine: true, user: 'root' },
    router: { label: 'Router / firewall', memory_mb: 512, cpus: 2, disk_gb: 4, ci: false, user: 'root' },
    server: { label: 'Servidor', memory_mb: 2048, cpus: 2, disk_gb: 20, ci: false, user: 'root' },
  };
  NL.VM_TEMPLATES = VM_TEMPLATES;

  /**
   * Badge HTML con el estado (running/stopped/error) de una VM o interfaz.
   * La clase conserva el valor técnico para el color; el texto va en español.
   */
  const badge = (s) => `<span class="badge ${esc(s)}" title="${esc(s)}">${esc(NL.stateLabel(s))}</span>`;
  /** Busca una VM del estado actual por nombre. */
  const vmByName = (name) => (state.data?.vms || []).find((v) => v.name === name);
  /** Lista de NICs de una VM, con compatibilidad para VMs de una sola NIC. */
  const nicList = (vm) => ((vm.nics && vm.nics.length) ? vm.nics : [{ index: 0, bridge: vm.bridge, mac: vm.mac, tap: vm.tap }]);

  /* ---------------- tablas / vistas ---------------- */

  /** Pinta la tabla de VMs y su estado en la vista «Máquinas». */
  NL.renderMachines = () => {
    const body = $('#machinesBody');
    if (!body) return;
    const vms = state.data?.vms || [];
    if (!vms.length) {
      body.innerHTML = '<tr class="empty-row"><td colspan="6">Sin máquinas virtuales. Crea una con «Nueva VM».</td></tr>';
      return;
    }
    body.innerHTML = vms.map((vm) => {
      const running = vm.state === 'running';
      const nics = nicList(vm);
      return `<tr>
        <td><strong>${esc(vm.name)}</strong>${vm.cloud_init ? ` <span class="tag">${vm.cloud_init_profile === 'alpine-tiny' ? 'Tiny Cloud' : 'cloud-init'}</span>` : ''}${vm.offline ? ' <span class="tag">sin red</span>' : ''}${vm.error ? `<div class="err-text">${esc(NL.truncate(vm.error, 140))}</div>` : ''}</td>
        <td>${badge(vm.state)}</td>
        <td class="mono">${esc(nics.map((n) => n.bridge).join(', ') || '—')}</td>
        <td class="mono">${esc(nics.map((n) => n.mac).join(' · ') || '—')}</td>
        <td class="mono">${vm.memory_mb} MiB · ${vm.cpus} vCPU · ${vm.disk_gb} GiB</td>
        <td><div class="table-actions">
          ${running
            ? `<button class="btn btn-ghost btn-sm" data-action="vm-stop" data-name="${esc(vm.name)}">Detener</button>`
            : `<button class="btn btn-primary btn-sm" data-action="vm-start" data-name="${esc(vm.name)}">Iniciar</button>`}
          <button class="btn btn-ghost btn-sm" data-action="vm-serial" data-name="${esc(vm.name)}" ${running ? '' : 'disabled title="Inicia la VM primero"'}>Serial</button>
          <button class="btn btn-ghost btn-sm" data-action="vm-vnc" data-name="${esc(vm.name)}" ${running && vm.vnc ? '' : 'disabled title="VNC requiere la VM en ejecución"'}>VNC</button>
          <button class="btn btn-ghost btn-sm" data-action="vm-snapshots" data-name="${esc(vm.name)}">Snapshots</button>
          <button class="btn btn-ghost btn-sm" data-action="vm-delete" data-name="${esc(vm.name)}">Eliminar</button>
        </div></td>
      </tr>`;
    }).join('');
  };

  /** Pinta la vista «Red»: bridges, interfaces y VMs conectadas. */
  NL.renderNetwork = () => {
    const bridgesBody = $('#bridgesBody');
    const ifacesBody = $('#interfacesBody');
    if (!bridgesBody || !ifacesBody) return;
    const bridges = state.data?.bridges || [];
    const ifaces = state.data?.interfaces || [];
    bridgesBody.innerHTML = bridges.length ? bridges.map((b) => `<tr>
      <td><strong>${esc(b.name)}</strong></td>
      <td>${badge(b.state)}</td>
      <td class="mono">${esc(b.ports.length ? b.ports.join(', ') : '—')}</td>
      <td><div class="table-actions"><button class="btn btn-ghost btn-sm" data-action="bridge-delete" data-name="${esc(b.name)}" ${b.ports.length ? 'disabled title="Quita primero los puertos"' : ''}>Eliminar</button></div></td>
    </tr>`).join('') : '<tr class="empty-row"><td colspan="4">Sin bridges.</td></tr>';

    ifacesBody.innerHTML = ifaces.length ? ifaces.map((i) => {
      const canDelete = !['loopback', 'tap', 'bridge', 'ethernet'].includes(i.kind);
      return `<tr>
        <td class="mono">${esc(i.name)}</td>
        <td><span class="tag">${esc(i.kind)}</span></td>
        <td>${badge(i.state)}</td>
        <td class="mono">${esc(i.addresses.length ? i.addresses.join(', ') : '—')}${i.master ? `<div class="muted-cell">→ ${esc(i.master)}</div>` : ''}</td>
        <td><div class="table-actions">${canDelete ? `<button class="btn btn-ghost btn-sm" data-action="link-delete" data-name="${esc(i.name)}">Eliminar</button>` : ''}</div></td>
      </tr>`;
    }).join('') : '<tr class="empty-row"><td colspan="5">Sin interfaces.</td></tr>';
  };

  /** Pinta la lista de VMs en ejecución con accesos a consola serial y VNC. */
  NL.renderTerminalVms = () => {
    const body = $('#termVmsBody');
    if (!body) return;
    const vms = state.data?.vms || [];
    if (!vms.length) {
      body.innerHTML = '<tr class="empty-row"><td colspan="4">Sin VMs todavía. Crea una en «Nueva VM».</td></tr>';
      return;
    }
    body.innerHTML = vms.map((vm) => {
      const running = vm.state === 'running';
      const labId = state.currentLabId;
      const serialOpen = NL.hasPanel(`serial:${labId}:${vm.name}`);
      const vncOpen = NL.hasPanel(`vnc:${labId}:${vm.name}`);
      return `<tr>
        <td><strong>${esc(vm.name)}</strong>${vm.cloud_init ? ` <span class="tag">${vm.cloud_init_profile === 'alpine-tiny' ? 'Tiny Cloud' : 'cloud-init'}</span>` : ''}${vm.offline ? ' <span class="tag">sin red</span>' : ''}</td>
        <td>${badge(vm.state)}</td>
        <td class="mono">${running ? 'serial viva' : 'detenida'} · ${vm.vnc ? 'VNC listo' : 'VNC no disponible'}${serialOpen ? ' · <span class="panel-badge">panel serial abierto</span>' : ''}${vncOpen ? ' · <span class="panel-badge">panel VNC abierto</span>' : ''}</td>
        <td><div class="table-actions">
          <button class="btn btn-primary btn-sm" data-action="vm-serial" data-name="${esc(vm.name)}" ${running ? '' : 'disabled title="Inicia la VM primero"'}>${serialOpen ? 'Enfocar serial' : 'Abrir panel serial'}</button>
          <button class="btn btn-ghost btn-sm" data-action="vm-vnc" data-name="${esc(vm.name)}" ${running && vm.vnc ? '' : 'disabled title="VNC requiere la VM en ejecución"'}>${vncOpen ? 'Enfocar VNC' : 'Abrir panel VNC'}</button>
        </div></td>
      </tr>`;
    }).join('');
  };

  /** Pinta la tabla de eventos de auditoría del laboratorio. */
  NL.renderAudit = () => {
    const body = $('#auditBody');
    if (!body) return;
    const events = state.data?.events || [];
    if (!events.length) {
      body.innerHTML = '<tr class="empty-row"><td colspan="4">Sin eventos de auditoría todavía.</td></tr>';
      return;
    }
    body.innerHTML = events.map((e) => `<tr>
      <td class="mono">${esc(NL.fmtTime(e.ts))}</td>
      <td class="mono">${esc(e.action)}</td>
      <td>${e.ok ? '<span class="badge up">ok</span>' : '<span class="badge error">error</span>'}</td>
      <td><span class="mono audit-detail">${esc(NL.truncate(e.detail, 220))}</span></td>
    </tr>`).join('');
  };

  /* ---------------- ajustes / ISOs / preflight ---------------- */

  /** Pinta las ISOs recientes bajo el campo de directorio en Ajustes. */
  NL.renderIsoRecent = () => {
    const box = $('#isoRecentList');
    if (!box) return;
    const { recent } = NL.isoEntries();
    if (!recent.length) {
      box.innerHTML = '<p class="form-hint">Aún no hay ISOs recordadas. Se recuerdan al crear una VM o cambiar su ISO.</p>';
      return;
    }
    box.innerHTML = `<h4>ISOs recientes</h4>${recent.map((i) => `<span class="iso-chip ${i.exists === false ? 'missing' : ''}" title="${esc(i.path)}">${esc(i.name)}${i.exists === false ? ' · no encontrada' : ''}</span>`).join('')}`;
  };

  /** Consulta `GET /api/isos` y repinta las listas de ISOs. */
  NL.refreshIsos = async () => {
    try {
      state.isos = await api('/api/isos');
      const info = $('#isoDirInfo');
      if (info) {
        const { recent, dir, error, iso_dir } = NL.isoEntries();
        const images = NL.imageEntries();
        if (!iso_dir) {
          info.textContent = 'Sin directorio configurado. Las ISOs recientes siguen disponibles en el desplegable.';
        } else {
          info.textContent = `Directorio activo: ${iso_dir} · ${dir.length} ISO(s) y ${images.length} imagen(es) qcow2 en el directorio · ${recent.length} reciente(s).${error ? ` ${error}` : ''}`;
        }
      }
      NL.renderIsoRecent();
      NL.renderIsoDatalist();
      NL.renderImageDatalist();
    } catch (err) {
      const info = $('#isoDirInfo');
      if (info) info.textContent = `No se pudieron leer las ISOs: ${err.message}`;
    }
  };

  /**
   * Sube una ISO o imagen qcow2 al directorio de ISOs configurado mediante
   * `POST /api/isos/upload` y refresca los desplegables. Si se pasa `inputEl`,
   * rellena ese campo con la ruta resultante.
   */
  NL.uploadIso = async (file, inputEl) => {
    if (!file) return null;
    if (!file.size) {
      NL.toast('Archivo vacío', 'err', file.name);
      return null;
    }
    const ext = (file.name.split('.').pop() || '').toLowerCase();
    if (!['iso', 'img', 'qcow2'].includes(ext)) {
      NL.toast('Formato no admitido', 'err', 'Usa una imagen .iso, .img o .qcow2');
      return null;
    }
    NL.toast('Subiendo imagen…', 'ok', `${file.name} · ${NL.fmtBytes(file.size)}`);
    try {
      const res = await api(`/api/isos/upload?name=${enc(file.name)}`, { method: 'POST', body: file });
      if (inputEl) inputEl.value = res.path;
      await NL.refreshIsos();
      NL.toast('Imagen cargada', 'ok', `${res.name} · ${NL.fmtBytes(res.size)}`);
      return res.path;
    } catch (err) {
      NL.toast('No se pudo cargar la imagen', 'err', err.message);
      return null;
    }
  };

  /** Abre el selector de archivos y sube la imagen elegida al campo `inputId`. */
  NL.pickIsoFor = (inputId) => {
    let picker = document.getElementById('isoPickerInput');
    if (!picker) {
      picker = document.createElement('input');
      picker.type = 'file';
      picker.id = 'isoPickerInput';
      picker.hidden = true;
      document.body.appendChild(picker);
    }
    picker.accept = inputId.toLowerCase().includes('diskimage') ? '.qcow2' : '.iso,.img';
    picker.onchange = async () => {
      const file = picker.files && picker.files[0];
      picker.value = '';
      if (file) await NL.uploadIso(file, document.getElementById(inputId));
    };
    picker.click();
  };

  /** Carga los ajustes vigentes y rellena el campo de directorio de ISOs. */
  NL.loadSettings = async () => {
    try {
      const s = await api('/api/settings');
      state.settings = s;
      const input = $('#isoDirInput');
      if (input) input.value = s.iso_dir || '';
    } catch (err) {
      NL.toast('No se pudo leer la configuración', 'err', err.message);
    }
    await NL.refreshIsos();
  };

  /** Ejecuta las comprobaciones previas del entorno y las muestra en Ajustes. */
  NL.loadPreflight = async () => {
    const list = $('#checkList');
    if (!list) return;
    list.innerHTML = '<li class="muted">Ejecutando comprobaciones…</li>';
    try {
      const res = await api('/api/preflight');
      const checks = res.checks || [];
      list.innerHTML = checks.map((c) => `<li>
        <span class="check-mark ${c.ok ? 'ok' : 'fail'}">${c.ok ? '✓' : '✕'}</span>
        <div class="check-text"><strong>${esc(c.name)}${c.required ? '' : ' <span class="tag">opcional</span>'}</strong><span>${esc(c.detail)}</span></div>
      </li>`).join('');
    } catch (err) {
      list.innerHTML = `<li><span class="check-mark fail">✕</span><div class="check-text"><strong>Preflight falló</strong><span>${esc(err.message)}</span></div></li>`;
    }
  };

  /** Lista las instantáneas de topología guardadas para el laboratorio actual. */
  NL.renderTopologySnaps = async () => {
    const box = $('#topoSnapList');
    if (!box) return;
    const id = state.currentLabId;
    if (!id) {
      box.innerHTML = '<p class="muted">Selecciona un laboratorio.</p>';
      return;
    }
    try {
      const res = await api(`/api/labs/${enc(id)}/topology-snapshots`);
      if (state.currentLabId !== id) return;
      state.topoSnaps = res.snapshots || [];
      if (!state.topoSnaps.length) {
        box.innerHTML = '<p class="muted">Sin instantáneas guardadas para este laboratorio.</p>';
        return;
      }
      box.innerHTML = state.topoSnaps.map((s) => `<div class="snap-row">
        <div><strong>${esc(s.name)}</strong><span class="muted">${esc(NL.fmtTime(s.saved_at))} · ${s.bridges} bridge(s) · ${s.vms} VM(s)</span></div>
        <div class="snap-row-actions"><button class="btn btn-ghost btn-sm" data-action="topo-restore" data-name="${esc(s.name)}">Restaurar en lab nuevo</button></div>
      </div>`).join('');
    } catch (err) {
      box.innerHTML = `<p class="err-text">${esc(err.message)}</p>`;
    }
  };

  /* ---------------- modales de laboratorio / red ---------------- */

  /** Modal para crear un laboratorio nuevo (nombre). */
  NL.openNewLabModal = () => {
    NL.openModal({
      title: 'Nuevo laboratorio',
      desc: 'Se crea un netns aislado con su bridge lab0. Nada del host es visible salvo que autorices un uplink.',
      body: '<label class="field">Nombre del laboratorio<input name="name" required maxlength="48" placeholder="Prácticas de routing"></label>',
      submitLabel: 'Crear laboratorio',
      onSubmit: async (data) => {
        const lab = await api('/api/labs', { method: 'POST', body: { name: data.name } });
        NL.toast('Laboratorio creado', 'ok', lab.name);
        await NL.refreshLabs();
        await NL.selectLab(lab.id);
      },
    });
  };

  /** Modal para crear un bridge de usuario en el netns. */
  NL.openBridgeModal = () => {
    if (!state.currentLabId) return;
    NL.openModal({
      title: 'Nuevo bridge',
      desc: 'Switch L2 dentro del netns del laboratorio.',
      body: '<label class="field">Nombre del bridge<input name="name" required maxlength="15" placeholder="sw1"></label>',
      submitLabel: 'Crear bridge',
      onSubmit: async (data) => {
        await api(`/api/labs/${enc(state.currentLabId)}/bridges`, { method: 'POST', body: { name: data.name } });
        NL.toast('Bridge creado', 'ok', data.name);
        await NL.refreshState(false);
      },
    });
  };

  /** Confirma y elimina un bridge (falla si tiene puertos activos). */
  NL.confirmDeleteBridge = (name) => {
    NL.openModal({
      title: `Eliminar bridge ${name}`,
      desc: 'Se borra el bridge del netns del laboratorio. Debe estar sin puertos.',
      submitLabel: 'Eliminar bridge',
      danger: true,
      onSubmit: async () => {
        await api(`/api/labs/${enc(state.currentLabId)}/bridges/${enc(name)}`, { method: 'DELETE' });
        if (state.selected?.kind === 'bridge' && state.selected.name === name) state.selected = null;
        NL.toast('Bridge eliminado', 'ok', name);
        await NL.refreshState(false);
      },
    });
  };

  /** Confirma y elimina una interfaz del netns (veth, VLAN o tap). */
  NL.confirmDeleteIface = (name) => {
    NL.openModal({
      title: `Eliminar interfaz ${name}`,
      desc: 'Se elimina el enlace (veth o VLAN) dentro del netns del laboratorio.',
      submitLabel: 'Eliminar interfaz',
      danger: true,
      onSubmit: async () => {
        await api(`/api/labs/${enc(state.currentLabId)}/links/${enc(name)}`, { method: 'DELETE' });
        if (state.selected?.kind === 'iface' && state.selected.name === name) state.selected = null;
        NL.toast('Interfaz eliminada', 'ok', name);
        await NL.refreshState(false);
      },
    });
  };

  /** Confirma y elimina una VM (apagándola antes si hace falta). */
  NL.confirmDeleteVm = (name) => {
    NL.openModal({
      title: `Eliminar ${name}`,
      desc: 'La VM se detendrá y se quitará del laboratorio.',
      body: `<p class="form-hint">Se borrará el disco qcow2 salvo que marques conservarlo (el archivo permanece en el laboratorio, pero la VM desaparece de la lista).</p>
        <label class="inline-check"><input type="checkbox" name="keep_disk"> Conservar el disco qcow2</label>`,
      submitLabel: 'Eliminar VM',
      danger: true,
      onSubmit: async (fd) => {
        await api(`/api/labs/${enc(state.currentLabId)}/vms/${enc(name)}?keep_disk=${fd.keep_disk ? 'true' : 'false'}`, { method: 'DELETE' });
        if (state.selected?.kind === 'vm' && state.selected.name === name) state.selected = null;
        const labId = state.currentLabId;
        NL.closePanel(`serial:${labId}:${name}`);
        NL.closePanel(`vnc:${labId}:${name}`);
        NL.toast('VM eliminada', 'ok', name);
        await NL.refreshState(false);
      },
    });
  };

  /* ---------------- modal de ISO de arranque ---------------- */

  /**
   * Abre el modal para cambiar o retirar la ISO de arranque de una VM.
   * Refresca el listado antes de abrir para incluir ISOs recientes y del
   * directorio configurado. Con la VM en marcha no se permite el cambio.
   */
  NL.openIsoModal = async (name) => {
    const vm = vmByName(name);
    if (!vm) {
      NL.toast('VM no encontrada', 'err', name);
      return;
    }
    if (vm.state === 'running') {
      NL.toast('Detén la VM para cambiar la ISO', 'err', `${name} está en marcha`);
      return;
    }
    try { await NL.refreshIsos(); } catch { /* se usa el listado en caché */ }
    const current = vm.iso ? NL.baseName(vm.iso) : 'Sin ISO (arranque desde disco)';
    NL.openModal({
      title: `ISO de arranque de ${name}`,
      desc: 'La ISO se conecta como CD-ROM de solo lectura. El cambio se aplica en el próximo arranque.',
      submitLabel: 'Aplicar ISO',
      wide: true,
      body: `
        <p class="form-hint">ISO actual: <span class="mono">${esc(current)}</span>${vm.iso ? `<span class="mono muted"> · ${esc(vm.iso)}</span>` : ''}</p>
        <div class="form-grid">
          <label class="field full">Elegir del listado
            <select name="iso">${NL.isoOptions(vm.iso)}</select>
          </label>
          <label class="field full">…o escribir una ruta
            <input name="iso_path" list="isoDatalist" placeholder="/home/netlab/isos/debian.iso" autocomplete="off" spellcheck="false">
            <datalist id="isoDatalist">${NL.isoDatalistHtml()}</datalist>
          </label>
        </div>
        <p class="form-hint">Si escribes una ruta, tiene prioridad sobre el listado. Deja ambos vacíos para arrancar desde el disco.</p>`,
      onSubmit: async (data) => {
        const iso = (data.iso_path || '').trim() || data.iso || '';
        await api(`/api/labs/${enc(state.currentLabId)}/vms/${enc(name)}/iso`, { method: 'POST', body: { iso: iso || null } });
        await NL.refreshIsos();
        NL.toast(iso ? 'ISO actualizada' : 'ISO retirada', 'ok', iso ? NL.baseName(iso) : name);
        await NL.refreshState(false);
      },
    });
  };

  /* ---------------- modal de VM (multi-NIC, MAC, plantilla, cloud-init) ---------------- */

  /** Fila HTML de una NIC en el formulario de VM (selector de bridge y MAC). */
  function nicRowHtml(index, bridge, mac, bridges, canRemove) {
    const opts = bridges.map((b) => `<option value="${esc(b.name)}" ${b.name === bridge ? 'selected' : ''}>${esc(b.name)}</option>`).join('');
    return `<div class="nic-edit-row" data-nic-row>
      <span class="nic-index">NIC ${index}</span>
      <select class="nic-edit-bridge" aria-label="Bridge de NIC ${index}">${opts}</select>
      <input class="nic-edit-mac" placeholder="MAC auto (52:54:…)" maxlength="17" spellcheck="false" aria-label="MAC de NIC ${index}" value="${esc(mac || '')}">
      <button type="button" class="icon-btn nic-remove" data-remove-nic title="Quitar NIC" aria-label="Quitar NIC" ${canRemove ? '' : 'disabled'}>×</button>
    </div>`;
  }

  /** Modal de creación de VM: plantillas, CPU/RAM/disco, NICs, ISO y cloud-init. */
  NL.openVmModal = async (presetBridge = null) => {
    if (!state.currentLabId) return;
    try {
      await NL.refreshIsos();
    } catch { /* el desplegable queda con lo que haya */ }
    const bridges = state.data?.bridges || [];
    if (!bridges.length) {
      NL.toast('No hay bridges en el laboratorio', 'err');
      return;
    }
    const defBridge = bridges.some((b) => b.name === presetBridge) ? presetBridge : bridges[0].name;
    const tplOptions = Object.entries(VM_TEMPLATES).map(([k, t]) => `<option value="${k}">${esc(t.label)}</option>`).join('');
    const body = `
      <div class="form-grid">
        <label class="field">Nombre de la VM<input name="name" required maxlength="24" placeholder="vm1" autocomplete="off"></label>
        <label class="field">Plantilla<select id="vmTemplate">${tplOptions}</select></label>
        <label class="field">Memoria (MiB)<input name="memory_mb" id="vmMem" type="number" min="128" max="65536" step="64" value="512" required></label>
        <label class="field">vCPUs<input name="cpus" id="vmCpus" type="number" min="1" max="64" value="1" required></label>
        <label class="field">Disco (GiB)<input name="disk_gb" id="vmDisk" type="number" min="1" max="512" value="8" required></label>
        <div class="field full">
          <label for="vmIso">ISO de arranque (desplegable o ruta)</label>
          <div class="field-row">
            <input name="iso" id="vmIso" list="isoDatalist" placeholder="/home/netlab/isos/debian.iso o elige una" autocomplete="off" spellcheck="false">
            <button type="button" class="btn btn-ghost btn-sm" data-iso-upload="vmIso" title="Subir un archivo .iso/.img al directorio de ISOs">Subir ISO…</button>
          </div>
          <datalist id="isoDatalist">${NL.isoDatalistHtml()}</datalist>
        </div>
        <div class="field full">
          <label for="vmDiskImage">Imagen qcow2 base (opcional, p. ej. Alpine Cloud tiny)</label>
          <div class="field-row">
            <input name="disk_image" id="vmDiskImage" list="imageDatalist" placeholder="/home/netlab/isos/alpine-3.25.1-x86_64-limine-tiny-r0.qcow2" autocomplete="off" spellcheck="false">
            <button type="button" class="btn btn-ghost btn-sm" data-iso-upload="vmDiskImage" title="Subir una imagen .qcow2 al directorio de ISOs">Subir qcow2…</button>
          </div>
          <datalist id="imageDatalist">${NL.imageDatalistHtml()}</datalist>
        </div>
        <p class="form-hint full">Si indicas una imagen qcow2 se copia como disco de la VM (el archivo original no se modifica) y se ignora el tamaño de disco nuevo.</p>
      </div>
      <div class="modal-section">
        <label class="inline-check"><input type="checkbox" id="vmOffline"> VM aislada sin red (arranca con <span class="mono">-nic none</span>)</label>
      </div>
      <div class="modal-section">
        <div class="modal-section-head"><h4>Interfaces de red</h4><button type="button" class="btn btn-ghost btn-sm" id="addNicBtn">+ Añadir NIC</button></div>
        <div id="nicRows">${nicRowHtml(0, defBridge, '', bridges, false)}</div>
        <p class="form-hint">Hasta 8 NICs por VM. Si dejas la MAC vacía se genera una local estable (52:54:00:…). El primer octeto debe ser par (unicast).</p>
      </div>
      <div class="modal-section">
        <label class="inline-check"><input type="checkbox" id="vmCloudInit"> Añadir seed cloud-init (NoCloud, volumen «cidata»)</label>
        <div id="ciFields" class="form-grid hidden" style="margin-top:10px">
          <label class="field">Perfil de aprovisionamiento
            <select name="ci_profile" id="vmCiProfile">
              <option value="cloud-init">cloud-init estándar (Debian/Ubuntu)</option>
              <option value="alpine-tiny">Alpine Tiny Cloud (offline: root + alpine)</option>
            </select>
          </label>
          <label class="field" id="ciUserField">Usuario<input name="ci_user" id="ciUser" value="root" maxlength="32" autocomplete="off"></label>
          <label class="field">Contraseña<span id="ciPassReq" class="muted"> (opcional)</span><input name="ci_password" id="ciPassword" type="password" maxlength="128" autocomplete="new-password"></label>
          <label class="field full" id="ciSshField">Clave pública SSH (opcional)<textarea name="ci_ssh_key" id="ciSshKey" rows="2" placeholder="ssh-ed25519 AAAA…" spellcheck="false"></textarea></label>
          <p class="form-hint full" id="ciHint">Genera user-data/meta-data y un seed.iso con xorriso; se conecta como disco de solo lectura. En cloud-init el usuario tendrá sudo sin contraseña y arranque por consola serial.</p>
        </div>
      </div>`;

    const form = NL.openModal({
      title: 'Nueva máquina virtual',
      desc: 'QEMU/KVM dentro del netns del laboratorio, con consola serial, VNC y snapshots.',
      body,
      submitLabel: 'Crear VM',
      wide: true,
      onSubmit: async (_data, formEl) => {
        const rows = $$('[data-nic-row]', formEl);
        const nics = rows.map((row) => ({
          bridge: $('.nic-edit-bridge', row).value,
          mac: $('.nic-edit-mac', row).value.trim() || null,
        }));
        const ciOn = $('#vmCloudInit', formEl).checked;
        const profile = $('#vmCiProfile', formEl).value;
        const offline = $('#vmOffline', formEl).checked;
        const password = $('#ciPassword', formEl).value || null;
        const diskImage = $('#vmDiskImage', formEl).value.trim() || null;
        const spec = {
          name: $('input[name="name"]', formEl).value.trim(),
          memory_mb: Number($('#vmMem', formEl).value),
          cpus: Number($('#vmCpus', formEl).value),
          disk_gb: Number($('#vmDisk', formEl).value),
          iso: $('#vmIso', formEl).value.trim() || null,
          disk_image: diskImage,
          offline,
          bridge: offline ? '' : (nics[0]?.bridge || ''),
          mac: offline ? null : (nics[0]?.mac || null),
          nics: offline ? [] : nics,
          cloud_init: ciOn ? {
            user: $('#ciUser', formEl).value.trim() || 'root',
            password,
            ssh_key: $('#ciSshKey', formEl).value.trim() || null,
            profile,
          } : null,
        };
        if (!spec.name) throw new Error('Indica un nombre para la VM');
        if (!offline && !nics.length) throw new Error('Añade al menos una NIC o marca «VM aislada sin red»');
        if (ciOn && profile === 'alpine-tiny') {
          if (!password) throw new Error('Alpine Tiny Cloud necesita una contraseña para root y alpine');
          if (!diskImage) throw new Error('Indica una imagen qcow2 de Alpine Cloud (disco base)');
        }
        if (ciOn && profile === 'cloud-init' && diskImage && /(^|[^a-z])nocloud([^a-z]|$)/i.test(diskImage)) {
          throw new Error('Las imágenes Debian «nocloud» no incluyen cloud-init, así que no aplican usuario ni contraseña. Usa la variante «genericcloud» o «generic» de Debian Cloud.');
        }
        const res = await api(`/api/labs/${enc(state.currentLabId)}/vms`, { method: 'POST', body: spec });
        NL.toast('VM creada', 'ok', `${res.name} · ${offline ? 'sin red' : `${nics.length} NIC(s)`}${ciOn ? (profile === 'alpine-tiny' ? ' · Alpine Tiny Cloud' : ' · cloud-init') : ''}${diskImage ? ' · imagen qcow2' : ''}`);
        state.selected = { kind: 'vm', name: res.name };
        await NL.refreshIsos();
        await NL.refreshState(false);
      },
    });

    const rowsBox = $('#nicRows', form);
    const syncRows = () => {
      const rows = $$('[data-nic-row]', rowsBox);
      rows.forEach((row, i) => {
        $('.nic-index', row).textContent = `NIC ${i}`;
        const btn = $('[data-remove-nic]', row);
        btn.disabled = rows.length <= 1;
      });
      $('#addNicBtn', form).disabled = rows.length >= 8;
    };

    $('#addNicBtn', form).addEventListener('click', () => {
      if ($$('[data-nic-row]', rowsBox).length >= 8) return;
      rowsBox.insertAdjacentHTML('beforeend', nicRowHtml(0, defBridge, '', bridges, true));
      syncRows();
    });
    rowsBox.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-remove-nic]');
      if (!btn || btn.disabled) return;
      const rows = $$('[data-nic-row]', rowsBox);
      if (rows.length <= 1) return;
      btn.closest('[data-nic-row]').remove();
      syncRows();
    });

    const syncCiProfile = () => {
      const alpine = $('#vmCiProfile', form).value === 'alpine-tiny';
      $('#ciUserField', form).classList.toggle('hidden', alpine);
      $('#ciSshField', form).classList.toggle('hidden', alpine);
      $('#ciPassReq', form).textContent = alpine ? ' (obligatoria)' : ' (opcional)';
      $('#ciHint', form).textContent = alpine
        ? 'Genera user-data/meta-data y un seed.iso (cidata) con hashed_passwd (SHA-512 crypt) y lock_passwd: false para root y alpine, ssh_pwauth: true; se conecta como CD-ROM de solo lectura. Arranque desatendido y sin red.'
        : 'Genera user-data/meta-data y un seed.iso con xorriso; se conecta como disco de solo lectura. La contraseña se envía como hash SHA-512 (hashed_passwd); el usuario tendrá sudo sin contraseña. La imagen debe incluir cloud-init (p. ej. Debian «genericcloud» o «generic», no «nocloud») y las credenciales solo se aplican en el primer arranque.';
    };
    $('#vmTemplate', form).addEventListener('change', (e) => {
      const t = VM_TEMPLATES[e.target.value] || VM_TEMPLATES.custom;
      $('#vmMem', form).value = t.memory_mb;
      $('#vmCpus', form).value = t.cpus;
      $('#vmDisk', form).value = t.disk_gb;
      const ci = $('#vmCloudInit', form);
      ci.checked = t.ci;
      $('#ciFields', form).classList.toggle('hidden', !t.ci);
      if (t.ci) {
        $('#vmCiProfile', form).value = t.alpine ? 'alpine-tiny' : 'cloud-init';
        $('#ciUser', form).value = t.user || 'root';
        $('#vmOffline', form).checked = !!t.alpine;
      }
      syncCiProfile();
    });
    $('#vmCloudInit', form).addEventListener('change', (e) => {
      $('#ciFields', form).classList.toggle('hidden', !e.target.checked);
    });
    $('#vmCiProfile', form).addEventListener('change', syncCiProfile);
    syncCiProfile();
  };

  /* ---------------- instantáneas de VM ---------------- */

  /** Carga las instantáneas de una VM en `state.snapshots` y repinta el modal. */
  NL.loadSnapshotList = async (vmName) => {
    const box = $('#snapList');
    if (!box) return;
    box.innerHTML = '<p class="muted">Cargando instantáneas…</p>';
    try {
      const res = await api(`/api/labs/${enc(state.currentLabId)}/vms/${enc(vmName)}/snapshots`);
      if (!$('#snapList')) return;
      const list = res.snapshots || [];
      const vm = vmByName(vmName);
      const running = vm?.state === 'running';
      if (!list.length) {
        box.innerHTML = '<p class="muted">Sin instantáneas todavía. Crea una arriba.</p>';
        return;
      }
      box.innerHTML = list.map((snap) => `<div class="snap-row">
        <div><strong>${esc(snap)}</strong><span class="muted">${running ? 'interna · restaurar en caliente con loadvm' : 'interna en qcow2 · arranca la VM para restaurar'}</span></div>
        <div class="snap-row-actions">
          <button type="button" class="btn btn-ghost btn-sm" data-action="snap-restore" data-vm="${esc(vmName)}" data-snap="${esc(snap)}" ${running ? '' : 'disabled title="Inicia la VM para restaurar"'}>Restaurar</button>
          <button type="button" class="btn btn-ghost btn-sm" data-action="snap-delete" data-vm="${esc(vmName)}" data-snap="${esc(snap)}">Borrar</button>
        </div>
      </div>`).join('');
    } catch (err) {
      if ($('#snapList')) box.innerHTML = `<p class="err-text">${esc(err.message)}</p>`;
    }
  };

  /** Abre el modal de instantáneas de una VM (crear, restaurar, borrar). */
  NL.openSnapshots = (vmName) => {
    if (!state.currentLabId) return;
    NL.openModal({
      title: `Instantáneas de ${vmName}`,
      desc: 'Con la VM en marcha se usan savevm/loadvm/delvm por QMP (en caliente). Detenida se listan y borran con qemu-img.',
      wide: true,
      body: `<div class="form-grid"><label class="field full">Nombre de la nueva instantánea<input name="name" required maxlength="32" placeholder="antes-de-cambios" autocomplete="off"></label></div>
        <div class="snap-list" id="snapList"><p class="muted">Cargando instantáneas…</p></div>`,
      submitLabel: 'Crear instantánea',
      onSubmit: async (data) => {
        await api(`/api/labs/${enc(state.currentLabId)}/vms/${enc(vmName)}/snapshots`, { method: 'POST', body: { name: data.name.trim() } });
        NL.toast('Instantánea creada', 'ok', `${vmName} · ${data.name.trim()}`);
        await NL.refreshState(false);
      },
    });
    NL.loadSnapshotList(vmName);
  };

  /** Sube un disco (qcow2/img) a una VM apagada con `PUT /disk`. */
  NL.uploadDisk = async (vmName, file) => {
    if (!file) return;
    if (!file.size) {
      NL.toast('Archivo vacío', 'err');
      return;
    }
    if (!window.confirm(`¿Restaurar el disco de ${vmName} con «${file.name}» (${NL.fmtBytes(file.size)})? Se reemplazará el disco actual.`)) return;
    NL.toast('Subiendo disco…', 'ok', `${file.name} · ${NL.fmtBytes(file.size)}`);
    try {
      const res = await api(`/api/labs/${enc(state.currentLabId)}/vms/${enc(vmName)}/disk`, { method: 'PUT', body: file });
      NL.toast('Disco restaurado', 'ok', `${vmName} · ${NL.fmtBytes(res.bytes)}`);
      await NL.refreshState(false);
    } catch (err) {
      NL.toast('No se pudo restaurar el disco', 'err', err.message);
    }
  };
})();

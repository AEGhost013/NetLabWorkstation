//! Topología lógica: nodos, puertos, cables, layout y estado.

use super::logical_model::*;
use super::netns::*;
use super::uplink::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self};

/// Firma de los parámetros efectivos de simulación de cada cable.
///
/// Incluye la evaluación física completa (longitud/geometría, zonas EMI,
/// paredes, conectores de puerto y medio/ficha propia) traducida a estado y
/// argumentos `netem`, de modo que cualquier cambio que altere el qdisc
/// dispare su reaplicación.
fn shaping_signature(logical: &LogicalConfig) -> Vec<(String, LinkState, Vec<String>)> {
    let mut out: Vec<_> = crate::realistic::evaluate_links(logical)
        .into_iter()
        .map(|eval| {
            (
                eval.cable_id.clone(),
                eval.state,
                crate::realistic::link_shaping_args(&eval),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

impl Sup {
    /// Extremo lógico correspondiente a la NIC `nic` de una VM.
    pub(super) fn vm_endpoint(&self, name: &str, nic: usize) -> Option<CableEndpoint> {
        let node_id = format!("vm:{name}");
        let node = self.logical.nodes.iter().find(|n| n.id == node_id)?;
        let port = node.ports.iter().find(|p| p.nic == Some(nic))?;
        Some(CableEndpoint {
            node: node_id,
            port: port.id.clone(),
        })
    }

    /// Conecta una NIC de VM a un bridge actualizando el cable lógico.
    pub(super) fn attach_vm_logical(
        &mut self,
        name: &str,
        nic: usize,
        bridge: &str,
    ) -> Result<Value> {
        validate_ifname(bridge)?;
        if !link_exists(bridge) {
            bail!("el bridge {bridge} no existe");
        }
        let Some(ep) = self.vm_endpoint(name, nic) else {
            self.vm_set_nic_bridge(name, nic, Some(bridge))?;
            return Ok(json!({ "name": name, "bridge": bridge, "nic": nic }));
        };
        if let Some(existing) = self.cable_on_port(&ep) {
            self.disconnect_cable(&existing.id)?;
        }
        let br_node = format!("br:{bridge}");
        if self.logical.nodes.iter().any(|n| n.id == br_node) {
            let port = self
                .alloc_free_port(&br_node)
                .ok_or_else(|| anyhow!("el switch {bridge} no tiene puertos libres"))?;
            let b = CableEndpoint {
                node: br_node,
                port,
            };
            self.connect_cable(ep, b)?;
        } else {
            self.vm_set_nic_bridge(name, nic, Some(bridge))?;
            if let Some(p) = self
                .logical
                .nodes
                .iter_mut()
                .find(|n| n.id == ep.node)
                .and_then(|n| n.ports.iter_mut().find(|p| p.id == ep.port))
            {
                p.ifname = self
                    .vms
                    .get(name)
                    .and_then(|rt| rt.nics.get(nic))
                    .map(|n| n.tap.clone());
            }
        }
        Ok(json!({ "name": name, "bridge": bridge, "nic": nic }))
    }

    /// Desconecta una NIC de VM de su cable/bridge manteniendo el tap.
    pub(super) fn detach_vm_logical(&mut self, name: &str, nic: usize) -> Result<Value> {
        if let Some(ep) = self.vm_endpoint(name, nic) {
            if let Some(existing) = self.cable_on_port(&ep) {
                self.disconnect_cable(&existing.id)?;
            }
        }
        self.vm_set_nic_bridge(name, nic, None)?;
        if let Some(ep) = self.vm_endpoint(name, nic) {
            self.set_port_ifname(&ep.node, &ep.port, None);
        }
        Ok(json!({ "name": name, "nic": nic, "bridge": "" }))
    }

    /// Posición automática para un nodo nuevo dentro del lienzo lógico.
    pub(super) fn auto_pos(&self) -> (f64, f64) {
        auto_pos_for(self.logical.nodes.len())
    }

    /// Crea (si falta) el nodo lógico «Internet» del laboratorio.
    pub(super) fn ensure_internet_node(&mut self) {
        if self
            .logical
            .nodes
            .iter()
            .any(|n| n.backend == NodeBackend::Uplink)
        {
            return;
        }
        self.logical.nodes.push(LogicalNode {
            id: "inet:internet".into(),
            name: "Internet".into(),
            kind: NodeKind::Internet,
            backend: NodeBackend::Uplink,
            subtype: "uplink".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: "internet".into(),
            x: 700.0,
            y: 110.0,
            ports: vec![LogicalPort {
                id: "uplink".into(),
                name: "uplink".into(),
                nic: None,
                ifname: Some(UPLINK_IF.into()),
                ipv4: self.logical.uplink.as_ref().and_then(|u| {
                    if u.mode == UplinkMode::Bridge || u.dhcp_client {
                        None
                    } else {
                        Some(format!("{}/{}", u.lab_ip, u.prefix))
                    }
                }),
                dhcp: self
                    .logical
                    .uplink
                    .as_ref()
                    .map(|u| u.dhcp_client || u.mode == UplinkMode::Bridge)
                    .unwrap_or(false),
                ..Default::default()
            }],
            router: None,
            status: "inactive".into(),
            error: None,
        });
    }

    /// Crea (si falta) el nodo lógico de un bridge y le asigna puertos.
    pub(super) fn ensure_bridge_node(&mut self, name: &str) {
        self.ensure_bridge_node_for(name, 8, true);
    }

    /// Asegura el nodo lógico de un bridge con `count` puertos.
    pub(super) fn ensure_bridge_node_for(&mut self, name: &str, count: u32, reset_ports: bool) {
        let id = format!("br:{name}");
        if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
            if reset_ports && n.ports.is_empty() {
                n.ports = logical_ports(count.max(1), false);
            }
            return;
        }
        let (x, y) = self.auto_pos();
        self.logical.nodes.push(LogicalNode {
            id,
            name: name.to_string(),
            kind: NodeKind::Switch,
            backend: NodeBackend::Bridge,
            subtype: "bridge".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: name.to_string(),
            x,
            y,
            ports: logical_ports(count.max(1), false),
            router: None,
            status: "up".into(),
            error: None,
        });
    }

    /// Registra el nodo lógico de una VM existente (rol equipo/router/switch).
    pub(super) fn register_vm_node(
        &mut self,
        name: &str,
        role: &str,
        subtype: &str,
        nic_count: usize,
    ) {
        let id = format!("vm:{name}");
        if self.logical.nodes.iter().any(|n| n.id == id) {
            return;
        }
        let (x, y) = self.auto_pos();
        let (kind, sub) = match role {
            "router_vm" => (NodeKind::Router, "vm"),
            "switch_vm" => (NodeKind::Switch, "vm"),
            _ => (
                NodeKind::Equipment,
                if subtype.is_empty() { "pc" } else { subtype },
            ),
        };
        let mut ports = logical_ports(nic_count as u32, true);
        ports.truncate(nic_count);
        let resolved_subtype = if subtype.is_empty() {
            sub.to_string()
        } else {
            subtype.to_string()
        };
        if let Some(connector) =
            crate::realistic::default_connector_for_node(kind, &resolved_subtype)
        {
            for port in &mut ports {
                if port.connector.is_none() {
                    port.connector = Some(connector);
                }
            }
        }
        self.logical.nodes.push(LogicalNode {
            id,
            name: name.to_string(),
            kind,
            backend: NodeBackend::Vm,
            subtype: resolved_subtype,
            color: String::new(),
            icon: String::new(),
            ref_name: name.to_string(),
            x,
            y,
            ports,
            router: None,
            status: "stopped".into(),
            error: None,
        });
    }

    /// Busca una copia de un nodo lógico por id.
    pub(super) fn node_clone(&self, id: &str) -> Option<LogicalNode> {
        self.logical.nodes.iter().find(|n| n.id == id).cloned()
    }

    pub(super) fn node_index(&self, id: &str) -> Option<usize> {
        self.logical.nodes.iter().position(|n| n.id == id)
    }

    pub(super) fn port_clone(&self, node_id: &str, port_id: &str) -> Option<LogicalPort> {
        self.logical
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .and_then(|n| n.ports.iter().find(|p| p.id == port_id))
            .cloned()
    }

    pub(super) fn set_port_ifname(&mut self, node_id: &str, port_id: &str, ifname: Option<String>) {
        if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == node_id) {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == port_id) {
                p.ifname = ifname;
            }
        }
    }

    pub(super) fn cable_on_port(&self, ep: &CableEndpoint) -> Option<LogicalCable> {
        self.logical
            .cables
            .iter()
            .find(|c| c.a == *ep || c.b == *ep)
            .cloned()
    }

    /// Primer puerto libre (sin cable) de un nodo.
    pub(super) fn free_port_id(&self, node_id: &str) -> Option<String> {
        let node = self.logical.nodes.iter().find(|n| n.id == node_id)?;
        node.ports.iter().find_map(|p| {
            let ep = CableEndpoint {
                node: node_id.to_string(),
                port: p.id.clone(),
            };
            if self.cable_on_port(&ep).is_none() {
                Some(p.id.clone())
            } else {
                None
            }
        })
    }

    /// Crea un nodo lógico y su primitiva de backend.
    pub(super) fn create_node(&mut self, req: NodeCreateRequest) -> Result<Value> {
        let name = req.name.trim().to_string();
        validate_logical_name(&name)?;
        if self.logical.nodes.iter().any(|n| n.name == name) {
            bail!("ya existe un nodo lógico llamado {name}");
        }
        let kind = req.kind;
        let backend = req.backend;
        let valid = matches!(
            (kind, backend),
            (NodeKind::Equipment, NodeBackend::Vm)
                | (NodeKind::Router, NodeBackend::Vm)
                | (NodeKind::Router, NodeBackend::Netns)
                | (NodeKind::Switch, NodeBackend::Bridge)
                | (NodeKind::Switch, NodeBackend::Vm)
                | (NodeKind::Internet, NodeBackend::Uplink)
        );
        if !valid {
            bail!("combinación de tipo y backend no válida para el nodo");
        }
        if kind == NodeKind::Internet
            && self
                .logical
                .nodes
                .iter()
                .any(|n| n.kind == NodeKind::Internet)
        {
            bail!("ya existe un nodo de salida a Internet en este laboratorio");
        }
        let (ax, ay) = self.auto_pos();
        let x = req.x.unwrap_or(ax);
        let y = req.y.unwrap_or(ay);
        let subtype = req.subtype.trim().to_string();
        let color = req.color.trim().to_ascii_uppercase();
        let icon = req.icon.trim().to_ascii_lowercase();
        validate_node_color(&color)?;
        validate_node_icon(&icon)?;

        match backend {
            NodeBackend::Vm => {
                let ports = if req.ports == 0 {
                    match kind {
                        NodeKind::Router => 2,
                        NodeKind::Switch => 4,
                        _ => 1,
                    }
                } else {
                    req.ports
                };
                if ports == 0 || ports > MAX_NICS as u32 {
                    bail!("el número de puertos de una VM debe estar entre 1 y {MAX_NICS}");
                }
                let base = req.vm.unwrap_or(VmSpec {
                    name: name.clone(),
                    memory_mb: 512,
                    cpus: 1,
                    disk_gb: 8,
                    iso: None,
                    bridge: String::new(),
                    mac: None,
                    nics: Vec::new(),
                    cloud_init: None,
                    disk_image: None,
                    offline: false,
                    role: String::new(),
                    subtype: String::new(),
                    shared_folders: Vec::new(),
                });
                let role = match kind {
                    NodeKind::Router => "router_vm",
                    NodeKind::Switch => "switch_vm",
                    _ => "equipment",
                };
                let mut vm = base;
                vm.name = name.clone();
                vm.role = role.to_string();
                vm.subtype = if subtype.is_empty() {
                    match kind {
                        NodeKind::Router => "vm".into(),
                        NodeKind::Switch => "vm".into(),
                        _ => "pc".into(),
                    }
                } else {
                    subtype.clone()
                };
                vm.bridge = String::new();
                vm.mac = None;
                vm.offline = false;
                vm.nics = (0..ports)
                    .map(|_| NicSpec {
                        bridge: String::new(),
                        mac: None,
                    })
                    .collect();
                let iso = vm.iso.clone();
                self.add_vm(vm, false)?;
                let id = format!("vm:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.x = x;
                    n.y = y;
                    n.kind = kind;
                    n.color = color;
                    n.icon = icon;
                    n.subtype = if subtype.is_empty() {
                        n.subtype.clone()
                    } else {
                        subtype.clone()
                    };
                }
                self.logical
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .map(|n| serde_json::to_value(n).unwrap_or(Value::Null))
                    .ok_or_else(|| anyhow!("no se pudo registrar el nodo {name}"))
                    .map(|v| {
                        if let Some(iso) = iso {
                            let mut obj = v;
                            if let Some(m) = obj.as_object_mut() {
                                m.insert("iso".into(), Value::String(iso));
                            }
                            obj
                        } else {
                            v
                        }
                    })
            }
            NodeBackend::Bridge => {
                let ports = if req.ports == 0 { 8 } else { req.ports };
                if ports == 0 || ports > 32 {
                    bail!("el número de puertos de un bridge debe estar entre 1 y 32");
                }
                self.add_bridge(&name)?;
                let id = format!("br:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.kind = NodeKind::Switch;
                    n.backend = NodeBackend::Bridge;
                    n.subtype = if subtype.is_empty() {
                        "bridge".into()
                    } else {
                        subtype.clone()
                    };
                    n.x = x;
                    n.y = y;
                    n.color = color;
                    n.icon = icon;
                    n.ports = logical_ports(ports, false);
                }
                Ok(json!({ "id": id, "name": name, "kind": "switch", "backend": "bridge" }))
            }
            NodeBackend::Netns => {
                let ports = if req.ports == 0 { 2 } else { req.ports };
                if ports == 0 || ports > 8 {
                    bail!("el número de puertos de un router netns debe estar entre 1 y 8");
                }
                self.create_netns_router(&name, ports, x, y, &subtype)?;
                let id = format!("rt:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.color = color;
                    n.icon = icon;
                }
                Ok(json!({ "id": id, "name": name, "kind": "router", "backend": "netns" }))
            }
            NodeBackend::Uplink => {
                let node = LogicalNode {
                    id: "inet:internet".into(),
                    name: name.clone(),
                    kind: NodeKind::Internet,
                    backend: NodeBackend::Uplink,
                    subtype: if subtype.is_empty() {
                        "uplink".into()
                    } else {
                        subtype
                    },
                    color: color.clone(),
                    icon: icon.clone(),
                    ref_name: "internet".into(),
                    x,
                    y,
                    ports: vec![LogicalPort {
                        id: "uplink".into(),
                        name: "uplink".into(),
                        nic: None,
                        ifname: Some("nluplink-l".into()),
                        ipv4: self.logical.uplink.as_ref().and_then(|u| {
                            if u.mode == UplinkMode::Bridge || u.dhcp_client {
                                None
                            } else {
                                Some(format!("{}/{}", u.lab_ip, u.prefix))
                            }
                        }),
                        dhcp: self
                            .logical
                            .uplink
                            .as_ref()
                            .map(|u| u.dhcp_client || u.mode == UplinkMode::Bridge)
                            .unwrap_or(false),
                        ..Default::default()
                    }],
                    router: None,
                    status: "active".into(),
                    error: None,
                };
                self.logical.nodes.push(node.clone());
                Ok(serde_json::to_value(node)?)
            }
        }
    }

    /// Borra un nodo lógico, sus cables y su primitiva.
    pub(super) fn delete_node(&mut self, id: &str) -> Result<Value> {
        let node = self
            .node_clone(id)
            .ok_or_else(|| anyhow!("nodo no encontrado"))?;
        if node.backend == NodeBackend::Bridge && node.ref_name == "lab0" {
            bail!("no se puede eliminar el bridge base lab0");
        }
        let cables: Vec<String> = self
            .logical
            .cables
            .iter()
            .filter(|c| c.a.node == id || c.b.node == id)
            .map(|c| c.id.clone())
            .collect();
        for cid in cables {
            self.disconnect_cable(&cid)?;
        }
        self.logical.realistic.equipment.remove(id);
        self.logical.realistic.equipment_costs.remove(id);
        match node.backend {
            NodeBackend::Vm => {
                self.del_vm(&node.ref_name, false)?;
            }
            NodeBackend::Bridge => {
                if node.ref_name == "lab0" {
                    bail!("no se puede eliminar el bridge base lab0");
                }
                self.del_bridge(&node.ref_name)?;
            }
            NodeBackend::Netns => {
                if let Some(mut rt) = self.routers.remove(&node.ref_name) {
                    let _ = rt.child.kill();
                    let _ = rt.child.wait();
                    let _ = fs::remove_file(&rt.shell_sock);
                }
                let _ = fs::remove_dir_all(self.dir.join("routers").join(&node.ref_name));
                self.logical.nodes.retain(|n| n.id != id);
            }
            NodeBackend::Uplink => {
                self.logical.nodes.retain(|n| n.id != id);
                self.logical.uplink = None;
            }
        }
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Actualiza el color y el icono de un nodo lógico sin tocar su primitiva.
    ///
    /// Acepta color vacío o `#RRGGBB` e icono vacío o una clave de
    /// [`crate::validate::NODE_ICONS`]; normaliza a mayúsculas/minúsculas y
    /// devuelve el nodo actualizado.
    pub(super) fn set_node_appearance(
        &mut self,
        id: &str,
        color: &str,
        icon: &str,
    ) -> Result<Value> {
        let color = color.trim().to_ascii_uppercase();
        let icon = icon.trim().to_ascii_lowercase();
        validate_node_color(&color)?;
        validate_node_icon(&icon)?;
        let node = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| anyhow!("nodo no encontrado"))?;
        node.color = color;
        node.icon = icon;
        Ok(serde_json::to_value(node)?)
    }

    /// Cambia el nombre visible de un nodo lógico sin tocar su primitiva.
    ///
    /// Valida el nombre con [`validate_logical_name`], rechaza duplicados y
    /// devuelve el nodo actualizado.
    pub(super) fn rename_node(&mut self, id: &str, name: &str) -> Result<Value> {
        let name = name.trim().to_string();
        validate_logical_name(&name)?;
        if self
            .logical
            .nodes
            .iter()
            .any(|n| n.id != id && n.name == name)
        {
            bail!("ya existe un nodo lógico llamado {name}");
        }
        let node = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or_else(|| anyhow!("nodo no encontrado"))?;
        node.name = name;
        Ok(serde_json::to_value(node)?)
    }

    /// Guarda posiciones de la vista lógica o de la vista de detalle.
    pub(super) fn set_positions(
        &mut self,
        view: &str,
        positions: HashMap<String, Position>,
    ) -> Result<Value> {
        match view {
            "logical" => {
                for n in &mut self.logical.nodes {
                    if let Some(p) = positions.get(&n.id) {
                        n.x = p.x;
                        n.y = p.y;
                    }
                }
            }
            "hood" => {
                self.logical.hood_positions = positions;
            }
            other => bail!("vista de posiciones inválida: {other}"),
        }
        Ok(json!({ "ok": true }))
    }

    /// Reemplaza el plano físico del laboratorio realista tras validarlo.
    ///
    /// Con `force = false` rechaza los errores de validación de cables
    /// (distancia, conectores, paredes, codos, bandejas, líneas eléctricas);
    /// con `force = true` guarda el plano aunque queden alertas críticas.
    /// Si cambia el medio o la ficha de simulación de algún cable, reaplica
    /// el `netem` del netns; no recrea enlaces ni toca VMs.
    pub(super) fn set_realistic_plan(&mut self, plan: RealisticPlan, force: bool) -> Result<Value> {
        crate::realistic::validate_plan(&plan).map_err(|message| anyhow!(message))?;
        if !force {
            let mut hypothetical = self.logical.clone();
            hypothetical.realistic = plan.clone();
            let errors: Vec<_> = crate::realistic::validate_realistic(&hypothetical)
                .into_iter()
                .filter(|alert| alert.severity == crate::realistic::AlertSeverity::Error)
                .collect();
            if let Some(first) = errors.first() {
                bail!(
                    "el plano tiene {} error(es) de cableado: {} (usa force para guardarlo con alertas)",
                    errors.len(),
                    first.message
                );
            }
        }
        let before = shaping_signature(&self.logical);
        self.logical.realistic = plan;
        if before != shaping_signature(&self.logical) {
            self.reapply_realistic_shaping();
        }
        Ok(serde_json::to_value(&self.logical.realistic)?)
    }

    /// Aplica o elimina el `netem` de todos los cables según la evaluación
    /// física actual (estado Ok/Degraded/Down y penalizaciones).
    pub(super) fn reapply_realistic_shaping(&mut self) {
        let cables = self.logical.cables.clone();
        for cable in &cables {
            self.clear_cable_shaping(cable);
        }
        let evals: HashMap<String, Vec<String>> = crate::realistic::evaluate_links(&self.logical)
            .into_iter()
            .map(|eval| {
                (
                    eval.cable_id.clone(),
                    crate::realistic::link_shaping_args(&eval),
                )
            })
            .collect();
        for cable in &cables {
            if !self.logical.realistic.cables.contains_key(&cable.id) {
                continue;
            }
            if let Some(args) = evals.get(&cable.id) {
                self.apply_cable_shaping(cable, args);
            }
        }
    }

    fn shaping_targets(&self, cable: &LogicalCable) -> Vec<(Option<u32>, String)> {
        let mut out = Vec::new();
        for (endpoint, iface) in [(&cable.a, &cable.if_a), (&cable.b, &cable.if_b)] {
            let Some(iface) = iface.as_deref() else {
                continue;
            };
            let Some(node) = self.logical.nodes.iter().find(|n| n.id == endpoint.node) else {
                continue;
            };
            if node.backend == NodeBackend::Uplink {
                continue;
            }
            if node.backend == NodeBackend::Netns {
                if let Ok(pid) = self.router_pid(&node.ref_name) {
                    if !out.iter().any(|(_, i)| i == iface) {
                        out.push((Some(pid), iface.to_string()));
                    }
                    continue;
                }
            }
            if !out.iter().any(|(_, i)| i == iface) {
                out.push((None, iface.to_string()));
            }
        }
        out
    }

    fn apply_cable_shaping(&mut self, cable: &LogicalCable, sim: &[String]) {
        for (pid, iface) in self.shaping_targets(cable) {
            let mut args: Vec<String> = vec![
                "qdisc".into(),
                "replace".into(),
                "dev".into(),
                iface.clone(),
            ];
            args.extend(sim.iter().skip(2).cloned());
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let result = match pid {
                Some(pid) => super::netns::nsenter_tc(pid, &refs),
                None => super::netns::tc(&refs),
            };
            let key = format!("{}:{iface}", cable.id);
            match result {
                Ok(()) => {
                    self.shaping_errors.remove(&key);
                }
                Err(err) => {
                    tracing::warn!(
                        cable = %cable.id,
                        iface = %iface,
                        "simulación de enlace no aplicada: {err}"
                    );
                    self.shaping_errors.insert(key, err.to_string());
                }
            }
        }
    }

    fn clear_cable_shaping(&mut self, cable: &LogicalCable) {
        for (pid, iface) in self.shaping_targets(cable) {
            let args = ["qdisc", "del", "dev", iface.as_str(), "root"];
            let result = match pid {
                Some(pid) => super::netns::nsenter_tc(pid, &args),
                None => super::netns::tc(&args),
            };
            let key = format!("{}:{iface}", cable.id);
            self.shaping_errors.remove(&key);
            if let Err(err) = result {
                tracing::debug!("limpieza de netem en {iface}: {err}");
            }
        }
    }

    /// Foto observable de los qdiscs `netem` por enlace: evalúa el plano
    /// actual y consulta `tc qdisc show` en cada interfaz del cable.
    pub(super) fn simulations_snapshot(&self) -> Vec<LinkSimulation> {
        let mut out = Vec::new();
        for eval in crate::realistic::evaluate_links(&self.logical) {
            let Some(cable) = self
                .logical
                .cables
                .iter()
                .find(|cable| cable.id == eval.cable_id)
            else {
                continue;
            };
            for (pid, iface) in self.shaping_targets(cable) {
                let show_args = ["qdisc", "show", "dev", iface.as_str()];
                let shown = match pid {
                    Some(pid) => super::netns::nsenter_tc_show(pid, &show_args),
                    None => super::netns::tc_show(&show_args),
                };
                let key = format!("{}:{iface}", cable.id);
                let mut error = self.shaping_errors.get(&key).cloned();
                let qdisc = match shown {
                    Ok(text) => {
                        let lines: Vec<&str> = text
                            .lines()
                            .filter(|line| line.contains("netem"))
                            .map(str::trim)
                            .collect();
                        lines.join(" | ")
                    }
                    Err(err) => {
                        if error.is_none() {
                            error = Some(err.to_string());
                        }
                        String::new()
                    }
                };
                out.push(LinkSimulation {
                    cable_id: cable.id.clone(),
                    iface,
                    state: eval.state,
                    delay_ms: eval.delay_ms,
                    jitter_ms: eval.jitter_ms,
                    loss_percent: eval.loss_percent,
                    bandwidth_kbit: eval.bandwidth_kbit,
                    observed: !qdisc.is_empty(),
                    qdisc,
                    error,
                });
            }
        }
        out
    }

    /// Asigna o limpia el conector físico declarado de un puerto lógico.
    pub(super) fn set_port_connector(
        &mut self,
        node_id: &str,
        port_id: &str,
        connector: Option<ConnectorKind>,
    ) -> Result<Value> {
        let before = shaping_signature(&self.logical);
        let node = self
            .logical
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
        let port = node
            .ports
            .iter_mut()
            .find(|port| port.id == port_id)
            .ok_or_else(|| anyhow!("el puerto {port_id} no existe en {}", node.name))?;
        port.connector = connector;
        if before != shaping_signature(&self.logical) {
            self.reapply_realistic_shaping();
        }
        Ok(json!({ "node": node_id, "port": port_id, "connector": connector }))
    }

    /// Crea un cable lógico entre dos puertos y materializa las primitivas.
    pub(super) fn connect_cable(&mut self, a: CableEndpoint, b: CableEndpoint) -> Result<Value> {
        let a_node = self
            .node_clone(&a.node)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {}", a.node))?;
        let b_node = self
            .node_clone(&b.node)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {}", b.node))?;
        if a.node == b.node {
            bail!("no se puede conectar un nodo consigo mismo");
        }
        // Normaliza el orden de backends para reducir combinaciones.
        if backend_rank(a_node.backend) > backend_rank(b_node.backend) {
            return self.connect_cable(b, a);
        }
        let mut a = a;
        let mut b = b;
        // Permite soltar sobre un nodo switch con puerto "auto"/vacío.
        if is_auto_port(&a.port) {
            a.port = self
                .alloc_free_port(&a.node)
                .ok_or_else(|| anyhow!("el nodo {} no tiene puertos libres", a_node.name))?;
        }
        if is_auto_port(&b.port) {
            b.port = self
                .alloc_free_port(&b.node)
                .ok_or_else(|| anyhow!("el nodo {} no tiene puertos libres", b_node.name))?;
        }
        let Some(a_port) = self.port_clone(&a.node, &a.port) else {
            bail!("el puerto {} no existe en {}", a.port, a_node.name);
        };
        let Some(b_port) = self.port_clone(&b.node, &b.port) else {
            bail!("el puerto {} no existe en {}", b.port, b_node.name);
        };
        if let Some(existing) = self.cable_on_port(&a) {
            if existing.a == b || existing.b == b {
                return Ok(serde_json::to_value(existing)?);
            }
            bail!("el puerto {}:{} ya está conectado", a_node.name, a.port);
        }
        if let Some(existing) = self.cable_on_port(&b) {
            if existing.a == a || existing.b == a {
                return Ok(serde_json::to_value(existing)?);
            }
            bail!("el puerto {}:{} ya está conectado", b_node.name, b.port);
        }
        let internet = [&a_node, &b_node]
            .into_iter()
            .find(|n| n.backend == NodeBackend::Uplink);
        if let Some(inet) = internet {
            if self
                .logical
                .cables
                .iter()
                .any(|c| c.a.node == inet.id || c.b.node == inet.id)
            {
                bail!("el nodo Internet ya está conectado; desconecta su cable primero");
            }
        }
        let id = cable_id_for(&a, &b);
        let mut cable = LogicalCable {
            id: id.clone(),
            a: a.clone(),
            b: b.clone(),
            kind: String::new(),
            aux_bridge: None,
            if_a: None,
            if_b: None,
        };
        let tap_of = |vm: &str, nic: usize, sup: &Sup| -> String {
            sup.vms
                .get(vm)
                .and_then(|rt| rt.nics.get(nic))
                .map(|n| n.tap.clone())
                .unwrap_or_else(|| tap_name(&format!("{vm}#{nic}")))
        };
        let outcome: Result<()> = (|| {
            match (a_node.backend, b_node.backend) {
                (NodeBackend::Vm, NodeBackend::Vm) => {
                    let nic_a = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let nic_b = b_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let aux = aux_bridge_for(&format!("{id}:{}:{}", a_node.id, b_node.id));
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic_a, Some(&aux))?;
                    self.vm_set_nic_bridge(&b_node.ref_name, nic_b, Some(&aux))?;
                    let tap_a = tap_of(&a_node.ref_name, nic_a, self);
                    let tap_b = tap_of(&b_node.ref_name, nic_b, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap_a.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(tap_b.clone()));
                    cable.kind = "vm_vm".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(tap_a);
                    cable.if_b = Some(tap_b);
                }
                (NodeBackend::Vm, NodeBackend::Bridge) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    if !link_exists(&b_node.ref_name) {
                        bail!("el bridge {} no existe", b_node.ref_name);
                    }
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&b_node.ref_name))?;
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(tap.clone()));
                    cable.kind = "vm_bridge".into();
                    cable.if_a = Some(tap);
                }
                (NodeBackend::Vm, NodeBackend::Netns) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let pid = self.router_pid(&b_node.ref_name)?;
                    let aux = aux_bridge_for(&format!("{id}:{}{}", a_node.id, b_node.id));
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&aux))?;
                    let (va, vb) = veth_names_for(&id, "vr");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let move_res = ip(&["link", "set", &vb, "netns", &pid.to_string()])
                        .and_then(|_| nsenter_ip(pid, &["link", "set", &vb, "up"]))
                        .and_then(|_| ip(&["link", "set", &va, "master", &aux]))
                        .and_then(|_| ip(&["link", "set", &va, "up"]));
                    if let Err(err) = move_res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando VM con router netns: {err}");
                    }
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "vm_router".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    if self.routers.contains_key(&b_node.ref_name) {
                        let _ = self.sync_router_node(&b_node.ref_name);
                    }
                }
                (NodeBackend::Vm, NodeBackend::Uplink) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let aux = aux_bridge_for(&format!("{id}:{}upl", a_node.id));
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&aux))?;
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "master", &aux])?;
                        ip(&["link", "set", UPLINK_IF, "up"])?;
                    }
                    let tap = tap_of(&a_node.ref_name, nic, self);
                    self.set_port_ifname(&a.node, &a.port, Some(tap.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_vm".into();
                    cable.aux_bridge = Some(aux);
                    cable.if_a = Some(tap);
                    cable.if_b = Some(UPLINK_IF.into());
                }
                (NodeBackend::Bridge, NodeBackend::Bridge) => {
                    if !link_exists(&a_node.ref_name) || !link_exists(&b_node.ref_name) {
                        bail!("uno de los bridges del cable no existe");
                    }
                    let (va, vb) = veth_names_for(&id, "bb");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &va, "master", &a_node.ref_name])
                        .and_then(|_| ip(&["link", "set", &va, "up"]))
                        .and_then(|_| ip(&["link", "set", &vb, "master", &b_node.ref_name]))
                        .and_then(|_| ip(&["link", "set", &vb, "up"]));
                    if let Err(err) = res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando bridges con veth: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "bridge_bridge".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                }
                (NodeBackend::Bridge, NodeBackend::Netns) => {
                    if !link_exists(&a_node.ref_name) {
                        bail!("el bridge {} no existe", a_node.ref_name);
                    }
                    let pid = self.router_pid(&b_node.ref_name)?;
                    let (va, vb) = veth_names_for(&id, "br");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &vb, "netns", &pid.to_string()])
                        .and_then(|_| nsenter_ip(pid, &["link", "set", &vb, "up"]))
                        .and_then(|_| ip(&["link", "set", &va, "master", &a_node.ref_name]))
                        .and_then(|_| ip(&["link", "set", &va, "up"]));
                    if let Err(err) = res {
                        let _ = ip(&["link", "del", &va]);
                        bail!("conectando bridge con router netns: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "bridge_router".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    if self.routers.contains_key(&b_node.ref_name) {
                        let _ = self.sync_router_node(&b_node.ref_name);
                    }
                }
                (NodeBackend::Bridge, NodeBackend::Uplink) => {
                    if !link_exists(&a_node.ref_name) {
                        bail!("el bridge {} no existe", a_node.ref_name);
                    }
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "master", &a_node.ref_name])?;
                        ip(&["link", "set", UPLINK_IF, "up"])?;
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(UPLINK_IF.into()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_bridge".into();
                    cable.if_b = Some(UPLINK_IF.into());
                }
                (NodeBackend::Netns, NodeBackend::Netns) => {
                    let pid_a = self.router_pid(&a_node.ref_name)?;
                    let pid_b = self.router_pid(&b_node.ref_name)?;
                    let (va, vb) = veth_names_for(&id, "rr");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    let res = ip(&["link", "set", &va, "netns", &pid_a.to_string()])
                        .and_then(|_| ip(&["link", "set", &vb, "netns", &pid_b.to_string()]))
                        .and_then(|_| nsenter_ip(pid_a, &["link", "set", &va, "up"]))
                        .and_then(|_| nsenter_ip(pid_b, &["link", "set", &vb, "up"]));
                    if let Err(err) = res {
                        let _ = nsenter_ip(pid_a, &["link", "del", &va]);
                        bail!("conectando routers netns: {err}");
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(va.clone()));
                    self.set_port_ifname(&b.node, &b.port, Some(vb.clone()));
                    cable.kind = "router_router".into();
                    cable.if_a = Some(va);
                    cable.if_b = Some(vb);
                    let _ = self.sync_router_node(&a_node.ref_name);
                    let _ = self.sync_router_node(&b_node.ref_name);
                }
                (NodeBackend::Netns, NodeBackend::Uplink) => {
                    let pid = self.router_pid(&a_node.ref_name)?;
                    if link_exists(UPLINK_IF) {
                        ip(&["link", "set", UPLINK_IF, "netns", &pid.to_string()])?;
                        nsenter_ip(pid, &["link", "set", UPLINK_IF, "up"])?;
                    }
                    self.set_port_ifname(&a.node, &a.port, Some(UPLINK_IF.into()));
                    self.set_port_ifname(&b.node, &b.port, Some(UPLINK_IF.into()));
                    cable.kind = "uplink_router".into();
                    cable.if_a = Some(UPLINK_IF.into());
                    cable.if_b = Some(UPLINK_IF.into());
                    let info = self.logical.uplink.clone();
                    let mut use_dhcp = false;
                    if let Some(idx) = self.node_index(&a.node) {
                        if let Some(rt) = self.logical.nodes[idx].router.as_mut() {
                            rt.wan_port = Some(a.port.clone());
                            if let Some(info) = info.as_ref() {
                                let static_ip = info.mode == UplinkMode::Nat && !info.dhcp_client;
                                rt.default_gateway = if static_ip {
                                    Some(info.host_ip.clone())
                                } else {
                                    None
                                };
                            }
                        }
                        if let Some(info) = info.as_ref() {
                            use_dhcp = info.dhcp_client || info.mode == UplinkMode::Bridge;
                            let static_ip = info.mode == UplinkMode::Nat && !info.dhcp_client;
                            let cidr =
                                static_ip.then(|| format!("{}/{}", info.lab_ip, info.prefix));
                            if let Some(p) = self.logical.nodes[idx]
                                .ports
                                .iter_mut()
                                .find(|p| p.id == a.port)
                            {
                                p.ipv4 = cidr;
                                p.dhcp = use_dhcp;
                            }
                            if use_dhcp {
                                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                                let _ = nsenter_ip(pid, &["route", "del", "default"]);
                            }
                        }
                    }
                    if self.routers.contains_key(&a_node.ref_name) {
                        let _ = self.sync_router_node(&a_node.ref_name);
                    }
                    if use_dhcp {
                        self.spawn_uplink_dhcp_client(&a_node.ref_name, pid)?;
                    }
                }
                _ => bail!("combinación de backends no soportada para cablear"),
            }
            Ok(())
        })();
        if let Err(err) = outcome {
            // Limpieza best-effort de lo que se haya podido crear.
            if let Some(aux) = cable.aux_bridge.as_deref() {
                if link_exists(aux) {
                    let _ = ip(&["link", "del", aux]);
                }
            }
            if let Some(node_idx) = self.node_index(&a.node) {
                if self.logical.nodes[node_idx].backend == NodeBackend::Vm {
                    if let Some(nic) = a_port.nic {
                        let _ = self.vm_set_nic_bridge(&a_node.ref_name, nic, None);
                    }
                }
            }
            if let Some(node_idx) = self.node_index(&b.node) {
                if self.logical.nodes[node_idx].backend == NodeBackend::Vm {
                    if let Some(nic) = b_port.nic {
                        let _ = self.vm_set_nic_bridge(&b_node.ref_name, nic, None);
                    }
                }
            }
            return Err(err);
        }
        self.logical.cables.push(cable.clone());
        Ok(serde_json::to_value(cable)?)
    }

    /// Desconecta un cable, deshaciendo sus primitivas y liberando los puertos.
    pub(super) fn disconnect_cable(&mut self, id: &str) -> Result<Value> {
        let cable = self
            .logical
            .cables
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("cable no encontrado"))?;
        self.clear_cable_shaping(&cable);
        let a_node = self
            .node_clone(&cable.a.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let b_node = self
            .node_clone(&cable.b.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let a_port = self.port_clone(&cable.a.node, &cable.a.port);
        let b_port = self.port_clone(&cable.b.node, &cable.b.port);

        // 1. Liberar NICs de VM (desengancha el tap aunque la VM esté viva).
        for (node, port) in [(&a_node, &a_port), (&b_node, &b_port)] {
            if node.backend == NodeBackend::Vm {
                if let Some(nic) = port.as_ref().and_then(|p| p.nic) {
                    let _ = self.vm_set_nic_bridge(&node.ref_name, nic, None);
                }
            }
        }
        // 2. Interfaz del extremo Uplink (si no está dentro de un router netns).
        if (a_node.backend == NodeBackend::Uplink || b_node.backend == NodeBackend::Uplink)
            && cable.kind != "uplink_router"
            && link_exists(UPLINK_IF)
        {
            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
        }
        // 3. Extremos Netns: borrar veth/interfaz o devolver el uplink al lab.
        for (node, port) in [(&a_node, &a_port), (&b_node, &b_port)] {
            if node.backend == NodeBackend::Netns {
                let Some(ifname) = port.as_ref().and_then(|p| p.ifname.clone()) else {
                    continue;
                };
                if let Ok(pid) = self.router_pid(&node.ref_name) {
                    if cable.kind == "uplink_router" && ifname == UPLINK_IF {
                        let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "down"]);
                        let sup_pid = std::process::id().to_string();
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "netns", &sup_pid]);
                        if link_exists(UPLINK_IF) {
                            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
                            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
                        }
                        self.stop_uplink_dhcp();
                        if let Some(idx) = self.logical.nodes.iter().position(|n| n.id == node.id) {
                            if let Some(rt) = self.logical.nodes[idx].router.as_mut() {
                                if rt.wan_port.as_deref() == Some(cable.a.port.as_str())
                                    || rt.wan_port.as_deref() == Some(cable.b.port.as_str())
                                {
                                    rt.wan_port = None;
                                    if rt.default_gateway.is_some() {
                                        rt.default_gateway = None;
                                    }
                                }
                            }
                            if let Some(p) = self.logical.nodes[idx]
                                .ports
                                .iter_mut()
                                .find(|p| p.id == port.as_ref().unwrap().id)
                            {
                                p.ipv4 = None;
                                p.dhcp = false;
                            }
                        }
                    } else {
                        let _ = nsenter_ip(pid, &["link", "del", &ifname]);
                    }
                }
            }
        }
        // 4. Veth directo entre bridges: borrar un extremo elimina el par.
        if cable.kind == "bridge_bridge" {
            if let Some(n) = cable.if_a.as_deref().or(cable.if_b.as_deref()) {
                if link_exists(n) {
                    let _ = ip(&["link", "del", n]);
                }
            }
        }
        // 5. Bridge auxiliar: al borrarlo se liberan taps/veth restantes.
        if let Some(aux) = cable.aux_bridge.as_deref() {
            if link_exists(aux) {
                let _ = ip(&["link", "del", aux]);
            }
        }
        // 6. Limpiar referencias de puertos y quitar el cable.
        for ep in [&cable.a, &cable.b] {
            self.set_port_ifname(&ep.node, &ep.port, None);
        }
        self.logical.cables.retain(|c| c.id != id);
        self.logical.realistic.cables.remove(id);
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Reserva un puerto libre; en un switch-bridge dinámico crea uno nuevo
    /// (`pN`) si todos los existentes están conectados.
    pub(super) fn alloc_free_port(&mut self, node_id: &str) -> Option<String> {
        if let Some(id) = self.free_port_id(node_id) {
            return Some(id);
        }
        let node = self.logical.nodes.iter_mut().find(|n| n.id == node_id)?;
        match node.backend {
            NodeBackend::Bridge | NodeBackend::Netns => {}
            _ => return None,
        }
        if node.backend == NodeBackend::Netns && node.ports.len() >= 8 {
            return None;
        }
        let mut n = node.ports.len() + 1;
        loop {
            let id = format!("p{n}");
            if !node.ports.iter().any(|p| p.id == id) {
                node.ports.push(LogicalPort {
                    id: id.clone(),
                    name: format!("Puerto {n}"),
                    nic: None,
                    ifname: None,
                    ipv4: None,
                    ..Default::default()
                });
                return Some(id);
            }
            n += 1;
        }
    }

    /// Copia de la topología lógica persistible (sin refrescar estado vivo).
    ///
    /// La autorización del uplink no se persiste: al reiniciar el backend debe
    /// reautorizarse explícitamente vía el helper root. El nodo Internet, su
    /// cable y el resto de la topología sí se conservan.
    pub(super) fn config_logical(&self) -> LogicalConfig {
        let mut cfg = self.logical.clone();
        cfg.uplink = None;
        for node in &mut cfg.nodes {
            if node.backend == NodeBackend::Uplink {
                for port in &mut node.ports {
                    port.ipv4 = None;
                    port.dhcp = false;
                }
            }
            // Los campos de telemetría (MAC/IP observadas) y el estado DHCP
            // dinámico del uplink no se persisten: requieren reautorización.
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
                port.dhcp = false;
            }
        }
        cfg.nodes.sort_by(|a, b| a.id.cmp(&b.id));
        cfg.cables.sort_by(|a, b| a.id.cmp(&b.id));
        cfg
    }

    /// Topología lógica con estados/errores refrescados desde los backends.
    /// También rellena `mac` y `addresses` de los puertos con lo observado en
    /// el netns del lab y en el netns de cada router.
    pub(super) fn state_logical(&mut self, interfaces: &[Iface]) -> LogicalConfig {
        let ifaces_by_name: HashMap<&str, &Iface> =
            interfaces.iter().map(|i| (i.name.as_str(), i)).collect();
        // Vecinos ARP/NDP del netns del lab y de cada router: permiten mostrar
        // la IP de una VM (por su MAC) cuando ya hubo tráfico en su L2.
        let mut neighbor_ips: HashMap<String, Vec<String>> = ip(&["-j", "neigh", "show"])
            .ok()
            .map(|raw| parse_neighbor_ips(&raw))
            .unwrap_or_default();
        let mut router_ifaces: HashMap<String, HashMap<String, Iface>> = HashMap::new();
        for (name, rt) in &self.routers {
            if let Ok(list) = collect_netns_ifaces(rt.pid) {
                router_ifaces.insert(
                    name.clone(),
                    list.into_iter().map(|i| (i.name.clone(), i)).collect(),
                );
            }
            if let Ok(raw) = nsenter_ip(rt.pid, &["-j", "neigh", "show"]) {
                for (mac, ips) in parse_neighbor_ips(&raw) {
                    let entry = neighbor_ips.entry(mac).or_default();
                    for ip in ips {
                        if !entry.contains(&ip) {
                            entry.push(ip);
                        }
                    }
                }
            }
        }
        let mut cfg = self.logical.clone();
        for node in &mut cfg.nodes {
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
            }
            match node.backend {
                NodeBackend::Vm => {
                    if let Some(rt) = self.vms.get_mut(&node.ref_name) {
                        let running = rt.is_running();
                        node.status = if rt.error.is_some() {
                            "error".into()
                        } else if running {
                            "running".into()
                        } else {
                            "stopped".into()
                        };
                        node.error = rt.error.clone();
                        for port in &mut node.ports {
                            if let Some(nic) = port.nic {
                                if let Some(n) = rt.nics.get(nic) {
                                    port.ifname = Some(n.tap.clone());
                                    port.mac = Some(n.mac.clone());
                                }
                            }
                        }
                    } else {
                        node.status = "missing".into();
                        node.error = Some("la VM no existe".into());
                    }
                }
                NodeBackend::Netns => {
                    if let Some(rt) = self.routers.get_mut(&node.ref_name) {
                        match rt.child.try_wait() {
                            Ok(Some(st)) => {
                                node.status = "error".into();
                                node.error = Some(format!("el proceso del router terminó ({st})"));
                            }
                            Ok(None) => {
                                node.status = "running".into();
                                node.error = None;
                            }
                            Err(err) => {
                                node.status = "error".into();
                                node.error = Some(err.to_string());
                            }
                        }
                    } else {
                        node.status = "stopped".into();
                    }
                }
                NodeBackend::Bridge => {
                    node.status = if link_exists(&node.ref_name) {
                        "up".into()
                    } else {
                        "missing".into()
                    };
                }
                NodeBackend::Uplink => {
                    node.status = if self.logical.uplink.is_some() {
                        "active".into()
                    } else {
                        "inactive".into()
                    };
                }
            }
            // Telemetría de interfaces del netns del laboratorio (bridges,
            // taps, veth del switch y extremo del uplink).
            let netns = (node.backend == NodeBackend::Netns)
                .then(|| router_ifaces.get(&node.ref_name))
                .flatten();
            for port in &mut node.ports {
                if let Some(ifname) = port.ifname.as_deref() {
                    let live = netns
                        .and_then(|map| map.get(ifname))
                        .or_else(|| ifaces_by_name.get(ifname).copied());
                    if let Some(iface) = live {
                        if port.mac.is_none() && !iface.mac.is_empty() {
                            port.mac = Some(iface.mac.clone());
                        }
                        if port.addresses.is_empty() {
                            port.addresses = iface.addresses.clone();
                        }
                    }
                }
                if node.backend == NodeBackend::Vm {
                    if let Some(mac) = port.mac.as_deref() {
                        if let Some(ips) = neighbor_ips.get(&mac.to_ascii_lowercase()) {
                            for ip in ips {
                                if !port.addresses.contains(ip) {
                                    port.addresses.push(ip.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        cfg
    }

    /// Restaura la topología lógica desde `lab.json` o la sintetiza a partir
    /// de la topología L2 cuando el laboratorio guardado no la tenía.
    pub(super) fn restore_logical(&mut self, cfg: LogicalConfig) -> Result<Value> {
        // El plano realista se conserva aunque la topología lógica esté vacía.
        self.logical.realistic = cfg.realistic.clone();
        if cfg.nodes.is_empty() && cfg.cables.is_empty() && cfg.uplink.is_none() {
            return self.synthesize_logical();
        }
        // El uplink requiere reautorización tras reiniciar el backend.
        self.logical.uplink = None;
        for node in &cfg.nodes {
            if self.logical.nodes.iter().any(|n| n.id == node.id) {
                let existing_idx = self
                    .logical
                    .nodes
                    .iter()
                    .position(|n| n.id == node.id)
                    .unwrap_or(0);
                let mut merged = node.clone();
                // Conserva la referencia real del backend ya creado.
                merged.ref_name = self.logical.nodes[existing_idx].ref_name.clone();
                if merged.backend == NodeBackend::Uplink {
                    merged.status = "inactive".into();
                    for port in &mut merged.ports {
                        port.ipv4 = None;
                        port.dhcp = false;
                    }
                }
                if merged.backend == NodeBackend::Vm {
                    // Estado/ifnames reales de los taps.
                    if let Some(rt) = self.vms.get(&merged.ref_name) {
                        for p in &mut merged.ports {
                            if let Some(nic) = p.nic {
                                if let Some(n) = rt.nics.get(nic) {
                                    p.ifname = Some(n.tap.clone());
                                }
                            }
                        }
                    }
                }
                self.logical.nodes[existing_idx] = merged;
                continue;
            }
            match node.backend {
                NodeBackend::Netns => {
                    let ports = node.ports.len().max(1) as u32;
                    self.create_netns_router(&node.ref_name, ports, node.x, node.y, &node.subtype)?;
                    if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == node.id) {
                        let mut merged = node.clone();
                        merged.ref_name = node.ref_name.clone();
                        merged.status = n.status.clone();
                        *n = merged;
                    } else if let Some(n) = self.logical.nodes.last_mut() {
                        let mut merged = node.clone();
                        merged.status = n.status.clone();
                        *n = merged;
                    }
                }
                NodeBackend::Uplink => {
                    let mut ports = node.ports.clone();
                    for port in &mut ports {
                        port.ipv4 = None;
                    }
                    self.logical.nodes.push(LogicalNode {
                        ports,
                        router: None,
                        status: "inactive".into(),
                        error: None,
                        ..node.clone()
                    });
                }
                NodeBackend::Vm => {
                    // Una VM ausente en este punto se registra como nodo huérfano.
                    self.logical.nodes.push(node.clone());
                }
                NodeBackend::Bridge => {
                    if link_exists(&node.ref_name) {
                        self.logical.nodes.push(node.clone());
                    }
                }
            }
        }
        self.logical.hood_positions = cfg.hood_positions;
        for cable in &cfg.cables {
            if self.logical.cables.iter().any(|c| c.id == cable.id) {
                continue;
            }
            self.connect_cable(cable.a.clone(), cable.b.clone())?;
        }
        // Aplica la configuración de cada router netns después de cablear
        // (los puertos ya tienen interfaz asignada).
        let routers: Vec<(String, RouterConfig, Vec<RouterPortConfig>)> = self
            .logical
            .nodes
            .iter()
            .filter(|n| n.backend == NodeBackend::Netns)
            .map(|n| {
                (
                    n.ref_name.clone(),
                    n.router.clone().unwrap_or(RouterConfig {
                        forwarding: true,
                        ..RouterConfig::default()
                    }),
                    n.ports
                        .iter()
                        .map(|p| RouterPortConfig {
                            id: p.id.clone(),
                            ipv4: p.ipv4.clone(),
                        })
                        .collect(),
                )
            })
            .collect();
        for (name, config, ports) in routers {
            self.configure_router(&name, config, ports)?;
        }
        self.reapply_realistic_shaping();
        Ok(
            json!({ "restored": true, "nodes": self.logical.nodes.len(), "cables": self.logical.cables.len() }),
        )
    }

    /// Sintetiza nodos/cables lógicos a partir de las NICs ya conectadas a
    /// bridges (migración de laboratorios guardados sin campo `logical`).
    pub(super) fn synthesize_logical(&mut self) -> Result<Value> {
        let vm_names: Vec<String> = self.vms.keys().cloned().collect();
        for name in vm_names {
            let (role, subtype) = match self.vms.get(&name) {
                Some(rt) => (rt.spec.role.clone(), rt.spec.subtype.clone()),
                None => continue,
            };
            let nic_count = self.vms.get(&name).map(|r| r.nics.len()).unwrap_or(0);
            self.register_vm_node(&name, &role, &subtype, nic_count);
        }
        let bridges: Vec<String> = self.user_bridges.clone();
        for b in &bridges {
            self.ensure_bridge_node(b);
        }
        for name in self.vms.keys().cloned().collect::<Vec<_>>() {
            let nics: Vec<(usize, String)> = match self.vms.get(&name) {
                Some(rt) => rt
                    .spec
                    .nics
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (i, n.bridge.clone()))
                    .collect(),
                None => continue,
            };
            let node_id = format!("vm:{name}");
            for (i, bridge) in nics {
                if bridge.is_empty() {
                    continue;
                }
                let br_node = format!("br:{bridge}");
                if !self.logical.nodes.iter().any(|n| n.id == br_node) {
                    continue;
                }
                let port = self
                    .logical
                    .nodes
                    .iter()
                    .find(|n| n.id == node_id)
                    .and_then(|n| n.ports.iter().find(|p| p.nic == Some(i)))
                    .map(|p| p.id.clone());
                let Some(port) = port else { continue };
                let a = CableEndpoint {
                    node: node_id.clone(),
                    port,
                };
                if self.cable_on_port(&a).is_some() {
                    continue;
                }
                let Some(br_port) = self.alloc_free_port(&br_node) else {
                    continue;
                };
                let b = CableEndpoint {
                    node: br_node,
                    port: br_port,
                };
                if let Err(err) = self.connect_cable(a, b) {
                    tracing::warn!("sintetizando cable de VM {name}: {err}");
                }
            }
        }
        Ok(
            json!({ "synthesized": true, "nodes": self.logical.nodes.len(), "cables": self.logical.cables.len() }),
        )
    }

    /// Añade un puerto/NIC lógico a un switch-bridge, router netns o VM detenida.
    pub(super) fn add_node_port(&mut self, node_id: &str) -> Result<Value> {
        let node = self
            .node_clone(node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
        let default_connector =
            crate::realistic::default_connector_for_node(node.kind, &node.subtype);
        match node.backend {
            NodeBackend::Bridge => {
                let port = self
                    .alloc_free_port(node_id)
                    .ok_or_else(|| anyhow!("el nodo {} no puede añadir más puertos", node.name))?;
                Ok(json!({ "node": node_id, "port": port }))
            }
            NodeBackend::Netns => {
                if node.ports.len() >= 8 {
                    bail!("el router {} ya tiene el máximo de 8 puertos", node.name);
                }
                let mut n = node.ports.len() + 1;
                let port_id = loop {
                    let id = format!("p{n}");
                    if !node.ports.iter().any(|p| p.id == id) {
                        break id;
                    }
                    n += 1;
                };
                let idx = self
                    .node_index(node_id)
                    .ok_or_else(|| anyhow!("nodo lógico no encontrado"))?;
                self.logical.nodes[idx].ports.push(LogicalPort {
                    id: port_id.clone(),
                    name: format!("Puerto {n}"),
                    nic: None,
                    ifname: None,
                    ipv4: None,
                    connector: default_connector,
                    ..Default::default()
                });
                Ok(json!({ "node": node_id, "port": port_id }))
            }
            NodeBackend::Vm => {
                let vm_name = node.ref_name.clone();
                let idx = self
                    .node_index(node_id)
                    .ok_or_else(|| anyhow!("nodo lógico no encontrado"))?;
                let existing_nics = self
                    .vms
                    .get(&vm_name)
                    .map(|rt| rt.nics.len())
                    .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                if existing_nics >= MAX_NICS {
                    bail!("máximo {MAX_NICS} NICs por VM");
                }
                let nic_index = existing_nics;
                let tap = tap_name(&format!("{vm_name}#{nic_index}"));
                if self
                    .vms
                    .values()
                    .any(|v| v.nics.iter().any(|n| n.tap == tap))
                {
                    bail!("colisión de nombre de tap para {vm_name}");
                }
                let (export, port_id, tap) = {
                    let rt = self
                        .vms
                        .get_mut(&vm_name)
                        .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                    if rt.is_running() {
                        bail!("detén la VM {vm_name} antes de añadir una NIC");
                    }
                    let mac = resolve_mac(None, &vm_name, nic_index)?;
                    rt.spec.nics.push(NicSpec {
                        bridge: String::new(),
                        mac: Some(mac.clone()),
                    });
                    rt.nics.push(NicRuntime {
                        tap: tap.clone(),
                        mac,
                    });
                    if let Some(first) = rt.spec.nics.first() {
                        rt.spec.bridge = first.bridge.clone();
                        rt.spec.mac = first.mac.clone();
                    }
                    let export = serde_json::to_value(rt.info())?;
                    (export, format!("nic{nic_index}"), tap)
                };
                self.logical.nodes[idx].ports.push(LogicalPort {
                    id: port_id.clone(),
                    name: format!("NIC {}", idx_nic_label(&port_id)),
                    nic: Some(idx_nic_index(&port_id).unwrap_or(0)),
                    ifname: Some(tap),
                    ipv4: None,
                    connector: default_connector,
                    ..Default::default()
                });
                Ok(json!({ "node": node_id, "port": port_id, "vm": export }))
            }
            NodeBackend::Uplink => bail!("el nodo Internet no permite puertos adicionales"),
        }
    }

    /// Quita un puerto/NIC lógico liberado (sin cables).
    pub(super) fn del_node_port(&mut self, node_id: &str, port_id: &str) -> Result<Value> {
        let node = self
            .node_clone(node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
        let Some(port) = node.ports.iter().find(|p| p.id == port_id).cloned() else {
            bail!("el puerto {port_id} no existe en {}", node.name);
        };
        let ep = CableEndpoint {
            node: node_id.to_string(),
            port: port_id.to_string(),
        };
        if self.cable_on_port(&ep).is_some() {
            bail!(
                "el puerto {}:{} tiene un cable conectado",
                node.name,
                port_id
            );
        }
        match node.backend {
            NodeBackend::Bridge => {
                if node.ports.len() <= 1 {
                    bail!("el switch debe conservar al menos un puerto");
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Netns => {
                if node.ports.len() <= 1 {
                    bail!("el router debe conservar al menos un puerto");
                }
                if port.ifname.is_some() && self.routers.contains_key(&node.ref_name) {
                    if let Some(rt) = self.logical.nodes.iter_mut().find(|n| n.id == node_id) {
                        if rt.router.as_ref().and_then(|r| r.wan_port.as_deref()) == Some(port_id) {
                            bail!("el puerto {} es el WAN del router", port_id);
                        }
                    }
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Vm => {
                let vm_name = node.ref_name.clone();
                let Some(nic) = port.nic else {
                    bail!("el puerto {port_id} no corresponde a una NIC");
                };
                let Some(max_nic) = node.ports.iter().filter_map(|p| p.nic).max() else {
                    bail!("la VM no tiene NICs");
                };
                if nic != max_nic || node.ports.len() <= 1 {
                    bail!("solo se puede quitar la última NIC y la VM debe conservar al menos una");
                }
                let idx = self.node_index(node_id).unwrap_or(0);
                {
                    let rt = self
                        .vms
                        .get_mut(&vm_name)
                        .ok_or_else(|| anyhow!("la VM {vm_name} no existe"))?;
                    if rt.is_running() {
                        bail!("detén la VM {vm_name} antes de quitar una NIC");
                    }
                    rt.spec.nics.pop();
                    rt.nics.pop();
                    if let Some(first) = rt.spec.nics.first() {
                        rt.spec.bridge = first.bridge.clone();
                        rt.spec.mac = first.mac.clone();
                    }
                }
                self.logical.nodes[idx].ports.retain(|p| p.id != port_id);
            }
            NodeBackend::Uplink => bail!("el nodo Internet no permite quitar su puerto"),
        }
        Ok(json!({ "node": node_id, "port": port_id, "deleted": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logical_con_evaluacion() -> LogicalConfig {
        let mut cfg = LogicalConfig::default();
        cfg.nodes.push(LogicalNode {
            id: "n1".into(),
            name: "PC1".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: "pc".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: "PC1".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "p1".into(),
                connector: Some(ConnectorKind::Rj45),
                ..Default::default()
            }],
            router: None,
            status: "up".into(),
            error: None,
        });
        cfg.nodes.push(LogicalNode {
            id: "n2".into(),
            name: "PC2".into(),
            kind: NodeKind::Equipment,
            backend: NodeBackend::Vm,
            subtype: "pc".into(),
            color: String::new(),
            icon: String::new(),
            ref_name: "PC2".into(),
            x: 0.0,
            y: 0.0,
            ports: vec![LogicalPort {
                id: "p1".into(),
                ..Default::default()
            }],
            router: None,
            status: "up".into(),
            error: None,
        });
        cfg.cables.push(LogicalCable {
            id: "c1".into(),
            a: CableEndpoint {
                node: "n1".into(),
                port: "p1".into(),
            },
            b: CableEndpoint {
                node: "n2".into(),
                port: "p1".into(),
            },
            ..Default::default()
        });
        cfg.realistic
            .equipment
            .insert("n1".into(), PlanPoint { x: 1.0, y: 1.0 });
        cfg.realistic
            .equipment
            .insert("n2".into(), PlanPoint { x: 4.0, y: 1.0 });
        cfg.realistic.cables.insert(
            "c1".into(),
            CableInstall {
                medium: CableMedium::UtpCat6,
                ..Default::default()
            },
        );
        cfg
    }

    #[test]
    fn firma_de_shaping_incluye_geometria_zonas_paredes_y_conectores() {
        let base = logical_con_evaluacion();
        let sig = shaping_signature(&base);

        // Geometría: mover el extremo cambia longitud y retardo efectivo.
        let mut moved = base.clone();
        moved
            .realistic
            .equipment
            .insert("n2".into(), PlanPoint { x: 8.0, y: 1.0 });
        assert_ne!(sig, shaping_signature(&moved));

        // Zona EMI: aparece penalización de pérdida/jitter.
        let mut emi = base.clone();
        emi.realistic.interference.push(InterferenceZone {
            id: "z1".into(),
            label: "Motor".into(),
            center: PlanPoint { x: 2.5, y: 1.0 },
            radius_m: 0.5,
        });
        let sig_emi = shaping_signature(&emi);
        assert_ne!(sig, sig_emi);
        assert!(sig_emi[0].2.iter().any(|a| a == "loss"));

        // Pared bloqueante: enlace caído con loss 100 %.
        let mut walled = base.clone();
        walled.realistic.walls.push(PlanWall {
            id: "w1".into(),
            label: "Pared".into(),
            a: PlanPoint { x: 2.5, y: 0.0 },
            b: PlanPoint { x: 2.5, y: 3.0 },
            kind: PlanWallKind::Wall,
            capacity: 0,
            ..Default::default()
        });
        let sig_wall = shaping_signature(&walled);
        assert_ne!(sig, sig_wall);
        assert_eq!(sig_wall[0].1, LinkState::Down);
        assert!(sig_wall[0].2.windows(2).any(|w| w == ["loss", "100.00%"]));

        // Conector incompatible: también tumba el enlace.
        let mut connector = base.clone();
        connector.nodes[0].ports[0].connector = Some(ConnectorKind::Sfp);
        let sig_conn = shaping_signature(&connector);
        assert_ne!(sig, sig_conn);
        assert_eq!(sig_conn[0].1, LinkState::Down);
    }
}

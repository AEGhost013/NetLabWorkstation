//! Topología lógica: nodos, puertos, cables, layout y estado.
//!
//! Este módulo implementa, como métodos de `Sup` (el estado del supervisor),
//! las operaciones de la vista lógica del laboratorio: crear/borrar nodos
//! (VMs, bridges, routers netns e Internet), gestionar sus puertos, conectar y
//! desconectar cables, guardar posiciones del lienzo, restaurar la topología
//! desde `lab.json` y calcular el estado vivo que se enseña en la UI.
//!
//! Idea clave para quien empieza con Rust:
//! - `Sup` es la estructura dueña del estado; los métodos `&self` solo leen y
//!   los `&mut self` pueden modificar campos (incluidas las listas
//!   `self.logical.nodes` / `self.logical.cables`).
//! - Muchas funciones devuelven `Result<T>`: `Ok(valor)` si todo va bien y
//!   `Err(error)` si algo falla. El operador `?` propaga ese error al llamador
//!   sin necesidad de escribir un `match` en cada paso.
//! - Los "backends" (`NodeBackend`) indican cómo se materializa un nodo en la
//!   realidad: una VM QEMU, un bridge Linux, un router en su propio netns, o
//!   el uplink autorizado a Internet.
//!
//! Las funciones puras (cálculo de ids, nombres de veth, posiciones, etc.)
//! viven en `logical_model.rs`; aquí se combinan con las primitivas de red
//! (`ip`, `nsenter_ip`, `vm_set_nic_bridge`, etc.).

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

impl Sup {
    /// Extremo lógico correspondiente a la NIC `nic` de una VM.
    ///
    /// Busca el nodo cuyo id es `vm:<name>` y dentro de él el puerto asociado
    /// a esa NIC (`port.nic == Some(nic)`). Devuelve `None` si la VM no tiene
    /// nodo lógico o esa NIC no existe como puerto.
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
    ///
    /// - Valida el nombre del bridge y comprueba que el enlace exista.
    /// - Si la NIC aún no tiene extremo lógico, solo actualiza el bridge de la
    ///   NIC en la VM (sin cable en la topología lógica).
    /// - Si ya existe cable en ese puerto, lo desconecta antes de reconectar.
    /// - Si el bridge ya tiene nodo lógico (`br:<bridge>`), reserva un puerto
    ///   libre y crea el cable; si no, actualiza la NIC y refresca el nombre de
    ///   interfaz (`ifname`) del tap real.
    ///
    /// Efectos laterales: modifica la topología lógica y, a través de
    /// `vm_set_nic_bridge`/`connect_cable`, la configuración de red de la VM.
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
        // `let ... else`: si no hay extremo lógico para la NIC, se sale del
        // método tras asociar la NIC al bridge directamente.
        let Some(ep) = self.vm_endpoint(name, nic) else {
            self.vm_set_nic_bridge(name, nic, Some(bridge))?;
            return Ok(json!({ "name": name, "bridge": bridge, "nic": nic }));
        };
        if let Some(existing) = self.cable_on_port(&ep) {
            self.disconnect_cable(&existing.id)?;
        }
        let br_node = format!("br:{bridge}");
        if self.logical.nodes.iter().any(|n| n.id == br_node) {
            // `ok_or_else` convierte `None` en un error con mensaje; el `?` lo
            // devuelve al llamador si no hay puertos libres.
            let port = self
                .alloc_free_port(&br_node)
                .ok_or_else(|| anyhow!("el switch {bridge} no tiene puertos libres"))?;
            let b = CableEndpoint {
                node: br_node,
                port,
            };
            self.connect_cable(ep, b)?;
        } else {
            // Sin nodo lógico de bridge: basta con apuntar la NIC al bridge y
            // rellenar el `ifname` del puerto con el tap real de la VM.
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
    ///
    /// Si la NIC tiene un cable lógico lo desconecta (lo que deshace sus
    /// primitivas de red), quita el bridge asignado a la NIC y limpia el
    /// `ifname` del puerto lógico. El tap de la VM no se destruye aquí.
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
    ///
    /// Se basa en el número de nodos ya existentes (ver `auto_pos_for`).
    pub(super) fn auto_pos(&self) -> (f64, f64) {
        auto_pos_for(self.logical.nodes.len())
    }

    /// Crea (si falta) el nodo lógico «Internet» del laboratorio.
    ///
    /// No modifica la red: solo añade el nodo con su puerto `uplink` si aún no
    /// existe ningún nodo con backend `Uplink`. Si el uplink ya está
    /// autorizado, rellena la IPv4 del puerto (`lab_ip/30`); si no, queda
    /// `None`.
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
            ref_name: "internet".into(),
            x: 700.0,
            y: 110.0,
            ports: vec![LogicalPort {
                id: "uplink".into(),
                name: "uplink".into(),
                nic: None,
                ifname: Some(UPLINK_IF.into()),
                ipv4: self
                    .logical
                    .uplink
                    .as_ref()
                    .map(|u| format!("{}/30", u.lab_ip)),
                ..Default::default()
            }],
            router: None,
            status: "inactive".into(),
            error: None,
        });
    }

    /// Crea (si falta) el nodo lógico de un bridge y le asigna puertos.
    ///
    /// Atajo con 8 puertos y `reset_ports = true`: si el nodo ya existe pero
    /// se quedó sin puertos, vuelve a generarlos.
    pub(super) fn ensure_bridge_node(&mut self, name: &str) {
        self.ensure_bridge_node_for(name, 8, true);
    }

    /// Asegura el nodo lógico de un bridge con `count` puertos.
    ///
    /// - Si el nodo `br:<name>` ya existe, solo regenera sus puertos cuando
    ///   `reset_ports` es `true` y la lista está vacía.
    /// - Si no existe, lo crea como `NodeKind::Switch` / `NodeBackend::Bridge`
    ///   en una posición automática, con `count.max(1)` puertos y estado `up`.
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
    ///
    /// Es idempotente: si ya hay un nodo `vm:<name>` no hace nada. Traduce el
    /// rol de la VM a `NodeKind`/`subtype`, genera `nic_count` puertos
    /// numerados como `nicN` y parte del estado `stopped` (el estado vivo se
    /// refresca luego con `state_logical`).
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
        self.logical.nodes.push(LogicalNode {
            id,
            name: name.to_string(),
            kind,
            backend: NodeBackend::Vm,
            subtype: if subtype.is_empty() {
                sub.to_string()
            } else {
                subtype.to_string()
            },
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
    ///
    /// Devuelve `.cloned()` para soltar el préstamo (`borrow`) sobre `self` y
    /// poder modificar `self` después mientras se usa la copia.
    pub(super) fn node_clone(&self, id: &str) -> Option<LogicalNode> {
        self.logical.nodes.iter().find(|n| n.id == id).cloned()
    }

    /// Índice del nodo lógico `id` dentro de `self.logical.nodes`.
    pub(super) fn node_index(&self, id: &str) -> Option<usize> {
        self.logical.nodes.iter().position(|n| n.id == id)
    }

    /// Copia del puerto `port_id` del nodo `node_id`, si existe.
    pub(super) fn port_clone(&self, node_id: &str, port_id: &str) -> Option<LogicalPort> {
        self.logical
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .and_then(|n| n.ports.iter().find(|p| p.id == port_id))
            .cloned()
    }

    /// Asigna (o limpia con `None`) el nombre de interfaz real de un puerto.
    ///
    /// Silencioso si el nodo o el puerto no existen: se usa como utilidad de
    /// actualización tras operaciones de red.
    pub(super) fn set_port_ifname(&mut self, node_id: &str, port_id: &str, ifname: Option<String>) {
        if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == node_id) {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == port_id) {
                p.ifname = ifname;
            }
        }
    }

    /// Busca el cable conectado a un extremo (da igual si está en `a` o `b`).
    ///
    /// Devuelve una copia para no retener el préstamo de `self.logical.cables`.
    pub(super) fn cable_on_port(&self, ep: &CableEndpoint) -> Option<LogicalCable> {
        self.logical
            .cables
            .iter()
            .find(|c| c.a == *ep || c.b == *ep)
            .cloned()
    }

    /// Primer puerto libre (sin cable) de un nodo.
    ///
    /// Recorre los puertos en orden y devuelve el id del primero que no tenga
    /// cable asociado. Usa `find_map`: transforma cada puerto en `Some(id)` si
    /// está libre o `None` si está ocupado y para en el primer `Some`.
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
    ///
    /// Valida el nombre, que no haya duplicados y que la pareja
    /// (`kind`, `backend`) esté permitida. Según el backend:
    /// - `Vm`: crea la VM (bits de QEMU incluidos) y ajusta su nodo lógico a
    ///   las coordenadas/tipo pedidos.
    /// - `Bridge`: crea el bridge y su nodo switch con los puertos indicados.
    /// - `Netns`: crea un router en su netns (`rt:<name>`).
    /// - `Uplink`: añade el nodo Internet (`inet:internet`) sin tocar la red.
    ///
    /// Errores: nombre inválido, duplicado, combinación no soportada, Internet
    /// repetido, número de puertos fuera de rango o fallo del backend.
    /// Devuelve el nodo serializado (o un resumen según el backend).
    pub(super) fn create_node(&mut self, req: NodeCreateRequest) -> Result<Value> {
        let name = req.name.trim().to_string();
        validate_logical_name(&name)?;
        if self.logical.nodes.iter().any(|n| n.name == name) {
            bail!("ya existe un nodo lógico llamado {name}");
        }
        let kind = req.kind;
        let backend = req.backend;
        // `matches!` compara la tupla contra varios patrones permitidos sin
        // escribir una cadena de `if`/`else`.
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

        match backend {
            NodeBackend::Vm => {
                // Si no se piden puertos, se elige un número por defecto según
                // el tipo de nodo (router 2, switch 4, equipo 1).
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
                // `unwrap_or` usa un `VmSpec` por defecto si el cliente no
                // envía una especificación de VM; luego se sobrescriben los
                // campos que el nodo lógico manda (nombre, rol, NICs...).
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
                // `add_vm` registra la VM y su nodo lógico asociado; después se
                // retocan posición/tipo/subtipo para respetar lo pedido.
                self.add_vm(vm, false)?;
                let id = format!("vm:{name}");
                if let Some(n) = self.logical.nodes.iter_mut().find(|n| n.id == id) {
                    n.x = x;
                    n.y = y;
                    n.kind = kind;
                    n.subtype = if subtype.is_empty() {
                        n.subtype.clone()
                    } else {
                        subtype.clone()
                    };
                }
                // Cadena de `Option`/`Result`: clona el nodo, lo serializa a
                // JSON, convierte la ausencia en error y, si había ISO, la
                // añade al objeto JSON resultante.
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
                // Un bridge admite entre 1 y 32 puertos (8 por defecto).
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
                    n.ports = logical_ports(ports, false);
                }
                Ok(json!({ "id": id, "name": name, "kind": "switch", "backend": "bridge" }))
            }
            NodeBackend::Netns => {
                // Router netns: entre 1 y 8 puertos (2 por defecto).
                let ports = if req.ports == 0 { 2 } else { req.ports };
                if ports == 0 || ports > 8 {
                    bail!("el número de puertos de un router netns debe estar entre 1 y 8");
                }
                self.create_netns_router(&name, ports, x, y, &subtype)?;
                Ok(
                    json!({ "id": format!("rt:{name}"), "name": name, "kind": "router", "backend": "netns" }),
                )
            }
            NodeBackend::Uplink => {
                // Nodo Internet: no se crea ninguna interfaz aquí; el uplink
                // real solo se activa con autorización explícita.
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
                    ref_name: "internet".into(),
                    x,
                    y,
                    ports: vec![LogicalPort {
                        id: "uplink".into(),
                        name: "uplink".into(),
                        nic: None,
                        ifname: Some("nluplink-l".into()),
                        ipv4: self
                            .logical
                            .uplink
                            .as_ref()
                            .map(|u| format!("{}/30", u.lab_ip)),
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
    ///
    /// Se niega a borrar el bridge base `lab0`. Primero recolecta y desconecta
    /// todos los cables del nodo y luego destruye el backend: elimina la VM,
    /// el bridge, mata el proceso del router netns y limpia sus archivos, o
    /// desactiva el uplink en memoria.
    ///
    /// Errores: nodo inexistente, intento de borrar `lab0` o fallo al
    /// desconectar/eliminar el backend.
    pub(super) fn delete_node(&mut self, id: &str) -> Result<Value> {
        let node = self
            .node_clone(id)
            .ok_or_else(|| anyhow!("nodo no encontrado"))?;
        if node.backend == NodeBackend::Bridge && node.ref_name == "lab0" {
            bail!("no se puede eliminar el bridge base lab0");
        }
        // Se copian primero los ids de cable a un `Vec` porque `disconnect_cable`
        // necesita `&mut self` y no se puede iterar `self.logical.cables`
        // mientras se modifica.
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
                // Mata el proceso del router y elimina socket/directorio; los
                // `let _ =` descartan errores de limpieza best-effort.
                if let Some(mut rt) = self.routers.remove(&node.ref_name) {
                    let _ = rt.child.kill();
                    let _ = rt.child.wait();
                    let _ = fs::remove_file(&rt.shell_sock);
                }
                let _ = fs::remove_dir_all(self.dir.join("routers").join(&node.ref_name));
                self.logical.nodes.retain(|n| n.id != id);
            }
            NodeBackend::Uplink => {
                // Desconectar Internet solo lo quita de la topología y anula
                // la autorización en memoria; no hay enlace que borrar aquí.
                self.logical.nodes.retain(|n| n.id != id);
                self.logical.uplink = None;
            }
        }
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Guarda posiciones de la vista lógica o de la vista de detalle.
    ///
    /// `view` debe ser `"logical"` (posiciones por id de nodo en `nodes`) o
    /// `"hood"` (se guarda el mapa completo en `hood_positions`). Cualquier
    /// otro valor devuelve error. `HashMap` permite buscar la posición de cada
    /// nodo por su id en tiempo casi constante.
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

    /// Crea un cable lógico entre dos puertos y materializa las primitivas.
    ///
    /// Pasos principales:
    /// 1. Valida que ambos nodos existan, sean distintos y que los puertos
    ///    existan (los puertos `auto`/`new`/vacíos se resuelven a uno libre).
    /// 2. Normaliza el orden por `backend_rank` (las combinaciones de
    ///    `(a_backend, b_backend)` se tratan siempre ordenadas).
    /// 3. Comprueba que los puertos estén libres (si ya existe exactamente ese
    ///    cable devuelve el existente) y que Internet no tenga otro cable.
    /// 4. Según los backends, crea bridges auxiliares, veths o mueve el uplink;
    ///    guarda en el cable los nombres reales de interfaz (`if_a`/`if_b`).
    /// 5. Si algo falla, hace limpieza best-effort de bridge auxiliar y NICs.
    /// 6. Solo si todo fue bien añade el cable a `self.logical.cables`.
    ///
    /// Errores: nodos/puertos inexistentes, autoconxión, puerto ocupado,
    /// combinación no soportada o fallo de las primitivas `ip`/netns.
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
        // Se intercambian los extremos y se vuelve a llamar recursivamente.
        if backend_rank(a_node.backend) > backend_rank(b_node.backend) {
            return self.connect_cable(b, a);
        }
        // Los parámetros se reasignan abajo para resolver puertos `auto`.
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
        // Se trabaja con copias de los puertos para no mantener préstamos de
        // `self` mientras se modifican node/cables más abajo.
        let Some(a_port) = self.port_clone(&a.node, &a.port) else {
            bail!("el puerto {} no existe en {}", a.port, a_node.name);
        };
        let Some(b_port) = self.port_clone(&b.node, &b.port) else {
            bail!("el puerto {} no existe en {}", b.port, b_node.name);
        };
        // Idempotencia: si el mismo par ya está cableado se devuelve el cable
        // existente en vez de duplicarlo; si el puerto está ocupado por otro
        // extremo distinto, es error.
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
        // Closure auxiliar: obtiene el tap real de una NIC o, si la VM aún no
        // tiene runtime/esa NIC, calcula el nombre determinista esperado.
        let tap_of = |vm: &str, nic: usize, sup: &Sup| -> String {
            sup.vms
                .get(vm)
                .and_then(|rt| rt.nics.get(nic))
                .map(|n| n.tap.clone())
                .unwrap_or_else(|| tap_name(&format!("{vm}#{nic}")))
        };
        // IIFE (closure invocada al instante): encapsula todo el cableado en un
        // `Result<()>` para poder limpiar de forma centralizada si falla a
        // mitad de camino, antes de añadir el cable a la lista.
        let outcome: Result<()> = (|| {
            // El orden de los brazos importa: solo se llega aquí con el backend
            // de menor `backend_rank` en `a`, por eso las combinaciones
            // invertidas (p. ej. Bridge→Vm) no aparecen.
            match (a_node.backend, b_node.backend) {
                // VM ↔ VM: se crea un bridge auxiliar al que se cuelgan ambas
                // NICs (sus taps), de modo que ambas VMs compartan L2.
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
                // VM ↔ Bridge: la NIC se asocia directamente al bridge real
                // existente; no hace falta bridge auxiliar ni veth.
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
                // VM ↔ router netns: bridge auxiliar para el tap de la VM y un
                // par veth cuyo extremo `vb` se mueve al netns del router.
                (NodeBackend::Vm, NodeBackend::Netns) => {
                    let nic = a_port.nic.ok_or_else(|| anyhow!("puerto de VM inválido"))?;
                    let pid = self.router_pid(&b_node.ref_name)?;
                    let aux = aux_bridge_for(&format!("{id}:{}{}", a_node.id, b_node.id));
                    self.add_aux_bridge(&aux)?;
                    self.vm_set_nic_bridge(&a_node.ref_name, nic, Some(&aux))?;
                    let (va, vb) = veth_names_for(&id, "vr");
                    ip(&["link", "add", &va, "type", "veth", "peer", "name", &vb])?;
                    // `and_then` encadena pasos que pueden fallar: mover `vb`
                    // al netns, subirlo, y conectar/subir `va` en el bridge
                    // auxiliar. Si algún paso falla, se borra el veth `va`.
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
                // VM ↔ uplink: bridge auxiliar para el tap de la VM; el extremo
                // `nluplink-l` (si existe) se cuelga de ese bridge auxiliar.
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
                // Bridge ↔ Bridge: se conectan mediante un par veth,
                // colocando cada extremo como miembro de un bridge.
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
                // Bridge ↔ router netns: veth con un extremo en el bridge y el
                // otro dentro del netns del router.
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
                // Bridge ↔ uplink: el extremo `nluplink-l` se hace miembro del
                // bridge directamente (sin veth).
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
                // Router netns ↔ router netns: veth con cada extremo movido al
                // netns del router correspondiente.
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
                // Router netns ↔ uplink: se mueve `nluplink-l` al netns del
                // router, que pasa a ser su puerto WAN con IP `lab_ip/30` y
                // ruta por defecto vía `host_ip`.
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
                    if let Some(idx) = self.node_index(&a.node) {
                        let info = self.logical.uplink.clone();
                        if let Some(rt) = self.logical.nodes[idx].router.as_mut() {
                            rt.wan_port = Some(a.port.clone());
                            if let Some(info) = info.as_ref() {
                                rt.default_gateway = Some(info.host_ip.clone());
                            }
                        }
                        if let Some(info) = info {
                            let cidr = format!("{}/30", info.lab_ip);
                            if let Some(p) = self.logical.nodes[idx]
                                .ports
                                .iter_mut()
                                .find(|p| p.id == a.port)
                            {
                                p.ipv4 = Some(cidr.clone());
                            }
                            if link_exists(UPLINK_IF) {
                                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                                let _ = nsenter_ip(pid, &["addr", "add", &cidr, "dev", UPLINK_IF]);
                                let _ = nsenter_ip(
                                    pid,
                                    &["route", "replace", "default", "via", &info.host_ip],
                                );
                            }
                        }
                    }
                    if self.routers.contains_key(&a_node.ref_name) {
                        let _ = self.sync_router_node(&a_node.ref_name);
                    }
                }
                _ => bail!("combinación de backends no soportada para cablear"),
            }
            Ok(())
        })();
        if let Err(err) = outcome {
            // Limpieza best-effort de lo que se haya podido crear: borra el
            // bridge auxiliar y desasocia las NICs de VM (sin propagar más
            // errores; se devuelve el error original).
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
    ///
    /// Recorre ambos extremos y limpia en orden: NICs de VM, interfaz uplink,
    /// extremos en netns (veth o devolución de `nluplink-l` al netns del
    /// supervisor), veth directo entre bridges, bridge auxiliar y, por último,
    /// referencias de puertos y el propio cable. La mayoría de operaciones de
    /// red son best-effort (`let _ = ...`) para no bloquear la desconexión por
    /// un enlace que ya no exista.
    ///
    /// Errores: cable inexistente o nodo del cable no encontrado.
    pub(super) fn disconnect_cable(&mut self, id: &str) -> Result<Value> {
        let cable = self
            .logical
            .cables
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| anyhow!("cable no encontrado"))?;
        let a_node = self
            .node_clone(&cable.a.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let b_node = self
            .node_clone(&cable.b.node)
            .ok_or_else(|| anyhow!("nodo del cable no encontrado"))?;
        let a_port = self.port_clone(&cable.a.node, &cable.a.port);
        let b_port = self.port_clone(&cable.b.node, &cable.b.port);

        // 1. Liberar NICs de VM (desengancha el tap aunque la VM esté viva).
        // Se itera sobre un array de pares para aplicar el mismo trato a ambos
        // extremos sin duplicar código.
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
                    // Caso especial del uplink dentro de un router: se limpia
                    // la IP, se baja la interfaz y se devuelve al netns del
                    // proceso supervisor (su pid) antes de quitar el master.
                    if cable.kind == "uplink_router" && ifname == UPLINK_IF {
                        let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "down"]);
                        let sup_pid = std::process::id().to_string();
                        let _ = nsenter_ip(pid, &["link", "set", UPLINK_IF, "netns", &sup_pid]);
                        if link_exists(UPLINK_IF) {
                            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
                            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
                        }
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
        Ok(json!({ "id": id, "deleted": true }))
    }

    /// Reserva un puerto libre; en un switch-bridge dinámico crea uno nuevo
    /// (`pN`) si todos los existentes están conectados.
    ///
    /// Solo los nodos con backend `Bridge` o `Netns` pueden crecer; un router
    /// netns está limitado a 8 puertos. Devuelve `None` si el nodo no existe,
    /// no admite más puertos o ya alcanzó su límite.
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
        // Busca el primer `pN` que no exista ya (los puertos podrían haberse
        // renombrado o eliminado y dejar huecos).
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
    ///
    /// Además elimina datos efímeros (IP del uplink, MACs y direcciones
    /// observadas) y ordena nodos y cables por id para que `lab.json` sea
    /// determinista entre ejecuciones.
    pub(super) fn config_logical(&self) -> LogicalConfig {
        // Se clona la configuración para no mutar el estado vivo del supervisor.
        let mut cfg = self.logical.clone();
        cfg.uplink = None;
        for node in &mut cfg.nodes {
            if node.backend == NodeBackend::Uplink {
                for port in &mut node.ports {
                    port.ipv4 = None;
                }
            }
            // Los campos de telemetría (MAC/IP observadas) no se persisten.
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
            }
        }
        cfg.nodes.sort_by(|a, b| a.id.cmp(&b.id));
        cfg.cables.sort_by(|a, b| a.id.cmp(&b.id));
        cfg
    }

    /// Topología lógica con estados/errores refrescados desde los backends.
    /// También rellena `mac` y `addresses` de los puertos con lo observado en
    /// el netns del lab y en el netns de cada router.
    ///
    /// Es de solo lectura sobre la red (excepto `try_wait` para comprobar
    /// procesos) aunque reciba `&mut self`: no persiste nada, solo construye y
    /// devuelve una copia enriquecida de `self.logical`.
    ///
    /// Efectos laterales: `try_wait` recoge el estado de salida de los routers
    /// netns hijos si han terminado. Los errores al leer interfaces/vecinos se
    /// ignoran y se muestran los datos disponibles.
    pub(super) fn state_logical(&mut self, interfaces: &[Iface]) -> LogicalConfig {
        // Índice por nombre de interfaz para buscar rápido la telemetría de
        // cada puerto. `HashMap<&str, &Iface>` presta datos de `interfaces`
        // sin clonarlos mientras viva el mapa.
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
            // Fusiona los vecinos de cada router en el mapa global por MAC,
            // evitando duplicar IPs ya conocidas.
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
        // Se parte de una copia y se recalcula todo (telemetría y estado) para
        // que no queden valores viejos si una interfaz desapareció.
        let mut cfg = self.logical.clone();
        for node in &mut cfg.nodes {
            for port in &mut node.ports {
                port.mac = None;
                port.addresses.clear();
            }
            // El estado depende del backend: runtime de VM, proceso del
            // router netns, existencia real del enlace del bridge, o si hay
            // uplink autorizado.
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
                    // `try_wait` no bloquea: `Ok(Some(st))` significa que el
                    // proceso hijo ya terminó (estado capturado), `Ok(None)`
                    // que sigue vivo y `Err` un fallo al consultarlo.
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
            // `then(...).flatten()` equivale a: si el backend es Netns, mirar
            // en las interfaces de su netns; si no, `None`.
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
                // Para VMs, completa las IPs con la caché ARP/NDP usando la MAC
                // del puerto (normalizada a minúsculas para coincidir con la
                // clave del mapa).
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
    ///
    /// Fusiona los nodos guardados con los ya creados por el arranque del lab
    /// (conservando `ref_name` real y taps), crea los routers netns que
    /// falten, vuelve a conectar los cables ausentes y, al final, aplica la
    /// configuración de cada router netns. El uplink siempre queda sin
    /// autorizar (`None`) hasta que el usuario lo autorice de nuevo.
    ///
    /// Errores: fallo al crear routers, conectar cables o configurar routers.
    pub(super) fn restore_logical(&mut self, cfg: LogicalConfig) -> Result<Value> {
        // Si no había topología lógica guardada (lab.json antiguo), se deduce
        // a partir de las VMs y bridges ya cargados.
        if cfg.nodes.is_empty() && cfg.cables.is_empty() && cfg.uplink.is_none() {
            return self.synthesize_logical();
        }
        // El uplink requiere reautorización tras reiniciar el backend.
        self.logical.uplink = None;
        for node in &cfg.nodes {
            // Si el nodo ya existe (creado al arrancar el backend), se fusiona
            // el guardado sobre el existente conservando estado real del
            // backend en lugar de duplicarlo.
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
                    // Uplink sin autorizar al arrancar: sin IP y en `inactive`;
                    // la syntax `..node.clone()` rellena el resto de campos.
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
        // Reconecta solo los cables que no existan ya; `connect_cable` crea de
        // nuevo las primitivas de red necesarias.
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
        Ok(
            json!({ "restored": true, "nodes": self.logical.nodes.len(), "cables": self.logical.cables.len() }),
        )
    }

    /// Sintetiza nodos/cables lógicos a partir de las NICs ya conectadas a
    /// bridges (migración de laboratorios guardados sin campo `logical`).
    ///
    /// Crea un nodo por VM y por bridge de usuario y luego un cable VM↔bridge
    /// por cada NIC que ya apunta a un bridge conocido. Los fallos al conectar
    /// un cable se registran como aviso y no abortan la síntesis.
    pub(super) fn synthesize_logical(&mut self) -> Result<Value> {
        // Copia de las claves porque se va a mutar `self` dentro del bucle y no
        // se puede iterar `self.vms` prestado mientras se modifica.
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
    ///
    /// - Bridge: reserva/crea un puerto `pN`.
    /// - Netns: añade un `pN` hasta el máximo de 8.
    /// - VM: añade una NIC a la especificación y al runtime (solo si la VM
    ///   está detenida), genera su MAC y su tap, actualiza `bridge`/`mac` de
    ///   la especificación y crea el puerto `nicN` correspondiente.
    /// - Uplink: no admite puertos adicionales.
    ///
    /// Errores: nodo/VM inexistente, límite de puertos/NICs, colisión de tap,
    /// VM en ejecución o backend sin soporte.
    pub(super) fn add_node_port(&mut self, node_id: &str) -> Result<Value> {
        let node = self
            .node_clone(node_id)
            .ok_or_else(|| anyhow!("nodo lógico no encontrado: {node_id}"))?;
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
                // Bloque para acotar el préstamo mutable de `self.vms` y poder
                // usar `self.logical` justo después. Serializa el info de la
                // VM para devolverlo al cliente.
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
                    ..Default::default()
                });
                Ok(json!({ "node": node_id, "port": port_id, "vm": export }))
            }
            NodeBackend::Uplink => bail!("el nodo Internet no permite puertos adicionales"),
        }
    }

    /// Quita un puerto/NIC lógico liberado (sin cables).
    ///
    /// Rechaza quitar un puerto con cable. Bridges y routers deben conservar
    /// al menos un puerto; en un router no se puede quitar el puerto WAN. En
    /// una VM solo se puede quitar la última NIC (detenida) y siempre debe
    /// quedar al menos una.
    ///
    /// Errores: nodo/puerto inexistente, puerto cableado, límites de puertos o
    /// NIC, quitar WAN, VM en ejecución o backend sin soporte (Uplink).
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
                // Bloque para soltar el préstamo de `self.vms` antes de tocar
                // `self.logical.nodes[idx]` más abajo.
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

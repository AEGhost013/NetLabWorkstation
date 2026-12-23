//! Operaciones L2 del netns: bridges, veth, VLAN, taps, master y enlaces.

use super::logical_model::*;
use super::netns::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{bail, Result};
use serde_json::{json, Value};

impl Sup {
    /// Crea un bridge de usuario dentro del netns.
    pub(super) fn add_bridge(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if link_exists(name) {
            bail!("la interfaz {name} ya existe en el laboratorio");
        }
        ip(&["link", "add", name, "type", "bridge"])?;
        ip(&["link", "set", name, "up"])?;
        self.user_bridges.push(name.to_string());
        if name != "lab0" {
            self.ensure_bridge_node(name);
        }
        Ok(json!({ "name": name }))
    }

    /// Borra un bridge de usuario si no tiene puertos activos.
    pub(super) fn del_bridge(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("el bridge {name} no existe");
        }
        let ifaces = collect_ifaces(&self.vms)?;
        let ports: Vec<&str> = ifaces
            .iter()
            .filter(|i| i.master.as_deref() == Some(name))
            .map(|i| i.name.as_str())
            .collect();
        if !ports.is_empty() {
            bail!(
                "el bridge {name} tiene puertos activos: {}",
                ports.join(", ")
            );
        }
        let node_id = format!("br:{name}");
        let has_cables = self
            .logical
            .cables
            .iter()
            .any(|c| c.a.node == node_id || c.b.node == node_id);
        if has_cables {
            bail!("el bridge {name} tiene cables lógicos; desconéctalos primero");
        }
        ip(&["link", "del", name])?;
        self.user_bridges.retain(|b| b != name);
        self.logical.nodes.retain(|n| n.id != node_id);
        Ok(json!({ "name": name }))
    }

    /// Crea un par veth con ambos extremos levantados.
    pub(super) fn add_veth(&mut self, name: &str, peer: &str) -> Result<Value> {
        validate_ifname(name)?;
        validate_ifname(peer)?;
        if name == peer {
            bail!("los extremos del veth deben ser distintos");
        }
        if link_exists(name) || link_exists(peer) {
            bail!("uno de los extremos ya existe");
        }
        ip(&["link", "add", name, "type", "veth", "peer", "name", peer])?;
        ip(&["link", "set", name, "up"])?;
        ip(&["link", "set", peer, "up"])?;
        self.veths.push(VethSpec {
            name: name.to_string(),
            peer: peer.to_string(),
        });
        Ok(json!({ "name": name, "peer": peer }))
    }

    /// Crea una VLAN 802.1Q sobre `parent` (nombre explícito o `parent.id`).
    pub(super) fn add_vlan(&mut self, parent: &str, id: u16, name: Option<&str>) -> Result<Value> {
        if id == 0 || id > 4094 {
            bail!("el VLAN ID debe estar entre 1 y 4094");
        }
        if !link_exists(parent) {
            bail!("la interfaz padre {parent} no existe");
        }
        let vlan_name = name
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{parent}.{id}"));
        validate_ifname(&vlan_name)?;
        if link_exists(&vlan_name) {
            bail!("la interfaz {vlan_name} ya existe");
        }
        let id_s = id.to_string();
        ip(&[
            "link", "add", "link", parent, "name", &vlan_name, "type", "vlan", "id", &id_s,
        ])?;
        ip(&["link", "set", &vlan_name, "up"])?;
        self.vlans.push(VlanSpec {
            parent: parent.to_string(),
            id,
            name: name.map(|s| s.to_string()),
        });
        Ok(json!({ "name": vlan_name, "parent": parent, "vlan_id": id }))
    }

    /// Borra una interfaz y la olvida si era extremo de veth o VLAN.
    pub(super) fn del_link(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("la interfaz {name} no existe");
        }
        let used_by_cable = self.logical.cables.iter().any(|c| {
            c.if_a.as_deref() == Some(name)
                || c.if_b.as_deref() == Some(name)
                || self
                    .logical
                    .nodes
                    .iter()
                    .any(|n| n.ports.iter().any(|p| p.ifname.as_deref() == Some(name)))
        });
        if used_by_cable {
            bail!("la interfaz {name} pertenece a un cable lógico; desconéctalo primero");
        }
        ip(&["link", "del", name])?;
        self.veths.retain(|v| v.name != name && v.peer != name);
        self.vlans.retain(|v| {
            let vlan_name = v
                .name
                .clone()
                .unwrap_or_else(|| format!("{}.{}", v.parent, v.id));
            vlan_name != name
        });
        Ok(json!({ "name": name }))
    }

    /// Crea un bridge auxiliar interno (no aparece como switch de usuario).
    pub(super) fn add_aux_bridge(&mut self, name: &str) -> Result<()> {
        validate_ifname(name)?;
        if link_exists(name) {
            bail!("ya existe una interfaz {name}");
        }
        ip(&["link", "add", name, "type", "bridge"])?;
        ip(&["link", "set", name, "up"])?;
        Ok(())
    }

    /// Esclaviza o libera una interfaz del netns desde la vista de detalle.
    pub(super) fn set_master(&mut self, iface: &str, master: Option<&str>) -> Result<Value> {
        validate_ifname(iface)?;
        if !link_exists(iface) {
            bail!("la interfaz {iface} no existe");
        }
        if let Some(br) = master {
            validate_ifname(br)?;
            if !link_exists(br) {
                bail!("el bridge {br} no existe");
            }
        }
        // Tap de una VM: se traduce a conectar/desconectar su puerto lógico.
        let vm_owner = self.vms.values().find_map(|rt| {
            rt.nics
                .iter()
                .position(|n| n.tap == iface)
                .map(|nic| (rt.spec.name.clone(), nic))
        });
        if let Some((vm, nic)) = vm_owner {
            return match master {
                Some(br)
                    if self
                        .logical
                        .nodes
                        .iter()
                        .any(|n| n.id == format!("br:{br}")) =>
                {
                    self.attach_vm_logical(&vm, nic, br)
                }
                Some(br) => {
                    self.detach_vm_logical(&vm, nic)?;
                    self.vm_set_nic_bridge(&vm, nic, Some(br))?;
                    Ok(json!({ "iface": iface, "master": master }))
                }
                None => self.detach_vm_logical(&vm, nic),
            };
        }
        match master {
            Some(br) => {
                ip(&["link", "set", iface, "master", br])?;
                ip(&["link", "set", iface, "up"])?;
            }
            None => {
                let _ = ip(&["link", "set", iface, "nomaster"]);
            }
        }
        self.sync_manual_veth_cable(iface, master);
        Ok(json!({ "iface": iface, "master": master }))
    }

    /// Sincroniza cables lógicos de un veth suelto cuando ambos extremos
    /// quedan esclavizados a bridges de usuario.
    pub(super) fn sync_manual_veth_cable(&mut self, iface: &str, master: Option<&str>) {
        // Si el extremo se libera, quita el cable lógico asociado sin borrar el veth.
        if master.is_none() {
            let peer = self
                .veths
                .iter()
                .find(|v| v.name == iface || v.peer == iface)
                .map(|v| {
                    if v.name == iface {
                        v.peer.clone()
                    } else {
                        v.name.clone()
                    }
                });
            let affected: Vec<String> = self
                .logical
                .cables
                .iter()
                .filter(|c| {
                    c.kind == "bridge_bridge"
                        && (c.if_a.as_deref() == Some(iface)
                            || c.if_b.as_deref() == Some(iface)
                            || peer.as_deref().is_some_and(|p| {
                                c.if_a.as_deref() == Some(p) || c.if_b.as_deref() == Some(p)
                            }))
                })
                .map(|c| c.id.clone())
                .collect();
            for cid in affected {
                if let Some(c) = self.logical.cables.iter().find(|c| c.id == cid).cloned() {
                    let a = c.a.clone();
                    let b = c.b.clone();
                    self.logical.cables.retain(|x| x.id != cid);
                    self.set_port_ifname(&a.node, &a.port, None);
                    self.set_port_ifname(&b.node, &b.port, None);
                }
            }
            return;
        }
        let Some(peer) = self
            .veths
            .iter()
            .find(|v| v.name == iface || v.peer == iface)
            .map(|v| {
                if v.name == iface {
                    v.peer.clone()
                } else {
                    v.name.clone()
                }
            })
        else {
            return;
        };
        let Some(bridge_a) = master else { return };
        let peer_bridge = std::process::Command::new("ip")
            .args(["-o", "link", "show", &peer])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .and_then(|text| {
                text.split("master ")
                    .nth(1)?
                    .split_whitespace()
                    .next()
                    .map(str::to_string)
            });
        let Some(bridge_b) = peer_bridge else { return };
        // Ambos extremos en el mismo bridge no forman un cable entre switches.
        if bridge_a == bridge_b.as_str() {
            return;
        }
        if !self
            .logical
            .nodes
            .iter()
            .any(|n| n.id == format!("br:{bridge_a}"))
            || !self
                .logical
                .nodes
                .iter()
                .any(|n| n.id == format!("br:{bridge_b}"))
        {
            return;
        }
        if self.logical.cables.iter().any(|c| {
            c.kind == "bridge_bridge"
                && (c.if_a.as_deref() == Some(iface)
                    || c.if_b.as_deref() == Some(peer.as_str())
                    || c.if_a.as_deref() == Some(peer.as_str())
                    || c.if_b.as_deref() == Some(iface))
        }) {
            return;
        }
        let node_a = format!("br:{bridge_a}");
        let node_b = format!("br:{bridge_b}");
        let Some(port_a) = self.alloc_free_port(&node_a) else {
            return;
        };
        let Some(port_b) = self.alloc_free_port(&node_b) else {
            return;
        };
        let a = CableEndpoint {
            node: node_a,
            port: port_a,
        };
        let b = CableEndpoint {
            node: node_b,
            port: port_b,
        };
        let id = cable_id_for(&a, &b);
        let (if_a, if_b) = (iface.to_string(), peer);
        self.set_port_ifname(&a.node, &a.port, Some(if_a.clone()));
        self.set_port_ifname(&b.node, &b.port, Some(if_b.clone()));
        self.logical.cables.push(LogicalCable {
            id,
            a,
            b,
            kind: "bridge_bridge".into(),
            aux_bridge: None,
            if_a: Some(if_a),
            if_b: Some(if_b),
        });
    }
}

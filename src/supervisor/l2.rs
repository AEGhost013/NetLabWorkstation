//! Operaciones L2 del netns: bridges, veth, VLAN, taps, master y enlaces.
//!
//! Cada método de `Sup` valida el nombre de la interfaz (para evitar
//! inyección de argumentos en `ip` y nombres inválidos), comprueba el estado
//! real con `ip` y actualiza la lista de configuración (`user_bridges`,
//! `veths`, `vlans`, `logical`). Todas las operaciones ocurren dentro del
//! network namespace del laboratorio.

use super::logical_model::*;
use super::netns::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{bail, Result};
use serde_json::{json, Value};

impl Sup {
    /// Crea un bridge de usuario dentro del netns.
    ///
    /// Falla si el nombre no es válido o si ya existe un enlace con ese
    /// nombre. Lo levanta (`up`), lo registra en `user_bridges` y, salvo para
    /// `lab0`, crea su nodo lógico correspondiente.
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
    ///
    /// Además de comprobar que no tenga esclavos según `ip`, rechaza el
    /// borrado si algún cable lógico lo referencia. Al borrarlo lo quita de
    /// `user_bridges` y elimina su nodo lógico `br:<name>`.
    pub(super) fn del_bridge(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("el bridge {name} no existe");
        }
        let ifaces = collect_ifaces(&self.vms)?;
        // `master` de una interfaz apunta al bridge al que está esclavizada.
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
        // `retain` conserva solo los elementos que cumplen la condición.
        self.user_bridges.retain(|b| b != name);
        self.logical.nodes.retain(|n| n.id != node_id);
        Ok(json!({ "name": name }))
    }

    /// Crea un par veth con ambos extremos levantados.
    ///
    /// `name` y `peer` deben ser nombres de interfaz válidos y distintos, y
    /// ninguno puede existir ya. Guarda el par en `veths` para poder
    /// sincronizar cables lógicos de veth más adelante.
    pub(super) fn add_veth(&mut self, name: &str, peer: &str) -> Result<Value> {
        validate_ifname(name)?;
        validate_ifname(peer)?;
        if name == peer {
            bail!("los extremos del veth deben ser distintos");
        }
        if link_exists(name) || link_exists(peer) {
            bail!("uno de los extremos ya existe");
        }
        // Un solo comando crea ambos extremos enlazados entre sí.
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
    ///
    /// El VLAN ID debe estar en 1..=4094 (0 y 4095 están reservados). Si no se
    /// da `name`, se usa el formato `parent.id`. Registra la VLAN en `vlans`.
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
    ///
    /// Rechaza borrar interfaces usadas como extremo de un cable lógico para
    /// no dejar la topología inconsistente. Después del `ip link del` limpia
    /// las listas `veths` y `vlans` que la referencian.
    pub(super) fn del_link(&mut self, name: &str) -> Result<Value> {
        validate_ifname(name)?;
        if !link_exists(name) {
            bail!("la interfaz {name} no existe");
        }
        // Revisa tanto cables lógicos como el `ifname` asignado a puertos.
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
    ///
    /// Los bridges auxiliares conectan cables VM↔VM sin exponer un nodo
    /// lógico visible. Falla si el nombre no es válido o ya existe.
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
    ///
    /// Si `iface` es el tap de una NIC de VM, traduce la operación a la
    /// conexión/desconexión lógica de ese puerto (adjuntar a un bridge o
    /// quitar el cable). Para el resto de interfaces ejecuta `ip link set
    /// master`/`nomaster` y sincroniza el cable lógico si es un veth.
    /// `master = None` libera la interfaz de su bridge actual.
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
        // `find_map` busca la primera VM cuya lista de NICs contenga el tap.
        let vm_owner = self.vms.values().find_map(|rt| {
            rt.nics
                .iter()
                .position(|n| n.tap == iface)
                .map(|nic| (rt.spec.name.clone(), nic))
        });
        if let Some((vm, nic)) = vm_owner {
            return match master {
                // Si el destino es un bridge que tiene nodo lógico, se usa el
                // flujo lógico normal (`attach_vm_logical`).
                Some(br)
                    if self
                        .logical
                        .nodes
                        .iter()
                        .any(|n| n.id == format!("br:{br}")) =>
                {
                    self.attach_vm_logical(&vm, nic, br)
                }
                // Si no hay nodo lógico para ese bridge, se reasigna la NIC
                // directamente sin cable lógico asociado.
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
                // `nomaster` puede fallar si la interfaz ya está libre; se
                // ignora deliberadamente para que la operación sea idempotente.
                let _ = ip(&["link", "set", iface, "nomaster"]);
            }
        }
        self.sync_manual_veth_cable(iface, master);
        Ok(json!({ "iface": iface, "master": master }))
    }

    /// Sincroniza cables lógicos de un veth suelto cuando ambos extremos
    /// quedan esclavizados a bridges de usuario.
    ///
    /// Si `master` es `None`, elimina los cables `bridge_bridge` asociados al
    /// extremo liberado y a su peer, limpiando el `ifname` de los puertos. Si
    /// hay `master`, comprueba con `ip -o link show` el master del otro
    /// extremo del veth y, si ambos van a bridges de usuario distintos, crea
    /// el cable lógico correspondiente (si no existía ya).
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
            // Recolectamos primero los ids para no mutar `cables` mientras se
            // itera sobre ella.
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
                // `cloned` copia el cable para poder modificar `logical` después.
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
        // Buscar el otro extremo del veth (si `iface` no es un veth, salir).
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
        // `ip -o link show <peer>` devuelve una línea como
        // `N: peer@ifX: ... master br1 ...`; extraemos el token que sigue a
        // "master ". Cualquier fallo deja el peer sin bridge y se aborta.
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
        // Solo se crea el cable si ambos bridges tienen nodo lógico.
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
        // No duplicar si ya existe un cable para estos extremos.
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
        // El `?` no aplica en función sin `Result`; usamos `let ... else` para
        // salir si no quedan puertos libres.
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

//! Integración del uplink autorizado dentro del netns del laboratorio.
//!
//! El helper root (`src/uplink.rs`) crea fuera del netns el enlace autorizado
//! y deja dentro del laboratorio el extremo [`UPLINK_IF`]. Este módulo solo
//! registra los datos de direccionamiento y coloca ese extremo según el
//! cable del nodo «Internet» (bridge de usuario, bridge auxiliar de una VM o
//! router netns). No modifica la red del host.

use super::netns::*;
use super::*;
use crate::protocol::*;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

/// Extremo dentro del netns del laboratorio del enlace L2 autorizado.
pub(super) const UPLINK_IF: &str = "nluplink-l";

impl Sup {
    /// Registra los datos del uplink L2 autorizado y coloca su extremo según
    /// el cable del nodo Internet (bridge, VM o router netns).
    ///
    /// Valida que la interfaz host y los datos de red (`host_ip`, `lab_ip`,
    /// `subnet`) estén presentes, no sean demasiado largos y no contengan
    /// espacios. Guarda la info en `logical.uplink`, actualiza el puerto
    /// `uplink` del nodo Internet (`ifname` y `lab_ip/30`) y llama a
    /// [`Self::apply_uplink_cable`].
    pub(super) fn set_uplink_info(&mut self, info: UplinkInfo) -> Result<Value> {
        if info.host_if.is_empty()
            || info.host_if.len() > 15
            || info.host_if.chars().any(char::is_whitespace)
        {
            bail!("interfaz host del uplink inválida");
        }
        for value in [&info.host_ip, &info.lab_ip, &info.subnet] {
            if value.is_empty() || value.len() > 32 || value.chars().any(char::is_whitespace) {
                bail!("datos de red del uplink inválidos");
            }
        }
        self.logical.uplink = Some(info.clone());
        if let Some(n) = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::Internet)
        {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == "uplink") {
                p.ifname = Some(UPLINK_IF.into());
                p.ipv4 = Some(format!("{}/30", info.lab_ip));
            }
        }
        self.apply_uplink_cable()?;
        Ok(json!({ "ok": true }))
    }

    /// Coloca la interfaz `nluplink-l` en el extremo del cable Internet.
    ///
    /// No hace nada si `nluplink-l` aún no existe (el helper de uplink no se
    /// ha aplicado) o si no hay cable conectado al nodo Internet. Según el
    /// tipo de cable (`uplink_bridge`, `uplink_vm`, `uplink_router`):
    /// esclaviza el extremo a un bridge o a un auxiliar, o lo mueve al netns
    /// de un router y configura IP/ruta por defecto/NAT lógico.
    pub(super) fn apply_uplink_cable(&mut self) -> Result<()> {
        if !link_exists(UPLINK_IF) {
            return Ok(());
        }
        // Busca el cable que tiene un extremo en el nodo lógico «Internet».
        let Some(cable) =
            self.logical
                .cables
                .iter()
                .find(|c| {
                    self.logical.nodes.iter().any(|n| {
                        n.kind == NodeKind::Internet && (n.id == c.a.node || n.id == c.b.node)
                    })
                })
                .cloned()
        else {
            return Ok(());
        };
        let inet_id = self
            .logical
            .nodes
            .iter()
            .find(|n| {
                n.kind == NodeKind::Internet && (n.id == cable.a.node || n.id == cable.b.node)
            })
            .map(|n| n.id.clone());
        let Some(inet_id) = inet_id else {
            return Ok(());
        };
        // El extremo «otro» (no Internet) determina a qué se conecta el uplink.
        let other_ep = if cable.a.node == inet_id {
            &cable.b
        } else {
            &cable.a
        };
        match cable.kind.as_str() {
            "uplink_bridge" => {
                let Some(bridge) = self.node_clone(&other_ep.node).map(|n| n.ref_name) else {
                    bail!("el bridge del cable Internet no existe");
                };
                if !link_exists(&bridge) {
                    bail!("el bridge {bridge} del cable Internet no existe");
                }
                ip(&["link", "set", UPLINK_IF, "master", &bridge])?;
                ip(&["link", "set", UPLINK_IF, "up"])?;
            }
            "uplink_vm" => {
                let Some(aux) = cable.aux_bridge.clone() else {
                    bail!("falta el bridge auxiliar del cable Internet");
                };
                if !link_exists(&aux) {
                    bail!("el bridge auxiliar {aux} del cable Internet no existe");
                }
                ip(&["link", "set", UPLINK_IF, "master", &aux])?;
                ip(&["link", "set", UPLINK_IF, "up"])?;
            }
            "uplink_router" => {
                let Some(other) = self.node_clone(&other_ep.node) else {
                    bail!("el router del cable Internet no existe");
                };
                let pid = self.router_pid(&other.ref_name)?;
                // Movemos la interfaz al netns del router (el nombre se
                // conserva dentro del nuevo namespace).
                ip(&["link", "set", UPLINK_IF, "netns", &pid.to_string()])?;
                nsenter_ip(pid, &["link", "set", UPLINK_IF, "up"])?;
                let info = self
                    .logical
                    .uplink
                    .clone()
                    .ok_or_else(|| anyhow!("faltan datos del uplink autorizado"))?;
                let cidr = format!("{}/30", info.lab_ip);
                // Limpiamos direcciones previas y aplicamos la /30 del enlace
                // y la ruta por defecto hacia la IP del host.
                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                let _ = nsenter_ip(pid, &["addr", "add", &cidr, "dev", UPLINK_IF]);
                let _ = nsenter_ip(pid, &["route", "replace", "default", "via", &info.host_ip]);
                if let Some(idx) = self.node_index(&other.id) {
                    if let Some(p) = self.logical.nodes[idx]
                        .ports
                        .iter_mut()
                        .find(|p| p.id == other_ep.port)
                    {
                        p.ipv4 = Some(cidr);
                        p.ifname = Some(UPLINK_IF.into());
                    }
                    // `get_or_insert_with` crea la configuración del router si
                    // aún no existía y devuelve una referencia mutable.
                    let rt = self.logical.nodes[idx]
                        .router
                        .get_or_insert_with(RouterConfig::default);
                    rt.wan_port = Some(other_ep.port.clone());
                    rt.default_gateway = Some(info.host_ip);
                    let _ = self.sync_router_node(&other.ref_name);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

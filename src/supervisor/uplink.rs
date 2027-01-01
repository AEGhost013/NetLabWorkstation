//! Integración del uplink autorizado dentro del netns del laboratorio.

use super::netns::*;
use super::qemu::*;
use super::*;
use crate::protocol::*;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::process::{Command, Stdio};

/// Extremo dentro del netns del laboratorio del enlace L2 autorizado.
pub(super) const UPLINK_IF: &str = "nluplink-l";

impl Sup {
    /// Registra los datos del uplink autorizado y coloca su extremo según el
    /// cable del nodo Internet (bridge, VM o router netns).
    pub(super) fn set_uplink_info(&mut self, info: UplinkInfo) -> Result<Value> {
        crate::validate::validate_ifname(&info.host_if)?;
        crate::uplink::validate_prefix(info.prefix)?;
        match info.mode {
            UplinkMode::Nat => {
                for value in [&info.host_ip, &info.lab_ip, &info.subnet] {
                    if value.is_empty()
                        || value.len() > 32
                        || value.chars().any(char::is_whitespace)
                    {
                        bail!("datos de red del uplink inválidos");
                    }
                }
            }
            UplinkMode::Bridge => {
                if info.nat || info.dhcp_server {
                    bail!("el modo puente L2 no admite NAT ni servidor DHCP de NetLab");
                }
            }
        }
        self.stop_uplink_dhcp();
        self.logical.uplink = Some(info.clone());
        if let Some(n) = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::Internet)
        {
            if let Some(p) = n.ports.iter_mut().find(|p| p.id == "uplink") {
                p.ifname = Some(UPLINK_IF.into());
                p.dhcp = info.dhcp_client;
                p.ipv4 = if info.dhcp_client || info.mode == UplinkMode::Bridge {
                    None
                } else {
                    Some(format!("{}/{}", info.lab_ip, info.prefix))
                };
            }
        }
        self.apply_uplink_cable()?;
        Ok(json!({ "ok": true }))
    }

    /// Desactiva el uplink: detiene el cliente DHCP, devuelve el extremo al
    /// netns del laboratorio y limpia las direcciones/rutas aplicadas por el
    /// supervisor. El helper root elimina después el veth/macvlan del host.
    pub(super) fn clear_uplink(&mut self) -> Result<Value> {
        self.stop_uplink_dhcp();
        self.logical.uplink = None;
        if let Some(n) = self
            .logical
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::Internet)
        {
            for p in &mut n.ports {
                p.ipv4 = None;
                p.dhcp = false;
            }
        }
        let sup_pid = std::process::id().to_string();
        for rt in self.routers.values() {
            let _ = nsenter_ip(
                rt.pid,
                &["link", "set", UPLINK_IF, "netns", sup_pid.as_str()],
            );
        }
        if link_exists(UPLINK_IF) {
            let _ = ip(&["link", "set", UPLINK_IF, "nomaster"]);
            let _ = ip(&["link", "set", UPLINK_IF, "down"]);
            let _ = ip(&["addr", "flush", "dev", UPLINK_IF]);
        }
        let mut to_sync = Vec::new();
        for node in &mut self.logical.nodes {
            if node.backend == NodeBackend::Netns {
                let mut changed = false;
                let mut wan_cleared = false;
                for p in &mut node.ports {
                    if p.ifname.as_deref() == Some(UPLINK_IF) && (p.dhcp || p.ipv4.is_some()) {
                        p.ipv4 = None;
                        p.dhcp = false;
                        changed = true;
                        wan_cleared = true;
                    }
                }
                if wan_cleared {
                    if let Some(rt) = node.router.as_mut() {
                        if rt.wan_port.is_some() || rt.default_gateway.is_some() {
                            rt.wan_port = None;
                            rt.default_gateway = None;
                            changed = true;
                        }
                    }
                }
                if changed {
                    to_sync.push(node.ref_name.clone());
                }
            }
        }
        for name in to_sync {
            let _ = self.sync_router_node(&name);
        }
        Ok(json!({ "cleared": true }))
    }

    /// Detiene (mejor esfuerzo) el cliente DHCP del uplink si está vivo.
    pub(super) fn stop_uplink_dhcp(&mut self) {
        if let Some(mut child) = self.uplink_dhcp.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Lanza el cliente DHCP mínimo dentro del netns del router indicado.
    pub(super) fn spawn_uplink_dhcp_client(&mut self, router_name: &str, pid: u32) -> Result<()> {
        self.stop_uplink_dhcp();
        let exe = std::env::current_exe().context("resolviendo el binario actual")?;
        let dir = self.dir.join("routers").join(router_name);
        let _ = fs::create_dir_all(&dir);
        let log_path = dir.join("uplink-dhcp.log");
        let log = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&log_path)
            .with_context(|| format!("abriendo {}", log_path.display()))?;
        let err_log = log.try_clone()?;
        let mut cmd = Command::new("nsenter");
        cmd.args(["-t", &pid.to_string(), "-n", "--"])
            .arg(&exe)
            .args(["dhcp-client", "--iface", UPLINK_IF])
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err_log));
        let child = spawn_qemu(cmd).context("lanzando el cliente DHCP del uplink")?;
        self.uplink_dhcp = Some(child);
        Ok(())
    }

    /// Coloca la interfaz `nluplink-l` en el extremo del cable Internet.
    pub(super) fn apply_uplink_cable(&mut self) -> Result<()> {
        if !link_exists(UPLINK_IF) {
            // Puede estar ya dentro del netns de un router (reaplicación).
            let in_router = self
                .logical
                .cables
                .iter()
                .find(|c| c.kind == "uplink_router")
                .is_some();
            if !in_router {
                return Ok(());
            }
        }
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
                if link_exists(UPLINK_IF) {
                    ip(&["link", "set", UPLINK_IF, "netns", &pid.to_string()])?;
                }
                nsenter_ip(pid, &["link", "set", UPLINK_IF, "up"])?;
                let info = self
                    .logical
                    .uplink
                    .clone()
                    .ok_or_else(|| anyhow!("faltan datos del uplink autorizado"))?;
                let _ = nsenter_ip(pid, &["addr", "flush", "dev", UPLINK_IF]);
                let _ = nsenter_ip(pid, &["route", "del", "default"]);
                let (cidr, gateway) = if info.dhcp_client && info.mode == UplinkMode::Nat {
                    (None, None)
                } else if info.mode == UplinkMode::Bridge {
                    // En puente L2 la IP llega del DHCP de la red física; si no
                    // se pide DHCP el router queda sin dirección estática.
                    (None, None)
                } else {
                    (
                        Some(format!("{}/{}", info.lab_ip, info.prefix)),
                        Some(info.host_ip.clone()),
                    )
                };
                let use_dhcp = info.dhcp_client;
                if let Some(idx) = self.node_index(&other.id) {
                    if let Some(p) = self.logical.nodes[idx]
                        .ports
                        .iter_mut()
                        .find(|p| p.id == other_ep.port)
                    {
                        p.ipv4 = cidr.clone();
                        p.dhcp = use_dhcp;
                        p.ifname = Some(UPLINK_IF.into());
                    }
                    let rt = self.logical.nodes[idx]
                        .router
                        .get_or_insert_with(RouterConfig::default);
                    rt.wan_port = Some(other_ep.port.clone());
                    rt.default_gateway = gateway;
                    let _ = self.sync_router_node(&other.ref_name);
                }
                if use_dhcp {
                    self.spawn_uplink_dhcp_client(&other.ref_name, pid)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

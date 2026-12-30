//! Routers ligeros en netns anidado: creación, puertos, forwarding y NAT.

use super::logical_model::*;
use super::netns::*;
use super::qemu::*;
use super::terminal::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::process::{Command, Stdio};
use std::time::Duration;

impl Sup {
    /// Arranca un proceso portador en un netns anidado y registra su nodo.
    pub(super) fn create_netns_router(
        &mut self,
        name: &str,
        ports: u32,
        x: f64,
        y: f64,
        subtype: &str,
    ) -> Result<()> {
        validate_logical_name(name)?;
        let dir = self.dir.join("routers").join(name);
        fs::create_dir_all(&dir).with_context(|| format!("creando {}", dir.display()))?;
        let log_path = dir.join("router.log");
        let log = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&log_path)
            .with_context(|| format!("abriendo {}", log_path.display()))?;
        let err_log = log.try_clone()?;
        let mut cmd = Command::new("unshare");
        cmd.args(["-n", "--", "sleep", "infinity"])
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err_log));
        let mut child = spawn_qemu(cmd).context("lanzando netns del router")?;
        std::thread::sleep(Duration::from_millis(180));
        if let Some(status) = child.try_wait()? {
            let tail = tail_file(&log_path, 800);
            bail!("no se pudo crear el netns del router ({status}): {tail}");
        }
        let pid = child.id();
        if let Err(err) = nsenter_ip(pid, &["link", "set", "lo", "up"]) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("no se pudo inicializar el netns del router: {err}");
        }
        let shell_sock = dir.join("shell.sock");
        spawn_router_shell_listener(shell_sock.clone(), self.dir.clone(), pid);
        let id = format!("rt:{name}");
        let node = LogicalNode {
            id,
            name: name.to_string(),
            kind: NodeKind::Router,
            backend: NodeBackend::Netns,
            subtype: if subtype.is_empty() {
                "netns".into()
            } else {
                subtype.to_string()
            },
            color: String::new(),
            icon: String::new(),
            ref_name: name.to_string(),
            x,
            y,
            ports: logical_ports(ports, false),
            router: Some(RouterConfig {
                forwarding: true,
                nat: false,
                default_gateway: None,
                wan_port: None,
            }),
            status: "running".into(),
            error: None,
        };
        self.routers.insert(
            name.to_string(),
            RouterRuntime {
                child,
                pid,
                shell_sock,
            },
        );
        self.logical.nodes.push(node);
        Ok(())
    }

    /// Configura un router netns: IPs por puerto, forwarding, gateway y NAT.
    pub(super) fn configure_router(
        &mut self,
        name: &str,
        config: RouterConfig,
        ports: Vec<RouterPortConfig>,
    ) -> Result<Value> {
        let idx = self
            .logical
            .nodes
            .iter()
            .position(|n| n.backend == NodeBackend::Netns && (n.ref_name == name || n.id == name))
            .ok_or_else(|| anyhow!("router netns no encontrado"))?;
        let ref_name = self.logical.nodes[idx].ref_name.clone();
        for pc in &ports {
            let ip = pc.ipv4.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if let Some(ip) = ip {
                if ip.contains(char::is_whitespace) || ip.len() > 48 {
                    bail!("dirección IPv4 inválida para el puerto {}", pc.id);
                }
            }
        }
        for pc in &ports {
            if let Some(p) = self.logical.nodes[idx]
                .ports
                .iter_mut()
                .find(|p| p.id == pc.id)
            {
                p.ipv4 = pc
                    .ipv4
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                if p.ipv4.is_some() {
                    p.dhcp = false;
                }
            }
        }
        if let Some(gw) = config.default_gateway.as_deref() {
            if gw.contains(char::is_whitespace) || gw.len() > 64 {
                bail!("gateway inválido");
            }
        }
        self.logical.nodes[idx].router = Some(config);
        self.sync_router_node(&ref_name)?;
        Ok(serde_json::to_value(&self.logical.nodes[idx])?)
    }

    /// Aplica la configuración vigente de un router dentro de su netns.
    pub(super) fn sync_router_node(&mut self, name: &str) -> Result<()> {
        let node = self
            .logical
            .nodes
            .iter()
            .find(|n| n.backend == NodeBackend::Netns && n.ref_name == name)
            .cloned()
            .ok_or_else(|| anyhow!("router netns no encontrado"))?;
        let pid = self
            .routers
            .get(name)
            .map(|r| r.pid)
            .ok_or_else(|| anyhow!("el router {name} no está en ejecución"))?;
        for p in &node.ports {
            let Some(ifname) = p.ifname.as_deref() else {
                continue;
            };
            if p.dhcp {
                // La dirección y la ruta las gestiona el cliente DHCP del uplink.
                let _ = nsenter_ip(pid, &["link", "set", ifname, "up"]);
                continue;
            }
            let _ = nsenter_ip(pid, &["addr", "flush", "dev", ifname]);
            if let Some(ipv4) = p.ipv4.as_deref().filter(|s| !s.is_empty()) {
                nsenter_ip(pid, &["addr", "add", ipv4, "dev", ifname])
                    .with_context(|| format!("asignando {ipv4} a {ifname}"))?;
            }
            let _ = nsenter_ip(pid, &["link", "set", ifname, "up"]);
        }
        let cfg = node.router.clone().unwrap_or_default();
        let fwd = if cfg.forwarding { "1" } else { "0" };
        let _ = nsenter_sh(pid, &format!("echo {fwd} > /proc/sys/net/ipv4/ip_forward"));
        let has_dhcp = node.ports.iter().any(|p| p.dhcp);
        if let Some(gw) = cfg
            .default_gateway
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = nsenter_ip(pid, &["route", "replace", "default", "via", gw]);
        } else if !has_dhcp {
            let _ = nsenter_ip(pid, &["route", "del", "default"]);
        }
        let wan = cfg
            .wan_port
            .as_deref()
            .and_then(|pid_port| node.ports.iter().find(|p| p.id == pid_port))
            .and_then(|p| p.ifname.clone());
        let _ = nsenter_run(pid, &["iptables", "-t", "nat", "-F", "POSTROUTING"]);
        if cfg.nat {
            if let Some(wan) = wan {
                nsenter_run(
                    pid,
                    &[
                        "iptables",
                        "-t",
                        "nat",
                        "-A",
                        "POSTROUTING",
                        "-o",
                        &wan,
                        "-j",
                        "MASQUERADE",
                    ],
                )
                .context("configurando NAT en el router (¿falta iptables?)")?;
                let _ = nsenter_run(pid, &["iptables", "-P", "FORWARD", "ACCEPT"]);
            }
        }
        Ok(())
    }

    pub(super) fn router_pid(&self, name: &str) -> Result<u32> {
        self.routers
            .get(name)
            .map(|r| r.pid)
            .ok_or_else(|| anyhow!("el router netns {name} no está en ejecución"))
    }
}

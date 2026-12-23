//! Routers ligeros en netns anidado: creación, puertos, forwarding y NAT.
//!
//! Cada router es un proceso `unshare -n -- sleep infinity` que mantiene un
//! network namespace propio (sin privilegios extra, anidado al del
//! laboratorio). Sus interfaces son veths movidos a ese netns y su
//! configuración (IPs, forwarding, ruta por defecto y NAT) se aplica con
//! `nsenter -t <pid> -n -- ...`, siempre dentro del netns del laboratorio.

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
    ///
    /// Lanza `unshare -n -- sleep infinity` con la salida redirigida a
    /// `routers/<name>/router.log`, espera brevemente a que el proceso no
    /// falle y levanta `lo` dentro del nuevo netns. Crea el socket de shell
    /// del router, guarda el runtime en `routers` y añade el nodo lógico
    /// `rt:<name>` con `ports` puertos `p1..pN`.
    ///
    /// # Errores
    /// Valida el nombre lógico; falla si no puede crear el directorio/log,
    /// si el proceso muere al arrancar (incluye el final del log) o si no
    /// puede inicializar el loopback. En ese último caso mata y espera al
    /// proceso hijo para no dejar recursos colgados.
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
        // `try_clone` duplica el descriptor de archivo para poder pasar uno
        // a stdout y otro a stderr (cada `Stdio::from` toma propiedad).
        let err_log = log.try_clone()?;
        let mut cmd = Command::new("unshare");
        cmd.args(["-n", "--", "sleep", "infinity"])
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err_log));
        let mut child = spawn_qemu(cmd).context("lanzando netns del router")?;
        // Damos un margen para que `unshare` termine de crear el netns o
        // falle; después comprobamos si el hijo ya salió.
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
    ///
    /// Busca el nodo por `ref_name` o por id, valida que las IPv4 de los
    /// puertos y el gateway no contengan espacios ni sean excesivamente
    /// largos, actualiza las IPs de los puertos existentes, guarda la
    /// `RouterConfig` y aplica el resultado con [`Self::sync_router_node`].
    /// Devuelve el nodo lógico actualizado como JSON.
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
        // Primero validamos todo para no dejar el estado a medias si una IP
        // es inválida.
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
    ///
    /// Para cada puerto con `ifname` limpia direcciones previas, asigna su
    /// `ipv4` (si la hay) y lo levanta. Después escribe `ip_forward` según
    /// `forwarding`, reemplaza o borra la ruta por defecto y reconstruye la
    /// regla NAT `MASQUERADE` en `POSTROUTING` si `nat` está activo y hay
    /// `wan_port`. Requiere que el router esté en `routers` (en ejecución).
    ///
    /// Los fallos de limpieza o de borrado de ruta se ignoran a propósito
    /// (por ejemplo, si no había ruta previa); falla si no puede asignar una
    /// IP o configurar iptables.
    pub(super) fn sync_router_node(&mut self, name: &str) -> Result<()> {
        // `cloned()` permite mutar `self` más abajo sin mantener el préstamo
        // inmutable de `self.logical.nodes`.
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
            // Flush de direcciones anteriores para que reconfigurar no acumule.
            let _ = nsenter_ip(pid, &["addr", "flush", "dev", ifname]);
            if let Some(ipv4) = p.ipv4.as_deref().filter(|s| !s.is_empty()) {
                nsenter_ip(pid, &["addr", "add", ipv4, "dev", ifname])
                    .with_context(|| format!("asignando {ipv4} a {ifname}"))?;
            }
            let _ = nsenter_ip(pid, &["link", "set", ifname, "up"]);
        }
        let cfg = node.router.clone().unwrap_or_default();
        let fwd = if cfg.forwarding { "1" } else { "0" };
        // Activa/desactiva el reenvío IPv4 dentro del netns del router.
        let _ = nsenter_sh(pid, &format!("echo {fwd} > /proc/sys/net/ipv4/ip_forward"));
        if let Some(gw) = cfg
            .default_gateway
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = nsenter_ip(pid, &["route", "replace", "default", "via", gw]);
        } else {
            let _ = nsenter_ip(pid, &["route", "del", "default"]);
        }
        // Resuelve la interfaz WAN a partir del id del puerto configurado.
        let wan = cfg
            .wan_port
            .as_deref()
            .and_then(|pid_port| node.ports.iter().find(|p| p.id == pid_port))
            .and_then(|p| p.ifname.clone());
        // Reconstruimos POSTROUTING desde cero para no duplicar reglas.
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

    /// Devuelve el PID del proceso portador del router netns `name`.
    ///
    /// Falla si el router no está registrado o ya no está en ejecución.
    pub(super) fn router_pid(&self, name: &str) -> Result<u32> {
        self.routers
            .get(name)
            .map(|r| r.pid)
            .ok_or_else(|| anyhow!("el router netns {name} no está en ejecución"))
    }
}

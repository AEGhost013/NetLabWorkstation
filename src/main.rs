//! NetLab Workstation: laboratorios de red aislados con VMs QEMU/KVM y
//! topología en vivo.
//!
//! Un único binario cumple varios roles:
//! - `gui` (por defecto): frontend nativo de escritorio con backend embebido.
//! - `serve`: backend Axum en `127.0.0.1` que expone la API REST/WebSocket.
//! - `preflight`: comprueba namespaces, KVM, QEMU y módulos del kernel.
//! - `mcp`: servidor MCP por stdio que expone herramientas a agentes de IA y
//!   las traduce a la API local del backend en marcha.
//! - `supervisor` (interno): un proceso por laboratorio dentro de
//!   `unshare -Urnm` que administra bridges, veth, VLAN, taps, QEMU y serial.
//! - `uplink-helper` (interno, root vía sudo): crea el uplink autorizado (NAT
//!   o puente L2), su DHCP y limpieza.
//! - `dhcp-client` (interno): cliente DHCPv4 mínimo para el router del uplink.
//!
//! El frontend nativo (egui/eframe) y el backend se compilan en el mismo
//! binario; no hay runtime de Node ni assets web en ejecución.

mod auth;
mod client;
mod dhcp;
mod manager;
mod mcp;
mod native;
mod plugins;
mod preflight;
mod protocol;
mod pty;
mod realistic;
mod resources;
mod server;
mod settings;
mod supervisor;
mod uplink;
mod validate;

use auth::Auth;
use clap::{Parser, Subcommand};
use manager::LabManager;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

/// Argumentos de línea de comandos de NetLab Workstation.
#[derive(Parser)]
#[command(
    name = "netlab-workstation",
    version,
    about = "Laboratorios de red aislados con VMs y topología en vivo"
)]
struct Cli {
    /// Directorio de estado; `NETLAB_HOME` o `~/.netlab-workstation` por defecto.
    #[arg(long, global = true, env = "NETLAB_HOME")]
    home: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

/// Subcomandos; sin subcomando se abre `gui` en el puerto 8787.
#[derive(Subcommand)]
enum Command {
    /// Arranca el backend/API local en 127.0.0.1 (sin interfaz gráfica)
    Serve {
        /// Puerto TCP en loopback (por defecto 8787).
        #[arg(long, default_value_t = 8787)]
        port: u16,
    },
    /// Comprueba namespaces, KVM, QEMU y módulos del kernel
    Preflight,
    /// Abre el frontend nativo de escritorio (egui) contra la API local
    Gui {
        /// Puerto TCP en loopback del backend (embebido o existente)
        #[arg(long, default_value_t = 8787)]
        port: u16,
        /// No arrancar backend embebido; conectar a un `serve` ya en marcha
        #[arg(long)]
        connect_only: bool,
    },
    /// Servidor MCP (JSON-RPC por stdio) para agentes de IA
    Mcp {
        /// Puerto TCP en loopback donde escucha el backend `serve`.
        #[arg(long, default_value_t = 8787)]
        port: u16,
    },
    /// (interno) Supervisor de un laboratorio dentro de su netns
    #[command(hide = true)]
    Supervisor {
        #[arg(long)]
        lab: String,
        #[arg(long)]
        socket: PathBuf,
        #[arg(long)]
        dir: PathBuf,
        #[arg(long, default_value_t = 0)]
        parent_pid: u32,
    },
    /// (interno, root vía sudo) Crea el uplink autorizado de un laboratorio
    #[command(hide = true)]
    UplinkHelper {
        #[arg(long)]
        lab_pid: Option<u32>,
        #[arg(long)]
        lab_id: Option<String>,
        #[arg(long, default_value = "nluplink0")]
        host_if: String,
        /// Modo de salida: `nat` (veth + subred propia) o `bridge` (macvlan).
        #[arg(long, default_value = "nat")]
        mode: String,
        /// Prefijo IPv4 (/24–/30) de la subred del uplink en modo NAT.
        #[arg(long, default_value_t = 24)]
        prefix: u8,
        #[arg(long)]
        nat: bool,
        /// Levanta un servidor DHCP (dnsmasq) en el extremo host del veth.
        #[arg(long)]
        dhcp_server: bool,
        /// Modo L2: no asigna IP ni ruta en el netns del laboratorio; el
        /// supervisor coloca el extremo según el cable del nodo Internet.
        #[arg(long)]
        l2: bool,
        #[arg(long)]
        cleanup: bool,
    },
    /// (interno) Cliente DHCPv4 del router netns del uplink
    #[command(hide = true, name = "dhcp-client")]
    DhcpClient {
        #[arg(long)]
        iface: String,
    },
}

/// Subcomando por defecto cuando se invoca el binario sin argumentos.
fn default_command() -> Command {
    Command::Gui {
        port: 8787,
        connect_only: false,
    }
}

/// Punto de entrada: despacha el subcomando y espera al cierre ordenado en `serve`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let home = resolve_home(cli.home);

    match cli.command.unwrap_or_else(default_command) {
        Command::Serve { port } => {
            init_tracing();
            let manager = Arc::new(LabManager::new(home.clone())?);
            manager.restore_saved().await;
            let idle_secs: u64 = std::env::var("NETLAB_IDLE_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12 * 3600);
            let auth = Arc::new(Auth::new(&home, Duration::from_secs(idle_secs))?);
            crate::client::ApiClient::write_backend_port(&home, port);
            let result = server::run(Arc::clone(&manager), auth, port).await;
            manager.shutdown_all().await;
            crate::client::ApiClient::remove_backend_port(&home, port);
            result?;
            Ok(())
        }
        Command::Preflight => {
            let checks = preflight::run_checks();
            let mut failed_required = false;
            for check in &checks {
                let mark = if check.ok { "OK  " } else { "FAIL" };
                println!("[{mark}] {:<38} {}", check.name, check.detail);
                if !check.ok && check.required {
                    failed_required = true;
                }
            }
            if failed_required {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Gui { port, connect_only } => {
            init_tracing();
            native::run(home, port, connect_only).await
        }
        Command::Mcp { port } => mcp::run(home, port),
        Command::Supervisor {
            lab,
            socket,
            dir,
            parent_pid,
        } => {
            init_tracing();
            supervisor::run(lab, socket, dir, parent_pid)
        }
        Command::UplinkHelper {
            lab_pid,
            lab_id,
            host_if,
            mode,
            prefix,
            nat,
            dhcp_server,
            l2,
            cleanup,
        } => uplink::run(uplink::UplinkArgs {
            lab_pid,
            lab_id,
            host_if,
            nat,
            l2,
            mode,
            prefix,
            dhcp_server,
            cleanup,
        }),
        Command::DhcpClient { iface } => dhcp::run(&iface),
    }
}

/// Inicializa los logs con `RUST_LOG` (nivel `info` por defecto).
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

/// Resuelve el directorio de estado: `--home`, `NETLAB_HOME` o `~/.netlab-workstation`.
fn resolve_home(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(path) = explicit {
        return path;
    }
    if let Some(path) = std::env::var_os("NETLAB_HOME") {
        return PathBuf::from(path);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".netlab-workstation")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_subcomando_abre_gui_en_el_puerto_8787() {
        let cli = Cli::try_parse_from(["netlab-workstation"]).expect("parsea sin argumentos");
        assert!(cli.command.is_none());
        assert!(matches!(
            default_command(),
            Command::Gui {
                port: 8787,
                connect_only: false
            }
        ));
    }
}

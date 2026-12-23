//! NetLab Workstation: laboratorios de red aislados con VMs QEMU/KVM y
//! topología en vivo.
//!
//! Un único binario cumple varios roles:
//! - `serve`: backend Axum en `127.0.0.1` que sirve la UI embebida y la API.
//! - `preflight`: comprueba namespaces, KVM, QEMU y módulos del kernel.
//! - `mcp`: servidor MCP por stdio que expone herramientas a agentes de IA y
//!   las traduce a la API local del backend en marcha.
//! - `supervisor` (interno): un proceso por laboratorio dentro de
//!   `unshare -Urnm` que administra bridges, veth, VLAN, taps, QEMU y serial.
//! - `uplink-helper` (interno, root vía sudo): crea el uplink autorizado y su NAT.
//!
//! La UI (HTML/CSS/JS) se incrusta en el binario con `rust-embed`; no hay
//! servidor de assets ni runtime de Node en ejecución.
//!
//! Para quien empieza con Rust: los `mod` declaran submódulos (otros archivos
//! `.rs`) que forman el mismo crate; `use` importa nombres para no escribir su
//! ruta completa; y `?` propaga un error al llamador en vez de abortar.

mod assets;
mod auth;
mod client;
mod manager;
mod mcp;
mod native;
mod plugins;
mod preflight;
mod protocol;
mod pty;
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
///
/// `clap::Parser` genera automáticamente el análisis de `argv` a partir de los
/// campos de la estructura: cada campo se convierte en una opción o argumento.
#[derive(Parser)]
#[command(
    name = "netlab-workstation",
    version,
    about = "Laboratorios de red aislados con VMs y topología en vivo"
)]
struct Cli {
    /// Directorio de estado; `NETLAB_HOME` o `~/.netlab-workstation` por defecto.
    ///
    /// `global = true` permite pasarlo también después del subcomando; `env`
    /// hace que `clap` lo lea de la variable de entorno si no se pasa por CLI.
    #[arg(long, global = true, env = "NETLAB_HOME")]
    home: Option<PathBuf>,

    /// Subcomando elegido; `Some(...)` si se escribió uno, `None` si no.
    #[command(subcommand)]
    command: Option<Command>,
}

/// Subcomandos; sin subcomando se asume `serve` en el puerto 8787.
///
/// Cada variante es una orden distinta y sus campos con nombre propio; así el
/// compilador obliga a gestionar todos los casos en un `match` exhaustivo.
#[derive(Subcommand)]
enum Command {
    /// Arranca la interfaz web en 127.0.0.1
    Serve {
        /// Puerto TCP en loopback (por defecto 8787).
        #[arg(long, default_value_t = 8787)]
        port: u16,
        /// No intentar abrir el navegador
        #[arg(long)]
        no_open: bool,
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
        #[arg(long)]
        nat: bool,
        /// Modo L2: no asigna IP ni ruta en el netns del laboratorio; el
        /// supervisor coloca el extremo según el cable del nodo Internet.
        #[arg(long)]
        l2: bool,
        #[arg(long)]
        cleanup: bool,
    },
}

/// Punto de entrada: despacha el subcomando y espera al cierre ordenado en `serve`.
///
/// `#[tokio::main]` transforma esta función `async` en `main` normal arrancando
/// el runtime de Tokio para poder usar `.await`. Devuelve `anyhow::Result` para
/// que `?` pueda propagar errores al sistema operativo con código de salida != 0.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let home = resolve_home(cli.home);

    // `unwrap_or` elige el valor por defecto si no se indicó subcomando; el
    // `match` debe cubrir todas las variantes de `Command`.
    match cli.command.unwrap_or(Command::Serve {
        port: 8787,
        no_open: false,
    }) {
        Command::Serve { port, no_open } => {
            init_tracing();
            // `Arc` es un puntero con contador de referencias atómicas: permite
            // compartir el mismo `LabManager` entre hilos/tareas sin copiarlo.
            let manager = Arc::new(LabManager::new(home.clone())?);
            manager.restore_saved().await;
            // Duración de inactividad de la sesión; por defecto 12 horas.
            let idle_secs: u64 = std::env::var("NETLAB_IDLE_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12 * 3600);
            let auth = Arc::new(Auth::new(&home, Duration::from_secs(idle_secs))?);
            if !no_open {
                open_browser_later(port);
            }
            // `Arc::clone` solo incrementa el contador; no copia el contenido.
            let result = server::run(Arc::clone(&manager), auth, port).await;
            // Aunque el servidor falle, se apagan los labs antes de devolver el error.
            manager.shutdown_all().await;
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
            // `std::process::exit` termina el proceso inmediatamente con código 1.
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
            nat,
            l2,
            cleanup,
        } => uplink::run(uplink::UplinkArgs {
            lab_pid,
            lab_id,
            host_if,
            nat,
            l2,
            cleanup,
        }),
    }
}

/// Inicializa los logs con `RUST_LOG` (nivel `info` por defecto).
///
/// Solo se registra el primer inicializador (`try_init` devuelve error si ya
/// había uno); se ignora con `let _ =` porque no es un fallo relevante.
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

/// Resuelve el directorio de estado: `--home`, `NETLAB_HOME` o `~/.netlab-workstation`.
///
/// Orden de prioridad: argumento explícito, variable de entorno y, por último,
/// `$HOME/.netlab-workstation` (`unwrap_or_default` evita fallar si falta `HOME`).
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

/// Abre `http://127.0.0.1:<puerto>` en el navegador tras un breve retardo,
/// cuando el servidor ya debería estar escuchando. Es un mejor esfuerzo: si
/// `xdg-open` no existe o falla, la app sigue funcionando.
///
/// Se lanza en un hilo aparte para no bloquear el arranque del servidor; `move`
/// transfiere `port` al hilo y el `let _ =` descarta cualquier error al lanzar
/// el proceso (no queremos que un navegador ausente rompa la aplicación).
fn open_browser_later(port: u16) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(450));
        let url = format!("http://127.0.0.1:{port}");
        let _ = std::process::Command::new("xdg-open")
            .arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    });
}

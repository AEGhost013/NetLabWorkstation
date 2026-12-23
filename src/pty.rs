//! Sesiones PTY para las terminales interactivas (shell del laboratorio y del host).
//!
//! Cada sesión abre un pseudo-terminal (un par maestro/esclavo), lanza el
//! proceso hijo como líder de sesión con la PTY como terminal de control y lo
//! ata a la vida del backend mediante `PR_SET_PDEATHSIG`. El WebSocket
//! correspondiente se limita a reenviar bytes entre el socket y el maestro de
//! la PTY.
//!
//! Conceptos para quien empieza con Rust:
//! - `Result<T>` es el tipo de retorno que usamos para errores recuperables;
//!   `?` propaga el error al llamador en lugar de abortar el proceso.
//! - `unsafe` marca llamadas a funciones del sistema (libc) que el compilador
//!   no puede comprobar por sí mismo; hay que respetar sus precondiciones.

use anyhow::{bail, Context, Result};
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::os::fd::FromRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Sesión sobre una pseudo-terminal (PTY) con un proceso hijo interactivo.
///
/// `master` es el descriptor del maestro de la PTY: escribir aquí envía
/// entrada al proceso hijo y leer aquí recibe su salida. `child` permite
/// esperar o señalar al proceso. El proceso muere con el padre gracias a
/// `PR_SET_PDEATHSIG` (configurado en [`spawn_shell`]).
pub struct Pty {
    pub master: File,
    pub child: Child,
}

/// Abre una PTY y lanza `program` con `args`, entorno adicional `envs` y,
/// opcionalmente, `cwd` como directorio de trabajo.
///
/// # Parámetros
/// - `program`: ejecutable a lanzar (por ejemplo `bash` o `nsenter`).
/// - `args`: argumentos que se pasan tal cual al programa.
/// - `envs`: variables de entorno adicionales que se superponen al entorno
///   heredado del supervisor.
/// - `cwd`: directorio de trabajo inicial, si se indica.
///
/// # Valor de retorno y errores
/// Devuelve el maestro de la PTY y el proceso hijo; leer/escribir en `master`
/// habla con su terminal. Falla si no se puede abrir/preparar la PTY, resolver
/// su ruta, abrir el esclavo o ejecutar el programa.
///
/// # Efectos laterales
/// Crea descriptores de archivo y lanza un proceso hijo. El hijo queda en su
/// propia sesión (`setsid`) con el esclavo como terminal de control y muere
/// con `SIGKILL` si este proceso desaparece. Los descriptores del maestro se
/// cierran explícitamente en las rutas de error.
pub fn spawn_shell(
    program: &str,
    args: &[&str],
    envs: &[(&str, String)],
    cwd: Option<&Path>,
) -> Result<Pty> {
    // `posix_openpt` abre el maestro de una nueva PTY. `O_CLOEXEC` evita que
    // el descriptor se herede por accidente en procesos hijos.
    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if master_fd < 0 {
        bail!("posix_openpt falló: {}", std::io::Error::last_os_error());
    }
    // `grantpt` concede permisos al esclavo y `unlockpt` lo desbloquea para
    // poder abrirlo por su ruta (/dev/pts/N).
    if unsafe { libc::grantpt(master_fd) } != 0 || unsafe { libc::unlockpt(master_fd) } != 0 {
        let err = std::io::Error::last_os_error();
        // Si falla, cerramos el maestro antes de devolver el error para no
        // filtrar descriptores.
        unsafe { libc::close(master_fd) };
        bail!("no se pudo preparar la PTY: {err}");
    }
    let mut name = [0 as libc::c_char; 128];
    if unsafe { libc::ptsname_r(master_fd, name.as_mut_ptr(), name.len()) } != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        bail!("ptsname_r falló: {err}");
    }
    // `CStr::from_ptr` lee una cadena C (terminada en byte 0) que pertenece a
    // `name`; la convertimos a `String` propio antes de que `name` se libere.
    let slave_path = unsafe { CStr::from_ptr(name.as_ptr()) }
        .to_str()
        .context("ruta de PTY no UTF-8")?
        .to_string();
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&slave_path)
        .with_context(|| format!("abriendo {slave_path}"))?;

    // Tamaño inicial de la terminal (filas x columnas) mediante ioctl.
    let ws = libc::winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        libc::ioctl(master_fd, libc::TIOCSWINSZ, &ws);
    }

    // Construimos el `Command` con el programa, sus argumentos, entorno y
    // directorio de trabajo opcionales.
    let mut cmd = Command::new(program);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // El hijo usa el esclavo de la PTY como stdin/stdout/stderr. Se clona el
    // descriptor para no consumir `slave` antes de pasarlo a stderr.
    cmd.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));

    // `pre_exec` ejecuta código en el proceso hijo justo antes de `exec`.
    // Allí lo convertimos en líder de sesión, le asignamos la PTY como
    // terminal de control y pedimos que el kernel lo mate si el padre muere.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            // En caso de error cerramos explícitamente el maestro.
            unsafe { libc::close(master_fd) };
            bail!("no se pudo ejecutar {program}: {err}");
        }
    };
    // `Command` conserva copias de los descriptores del esclavo; soltarlas
    // aquí permite que el maestro reciba EOF cuando el hijo termine.
    drop(cmd);
    // A partir de aquí el descriptor crudo pertenece a `File`, que lo cerrará
    // al salir de ámbito (RAII: gestión automática de recursos en Rust).
    let master = unsafe { File::from_raw_fd(master_fd) };
    Ok(Pty { master, child })
}

/// Entorno para un shell interactivo en la terminal del frontend nativo/web.
///
/// `prompt` es el `PS1` que se muestra (sin expansiones de color). Si las
/// variables `HOME` o `USER` del proceso no existen, se usan valores
/// razonables. Devuelve pares clave/valor listos para pasar a [`spawn_shell`].
pub fn shell_env(prompt: &str) -> Vec<(&'static str, String)> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let user = std::env::var("USER").unwrap_or_else(|_| "netlab".into());
    vec![
        ("TERM", "xterm-256color".to_string()),
        ("PS1", prompt.to_string()),
        ("PROMPT_COMMAND", String::new()),
        ("HOME", home),
        ("USER", user),
        ("LANG", "C.UTF-8".to_string()),
    ]
}

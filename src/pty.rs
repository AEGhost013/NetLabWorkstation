//! Sesiones PTY para las terminales interactivas (shell del laboratorio y del host).
//!
//! Cada sesión abre un pseudo-terminal, lanza el proceso hijo como líder de
//! sesión con la PTY como terminal de control y lo ata a la vida del backend
//! mediante `PR_SET_PDEATHSIG`. El WebSocket correspondiente se limita a
//! reenviar bytes entre el socket y el maestro de la PTY.

use anyhow::{bail, Context, Result};
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Sesión sobre una pseudo-terminal (PTY) con un proceso hijo interactivo.
/// El proceso muere con el padre gracias a `PR_SET_PDEATHSIG`.
pub struct Pty {
    pub master: File,
    pub child: Child,
}

/// Ajusta el tamaño (filas y columnas) de una PTY. El kernel envía
/// `SIGWINCH` al grupo de procesos en primer plano cuando cambia.
pub fn set_winsize(file: &File, cols: u16, rows: u16) -> Result<()> {
    set_winsize_fd(file.as_raw_fd(), cols, rows)
}

fn set_winsize_fd(fd: i32, cols: u16, rows: u16) -> Result<()> {
    let cols = cols.max(2);
    let rows = rows.max(2);
    let ws = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) } != 0 {
        bail!(
            "no se pudo ajustar el tamaño de la PTY: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

/// Abre una PTY y lanza `program` con `args`, entorno adicional `envs` y,
/// opcionalmente, `cwd` como directorio de trabajo. Devuelve el maestro de la
/// PTY y el proceso hijo; leer/escribir en `master` habla con su terminal.
pub fn spawn_shell(
    program: &str,
    args: &[&str],
    envs: &[(&str, String)],
    cwd: Option<&Path>,
) -> Result<Pty> {
    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if master_fd < 0 {
        bail!("posix_openpt falló: {}", std::io::Error::last_os_error());
    }
    if unsafe { libc::grantpt(master_fd) } != 0 || unsafe { libc::unlockpt(master_fd) } != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        bail!("no se pudo preparar la PTY: {err}");
    }
    let mut name = [0 as libc::c_char; 128];
    if unsafe { libc::ptsname_r(master_fd, name.as_mut_ptr(), name.len()) } != 0 {
        let err = std::io::Error::last_os_error();
        unsafe { libc::close(master_fd) };
        bail!("ptsname_r falló: {err}");
    }
    let slave_path = unsafe { CStr::from_ptr(name.as_ptr()) }
        .to_str()
        .context("ruta de PTY no UTF-8")?
        .to_string();
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&slave_path)
        .with_context(|| format!("abriendo {slave_path}"))?;

    set_winsize_fd(master_fd, 120, 40)?;

    let mut cmd = Command::new(program);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));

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
            unsafe { libc::close(master_fd) };
            bail!("no se pudo ejecutar {program}: {err}");
        }
    };
    // `Command` conserva copias de los descriptores del esclavo; soltarlas
    // aquí permite que el maestro reciba EOF cuando el hijo termine.
    drop(cmd);
    let master = unsafe { File::from_raw_fd(master_fd) };
    Ok(Pty { master, child })
}

/// Entorno para un shell interactivo en la terminal del frontend nativo/web.
/// `prompt` es el `PS1` que se muestra (sin expansiones de color).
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

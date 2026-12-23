//! Terminales interactivas del laboratorio y de routers netns (PTY).
//!
//! Cada conexión al socket Unix de shell abre una PTY con `bash` (o
//! `nsenter ... bash` para routers) y bombea bytes en ambos sentidos entre
//! el socket y el maestro de la PTY con dos hilos. Al cerrarse un extremo se
//! cierra el otro y se envía `SIGHUP` al proceso hijo.
//!
//! Nota de ownership para principiantes: `UnixStream` no se puede compartir
//! directamente entre hilos sin sincronización, pero `try_clone` duplica el
//! descriptor del sistema operativo y produce un `UnixStream` independiente
//! para cada hilo de lectura/escritura.

use std::fs::{self};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

/* ---------------- terminal interactiva del laboratorio (PTY) ---------------- */

/// Crea el socket Unix del shell del laboratorio y lo atiende en un hilo aparte.
///
/// Elimina un socket previo si existe, enlaza `path`, y por cada cliente
/// aceptado lanza un hilo que atiende la sesión con [`handle_shell_conn`].
/// Si no puede enlazar el socket, registra un aviso y el hilo termina.
pub(super) fn spawn_shell_listener(path: PathBuf, dir: PathBuf) {
    std::thread::spawn(move || {
        let _ = fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(err) => {
                tracing::warn!("shell.sock: {err}");
                return;
            }
        };
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    // `dir.clone()` se mueve al hilo de la conexión; cada
                    // conexión necesita su propia copia del PathBuf.
                    let dir = dir.clone();
                    std::thread::spawn(move || handle_shell_conn(stream, dir));
                }
                Err(_) => break,
            }
        }
    });
}

/// Crea el socket Unix del shell de un router netns y lo atiende en un hilo.
///
/// Igual que [`spawn_shell_listener`], pero cada conexión ejecuta
/// [`handle_router_shell_conn`] con el `pid` del router para entrar en su
/// netns con `nsenter`.
pub(super) fn spawn_router_shell_listener(path: PathBuf, dir: PathBuf, pid: u32) {
    std::thread::spawn(move || {
        let _ = fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(err) => {
                tracing::warn!("router shell.sock ({}): {err}", path.display());
                return;
            }
        };
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    let dir = dir.clone();
                    std::thread::spawn(move || handle_router_shell_conn(stream, dir, pid));
                }
                Err(_) => break,
            }
        }
    });
}

/// Atiende el shell de un router: abre una PTY con `nsenter -t pid -n bash`.
///
/// Completa el mismo bucle bidireccional que [`handle_shell_conn`]: el hilo
/// `t1` copia PTY → socket y `t2` copia socket → PTY. Si el cliente se
/// desconecta, se mata/termina el bash del router con `SIGHUP`; si el bash
/// termina, se cierra el socket del cliente. La función espera a que bash
/// salga y une (`join`) ambos hilos antes de volver.
pub(super) fn handle_router_shell_conn(stream: UnixStream, dir: PathBuf, pid: u32) {
    {
        // `&stream` implementa `Write`, así que se puede usar directamente.
        let mut w = &stream;
        let _ = w.write_all(
            b"Shell interactiva dentro del netns del router.\r\nEscribe 'exit' para cerrar.\r\n\r\n",
        );
    }
    let env = crate::pty::shell_env("router:\\w\\$ ");
    let pid_s = pid.to_string();
    // Argumentos para `nsenter`: entrar al netns de red (`-n`) del router y
    // lanzar un bash interactivo sin leer perfiles ni rc.
    let args = [
        "-t",
        pid_s.as_str(),
        "-n",
        "--",
        "bash",
        "--noprofile",
        "--norc",
        "-i",
    ];
    let pty = match crate::pty::spawn_shell("nsenter", &args, &env, Some(&dir)) {
        Ok(p) => p,
        Err(err) => {
            let mut w = &stream;
            let _ =
                w.write_all(format!("No se pudo iniciar bash del router: {err}\r\n").as_bytes());
            return;
        }
    };
    let child_pid = pty.child.id() as i32;
    // Duplicamos los descriptores: un extremo de lectura y otro de escritura
    // por cada dirección (evita que un `drop` cierre el descriptor del otro
    // hilo antes de tiempo).
    let mut m_read = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut m_write = pty.master;
    let mut s_read = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let s_write = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    // `ctrl` se queda en este hilo para hacer `shutdown` al final; los clones
    // permiten que cada hilo de bombeo cierre también el socket al terminar.
    let ctrl = stream;
    let ctrl1 = ctrl.try_clone().ok();
    let ctrl2 = ctrl.try_clone().ok();
    // Hilo PTY master -> cliente.
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match m_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut w = &s_write;
                    if w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                // Un EINTR (señal) no es un error real: reintentamos la lectura.
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Some(c) = ctrl1 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });
    // Hilo cliente -> PTY master.
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match s_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if m_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        // Al cerrarse el cliente, pedimos al bash del router que termine.
        unsafe {
            libc::kill(child_pid, libc::SIGHUP);
        }
        if let Some(c) = ctrl2 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });
    let mut child = pty.child;
    let _ = child.wait();
    let _ = ctrl.shutdown(Shutdown::Both);
    let _ = t1.join();
    let _ = t2.join();
}

/// Atiende una conexión al socket del shell: abre una PTY con `bash` dentro
/// del netns y reenvía bytes en ambos sentidos hasta que el cliente cierra.
///
/// El netns ya es el del laboratorio (el supervisor vive en él). El flujo es
/// idéntico al del router salvo que no se usa `nsenter`.
pub(super) fn handle_shell_conn(stream: UnixStream, dir: PathBuf) {
    {
        let mut w = &stream;
        let _ = w.write_all(
            b"Shell interactivo dentro del laboratorio (netns aislado).\r\nEscribe 'exit' para cerrar.\r\n\r\n",
        );
    }
    let env = crate::pty::shell_env("lab:\\w\\$ ");
    let pty =
        match crate::pty::spawn_shell("bash", &["--noprofile", "--norc", "-i"], &env, Some(&dir)) {
            Ok(p) => p,
            Err(err) => {
                let mut w = &stream;
                let _ = w.write_all(format!("No se pudo iniciar bash: {err}\r\n").as_bytes());
                return;
            }
        };
    let pid = pty.child.id() as i32;
    let mut m_read = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut m_write = pty.master;
    let mut s_read = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let s_write = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let ctrl = stream;
    let ctrl1 = ctrl.try_clone().ok();
    let ctrl2 = ctrl.try_clone().ok();

    // PTY master -> cliente
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match m_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut w = &s_write;
                    if w.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Some(c) = ctrl1 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });

    // Cliente -> PTY master
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match s_read.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if m_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        unsafe {
            libc::kill(pid, libc::SIGHUP);
        }
        if let Some(c) = ctrl2 {
            let _ = c.shutdown(Shutdown::Both);
        }
    });

    let mut child = pty.child;
    let _ = child.wait();
    let _ = ctrl.shutdown(Shutdown::Both);
    let _ = t1.join();
    let _ = t2.join();
}

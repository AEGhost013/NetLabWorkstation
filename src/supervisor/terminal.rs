//! Terminales interactivas del laboratorio y de routers netns (PTY).

use std::fs::{self};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

/* ---------------- terminal interactiva del laboratorio (PTY) ---------------- */

/// Crea el socket Unix del shell del laboratorio y lo atiende en un hilo aparte.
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
                    let dir = dir.clone();
                    std::thread::spawn(move || handle_shell_conn(stream, dir));
                }
                Err(_) => break,
            }
        }
    });
}

/// Crea el socket Unix del shell de un router netns y lo atiende en un hilo.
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
pub(super) fn handle_router_shell_conn(stream: UnixStream, dir: PathBuf, pid: u32) {
    {
        let mut w = &stream;
        let _ = w.write_all(
            b"Shell interactiva dentro del netns del router.\r\nEscribe 'exit' para cerrar.\r\n\r\n",
        );
    }
    let env = crate::pty::shell_env("router:\\w\\$ ");
    let pid_s = pid.to_string();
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

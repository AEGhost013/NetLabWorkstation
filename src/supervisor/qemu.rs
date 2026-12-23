//! QEMU/KVM, QMP/HMP, snapshots, cloud-init y hub serial por VM.
//!
//! Este módulo concentra la parte «baja» de las VMs:
//! - [`VmRuntime`]: estado en memoria de una VM (proceso hijo, taps, sockets).
//! - Lanzamiento de QEMU desde un hilo persistente para que `PR_SET_PDEATHSIG`
//!   apunte a un hilo que vive tanto como el supervisor.
//! - Generación del seed ISO de cloud-init (`build_cloud_init`).
//! - Cliente QMP/HMP (JSON sobre socket Unix) para snapshots en caliente y
//!   apagado ACPI ordenado.
//! - [`SerialHub`]: multiplexor de la consola serial entre QEMU, el fichero de
//!   log y las terminales de la UI.
//!
//! Nota para principiantes: aquí se usa mucho `Result<T>` de `anyhow` y el
//! operador `?`. `?` desarrolla el `Result`: si es `Ok(v)` extrae `v`, y si es
//! `Err(e)` devuelve el error a la función actual (propagación). Los errores
//! llevan contexto con `.with_context(...)` para que el mensaje final sea útil.

use super::netns::*;
use super::*;
use crate::protocol::*;
use crate::validate::*;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

impl VmRuntime {
    /// `true` si el proceso QEMU sigue vivo; si terminó, limpia `child`/`pid`.
    ///
    /// `try_wait()` no bloquea: `Ok(None)` significa «sigue ejecutándose»,
    /// `Ok(Some(status))` que ya terminó (lo recogemos para no dejar zombis).
    /// Recibe `&mut self` porque modifica esos campos.
    pub(super) fn is_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => {
                    self.child = None;
                    self.pid = None;
                    false
                }
                Err(_) => false,
            }
        } else {
            false
        }
    }

    /// Borra taps, detiene el hub serial y elimina sockets VNC/QMP.
    ///
    /// Es idempotente y de «mejor esfuerzo»: los errores al borrar se ignoran
    /// (`let _ = ...`) porque el recurso puede no existir ya.
    pub(super) fn cleanup_runtime(&mut self) {
        for nic in &self.nics {
            let _ = ip(&["link", "del", &nic.tap]);
        }
        // `take()` saca el Option dejando None: si había hub, lo paramos.
        if let Some(h) = self.hub.take() {
            h.stop();
        }
        let _ = fs::remove_file(&self.vnc_sock);
        let _ = fs::remove_file(&self.qmp_sock);
    }

    /// Espera a que QEMU termine hasta `timeout`; devuelve `true` si salió.
    ///
    /// Sondea con `try_wait()` cada 100 ms en lugar de bloquear con `wait()`,
    /// para poder imponer un límite de tiempo y luego escalar a señales.
    pub(super) fn wait_child(child: &mut Child, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                _ => return false,
            }
        }
    }

    /// Pide al invitado un apagado ordenado por ACPI (QMP `system_powerdown`).
    /// El invitado sincroniza archivos y configuración antes de apagarse.
    /// Devuelve `true` si la petición se envió.
    pub(super) fn request_guest_powerdown(&self) -> bool {
        if !self.qmp_sock.exists() {
            return false;
        }
        qmp_command(&self.qmp_sock, "system_powerdown", None).is_ok()
    }

    /// Detiene QEMU. Sin `force` intenta primero un apagado ordenado por ACPI
    /// (el invitado sincroniza archivos y configuraciones), luego SIGTERM y
    /// por último SIGKILL; con `force` mata directamente. Limpia los recursos
    /// de red y sockets al terminar.
    pub(super) fn stop_process(&mut self, force: bool) {
        // Sacamos el Child del Option: a partir de aquí somos sus dueños y,
        // al soltarlo, Rust libera el descriptor del proceso.
        if let Some(mut child) = self.child.take() {
            if force {
                // `kill()` envía SIGKILL; `wait()` recoge el estado del hijo
                // para que no quede como proceso zombi.
                let _ = child.kill();
                let _ = child.wait();
            } else if child.try_wait().ok().flatten().is_none() {
                let pid = child.id() as i32;
                // Escalado en tres pasos: ACPI -> SIGTERM -> SIGKILL.
                let mut exited = self.request_guest_powerdown()
                    && VmRuntime::wait_child(&mut child, VM_ACPI_SHUTDOWN_WAIT);
                if !exited {
                    // `libc::kill` es una llamada FFI al sistema; en Rust es
                    // `unsafe` porque las funciones C no garantizan memoria
                    // ni invariantes del lenguaje.
                    unsafe {
                        libc::kill(pid, libc::SIGTERM);
                    }
                    exited = VmRuntime::wait_child(&mut child, VM_TERM_WAIT);
                }
                if !exited {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
        self.pid = None;
        self.cleanup_runtime();
    }

    /// Proyecta el estado de la VM al tipo [`VmInfo`] que consume la UI.
    ///
    /// Solo lee el estado interno (`&self`); no toca procesos ni red. El campo
    /// `state` resume en un string: `"error"` tiene prioridad sobre `"running"`.
    pub(super) fn info(&self) -> VmInfo {
        let running = self.child.as_ref().map(|_| true).unwrap_or(false);
        let state = if self.error.is_some() {
            "error"
        } else if running {
            "running"
        } else {
            "stopped"
        };
        let nics: Vec<NicInfo> = self
            .nics
            .iter()
            .enumerate()
            .map(|(i, n)| NicInfo {
                index: i,
                bridge: self
                    .spec
                    .nics
                    .get(i)
                    .map(|s| s.bridge.clone())
                    .unwrap_or_default(),
                tap: n.tap.clone(),
                mac: n.mac.clone(),
            })
            .collect();
        let first = nics.first();
        VmInfo {
            name: self.spec.name.clone(),
            state: state.into(),
            bridge: first.map(|n| n.bridge.clone()).unwrap_or_default(),
            tap: first.map(|n| n.tap.clone()).unwrap_or_default(),
            mac: first.map(|n| n.mac.clone()).unwrap_or_default(),
            memory_mb: self.spec.memory_mb,
            cpus: self.spec.cpus,
            disk_gb: self.spec.disk_gb,
            disk: self.disk.display().to_string(),
            iso: self.spec.iso.clone(),
            serial_log: self.serial.display().to_string(),
            pid: self.pid,
            error: self.error.clone(),
            nics,
            cloud_init: self.spec.cloud_init.is_some(),
            cloud_init_profile: self
                .spec
                .cloud_init
                .as_ref()
                .and_then(|ci| ci.profile.clone()),
            disk_image: self.spec.disk_image.clone(),
            offline: self.spec.offline,
            vnc: running && self.vnc_sock.exists(),
            role: self.spec.role.clone(),
            subtype: self.spec.subtype.clone(),
        }
    }
}

/* ---------------- lanzador persistente de QEMU ---------------- */

/// Tarea que lanza un QEMU y devuelve el resultado por un canal.
///
/// Es un `Box<dyn FnOnce() + Send>`: un closure que se ejecuta una sola vez en
/// otro hilo (`Send` = se puede mover entre hilos de forma segura).
pub(super) type SpawnJob = Box<dyn FnOnce() + Send>;

/// Hilo persistente único desde el que se lanzan todos los QEMU. Existe para
/// que `PR_SET_PDEATHSIG` apunte a un hilo que vive tanto como el supervisor
/// (y no al hilo efímero que atendió una petición RPC).
///
/// `OnceLock` es una variable global que se inicializa una sola vez de forma
/// segura entre hilos (equivalente a un singleton perezoso). Devuelve una
/// referencia `'static` al canal `Sender`; `mpsc` es una cola multi-productor,
/// un-consumidor.
pub(super) fn qemu_spawner() -> &'static mpsc::Sender<SpawnJob> {
    static SPAWNER: std::sync::OnceLock<mpsc::Sender<SpawnJob>> = std::sync::OnceLock::new();
    SPAWNER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SpawnJob>();
        let _ = std::thread::Builder::new()
            .name("qemu-spawner".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            });
        tx
    })
}

/// Lanza QEMU desde el hilo lanzador persistente con PR_SET_PDEATHSIG.
/// Así el proceso hijo queda ligado a un hilo que vive tanto como el
/// supervisor, y no al hilo efímero que atendió la petición RPC.
///
/// Flujo: empaquetamos el lanzamiento en un [`SpawnJob`], lo enviamos al hilo
/// `qemu-spawner` y esperamos el resultado por un canal de respuesta. El
/// `pre_exec` configura en el futuro proceso (antes del `exec`) que reciba
/// `SIGKILL` si el hilo padre muere: evita dejar QEMU huérfanos ocupando el
/// netns si el supervisor se cae.
pub(super) fn spawn_qemu(mut cmd: Command) -> std::io::Result<Child> {
    let (tx, rx) = mpsc::channel::<std::io::Result<Child>>();
    // `move` transfiere `cmd` y `tx` al closure; ya no son usables aquí.
    let job: SpawnJob = Box::new(move || {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let res = cmd.spawn();
        let _ = tx.send(res);
    });
    qemu_spawner()
        .send(job)
        .map_err(|_| std::io::Error::other("hilo lanzador de QEMU no disponible"))?;
    rx.recv()
        .map_err(|_| std::io::Error::other("el hilo lanzador de QEMU no respondió"))?
}

/// Valida y normaliza los campos de cloud-init (usuario, contraseña, SSH key).
///
/// Modifica `ci` en sitio (`&mut CloudInit`) y devuelve error si algún campo
/// no cumple el formato. Un usuario vacío pasa al valor por defecto; un perfil
/// desconocido o una contraseña ausente con `alpine-tiny` son errores.
pub(super) fn normalize_cloud_init(ci: &mut CloudInit) -> Result<()> {
    let user = ci.user.trim().to_string();
    if user.is_empty() {
        ci.user = default_ci_user();
    } else {
        ci.user = user;
    }
    let u = &ci.user;
    // `chars()` recorre caracteres Unicode; el primer carácter debe ser letra
    // minúscula o `_`, y el resto minúsculas, dígitos, `_` o `-`.
    let mut chars = u.chars();
    let first_ok = chars
        .next()
        .map(|c| c.is_ascii_lowercase() || c == '_')
        .unwrap_or(false);
    if !first_ok
        || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        || u.len() > 32
    {
        bail!("usuario cloud-init inválido (minúsculas, números, _ o -; empieza por letra o _)");
    }
    if let Some(pw) = ci.password.as_mut() {
        if pw.is_empty() {
            ci.password = None;
        } else {
            if pw.len() > 128 || pw.chars().any(|c| c.is_control()) {
                bail!("contraseña cloud-init inválida");
            }
        }
    }
    if let Some(key) = ci.ssh_key.as_mut() {
        *key = key.trim().to_string();
        if key.is_empty() {
            ci.ssh_key = None;
        } else if key.len() > 4096 || key.chars().any(|c| c.is_control()) {
            bail!("clave SSH cloud-init inválida (una sola línea, sin caracteres de control)");
        }
    }
    let profile = ci
        .profile
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    ci.profile = match profile.as_str() {
        "" | "cloud-init" | "cloudinit" | "generic" => None,
        "alpine" | "alpine-tiny" | "tiny" => Some("alpine-tiny".into()),
        other => bail!("perfil cloud-init desconocido: {other}"),
    };
    if ci.profile.as_deref() == Some("alpine-tiny") && ci.password.is_none() {
        bail!("Alpine Tiny Cloud necesita una contraseña para root y alpine");
    }
    Ok(())
}

/// Comprueba la firma qcow2 (`QFI\xfb`) de un archivo regular antes de usarlo
/// como disco base; no modifica el archivo.
///
/// Los primeros 4 bytes de todo qcow2 son ese «magic»; si no coinciden,
/// devuelve error sin tocar el resto del archivo.
pub(super) fn validate_qcow2(path: &Path) -> Result<()> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("abriendo {}", path.display()))?;
    let mut magic = [0u8; 4];
    std::io::Read::read_exact(&mut file, &mut magic)
        .with_context(|| format!("leyendo cabecera de {}", path.display()))?;
    if &magic != b"QFI\xfb" {
        bail!("el archivo no es un disco qcow2 válido: {}", path.display());
    }
    Ok(())
}

/// Convierte la imagen qcow2 `src` en el disco `dst` de la VM (qcow2 plano y
/// autocontenido) de forma atómica mediante un temporal. El original no se toca.
///
/// Se convierte a `tmp` y solo al terminar se renombra a `dst`: si `qemu-img`
/// falla a medias, limpiamos el temporal y nunca queda un disco corrupto en
/// `dst` (rename dentro del mismo sistema de archivos es atómico).
pub(super) fn copy_qcow2_image(src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_extension("qcow2.import");
    let _ = fs::remove_file(&tmp);
    let out = Command::new("qemu-img")
        .args(["convert", "-O", "qcow2"])
        .arg(src)
        .arg(&tmp)
        .output()
        .context("ejecutando qemu-img convert")?;
    if !out.status.success() {
        let _ = fs::remove_file(&tmp);
        bail!(
            "qemu-img convert falló: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    fs::rename(&tmp, dst).with_context(|| format!("renombrando {}", dst.display()))?;
    Ok(())
}

/// Escapa `s` como literal de cadena JSON (con comillas) para YAML/cloud-init.
///
/// Cloud-init lee YAML, que acepta el subconjunto JSON de cadenas entre
/// comillas; así evitamos inyección de saltos de línea o comillas en el
/// `user-data`.
pub(super) fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Genera un hash SHA-512 crypt (`$6$...`) para `password` usando `openssl
/// passwd -6`; la contraseña se pasa por `stdin` para no exponerla en la línea
/// de comandos. Requiere `openssl` en PATH.
pub(super) fn sha512_crypt_hash(password: &str, tag: &str) -> Result<String> {
    use std::io::Write as _;
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let salt = format!(
        "{:016x}",
        fnv1a(format!("{tag}:{password}:{nanos}:{}", std::process::id()).as_bytes())
    );
    let mut child = Command::new("openssl")
        .args(["passwd", "-6", "-salt", &salt, "-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("ejecutando openssl (necesario para Alpine Tiny Cloud)")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(password.as_bytes())
            .context("enviando contraseña a openssl")?;
    }
    let out = child
        .wait_with_output()
        .context("esperando a openssl passwd")?;
    let hash = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || !hash.starts_with("$6$") || hash.len() < 20 {
        bail!(
            "openssl passwd -6 falló generando el hash de contraseña: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(hash)
}

/// Genera el seed ISO de cloud-init (user-data + meta-data) con `xorriso` y
/// devuelve su ruta. Requiere `xorriso` y, para Alpine Tiny Cloud, `openssl`.
///
/// Escribe `cloud-init/user-data` y `cloud-init/meta-data`, y luego empaqueta
/// ambos en `seed.iso` (etiqueta `cidata`, la que busca cloud-init). Es un
/// efecto lateral en disco dentro de `vm_dir`; el llamador lo adjunta a la VM
/// como CD-ROM o unidad virtio de solo lectura.
pub(super) fn build_cloud_init(vm_dir: &Path, ci: &CloudInit, vm: &str) -> Result<PathBuf> {
    let dir = vm_dir.join("cloud-init");
    fs::create_dir_all(&dir)?;
    let alpine_tiny = ci.profile.as_deref() == Some("alpine-tiny");
    let mut user_data = String::new();
    if alpine_tiny {
        // Tiny Cloud (Alpine Cloud `tiny`) no implementa `chpasswd`: solo
        // aplica `users[].hashed_passwd` con `lock_passwd: false`. Generamos
        // hashes SHA-512 crypt y los inyectamos para root y alpine.
        let pw = ci
            .password
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("Alpine Tiny Cloud necesita una contraseña")?;
        let hash = sha512_crypt_hash(pw, vm)?;
        user_data.push_str("#cloud-config\n");
        user_data.push_str("users:\n");
        for user in ["root", "alpine"] {
            user_data.push_str(&format!("  - name: {user}\n"));
            user_data.push_str(&format!("    hashed_passwd: {}\n", json_str(&hash)));
            user_data.push_str("    lock_passwd: false\n");
        }
        user_data.push_str("ssh_pwauth: true\n");
    } else {
        let pw = ci.password.as_deref().filter(|s| !s.is_empty());
        user_data.push_str("#cloud-config\n");
        user_data.push_str(&format!("hostname: {}\n", json_str(vm)));
        user_data.push_str("manage_etc_hosts: true\n");
        user_data.push_str("ssh_pwauth: true\n");
        let user = ci.user.trim();
        if user == "root" {
            // cloud-init bloquea el login de root por SSH por defecto.
            user_data.push_str("disable_root: false\n");
        }
        user_data.push_str("users:\n");
        user_data.push_str(&format!("  - name: {}\n", json_str(user)));
        user_data.push_str("    shell: /bin/bash\n");
        user_data.push_str("    lock_passwd: false\n");
        user_data.push_str("    sudo: ALL=(ALL) NOPASSWD:ALL\n");
        // Emitimos siempre el hash SHA-512 (`hashed_passwd`) en lugar de
        // `plain_text_passwd`: funciona en cloud-init estándar (Debian/Ubuntu)
        // y también en implementaciones mínimas que solo aplican hashes.
        // `plain_text_passwd` lo ignoran algunas imágenes (p. ej. Tiny Cloud).
        if let Some(pw) = pw {
            let hash = sha512_crypt_hash(pw, vm)?;
            user_data.push_str(&format!("    hashed_passwd: {}\n", json_str(&hash)));
        }
        if let Some(key) = ci
            .ssh_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            user_data.push_str("    ssh_authorized_keys:\n");
            user_data.push_str(&format!("      - {}\n", json_str(key)));
        }
    }
    fs::write(dir.join("user-data"), &user_data)?;
    let meta = format!(
        "instance-id: netlab-{vm}\nlocal-hostname: {}\n",
        json_str(vm)
    );
    fs::write(dir.join("meta-data"), meta)?;

    let iso = dir.join("seed.iso");
    let _ = fs::remove_file(&iso);
    let out = Command::new("xorriso")
        .args(["-as", "mkisofs", "-output"])
        .arg(&iso)
        .args(["-volid", "cidata", "-joliet", "-rock", "-quiet"])
        .arg(dir.join("user-data"))
        .arg(dir.join("meta-data"))
        .output()
        .context("ejecutando xorriso (necesario para cloud-init)")?;
    if !out.status.success() {
        bail!(
            "xorriso falló generando el seed de cloud-init: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(iso)
}

/* ---------------- QMP (instantáneas en caliente) ---------------- */

/// Conecta al socket QMP y consume el saludo (`qmp_capabilities`).
///
/// QMP habla JSON delimitado por líneas sobre un socket Unix. Al conectar,
/// QEMU envía un saludo `{"QMP": ...}`; después hay que ejecutar
/// `qmp_capabilities` para poder enviar comandos. Devolvemos el lector listo
/// para usarse. Timeouts de 6 s para no colgar al supervisor si QEMU no
/// responde.
pub(super) fn qmp_connect(path: &Path) -> Result<BufReader<UnixStream>> {
    let stream = UnixStream::connect(path)
        .with_context(|| format!("conectando a QMP {}", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    stream.set_write_timeout(Some(Duration::from_secs(6)))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).context("leyendo saludo QMP")?;
    // `try_clone()` duplica el descriptor del socket para poder escribir por
    // un lado y leer por el `BufReader` por otro sin préstamos mutables.
    let mut w = reader.get_ref().try_clone()?;
    w.write_all(b"{\"execute\":\"qmp_capabilities\"}\n")?;
    w.flush()?;
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            bail!("QMP cerró la conexión");
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(trimmed).context("respuesta QMP inválida")?;
        if let Some(err) = v.get("error") {
            bail!("QMP: {}", qmp_error_text(err));
        }
        if v.get("return").is_some() {
            return Ok(reader);
        }
    }
}

/// Extrae el mensaje de un objeto de error QMP (`{"desc": ...}`).
pub(super) fn qmp_error_text(err: &Value) -> String {
    err.get("desc")
        .and_then(|d| d.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| err.to_string())
}

/// Envía un comando QMP y espera la respuesta correspondiente, saltando
/// eventos asíncronos. Devuelve `return` o el error QMP como `anyhow::Error`.
pub(super) fn qmp_command(path: &Path, execute: &str, args: Option<Value>) -> Result<Value> {
    let mut reader = qmp_connect(path)?;
    let mut w = reader.get_ref().try_clone()?;
    let mut cmd = json!({ "execute": execute });
    if let Some(a) = args {
        cmd["arguments"] = a;
    }
    let mut payload = serde_json::to_vec(&cmd)?;
    payload.push(b'\n');
    w.write_all(&payload)?;
    w.flush()?;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            bail!("QMP cerró la conexión sin responder a {execute}");
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(trimmed).context("respuesta QMP inválida")?;
        if let Some(err) = v.get("error") {
            bail!("QMP: {}", qmp_error_text(err));
        }
        if let Some(ret) = v.get("return") {
            return Ok(ret.clone());
        }
        // eventos asíncronos: seguir leyendo hasta la respuesta
    }
}

/// Detecta el prefijo de error de una respuesta HMP (`Error: ...`).
pub(super) fn hmp_error(text: &str) -> Option<String> {
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Error")
            || t.starts_with("error")
            || t.starts_with("Could not")
            || t.starts_with("No snapshot")
            || t.starts_with("Snapshot")
            || t.contains("does not exist")
            || t.contains("not found")
            || t.contains("not supported")
        {
            return Some(t.to_string());
        }
    }
    None
}

/// Ejecuta un comando HMP a través de QMP (`human-monitor-command`).
///
/// HMP es la consola de texto clásica de QEMU (`savevm`, `loadvm`, ...); aquí
/// la usamos envuelta en QMP. Como HMP devuelve texto y no siempre marca los
/// errores como error JSON, revisamos la salida con [`hmp_error`] y la
/// convertimos en `Err` nosotros mismos.
pub(super) fn qmp_hmp(path: &Path, command: &str) -> Result<String> {
    let value = qmp_command(
        path,
        "human-monitor-command",
        Some(json!({ "command-line": command })),
    )?;
    let text = value.as_str().unwrap_or("").to_string();
    if let Some(err) = hmp_error(&text) {
        bail!("{err}");
    }
    Ok(text)
}

/// Extrae los nombres de instantánea de la salida de `info snapshots` (HMP).
pub(super) fn parse_hmp_snapshots(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let tag = parts[1];
        // Solo filas de datos: `--  TAG  ...` o `ID  TAG  ...` con ID numérico.
        if !(parts[0] == "--" || parts[0].chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        if tag == "TAG" || tag.chars().all(|c| c == '-') {
            continue;
        }
        if validate_snapshot_name(tag).is_ok() {
            out.push(tag.to_string());
        }
    }
    out
}

/// Lista instantáneas leyendo el qcow2 con `qemu-img` (funciona en frío, con
/// la VM apagada).
pub(super) fn list_snapshots_file(disk: &Path) -> Result<Vec<String>> {
    let out = Command::new("qemu-img")
        .args(["info", "--output=json"])
        .arg(disk)
        .output()
        .context("ejecutando qemu-img info")?;
    if !out.status.success() {
        bail!(
            "qemu-img info falló: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let value: Value = serde_json::from_slice(&out.stdout).context("JSON de qemu-img")?;
    let mut out = Vec::new();
    if let Some(arr) = value["snapshots"].as_array() {
        for s in arr {
            if let Some(name) = s["name"].as_str() {
                out.push(name.to_string());
            }
        }
    }
    Ok(out)
}

/* ---------------- consola serial interactiva por VM ---------------- */

/// Estado compartido del hub serial: buffer circular, clientes de terminal y
/// si la conexión con QEMU está activa.
///
/// Protegido por un `Mutex` y compartido con `Arc` entre los hilos de QEMU,
/// terminales y clientes. Campos:
/// - `buf`: últimos [`SERIAL_RING`] bytes, para dar historial al conectar.
/// - `clients`: pares `(id, Sender)` a los que reenviar la salida serial.
/// - `qemu`: extremo de escritura hacia QEMU (la entrada de las terminales).
/// - `qemu_gen`: generación de la conexión QEMU; evita que un lector viejo
///   limpie el estado de una conexión más reciente.
/// - `next_client`: contador para ids de terminal únicos.
/// - `closed`: cuando es `true`, los bucles deben terminar.
pub(super) struct HubInner {
    buf: VecDeque<u8>,
    clients: Vec<(u64, mpsc::Sender<Vec<u8>>)>,
    qemu: Option<UnixStream>,
    qemu_gen: u64,
    next_client: u64,
    closed: bool,
}

/// Multiplexa la salida serial de una VM entre el log, el buffer y las
/// terminales conectadas; también acepta entrada de las terminales hacia QEMU.
///
/// Mantiene dos sockets Unix: `serial_sock` (al que conecta QEMU) y `term_sock`
/// (al que conectan los clientes de terminal de la UI). `inner` es el estado
/// compartido; `Arc<Mutex<...>>` permite que varios hilos lo usen con seguridad
/// de forma concurrente.
pub(super) struct SerialHub {
    inner: Arc<Mutex<HubInner>>,
    serial_sock: PathBuf,
    term_sock: PathBuf,
}

/// Bloquea el hub aunque el mutex esté envenenado.
///
/// En Rust un `Mutex` se «envenena» si un hilo entra en pánico mientras lo
/// tiene bloqueado. Aquí preferimos recuperar el lock (`into_inner`) en vez
/// de propagar el pánico: el hub es de mejor esfuerzo y debe seguir usable.
pub(super) fn lock_hub(inner: &Arc<Mutex<HubInner>>) -> std::sync::MutexGuard<'_, HubInner> {
    match inner.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

impl SerialHub {
    /// Arranca el hub: crea/limpia logs y sockets, y lanza los dos hilos
    /// aceptadores (QEMU y terminales). Devuelve error si no puede enlazar los
    /// sockets Unix (por ejemplo, permisos o ruta demasiado larga).
    pub(super) fn start(vm_dir: &Path, serial_log: &Path) -> Result<Self> {
        fs::create_dir_all(vm_dir)?;
        let _ = fs::write(serial_log, b"");
        let serial_sock = vm_dir.join("qemu-serial.sock");
        let term_sock = vm_dir.join("term.sock");
        let _ = fs::remove_file(&serial_sock);
        let _ = fs::remove_file(&term_sock);
        let serial_listener = UnixListener::bind(&serial_sock)
            .with_context(|| format!("enlazando {}", serial_sock.display()))?;
        let term_listener = UnixListener::bind(&term_sock)
            .with_context(|| format!("enlazando {}", term_sock.display()))?;

        let inner = Arc::new(Mutex::new(HubInner {
            buf: VecDeque::new(),
            clients: Vec::new(),
            qemu: None,
            qemu_gen: 0,
            next_client: 0,
            closed: false,
        }));

        // `Arc::clone` solo incrementa el contador de referencias; cada hilo
        // recibe su propia copia del puntero compartido. Los hilos aceptadores
        // terminan cuando se cierra el listener (en `stop` conectándonos).
        let inner_q = Arc::clone(&inner);
        let log = serial_log.to_path_buf();
        std::thread::spawn(move || serial_qemu_accept(serial_listener, inner_q, log));

        let inner_t = Arc::clone(&inner);
        std::thread::spawn(move || serial_term_accept(term_listener, inner_t));

        Ok(Self {
            inner,
            serial_sock,
            term_sock,
        })
    }

    /// Cierra el hub y sus terminales (mejor esfuerzo).
    ///
    /// El bloque interno suelta el guard del mutex antes de hacer E/S, para no
    /// retener el lock mientras se conecta a los sockets. Esos `connect` sirven
    /// para despertar a los aceptadores bloqueados en `incoming()` y que salgan
    /// de sus bucles al ver `closed`.
    pub(super) fn stop(&self) {
        {
            let mut g = lock_hub(&self.inner);
            g.closed = true;
            g.qemu = None;
            g.clients.clear();
            g.buf.clear();
        }
        let _ = UnixStream::connect(&self.serial_sock);
        let _ = UnixStream::connect(&self.term_sock);
        let _ = fs::remove_file(&self.serial_sock);
        let _ = fs::remove_file(&self.term_sock);
    }
}

/// Acepta la conexión de QEMU al socket serial y lanza el lector que reparte
/// su salida.
pub(super) fn serial_qemu_accept(
    listener: UnixListener,
    inner: Arc<Mutex<HubInner>>,
    log: PathBuf,
) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { break };
        let gen_id = {
            let mut g = lock_hub(&inner);
            if g.closed {
                break;
            }
            let writer = match stream.try_clone() {
                Ok(s) => s,
                Err(_) => continue,
            };
            g.qemu_gen = g.qemu_gen.wrapping_add(1);
            let gen = g.qemu_gen;
            g.qemu = Some(writer);
            gen
        };
        let inner_r = Arc::clone(&inner);
        let log = log.clone();
        std::thread::spawn(move || serial_qemu_reader(stream, inner_r, log, gen_id));
    }
}

/// Lee la salida serial de QEMU, la añade al buffer circular y al log, y la
/// difunde a las terminales conectadas.
///
/// Corre en su propio hilo mientras dure la conexión. Al terminar, solo limpia
/// `qemu`/`clients` si esta conexión sigue siendo la actual (`qemu_gen`), para
/// no pisar a un QEMU que ya se haya reconectado.
pub(super) fn serial_qemu_reader(
    mut stream: UnixStream,
    inner: Arc<Mutex<HubInner>>,
    log: PathBuf,
    gen_id: u64,
) {
    let mut logf = OpenOptions::new().create(true).append(true).open(&log).ok();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let chunk = buf[..n].to_vec();
                if let Some(f) = logf.as_mut() {
                    let _ = f.write_all(&chunk);
                    let _ = f.flush();
                }
                let mut g = lock_hub(&inner);
                if g.closed {
                    break;
                }
                // Buffer circular: añadimos al final y descartamos los bytes
                // más antiguos si superamos SERIAL_RING.
                for b in &chunk {
                    g.buf.push_back(*b);
                }
                while g.buf.len() > SERIAL_RING {
                    g.buf.pop_front();
                }
                // `retain` también elimina los clientes cuya terminal ya se
                // cerró (su `send` devuelve Err).
                g.clients.retain(|(_, tx)| tx.send(chunk.clone()).is_ok());
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let mut g = lock_hub(&inner);
    if g.qemu_gen == gen_id {
        g.qemu = None;
        g.clients.clear();
    }
}

/// Acepta conexiones de terminales al serial: envía lo ya buffereado y las
/// registra para recibir lo siguiente.
///
/// Por cada terminal crea un canal `mpsc` y dos hilos: uno escribe hacia la
/// terminal lo que llega del canal (salida del hub) y otro lee del socket la
/// entrada del usuario y la reenvía a QEMU.
pub(super) fn serial_term_accept(listener: UnixListener, inner: Arc<Mutex<HubInner>>) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { break };
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let id = {
            let mut g = lock_hub(&inner);
            if g.closed {
                break;
            }
            g.next_client = g.next_client.wrapping_add(1);
            let id = g.next_client;
            // Enviamos el historial ya capturado para que la terminal nueva
            // vea la salida anterior; se hace aún con el lock tomado.
            let snapshot: Vec<u8> = g.buf.iter().cloned().collect();
            if !snapshot.is_empty() {
                let mut w = &stream;
                if w.write_all(&snapshot).is_err() {
                    continue;
                }
            }
            g.clients.push((id, tx));
            id
        };
        let (Ok(ctrl), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
            let mut g = lock_hub(&inner);
            g.clients.retain(|(cid, _)| *cid != id);
            continue;
        };

        // Salida del hub -> cliente
        std::thread::spawn(move || {
            for chunk in rx {
                let mut w = &stream;
                if w.write_all(&chunk).is_err() {
                    break;
                }
            }
            let _ = ctrl.shutdown(Shutdown::Both);
        });

        // Entrada del cliente -> QEMU: lee del socket de la terminal y escribe
        // en el extremo `qemu` si hay una conexión activa. Si el `MutexGuard`
        // se retuviera durante el `write_all`, bloquearíamos al lector serial.
        let inner_r = Arc::clone(&inner);
        std::thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let qemu = {
                            let g = lock_hub(&inner_r);
                            if g.closed {
                                break;
                            }
                            g.qemu.as_ref().and_then(|q| q.try_clone().ok())
                        };
                        if let Some(mut q) = qemu {
                            let _ = q.write_all(&buf[..n]);
                            let _ = q.flush();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let mut g = lock_hub(&inner_r);
            g.clients.retain(|(cid, _)| *cid != id);
        });
    }
}

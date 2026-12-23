//! Autenticación de la sesión local.
//!
//! La UI y la API se sirven solo en loopback, pero cualquier proceso local (o
//! una pestaña abierta contra el puerto) podría intentar hablar con el backend.
//! Por eso cada arranque genera un token aleatorio de 256 bits en
//! `<home>/session.token` (permisos 0600), lo inyecta en `index.html` y exige
//! `x-netlab-token` (o `?token=`) en toda la API salvo `/api/health`.
//!
//! La sesión caduca tras `idle` sin actividad explícita del usuario (los
//! refrescos GET no cuentan): al caducar se rota el token, de modo que la
//! página antigua deja de ser válida y hay que recargar para obtener el nuevo.
//!
//! Para quien empieza con Rust: `Mutex<Inner>` protege datos compartidos entre
//! hilos y hay que bloquearlo para leer o escribir; el guard que devuelve el
//! bloqueo se libera automáticamente al salir de su ámbito. Los errores se
//! propagan con `Result<T, E>` y el operador `?`.

use anyhow::{Context, Result};
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Motivo por el que un token no es válido.
///
/// `Copy` permite copiar el valor sin moverlo; `PartialEq`/`Eq` simplifican
/// comparar motivos en tests y llamadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// El token no coincide con el vigente (vacío, manipulado o de una sesión anterior).
    Invalid,
    /// La sesión superó el tiempo de inactividad; el token se ha rotado.
    Expired,
}

/// Gestiona el token de sesión y su caducidad por inactividad.
///
/// Es seguro compartirlo entre hilos mediante `Arc<Auth>`: su estado mutable
/// interno está protegido por el `Mutex`.
pub struct Auth {
    inner: Mutex<Inner>,
    idle: Duration,
    token_path: PathBuf,
}

/// Estado protegido: token vigente y último uso explícito del usuario.
///
/// `Instant` es un instante monotónico del reloj, adecuado para medir
/// duraciones aunque cambie la hora del sistema.
struct Inner {
    token: String,
    last_user: Instant,
}

impl Auth {
    /// Crea el gestor, genera un token nuevo y lo escribe en `<home>/session.token`.
    ///
    /// Efectos laterales: crea o sustituye `session.token` con permisos 0600.
    /// Devuelve error si no se puede generar o escribir el token.
    pub fn new(home: &Path, idle: Duration) -> Result<Self> {
        let token_path = home.join("session.token");
        let token = new_token()?;
        write_token(&token_path, &token)?;
        Ok(Self {
            inner: Mutex::new(Inner {
                token,
                last_user: Instant::now(),
            }),
            idle,
            token_path,
        })
    }

    /// Token vigente que se inyecta en `index.html`.
    ///
    /// Clona el `String` para devolver una copia propia y soltar el bloqueo
    /// antes de que el llamador use el token.
    pub fn current_token(&self) -> String {
        self.lock().token.clone()
    }

    /// Bloquea el estado aunque un pánico previo haya envenenado el mutex.
    ///
    /// En Rust, si un hilo entra en pánico mientras sostiene un `Mutex`, el
    /// mutex queda «envenenado» y `lock()` devuelve `Err`. Aquí se recupera el
    /// guard interno (`into_inner`) porque el estado sigue siendo utilizable.
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Comprueba el token. Si la sesión lleva más de `idle` sin actividad
    /// del usuario, rota el token y devuelve [`AuthError::Expired`].
    ///
    /// Efectos laterales: en ese caso escribe el token nuevo en disco. Un
    /// `candidate` vacío o distinto siempre produce [`AuthError::Invalid`],
    /// sin revelar detalles del token vigente.
    pub fn verify(&self, candidate: &str) -> std::result::Result<(), AuthError> {
        let mut inner = self.lock();
        if candidate.is_empty() || candidate != inner.token {
            return Err(AuthError::Invalid);
        }
        // `is_zero` desactiva la caducidad por inactividad si se configuró 0.
        if !self.idle.is_zero() && inner.last_user.elapsed() > self.idle {
            let token = new_token().map_err(|_| AuthError::Expired)?;
            // Si falla la escritura se ignora a propósito: aun así rotamos en
            // memoria para invalidar la sesión caducada.
            let _ = write_token(&self.token_path, &token);
            inner.token = token;
            inner.last_user = Instant::now();
            return Err(AuthError::Expired);
        }
        Ok(())
    }

    /// Marca actividad explícita del usuario (no cuentan los refrescos pasivos).
    pub fn touch(&self) {
        let mut inner = self.lock();
        inner.last_user = Instant::now();
    }
}

/// Genera 32 bytes aleatorios de `/dev/urandom` y los representa en hex (64 caracteres).
/// Si no se puede leer `/dev/urandom`, usa dos UUID v4 como entropía de reserva.
fn new_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    // `and_then` encadena apertura y lectura: solo hay éxito si ambas funcionan.
    let from_urandom = fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !from_urandom {
        // `copy_from_slice` exige longitudes iguales; así se llenan los 32 bytes.
        bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    // Cada byte se formatea como dos dígitos hexadecimales y se concatenan.
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Escribe el token de forma atómica (tmp + rename) con permisos 0600.
///
/// Se escribe primero en un temporal y luego se renombra: el renombrado en el
/// mismo sistema de archivos es atómico, así el lector nunca ve un archivo a
/// medias. `mode(0o600)` restringe el acceso al propietario; `create`+
/// `truncate` crea o vacía el temporal antes de escribir. Devuelve error con
/// contexto si falla la apertura o el renombrado.
fn write_token(path: &Path, token: &str) -> Result<()> {
    use std::io::Write;

    let tmp = path.with_extension("token.tmp");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("escribiendo {}", tmp.display()))?;
    file.write_all(token.as_bytes())?;
    file.write_all(b"\n")?;
    let _ = file.sync_all();
    // Cerrar antes de renombrar deja el temporal completo en disco.
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("renombrando {}", path.display()))?;
    Ok(())
}

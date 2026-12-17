use anyhow::{Context, Result};
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    Invalid,
    Expired,
}

pub struct Auth {
    inner: Mutex<Inner>,
    idle: Duration,
    token_path: PathBuf,
}

struct Inner {
    token: String,
    last_user: Instant,
}

impl Auth {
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

    pub fn current_token(&self) -> String {
        self.lock().token.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        }
    }

    /// Comprueba el token. Si la sesión lleva más de `idle` sin actividad
    /// del usuario, la rota y devuelve `Expired`.
    pub fn verify(&self, candidate: &str) -> std::result::Result<(), AuthError> {
        let mut inner = self.lock();
        if candidate.is_empty() || candidate != inner.token {
            return Err(AuthError::Invalid);
        }
        if !self.idle.is_zero() && inner.last_user.elapsed() > self.idle {
            let token = new_token().map_err(|_| AuthError::Expired)?;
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

fn new_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    fs::File::open("/dev/urandom")
        .context("abriendo /dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes).context("leyendo entropía"))
        .or_else(|_| {
            let a = uuid::Uuid::new_v4();
            let b = uuid::Uuid::new_v4();
            let mut i = 0;
            for chunk in a.as_bytes().iter().chain(b.as_bytes().iter()) {
                if i < bytes.len() {
                    bytes[i] = *chunk;
                    i += 1;
                }
            }
            Ok::<(), anyhow::Error>(())
        })?;
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

fn write_token(path: &Path, token: &str) -> Result<()> {
    let tmp = path.with_extension("token.tmp");
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .with_context(|| format!("escribiendo {}", tmp.display()))?;
        f.write_all(token.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all().ok();
    }
    fs::rename(&tmp, path).with_context(|| format!("renombrando {}", path.display()))?;
    Ok(())
}

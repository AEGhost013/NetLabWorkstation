//! Servidor HTTP/WebSocket (Axum) en loopback: API REST, assets embebidos y
//! túneles WebSocket ↔ socket Unix.
//!
//! # Cómo funciona para quien empieza con Rust/Axum
//!
//! - [`run`] / [`run_until`] crean el router (`router`), abren un `TcpListener`
//!   en `127.0.0.1:<port>` y entregan cada conexión a Axum.
//! - Un **handler** es una función `async fn` asociada a una ruta. Axum le pasa
//!   automáticamente los **extractores** declarados en sus parámetros:
//!   `State(app)` (el estado compartido), `Path(...)` (segmentos `{id}` de la
//!   URL), `Query(...)` (parámetros `?clave=valor`) y `Json(...)` (cuerpo JSON).
//! - El estado compartido es `Arc<AppState>`: `Arc` es un contador de
//!   referencias atómico que permite compartir el mismo estado entre todas las
//!   peticiones concurrentes sin copiarlo. Dentro, `LabManager`, `Auth` y
//!   `PluginManager` protegen sus datos mutables con `Mutex`/`RwLock` (o
//!   equivalentes async) cuando hace falta.
//! - Los handlers suelen devolver `ApiResult<T>`, un alias de `Result<T,
//!   ApiError>`. El operador `?` propaga el error hacia arriba y, gracias a la
//!   implementación de `IntoResponse` de [`ApiError`], Axum lo convierte en una
//!   respuesta HTTP `{"error": "..."}` con estado 400 o 404.
//! - Los handlers que devuelven `Response` construyen a mano la respuesta
//!   (códigos de error concretos, descargas, upgrades a WebSocket, etc.).
//!
//! # Seguridad
//!
//! - Solo escucha en `127.0.0.1` y rechaza peticiones con cabecera `Host` que
//!   no sea loopback (mitiga DNS rebinding).
//! - Salvo `/api/health` y los assets públicos, toda ruta `/api/*` y `/ws/*`
//!   exige el token de sesión por `x-netlab-token` o `?token=`.
//! - Se bloquean `Origin`/`Sec-Fetch-Site` de otros orígenes (CSRF) y el
//!   terminal del host exige además `?confirm=host`.
//! - Las respuestas llevan CSP estricta (sin scripts inline), `nosniff`,
//!   `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` y `no-store`.
//! - Las mutaciones (`POST`/`PUT`/`DELETE`) renuevan la sesión; los `GET` de
//!   polling no cuentan como actividad del usuario.

use crate::assets;
use crate::auth::Auth;
use crate::manager::LabManager;
use crate::plugins::{JobContext, PluginManager};
use crate::protocol::*;
use crate::validate::{iso_upload_name, safe_component, valid_id, valid_vm_name};
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, Request as HttpRequest, State};
use axum::http::{header, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete as delete_route, get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Tiempo máximo de espera por defecto para las órdenes que el servidor envía
/// al supervisor de un laboratorio (crear nodos, VMs, bridges, etc.).
const ACTION_TIMEOUT: Duration = Duration::from_secs(20);

/// Estado global compartido por todos los handlers.
///
/// Axum guarda una copia de `Arc<AppState>` en el router y entrega un clon
/// barato (solo incrementa el contador de referencias) a cada petición. Los
/// campos internos ya son seguros para usarse desde varias tareas `async`.
struct AppState {
    /// Gestiona laboratorios, ajustes, ISOs y la comunicación con los supervisores.
    manager: Arc<LabManager>,
    /// Token de sesión y control de caducidad por inactividad.
    auth: Arc<Auth>,
    /// Descubrimiento, ejecución y cancelación de plugins de integración.
    plugins: Arc<PluginManager>,
}

/// Error de la API: se serializa como `{"error": "..."}` con estado 404 si el
/// mensaje indica «no encontrado» y 400 en el resto de casos.
pub struct ApiError(anyhow::Error);

/// Convierte cualquier `anyhow::Error` en [`ApiError`]. Es lo que permite usar
/// `?` dentro de los handlers sobre errores de otros módulos.
impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        Self(err)
    }
}

/// Convierte errores de serialización/deserialización JSON en [`ApiError`].
impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        Self(err.into())
    }
}

/// `IntoResponse` enseña a Axum a transformar un [`ApiError`] en una respuesta
/// HTTP. El contrato es simple: si el mensaje contiene «no encontrado» se
/// responde 404; en cualquier otro caso, 400.
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let message = self.0.to_string();
        let status = if message.contains("no encontrado") {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_REQUEST
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

/// Alias de resultado usado por los handlers de la API: `Ok(valor)` produce una
/// respuesta correcta y `Err(ApiError)` se convierte en el JSON de error.
type ApiResult<T> = Result<T, ApiError>;

/// Arranca el servidor HTTP en `127.0.0.1:<port>` y espera hasta recibir
/// Ctrl+C/SIGTERM. Antes de salir cancela las ejecuciones de plugins en curso.
pub async fn run(manager: Arc<LabManager>, auth: Arc<Auth>, port: u16) -> anyhow::Result<()> {
    run_until(manager, auth, port, shutdown_signal()).await
}

/// Igual que [`run`], pero el cierre ordenado lo dispara el futuro `shutdown`
/// (lo usa el frontend nativo para apagar el backend embebido al cerrar la
/// ventana). Cancela plugins al terminar y devuelve el error de Axum si lo hay.
pub async fn run_until<F>(
    manager: Arc<LabManager>,
    auth: Arc<Auth>,
    port: u16,
    shutdown: F,
) -> anyhow::Result<()>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let plugins = Arc::new(PluginManager::new(manager.home_path()));
    let state = Arc::new(AppState {
        manager,
        auth,
        // `Arc::clone` NO copia el manager de plugins: solo clona el puntero
        // para compartir la misma instancia entre el router y esta función.
        plugins: Arc::clone(&plugins),
    });

    let app = router(Arc::clone(&state));

    // Limitar el bind a 127.0.0.1 es la primera barrera de seguridad: la API
    // nunca queda accesible desde la red local.
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!();
    println!("  NetLab Workstation  ->  http://{addr}");
    println!("  Aislamiento: cada laboratorio vive en su propio netns");
    println!("  Detén con Ctrl+C");
    println!();

    // `axum::serve` devuelve un `Result`; `.with_graceful_shutdown(shutdown)`
    // deja de aceptar conexiones nuevas cuando el futuro `shutdown` termina y
    // espera a que las peticiones en curso acaben.
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    // Pase lo que pase con el servidor, cancelamos los plugins aún en marcha.
    plugins.shutdown_all();
    result?;
    Ok(())
}

/// Construye el router con todas las rutas y capas de seguridad.
///
/// Las capas (`.layer`) se aplican de fuera hacia dentro en el orden inverso de
/// declaración: `security_headers` envuelve a `auth_middleware`, que a su vez
/// envuelve a los handlers. Es decir, toda petición pasa primero por la
/// comprobación de `Host` y cabeceras, luego por token/CSRF y por último llega
/// al handler correspondiente.
fn router(state: Arc<AppState>) -> Router {
    // Las subidas de discos e ISOs pueden ser muy grandes: se desactiva el
    // límite global de 1 MiB solo en estas rutas. El streaming de la subida
    // aplica después su propio límite en bytes (64 GiB / 600 GiB).
    let disk_route = get(download_disk)
        .put(upload_disk)
        .layer(DefaultBodyLimit::disable());
    let iso_upload_route = post(upload_iso).layer(DefaultBodyLimit::disable());

    Router::new()
        .route("/", get(index_page))
        .route("/index.html", get(index_page))
        .route("/api/health", get(health))
        .route("/api/preflight", get(preflight))
        .route("/api/settings", get(get_settings).post(set_settings))
        .route("/api/isos", get(get_isos))
        .route("/api/isos/upload", iso_upload_route)
        .route("/api/plugins", get(list_plugins))
        .route("/api/plugins/jobs", get(list_plugin_jobs))
        .route("/api/plugins/jobs/{job_id}", get(get_plugin_job))
        .route("/api/plugins/jobs/{job_id}/cancel", post(cancel_plugin_job))
        .route("/api/plugins/{id}/run", post(run_plugin))
        .route("/api/labs", get(list_labs).post(create_lab))
        .route("/api/labs/import", post(import_lab))
        .route("/api/labs/{id}", delete_route(delete_lab))
        .route("/api/labs/{id}/state", get(lab_state))
        .route("/api/labs/{id}/export", get(export_lab))
        .route(
            "/api/labs/{id}/topology-snapshots",
            get(list_topology_snapshots).post(save_topology_snapshot),
        )
        .route(
            "/api/labs/{id}/topology-snapshots/{name}/restore",
            post(restore_topology_snapshot),
        )
        .route("/api/labs/{id}/uplink", post(create_uplink))
        .route("/api/labs/{id}/nodes", post(create_node))
        .route("/api/labs/{id}/nodes/{node}", delete_route(delete_node))
        .route("/api/labs/{id}/nodes/{node}/ports", post(add_node_port))
        .route(
            "/api/labs/{id}/nodes/{node}/ports/{port}",
            delete_route(delete_node_port),
        )
        .route("/api/labs/{id}/nodes/{node}/config", post(configure_router))
        .route("/api/labs/{id}/cables", post(connect_cable))
        .route(
            "/api/labs/{id}/cables/{cable}",
            delete_route(disconnect_cable),
        )
        .route("/api/labs/{id}/layout", post(set_layout))
        .route(
            "/api/labs/{id}/interfaces/{iface}/master",
            post(set_interface_master),
        )
        .route("/api/labs/{id}/bridges", post(add_bridge))
        .route("/api/labs/{id}/bridges/{name}", delete_route(delete_bridge))
        .route("/api/labs/{id}/links", post(add_link))
        .route("/api/labs/{id}/links/{name}", delete_route(delete_link))
        .route("/api/labs/{id}/vlans", post(add_vlan))
        .route("/api/labs/{id}/vms", post(add_vm))
        .route("/api/labs/{id}/vms/{name}", delete_route(delete_vm))
        .route("/api/labs/{id}/vms/{name}/start", post(start_vm))
        .route("/api/labs/{id}/vms/{name}/stop", post(stop_vm))
        .route("/api/labs/{id}/vms/{name}/attach", post(attach_vm))
        .route("/api/labs/{id}/vms/{name}/iso", post(set_vm_iso))
        .route("/api/labs/{id}/vms/{name}/serial", get(vm_serial))
        .route("/api/labs/{id}/vms/{name}/disk", disk_route)
        .route(
            "/api/labs/{id}/vms/{name}/snapshots",
            get(list_snapshots).post(create_snapshot),
        )
        .route(
            "/api/labs/{id}/vms/{name}/snapshots/{snap}/restore",
            post(restore_snapshot),
        )
        .route(
            "/api/labs/{id}/vms/{name}/snapshots/{snap}",
            delete_route(delete_snapshot),
        )
        .route("/ws/labs/{id}/shell", get(ws_lab_shell))
        .route("/ws/labs/{id}/routers/{name}/shell", get(ws_router_shell))
        .route("/ws/labs/{id}/vms/{name}/serial", get(ws_vm_serial))
        .route("/ws/labs/{id}/vms/{name}/vnc", get(ws_vm_vnc))
        .route("/ws/host/shell", get(ws_host_shell))
        // Cualquier ruta que no coincida con las anteriores intenta servirse
        // como asset embebido (JS, CSS, fuentes, etc.).
        .fallback(static_handler)
        // Límite por defecto de 1 MiB para los cuerpos JSON (las subidas de
        // disco/ISO lo desactivan ruta por ruta arriba).
        .layer(DefaultBodyLimit::max(1024 * 1024))
        // Middleware con acceso al estado compartido para validar token/CSRF.
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            auth_middleware,
        ))
        // Middleware que valida Host y añade CSP/cabeceras de seguridad.
        .layer(middleware::from_fn(security_headers))
        // Entrega el estado al router; los handlers lo reciben con `State(app)`.
        .with_state(state)
}

/// Espera a Ctrl+C o SIGTERM para iniciar el cierre ordenado.
async fn shutdown_signal() {
    // Ctrl+C o SIGTERM (systemctl stop): cierre ordenado de supervisores y QEMU.
    // `tokio::select!` espera a que el primero de los dos futuros termine; el
    // otro se cancela automáticamente.
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("instalando manejador de SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

/* ---------------- middleware: Host, token y cabeceras ---------------- */

/// `true` si `Host` identifica a loopback (con o sin puerto).
///
/// Se compara solo con nombres/IP de la propia máquina; si un navegador llega
/// con otro `Host` (por ejemplo un dominio que apunta a 127.0.0.1) se rechaza
/// para evitar ataques de DNS rebinding.
fn host_allowed(host: &str) -> bool {
    let host = host.trim();
    host == "127.0.0.1"
        || host.starts_with("127.0.0.1:")
        || host == "localhost"
        || host.starts_with("localhost:")
        || host == "[::1]"
        || host.starts_with("[::1]:")
}

/// `true` si el origen es loopback con esquema http(s) o ws(s).
///
/// Se usa como defensa CSRF: un `Origin` de otra web (aunque sea `https://...`
/// legítimo) no puede invocar la API local.
fn origin_allowed(origin: &str) -> bool {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .or_else(|| origin.strip_prefix("ws://"))
        .or_else(|| origin.strip_prefix("wss://"));
    match rest {
        Some(host) => host_allowed(host.trim_end_matches('/')),
        None => false,
    }
}

/// Extrae el valor (sin decodificar) de un parámetro de la query string.
///
/// Devuelve `None` si el parámetro no está; un parámetro sin `=` se interpreta
/// con valor vacío. No usa un parser de URL completo porque solo necesitamos
/// leer `token` y `confirm` de peticiones generadas por nuestra propia UI.
fn query_param(uri: &axum::http::Uri, key: &str) -> Option<String> {
    let query = uri.query()?;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            return Some(v.to_string());
        }
    }
    None
}

/// Middleware de autenticación y CSRF para `/api/*` (salvo `/api/health`) y `/ws/*`.
///
/// Un middleware en Axum recibe la petición (`req`), puede inspeccionarla o
/// cortarla devolviendo una `Response` de error, o dejarla pasar llamando a
/// `next.run(req).await`. Aquí se comprueban, en orden:
/// 1. `Origin`/`Sec-Fetch-Site` (anti-CSRF).
/// 2. Token de sesión (`x-netlab-token` o `?token=`).
/// 3. Renovación de sesión solo en métodos mutantes.
/// 4. Confirmación explícita para el shell del host.
///
/// Errores: 401 si falta o caduca el token, 403 si el origen no es válido,
/// la petición es cross-site o falta `?confirm=host`.
async fn auth_middleware(
    State(app): State<Arc<AppState>>,
    req: HttpRequest,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();
    let protected =
        (path.starts_with("/api/") && path != "/api/health") || path.starts_with("/ws/");
    // Rutas públicas (assets y health): pasan sin token, pero ya pasaron por
    // `security_headers` para validar Host y añadir CSP.
    if !protected {
        return next.run(req).await;
    }

    // CSRF: si el navegador envía Origin, debe ser loopback (nuestra UI).
    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if !origin_allowed(origin) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "origen no permitido" })),
            )
                .into_response();
        }
    }
    // `Sec-Fetch-Site` lo envían los navegadores modernos y delata peticiones
    // iniciadas desde otra web, aunque no manden `Origin`.
    if let Some(site) = req
        .headers()
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
    {
        if site != "same-origin" && site != "none" {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "petición cross-site bloqueada" })),
            )
                .into_response();
        }
    }

    // El token puede viajar en cabecera (API normal) o en la query string
    // (WebSockets, porque el navegador no permite cabeceras personalizadas).
    let token = req
        .headers()
        .get("x-netlab-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| query_param(req.uri(), "token"));
    let token = token.unwrap_or_default();
    if let Err(err) = app.auth.verify(&token) {
        let expired = err == crate::auth::AuthError::Expired;
        let message = if expired {
            "sesión expirada por inactividad; recarga la página"
        } else {
            "token de sesión inválido"
        };
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": message, "code": if expired { "expired" } else { "invalid" } })),
        )
            .into_response();
    }

    // La actividad explícita del usuario renueva la sesión; el polling no.
    let method = req.method().clone();
    let touch = method != Method::GET && method != Method::HEAD && method != Method::OPTIONS;
    if touch {
        app.auth.touch();
    }

    // El terminal del host exige confirmación explícita además del token.
    if path == "/ws/host/shell" && query_param(req.uri(), "confirm").as_deref() != Some("host") {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "el terminal del host requiere confirmación explícita" })),
        )
            .into_response();
    }

    // Todo comprobado: continuar hacia el handler.
    next.run(req).await
}

/// Valida el `Host` y añade las cabeceras de seguridad a todas las respuestas.
///
/// Se ejecuta para cualquier ruta (incluidas las públicas). El orden importa:
/// primero se rechaza un `Host` no loopback con 403 y, si pasa, se deja que el
/// resto de la pila genere la respuesta y se le insertan las cabeceras.
async fn security_headers(request: HttpRequest, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !host_allowed(host) {
        return (StatusCode::FORBIDDEN, "Host no permitido").into_response();
    }

    // Se obtiene la respuesta del resto de la cadena y se le añaden cabeceras
    // antes de devolverla al cliente.
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // CSP: solo scripts del propio servidor (sin inline), sin incrustar la app
    // en iframes (`frame-ancestors 'none'`) y WebSockets limitados a loopback.
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ws://127.0.0.1:* ws://localhost:*; font-src 'self' data:; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    // Evita que el navegador adivine tipos MIME distintos del declarado.
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Prohíbe mostrar la respuesta dentro de un frame/iframe.
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    // No filtrar la URL (que puede llevar el token) como referer.
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    // Respuestas nunca cacheables: pueden contener estado sensible o tokens.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/* ---------------- páginas y estáticos ---------------- */

/// Sirve `index.html` inyectando el token de sesión vigente en `__NETLAB_TOKEN__`.
///
/// `GET /` y `GET /index.html`. Es pública (no exige token) porque es la página
/// que entrega el token a la UI; el HTML resultante nunca debe cachearse.
async fn index_page(State(app): State<Arc<AppState>>) -> Response {
    // `let ... else` es azúcar para un `match` que devuelve un error si el
    // patrón no coincide: aquí, si el asset no está embebido, 404.
    let Some(file) = assets::get("index.html") else {
        return (StatusCode::NOT_FOUND, "index.html no embebido").into_response();
    };
    // Se reemplaza el marcador por el token real en cada petición: así el token
    // nunca queda grabado en el binario ni en un archivo estático.
    let html =
        String::from_utf8_lossy(&file.data).replace("__NETLAB_TOKEN__", &app.auth.current_token());
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response()
}

/// Sirve el asset embebido correspondiente a la ruta (fallback de `/`).
/// Rechaza rutas con `..` o vacías para no salir de `assets/`.
///
/// `GET /<ruta>` para cualquier asset no mapeado a un handler de API (JS, CSS,
/// imágenes, librerías vendorizadas). Los assets se consultan en el binario
/// (`assets::get`), no en el disco, por lo que no hay traversal real, pero se
/// mantiene la comprobación como defensa en profundidad.
async fn static_handler(uri: axum::http::Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    if raw.is_empty() || raw == "index.html" || raw.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match assets::get(raw) {
        Some(file) => {
            let mut response = Response::new(file.data.to_vec().into());
            // Si el MIME no se puede convertir a cabecera válida, se usa un tipo
            // binario genérico en lugar de fallar la respuesta.
            let content_type = HeaderValue::from_str(&assets::mime(raw))
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
            response
                .headers_mut()
                .insert(header::CONTENT_TYPE, content_type);
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        None => (StatusCode::NOT_FOUND, "no encontrado").into_response(),
    }
}

/* ---------------- sistema / ajustes / ISOs ---------------- */

/// `GET /api/health`: comprobación pública de que el servidor responde.
/// No exige token y devuelve `ok` y la versión del paquete.
async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

/// `GET /api/preflight`: ejecuta las comprobaciones del entorno (unshare, KVM,
/// módulos, QEMU...) y devuelve la lista y si todos los requisitos obligatorios
/// están satisfechos.
///
/// `spawn_blocking` mueve el trabajo síncrono (lento y bloqueante) a un hilo
/// dedicado para no bloquear el runtime async de Tokio; si la tarea falla se
/// devuelve una lista vacía.
async fn preflight() -> Json<Value> {
    let checks = tokio::task::spawn_blocking(crate::preflight::run_checks)
        .await
        .unwrap_or_default();
    Json(json!({
        "checks": checks,
        "all_required_ok": crate::preflight::all_required_ok(&checks),
    }))
}

/// `GET /api/settings`: devuelve el directorio de ISOs configurado y cuántas
/// ISOs recientes hay. Requiere token (lo valida el middleware).
async fn get_settings(State(app): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let s = app.manager.settings().await;
    Ok(Json(json!({
        "iso_dir": s.iso_dir,
        "ui_accent": s.ui_accent,
        "recent_count": s.recent_isos.len(),
    })))
}

/// Deserializa un campo opcional distinguiendo «ausente» (`None`) de `null`
/// (`Some(None)`), necesario para no borrar `iso_dir` cuando solo se envía
/// `ui_accent` en el mismo cuerpo JSON.
fn deserialize_present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

/// Cuerpo JSON de `POST /api/settings`.
#[derive(Deserialize)]
struct SettingsBody {
    /// Nuevo directorio de ISOs: ausente no cambia nada, `null` lo limpia.
    #[serde(default, deserialize_with = "deserialize_present")]
    iso_dir: Option<Option<String>>,
    /// Nuevo acento visual del frontend nativo (`neutral`, `blue`, …).
    #[serde(default)]
    ui_accent: Option<String>,
}

/// `POST /api/settings`: cambia el directorio de ISOs y/o el acento visual.
/// Mutación: renueva la sesión y delega validación/escritura en `LabManager`.
/// Errores: 400 si el directorio o el acento no son válidos; 404 si no se
/// encuentra.
async fn set_settings(
    State(app): State<Arc<AppState>>,
    Json(body): Json<SettingsBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let mut s = app.manager.settings().await;
    if let Some(iso_dir) = body.iso_dir {
        s = app.manager.set_iso_dir(iso_dir).await?;
    }
    if let Some(accent) = body.ui_accent {
        s = app.manager.set_ui_accent(Some(accent)).await?;
    }
    Ok(Json(json!({
        "iso_dir": s.iso_dir,
        "ui_accent": s.ui_accent,
    })))
}

/// `GET /api/isos`: lista las ISOs/imágenes disponibles en el directorio
/// configurado. La serialización a JSON puede fallar y se propaga con `?`.
async fn get_isos(State(app): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let listing = app.manager.iso_listing().await;
    Ok(Json(serde_json::to_value(listing)?))
}

/// Límite de tamaño por subida de ISO/imagen (64 GiB), aplicado mientras se
/// escribe a disco. La extensión permitida se valida en `iso_upload_name`.
const ISO_UPLOAD_MAX: u64 = 64 * 1024 * 1024 * 1024;

/// Query string de `POST /api/isos/upload`.
#[derive(Deserialize)]
struct IsoUploadQuery {
    /// Nombre del archivo destino (validado por `iso_upload_name`).
    name: String,
    /// Si es `true`, reemplaza un archivo existente; por defecto falla.
    #[serde(default)]
    overwrite: bool,
}

/// Sube una ISO o imagen qcow2 al directorio de ISOs configurado.
/// `POST /api/isos/upload?name=<archivo>[&overwrite=true]` con el contenido
/// binario como cuerpo. Se escribe en un temporal `.upload` y se renombra al
/// terminar; los `.qcow2` deben empezar por la firma QFI\xfb.
/// Requiere token; si el archivo ya existe hace falta `overwrite=true` y si algo
/// falla a mitad se elimina el temporal. Límite: [`ISO_UPLOAD_MAX`].
async fn upload_iso(
    State(app): State<Arc<AppState>>,
    Query(query): Query<IsoUploadQuery>,
    body: Body,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let name = iso_upload_name(&query.name)?;
    let dir = app.manager.ensure_iso_dir().await?;
    let target = dir.join(&name);
    if target.exists() && !query.overwrite {
        return Err(anyhow::anyhow!(
            "ya existe {name} en el directorio de ISOs (usa overwrite para reemplazarla)"
        )
        .into());
    }
    let is_qcow2 = name.to_ascii_lowercase().ends_with(".qcow2");
    let tmp = dir.join(format!(".{name}.upload"));
    let _ = tokio::fs::remove_file(&tmp).await;
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| anyhow::anyhow!("creando temporal en {}: {e}", dir.display()))?;
    // Streaming: el cuerpo no se carga entero en memoria; se lee por trozos
    // (`chunk`) y cada trozo se escribe en el archivo temporal conforme llega.
    let mut stream = body.into_data_stream();
    let mut total: u64 = 0;
    let mut header = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("subiendo imagen: {e}"))?;
        // Guardar los 4 primeros bytes para comprobar la firma QFI\xfb si es .qcow2.
        if header.len() < 4 {
            let need = (4 - header.len()).min(chunk.len());
            header.extend_from_slice(&chunk[..need]);
        }
        total += chunk.len() as u64;
        if total > ISO_UPLOAD_MAX {
            // Cerrar y borrar el temporal para no dejar basura a medias.
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("la imagen supera el máximo permitido (64 GiB)").into());
        }
        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("escribiendo imagen: {e}").into());
        }
    }
    file.flush().await.ok();
    // Cerrar el archivo antes de renombrarlo (especialmente en otros SO).
    drop(file);
    if is_qcow2 && header != b"QFI\xfb" {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("el archivo no es una imagen qcow2 válida").into());
    }
    // Renombrar al destino final es atómico: si falla, no queda un archivo
    // parcial con el nombre definitivo.
    if let Err(e) = tokio::fs::rename(&tmp, &target).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("guardando {name}: {e}").into());
    }
    Ok(Json(json!({
        "name": name,
        "path": target.to_string_lossy(),
        "size": total,
    })))
}

/* ---------------- plugins de integración ---------------- */

/// `GET /api/plugins`: lista los plugins descubiertos y los directorios
/// registrados donde se buscan.
async fn list_plugins(State(app): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "plugins": app.plugins.list(),
        "dirs": app.plugins.dirs(),
    }))
}

/// Objetivo opcional de una ejecución de plugin (`lab`, `interface`, `bridge`
/// o `vm`). Si falta, se asume el laboratorio completo.
#[derive(Deserialize)]
struct PluginTargetBody {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// Valida el objetivo de una ejecución de plugin contra el estado real del
/// laboratorio y devuelve `(kind, name)` normalizados (`lab` siempre sin nombre).
fn resolve_plugin_target(
    target: Option<&PluginTargetBody>,
    state: &LabState,
) -> ApiResult<(String, String)> {
    let kind = target.and_then(|t| t.kind.as_deref()).unwrap_or("lab");
    let name = target.and_then(|t| t.name.clone()).unwrap_or_default();
    let missing = |what: &str| -> ApiError {
        anyhow::anyhow!("{what} «{name}» no existe en este laboratorio").into()
    };
    match kind {
        "lab" => Ok(("lab".to_string(), String::new())),
        "interface" => {
            if !state.interfaces.iter().any(|i| i.name == name) {
                return Err(missing("la interfaz"));
            }
            Ok(("interface".to_string(), name))
        }
        "bridge" => {
            if !state.bridges.iter().any(|b| b.name == name) {
                return Err(missing("el bridge"));
            }
            Ok(("bridge".to_string(), name))
        }
        "vm" => {
            if !state.vms.iter().any(|v| v.name == name) {
                return Err(missing("la VM"));
            }
            Ok(("vm".to_string(), name))
        }
        other => Err(anyhow::anyhow!("tipo de objetivo inválido: «{other}»").into()),
    }
}

/// Cuerpo JSON de `POST /api/plugins/{id}/run`.
#[derive(Deserialize)]
struct RunPluginBody {
    /// Acción declarada en el manifiesto del plugin.
    action: String,
    /// Laboratorio sobre el que se ejecuta.
    lab_id: String,
    /// Objetivo concreto dentro del laboratorio; por defecto, el lab entero.
    #[serde(default)]
    target: Option<PluginTargetBody>,
}

/// Etiqueta legible del objetivo para la auditoría del laboratorio.
fn target_label(kind: &str, name: &str) -> String {
    if kind == "lab" {
        "laboratorio completo".to_string()
    } else {
        format!("{kind} {name}")
    }
}

/// `POST /api/plugins/{id}/run`: lanza una acción de plugin contra un
/// laboratorio, valida el objetivo y registra la ejecución en la auditoría del
/// laboratorio. Mutación: renueva la sesión.
///
/// Efectos: arranca un job en `PluginManager` (proceso/plugin fuera del netns)
/// y envía al supervisor un `Request::Record` de auditoría (si falla el
/// registro no se aborta la ejecución).
/// Errores: 400 si `lab_id`/plugin/target no son válidos; 404 si el lab no existe.
async fn run_plugin(
    State(app): State<Arc<AppState>>,
    Path(plugin_id): Path<String>,
    Json(body): Json<RunPluginBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab_id)?;
    if plugin_id.is_empty() || plugin_id.len() > 64 {
        return Err(anyhow::anyhow!("id de plugin inválido").into());
    }

    // El estado real del lab (interfaces, bridges, VMs) se usa para validar que
    // el objetivo existe antes de arrancar el plugin.
    let runtime = app.manager.lab_runtime(&body.lab_id).await?;
    let state = app.manager.state(&body.lab_id).await?;

    let (target_kind, target_name) = resolve_plugin_target(body.target.as_ref(), &state)?;

    // Contexto que recibirá el plugin por stdin/entorno.
    let ctx = JobContext {
        lab_id: runtime.id.clone(),
        lab_name: runtime.name.clone(),
        lab_dir: runtime.dir.clone(),
        supervisor_pid: runtime.supervisor_pid,
        state,
    };
    let job = app
        .plugins
        .start_job(&plugin_id, &body.action, &target_kind, &target_name, &ctx)?;
    // Registro de auditoría best-effort: si el supervisor no responde a tiempo
    // (`let _ = ...` descarta el error) no se revierte la ejecución ya lanzada.
    let _ = app
        .manager
        .request(
            &body.lab_id,
            Request::Record {
                action: format!("plugin:{}/{}", plugin_id, body.action),
                ok: true,
                detail: target_label(&target_kind, &target_name),
            },
            Duration::from_secs(3),
        )
        .await;
    Ok(Json(serde_json::to_value(job)?))
}

/// Query string de `GET /api/plugins/jobs` (`?lab_id=` opcional).
#[derive(Deserialize)]
struct PluginJobsQuery {
    lab_id: Option<String>,
}

/// `GET /api/plugins/jobs`: lista las ejecuciones de plugins, opcionalmente
/// filtradas por `lab_id`. Valida el id si viene y devuelve 400 si no es válido.
async fn list_plugin_jobs(
    State(app): State<Arc<AppState>>,
    Query(query): Query<PluginJobsQuery>,
) -> ApiResult<Json<Value>> {
    if let Some(id) = query.lab_id.as_deref() {
        require_id(id)?;
    }
    let jobs = app.plugins.list_jobs(query.lab_id.as_deref());
    Ok(Json(json!({ "jobs": jobs })))
}

/// Valida que el id de ejecución solo tenga caracteres alfanuméricos.
fn require_job_id(job_id: &str) -> Result<(), ApiError> {
    if !valid_id(job_id) {
        return Err(anyhow::anyhow!("id de ejecución inválido").into());
    }
    Ok(())
}

/// `GET /api/plugins/jobs/{job_id}`: consulta el estado/resultado de una
/// ejecución. 400 si el id es inválido; 404 si no existe (`ok_or_else` con `?`
/// convierte el `None` en `ApiError`).
async fn get_plugin_job(
    State(app): State<Arc<AppState>>,
    Path(job_id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_job_id(&job_id)?;
    let job = app
        .plugins
        .get_job(&job_id)
        .ok_or_else(|| anyhow::anyhow!("ejecución no encontrada"))?;
    Ok(Json(serde_json::to_value(job)?))
}

/// `POST /api/plugins/jobs/{job_id}/cancel`: solicita cancelar una ejecución.
/// Mutación: renueva la sesión. 400 si el id no es válido; propaga el error del
/// gestor si la ejecución no existe o ya terminó.
async fn cancel_plugin_job(
    State(app): State<Arc<AppState>>,
    Path(job_id): Path<String>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_job_id(&job_id)?;
    let job = app.plugins.cancel_job(&job_id)?;
    Ok(Json(serde_json::to_value(job)?))
}

/* ---------------- laboratorios ---------------- */

/// `GET /api/labs`: devuelve el resumen de todos los laboratorios guardados.
async fn list_labs(State(app): State<Arc<AppState>>) -> Json<Vec<LabSummary>> {
    Json(app.manager.list().await)
}

/// Cuerpo JSON de `POST /api/labs`.
#[derive(Deserialize)]
struct CreateLabBody {
    /// Nombre visible del nuevo laboratorio.
    name: String,
}

/// `POST /api/labs`: crea un laboratorio nuevo (su supervisor aún no arranca
/// hasta que se realizan acciones sobre él). Mutación: renueva la sesión.
/// Errores: 400 si el nombre es inválido o el lab ya existe.
async fn create_lab(
    State(app): State<Arc<AppState>>,
    Json(body): Json<CreateLabBody>,
) -> ApiResult<Json<LabSummary>> {
    app.auth.touch();
    Ok(Json(app.manager.create(&body.name).await?))
}

/// `DELETE /api/labs/{id}`: detiene y elimina un laboratorio del disco.
/// Mutación: renueva la sesión. Antes de borrar el estado cancela los plugins
/// que estuvieran ejecutándose sobre ese lab para que no queden procesos vivos.
/// Errores: 400 si el id no es válido; 404 si el lab no existe.
async fn delete_lab(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    app.plugins.cancel_lab(&id);
    app.manager.delete(&id).await?;
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/labs/{id}/state`: devuelve el estado actual del lab (interfaces,
/// bridges, VMs, nodos lógicos, etc.). Solo lectura; no renueva la sesión.
async fn lab_state(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<LabState>> {
    require_id(&id)?;
    Ok(Json(app.manager.state(&id).await?))
}

/// `GET /api/labs/{id}/export`: descarga la configuración del laboratorio como
/// JSON formateado con `Content-Disposition: attachment`. Renueva la sesión
/// (es una acción explícita del usuario). Errores: 400/404 según el id o lab.
async fn export_lab(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    app.auth.touch();
    require_id(&id)?;
    let value = app.manager.export_lab(&id).await?;
    let body = serde_json::to_vec_pretty(&value)?;
    // Se construye la respuesta a mano porque no es JSON plano: se añade la
    // cabecera de descarga para que el navegador guarde el archivo.
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"netlab-{id}.json\""),
            ),
        ],
        body,
    )
        .into_response())
}

/// Cuerpo JSON de `POST /api/labs/import`.
#[derive(Deserialize)]
struct ImportBody {
    /// Nombre opcional para el lab importado; si falta o está vacío se usa uno
    /// genérico.
    name: Option<String>,
    /// Configuración exportada previamente.
    config: LabConfig,
}

/// `POST /api/labs/import`: crea un laboratorio a partir de una configuración
/// importada. Mutación: renueva la sesión. Devuelve el resumen y los avisos de
/// elementos que no se pudieron recrear.
async fn import_lab(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    // `filter` + `unwrap_or_else`: si el nombre existe pero es solo espacios,
    // se descarta y se aplica el valor por defecto.
    let name = body
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Laboratorio importado".to_string());
    let (summary, warnings) = app.manager.create_from_config(&name, &body.config).await?;
    Ok(Json(json!({
        "lab": summary,
        "warnings": warnings,
    })))
}

/// Valida el id de laboratorio recibido por la API (alfanumérico, máx. 64).
fn require_id(id: &str) -> Result<(), ApiError> {
    if !valid_id(id) {
        return Err(anyhow::anyhow!("id de laboratorio inválido").into());
    }
    Ok(())
}

/* ---------------- instantáneas de topología y uplink ---------------- */

/// `GET /api/labs/{id}/topology-snapshots`: lista las instantáneas guardadas
/// de la topología del lab. Primero comprueba que el lab existe (`lab_dir`).
async fn list_topology_snapshots(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let _ = app.manager.lab_dir(&id).await?;
    let snaps = app.manager.list_topology(&id).await;
    Ok(Json(json!({ "snapshots": snaps })))
}

/// Cuerpo JSON para guardar una instantánea de topología.
#[derive(Deserialize)]
struct TopologySnapBody {
    /// Nombre de la instantánea (se valida en el manager).
    name: String,
}

/// `POST /api/labs/{id}/topology-snapshots`: guarda una instantánea con nombre
/// de la topología actual. Mutación: renueva la sesión.
async fn save_topology_snapshot(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<TopologySnapBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    let snap = app.manager.save_topology(&id, &body.name).await?;
    Ok(Json(serde_json::to_value(snap)?))
}

/// `POST /api/labs/{id}/topology-snapshots/{name}/restore`: restaura una
/// instantánea de topología. Mutación: renueva la sesión. Devuelve el resumen
/// del lab y avisos de la restauración.
async fn restore_topology_snapshot(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    let (summary, warnings) = app.manager.restore_topology(&id, &name).await?;
    Ok(Json(json!({ "lab": summary, "warnings": warnings })))
}

/// Cuerpo JSON de `POST /api/labs/{id}/uplink`.
#[derive(Deserialize)]
struct UplinkBody {
    /// Activa NAT en modo L3 (`false` por defecto).
    #[serde(default)]
    nat: bool,
    /// Interfaz del host que se usará como salida; si falta se elige una.
    host_if: Option<String>,
    /// Modo L2 (por defecto se conserva el flujo L3 histórico).
    #[serde(default)]
    l2: bool,
}

/// `POST /api/labs/{id}/uplink`: configura el uplink autorizado del lab (L3 con
/// NAT opcional o L2). Requiere autorización explícita del usuario en la UI.
/// Mutación: renueva la sesión y registra el resultado (éxito o error) en la
/// auditoría del lab mediante `Request::Record`.
/// Efectos: invoca el helper root `uplink-helper` a través del manager.
async fn create_uplink(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<UplinkBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    let nat = body.nat;
    // Tanto el éxito como el fallo del uplink se anotan en la auditoría del
    // laboratorio antes de responder al cliente. El `Request::Record` es
    // best-effort: si el supervisor no contesta en 4 s, se ignora su error.
    match app.manager.uplink(&id, nat, body.host_if, body.l2).await {
        Ok(detail) => {
            let _ = app
                .manager
                .request(
                    &id,
                    Request::Record {
                        action: "uplink".into(),
                        ok: true,
                        detail: detail.clone(),
                    },
                    Duration::from_secs(4),
                )
                .await;
            Ok(Json(json!({ "ok": true, "detail": detail })))
        }
        Err(err) => {
            let _ = app
                .manager
                .request(
                    &id,
                    Request::Record {
                        action: "uplink".into(),
                        ok: false,
                        detail: err.to_string(),
                    },
                    Duration::from_secs(4),
                )
                .await;
            // `.into()` convierte `anyhow::Error` en `ApiError` para `ApiResult`.
            Err(err.into())
        }
    }
}

/* ---------------- topología lógica, cables y routers ---------------- */

/// `POST /api/labs/{id}/nodes`: crea un nodo lógico (host/router) en la
/// topología. Envía la orden al supervisor RPC del lab con [`ACTION_TIMEOUT`].
/// Errores: 400 si el id o la petición no son válidos.
async fn create_node(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(spec): Json<NodeCreateRequest>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::CreateNode { spec }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/nodes/{node}`: elimina un nodo lógico.
async fn delete_node(
    State(app): State<Arc<AppState>>,
    Path((id, node)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::DeleteNode { id: node }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// `POST /api/labs/{id}/nodes/{node}/ports`: añade un puerto al nodo.
async fn add_node_port(
    State(app): State<Arc<AppState>>,
    Path((id, node)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::AddNodePort { node }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/nodes/{node}/ports/{port}`: elimina un puerto del
/// nodo. El `Path` extrae los tres segmentos de la URL en una tupla.
async fn delete_node_port(
    State(app): State<Arc<AppState>>,
    Path((id, node, port)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::DelNodePort { node, port }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/nodes/{node}/config`.
#[derive(Deserialize)]
struct RouterConfigBody {
    /// Configuración del router netns.
    config: RouterConfig,
    /// Puertos adicionales del router; si falta, lista vacía.
    #[serde(default)]
    ports: Vec<RouterPortConfig>,
}

/// `POST /api/labs/{id}/nodes/{node}/config`: configura un router netns
/// (direccionamiento, puertos, etc.) a través del supervisor del lab.
async fn configure_router(
    State(app): State<Arc<AppState>>,
    Path((id, node)): Path<(String, String)>,
    Json(body): Json<RouterConfigBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::ConfigureRouter {
                name: node,
                config: body.config,
                ports: body.ports,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/cables` (dos extremos del cable).
#[derive(Deserialize)]
struct CableBody {
    a: CableEndpoint,
    b: CableEndpoint,
}

/// `POST /api/labs/{id}/cables`: conecta dos puertos con un cable lógico.
async fn connect_cable(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<CableBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::ConnectCable {
                a: body.a,
                b: body.b,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/cables/{cable}`: desconecta un cable lógico.
async fn disconnect_cable(
    State(app): State<Arc<AppState>>,
    Path((id, cable)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::DisconnectCable { id: cable }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/layout` (posiciones de nodos por vista).
#[derive(Deserialize)]
struct LayoutBody {
    /// Vista de la topología (`logical`, `physical`, etc.).
    view: String,
    /// Posiciones por id de nodo.
    positions: HashMap<String, Position>,
}

/// `POST /api/labs/{id}/layout`: guarda las posiciones de los nodos en una
/// vista. Usa 10 s de timeout porque puede mover muchos elementos.
async fn set_layout(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<LayoutBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetPositions {
                view: body.view,
                positions: body.positions,
            },
            Duration::from_secs(10),
        )
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/interfaces/{iface}/master`.
#[derive(Deserialize)]
struct MasterBody {
    /// Bridge maestro (`None` quita el maestro actual).
    master: Option<String>,
}

/// `POST /api/labs/{id}/interfaces/{iface}/master`: asigna o quita el bridge
/// maestro de una interfaz del laboratorio.
async fn set_interface_master(
    State(app): State<Arc<AppState>>,
    Path((id, iface)): Path<(String, String)>,
    Json(body): Json<MasterBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetMaster {
                iface,
                master: body.master,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/* ---------------- bridges, veth, VLANs ---------------- */

/// Cuerpo JSON genérico `{ "name": "..." }` usado en varias rutas.
#[derive(Deserialize)]
struct NameBody {
    name: String,
}

/// `POST /api/labs/{id}/bridges`: crea un bridge Linux dentro del netns del lab.
async fn add_bridge(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<NameBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::AddBridge { name: body.name }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/bridges/{name}`: elimina un bridge del laboratorio.
async fn delete_bridge(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::DelBridge { name }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/links` (par veth `name`/`peer`).
#[derive(Deserialize)]
struct LinkBody {
    name: String,
    peer: String,
}

/// `POST /api/labs/{id}/links`: crea un enlace veth en el netns del lab.
async fn add_link(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<LinkBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::AddVeth {
                name: body.name,
                peer: body.peer,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/links/{name}`: elimina un enlace veth del lab.
async fn delete_link(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::DelLink { name }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/vlans`.
#[derive(Deserialize)]
struct VlanBody {
    /// Interfaz padre sobre la que se crea la VLAN.
    parent: String,
    /// VLAN id 802.1Q (1–4094).
    id: u16,
    /// Nombre opcional de la interfaz VLAN.
    name: Option<String>,
}

/// `POST /api/labs/{id}/vlans`: crea una subinterfaz VLAN 802.1Q.
async fn add_vlan(
    State(app): State<Arc<AppState>>,
    Path(lab): Path<String>,
    Json(body): Json<VlanBody>,
) -> ApiResult<Json<Value>> {
    require_id(&lab)?;
    let value = app
        .manager
        .request(
            &lab,
            Request::AddVlan {
                parent: body.parent,
                id: body.id,
                name: body.name,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/* ---------------- VMs ---------------- */

/// `POST /api/labs/{id}/vms`: añade una VM al lab. Tras crearla, si tiene ISO,
/// la recuerda en la lista de ISOs recientes. El `iso` se clona antes de mover
/// `spec` a la petición para poder usarlo después.
async fn add_vm(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(spec): Json<VmSpec>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let iso = spec.iso.clone();
    let value = app
        .manager
        .request(
            &id,
            Request::AddVm {
                spec,
                reuse_disk: false,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    if let Some(iso) = iso.filter(|s| !s.trim().is_empty()) {
        if let Some(path) = value.get("iso").and_then(|v| v.as_str()) {
            app.manager.remember_iso(path).await;
        } else {
            app.manager.remember_iso(&iso).await;
        }
    }
    Ok(Json(value))
}

/// `POST /api/labs/{id}/vms/{name}/start`: arranca una VM (lanza QEMU/KVM).
async fn start_vm(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::StartVm { name }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON opcional de `POST /api/labs/{id}/vms/{name}/stop`.
#[derive(Deserialize, Default)]
struct StopBody {
    /// `true` fuerza la parada (kill) en vez de un apagado ordenado.
    #[serde(default)]
    force: bool,
}

/// `POST /api/labs/{id}/vms/{name}/stop`: detiene una VM; `force` fuerza el kill.
async fn stop_vm(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<StopBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::StopVm {
                name,
                force: body.force,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/vms/{name}/attach`.
#[derive(Deserialize)]
struct AttachBody {
    /// Bridge al que se conecta la interfaz de la VM.
    bridge: String,
    /// Índice de NIC (por defecto 0).
    #[serde(default)]
    nic: usize,
}

/// `POST /api/labs/{id}/vms/{name}/attach`: conecta una NIC de la VM a un bridge.
async fn attach_vm(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<AttachBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::AttachVm {
                name,
                bridge: body.bridge,
                nic: body.nic,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/vms/{name}/iso` (`iso: null` lo quita).
#[derive(Deserialize)]
struct IsoBody {
    iso: Option<String>,
}

/// `POST /api/labs/{id}/vms/{name}/iso`: cambia o quita la ISO de una VM.
/// Si se asigna una ISO no vacía, la recuerda como reciente.
async fn set_vm_iso(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<IsoBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let iso = body.iso.clone();
    let value = app
        .manager
        .request(
            &id,
            Request::SetVmIso {
                name,
                iso: body.iso,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    if iso
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
    {
        if let Some(path) = value.get("iso").and_then(|v| v.as_str()) {
            app.manager.remember_iso(path).await;
        }
    }
    Ok(Json(value))
}

/// Query string de `DELETE /api/labs/{id}/vms/{name}`.
#[derive(Deserialize)]
struct DeleteVmQuery {
    /// Si es `true`, conserva el disco qcow2 al borrar la VM.
    keep_disk: Option<bool>,
}

/// `DELETE /api/labs/{id}/vms/{name}`: elimina una VM; por defecto borra su
/// disco salvo `?keep_disk=true`. Errores si la VM está arrancada o no existe.
async fn delete_vm(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Query(query): Query<DeleteVmQuery>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::DelVm {
                name,
                keep_disk: query.keep_disk.unwrap_or(false),
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

/// Query string de `GET /api/labs/{id}/vms/{name}/serial`.
#[derive(Deserialize)]
struct SerialQuery {
    /// Número de bytes finales del buffer serial a devolver.
    tail: Option<usize>,
}

/// `GET /api/labs/{id}/vms/{name}/serial`: devuelve las últimas líneas de la
/// consola serial como `text/plain`. `tail` se limita a un rango seguro
/// (1 024–200 000) para no volcar una salida enorme.
async fn vm_serial(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Query(query): Query<SerialQuery>,
) -> ApiResult<Response> {
    require_id(&id)?;
    let max = query.tail.unwrap_or(20_000).clamp(1_024, 200_000);
    let text = app.manager.serial_tail(&id, &name, max).await?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

/* ---------------- snapshots de VM ---------------- */

/// `GET /api/labs/{id}/vms/{name}/snapshots`: lista las instantáneas internas
/// de la VM (snapshots de qcow2).
async fn list_snapshots(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::ListSnapshots { name }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

/// Cuerpo JSON de `POST /api/labs/{id}/vms/{name}/snapshots`.
#[derive(Deserialize)]
struct SnapBody {
    name: String,
}

/// `POST /api/labs/{id}/vms/{name}/snapshots`: crea una instantánea de la VM.
/// Usa 40 s de timeout porque QEMU puede tardar en volcar el estado del disco.
async fn create_snapshot(
    State(app): State<Arc<AppState>>,
    Path((id, vm)): Path<(String, String)>,
    Json(body): Json<SnapBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SnapshotVm {
                name: vm,
                snapshot: body.name,
            },
            Duration::from_secs(40),
        )
        .await?;
    Ok(Json(value))
}

/// `POST /api/labs/{id}/vms/{name}/snapshots/{snap}/restore`: restaura una
/// instantánea de la VM (timeout ampliado de 40 s).
async fn restore_snapshot(
    State(app): State<Arc<AppState>>,
    Path((id, vm, snap)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::RestoreVm {
                name: vm,
                snapshot: snap,
            },
            Duration::from_secs(40),
        )
        .await?;
    Ok(Json(value))
}

/// `DELETE /api/labs/{id}/vms/{name}/snapshots/{snap}`: elimina una
/// instantánea de la VM.
async fn delete_snapshot(
    State(app): State<Arc<AppState>>,
    Path((id, vm, snap)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::DelSnapshot {
                name: vm,
                snapshot: snap,
            },
            Duration::from_secs(40),
        )
        .await?;
    Ok(Json(value))
}

/* ---------------- backup de disco (qcow2) ---------------- */

/// Comprueba el nombre de VM y devuelve la ruta de su disco `disk.qcow2`.
/// Se usa en descarga y subida; este helper centraliza la validación contra
/// traversal de rutas (`valid_vm_name`) y comprueba que el archivo existe.
async fn disk_of(app: &AppState, id: &str, name: &str) -> Result<PathBuf, ApiError> {
    if !valid_vm_name(name) {
        return Err(anyhow::anyhow!("nombre de VM inválido").into());
    }
    let dir = app.manager.lab_dir(id).await?;
    let path = dir.join("vms").join(name).join("disk.qcow2");
    if !path.is_file() {
        return Err(anyhow::anyhow!("la VM {name} no tiene disco").into());
    }
    Ok(path)
}

/// `GET /api/labs/{id}/vms/{name}/disk`: descarga el disco qcow2 de una VM como
/// adjunto binario. Solo se permite con la VM detenida para evitar leer un
/// disco en uso; busca la VM en el estado real para comprobar su estado.
/// Errores: 400/404 si la VM no existe o no tiene disco; si está arrancada.
async fn download_disk(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Response> {
    app.auth.touch();
    require_id(&id)?;
    let state = app.manager.state(&id).await?;
    if let Some(vm) = state.vms.iter().find(|v| v.name == name) {
        if vm.state == "running" {
            return Err(anyhow::anyhow!("detén la VM antes de descargar su disco").into());
        }
    } else {
        return Err(anyhow::anyhow!("la VM {name} no existe").into());
    }
    let path = disk_of(&app, &id, &name).await?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| anyhow::anyhow!("leyendo disco: {e}"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}.qcow2\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// `PUT /api/labs/{id}/vms/{name}/disk`: reemplaza el disco qcow2 de una VM con
/// el cuerpo binario recibido (streaming, límite 600 GiB). Exige la VM detenida.
///
/// Efectos: escribe en un temporal `.qcow2.upload`, valida la firma `QFI\xfb`
/// y solo entonces lo renombra sobre el disco real; en cualquier error borra el
/// temporal. Errores: 400/404 si el nombre/VM no es válido o no existe; si la
/// VM está arrancada o el archivo no es qcow2.
async fn upload_disk(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    body: Body,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    if !valid_vm_name(&name) {
        return Err(anyhow::anyhow!("nombre de VM inválido").into());
    }
    let state = app.manager.state(&id).await?;
    match state.vms.iter().find(|v| v.name == name) {
        Some(vm) if vm.state == "running" => {
            return Err(anyhow::anyhow!("detén la VM antes de restaurar su disco").into())
        }
        Some(_) => {}
        None => return Err(anyhow::anyhow!("la VM {name} no existe").into()),
    }
    let path = disk_of(&app, &id, &name).await?;
    let tmp = path.with_extension("qcow2.upload");
    let _ = tokio::fs::remove_file(&tmp).await;
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| anyhow::anyhow!("creando temporal: {e}"))?;
    // Igual que en `upload_iso`: se escribe por streaming sin cargar todo en RAM.
    let mut stream = body.into_data_stream();
    let mut total: u64 = 0;
    let mut header = Vec::new();
    // Límite propio de esta ruta (el límite global de Axum está desactivado).
    let max: u64 = 600 * 1024 * 1024 * 1024;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("subiendo disco: {e}"))?;
        // Guardar los primeros 4 bytes para validar la cabecera qcow2 al final.
        if header.len() < 4 && chunk.len() >= 4 - header.len() {
            let need = 4 - header.len();
            header.extend_from_slice(&chunk[..need.min(chunk.len())]);
        }
        total += chunk.len() as u64;
        if total > max {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("disco demasiado grande").into());
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| anyhow::anyhow!("escribiendo disco: {e}"))?;
    }
    file.flush().await.ok();
    drop(file);
    if header != b"QFI\xfb" {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("el archivo no es un disco qcow2 válido").into());
    }
    tokio::fs::rename(&tmp, &path)
        .await
        .map_err(|e| anyhow::anyhow!("reemplazando disco: {e}"))?;
    Ok(Json(
        json!({ "name": name, "bytes": total, "restored": true }),
    ))
}

/* ---------------- WebSockets ---------------- */

/// WebSocket del shell interactivo dentro del netns del laboratorio.
///
/// `WebSocketUpgrade` es un extractor especial de Axum: si la petición trae las
/// cabeceras de upgrade, `on_upgrade` negocia la conexión y ejecuta el cierre
/// asíncrono con el `WebSocket` ya establecido. Antes del upgrade se comprueba
/// que el lab exista; si no, se responde 404 sin abrir el WebSocket.
async fn ws_lab_shell(
    ws: WebSocketUpgrade,
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    // Se ignora el error de validación aquí; si el id no sirve, `lab_dir`
    // fallará y devolverá 404.
    require_id(&id).ok();
    app.auth.touch();
    let dir = match app.manager.lab_dir(&id).await {
        Ok(d) => d,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };
    // `move` transfiere `dir` y el `Arc<AppState>` (clon barato) al futuro que
    // se ejecutará cuando el upgrade se complete.
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, dir.join("shell.sock"), app).await;
    })
}

/// WebSocket del shell interactivo dentro del netns de un router.
///
/// Errores: 400 si id/nombre son inválidos, 404 si el lab no existe, 409 si el
/// socket del router no está disponible (router no arrancado).
async fn ws_router_shell(
    ws: WebSocketUpgrade,
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> Response {
    if require_id(&id).is_err() || !safe_component(&name) {
        return (StatusCode::BAD_REQUEST, "parámetros inválidos").into_response();
    }
    app.auth.touch();
    let dir = match app.manager.lab_dir(&id).await {
        Ok(d) => d,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };
    // `safe_component` evita que el nombre del router salga de `routers/`.
    let sock = dir.join("routers").join(&name).join("shell.sock");
    if !sock.exists() {
        return (
            StatusCode::CONFLICT,
            "el router netns no está en ejecución (shell no disponible)",
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, sock, app).await;
    })
}

/// WebSocket de la consola serial de una VM (socket `term.sock` del supervisor).
/// Errores: 400 parámetros inválidos, 404 lab inexistente, 409 VM no arrancada.
async fn ws_vm_serial(
    ws: WebSocketUpgrade,
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> Response {
    if require_id(&id).is_err() || !valid_vm_name(&name) {
        return (StatusCode::BAD_REQUEST, "parámetros inválidos").into_response();
    }
    app.auth.touch();
    let dir = match app.manager.lab_dir(&id).await {
        Ok(d) => d,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };
    let sock = dir.join("vms").join(&name).join("term.sock");
    if !sock.exists() {
        return (
            StatusCode::CONFLICT,
            "la VM no está en ejecución (consola serial no disponible)",
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, sock, app).await;
    })
}

/// WebSocket de la pantalla VNC de una VM (socket `vnc.sock` de QEMU).
/// Errores: 400 parámetros inválidos, 404 lab inexistente, 409 VM no arrancada.
async fn ws_vm_vnc(
    ws: WebSocketUpgrade,
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> Response {
    if require_id(&id).is_err() || !valid_vm_name(&name) {
        return (StatusCode::BAD_REQUEST, "parámetros inválidos").into_response();
    }
    app.auth.touch();
    let dir = match app.manager.lab_dir(&id).await {
        Ok(d) => d,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };
    let sock = dir.join("vms").join(&name).join("vnc.sock");
    if !sock.exists() {
        return (
            StatusCode::CONFLICT,
            "la VM no está en ejecución (VNC no disponible)",
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, sock, app).await;
    })
}

/// WebSocket del shell del host; el middleware ya exigió `?confirm=host`.
/// Este handler no habla con ningún supervisor: lanza directamente un PTY y un
/// shell `bash` en la máquina host, fuera del netns del laboratorio.
async fn ws_host_shell(ws: WebSocketUpgrade, State(app): State<Arc<AppState>>) -> Response {
    app.auth.touch();
    ws.on_upgrade(move |socket| async move {
        host_shell_session(socket, app).await;
    })
}

/// Puente bidireccional WebSocket ↔ socket Unix (shell del lab, serial, VNC).
///
/// Hay dos flujos de datos independientes: salida del socket Unix → frames
/// binarios al navegador, y frames de texto/binarios del navegador → socket
/// Unix. `tokio::select!` espera el evento que llegue antes en cada vuelta del
/// bucle; así no se bloquea un sentido mientras se espera al otro. Cada mensaje
/// del usuario renueva la sesión (`touch`). Al terminar se envía un frame de
/// cierre al navegador.
async fn bridge_unix(mut ws: WebSocket, path: PathBuf, app: Arc<AppState>) {
    let stream = match tokio::net::UnixStream::connect(&path).await {
        Ok(s) => s,
        Err(err) => {
            let _ = ws
                .send(Message::Text(
                    format!("\r\n[netlab] no se pudo abrir la terminal: {err}\r\n").into(),
                ))
                .await;
            let _ = ws.close().await;
            return;
        }
    };
    // `into_split`/`split` permiten leer y escribir en paralelo en mitades
    // independientes (el socket Unix y el WebSocket).
    let (mut rd, mut wr) = stream.into_split();
    let (mut ws_tx, mut ws_rx) = ws.split();
    let mut buf = vec![0u8; 16384];
    loop {
        tokio::select! {
            res = rd.read(&mut buf) => {
                match res {
                    Ok(0) => break,
                    Ok(n) => {
                        if ws_tx.send(Message::Binary(buf[..n].to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            msg = ws_rx.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if wr.write_all(text.as_bytes()).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if wr.write_all(&data).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    // Ping/Pong y otros frames de control no se reenvían.
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
    let _ = ws_tx.send(Message::Close(None)).await;
}

/// Terminal interactiva en el HOST (fuera del aislamiento), solo tras
/// confirmación explícita en la UI y con token válido.
///
/// Efectos: lanza un shell `bash` con PTY en el host (no en el netns de ningún
/// lab), reenvía la E/S entre el PTY y el WebSocket y, al cerrar, manda SIGHUP
/// al proceso y lo mata si no termina en 800 ms.
async fn host_shell_session(mut ws: WebSocket, app: Arc<AppState>) {
    use std::io::{Read as _, Write as _};
    // El entorno y el cwd se preparan en el hilo bloqueante; `spawn_blocking`
    // es necesario porque abrir un PTY usa llamadas síncronas del sistema.
    let env = crate::pty::shell_env("host:\\w\\$ ");
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let spawn = tokio::task::spawn_blocking(move || {
        crate::pty::spawn_shell(
            "bash",
            &["--noprofile", "--norc", "-i"],
            &env,
            Some(std::path::Path::new(&home)),
        )
    })
    .await;
    // `spawn` es un `Result<Result<Pty, Error>, JoinError>`: el exterior indica
    // si el hilo bloqueante terminó bien y el interior si el shell arrancó.
    let pty = match spawn {
        Ok(Ok(p)) => p,
        Ok(Err(err)) => {
            let _ = ws
                .send(Message::Text(
                    format!("\r\n[netlab] no se pudo iniciar el shell del host: {err}\r\n").into(),
                ))
                .await;
            let _ = ws.close().await;
            return;
        }
        Err(_) => return,
    };
    let pid = pty.child.id() as i32;
    let banner = "\r\n\x1b[33m[AVISO] Shell del HOST (fuera del netns del laboratorio).\x1b[0m\r\nEscribe 'exit' para cerrar.\r\n\r\n";
    if ws
        .send(Message::Text(banner.to_string().into()))
        .await
        .is_err()
    {
        // Si el cliente se fue antes de recibir el banner no queda nadie que
        // lea la salida: matar el shell para no dejar un proceso huérfano.
        // `unsafe` es necesario para llamar a la función C `kill` de libc.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
        return;
    }

    // Dos clones del extremo maestro del PTY: uno para leer (salida) y otro
    // para escribir (entrada). El esclavo lo usa el shell hijo.
    let mut reader = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut writer = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut child = pty.child;

    // Las lecturas/escrituras del PTY son bloqueantes y no existía un wrapper
    // async: se usan hilos OS + canales `mpsc` para conectar con el runtime
    // async. Los canales tienen capacidad 64 para aplicar contrapresión.
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                // EINTR: interrupción por señal, reintentar la lectura.
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    let (in_tx, mut in_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        while let Some(data) = in_rx.blocking_recv() {
            if writer.write_all(&data).is_err() {
                break;
            }
        }
    });

    let (mut ws_tx, mut ws_rx) = ws.split();
    loop {
        tokio::select! {
            chunk = out_rx.recv() => {
                match chunk {
                    Some(c) => {
                        if ws_tx.send(Message::Binary(c.into())).await.is_err() { break; }
                    }
                    None => break,
                }
            }
            msg = ws_rx.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if in_tx.send(text.as_bytes().to_vec()).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if in_tx.send(data.to_vec()).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
    // Cerrar `in_tx` hace que el hilo escritor reciba `None` y termine.
    drop(in_tx);
    let _ = ws_tx.send(Message::Close(None)).await;
    // Apagado del shell: SIGHUP y espera acotada; si no muere en 800 ms se
    // fuerza con `child.kill()` (SIGKILL) y se recoge con `wait()`.
    let _ = tokio::task::spawn_blocking(move || {
        unsafe {
            libc::kill(pid, libc::SIGHUP);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                _ if std::time::Instant::now() > deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(40)),
            }
        }
    })
    .await;
}

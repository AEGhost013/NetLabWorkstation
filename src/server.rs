//! Servidor HTTP/WebSocket (Axum) en loopback: API REST y túneles WebSocket ↔
//! socket Unix para el frontend nativo y el servidor MCP.
//!
//! # Seguridad
//!
//! - Solo escucha en `127.0.0.1` y rechaza peticiones con cabecera `Host` que
//!   no sea loopback (mitiga DNS rebinding).
//! - Salvo `/api/health`, toda ruta `/api/*` y `/ws/*` exige el token de
//!   sesión por `x-netlab-token` o `?token=`.
//! - Se bloquean `Origin`/`Sec-Fetch-Site` de otros orígenes (CSRF) y el
//!   terminal del host exige además `?confirm=host`.
//! - Las respuestas llevan CSP estricta (sin scripts inline), `nosniff`,
//!   `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` y `no-store`.
//! - Las mutaciones (`POST`/`PUT`/`DELETE`) renuevan la sesión; los `GET` de
//!   polling no cuentan como actividad del usuario.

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

const ACTION_TIMEOUT: Duration = Duration::from_secs(20);

struct AppState {
    manager: Arc<LabManager>,
    auth: Arc<Auth>,
    plugins: Arc<PluginManager>,
}

/// Error de la API: se serializa como `{"error": "..."}` con estado 404 si el
/// mensaje indica «no encontrado» y 400 en el resto de casos.
pub struct ApiError(anyhow::Error);

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        Self(err)
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        Self(err.into())
    }
}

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
        plugins: Arc::clone(&plugins),
    });

    let app = router(Arc::clone(&state));

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            anyhow::anyhow!(
                "el puerto {port} ya está ocupado en 127.0.0.1; cierra el proceso que lo usa \
                 o arranca con otro --port"
            )
        } else if err.kind() == std::io::ErrorKind::PermissionDenied {
            anyhow::anyhow!("sin permisos para escuchar en 127.0.0.1:{port}: {err}")
        } else {
            anyhow::anyhow!("no se pudo abrir el puerto 127.0.0.1:{port}: {err}")
        }
    })?;
    println!();
    println!("  NetLab Workstation: API local en http://{addr}");
    println!("  Aislamiento: cada laboratorio vive en su propio netns");
    println!("  Detén con Ctrl+C");
    println!();

    let result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    plugins.shutdown_all();
    result?;
    Ok(())
}

/// Construye el router con todas las rutas y capas de seguridad.
fn router(state: Arc<AppState>) -> Router {
    let disk_route = get(download_disk)
        .put(upload_disk)
        .layer(DefaultBodyLimit::disable());
    let iso_upload_route = post(upload_iso).layer(DefaultBodyLimit::disable());
    let resource_upload_route = post(upload_resource).layer(DefaultBodyLimit::disable());

    Router::new()
        .route("/api/health", get(health))
        .route("/api/preflight", get(preflight))
        .route("/api/settings", get(get_settings).post(set_settings))
        .route("/api/isos", get(get_isos))
        .route("/api/isos/upload", iso_upload_route)
        .route("/api/resources", get(list_resources))
        .route("/api/resources/tree", get(resource_tree))
        .route("/api/resources/mkdir", post(create_resource_dir))
        .route("/api/resources/rename", post(rename_resource))
        .route("/api/resources/move", post(move_resource))
        .route("/api/resources/copy", post(copy_resource))
        .route("/api/resources/delete", post(delete_resource))
        .route("/api/resources/download", get(download_resource))
        .route("/api/resources/upload", resource_upload_route)
        .route("/api/resources/export-lab", post(export_lab_resource))
        .route("/api/resources/export-bom", post(export_bom_resource))
        .route("/api/resources/export-plan", post(export_plan_resource))
        .route("/api/resources/import-plan", post(import_plan_resource))
        .route(
            "/api/resources/import-topology",
            post(import_topology_resource),
        )
        .route("/api/resources/install-disk", post(install_disk_resource))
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
        .route(
            "/api/labs/{id}/uplink",
            post(create_uplink).delete(delete_uplink),
        )
        .route("/api/labs/{id}/nodes", post(create_node))
        .route("/api/labs/{id}/nodes/{node}", delete_route(delete_node))
        .route(
            "/api/labs/{id}/nodes/{node}/appearance",
            post(set_node_appearance),
        )
        .route("/api/labs/{id}/nodes/{node}/rename", post(rename_node))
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
        .route("/api/labs/{id}/realistic/plan", post(set_realistic_plan))
        .route(
            "/api/labs/{id}/nodes/{node}/ports/{port}/connector",
            post(set_port_connector),
        )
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
        .route(
            "/api/labs/{id}/vms/{name}/config",
            axum::routing::put(set_vm_config),
        )
        .route(
            "/api/labs/{id}/vms/{name}/shared-folders",
            get(vm_shared_folders).put(set_vm_shared_folders),
        )
        .route(
            "/api/labs/{id}/vms/{name}/serial",
            get(vm_serial).post(send_vm_serial),
        )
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
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            auth_middleware,
        ))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

/// Espera a Ctrl+C o SIGTERM para iniciar el cierre ordenado.
async fn shutdown_signal() {
    // Ctrl+C o SIGTERM (systemctl stop): cierre ordenado de supervisores y QEMU.
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("instalando manejador de SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

/* ---------------- middleware: Host, token y cabeceras ---------------- */

/// `true` si `Host` identifica a loopback (con o sin puerto).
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
async fn auth_middleware(
    State(app): State<Arc<AppState>>,
    req: HttpRequest,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();
    let protected =
        (path.starts_with("/api/") && path != "/api/health") || path.starts_with("/ws/");
    if !protected {
        return next.run(req).await;
    }

    // CSRF: si el cliente envía Origin, debe ser loopback (API local).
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
            "sesión expirada por inactividad; reinicia la interfaz"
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

    next.run(req).await
}

/// Valida el `Host` y añade las cabeceras de seguridad a todas las respuestas.
async fn security_headers(request: HttpRequest, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !host_allowed(host) {
        return (StatusCode::FORBIDDEN, "Host no permitido").into_response();
    }

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ws://127.0.0.1:* ws://localhost:*; font-src 'self' data:; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Respuesta uniforme para rutas desconocidas (la API no sirve estáticos).
async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "ruta no encontrada" })),
    )
        .into_response()
}

/* ---------------- sistema / ajustes / ISOs ---------------- */

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn preflight() -> Json<Value> {
    let checks = tokio::task::spawn_blocking(crate::preflight::run_checks)
        .await
        .unwrap_or_default();
    Json(json!({
        "checks": checks,
        "all_required_ok": crate::preflight::all_required_ok(&checks),
    }))
}

async fn get_settings(State(app): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let s = app.manager.settings().await;
    Ok(Json(json!({
        "iso_dir": s.iso_dir,
        "recent_count": s.recent_isos.len(),
        "theme": s.theme,
        "accent": s.accent,
    })))
}

async fn set_settings(
    State(app): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let obj = body
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("el cuerpo de ajustes debe ser un objeto JSON"))?;
    // `iso_dir` ausente no se toca; `null` lo limpia; una cadena lo valida.
    let iso_dir = match obj.get("iso_dir") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(path)) => Some(Some(path.clone())),
        Some(_) => return Err(anyhow::anyhow!("iso_dir debe ser una cadena o null").into()),
    };
    let string_field = |key: &str| -> ApiResult<Option<String>> {
        match obj.get(key) {
            None => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.clone())),
            Some(_) => Err(anyhow::anyhow!("{key} debe ser una cadena de texto").into()),
        }
    };
    let theme = string_field("theme")?;
    let accent = string_field("accent")?;
    let s = app.manager.update_settings(iso_dir, theme, accent).await?;
    Ok(Json(json!({
        "iso_dir": s.iso_dir,
        "theme": s.theme,
        "accent": s.accent,
    })))
}

async fn get_isos(State(app): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let listing = app.manager.iso_listing().await;
    Ok(Json(serde_json::to_value(listing)?))
}

/// Extensiones admitidas al subir imágenes al directorio de ISOs.
/// Límite de tamaño por subida (64 GiB), aplicado mientras se escribe a disco.
const ISO_UPLOAD_MAX: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct IsoUploadQuery {
    name: String,
    #[serde(default)]
    overwrite: bool,
}

/// Sube una ISO o imagen qcow2 al directorio de ISOs configurado.
/// `POST /api/isos/upload?name=<archivo>[&overwrite=true]` con el contenido
/// binario como cuerpo. Se escribe en un temporal `.upload` y se renombra al
/// terminar; los `.qcow2` deben empezar por la firma QFI\xfb.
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
    let mut stream = body.into_data_stream();
    let mut total: u64 = 0;
    let mut header = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("subiendo imagen: {e}"))?;
        if header.len() < 4 {
            let need = (4 - header.len()).min(chunk.len());
            header.extend_from_slice(&chunk[..need]);
        }
        total += chunk.len() as u64;
        if total > ISO_UPLOAD_MAX {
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
    drop(file);
    if is_qcow2 && header != b"QFI\xfb" {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("el archivo no es una imagen qcow2 válida").into());
    }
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

/* ---------------- biblioteca de recursos ---------------- */

/// Ejecuta una operación bloqueante de la biblioteca en un hilo aparte.
async fn resource_blocking<T, F>(f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| anyhow::anyhow!("la tarea de recursos falló: {e}"))?
        .map_err(ApiError::from)
}

#[derive(Deserialize)]
struct ResourceQuery {
    #[serde(default)]
    path: String,
}

async fn list_resources(
    State(app): State<Arc<AppState>>,
    Query(query): Query<ResourceQuery>,
) -> ApiResult<Json<Value>> {
    let lib = app.manager.resources();
    let path = query.path;
    let listing = resource_blocking(move || lib.list(&path)).await?;
    Ok(Json(serde_json::to_value(listing)?))
}

async fn resource_tree(State(app): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let lib = app.manager.resources();
    let tree = resource_blocking(move || Ok(lib.tree())).await?;
    Ok(Json(json!({ "tree": tree })))
}

#[derive(Deserialize)]
struct ResourcePathBody {
    path: String,
}

async fn create_resource_dir(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourcePathBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let entry = resource_blocking(move || {
        let rel = crate::resources::normalize_rel(&body.path)?;
        if rel.is_empty() {
            anyhow::bail!("indica la ruta de la carpeta nueva");
        }
        let (parent, name) = match rel.rsplit_once('/') {
            Some((parent, name)) => (parent.to_string(), name.to_string()),
            None => (String::new(), rel.clone()),
        };
        lib.create_dir(&parent, &name)
    })
    .await?;
    Ok(Json(serde_json::to_value(entry)?))
}

#[derive(Deserialize)]
struct ResourceRenameBody {
    path: String,
    name: String,
}

async fn rename_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceRenameBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let entry = resource_blocking(move || lib.rename(&body.path, &body.name)).await?;
    Ok(Json(serde_json::to_value(entry)?))
}

#[derive(Deserialize)]
struct ResourceTransferBody {
    from: String,
    to: String,
}

async fn move_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceTransferBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let entry = resource_blocking(move || lib.move_entry(&body.from, &body.to)).await?;
    Ok(Json(serde_json::to_value(entry)?))
}

async fn copy_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceTransferBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let entry = resource_blocking(move || lib.copy_entry(&body.from, &body.to)).await?;
    Ok(Json(serde_json::to_value(entry)?))
}

async fn delete_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourcePathBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    resource_blocking(move || lib.delete(&body.path)).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Límite de una topología JSON (importación/exportación en la biblioteca).
const RESOURCE_JSON_MAX: u64 = 16 * 1024 * 1024;
/// Límite de tamaño para instalar una imagen qcow2 como disco de VM.
const VM_DISK_MAX: u64 = 600 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
struct ResourceUploadQuery {
    #[serde(default)]
    dir: String,
    name: String,
    #[serde(default)]
    overwrite: bool,
}

/// Sube un archivo (ISO, img, qcow2 o JSON) a la biblioteca de recursos.
/// `POST /api/resources/upload?dir=<rel>&name=<archivo>[&overwrite=true]` con
/// el contenido binario como cuerpo. Escribe un temporal y renombra al final;
/// valida la firma `QFI\xfb` en qcow2 y que el JSON sea parseable.
async fn upload_resource(
    State(app): State<Arc<AppState>>,
    Query(query): Query<ResourceUploadQuery>,
    body: Body,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let dir_rel = crate::resources::normalize_rel(&query.dir)?;
    let name = crate::resources::validate_file_name(&query.name)?;
    let (dest_rel, dir) = resource_blocking({
        let dir_rel = dir_rel.clone();
        let name = name.clone();
        let lib = lib.clone();
        move || lib.upload_dest_dir(&dir_rel, &name)
    })
    .await?;
    let target = dir.join(&name);
    match tokio::fs::symlink_metadata(&target).await {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(anyhow::anyhow!("no se admiten enlaces simbólicos").into());
            }
            if meta.is_dir() {
                return Err(anyhow::anyhow!("ya existe una carpeta llamada «{name}»").into());
            }
            if !query.overwrite {
                return Err(anyhow::anyhow!(
                    "ya existe {name} en la carpeta de destino (marca sobrescribir para reemplazarlo)"
                )
                .into());
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(anyhow::anyhow!("inspeccionando {name}: {err}").into());
        }
    }
    let lower = name.to_ascii_lowercase();
    let is_qcow2 = lower.ends_with(".qcow2");
    let is_json = lower.ends_with(".json");
    let max: u64 = if is_json {
        RESOURCE_JSON_MAX
    } else {
        ISO_UPLOAD_MAX
    };
    let tmp = dir.join(format!(".{name}.upload"));
    let _ = tokio::fs::remove_file(&tmp).await;
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| anyhow::anyhow!("creando temporal en {}: {e}", dir.display()))?;
    let mut stream = body.into_data_stream();
    let mut total: u64 = 0;
    let mut header = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("subiendo archivo: {e}"))?;
        if header.len() < 4 {
            let need = (4 - header.len()).min(chunk.len());
            header.extend_from_slice(&chunk[..need]);
        }
        total += chunk.len() as u64;
        if total > max {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!(
                "el archivo supera el máximo permitido ({} MiB)",
                max / (1024 * 1024)
            )
            .into());
        }
        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("escribiendo archivo: {e}").into());
        }
    }
    file.flush().await.ok();
    drop(file);
    if is_qcow2 && header != b"QFI\xfb" {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("el archivo no es una imagen qcow2 válida").into());
    }
    if is_json {
        let bytes = tokio::fs::read(&tmp)
            .await
            .map_err(|e| anyhow::anyhow!("leyendo JSON temporal: {e}"))?;
        if let Err(err) = serde_json::from_slice::<Value>(&bytes) {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("el archivo no es un JSON válido: {err}").into());
        }
    }
    if let Err(e) = tokio::fs::rename(&tmp, &target).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("guardando {name}: {e}").into());
    }
    let rel_path = if dest_rel.is_empty() {
        name.clone()
    } else {
        format!("{dest_rel}/{name}")
    };
    let entry = resource_blocking(move || lib.stat(&rel_path)).await?;
    Ok(Json(serde_json::to_value(entry)?))
}

struct ResourceFileStream {
    file: tokio::fs::File,
    done: bool,
}

/// Descarga en streaming un archivo de la biblioteca de recursos.
async fn download_resource(
    State(app): State<Arc<AppState>>,
    Query(query): Query<ResourceQuery>,
) -> ApiResult<Response> {
    app.auth.touch();
    let lib = app.manager.resources();
    let rel = query.path;
    let path = resource_blocking(move || lib.resolve_file(&rel)).await?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("recurso")
        .replace(['"', '\\', '\r', '\n'], "_");
    let len = tokio::fs::metadata(&path)
        .await
        .map_err(|e| anyhow::anyhow!("inspeccionando {}: {e}", path.display()))?
        .len();
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|e| anyhow::anyhow!("abriendo {}: {e}", path.display()))?;
    let stream = futures_util::stream::unfold(
        ResourceFileStream { file, done: false },
        |mut state| async move {
            if state.done {
                return None;
            }
            let mut buf = vec![0u8; 64 * 1024];
            match state.file.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok::<Vec<u8>, std::io::Error>(buf), state))
                }
                Err(err) => {
                    state.done = true;
                    Some((Err(err), state))
                }
            }
        },
    );
    let body = Body::from_stream(stream);
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, len.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        body,
    )
        .into_response())
}

#[derive(Deserialize)]
struct ResourceExportLabBody {
    lab_id: String,
    path: String,
    #[serde(default)]
    overwrite: bool,
}

/// Exporta la topología de un laboratorio como JSON dentro de la biblioteca.
async fn export_lab_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceExportLabBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab_id)?;
    let value = app.manager.export_lab(&body.lab_id).await?;
    let lib = app.manager.resources();
    let entry =
        resource_blocking(move || lib.write_json(&body.path, &value, body.overwrite)).await?;
    Ok(Json(serde_json::to_value(entry)?))
}

#[derive(Deserialize)]
struct ResourceExportBomBody {
    lab_id: String,
    path: String,
    format: String,
    #[serde(default)]
    overwrite: bool,
}

/// Exporta el presupuesto (BOM) del laboratorio realista a la biblioteca.
///
/// Acepta `csv`, `json`, `md` o `markdown`; la extensión del destino debe
/// coincidir con el formato para evitar archivos con contenido engañoso.
async fn export_bom_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceExportBomBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab_id)?;
    let format = body.format.trim().to_ascii_lowercase();
    let normalized = match format.as_str() {
        "csv" => "csv",
        "json" => "json",
        "md" | "markdown" => "md",
        other => {
            return Err(anyhow::anyhow!(
                "formato de presupuesto inválido «{other}»; usa csv, json o markdown"
            )
            .into())
        }
    };
    let lower_path = body.path.trim().to_ascii_lowercase();
    if !lower_path.ends_with(&format!(".{normalized}")) {
        return Err(anyhow::anyhow!(
            "para el formato {normalized} la ruta debe terminar en .{normalized}"
        )
        .into());
    }
    let state = app.manager.state(&body.lab_id).await?;
    let lab_name = app
        .manager
        .lab_name(&body.lab_id)
        .await
        .unwrap_or_else(|| body.lab_id.clone());
    let bom = crate::realistic::calculate_bom(&state.logical);
    let lib = app.manager.resources();
    let path = body.path.clone();
    let overwrite = body.overwrite;
    let entry = resource_blocking(move || match normalized {
        "csv" => lib.write_text(
            &path,
            &crate::realistic::budget_csv(&lab_name, &bom),
            overwrite,
        ),
        "md" => lib.write_text(
            &path,
            &crate::realistic::budget_markdown(&lab_name, &bom),
            overwrite,
        ),
        _ => lib.write_json(
            &path,
            &crate::realistic::budget_json(&lab_name, &bom),
            overwrite,
        ),
    })
    .await?;
    Ok(Json(serde_json::to_value(entry)?))
}

#[derive(Deserialize)]
struct ResourceExportPlanBody {
    lab_id: String,
    path: String,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    overwrite: bool,
}

/// Exporta el plano realista aislado (`planos/*.svg` o `planos/*.json`).
async fn export_plan_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceExportPlanBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab_id)?;
    let lower_path = body.path.trim().to_ascii_lowercase();
    if !lower_path.starts_with("planos/") {
        return Err(anyhow::anyhow!("el plano debe guardarse dentro de «planos/»").into());
    }
    let inferred = if lower_path.ends_with(".svg") {
        "svg"
    } else if lower_path.ends_with(".json") {
        "json"
    } else {
        return Err(anyhow::anyhow!("el plano debe ser un archivo .svg o .json").into());
    };
    if let Some(format) = body.format.as_deref() {
        let format = format.trim().to_ascii_lowercase();
        let ok = match inferred {
            "svg" => format == "svg",
            _ => format == "json",
        };
        if !ok {
            return Err(anyhow::anyhow!(
                "el formato «{format}» no coincide con la extensión de «{}»",
                body.path
            )
            .into());
        }
    }
    let state = app.manager.state(&body.lab_id).await?;
    let lab_name = app
        .manager
        .lab_name(&body.lab_id)
        .await
        .unwrap_or_else(|| body.lab_id.clone());
    let lib = app.manager.resources();
    let path = body.path.clone();
    let overwrite = body.overwrite;
    let entry = resource_blocking(move || {
        if inferred == "svg" {
            lib.write_text(
                &path,
                &crate::realistic::plan_svg(&lab_name, &state.logical),
                overwrite,
            )
        } else {
            let value = json!({
                "format": "netlab-plan",
                "version": 1,
                "generated_at": crate::protocol::now_secs(),
                "lab": lab_name,
                "plan": state.logical.realistic,
            });
            lib.write_json(&path, &value, overwrite)
        }
    })
    .await?;
    Ok(Json(serde_json::to_value(entry)?))
}

#[derive(Deserialize)]
struct ResourceImportPlanBody {
    lab_id: String,
    path: String,
    #[serde(default)]
    force: bool,
}

/// Aplica un plano JSON exportado de la biblioteca a un laboratorio existente.
async fn import_plan_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceImportPlanBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab_id)?;
    let rel = body.path.trim().to_string();
    if !rel.to_ascii_lowercase().starts_with("planos/")
        || !rel.to_ascii_lowercase().ends_with(".json")
    {
        return Err(
            anyhow::anyhow!("el plano importado debe ser un .json dentro de «planos/»").into(),
        );
    }
    let lib = app.manager.resources();
    let path = resource_blocking(move || lib.resolve_file(&rel)).await?;
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|e| anyhow::anyhow!("inspeccionando plano: {e}"))?;
    if meta.len() > RESOURCE_JSON_MAX {
        return Err(anyhow::anyhow!("el plano supera el tamaño máximo permitido").into());
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| anyhow::anyhow!("leyendo plano: {e}"))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| anyhow::anyhow!("JSON inválido: {e}"))?;
    let plan_value = value.get("plan").cloned().unwrap_or(value);
    let plan: RealisticPlan =
        serde_json::from_value(plan_value).map_err(|e| anyhow::anyhow!("plano inválido: {e}"))?;
    let saved = app
        .manager
        .request(
            &body.lab_id,
            Request::SetRealisticPlan {
                plan,
                force: body.force,
            },
            Duration::from_secs(10),
        )
        .await?;
    Ok(Json(saved))
}

#[derive(Deserialize)]
struct ResourceImportBody {
    path: String,
    name: Option<String>,
}

/// Importa una topología JSON de la biblioteca creando un laboratorio nuevo.
async fn import_topology_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceImportBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let lib = app.manager.resources();
    let rel = body.path;
    let path = resource_blocking(move || lib.resolve_file(&rel)).await?;
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|e| anyhow::anyhow!("inspeccionando topología: {e}"))?;
    if meta.len() > RESOURCE_JSON_MAX {
        return Err(anyhow::anyhow!("la topología supera el tamaño máximo permitido").into());
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| anyhow::anyhow!("leyendo topología: {e}"))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| anyhow::anyhow!("JSON inválido: {e}"))?;
    let lab_type = match value.get("lab_type").and_then(Value::as_str) {
        Some(raw) => LabType::parse(raw).ok_or_else(|| {
            anyhow::anyhow!(
                "tipo de laboratorio inválido en la topología «{raw}»; usa high_level, low_level o realistic"
            )
        })?,
        None => LabType::HighLevel,
    };
    let config_value = value.get("config").cloned().unwrap_or(value);
    let config: LabConfig = serde_json::from_value(config_value)
        .map_err(|e| anyhow::anyhow!("topología inválida: {e}"))?;
    let name = body
        .name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Laboratorio importado".to_string());
    let (summary, warnings) = app
        .manager
        .create_from_config_with_type(name.trim(), &config, lab_type)
        .await?;
    Ok(Json(json!({
        "lab": summary,
        "warnings": warnings,
    })))
}

#[derive(Deserialize)]
struct ResourceInstallDiskBody {
    lab: String,
    vm: String,
    path: String,
}

/// Instala una imagen qcow2 de la biblioteca como disco de una VM detenida.
async fn install_disk_resource(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ResourceInstallDiskBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&body.lab)?;
    if !valid_vm_name(&body.vm) {
        return Err(anyhow::anyhow!("nombre de VM inválido").into());
    }
    let state = app.manager.state(&body.lab).await?;
    match state.vms.iter().find(|v| v.name == body.vm) {
        Some(vm) if vm.state == "running" => {
            return Err(anyhow::anyhow!("detén la VM antes de instalar su disco").into())
        }
        Some(_) => {}
        None => return Err(anyhow::anyhow!("la VM {} no existe", body.vm).into()),
    }
    let disk = disk_of(&app, &body.lab, &body.vm).await?;
    let lib = app.manager.resources();
    let rel = body.path.clone();
    let src = resource_blocking(move || lib.resolve_file(&rel)).await?;
    let meta = tokio::fs::metadata(&src)
        .await
        .map_err(|e| anyhow::anyhow!("inspeccionando disco de origen: {e}"))?;
    if meta.len() > VM_DISK_MAX {
        return Err(anyhow::anyhow!("el disco supera el tamaño máximo permitido").into());
    }
    let mut input = tokio::fs::File::open(&src)
        .await
        .map_err(|e| anyhow::anyhow!("abriendo disco de origen: {e}"))?;
    let mut header = [0u8; 4];
    input
        .read_exact(&mut header)
        .await
        .map_err(|_| anyhow::anyhow!("el archivo no es un disco qcow2 válido"))?;
    if header != *b"QFI\xfb" {
        return Err(anyhow::anyhow!("el archivo no es un disco qcow2 válido").into());
    }
    let tmp = disk.with_extension("qcow2.install");
    let _ = tokio::fs::remove_file(&tmp).await;
    let mut out = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| anyhow::anyhow!("creando temporal de disco: {e}"))?;
    if let Err(e) = out.write_all(&header).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("escribiendo disco: {e}").into());
    }
    let copied = match tokio::io::copy(&mut input, &mut out).await {
        Ok(bytes) => bytes,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(anyhow::anyhow!("copiando disco: {e}").into());
        }
    };
    out.flush().await.ok();
    drop(out);
    drop(input);
    if let Err(e) = tokio::fs::rename(&tmp, &disk).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(anyhow::anyhow!("instalando disco: {e}").into());
    }
    Ok(Json(json!({
        "name": body.vm,
        "path": body.path,
        "bytes": copied + 4,
        "installed": true,
    })))
}

/* ---------------- plugins de integración ---------------- */

async fn list_plugins(State(app): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "plugins": app.plugins.list(),
        "dirs": app.plugins.dirs(),
    }))
}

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

#[derive(Deserialize)]
struct RunPluginBody {
    action: String,
    lab_id: String,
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

/// Lanza una acción de plugin contra un laboratorio, valida el objetivo y
/// registra la ejecución en la auditoría del laboratorio.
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

    let runtime = app.manager.lab_runtime(&body.lab_id).await?;
    let state = app.manager.state(&body.lab_id).await?;

    let (target_kind, target_name) = resolve_plugin_target(body.target.as_ref(), &state)?;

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

#[derive(Deserialize)]
struct PluginJobsQuery {
    lab_id: Option<String>,
}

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

async fn list_labs(State(app): State<Arc<AppState>>) -> Json<Vec<LabSummary>> {
    Json(app.manager.list().await)
}

#[derive(Deserialize)]
struct CreateLabBody {
    name: String,
    /// Tipo de laboratorio (`high_level`, `low_level` o `realistic`); si falta,
    /// se usa `high_level` para conservar el contrato anterior.
    #[serde(default)]
    lab_type: Option<String>,
}

/// Convierte el campo opcional `lab_type` de la API en un [`LabType`] validado.
fn parse_lab_type_field(raw: Option<&str>) -> ApiResult<LabType> {
    match raw {
        None => Ok(LabType::HighLevel),
        Some(value) => LabType::parse(value).ok_or_else(|| {
            anyhow::anyhow!(
                "tipo de laboratorio inválido «{value}»; usa high_level, low_level o realistic"
            )
            .into()
        }),
    }
}

async fn create_lab(
    State(app): State<Arc<AppState>>,
    Json(body): Json<CreateLabBody>,
) -> ApiResult<Json<LabSummary>> {
    app.auth.touch();
    let lab_type = parse_lab_type_field(body.lab_type.as_deref())?;
    Ok(Json(
        app.manager.create_with_type(&body.name, lab_type).await?,
    ))
}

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

async fn lab_state(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<LabState>> {
    require_id(&id)?;
    Ok(Json(app.manager.state(&id).await?))
}

async fn export_lab(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    app.auth.touch();
    require_id(&id)?;
    let value = app.manager.export_lab(&id).await?;
    let body = serde_json::to_vec_pretty(&value)?;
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

#[derive(Deserialize)]
struct ImportBody {
    name: Option<String>,
    #[serde(default)]
    lab_type: Option<String>,
    config: LabConfig,
}

async fn import_lab(
    State(app): State<Arc<AppState>>,
    Json(body): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    let name = body
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Laboratorio importado".to_string());
    let lab_type = parse_lab_type_field(body.lab_type.as_deref())?;
    let (summary, warnings) = app
        .manager
        .create_from_config_with_type(&name, &body.config, lab_type)
        .await?;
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

async fn list_topology_snapshots(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let _ = app.manager.lab_dir(&id).await?;
    let snaps = app.manager.list_topology(&id).await;
    Ok(Json(json!({ "snapshots": snaps })))
}

#[derive(Deserialize)]
struct TopologySnapBody {
    name: String,
}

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

async fn restore_topology_snapshot(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    let (summary, warnings) = app.manager.restore_topology(&id, &name).await?;
    Ok(Json(json!({ "lab": summary, "warnings": warnings })))
}

async fn create_uplink(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<UplinkRequest>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    match app.manager.uplink(&id, body).await {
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
            Err(err.into())
        }
    }
}

async fn delete_uplink(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    app.auth.touch();
    require_id(&id)?;
    let detail = app.manager.disable_uplink(&id).await?;
    let _ = app
        .manager
        .request(
            &id,
            Request::Record {
                action: "uplink-disable".into(),
                ok: true,
                detail: detail.clone(),
            },
            Duration::from_secs(4),
        )
        .await;
    Ok(Json(json!({ "ok": true, "detail": detail })))
}

/* ---------------- topología lógica, cables y routers ---------------- */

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

#[derive(Deserialize)]
struct NodeAppearanceBody {
    #[serde(default)]
    color: String,
    #[serde(default)]
    icon: String,
}

async fn set_node_appearance(
    State(app): State<Arc<AppState>>,
    Path((id, node)): Path<(String, String)>,
    Json(body): Json<NodeAppearanceBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetNodeAppearance {
                node,
                color: body.color,
                icon: body.icon,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct NodeRenameBody {
    name: String,
}

async fn rename_node(
    State(app): State<Arc<AppState>>,
    Path((id, node)): Path<(String, String)>,
    Json(body): Json<NodeRenameBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::RenameNode {
                node,
                name: body.name,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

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

#[derive(Deserialize)]
struct RouterConfigBody {
    config: RouterConfig,
    #[serde(default)]
    ports: Vec<RouterPortConfig>,
}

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

#[derive(Deserialize)]
struct CableBody {
    a: CableEndpoint,
    b: CableEndpoint,
}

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
    // En un laboratorio realista, el cable nuevo recibe un medio inicial
    // inferido de los conectores declarados y queda listo para editar su ruta.
    if app.manager.lab_type(&id).await == Some(LabType::Realistic) {
        if let Some(cable_id) = value.get("id").and_then(Value::as_str).map(str::to_string) {
            let state = app.manager.state(&id).await?;
            if !state.logical.realistic.cables.contains_key(&cable_id) {
                let Some(cable) = state
                    .logical
                    .cables
                    .iter()
                    .find(|c| c.id == cable_id)
                    .cloned()
                else {
                    return Ok(Json(value));
                };
                let connector_of = |endpoint: &CableEndpoint| {
                    state
                        .logical
                        .nodes
                        .iter()
                        .find(|n| n.id == endpoint.node)
                        .and_then(|n| n.ports.iter().find(|p| p.id == endpoint.port))
                        .and_then(|p| p.connector)
                };
                let ca = connector_of(&cable.a);
                let cb = connector_of(&cable.b);
                let Some(medium) = crate::realistic::default_medium_for_connectors(ca, cb) else {
                    let _ = app
                        .manager
                        .request(
                            &id,
                            Request::DisconnectCable {
                                id: cable_id.clone(),
                            },
                            ACTION_TIMEOUT,
                        )
                        .await;
                    return Err(anyhow::anyhow!(
                        "los conectores declarados en ambos puertos no son compatibles con ningún medio del catálogo"
                    )
                    .into());
                };
                let mut plan = state.logical.realistic.clone();
                plan.cables.insert(
                    cable_id.clone(),
                    CableInstall {
                        medium,
                        ..CableInstall::default()
                    },
                );
                if let Err(err) = app
                    .manager
                    .request(
                        &id,
                        Request::SetRealisticPlan { plan, force: true },
                        Duration::from_secs(10),
                    )
                    .await
                {
                    let _ = app
                        .manager
                        .request(
                            &id,
                            Request::DisconnectCable {
                                id: cable_id.clone(),
                            },
                            ACTION_TIMEOUT,
                        )
                        .await;
                    return Err(err.into());
                }
            }
        }
    }
    Ok(Json(value))
}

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

#[derive(Deserialize)]
struct LayoutBody {
    view: String,
    positions: HashMap<String, Position>,
}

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

#[derive(Deserialize)]
struct RealisticPlanBody {
    plan: RealisticPlan,
    #[serde(default)]
    force: bool,
}

/// Persiste el plano físico 2D del laboratorio realista (escala, paredes,
/// rutas, conectores y costos) tras validarlo en el supervisor.
async fn set_realistic_plan(
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<RealisticPlanBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetRealisticPlan {
                plan: body.plan,
                force: body.force,
            },
            Duration::from_secs(10),
        )
        .await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct PortConnectorBody {
    #[serde(default)]
    connector: Option<ConnectorKind>,
}

/// Declara el conector físico de un puerto lógico (`null` lo deja sin declarar).
async fn set_port_connector(
    State(app): State<Arc<AppState>>,
    Path((id, node, port)): Path<(String, String, String)>,
    Json(body): Json<PortConnectorBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetPortConnector {
                node,
                port,
                connector: body.connector,
            },
            Duration::from_secs(10),
        )
        .await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct MasterBody {
    master: Option<String>,
}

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

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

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

#[derive(Deserialize)]
struct LinkBody {
    name: String,
    peer: String,
}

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

#[derive(Deserialize)]
struct VlanBody {
    parent: String,
    id: u16,
    name: Option<String>,
}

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

#[derive(Deserialize, Default)]
struct StopBody {
    #[serde(default)]
    force: bool,
}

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

#[derive(Deserialize)]
struct AttachBody {
    bridge: String,
    #[serde(default)]
    nic: usize,
}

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

#[derive(Deserialize)]
struct IsoBody {
    iso: Option<String>,
}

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

async fn set_vm_config(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(config): Json<crate::protocol::VmConfigUpdate>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(&id, Request::SetVmConfig { name, config }, ACTION_TIMEOUT)
        .await?;
    Ok(Json(value))
}

async fn vm_shared_folders(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let config = app
        .manager
        .request(&id, Request::Config, ACTION_TIMEOUT)
        .await?;
    let vm = config
        .get("vms")
        .and_then(|v| v.as_array())
        .and_then(|vms| {
            vms.iter()
                .find(|vm| vm.get("name").and_then(|n| n.as_str()) == Some(name.as_str()))
        })
        .ok_or_else(|| anyhow::anyhow!("la VM {name} no existe"))?;
    Ok(Json(json!({
        "name": name,
        "shared_folders": vm.get("shared_folders").cloned().unwrap_or_else(|| json!([])),
    })))
}

#[derive(Deserialize)]
struct SharedFoldersBody {
    folders: Vec<crate::protocol::SharedFolder>,
}

async fn set_vm_shared_folders(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<SharedFoldersBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    let value = app
        .manager
        .request(
            &id,
            Request::SetVmSharedFolders {
                name,
                folders: body.folders,
            },
            ACTION_TIMEOUT,
        )
        .await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
struct DeleteVmQuery {
    keep_disk: Option<bool>,
}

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

#[derive(Deserialize)]
struct SerialQuery {
    tail: Option<usize>,
}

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

#[derive(Deserialize)]
struct SerialInputBody {
    data: String,
}

/// Envía texto a la consola serial de una VM en ejecución.
async fn send_vm_serial(
    State(app): State<Arc<AppState>>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<SerialInputBody>,
) -> ApiResult<Json<Value>> {
    require_id(&id)?;
    if !valid_vm_name(&name) {
        return Err(anyhow::anyhow!("nombre de VM inválido").into());
    }
    app.auth.touch();
    let bytes = app.manager.serial_send(&id, &name, &body.data).await?;
    Ok(Json(json!({ "ok": true, "bytes": bytes })))
}

/* ---------------- snapshots de VM ---------------- */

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

#[derive(Deserialize)]
struct SnapBody {
    name: String,
}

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
    let mut stream = body.into_data_stream();
    let mut total: u64 = 0;
    let mut header = Vec::new();
    let max: u64 = 600 * 1024 * 1024 * 1024;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| anyhow::anyhow!("subiendo disco: {e}"))?;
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
async fn ws_lab_shell(
    ws: WebSocketUpgrade,
    State(app): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    require_id(&id).ok();
    app.auth.touch();
    let dir = match app.manager.lab_dir(&id).await {
        Ok(d) => d,
        Err(err) => return (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    };
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, dir.join("shell.sock"), app, true).await;
    })
}

/// WebSocket del shell interactivo dentro del netns de un router.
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
    let sock = dir.join("routers").join(&name).join("shell.sock");
    if !sock.exists() {
        return (
            StatusCode::CONFLICT,
            "el router netns no está en ejecución (shell no disponible)",
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| async move {
        bridge_unix(socket, sock, app, true).await;
    })
}

/// WebSocket de la consola serial de una VM (socket `term.sock` del supervisor).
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
        bridge_unix(socket, sock, app, false).await;
    })
}

/// WebSocket de la pantalla VNC de una VM (socket `vnc.sock` de QEMU).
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
        bridge_unix(socket, sock, app, false).await;
    })
}

/// WebSocket del shell del host; el middleware ya exigió `?confirm=host`.
async fn ws_host_shell(ws: WebSocketUpgrade, State(app): State<Arc<AppState>>) -> Response {
    app.auth.touch();
    ws.on_upgrade(move |socket| async move {
        host_shell_session(socket, app).await;
    })
}

/// Puente bidireccional WebSocket ↔ socket Unix (shell del lab, serial, VNC).
///
/// Con `shell_framed` el sentido cliente → Unix usa el protocolo de tramas
/// [`ShellFrame`] (datos y redimensionado del PTY); el resto de sockets
/// (serial, VNC) reenvían los bytes tal cual.
async fn bridge_unix(mut ws: WebSocket, path: PathBuf, app: Arc<AppState>, shell_framed: bool) {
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
                        let ok = if shell_framed {
                            wr.write_all(&encode_shell_data(text.as_bytes())).await.is_ok()
                        } else {
                            wr.write_all(text.as_bytes()).await.is_ok()
                        };
                        if !ok { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Binary(data))) => {
                        let ok = if shell_framed {
                            wr.write_all(&encode_shell_data(&data)).await.is_ok()
                        } else {
                            wr.write_all(&data).await.is_ok()
                        };
                        if !ok { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if shell_framed {
                            if let Some((cols, rows)) = decode_resize_ping(&payload) {
                                if wr.write_all(&encode_shell_resize(cols, rows)).await.is_err() {
                                    break;
                                }
                            }
                        }
                        let _ = ws_tx.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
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
async fn host_shell_session(mut ws: WebSocket, app: Arc<AppState>) {
    use std::io::{Read as _, Write as _};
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
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
        return;
    }

    let mut reader = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut writer = match pty.master.try_clone() {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut child = pty.child;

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
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    enum HostInput {
        Data(Vec<u8>),
        Resize { cols: u16, rows: u16 },
    }
    let (in_tx, mut in_rx) = tokio::sync::mpsc::channel::<HostInput>(64);
    std::thread::spawn(move || {
        while let Some(input) = in_rx.blocking_recv() {
            match input {
                HostInput::Data(data) => {
                    if writer.write_all(&data).is_err() {
                        break;
                    }
                }
                HostInput::Resize { cols, rows } => {
                    if let Err(err) = crate::pty::set_winsize(&writer, cols, rows) {
                        tracing::debug!("no se pudo redimensionar la PTY del host: {err}");
                    }
                }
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
                        if in_tx.send(HostInput::Data(text.as_bytes().to_vec())).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if in_tx.send(HostInput::Data(data.to_vec())).await.is_err() { break; }
                        app.auth.touch();
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if let Some((cols, rows)) = decode_resize_ping(&payload) {
                            if in_tx.send(HostInput::Resize { cols, rows }).await.is_err() { break; }
                        }
                        let _ = ws_tx.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
    drop(in_tx);
    let _ = ws_tx.send(Message::Close(None)).await;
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

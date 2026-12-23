//! Cliente HTTP compartido de la API local (`127.0.0.1:<port>`).
//!
//! Lo usan el frontend nativo y el servidor MCP por stdio: ambos hablan con el
//! mismo backend Axum que la UI web, se autentican con el token de sesión de
//! `<home>/session.token` en la cabecera `x-netlab-token` y comparten
//! contrato, validación y manejo de errores.
//!
//! Si el backend rota el token por caducidad (HTTP 401), el cliente relee el
//! archivo de token y reintenta una sola vez. Las funciones de alto nivel
//! devuelven `Result<_, String>` con mensajes en español listos para mostrar
//! o devolver al agente.
//!
//! # Conceptos de Rust usados aquí
//!
//! - `Result<T, E>` representa una operación que puede fallar. El operador `?`
//!   desempaqueta el `Ok` y, si es `Err`, devuelve ese error al llamador
//!   (si el tipo de error coincide o puede convertirse con `From`).
//! - `Arc<Mutex<String>>` comparte el token en memoria entre hilos: `Arc`
//!   permite tener varias copias del mismo dato y `Mutex` garantiza que solo
//!   un hilo lo lea o modifique a la vez.
//! - Los métodos `upload_*` y `download_disk_file` mueven los bytes como
//!   flujo (`File`/`Read`), sin cargar el archivo completo en RAM.
//! - Los errores HTTP se normalizan a `Err("status|mensaje")` en las funciones
//!   internas para poder distinguir un 401 de otros fallos y reintentar.

use crate::protocol::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Respuesta de `GET /api/settings`.
#[derive(Debug, Clone, Deserialize)]
pub struct SettingsResponse {
    pub iso_dir: Option<String>,
    /// Acento visual guardado para el frontend nativo; ausente = `neutral`.
    #[serde(default)]
    pub ui_accent: Option<String>,
}

/// Respuesta de `GET /api/preflight`.
#[derive(Debug, Clone, Deserialize)]
pub struct PreflightResponse {
    pub checks: Vec<crate::preflight::Check>,
    pub all_required_ok: bool,
}

/// Respuesta de `GET /api/plugins`.
#[derive(Debug, Clone, Deserialize)]
pub struct PluginsResponse {
    pub plugins: Vec<crate::plugins::PluginInfo>,
    #[serde(default)]
    pub dirs: Vec<String>,
}

/// Respuesta de `GET /api/plugins/jobs`.
#[derive(Debug, Clone, Deserialize)]
pub struct JobsResponse {
    pub jobs: Vec<crate::plugins::PluginJob>,
}

/// Respuesta de `GET /api/labs/{id}/topology-snapshots`.
#[derive(Debug, Clone, Deserialize)]
pub struct TopologySnapsResponse {
    pub snapshots: Vec<crate::manager::TopologySnapshotSummary>,
}

/// Respuesta de `GET /api/labs/{id}/vms/{vm}/snapshots`.
#[derive(Debug, Clone, Deserialize)]
pub struct SnapshotsResponse {
    #[serde(default)]
    pub snapshots: Vec<String>,
}

/// Cliente clonable y seguro entre hilos para la API local.
#[derive(Clone)]
pub struct ApiClient {
    /// URL base sin barra final, por ejemplo `http://127.0.0.1:8787`.
    base: String,
    /// Ruta al archivo de sesión desde donde se relee el token tras un 401.
    token_path: PathBuf,
    /// Token vigente compartido entre clones e hilos. Se protege con
    /// `Arc<Mutex<..>>` porque `ApiClient` se clona y usa desde varios hilos.
    token: Arc<Mutex<String>>,
    /// Agente HTTP de `ureq` con timeouts propios; reutilizarlo permite
    /// mantener conexiones y centralizar los límites de espera.
    agent: ureq::Agent,
}

impl ApiClient {
    /// Crea el cliente leyendo el token inicial de `token_path`.
    pub fn new(base: impl Into<String>, token_path: PathBuf) -> Result<Self, String> {
        let token = read_token(&token_path)?;
        Ok(Self::with_token(base, token_path, token))
    }

    /// Crea el cliente sin leer el token todavía; lo carga en la primera
    /// petición. Útil para procesos que deben seguir vivos aunque falte el
    /// archivo de sesión (el servidor MCP responde el error por herramienta).
    pub fn new_lazy(base: impl Into<String>, token_path: PathBuf) -> Self {
        Self::with_token(base, token_path, String::new())
    }

    /// Construye el agente HTTP con timeouts acotados: conectar (3 s) es una
    /// operación a `127.0.0.1`; leer y escribir (45 s) cubren respuestas lentas
    /// o transferencias grandes sin colgar la UI indefinidamente.
    fn with_token(base: impl Into<String>, token_path: PathBuf, token: String) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout_read(Duration::from_secs(45))
            .timeout_write(Duration::from_secs(45))
            .build();
        Self {
            base: base.into().trim_end_matches('/').to_string(),
            token_path,
            token: Arc::new(Mutex::new(token)),
            agent,
        }
    }

    /// URL base, por ejemplo `http://127.0.0.1:8787`.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Token vigente en memoria (para abrir WebSockets con `?token=`).
    /// Si el mutex quedó envenenado por un pánico previo, devuelve vacío.
    pub fn token(&self) -> String {
        self.token.lock().map(|t| t.clone()).unwrap_or_default()
    }

    /// Token vigente; si aún no se cargó (cliente perezoso), lo lee de disco.
    fn ensure_token(&self) -> Result<String, String> {
        let token = self.token();
        if token.is_empty() {
            self.reload_token()
        } else {
            Ok(token)
        }
    }

    /// Comprueba `/api/health` sin autenticación (sirve para detectar un serve).
    pub fn health_at(base: &str) -> Result<Value, String> {
        let url = format!("{}/api/health", base.trim_end_matches('/'));
        let resp = ureq::get(&url)
            .timeout(Duration::from_secs(2))
            .call()
            .map_err(|e| format!("backend no disponible: {e}"))?;
        resp.into_json::<Value>()
            .map_err(|e| format!("respuesta de health inválida: {e}"))
    }

    /// Comprueba que el backend en `base` acepte el token de `token_path`
    /// haciendo una petición autenticada mínima (`GET /api/labs`). Sirve para
    /// distinguir un backend propio de otro que escuche en el mismo puerto
    /// con un `--home`/usuario distinto.
    pub fn verify_access(base: &str, token_path: &Path) -> Result<(), String> {
        let client = Self::new(base, token_path.to_path_buf())?;
        client.list_labs().map(|_| ())
    }

    /// Token vigente leído de disco (útil tras un 401 o para reconectar).
    /// Actualiza la copia compartida en memoria solo si el mutex se puede
    /// bloquear; el token recién leído es el que se devuelve igualmente.
    fn reload_token(&self) -> Result<String, String> {
        let token = read_token(&self.token_path)?;
        if let Ok(mut guard) = self.token.lock() {
            *guard = token.clone();
        }
        Ok(token)
    }

    /// Envía una petición HTTP y devuelve `(status, JSON)` sea cual sea el
    /// código; solo los fallos de transporte o de token son `Err`.
    ///
    /// `ureq` trata los códigos 4xx/5xx como `Error::Status`, así que aquí se
    /// recuperan como respuesta normal para que el llamador decida. Solo
    /// `Error::Transport` (conexión rechazada, timeout, etc.) se convierte en
    /// `Err`. Si el cuerpo no es JSON válido se conserva como texto.
    fn send_once(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: &str,
    ) -> Result<(u16, Value), String> {
        let url = format!("{}{}", self.base, path);
        let mut req = self.agent.request(method, &url);
        if !token.is_empty() {
            req = req.set("x-netlab-token", token);
        }
        let result = match body {
            Some(value) => req
                .set("content-type", "application/json")
                .send_json(value.clone()),
            None => req.call(),
        };
        // `ureq::Error::Status` trae el código y la respuesta; se tratan igual
        // que una respuesta 2xx para no perder el cuerpo de error de la API.
        let (status, resp) = match result {
            Ok(resp) => (resp.status(), resp),
            Err(ureq::Error::Status(code, resp)) => (code, resp),
            Err(ureq::Error::Transport(err)) => {
                return Err(format!("no se pudo contactar con el backend: {err}"));
            }
        };
        let text = resp.into_string().unwrap_or_default();
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        Ok((status, value))
    }

    /// Ejecuta una petición con el token indicado y convierte los códigos no
    /// 2xx en `Err("status|mensaje")` (contrato interno del cliente).
    /// El mensaje se toma del campo JSON `error` del backend si existe.
    fn request_once(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        token: &str,
    ) -> Result<(u16, Value), String> {
        let (status, value) = self.send_once(method, path, body, token)?;
        if (200..300).contains(&status) {
            Ok((status, value))
        } else {
            let message = value
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {status}"));
            Err(format!("{status}|{message}"))
        }
    }

    /// Petición de bajo nivel para el servidor MCP: devuelve `(status, JSON)`
    /// tal cual sin convertir los non-2xx en error, reintentando una vez si el
    /// token rotó tras un 401.
    pub fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        let token = self.ensure_token()?;
        let (status, value) = self.send_once(method, path, body, &token)?;
        // Solo reintenta si el backend respondió 401 y el token en disco de
        // verdad cambió (no tiene sentido repetir con el mismo token).
        if status == 401 {
            let fresh = self.reload_token()?;
            if fresh != token {
                return self.send_once(method, path, body, &fresh);
            }
        }
        Ok((status, value))
    }

    /// Petición con autenticación, recarga de token y errores legibles.
    /// Si el primer intento recibe un 401, relee el token del disco y reintenta
    /// una sola vez cuando éste haya cambiado; si sigue fallando, devuelve un
    /// mensaje que sugiere pulsar «Reconectar».
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let token = self.ensure_token()?;
        match self.request_once(method, path, body, &token) {
            Ok((_, value)) => Ok(value),
            Err(err) => {
                let (code, message) = split_status_error(&err);
                if code == 401 {
                    let fresh = self.reload_token()?;
                    if fresh != token {
                        match self.request_once(method, path, body, &fresh) {
                            Ok((_, value)) => return Ok(value),
                            Err(err) => return Err(clean_error(&err)),
                        }
                    }
                    return Err(format!(
                        "sesión caducada o token inválido: {message}. Si el backend se reinició, pulsa Reconectar."
                    ));
                }
                Err(message)
            }
        }
    }

    /// `GET` con deserialización tipada.
    /// `T` debe implementar `DeserializeOwned` (se puede construir desde JSON
    /// sin referencias prestadas) y aquí se convierte el `Value` en `T`.
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let value = self.request("GET", path, None)?;
        serde_json::from_value(value).map_err(|e| format!("respuesta inesperada de {path}: {e}"))
    }

    /// `POST` con cuerpo JSON y deserialización tipada.
    pub fn post<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T, String> {
        let value = self.request("POST", path, Some(&body))?;
        serde_json::from_value(value).map_err(|e| format!("respuesta inesperada de {path}: {e}"))
    }

    /// `POST` sin interés en el cuerpo de respuesta.
    pub fn post_ok(&self, path: &str, body: Value) -> Result<Value, String> {
        self.request("POST", path, Some(&body))
    }

    /// `DELETE` sin cuerpo de interés.
    pub fn delete_ok(&self, path: &str) -> Result<Value, String> {
        self.request("DELETE", path, None)
    }

    /* ---------------- atajos de la API ---------------- */
    // Métodos finos que construyen la ruta y el cuerpo JSON de cada endpoint.
    // Todos los segmentos dinámicos se codifican con `enc` para evitar que un
    // id o nombre con `/`, `?` o espacios altere la URL.

    pub fn list_labs(&self) -> Result<Vec<LabSummary>, String> {
        self.get("/api/labs")
    }

    pub fn create_lab(&self, name: &str) -> Result<LabSummary, String> {
        self.post("/api/labs", json!({ "name": name }))
    }

    pub fn delete_lab(&self, id: &str) -> Result<Value, String> {
        self.delete_ok(&format!("/api/labs/{}", enc(id)))
    }

    pub fn lab_state(&self, id: &str) -> Result<LabState, String> {
        self.get(&format!("/api/labs/{}/state", enc(id)))
    }

    pub fn export_lab(&self, id: &str) -> Result<Value, String> {
        self.get(&format!("/api/labs/{}/export", enc(id)))
    }

    pub fn import_lab(&self, name: &str, config: Value) -> Result<Value, String> {
        self.post(
            "/api/labs/import",
            json!({ "name": name, "config": config }),
        )
    }

    pub fn settings(&self) -> Result<SettingsResponse, String> {
        self.get("/api/settings")
    }

    pub fn set_iso_dir(&self, iso_dir: Option<String>) -> Result<Value, String> {
        self.post("/api/settings", json!({ "iso_dir": iso_dir }))
    }

    /// Guarda solo el acento visual del frontend nativo sin tocar `iso_dir`.
    pub fn set_ui_accent(&self, accent: &str) -> Result<Value, String> {
        self.post("/api/settings", json!({ "ui_accent": accent }))
    }

    pub fn isos(&self) -> Result<crate::settings::IsoListing, String> {
        self.get("/api/isos")
    }

    pub fn preflight(&self) -> Result<PreflightResponse, String> {
        self.get("/api/preflight")
    }

    pub fn topology_snapshots(
        &self,
        id: &str,
    ) -> Result<Vec<crate::manager::TopologySnapshotSummary>, String> {
        let res: TopologySnapsResponse =
            self.get(&format!("/api/labs/{}/topology-snapshots", enc(id)))?;
        Ok(res.snapshots)
    }

    pub fn save_topology_snapshot(&self, id: &str, name: &str) -> Result<Value, String> {
        self.post(
            &format!("/api/labs/{}/topology-snapshots", enc(id)),
            json!({ "name": name }),
        )
    }

    pub fn restore_topology_snapshot(&self, id: &str, name: &str) -> Result<Value, String> {
        self.post(
            &format!(
                "/api/labs/{}/topology-snapshots/{}/restore",
                enc(id),
                enc(name)
            ),
            json!({}),
        )
    }

    pub fn plugins(&self) -> Result<PluginsResponse, String> {
        self.get("/api/plugins")
    }

    pub fn plugin_jobs(&self, lab_id: &str) -> Result<Vec<crate::plugins::PluginJob>, String> {
        let res: JobsResponse = self.get(&format!("/api/plugins/jobs?lab_id={}", enc(lab_id)))?;
        Ok(res.jobs)
    }

    pub fn run_plugin(
        &self,
        plugin_id: &str,
        action: &str,
        lab_id: &str,
        target_kind: &str,
        target_name: &str,
    ) -> Result<Value, String> {
        let target = if target_kind == "lab" {
            json!({ "kind": "lab" })
        } else {
            json!({ "kind": target_kind, "name": target_name })
        };
        self.post(
            &format!("/api/plugins/{}/run", enc(plugin_id)),
            json!({ "action": action, "lab_id": lab_id, "target": target }),
        )
    }

    pub fn cancel_plugin_job(&self, job_id: &str) -> Result<Value, String> {
        self.post(
            &format!("/api/plugins/jobs/{}/cancel", enc(job_id)),
            json!({}),
        )
    }

    pub fn add_bridge(&self, lab: &str, name: &str) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/bridges", enc(lab)),
            json!({ "name": name }),
        )
    }

    pub fn delete_bridge(&self, lab: &str, name: &str) -> Result<Value, String> {
        self.delete_ok(&format!("/api/labs/{}/bridges/{}", enc(lab), enc(name)))
    }

    pub fn add_link(&self, lab: &str, name: &str, peer: &str) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/links", enc(lab)),
            json!({ "name": name, "peer": peer }),
        )
    }

    pub fn delete_link(&self, lab: &str, name: &str) -> Result<Value, String> {
        self.delete_ok(&format!("/api/labs/{}/links/{}", enc(lab), enc(name)))
    }

    pub fn add_vlan(&self, lab: &str, parent: &str, id: u16) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/vlans", enc(lab)),
            json!({ "parent": parent, "id": id, "name": null }),
        )
    }

    pub fn set_master(
        &self,
        lab: &str,
        iface: &str,
        master: Option<&str>,
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/interfaces/{}/master", enc(lab), enc(iface)),
            json!({ "master": master }),
        )
    }

    pub fn create_uplink(
        &self,
        lab: &str,
        nat: bool,
        host_if: Option<String>,
        l2: bool,
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/uplink", enc(lab)),
            json!({ "nat": nat, "host_if": host_if, "l2": l2 }),
        )
    }

    pub fn add_vm(&self, lab: &str, spec: &VmSpec) -> Result<Value, String> {
        let body = serde_json::to_value(spec).map_err(|e| e.to_string())?;
        self.post_ok(&format!("/api/labs/{}/vms", enc(lab)), body)
    }

    pub fn delete_vm(&self, lab: &str, name: &str, keep_disk: bool) -> Result<Value, String> {
        self.delete_ok(&format!(
            "/api/labs/{}/vms/{}?keep_disk={}",
            enc(lab),
            enc(name),
            if keep_disk { "true" } else { "false" }
        ))
    }

    pub fn vm_action(&self, lab: &str, name: &str, action: &str) -> Result<Value, String> {
        let body = if action == "stop" {
            json!({ "force": false })
        } else {
            json!({})
        };
        self.post_ok(
            &format!("/api/labs/{}/vms/{}/{}", enc(lab), enc(name), action),
            body,
        )
    }

    pub fn stop_vm_force(&self, lab: &str, name: &str) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/vms/{}/stop", enc(lab), enc(name)),
            json!({ "force": true }),
        )
    }

    pub fn attach_vm(
        &self,
        lab: &str,
        name: &str,
        bridge: &str,
        nic: usize,
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/vms/{}/attach", enc(lab), enc(name)),
            json!({ "bridge": bridge, "nic": nic }),
        )
    }

    pub fn set_vm_iso(&self, lab: &str, name: &str, iso: Option<&str>) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/vms/{}/iso", enc(lab), enc(name)),
            json!({ "iso": iso }),
        )
    }

    pub fn snapshots(&self, lab: &str, vm: &str) -> Result<Vec<String>, String> {
        let res: SnapshotsResponse =
            self.get(&format!("/api/labs/{}/vms/{}/snapshots", enc(lab), enc(vm)))?;
        Ok(res.snapshots)
    }

    pub fn create_snapshot(&self, lab: &str, vm: &str, name: &str) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/vms/{}/snapshots", enc(lab), enc(vm)),
            json!({ "name": name }),
        )
    }

    pub fn restore_snapshot(&self, lab: &str, vm: &str, name: &str) -> Result<Value, String> {
        self.post_ok(
            &format!(
                "/api/labs/{}/vms/{}/snapshots/{}/restore",
                enc(lab),
                enc(vm),
                enc(name)
            ),
            json!({}),
        )
    }

    pub fn delete_snapshot(&self, lab: &str, vm: &str, name: &str) -> Result<Value, String> {
        self.delete_ok(&format!(
            "/api/labs/{}/vms/{}/snapshots/{}",
            enc(lab),
            enc(vm),
            enc(name)
        ))
    }

    pub fn create_node(&self, lab: &str, req: &NodeCreateRequest) -> Result<Value, String> {
        let body = serde_json::to_value(req).map_err(|e| e.to_string())?;
        self.post_ok(&format!("/api/labs/{}/nodes", enc(lab)), body)
    }

    pub fn delete_node(&self, lab: &str, node: &str) -> Result<Value, String> {
        self.delete_ok(&format!("/api/labs/{}/nodes/{}", enc(lab), enc(node)))
    }

    pub fn add_node_port(&self, lab: &str, node: &str) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/nodes/{}/ports", enc(lab), enc(node)),
            json!({}),
        )
    }

    pub fn delete_node_port(&self, lab: &str, node: &str, port: &str) -> Result<Value, String> {
        self.delete_ok(&format!(
            "/api/labs/{}/nodes/{}/ports/{}",
            enc(lab),
            enc(node),
            enc(port)
        ))
    }

    pub fn connect_cable(
        &self,
        lab: &str,
        a: &CableEndpoint,
        b: &CableEndpoint,
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/cables", enc(lab)),
            json!({ "a": a, "b": b }),
        )
    }

    pub fn disconnect_cable(&self, lab: &str, cable: &str) -> Result<Value, String> {
        self.delete_ok(&format!("/api/labs/{}/cables/{}", enc(lab), enc(cable)))
    }

    pub fn configure_router(
        &self,
        lab: &str,
        node: &str,
        config: &RouterConfig,
        ports: &[RouterPortConfig],
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/nodes/{}/config", enc(lab), enc(node)),
            json!({ "config": config, "ports": ports }),
        )
    }

    pub fn set_layout(
        &self,
        lab: &str,
        view: &str,
        positions: &HashMap<String, Position>,
    ) -> Result<Value, String> {
        self.post_ok(
            &format!("/api/labs/{}/layout", enc(lab)),
            json!({ "view": view, "positions": positions }),
        )
    }

    /// Sube un archivo local al directorio de ISOs configurado (`POST /api/isos/upload`).
    /// El cuerpo se envía en streaming desde disco para no cargar la imagen en memoria.
    pub fn upload_iso_file(&self, source: &Path, overwrite: bool) -> Result<Value, String> {
        // El nombre del archivo viaja como query (`name=`), no se deriva ninguna
        // ruta del servidor a partir de la ruta local completa.
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("ruta de archivo inválida: {}", source.display()))?;
        let path = format!(
            "/api/isos/upload?name={}{}",
            enc(name),
            if overwrite { "&overwrite=true" } else { "" }
        );
        self.upload_file("POST", &path, source)
    }

    /// Restaura el disco qcow2 de una VM detenida subiendo un archivo local
    /// (`PUT /api/labs/{id}/vms/{name}/disk`).
    pub fn upload_disk_file(&self, lab: &str, vm: &str, source: &Path) -> Result<Value, String> {
        let path = format!("/api/labs/{}/vms/{}/disk", enc(lab), enc(vm));
        self.upload_file("PUT", &path, source)
    }

    /// Descarga el disco qcow2 de una VM a `target` (`GET .../disk?token=`).
    /// Escribe en un temporal contiguo y lo renombra atómicamente al terminar.
    ///
    /// Si la descarga falla a mitad, se borra el temporal y `target` no se
    /// toca; así nunca queda un disco a medio escribir con el nombre final.
    /// El token va también en la query porque el navegador/descarga directa no
    /// siempre puede añadir cabeceras; la cabecera `x-netlab-token` se envía
    /// igualmente para el contrato normal de la API.
    pub fn download_disk_file(&self, lab: &str, vm: &str, target: &Path) -> Result<u64, String> {
        // Enum local para que el cierre `attempt` devuelva un resultado
        // distinguible: éxito con la respuesta abierta, 401 reintentable o
        // error ya formateado.
        enum Attempt {
            Ok(Box<ureq::Response>),
            Unauthorized,
            Failed(String),
        }
        // Intenta la petición con un token concreto. `Box` guarda la respuesta
        // (de tamaño grande) fuera de la pila del enum.
        let attempt = |token: &str| -> Attempt {
            let url = format!(
                "{}/api/labs/{}/vms/{}/disk?token={}",
                self.base,
                enc(lab),
                enc(vm),
                enc(token)
            );
            match self.agent.get(&url).set("x-netlab-token", token).call() {
                Ok(resp) => Attempt::Ok(Box::new(resp)),
                Err(ureq::Error::Status(401, _)) => Attempt::Unauthorized,
                Err(ureq::Error::Status(status, resp)) => {
                    let text = resp.into_string().unwrap_or_default();
                    let msg = serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                        .unwrap_or_else(|| format!("HTTP {status}"));
                    Attempt::Failed(msg)
                }
                Err(ureq::Error::Transport(err)) => {
                    Attempt::Failed(format!("descargando disco: {err}"))
                }
            }
        };
        let token = self.ensure_token()?;
        let resp = match attempt(&token) {
            Attempt::Ok(resp) => resp,
            // Igual que en `request`: si fue 401, relee el token y reintenta una vez.
            Attempt::Unauthorized => {
                let fresh = self.reload_token()?;
                match attempt(&fresh) {
                    Attempt::Ok(resp) => resp,
                    Attempt::Unauthorized => return Err("sesión caducada (HTTP 401)".into()),
                    Attempt::Failed(err) => return Err(err),
                }
            }
            Attempt::Failed(err) => return Err(err),
        };
        // Escribe primero en `<target>.download` y copia en streaming del
        // lector de la respuesta al archivo; no se materializa el disco en RAM.
        let tmp = PathBuf::from(format!("{}.download", target.display()));
        let mut out =
            fs::File::create(&tmp).map_err(|e| format!("creando {}: {e}", tmp.display()))?;
        let copied = std::io::copy(&mut (*resp).into_reader(), &mut out)
            .map_err(|e| format!("descargando disco a {}: {e}", target.display()));
        if let Err(err) = copied {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(e) = out.flush() {
            let _ = fs::remove_file(&tmp);
            return Err(format!("escribiendo {}: {e}", target.display()));
        }
        // Cerrar el archivo antes de renombrar evita dejar datos en búfer.
        drop(out);
        if let Err(e) = fs::rename(&tmp, target) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("renombrando {}: {e}", target.display()));
        }
        Ok(copied.unwrap_or(0))
    }

    /// Envía un archivo en streaming con autenticación y reintento tras 401.
    ///
    /// El `File` se abre dentro de cada intento (`attempt`) para poder
    /// reenviarlo desde el principio si hubo que reintentar el 401. Se declara
    /// `content-length` con el tamaño del archivo y `ureq` lee el `Read` directo
    /// al socket sin cargarlo en memoria.
    fn upload_file(&self, method: &str, path: &str, source: &Path) -> Result<Value, String> {
        let meta =
            fs::metadata(source).map_err(|e| format!("leyendo {}: {e}", source.display()))?;
        if !meta.is_file() {
            return Err(format!("no es un archivo regular: {}", source.display()));
        }
        let token = self.ensure_token()?;
        let attempt = |token: &str| -> Result<(u16, Value), String> {
            let file =
                fs::File::open(source).map_err(|e| format!("leyendo {}: {e}", source.display()))?;
            let url = format!("{}{}", self.base, path);
            let req = self
                .agent
                .request(method, &url)
                .set("x-netlab-token", token)
                .set("content-type", "application/octet-stream")
                .set("content-length", &meta.len().to_string());
            let result = req.send(file);
            let (status, resp) = match result {
                Ok(resp) => (resp.status(), resp),
                Err(ureq::Error::Status(code, resp)) => (code, resp),
                Err(ureq::Error::Transport(err)) => {
                    return Err(format!("no se pudo subir el archivo: {err}"));
                }
            };
            let text = resp.into_string().unwrap_or_default();
            let value = if text.trim().is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).unwrap_or(Value::String(text))
            };
            Ok((status, value))
        };
        let (mut status, mut value) = attempt(&token)?;
        // Reintento único ante 401 si el token de disco cambió.
        if status == 401 {
            let fresh = self.reload_token()?;
            if fresh != token {
                (status, value) = attempt(&fresh)?;
            }
        }
        if (200..300).contains(&status) {
            Ok(value)
        } else {
            let msg = value
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status}"));
            Err(msg)
        }
    }

    /// URL de WebSocket con token para `/ws/...` en `127.0.0.1`.
    /// `strip_prefix` convierte `http://` en `ws://`; elige `?` o `&` según
    /// la ruta ya tenga parámetros y codifica el token con `enc`.
    pub fn ws_url(&self, path_and_query: &str) -> String {
        let base = self.base.strip_prefix("http://").unwrap_or(&self.base);
        let sep = if path_and_query.contains('?') {
            '&'
        } else {
            '?'
        };
        format!(
            "ws://{base}{path_and_query}{sep}token={}",
            enc(&self.token())
        )
    }
}

/// Lee y limpia el token de sesión de disco.
/// Recorta espacios/saltos de línea y rechaza un archivo vacío como error.
pub fn read_token(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| {
        format!(
            "no se pudo leer el token de sesión en {}: {e}",
            path.display()
        )
    })?;
    let token = text.trim().to_string();
    if token.is_empty() {
        return Err(format!("el token de sesión está vacío: {}", path.display()));
    }
    Ok(token)
}

/// Codifica un componente de ruta igual que `encodeURIComponent`.
/// Recorre los bytes UTF-8 y deja intactos `[A-Za-z0-9._~-]`; el resto se
/// convierte en `%XX` en hexadecimal mayúscula.
pub fn enc(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let c = *byte as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Separa el contrato interno `"status|mensaje"` en `(código, mensaje)`.
/// Si no hay `|` se devuelve `(0, error)` para tratarlo como fallo sin código.
fn split_status_error(err: &str) -> (u16, String) {
    match err.split_once('|') {
        Some((code, msg)) => (code.parse().unwrap_or(0), msg.to_string()),
        None => (0, err.to_string()),
    }
}

/// Quita el prefijo de estado y deja solo el mensaje legible.
fn clean_error(err: &str) -> String {
    split_status_error(err).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Servidor HTTP mínimo local que responde `responses` en orden (una
    /// conexión por respuesta) y entrega por canal la petición recibida:
    /// `(línea inicial, token, cuerpo)`.
    type RequestRecord = (String, String, Vec<u8>);

    fn stub_http(responses: Vec<(u16, Vec<u8>)>) -> (String, mpsc::Receiver<RequestRecord>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
        let addr = listener.local_addr().expect("dirección local");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().expect("conexión de prueba");
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos;
                    }
                    let n = stream.read(&mut tmp).expect("leer petición");
                    assert!(n > 0, "conexión cerrada antes de cabeceras");
                    buf.extend_from_slice(&tmp[..n]);
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let mut req_body = buf[header_end + 4..].to_vec();
                let len = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.eq_ignore_ascii_case("content-length") {
                            v.trim().parse::<usize>().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                while req_body.len() < len {
                    let n = stream.read(&mut tmp).expect("leer cuerpo");
                    assert!(n > 0, "cuerpo incompleto");
                    req_body.extend_from_slice(&tmp[..n]);
                }
                req_body.truncate(len);
                let line = head.lines().next().unwrap_or_default().to_string();
                let token = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.eq_ignore_ascii_case("x-netlab-token") {
                            Some(v.trim().to_string())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();
                tx.send((line, token, req_body)).unwrap();
                let reason = if (200..300).contains(&status) {
                    "OK"
                } else {
                    "Error"
                };
                let response_head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(response_head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });
        (format!("http://{addr}"), rx)
    }

    fn setup_client(name: &str) -> (ApiClient, PathBuf) {
        let dir = std::env::temp_dir().join(format!("netlab-client-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let token = dir.join("session.token");
        fs::write(&token, "tok-1\n").unwrap();
        let client = ApiClient::new("http://127.0.0.1:1", token).unwrap();
        (client, dir)
    }

    fn with_base(client: ApiClient, base: String) -> ApiClient {
        let token = client.token_path.clone();
        ApiClient::new(base, token).unwrap()
    }

    #[test]
    fn sube_iso_y_disco_en_streaming() {
        let (client, dir) = setup_client("subidas");
        let source = dir.join("imagen.iso");
        fs::write(&source, b"contenido ISO").unwrap();
        let (base, rx) = stub_http(vec![
            (200, br#"{"ok":true}"#.to_vec()),
            (200, br#"{"restored":true}"#.to_vec()),
        ]);
        let client = with_base(client, base);
        let value = client.upload_iso_file(&source, true).unwrap();
        assert_eq!(value["ok"], true);
        let (line, token, body) = rx.recv().unwrap();
        assert_eq!(
            line,
            "POST /api/isos/upload?name=imagen.iso&overwrite=true HTTP/1.1"
        );
        assert_eq!(token, "tok-1");
        assert_eq!(body, b"contenido ISO");

        let value = client.upload_disk_file("lab1", "vm1", &source).unwrap();
        assert_eq!(value["restored"], true);
        let (line, token, body) = rx.recv().unwrap();
        assert_eq!(line, "PUT /api/labs/lab1/vms/vm1/disk HTTP/1.1");
        assert_eq!(token, "tok-1");
        assert_eq!(body, b"contenido ISO");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn descarga_disco_en_temporal_y_renombra() {
        let (client, dir) = setup_client("descarga");
        let payload = b"QFI\xfb resto del disco".to_vec();
        let (base, rx) = stub_http(vec![(200, payload.clone())]);
        let client = with_base(client, base);
        let target = dir.join("backup.qcow2");
        let bytes = client.download_disk_file("lab1", "vm1", &target).unwrap();
        assert_eq!(bytes, payload.len() as u64);
        assert_eq!(fs::read(&target).unwrap(), payload);
        assert!(!dir.join("backup.qcow2.download").exists());
        let (line, token, _) = rx.recv().unwrap();
        assert_eq!(line, "GET /api/labs/lab1/vms/vm1/disk?token=tok-1 HTTP/1.1");
        assert_eq!(token, "tok-1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn descarga_fallida_no_deja_archivos() {
        let (client, dir) = setup_client("descarga-error");
        let (base, _rx) = stub_http(vec![(404, br#"{"error":"disco no encontrado"}"#.to_vec())]);
        let client = with_base(client, base);
        let target = dir.join("backup.qcow2");
        let err = client
            .download_disk_file("lab1", "vm1", &target)
            .unwrap_err();
        assert_eq!(err, "disco no encontrado");
        assert!(!target.exists());
        assert!(!dir.join("backup.qcow2.download").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enc_respeta_encode_uri_component() {
        assert_eq!(enc("lab-1_ok.name"), "lab-1_ok.name");
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(enc("ñ"), "%C3%B1");
    }

    #[test]
    fn split_errores_de_estado() {
        assert_eq!(split_status_error("404|no encontrado").0, 404);
        assert_eq!(clean_error("404|no encontrado"), "no encontrado");
        assert_eq!(split_status_error("transporte roto").0, 0);
    }

    #[test]
    fn ws_url_incluye_token_y_parametro() {
        let tmp = std::env::temp_dir().join(format!("netlab-api-test-{}", std::process::id()));
        fs::write(&tmp, "abc123\n").unwrap();
        let client = ApiClient::new("http://127.0.0.1:8787", tmp.clone()).unwrap();
        assert_eq!(
            client.ws_url("/ws/labs/l1/shell"),
            "ws://127.0.0.1:8787/ws/labs/l1/shell?token=abc123"
        );
        assert_eq!(
            client.ws_url("/ws/host/shell?confirm=host"),
            "ws://127.0.0.1:8787/ws/host/shell?confirm=host&token=abc123"
        );
        let _ = fs::remove_file(tmp);
    }

    #[test]
    fn read_token_rechaza_archivo_ausente() {
        let missing = std::env::temp_dir().join("netlab-token-que-no-existe-xyz");
        let _ = fs::remove_file(&missing);
        assert!(read_token(&missing).is_err());
    }
}

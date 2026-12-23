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

use crate::protocol::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Respuesta de `GET /api/settings`.
#[derive(Debug, Clone, Deserialize)]
pub struct SettingsResponse {
    pub iso_dir: Option<String>,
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
    base: String,
    token_path: PathBuf,
    token: Arc<Mutex<String>>,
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
    fn reload_token(&self) -> Result<String, String> {
        let token = read_token(&self.token_path)?;
        if let Ok(mut guard) = self.token.lock() {
            *guard = token.clone();
        }
        Ok(token)
    }

    /// Envía una petición HTTP y devuelve `(status, JSON)` sea cual sea el
    /// código; solo los fallos de transporte o de token son `Err`.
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
        if status == 401 {
            let fresh = self.reload_token()?;
            if fresh != token {
                return self.send_once(method, path, body, &fresh);
            }
        }
        Ok((status, value))
    }

    /// Petición con autenticación, recarga de token y errores legibles.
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

    /// URL de WebSocket con token para `/ws/...` en `127.0.0.1`.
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

fn split_status_error(err: &str) -> (u16, String) {
    match err.split_once('|') {
        Some((code, msg)) => (code.parse().unwrap_or(0), msg.to_string()),
        None => (0, err.to_string()),
    }
}

fn clean_error(err: &str) -> String {
    split_status_error(err).1
}

#[cfg(test)]
mod tests {
    use super::*;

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

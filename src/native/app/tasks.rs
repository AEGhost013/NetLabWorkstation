//! Tareas en segundo plano y refresco periódico del estado.

use super::*;
use crate::native::api::ApiClient;
use std::time::Instant;

impl NativeApp {
    /* ---------------- tareas en segundo plano ---------------- */

    pub(in crate::native) fn spawn_task<F>(&self, f: F)
    where
        F: FnOnce(ApiClient) -> Msg + Send + 'static,
    {
        let client = self.client.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f(client));
        });
    }

    pub(in crate::native) fn spawn_action<F>(&self, label: &str, f: F)
    where
        F: FnOnce(ApiClient) -> Result<String, String> + Send + 'static,
    {
        let client = self.client.clone();
        let tx = self.tx.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            let result = f(client);
            let _ = tx.send(Msg::Action { label, result });
        });
    }

    pub(in crate::native) fn refresh_labs(&mut self) {
        if self.labs_inflight {
            return;
        }
        self.labs_inflight = true;
        self.spawn_task(|c| Msg::Labs(c.list_labs()));
    }

    pub(in crate::native) fn refresh_welcome_summaries(&mut self) {
        let ids: Vec<String> = self
            .labs
            .iter()
            .filter(|lab| {
                lab.alive
                    && !self.lab_card_summaries.contains_key(&lab.id)
                    && !self.lab_card_errors.contains_key(&lab.id)
                    && !self.lab_card_summaries_inflight.contains(&lab.id)
            })
            .map(|lab| lab.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        for lab_id in &ids {
            self.lab_card_summaries_inflight.insert(lab_id.clone());
        }
        let client = self.client.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for lab_id in ids {
                let result = client
                    .lab_state(&lab_id)
                    .map(|state| (state.vms.len(), state.bridges.len()));
                let _ = tx.send(Msg::LabCardSummary { lab_id, result });
            }
        });
    }

    pub(in crate::native) fn refresh_state(&mut self) {
        if self.state_inflight || self.drag_node.is_some() || self.drag_connect.is_some() {
            return;
        }
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        self.state_inflight = true;
        self.spawn_task(move |c| {
            let result = c.lab_state(&id).map(Box::new);
            Msg::State { lab_id: id, result }
        });
    }

    pub(in crate::native) fn refresh_jobs(&mut self) {
        if self.jobs_inflight {
            return;
        }
        let Some(id) = self.current_lab.clone() else {
            self.jobs.clear();
            return;
        };
        self.jobs_inflight = true;
        self.spawn_task(move |c| Msg::Jobs(c.plugin_jobs(&id)));
    }

    pub(in crate::native) fn refresh_plugins(&mut self) {
        if self.plugins_inflight {
            return;
        }
        self.plugins_inflight = true;
        self.last_plugins_poll = Instant::now();
        self.spawn_task(|c| Msg::Plugins(c.plugins()));
    }

    pub(in crate::native) fn refresh_settings(&mut self) {
        self.last_settings_poll = Instant::now();
        if !self.settings_inflight {
            self.settings_inflight = true;
            self.spawn_task(|c| Msg::Settings(c.settings()));
        }
        self.refresh_isos();
    }

    /// Solicita el listado de ISOs e imágenes; evita peticiones duplicadas.
    pub(in crate::native) fn refresh_isos(&mut self) {
        if self.isos_inflight {
            return;
        }
        self.isos_inflight = true;
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(in crate::native) fn refresh_preflight(&mut self) {
        self.spawn_task(|c| Msg::Preflight(c.preflight()));
    }

    /// Ejecuta el preflight local en segundo plano sin depender del backend
    /// (para la pantalla de carga cuando todavía no hay conexión).
    pub(in crate::native) fn refresh_local_preflight(&self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let checks = crate::preflight::run_checks();
            let result = Ok(crate::client::PreflightResponse {
                all_required_ok: checks.iter().filter(|c| c.required).all(|c| c.ok),
                checks,
            });
            let _ = tx.send(Msg::Boot(crate::native::boot::BootEvent::Preflight(result)));
        });
    }

    /// Pide al hilo de arranque un nuevo intento tras un fallo.
    pub(in crate::native) fn retry_boot(&mut self) {
        self.boot.reset_for_retry();
        self.preflight = None;
        if self
            .boot_cmd
            .send(crate::native::boot::BootCommand::Retry)
            .is_err()
        {
            self.boot.fail(
                1,
                "El proceso de arranque ya no está activo. Cierra y vuelve a abrir la aplicación.",
            );
        }
    }

    pub(in crate::native) fn refresh_topo_snaps(&mut self) {
        let Some(id) = self.current_lab.clone() else {
            self.topo_snaps.clear();
            return;
        };
        self.spawn_task(move |c| Msg::TopoSnaps(c.topology_snapshots(&id)));
    }

    /// Refresca el directorio actual y el árbol de la biblioteca de recursos.
    pub(in crate::native) fn refresh_resources(&mut self) {
        self.refresh_resource_dir(self.resource_current.clone());
        self.refresh_resource_tree();
    }

    /// Solicita el listado de un directorio relativo de la biblioteca.
    pub(in crate::native) fn refresh_resource_dir(&mut self, path: String) {
        let path_clean = if path.is_empty() {
            String::new()
        } else {
            path.trim_matches('/').to_string()
        };
        self.resource_current = path_clean.clone();
        self.resource_inflight = true;
        self.resource_error = None;
        self.expand_resource_path(&path_clean);
        self.spawn_task(move |c| Msg::ResourceList {
            result: c.resource_list(&path_clean),
            path: path_clean,
        });
    }

    /// Solicita el árbol de carpetas de la biblioteca para la barra lateral.
    pub(in crate::native) fn refresh_resource_tree(&mut self) {
        if self.resource_tree_inflight {
            return;
        }
        self.resource_tree_inflight = true;
        self.spawn_task(|c| Msg::ResourceTree(c.resource_tree()));
    }

    /// Navega a un directorio de la biblioteca limpiando búsqueda y selección.
    pub(in crate::native) fn open_resource_dir(&mut self, path: String) {
        self.resource_selected = None;
        self.resource_search.clear();
        self.refresh_resource_dir(path);
    }

    /// Marca como expandidas las carpetas antecesoras de `path` en el árbol.
    pub(in crate::native) fn expand_resource_path(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        let mut prefix = String::new();
        for part in path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            self.resource_expanded.insert(prefix.clone());
        }
    }

    pub(in crate::native) fn run_all_vms(&mut self, action: &'static str) {
        let (Some(lab_id), Some(lab)) = (self.current_lab.clone(), self.lab_state.as_ref()) else {
            return;
        };
        let vms: Vec<String> = lab
            .vms
            .iter()
            .filter(|vm| {
                if action == "start" {
                    vm.state != "running"
                } else {
                    vm.state == "running"
                }
            })
            .map(|vm| vm.name.clone())
            .collect();
        if vms.is_empty() {
            self.toast("No hay máquinas virtuales que requieran esa acción", false);
            return;
        }
        let verb = if action == "start" {
            "Iniciar todas las VMs"
        } else {
            "Detener todas las VMs"
        };
        self.spawn_action(verb, move |client| {
            for vm in &vms {
                client.vm_action(&lab_id, vm, action)?;
            }
            Ok(format!("{} VM(s)", vms.len()))
        });
    }
}

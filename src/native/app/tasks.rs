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

    pub(in crate::native) fn refresh_state(&mut self) {
        if self.state_inflight || self.drag_node.is_some() {
            return;
        }
        if self.drag_node.is_some() || self.hood_drag.is_some() {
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
        self.last_plugins_poll = Instant::now();
        self.spawn_task(|c| Msg::Plugins(c.plugins()));
    }

    pub(in crate::native) fn refresh_settings(&mut self) {
        self.spawn_task(|c| Msg::Settings(c.settings()));
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    pub(in crate::native) fn refresh_preflight(&mut self) {
        self.spawn_task(|c| Msg::Preflight(c.preflight()));
    }

    pub(in crate::native) fn refresh_topo_snaps(&mut self) {
        let Some(id) = self.current_lab.clone() else {
            self.topo_snaps.clear();
            return;
        };
        self.spawn_task(move |c| Msg::TopoSnaps(c.topology_snapshots(&id)));
    }
}

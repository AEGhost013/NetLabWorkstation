//! Tareas en segundo plano y refresco periódico del estado.
//!
//! Todas las llamadas de red se ejecutan en hilos nativos del sistema
//! (`std::thread::spawn`) para no congelar el dibujo de la ventana. El hilo
//! recibe una copia del `ApiClient` (barato de clonar porque comparte
//! conexiones y token internamente con `Arc`) y una copia del `Sender<Msg>`;
//! al acabar envía el resultado por el canal y muere. La UI recoge ese
//! mensaje en el siguiente fotograma.

use super::*;
use crate::native::api::ApiClient;
use std::time::Instant;

impl NativeApp {
    /* ---------------- tareas en segundo plano ---------------- */

    /// Lanza en un hilo una tarea que produce un único [`Msg`].
    ///
    /// `f` se ejecuta en el hilo nuevo con su propia copia del cliente; el
    /// closure debe ser `Send + 'static` (no puede prestar datos locales de la
    /// UI) porque sobrevive a este método. El `move` se queda con `client` y
    /// `tx` para que el hilo los use después de que esta función retorne.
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

    /// Lanza una acción que devuelve un texto de éxito o error y envía un
    /// [`Msg::Action`] con la etiqueta visible para el usuario.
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

    /// Pide la lista de laboratorios si no hay ya una petición en curso.
    ///
    /// La bandera `labs_inflight` evita acumular peticiones si la UI vuelve a
    /// pedirlo antes de recibir la respuesta; se limpia al procesar el `Msg`.
    pub(in crate::native) fn refresh_labs(&mut self) {
        if self.labs_inflight {
            return;
        }
        self.labs_inflight = true;
        self.spawn_task(|c| Msg::Labs(c.list_labs()));
    }

    /// Pide el estado del laboratorio seleccionado, salvo que ya haya una
    /// petición en curso o el usuario esté arrastrando un nodo (para no pisar
    /// la posición local con una respuesta antigua).
    pub(in crate::native) fn refresh_state(&mut self) {
        if self.state_inflight || self.drag_node.is_some() {
            return;
        }
        // Comprobación adicional: tampoco conviene pisar el arrastre del
        // nodo en la vista «Bajo el capó».
        if self.drag_node.is_some() || self.hood_drag.is_some() {
            return;
        }
        // `let Some(...) = ... else { ... }`: si no hay laboratorio actual,
        // sale de la función sin lanzar petición.
        let Some(id) = self.current_lab.clone() else {
            return;
        };
        self.state_inflight = true;
        self.spawn_task(move |c| {
            let result = c.lab_state(&id).map(Box::new);
            Msg::State { lab_id: id, result }
        });
    }

    /// Pide los jobs activos de plugins del laboratorio actual.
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

    /// Recarga el catálogo de plugins y reinicia la marca del último sondeo.
    pub(in crate::native) fn refresh_plugins(&mut self) {
        self.last_plugins_poll = Instant::now();
        self.spawn_task(|c| Msg::Plugins(c.plugins()));
    }

    /// Recarga ajustes e ISOs en dos tareas independientes que corren a la vez.
    pub(in crate::native) fn refresh_settings(&mut self) {
        self.spawn_task(|c| Msg::Settings(c.settings()));
        self.spawn_task(|c| Msg::Isos(c.isos()));
    }

    /// Lanza la comprobación de preflight del entorno (unshare, KVM, QEMU…).
    pub(in crate::native) fn refresh_preflight(&mut self) {
        self.spawn_task(|c| Msg::Preflight(c.preflight()));
    }

    /// Pide las instantáneas de topología guardadas del laboratorio actual.
    pub(in crate::native) fn refresh_topo_snaps(&mut self) {
        let Some(id) = self.current_lab.clone() else {
            self.topo_snaps.clear();
            return;
        };
        self.spawn_task(move |c| Msg::TopoSnaps(c.topology_snapshots(&id)));
    }
}

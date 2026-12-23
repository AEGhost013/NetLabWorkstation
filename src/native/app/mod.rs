//! Estado y bucle principal del frontend nativo (egui/eframe).
//!
//! La UI no bloquea el hilo de dibujo: cada llamada HTTP se ejecuta en un hilo
//! y devuelve un [`Msg`] por canal. El estado local se refresca por polling
//! cada 2 s (estado del lab) y cada 1,2 s (jobs de plugins si la vista está
//! activa). Las acciones destructivas pasan siempre por un diálogo de
//! confirmación.
//!
//! El módulo se divide por áreas: `state` (tipos y estado), `tasks` (hilos y
//! polling), `update` (mensajes y confirmaciones), `format` (etiquetas y
//! formatos puros) y `ui` (bucle eframe y apertura de formularios).

mod format;
mod state;
mod tasks;
mod ui;
mod update;

pub(super) use format::*;
pub(super) use state::*;

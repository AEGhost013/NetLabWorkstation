//! Estado y bucle principal del frontend nativo (egui/eframe).
//!
//! La UI no bloquea el hilo de dibujo: cada llamada HTTP se ejecuta en un hilo
//! y devuelve un [`Msg`] por canal. El estado local se refresca por polling
//! cada 2 s (estado del lab) y cada 1,2 s (jobs de plugins si la vista está
//! activa). Las acciones destructivas pasan siempre por un diálogo de
//! confirmación.
//!
//! El módulo se divide por áreas: `state` (tipos y navegación), `tasks` (hilos y
//! polling), `update` (mensajes), `format` (etiquetas y formatos), `theme`
//! (tokens y estilos), `shell` (composición y atajos), módulos de presentación
//! de cada panel, y `ui` (bucle eframe, toasts y apertura de formularios).

mod bottom_drawer;
mod explorer;
mod files;
mod format;
pub(in crate::native) mod help;
mod inspector;
mod manual;
mod menu_bar;
mod ribbon;
mod shell;
mod state;
mod status_bar;
mod tasks;
mod terminology;
mod theme;
mod ui;
mod update;
mod welcome;

pub(super) use files::*;
pub(super) use format::*;
pub(super) use state::*;
pub(super) use terminology::*;
pub(super) use theme::*;

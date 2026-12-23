//! Estado y bucle principal del frontend nativo (egui/eframe).
//!
//! La UI no bloquea el hilo de dibujo: cada llamada HTTP se ejecuta en un hilo
//! y devuelve un [`Msg`] por canal. El estado local se refresca por polling
//! cada 2 s (estado del lab) y cada 1,2 s (jobs de plugins si la vista está
//! activa). Las acciones destructivas pasan siempre por un diálogo de
//! confirmación.
//!
//! Cómo encaja con Rust y eframe: `eframe` llama repetidamente al método
//! `ui(&mut self, ...)` (una vez por fotograma/repintado). En cada llamada la
//! app vacía el canal de mensajes, decide si toca sondear el backend, dibuja
//! la barra superior, la barra lateral y el panel central, y pide a egui que
//! vuelva a repintar si hay algo pendiente (toasts, peticiones en curso o
//! vistas animadas). No hay bucle `while` propio: el bucle es el de eframe.
//!
//! El módulo se divide por áreas: `state` (tipos y estado), `tasks` (hilos y
//! polling), `update` (mensajes y confirmaciones), `format` (etiquetas y
//! formatos puros) y `ui` (bucle eframe y apertura de formularios). El sistema
//! visual vive en `theme` (paleta, acento y widgets reutilizables) y se
//! reexporta aquí para las vistas.

mod format;
mod state;
mod tasks;
mod ui;
mod update;

pub(in crate::native) use crate::native::theme;
pub(in crate::native) use crate::native::theme::*;
pub(super) use format::*;
pub(super) use state::*;

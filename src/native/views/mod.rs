//! Vistas del frontend nativo: Bajo el capó, Máquinas, Red, Recursos, Terminal,
//! Auditoría, Plugins y Ajustes. Cada vista clona el estado necesario antes de
//! dibujar para poder lanzar acciones asíncronas sin mantener préstamos sobre `self`.
//!
//! Cada submódulo añade un método `view_*` a [`NativeApp`] (vía `impl`) que se
//! llama desde `app/ui.rs` según la vista activa. El patrón común es:
//!
//! 1. Clonar los datos del laboratorio (`self.lab_state.clone()`) para trabajar
//!    con una copia propia. En Rust, un préstamo (`&`) a `self` impediría
//!    llamar después a métodos que necesitan `&mut self` (como abrir un diálogo
//!    o lanzar una tarea); la clonación evita ese conflicto de préstamos.
//! 2. Dibujar la interfaz con egui dentro de closures que reciben un `&mut Ui`.
//! 3. Si el usuario pulsa algo, lanzar la acción asíncrona correspondiente.
//!
//! [`NativeApp`]: crate::native::app::NativeApp

// Se declaran los submódulos (privados al módulo `views`); cada uno implementa
// su propia vista extendiendo `NativeApp`.
mod audit;
mod details;
mod hood;
mod machines;
mod network;
mod overview;
mod plugins;
mod resources;
mod settings;
mod terminal;

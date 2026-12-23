//! Vistas del frontend nativo: Bajo el capó, Máquinas, Red, Recursos, Terminal,
//! Auditoría, Plugins y Ajustes. Cada vista clona el estado necesario antes de
//! dibujar para poder lanzar acciones asíncronas sin mantener préstamos sobre `self`.

mod audit;
mod hood;
mod machines;
mod network;
mod plugins;
mod resources;
mod settings;
mod terminal;

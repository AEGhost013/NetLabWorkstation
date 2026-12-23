//! Cliente HTTP de la API local para el frontend nativo.
//!
//! Reexporta el cliente compartido de `crate::client`, que también usa el
//! servidor MCP por stdio. El frontend nativo no llama a `LabManager`
//! directamente: habla con el mismo backend Axum que la UI web usando el token
//! de sesión y reintenta una vez si el token rota (HTTP 401).
//!
//! La ventaja de centralizar aquí el acceso es que toda petición pasa por las
//! mismas reglas (URL base, cabecera de autenticación, manejo de errores y
//! reintento). En las vistas y tareas solo se invoca `ApiClient`; no se
//! construyen peticiones HTTP a mano.

pub use crate::client::*;

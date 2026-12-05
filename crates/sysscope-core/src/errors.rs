//! Gestión de errores centralizada.
//!
//! SysScope usa `anyhow` para la propagación de errores a nivel de aplicación.
//! Este módulo expone el alias `Result` convencional para mantener consistencia
//! entre las crates.

/// Tipo de resultado estándar de SysScope.
pub type Result<T> = std::result::Result<T, anyhow::Error>;

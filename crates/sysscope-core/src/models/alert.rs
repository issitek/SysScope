use serde::{Deserialize, Serialize};

/// Severidad de una alerta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

/// Estado de una alerta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertState {
    Active,
    Resolved,
}

/// Alerta generada por el motor de analítica.
///
/// Nota: el motor de alertas completo (condiciones, umbrales, histéresis) se
/// implementa en la Etapa 7. Esta estructura es el contrato de datos que la
/// interfaz consumirá desde ya.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alert {
    /// Identificador único.
    pub id: String,
    pub severity: AlertSeverity,
    pub title: String,
    pub message: String,
    /// Marca de tiempo Unix en milisegundos.
    pub timestamp: u64,
    pub state: AlertState,
}

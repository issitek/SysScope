use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Snapshot de un único proceso.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Porcentaje de uso de CPU.
    pub cpu_percent: f32,
    /// Memoria residente en bytes.
    pub mem_bytes: u64,
    /// Línea de comandos completa, si es legible.
    pub cmdline: Option<String>,
    /// Identificador de contenedor (cgroup), si pertenece a uno.
    pub container: Option<String>,
}

/// Snapshot de procesos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub status: MetricStatus,
    pub processes: Vec<ProcessInfo>,
}

impl ProcessSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            processes: Vec::new(),
        }
    }
}

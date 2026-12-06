use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Un punto de una serie de tendencias: marca de tiempo Unix en milisegundos
/// y valor. `None` significa que la métrica no estaba disponible en ese
/// instante (se guarda y se muestra honestamente, nunca un «0» inventado).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrendPoint {
    pub ts: u64,
    pub value: Option<f64>,
}

/// Snapshot del historial persistente (Etapa 7): tendencias de CPU, memoria
/// y red para la ventana de visualización, leídas de la base SQLite.
///
/// Las series van ordenadas por marca de tiempo ascendente. Con el historial
/// desactivado (`--no-history` o `[history] enabled = false`) el estado es
/// `Unsupported`; antes de la primera lectura, `TemporarilyUnavailable`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrendSnapshot {
    pub status: MetricStatus,
    pub cpu: Vec<TrendPoint>,
    pub memory: Vec<TrendPoint>,
    pub net_rx: Vec<TrendPoint>,
    pub net_tx: Vec<TrendPoint>,
}

impl TrendSnapshot {
    /// Snapshot para cuando aún no hay datos o el historial no está activo.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            cpu: Vec::new(),
            memory: Vec::new(),
            net_rx: Vec::new(),
            net_tx: Vec::new(),
        }
    }

    /// Número de muestras con dato en la serie de CPU (la más corta de las
    /// cuatro, todas comparten la misma ventana temporal).
    pub fn sample_count(&self) -> usize {
        self.cpu.iter().filter(|p| p.value.is_some()).count()
    }
}

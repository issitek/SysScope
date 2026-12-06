use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Contabilidad de tiempo de CPU (en jiffies) tal como expone `/proc/stat`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuTimes {
    /// Tiempo total (suma de todos los campos).
    pub fn total(&self) -> u64 {
        self.user
            + self.nice
            + self.system
            + self.idle
            + self.iowait
            + self.irq
            + self.softirq
            + self.steal
    }

    /// Tiempo no ocioso (excluye idle e iowait).
    pub fn busy(&self) -> u64 {
        self.total()
            .saturating_sub(self.idle)
            .saturating_sub(self.iowait)
    }

    /// Porcentaje de uso (0.0–100.0) entre dos muestras sucesivas.
    ///
    /// `iowait` se cuenta como tiempo ocioso, igual que hacen la mayoría de
    /// las herramientas de monitorización.
    pub fn usage_between(previous: &CpuTimes, current: &CpuTimes) -> f32 {
        let total_delta = current.total().saturating_sub(previous.total());
        if total_delta == 0 {
            return 0.0;
        }
        let prev_idle = previous.idle.saturating_add(previous.iowait);
        let cur_idle = current.idle.saturating_add(current.iowait);
        let idle_delta = cur_idle.saturating_sub(prev_idle);
        let busy_delta = total_delta.saturating_sub(idle_delta);
        let pct = (busy_delta as f64 / total_delta as f64) * 100.0;
        (pct as f32).clamp(0.0, 100.0)
    }
}

/// Uso de un único núcleo lógico.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoreUsage {
    /// Identificador del núcleo (0-based, en el orden de `/proc/stat`).
    pub id: u32,
    /// Porcentaje de uso (0.0–100.0).
    pub usage: f32,
    /// Frecuencia actual en MHz, si el hardware la expone.
    pub frequency_mhz: Option<f32>,
}

/// Snapshot de la CPU.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuSnapshot {
    pub status: MetricStatus,
    /// Uso porcentual global.
    pub total_usage: f32,
    /// Uso por núcleo lógico.
    pub cores: Vec<CoreUsage>,
    /// Cantidad de núcleos físicos, si se conoce.
    pub physical_cores: Option<u32>,
    /// Cantidad de núcleos lógicos.
    pub logical_cores: u32,
    /// Frecuencia media en MHz, si se expone.
    pub frequency_mhz: Option<f32>,
    /// Load average (1, 5 y 15 minutos).
    pub load_avg: Option<[f64; 3]>,
    /// Contabilidad de tiempo de CPU (agregada).
    pub times: Option<CpuTimes>,
    /// Uptime del sistema en segundos (`/proc/uptime`), si se pudo leer.
    pub uptime_seconds: Option<u64>,
    /// Temperatura del paquete de CPU en °C (sensor hwmon del driver de
    /// CPU), si el hardware/kernel la expone. `None` honesto cuando no hay.
    pub temperature_c: Option<f32>,
}

impl CpuSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            total_usage: 0.0,
            cores: Vec::new(),
            physical_cores: None,
            logical_cores: 0,
            frequency_mhz: None,
            load_avg: None,
            times: None,
            uptime_seconds: None,
            temperature_c: None,
        }
    }
}

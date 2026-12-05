use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Fabricante de una GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Unknown,
}

/// Proceso que está usando la GPU.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuProcess {
    pub pid: u32,
    pub name: String,
    /// Memoria de GPU usada por el proceso, en bytes.
    pub memory_bytes: Option<u64>,
    /// Tipo de proceso cuando se puede determinar (p. ej. `inference`,
    /// `graphics`, `compute`).
    pub process_type: Option<String>,
}

/// Snapshot de un dispositivo GPU individual.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDeviceSnapshot {
    /// Identificador estable del dispositivo (dirección PCI o índice).
    pub id: String,
    /// Nombre comercial.
    pub name: String,
    pub vendor: GpuVendor,
    /// VRAM total en bytes, si se expone.
    pub vram_total: Option<u64>,
    /// VRAM usada en bytes, si se expone.
    pub vram_used: Option<u64>,
    /// Porcentaje de utilización de la GPU, si se expone.
    pub utilization: Option<f32>,
    /// Temperatura en °C, si se expone.
    pub temperature_c: Option<f32>,
    /// Consumo eléctrico en watts, si se expone.
    pub power_watts: Option<f32>,
    pub status: MetricStatus,
    /// Procesos usando esta GPU.
    pub processes: Vec<GpuProcess>,
}

/// Snapshot de GPU (todos los dispositivos detectados).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuSnapshot {
    pub status: MetricStatus,
    pub devices: Vec<GpuDeviceSnapshot>,
}

impl GpuSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            devices: Vec::new(),
        }
    }
}

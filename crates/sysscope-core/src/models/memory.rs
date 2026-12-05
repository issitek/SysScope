use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Snapshot de RAM y swap. Todos los valores en bytes.
///
/// Linux utiliza la memoria libre como caché, por eso se distingue entre:
/// - `used`: memoria realmente en uso (total − libre − buffers − caché −
///   recuperable).
/// - `available`: memoria disponible para nuevas aplicaciones sin swap
///   (`MemAvailable` en `/proc/meminfo`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySnapshot {
    pub status: MetricStatus,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub buffers: u64,
    pub cached: u64,
    pub shared: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_free: u64,
}

impl MemorySnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            total: 0,
            used: 0,
            available: 0,
            buffers: 0,
            cached: 0,
            shared: 0,
            swap_total: 0,
            swap_used: 0,
            swap_free: 0,
        }
    }

    /// Porcentaje de uso (0.0–100.0) sobre la RAM total.
    pub fn usage_percent(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used as f32 / self.total as f32) * 100.0
        }
    }

    /// Porcentaje de uso de swap (0.0–100.0).
    pub fn swap_percent(&self) -> f32 {
        if self.swap_total == 0 {
            0.0
        } else {
            (self.swap_used as f32 / self.swap_total as f32) * 100.0
        }
    }
}

//! Consumo eléctrico por componente (Milestone 0.11).
//!
//! Cada raíl es una medición real de un sensor del sistema (Intel RAPL
//! para CPU/memoria, hwmon para SSD, NVML/amdgpu para GPU —estas últimas
//! las mide el recolector de GPU y se compone en `sysscope_core::state`).
//! No hay valores inventados: lo que no tiene sensor no aparece como raíl
//! y la interfaz lo muestra como N/A.

use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Fuente de un raíl de consumo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerSource {
    /// Paquete de CPU (Intel RAPL, por socket).
    Cpu,
    /// Dominio DRAM de RAPL (si el plataforma lo expone).
    Mem,
    /// Tarjeta gráfica (NVML o hwmon amdgpu).
    Gpu,
    /// Unidad de almacenamiento con sensor de potencia (raro: N/A honesto
    /// en la mayoría del hardware).
    Ssd,
}

/// Un raíl medido: qué componente es y cuántos watts consume.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerRail {
    pub source: PowerSource,
    /// Número del componente (0-based, estable entre ticks): socket de
    /// CPU, índice de GPU dentro del snapshot, unidad de SSD.
    pub index: usize,
    /// Potencia medida en watts (≥ 0).
    pub watts: f32,
}

impl PowerRail {
    /// Etiqueta estable para la interfaz: `CPU-0`, `MEM-0`, `GPU-1`, `SSD-0`.
    pub fn label(&self) -> String {
        let abbr = match self.source {
            PowerSource::Cpu => "CPU",
            PowerSource::Mem => "MEM",
            PowerSource::Gpu => "GPU",
            PowerSource::Ssd => "SSD",
        };
        format!("{abbr}-{}", self.index)
    }
}

/// Snapshot de consumo: raíles medidos + suma total.
///
/// `total_watts` es la suma de los raíles medidos —no del consumo del
/// equipo completo—: placa, ventiladores y fuentes no tienen sensor
/// estándar, y el total honesto es la suma de lo que sí se mide.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerSnapshot {
    pub status: MetricStatus,
    /// Raíles medidos (orden estable: CPU → MEM → GPU → SSD, lo compone
    /// `merge_power` al ensamblar el snapshot).
    pub rails: Vec<PowerRail>,
    /// Suma de `rails[].watts` en watts.
    pub total_watts: f32,
    /// `true` si el RAPL existe pero el kernel restringe `energy_uj` a
    /// root (endurecimiento anticanales): la UI anuncia el motivo del
    /// N/A de CPU/memoria en vez de dejarlo mudo.
    #[serde(default)]
    pub denied: bool,
}

impl PowerSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            rails: Vec::new(),
            total_watts: 0.0,
            denied: false,
        }
    }
}

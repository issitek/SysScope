//! Modelos normalizados de métricas.
//!
//! Cada recolector produce una estructura de snapshot propia. Todas llevan un
//! [`MetricStatus`] que indica si el dato está disponible, no soportado,
//! restringido por permisos, temporalmente no disponible o en error. Así la
//! interfaz nunca muestra un "0" engañoso para una métrica que el hardware no
//! expone.

mod alert;
mod cpu;
mod disk;
mod gpu;
mod memory;
mod network;
mod process;

pub use alert::{Alert, AlertSeverity, AlertState};
pub use cpu::{CoreUsage, CpuSnapshot, CpuTimes};
pub use disk::{DiskSnapshot, FileSystemSnapshot};
pub use gpu::{GpuDeviceSnapshot, GpuSnapshot, GpuVendor};
pub use memory::MemorySnapshot;
pub use network::{InterfaceSnapshot, NetworkSnapshot};
pub use process::{ProcessInfo, ProcessSnapshot};

use serde::{Deserialize, Serialize};

/// Estado de disponibilidad de una métrica o grupo de métricas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricStatus {
    /// Dato disponible y válido.
    Available,
    /// El hardware o el sistema no expone esta métrica.
    Unsupported,
    /// La lectura es posible pero requiere permisos adicionales.
    PermissionDenied,
    /// Temporalmente no disponible (p. ej., el recolector aún no reporta).
    TemporarilyUnavailable,
    /// Error durante la recolección. La cadena asociada lo describe.
    Error(String),
}

impl MetricStatus {
    /// `true` si el dato es confiable para mostrar.
    pub fn is_available(&self) -> bool {
        matches!(self, MetricStatus::Available)
    }
}

/// Snapshot global que la interfaz consume en cada ciclo de refresco.
///
/// Nota de diseño: la especificación proponía `disks: Vec<DiskSnapshot>` y
/// similares. Aquí cada familia es una estructura que incluye su propio
/// [`MetricStatus`] y sus elementos, de modo que la disponibilidad se preserva
/// por familia (no por elemento), alineándose con el principio de que "cada
/// métrica tiene un estado de disponibilidad".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSnapshot {
    /// Marca de tiempo Unix en milisegundos.
    pub timestamp: u64,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    pub disks: DiskSnapshot,
    pub network: NetworkSnapshot,
    pub gpus: GpuSnapshot,
    pub processes: ProcessSnapshot,
    pub alerts: Vec<Alert>,
}

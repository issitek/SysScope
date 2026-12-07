//! Modelos normalizados de métricas.
//!
//! Cada recolector produce una estructura de snapshot propia. Todas llevan un
//! [`MetricStatus`] que indica si el dato está disponible, no soportado,
//! restringido por permisos, temporalmente no disponible o en error. Así la
//! interfaz nunca muestra un "0" engañoso para una métrica que el hardware no
//! expone.

mod ai;
mod alert;
mod cpu;
mod disk;
mod gpu;
mod memory;
mod network;
mod power;
mod process;
mod trend;

pub use ai::{AiGpuLink, AiSnapshot, AiWorkload, RuntimeKind};
pub use alert::{Alert, AlertSeverity, AlertState};
pub use cpu::{CoreUsage, CpuSnapshot, CpuTimes};
pub use disk::{DirectoryAnalysis, DirectoryEntryInfo, DiskSnapshot, FileSystemSnapshot};
pub use gpu::{canonical_bdf, extract_bdf, GpuDeviceSnapshot, GpuProcess, GpuSnapshot, GpuVendor};
pub use memory::MemorySnapshot;
pub use network::{ConnectionInfo, InterfaceSnapshot, IpFamily, NetProto, NetworkSnapshot};
pub use power::{PowerRail, PowerSnapshot, PowerSource};
pub use process::{ProcessInfo, ProcessSnapshot, ProcessSort};
pub use trend::{TrendPoint, TrendSnapshot};

use std::rc::Rc;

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
///
/// La familia de procesos viaja en un [`Rc`]: el bucle principal compone un
/// snapshot nuevo en cada tick y copiar el listado completo (miles de procesos
/// con varias cadenas cada uno) sería innecesario; el recolector produce un
/// `ProcessSnapshot` nuevo por actualización y el estado lo comparte sin clonar.
/// Por eso [`SystemSnapshot`] no deriva `Serialize`/`Deserialize` (los
/// snapshots individuales sí; la persistencia de la Etapa 7 usará su propio
/// modelo de filas).
#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    /// Marca de tiempo Unix en milisegundos.
    pub timestamp: u64,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    pub disks: DiskSnapshot,
    pub network: NetworkSnapshot,
    pub gpus: GpuSnapshot,
    /// Consumo eléctrico por componente y suma de raíles medidos
    /// (Milestone 0.11).
    pub power: PowerSnapshot,
    /// Cargas de IA detectadas (runtimes conocidos + asociación proceso↔GPU,
    /// Etapa 6).
    pub ai: AiSnapshot,
    pub processes: Rc<ProcessSnapshot>,
    pub alerts: Vec<Alert>,
    /// Tendencias del historial persistente (Etapa 7), leídas de SQLite.
    pub trends: TrendSnapshot,
    /// Último análisis de directorios bajo demanda (Etapa 3), si se lanzó uno.
    pub analysis: Option<DirectoryAnalysis>,
}

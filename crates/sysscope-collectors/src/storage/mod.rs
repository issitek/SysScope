//! Recolector de almacenamiento — marcador de posición (Etapa 3).
//!
//! La implementación real leerá `/proc/self/mountinfo` y usará `statfs` para la
//! capacidad de cada punto de montaje, más un analizador de directorios con
//! escaneo en segundo plano para detectar crecimiento. Por ahora devuelve un
//! snapshot no disponible.

use sysscope_core::models::{DiskSnapshot, MetricStatus};

/// Devuelve un [`DiskSnapshot`] no disponible (implementación en Etapa 3).
pub fn collect() -> DiskSnapshot {
    DiskSnapshot::unavailable(MetricStatus::Unsupported)
}

//! Recolector de procesos — marcador de posición (Etapa 2).
//!
//! La implementación real usará `/proc/PID/stat`, `/proc/PID/status`,
//! `/proc/PID/io` y `/proc/PID/cgroup`, junto con una instancia persistente de
//! `sysinfo::System`. Por ahora devuelve un snapshot no disponible para no
//! mostrar datos engañosos.

use sysscope_core::models::{MetricStatus, ProcessSnapshot};

/// Devuelve un [`ProcessSnapshot`] no disponible (implementación en Etapa 2).
pub fn collect() -> ProcessSnapshot {
    ProcessSnapshot::unavailable(MetricStatus::Unsupported)
}

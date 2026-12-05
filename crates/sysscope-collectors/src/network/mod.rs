//! Recolector de red — marcador de posición (Etapa 4).
//!
//! La implementación real leerá `/proc/net/dev` para el tráfico por interfaz y
//! `/proc/net/tcp` + `/proc/net/udp` para las conexiones. Por ahora devuelve un
//! snapshot no disponible.

use sysscope_core::models::{MetricStatus, NetworkSnapshot};

/// Devuelve un [`NetworkSnapshot`] no disponible (implementación en Etapa 4).
pub fn collect() -> NetworkSnapshot {
    NetworkSnapshot::unavailable(MetricStatus::Unsupported)
}

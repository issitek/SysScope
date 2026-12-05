//! Sensores de temperatura — marcador de posición (Etapa 2).
//!
//! La implementación real leerá `/sys/class/hwmon` para exponer las
//! temperaturas de cada sensor disponible. Por ahora devuelve una lista vacía
//! con estado no soportado.

use sysscope_core::models::MetricStatus;

/// Devuelve los sensores de temperatura disponibles como `(nombre, °C)`.
///
/// Marcador de posición: siempre devuelve una lista vacía hasta la Etapa 2.
pub fn collect() -> (MetricStatus, Vec<(String, f32)>) {
    (MetricStatus::Unsupported, Vec::new())
}

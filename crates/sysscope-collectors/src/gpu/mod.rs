//! Recolector de GPU — marcador de posición (Etapa 5).
//!
//! La implementación real usará un proveedor NVIDIA vía NVML (`nvml-wrapper`,
//! carga dinámica) y proveedores AMD/Intel vía las interfaces DRM de Linux
//! (`/sys/class/drm`, `/sys/class/hwmon`, `fdinfo`). Por ahora devuelve un
//! snapshot no disponible: no se pretende ocultar que una GPU existe, sino no
//! inventar métricas.

use sysscope_core::models::{GpuSnapshot, MetricStatus};

/// Devuelve un [`GpuSnapshot`] no disponible (implementación en Etapa 5).
pub fn collect() -> GpuSnapshot {
    GpuSnapshot::unavailable(MetricStatus::Unsupported)
}

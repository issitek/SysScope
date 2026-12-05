//! Recolector de memoria: RAM y swap desde `/proc/meminfo`.

pub mod procfs;

use sysscope_core::models::{MemorySnapshot, MetricStatus};

/// Recolector de memoria. No mantiene estado entre muestras.
#[derive(Debug, Default)]
pub struct MemoryCollector;

impl MemoryCollector {
    pub fn new() -> Self {
        Self
    }

    /// Realiza una recolección y devuelve el [`MemorySnapshot`] resultante.
    pub fn collect(&self) -> MemorySnapshot {
        match std::fs::read_to_string("/proc/meminfo") {
            Ok(content) => procfs::parse_meminfo(&content).unwrap_or_else(|| {
                MemorySnapshot::unavailable(MetricStatus::Error(
                    "/proc/meminfo: formato no reconocido".into(),
                ))
            }),
            Err(e) => MemorySnapshot::unavailable(MetricStatus::Error(e.to_string())),
        }
    }
}

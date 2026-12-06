//! Recolector de CPU: uso global, por núcleo, carga y frecuencia.
//!
//! Lee `/proc/stat`, `/proc/loadavg` y `/proc/cpuinfo` directamente (en lugar de
//! depender solo de `sysinfo`), conforme al principio de la especificación de
//! no usar una única biblioteca como fuente de todas las métricas.

pub mod procfs;

use std::collections::BTreeMap;

use sysscope_core::models::{CoreUsage, CpuSnapshot, CpuTimes, MetricStatus};

/// Recolector de CPU con estado entre muestras.
///
/// El uso de CPU es una *tasa*: requiere comparar dos lecturas de `/proc/stat`.
/// Por eso el recolector conserva la muestra anterior (agregada y por núcleo).
/// En la primera recolección no hay muestra previa, así que el uso reportado es
/// 0.0 hasta que llega la segunda muestra.
#[derive(Debug, Default)]
pub struct CpuCollector {
    prev_total: Option<CpuTimes>,
    prev_cores: BTreeMap<u32, CpuTimes>,
}

impl CpuCollector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Realiza una recolección y devuelve el [`CpuSnapshot`] resultante.
    pub fn collect(&mut self) -> CpuSnapshot {
        let stat = match std::fs::read_to_string("/proc/stat") {
            Ok(s) => s,
            Err(e) => return CpuSnapshot::unavailable(MetricStatus::Error(e.to_string())),
        };
        let (agg, cores) = match procfs::parse_stat(&stat) {
            Some(v) => v,
            None => {
                return CpuSnapshot::unavailable(MetricStatus::Error(
                    "/proc/stat: formato no reconocido".into(),
                ))
            }
        };

        let load_avg = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| procfs::parse_loadavg(&s));
        let uptime = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| procfs::parse_uptime(&s));
        // Temperatura de CPU: best effort vía hwmon (None honesto si no hay
        // sensor; el escaneo son unas pocas lecturas pequeñas por tick).
        let temperature = procfs::find_cpu_temperature("/sys/class/hwmon");
        let info = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .map(|s| procfs::parse_cpuinfo(&s));
        let freq_avg = info.as_ref().and_then(procfs::average_frequency);

        // Uso global entre la muestra anterior y la actual.
        let total_usage = match (&self.prev_total, Some(agg)) {
            (Some(prev), Some(cur)) => CpuTimes::usage_between(prev, &cur),
            _ => 0.0,
        };

        // Uso por núcleo.
        let mut core_usages = Vec::with_capacity(cores.len());
        for (id, times) in &cores {
            let usage = match self.prev_cores.get(id) {
                Some(prev) => CpuTimes::usage_between(prev, times),
                None => 0.0,
            };
            core_usages.push(CoreUsage {
                id: *id,
                usage,
                frequency_mhz: freq_avg,
            });
            self.prev_cores.insert(*id, *times);
        }
        self.prev_total = Some(agg);

        let logical_cores = info
            .as_ref()
            .map(|i| i.logical_cores)
            .filter(|&n| n > 0)
            .unwrap_or(cores.len() as u32);
        let physical_cores = info.as_ref().and_then(|i| i.physical_cores);

        CpuSnapshot {
            status: MetricStatus::Available,
            total_usage,
            cores: core_usages,
            physical_cores,
            logical_cores,
            frequency_mhz: freq_avg,
            load_avg,
            times: Some(agg),
            uptime_seconds: uptime,
            temperature_c: temperature,
        }
    }
}

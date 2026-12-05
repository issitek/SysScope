//! Fuente NVIDIA vía NVML (`nvml-wrapper`, carga dinámica en tiempo de
//! ejecución de `libnvidia-ml.so`).
//!
//! Si la biblioteca o el controlador no están (`Nvml::init` falla), la fuente
//! simplemente no aporta dispositivos: el resto del recolector (DRM) sigue
//! funcionando y el snapshot no inventa GPUs. Cada métrica que NVML no pueda
//! devolver queda en `None` (honesto, nunca un «0» engañoso).
//!
//! La memoria por proceso de NVIDIA sale de NVML (`collect_nvml_processes`);
//! DRM sysfs no expone lista de procesos, por lo que las filas AMD/Intel
//! llevan `processes` vacío (honesto, no inventado).

use std::collections::HashSet;

use nvml_wrapper::{enum_wrappers::device::TemperatureSensor, enums::device::UsedGpuMemory, Nvml};
use sysscope_core::models::{GpuDeviceSnapshot, GpuProcess, GpuVendor, MetricStatus};
use tracing::debug;

use super::drm::canonical_bdf;

/// Procesos con contexto en la GPU según NVML (`compute` + `graphics`), con
/// el nombre resuelto desde `/proc/PID/comm` y la memoria de GPU usada.
/// `memory_bytes` queda en `None` honesto cuando el controlador no la
/// reporta (p. ej. WDDM). Los PIDs repetidos entre ambas listas se
/// conservan una sola vez (compute tiene prioridad).
fn collect_nvml_processes(device: &nvml_wrapper::device::Device<'_>) -> Vec<GpuProcess> {
    let mut out: Vec<GpuProcess> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let lists = [
        device.running_compute_processes().ok(),
        device.running_graphics_processes().ok(),
    ];
    let kinds = ["compute", "graphics"];
    for (list, kind) in lists.into_iter().zip(kinds) {
        for p in list.unwrap_or_default() {
            if !seen.insert(p.pid) {
                continue;
            }
            let memory_bytes = match p.used_gpu_memory {
                UsedGpuMemory::Used(m) => Some(m),
                UsedGpuMemory::Unavailable => None,
            };
            let name = std::fs::read_to_string(format!("/proc/{}/comm", p.pid))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("pid {}", p.pid));
            out.push(GpuProcess {
                pid: p.pid,
                name,
                memory_bytes,
                process_type: Some(kind.to_string()),
            });
        }
    }
    out
}

/// `true` si el controlador de kernel de NVIDIA está cargado (es decir, hay
/// GPU NVIDIA que consultar). Sirve para no pagar el coste de NVML —mapear
/// `libnvidia-ml`/`libcuda` son ≈18 MiB de RSS— en máquinas sin hardware
/// NVIDIA: sin controlador no hay métricas NVML que recolectar.
pub fn nvidia_driver_present() -> bool {
    std::fs::read_dir("/proc/driver/nvidia/gpus")
        .ok()
        .and_then(|mut entries| entries.next())
        .is_some()
}

/// Fuente NVML: el manejador se inicializa una vez y se reutiliza.
pub struct NvmlSource {
    nvml: Option<Nvml>,
}

impl Default for NvmlSource {
    fn default() -> Self {
        Self::new()
    }
}

impl NvmlSource {
    /// Inicializa NVML con mejor esfuerzo (sin biblioteca o sin permisos →
    /// fuente vacía, con un `debug` en el log).
    pub fn new() -> Self {
        match Nvml::init() {
            Ok(nvml) => Self { nvml: Some(nvml) },
            Err(e) => {
                debug!(error = %e, "NVML no disponible (¿drivers NVIDIA instalados?)");
                Self { nvml: None }
            }
        }
    }

    /// Recolecta los dispositivos NVIDIA con sus métricas. Devuelve además el
    /// conjunto de BDF canónicas cubiertas, para que la fuente DRM no las
    /// duplique con su fila de respaldo.
    pub fn collect(&self) -> (HashSet<String>, Vec<GpuDeviceSnapshot>) {
        let mut bdfs = HashSet::new();
        let mut devices = Vec::new();
        let Some(nvml) = &self.nvml else {
            return (bdfs, devices);
        };
        let count = nvml.device_count().unwrap_or(0);
        for index in 0..count {
            let Ok(device) = nvml.device_by_index(index) else {
                debug!(index, "no se pudo abrir el dispositivo NVIDIA");
                continue;
            };
            let name = device
                .name()
                .unwrap_or_else(|_| format!("NVIDIA GPU {index}"));
            // BDF canónica para deduplicar contra la enumeración DRM.
            let pci = device.pci_info().ok();
            let id = pci
                .as_ref()
                .and_then(|p| canonical_bdf(&p.bus_id))
                .unwrap_or_else(|| format!("nvidia-{index}"));
            if let Some(p) = &pci {
                if let Some(c) = canonical_bdf(&p.bus_id) {
                    bdfs.insert(c);
                }
            }
            let memory = device.memory_info().ok();
            let temperature = device
                .temperature(TemperatureSensor::Gpu)
                .ok()
                .map(|t| t as f32);
            let power_watts = device
                .power_usage()
                .ok()
                .map(|milliwatts| milliwatts as f32 / 1000.0);
            let utilization = device.utilization_rates().ok().map(|u| u.gpu as f32);
            // Procesos con contexto en esta GPU (compute/graphics) y su VRAM.
            let processes = collect_nvml_processes(&device);

            devices.push(GpuDeviceSnapshot {
                id,
                name,
                vendor: GpuVendor::Nvidia,
                vram_total: memory.as_ref().map(|m| m.total),
                vram_used: memory.as_ref().map(|m| m.used),
                utilization,
                temperature_c: temperature,
                power_watts,
                status: MetricStatus::Available,
                processes,
            });
        }
        (bdfs, devices)
    }
}

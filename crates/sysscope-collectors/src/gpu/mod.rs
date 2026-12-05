//! Recolector de GPU (Etapa 5).
//!
//! Dos fuentes complementarias, un único snapshot:
//!
//! - **NVIDIA vía NVML** ([`nvidia`]): nombre comercial, VRAM, utilización,
//!   temperatura y consumo, con carga dinámica de `libnvidia-ml.so` (sin
//!   biblioteca o sin drivers → la fuente no aporta nada, sin inventar).
//! - **AMD/Intel (y NVIDIA de respaldo) vía DRM sysfs** ([`drm`]):
//!   `/sys/class/drm/cardN` con whitelist de controladores de GPU reales,
//!   VRAM dedicada, utilización, temperatura y consumo desde hwmon, y nombres
//!   comerciales desde `pci.ids` (carga única, filtrada a fabricantes de GPU).
//!
//! Un dispositivo NVIDIA enumerado por NVML no se duplica con su fila DRM:
//! la fuente DRM solo la usa cuando NVML no cubrió esa tarjeta (entonces el
//! nombre sale de `/proc/driver/nvidia/gpus/*/information`). Los procesos con
//! contexto en cada GPU NVIDIA se recolectan vía NVML (compute/graphics + VRAM
//! por proceso); la asociación proceso↔GPU de las cargas de IA detectadas por
//! firma vive en `sysscope-ai` (Etapa 6).

pub mod drm;
pub mod nvidia;

use std::collections::HashSet;

use sysscope_core::models::{GpuSnapshot, MetricStatus};

use drm::PciIds;
use nvidia::NvmlSource;

/// Recolector con estado: la tabla `pci.ids` se carga una sola vez y NVML se
/// inicializa de forma diferida (el escaneo por segundo solo toca sysfs y
/// llamadas NVML ya hechas).
pub struct GpuCollector {
    /// Fuente NVML; `None` hasta comprobar hardware NVIDIA (o si no lo hay).
    nvml: Option<NvmlSource>,
    /// La comprobación de hardware NVIDIA solo se hace una vez.
    nvml_checked: bool,
    pci_ids: PciIds,
}

impl Default for GpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuCollector {
    pub fn new() -> Self {
        Self {
            nvml: None,
            nvml_checked: false,
            pci_ids: PciIds::load(),
        }
    }

    /// Toma una muestra de todos los dispositivos GPU detectados.
    pub fn collect(&mut self) -> GpuSnapshot {
        // NVML diferido: solo se inicializa si el controlador de kernel de
        // NVIDIA está presente (ahorra ≈18 MiB de RSS en máquinas sin ese
        // hardware). Si la biblioteca faltara, la fuente no aporta nada y la
        // fila DRM de respaldo cubre la tarjeta con el nombre del sistema.
        if !self.nvml_checked {
            self.nvml_checked = true;
            if nvidia::nvidia_driver_present() {
                self.nvml = Some(NvmlSource::new());
            }
        }

        // NVML primero: sus BDF canónicas evitan duplicar en la fuente DRM.
        let (nvml_bdfs, mut devices) = match &self.nvml {
            Some(source) => source.collect(),
            None => (HashSet::new(), Vec::new()),
        };
        let bdf_list: Vec<String> = nvml_bdfs.into_iter().collect();
        devices.extend(drm::collect_drm_gpus(&self.pci_ids, &bdf_list));

        // Orden estable por dirección PCI (id) para que la tabla no bailé.
        devices.sort_by(|a, b| a.id.cmp(&b.id));

        // Available con lista vacía es el dato honesto «no hay GPUs»:
        // se enumeró /sys/class/drm y NVML y no apareció ningún dispositivo.
        GpuSnapshot {
            status: MetricStatus::Available,
            devices,
        }
    }
}

use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Fabricante de una GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Unknown,
}

/// Proceso que está usando la GPU.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuProcess {
    pub pid: u32,
    pub name: String,
    /// Memoria de GPU usada por el proceso, en bytes.
    pub memory_bytes: Option<u64>,
    /// Tipo de proceso cuando se puede determinar (p. ej. `inference`,
    /// `graphics`, `compute`).
    pub process_type: Option<String>,
}

/// Snapshot de un dispositivo GPU individual.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDeviceSnapshot {
    /// Identificador estable del dispositivo (dirección PCI o índice).
    pub id: String,
    /// Nombre comercial.
    pub name: String,
    pub vendor: GpuVendor,
    /// VRAM total en bytes, si se expone.
    pub vram_total: Option<u64>,
    /// VRAM usada en bytes, si se expone.
    pub vram_used: Option<u64>,
    /// Porcentaje de utilización de la GPU, si se expone.
    pub utilization: Option<f32>,
    /// Temperatura en °C, si se expone.
    pub temperature_c: Option<f32>,
    /// Consumo eléctrico en watts, si se expone.
    pub power_watts: Option<f32>,
    pub status: MetricStatus,
    /// Procesos usando esta GPU.
    pub processes: Vec<GpuProcess>,
}

/// Snapshot de GPU (todos los dispositivos detectados).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuSnapshot {
    pub status: MetricStatus,
    pub devices: Vec<GpuDeviceSnapshot>,
}

impl GpuSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            devices: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Direcciones PCI BDF — helpers puros compartidos entre el recolector de GPU
// (sysfs/NVML) y la asociación proceso↔GPU (Etapa 6).
// ---------------------------------------------------------------------------

/// `true` si el componente parece una dirección PCI BDF (`0000:04:00.0`).
fn is_bdf_component(component: &str) -> bool {
    let Some((host, rest)) = component.split_once(':') else {
        return false;
    };
    let host_ok = host.len() == 4 && host.chars().all(|c| c.is_ascii_hexdigit());
    // `bb:dd.f`
    let bytes: Vec<&str> = rest.split([':', '.']).collect();
    let devfn_ok = bytes.len() == 3
        && bytes[0].len() == 2
        && bytes[1].len() == 2
        && bytes[2].len() == 1
        && (bytes[0].chars().all(|c| c.is_ascii_hexdigit())
            && bytes[1].chars().all(|c| c.is_ascii_hexdigit())
            && bytes[2].chars().all(|c| c.is_ascii_hexdigit()));
    host_ok && devfn_ok
}

/// Extrae la dirección PCI BDF (`0000:04:00.0`) de una ruta del sysfs.
/// Se toma la ÚLTIMA componente con forma de BDF: en
/// `…/pci0000:00/0000:00:02.2/0000:04:00.0/drm/card2` el puente host
/// (`0000:00:02.2`) aparece antes que el dispositivo final.
pub fn extract_bdf(path: &str) -> Option<String> {
    path.split('/')
        .rev()
        .find(|c| is_bdf_component(c))
        .map(str::to_string)
}

/// Normaliza una BDF a forma canónica `dddd:bb:dd.f` (el dominio de NVML
/// viene con ocho dígitos: `00000000:05:00.0` → `0000:05:00.0`). Sirve para
/// comparar dispositivos de ambos orígenes sin duplicarlos.
pub fn canonical_bdf(bdf: &str) -> Option<String> {
    let lower = bdf.trim().to_ascii_lowercase();
    let mut parts = lower.split(':');
    let domain = parts.next()?;
    let bus = parts.next()?;
    let devfn = parts.next()?;
    if parts.next().is_some() {
        return None; // más de tres grupos: no es una BDF
    }
    let hex = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_hexdigit());
    // Dominio de 4 dígitos (sysfs) u 8 (NVML); bus y function estrictos.
    if !hex(domain, 4) && !hex(domain, 8) {
        return None;
    }
    if !hex(bus, 2) {
        return None;
    }
    let (dd, f) = devfn.split_once('.')?;
    if !hex(dd, 2) || !hex(f, 1) {
        return None;
    }
    let domain_n = u32::from_str_radix(domain, 16).ok()?;
    Some(format!("{domain_n:04x}:{bus}:{dd}.{f}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrae_y_normaliza_direcciones_pci() {
        // Ruta real del sysfs de la tarjeta AMD del banco de pruebas.
        let path = "/sys/devices/pci0000:00/0000:00:02.2/0000:04:00.0/drm/card2";
        assert_eq!(extract_bdf(path).as_deref(), Some("0000:04:00.0"));
        assert!(extract_bdf("/sys/class/drm/card0").is_none());

        // El dominio de NVML viene con 8 dígitos: se normaliza a 4.
        assert_eq!(
            canonical_bdf("00000000:05:00.0").as_deref(),
            Some("0000:05:00.0")
        );
        assert_eq!(
            canonical_bdf("0000:04:00.0").as_deref(),
            Some("0000:04:00.0")
        );
        assert_eq!(
            canonical_bdf("00000000:05:00.0").as_deref(),
            canonical_bdf("0000:05:00.0").as_deref()
        );
        // Formas inválidas: None, nunca pánico.
        assert!(canonical_bdf("no-es-bdf").is_none());
        assert!(canonical_bdf("0000:05").is_none());
        assert!(canonical_bdf("0000:05:00:00.0").is_none());
        assert!(canonical_bdf("gggg:05:00.0").is_none());
        assert!(canonical_bdf("0000:05:00").is_none());
    }
}

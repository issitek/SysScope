//! Lectura de GPUs vía DRM sysfs (AMD/Intel y fallback NVIDIA).
//!
//! Fuentes, todas archivos planos (sin dependencias externas):
//!
//! - `/sys/class/drm/cardN/device/uevent`: controlador (`DRIVER=`) e IDs PCI
//!   (`PCI_ID=`). Solo se consideran GPU los controladores conocidos
//!   (`amdgpu`, `i915`, `xe`, `vc4`, `nvidia`); el resto (captures USB como
//!   `ms912x`, `udl`, `evdi`…) se descarta.
//! - `/sys/class/drm/cardN/device/mem_info_vram_{total,used}`: VRAM dedicada
//!   (amdgpu; i915/xe no la exponen → `None` honesto, su memoria es compartida).
//! - `…/device/gpu_busy_percent`: utilización.
//! - `…/device/hwmon*/temp1_input` (milligrados °C) y `power1_input`
//!   (microwatios): temperatura y consumo.
//! - `/usr/share/*/pci.ids`: nombres comerciales por ID PCI (carga única,
//!   filtrada a los fabricantes de GPU; si no existe el archivo, el nombre
//!   cae a «Vendor [VVVV:DDDD]»).
//! - `/proc/driver/nvidia/gpus/<BDF>/information`: nombre de modelo NVIDIA
//!   como respaldo cuando NVML no está disponible.
//!
//! Los parsers (uevent, pci.ids, BDF, unidades) son funciones puras testeables.

use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use sysscope_core::models::{GpuDeviceSnapshot, GpuVendor, MetricStatus};

/// IDs PCI de los fabricantes de GPU que merecen buscarse en `pci.ids`.
const GPU_VENDORS: &[&str] = &["10de", "1002", "8086"];

/// Rutas candidatas de la base de datos `pci.ids` (varía por distribución).
const PCI_IDS_PATHS: &[&str] = &[
    "/usr/share/hwdata/pci.ids",
    "/usr/share/misc/pci.ids",
    "/usr/share/pciids/pci.ids",
];

// ---------------------------------------------------------------------------
// Parsers puros
// ---------------------------------------------------------------------------

/// Campos de interés de un archivo `uevent` del sysfs.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Uevent {
    pub driver: Option<String>,
    pub pci_id: Option<String>,
}

/// Parsea un `uevent` (líneas `CLAVE=valor`; se ignoran el resto).
pub fn parse_uevent(content: &str) -> Uevent {
    let mut out = Uevent::default();
    for line in content.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "DRIVER" => out.driver = Some(value.trim().to_string()),
            "PCI_ID" => out.pci_id = Some(value.trim().to_string()),
            _ => {}
        }
    }
    out
}

/// Fabricante de GPU a partir del ID PCI (`"1002:699F"`).
pub fn vendor_from_pci_id(pci_id: &str) -> GpuVendor {
    let vendor = pci_id
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match vendor.as_str() {
        "10de" => GpuVendor::Nvidia,
        "1002" => GpuVendor::Amd,
        "8086" => GpuVendor::Intel,
        _ => GpuVendor::Unknown,
    }
}

/// `true` si el controlador DRM corresponde a una GPU de propósito general.
/// Se excluye la fontanería de vídeo (captures USB, adaptadores remotos…).
pub fn is_gpu_driver(driver: &str) -> bool {
    matches!(
        driver,
        "amdgpu" | "i915" | "xe" | "vc4" | "nvidia" | "nvidia-drm"
    )
}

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

/// Milligrados °C del hwmon a grados Celsius.
pub fn millidegrees_to_c(milli: u64) -> f32 {
    milli as f32 / 1000.0
}

/// Microwatios del hwmon a watts.
pub fn microwatts_to_watts(micro: u64) -> f32 {
    micro as f32 / 1_000_000.0
}

/// Nombre del modelo NVIDIA desde `/proc/driver/nvidia/gpus/*/information`
/// (campo `Model:`), para el caso en que NVML no esté disponible.
pub fn parse_nvidia_information(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case("model") {
                let value = value.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

/// Base de datos `pci.ids` reducida a los fabricantes de GPU.
#[derive(Debug, Default)]
pub struct PciIds {
    devices: HashMap<(String, String), String>,
}

impl PciIds {
    /// Busca la base en las rutas conocidas y la carga (mejor esfuerzo: si no
    /// existe, la tabla queda vacía y los nombres caen al respaldo con IDs).
    ///
    /// El parseo es en streaming (línea a línea): el archivo completo (varios
    /// MB) no llega a residir en memoria — solo queda la tabla filtrada a los
    /// fabricantes de GPU.
    pub fn load() -> Self {
        for path in PCI_IDS_PATHS {
            let Ok(file) = std::fs::File::open(path) else {
                continue;
            };
            let reader = std::io::BufReader::new(file);
            let ids = Self::from_lines(reader.lines().map_while(Result::ok));
            if !ids.devices.is_empty() {
                return ids;
            }
        }
        Self::default()
    }

    /// Parsea el contenido completo de `pci.ids` (versión pura, para tests).
    pub fn parse(content: &str) -> Self {
        Self::from_lines(content.lines())
    }

    /// Parser compartido (formato de la pci.ids project): línea de fabricante
    /// `1002<sep>Nombre` (sin indentación) y de dispositivo
    /// `<indent>699f<sep>Lexa…`. El separador `<sep>` puede ser tabulador
    /// (formato upstream) o una corrida de espacios (variantes de distribución,
    /// p. ej. `hwdata` en Fedora). Los comentarios, las líneas malformadas y
    /// los subniveles (subvendor/subdevice, doble indentación) se ignoran;
    /// solo se guardan los dispositivos cuyos fabricantes estén en
    /// [`GPU_VENDORS`].
    fn from_lines<L: AsRef<str>>(lines: impl Iterator<Item = L>) -> Self {
        let mut devices = HashMap::new();
        let mut current_vendor = String::new();
        for line in lines {
            let line = line.as_ref();
            if line.starts_with('#') {
                continue;
            }
            let indented = line.starts_with(['\t', ' ']);
            if indented {
                // Nivel de dispositivo: un solo nivel de indentación; más
                // profundo = subvendor/subdevice (se descartan).
                let body = &line[1..];
                if body.starts_with(['\t', ' ']) {
                    continue;
                }
                if current_vendor.is_empty() {
                    continue;
                }
                if let Some((id, name)) = split_id_name(body) {
                    devices.insert((current_vendor.clone(), id), name);
                }
            } else {
                // Nivel de fabricante (sin indentación).
                if let Some((id, _name)) = split_id_name(line) {
                    current_vendor = id;
                }
            }
        }
        let mut ids = Self { devices };
        // La base completa ocupa varios MB; solo interesan los fabricantes
        // de GPU.
        ids.only_gpu_vendors();
        ids
    }

    /// Descarta todo lo que no pertenezca a un fabricante de GPU (la base
    /// completa ocupa varios MB en memoria; solo interesan tres fabricantes).
    fn only_gpu_vendors(&mut self) {
        self.devices
            .retain(|(vendor, _), _| GPU_VENDORS.contains(&vendor.as_str()));
    }

    /// Nombre comercial de un dispositivo (`vendor_id` y `device_id` en hex).
    pub fn device_name(&self, vendor_id: &str, device_id: &str) -> Option<&str> {
        self.devices
            .get(&(
                vendor_id.trim().to_ascii_lowercase(),
                device_id.trim().to_ascii_lowercase(),
            ))
            .map(String::as_str)
    }
}

// ---------------------------------------------------------------------------
// Lectores sysfs (mejor esfuerzo: archivo ausente → None, nunca pánico)
// ---------------------------------------------------------------------------
fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

/// Encuentra el directorio hwmon del dispositivo (symlink directo o
/// subdirectorio `hwmonN` que exponga `temp1_input`).
fn find_hwmon(device: &Path) -> Option<PathBuf> {
    let direct = device.join("hwmon");
    if direct.join("temp1_input").exists() {
        return Some(direct);
    }
    for entry in std::fs::read_dir(&direct).ok()?.flatten() {
        let path = entry.path();
        if path.join("temp1_input").exists() {
            return Some(path);
        }
    }
    None
}

/// Temperatura (°C) y consumo (W) desde el hwmon del dispositivo.
fn read_thermal_power(device: &Path) -> (Option<f32>, Option<f32>) {
    let hwmon = find_hwmon(device);
    let temperature = hwmon
        .as_deref()
        .and_then(|h| read_u64(&h.join("temp1_input")))
        .map(millidegrees_to_c);
    let power = hwmon
        .as_deref()
        .and_then(|h| read_u64(&h.join("power1_input")))
        .or_else(|| {
            hwmon
                .as_deref()
                .and_then(|h| read_u64(&h.join("power1_average")))
        })
        .map(microwatts_to_watts);
    (temperature, power)
}

/// Divide una línea de `pci.ids` en `id` + `nombre`: el separador puede ser
/// tabulador o espacios (formato varía por distribución). El ID debe ser hex
/// de 4 dígitos; si no, la línea no es de fabricante/dispositivo.
fn split_id_name(line: &str) -> Option<(String, String)> {
    let mut parts = line.splitn(2, char::is_whitespace);
    let id = parts.next()?.trim().to_ascii_lowercase();
    let name = parts.next()?.trim().to_string();
    if id.len() == 4 && id.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() {
        Some((id, name))
    } else {
        None
    }
}

/// Nombre legible de respaldo cuando `pci.ids` no aporta el modelo:
/// «AMD [1002:699F]».
fn fallback_name(vendor: GpuVendor, pci_id: &str) -> String {
    let label = match vendor {
        GpuVendor::Nvidia => "NVIDIA",
        GpuVendor::Amd => "AMD",
        GpuVendor::Intel => "Intel",
        GpuVendor::Unknown => "GPU",
    };
    format!("{label} [{pci_id}]")
}

/// Una tarjeta DRM detectada en `/sys/class/drm`.
struct DrmCard {
    /// Dirección PCI canónica (si se pudo resolver).
    bdf: Option<String>,
    driver: String,
    pci_id: String,
    device_path: PathBuf,
}

/// Enumera las tarjetas `cardN` de `/sys/class/drm` con controlador de GPU.
fn list_drm_cards() -> Vec<DrmCard> {
    let drm_dir = Path::new("/sys/class/drm");
    let Ok(entries) = std::fs::read_dir(drm_dir) else {
        return Vec::new();
    };
    let mut cards = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Solo `cardN` (numérica); descarta conectores (`card0-HDMI-A-1`) y
        // nodos de render (`renderD128`).
        let Some(number) = name.strip_prefix("card") else {
            continue;
        };
        if !number.chars().all(|c| c.is_ascii_digit()) || number.is_empty() {
            continue;
        }
        let device_path = drm_dir.join(&name).join("device");
        let uevent_path = device_path.join("uevent");
        let Ok(content) = std::fs::read_to_string(&uevent_path) else {
            continue; // sin uevent: tarjeta sin controlador asignado
        };
        let uevent = parse_uevent(&content);
        let Some(driver) = uevent.driver else {
            continue;
        };
        if !is_gpu_driver(&driver) {
            continue;
        }
        // La BDF se resuelve siguiendo el symlink `device`.
        let bdf = std::fs::canonicalize(&device_path)
            .ok()
            .and_then(|p| extract_bdf(&p.to_string_lossy()))
            .and_then(|b| canonical_bdf(&b));
        cards.push(DrmCard {
            bdf,
            driver,
            pci_id: uevent.pci_id.unwrap_or_default(),
            device_path,
        });
    }
    cards
}

/// Recoge las GPUs visibles por DRM (AMD/Intel vía sus métricas sysfs;
/// NVIDIA como fila de respaldo solo si NVML no cubrió ya esa tarjeta).
///
/// `nvml_bdfs` contiene las BDF canónicas ya listadas por NVML.
pub fn collect_drm_gpus(pci_ids: &PciIds, nvml_bdfs: &[String]) -> Vec<GpuDeviceSnapshot> {
    let mut out = Vec::new();
    for card in list_drm_cards() {
        // NVIDIA: NVML ya da el dispositivo con métricas completas; la fila
        // DRM solo se usa de respaldo (nombre del archivo `information`).
        if card.driver == "nvidia" || card.driver == "nvidia-drm" {
            let covered = card
                .bdf
                .as_ref()
                .is_some_and(|b| nvml_bdfs.iter().any(|n| n == b));
            if covered {
                continue;
            }
            let name = card
                .bdf
                .as_ref()
                .and_then(|b| {
                    std::fs::read_to_string(format!("/proc/driver/nvidia/gpus/{b}/information"))
                        .ok()
                        .and_then(|c| parse_nvidia_information(&c))
                })
                .unwrap_or_else(|| {
                    let pci = if card.pci_id.is_empty() {
                        "?"
                    } else {
                        card.pci_id.as_str()
                    };
                    fallback_name(vendor_from_pci_id(&card.pci_id), pci)
                });
            out.push(GpuDeviceSnapshot {
                id: card
                    .bdf
                    .clone()
                    .unwrap_or_else(|| format!("drm-{}", card.pci_id)),
                name,
                vendor: GpuVendor::Nvidia,
                vram_total: None,
                vram_used: None,
                utilization: None,
                temperature_c: None,
                power_watts: None,
                status: MetricStatus::Available,
                processes: Vec::new(),
            });
            continue;
        }

        // AMD/Intel: métricas desde sysfs (las ausentes quedan en `None`).
        let device = &card.device_path;
        let vram_total = read_u64(&device.join("mem_info_vram_total"));
        let vram_used = read_u64(&device.join("mem_info_vram_used"));
        let utilization = read_u64(&device.join("gpu_busy_percent"))
            .filter(|v| *v <= 100)
            .map(|v| v as f32);
        let (temperature_c, power_watts) = read_thermal_power(device);

        let vendor = vendor_from_pci_id(&card.pci_id);
        let (vendor_hex, device_hex) = card.pci_id.split_once(':').unwrap_or(("?", "?"));
        let name = pci_ids
            .device_name(vendor_hex, device_hex)
            .map(str::to_string)
            .unwrap_or_else(|| fallback_name(vendor, &card.pci_id));

        out.push(GpuDeviceSnapshot {
            id: card
                .bdf
                .clone()
                .unwrap_or_else(|| format!("drm-{}", card.pci_id)),
            name,
            vendor,
            vram_total,
            vram_used,
            utilization,
            temperature_c,
            power_watts,
            status: MetricStatus::Available,
            // Procesos por GPU: asociación proceso↔GPU en la Etapa 6.
            processes: Vec::new(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_uevent_extrae_controlador_e_ids() {
        let content =
            "MAJOR=226\nMINOR=128\nDRIVER=amdgpu\nPCI_ID=1002:699F\nPCI_SUBSYS_ID=1002:c900\n";
        let uevent = parse_uevent(content);
        assert_eq!(uevent.driver.as_deref(), Some("amdgpu"));
        assert_eq!(uevent.pci_id.as_deref(), Some("1002:699F"));
        // Sin campos: None honestos.
        let empty = parse_uevent("MAJOR=1\n");
        assert_eq!(empty, Uevent::default());
    }

    #[test]
    fn fabricantes_y_controladores_conocidos() {
        assert_eq!(vendor_from_pci_id("1002:699F"), GpuVendor::Amd);
        assert_eq!(vendor_from_pci_id("10DE:15F8"), GpuVendor::Nvidia);
        assert_eq!(vendor_from_pci_id("8086:9bc8"), GpuVendor::Intel);
        assert_eq!(vendor_from_pci_id("basura"), GpuVendor::Unknown);
        assert_eq!(vendor_from_pci_id(""), GpuVendor::Unknown);

        for driver in ["amdgpu", "i915", "xe", "vc4", "nvidia", "nvidia-drm"] {
            assert!(is_gpu_driver(driver), "{driver} debe contar como GPU");
        }
        for driver in ["ms912x", "udl", "evdi", "virtual", ""] {
            assert!(!is_gpu_driver(driver), "{driver} no es una GPU");
        }
    }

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

    #[test]
    fn unidades_hwmon_convertidas() {
        assert_eq!(millidegrees_to_c(36_000), 36.0);
        assert_eq!(microwatts_to_watts(8_246_000), 8.246);
        assert_eq!(microwatts_to_watts(0), 0.0);
    }

    #[test]
    fn modelo_nvidia_desde_archivo_de_informacion() {
        let content =
            "Model: \t\t Tesla P100-PCIE-16GB\nIRQ:   \t\t 83\nBus Location: \t 0000:05:00.0\n";
        assert_eq!(
            parse_nvidia_information(content).as_deref(),
            Some("Tesla P100-PCIE-16GB")
        );
        assert!(parse_nvidia_information("IRQ: 83\n").is_none());
    }

    #[test]
    fn pci_ids_busca_nombres_de_dispositivos_reales() {
        // Fragmento real del formato pci.ids (tabuladores, IDs en minúsculas).
        let content = "# Listado de ejemplo\n1002\tAdvanced Micro Devices, Inc. [AMD/ATI]\n\t\
                         699f\tLexa PRO [Radeon 540/540X/550/550X / RX 540X/550/550X]\n\t\
                         67df\tBaffin [Radeon RX 460]\n10de\tNVIDIA Corporation\n\t\
                         15f8\tGP100GL [Tesla P100 PCIe 16GB]\n8086\tIntel Corporation\n\t\
                         9bc8\tCoffeeLake GT2 [UHD 630]\n1234\tOtro Fabricante\n\t\
                         beef\tDispositivo irrelevante\n";
        let ids = PciIds::parse(content);
        assert_eq!(
            ids.device_name("1002", "699F"),
            Some("Lexa PRO [Radeon 540/540X/550/550X / RX 540X/550/550X]")
        );
        // Insensible a mayúsculas en ambos IDs.
        assert_eq!(
            ids.device_name("10DE", "15F8"),
            Some("GP100GL [Tesla P100 PCIe 16GB]")
        );
        assert_eq!(
            ids.device_name("8086", "9bc8"),
            Some("CoffeeLake GT2 [UHD 630]")
        );
        // Desconocidos: None (el llamador usa el respaldo con IDs).
        assert_eq!(ids.device_name("1234", "beef"), None);
        assert_eq!(ids.device_name("9999", "0000"), None);
    }

    #[test]
    fn pci_ids_reduce_a_fabricantes_de_gpu() {
        let content = "1002\tAMD\n\t699f\tLexa\n1234\tOtro\n\tbeef\tNada\n";
        let mut ids = PciIds::parse(content);
        ids.only_gpu_vendors();
        assert_eq!(ids.device_name("1002", "699f"), Some("Lexa"));
        assert_eq!(
            ids.device_name("1234", "beef"),
            None,
            "no-GPU debe descartarse"
        );
    }

    #[test]
    fn pci_ids_acepta_los_dos_formatos_de_distribucion() {
        // Fragmento real del /usr/share/hwdata/pci.ids de Fedora (separador
        // de espacios, no tabulador).
        let content = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
                       \t699f  Lexa PRO [Radeon 540/540X/550/550X / RX 540X/550/550X]\n";
        let ids = PciIds::parse(content);
        assert_eq!(
            ids.device_name("1002", "699F"),
            Some("Lexa PRO [Radeon 540/540X/550/550X / RX 540X/550/550X]")
        );
        // El subnivel (subvendor, doble indentación) no contamina la tabla.
        let content2 = "1002  AMD\n\t699f  Lexa\n\t\t1002  Subsystem\n10de  NVIDIA\n\t15f8  P100\n";
        let ids2 = PciIds::parse(content2);
        assert_eq!(ids2.device_name("1002", "699f"), Some("Lexa"));
        assert_eq!(ids2.device_name("10de", "15f8"), Some("P100"));
        assert_eq!(
            ids2.devices.len(),
            2,
            "el subvendor no debe registrarse como dispositivo"
        );
    }
}

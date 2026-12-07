//! Consumo eléctrico por componente (Milestone 0.11).
//!
//! Fuentes de este recolector:
//!
//! - **CPU y memoria — Intel RAPL** (`/sys/class/powercap/intel-rapl:*`):
//!   el kernel acumula energía en µJ; los watts se derivan del delta entre
//!   dos lecturas dividido el tiempo transcurrido, con envolvente del
//!   contador (`max_energy_range_uj`) incluida. El dominio `dram` (si la
//!   plataforma lo expone) aporta el raíl de memoria; los dominios
//!   `core`/`uncore` ya están dentro del paquete y no se duplican.
//! - **SSD — hwmon** (`/sys/class/hwmon/hwmon*`): solo para unidades de
//!   almacenamiento con sensor de potencia (`power1_input`/`power1_average`
//!   en µW). La mayoría del hardware no lo expone: el panel muestra N/A
//!   honesto en vez de inventar un valor.
//!
//! La potencia de las GPU NO se mide aquí: el recolector de GPU ya la trae
//! (NVML `power_usage` y hwmon amdgpu) y [`merge_power`] en
//! `sysscope_core::state` compone todo con el total medido.
//!
//! Sin sensores → `MetricStatus::Unsupported`; sensores presentes pero
//! primera muestra (aún sin delta) → `Available` con raíles vacíos.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysscope_core::models::{MetricStatus, PowerRail, PowerSnapshot, PowerSource};

const DEFAULT_POWERCAP_DIR: &str = "/sys/class/powercap";
const DEFAULT_HWMON_DIR: &str = "/sys/class/hwmon";
/// Techo de cordura: por encima de 100 kW se descarta como basura.
const MAX_PLAUSIBLE_WATTS: f32 = 100_000.0;
/// Intervalo mínimo entre muestras RAPL para derivar watts sin ruido.
const MIN_INTERVAL: Duration = Duration::from_millis(50);

/// Muestra previa de un contador RAPL (para el delta de energía).
#[derive(Debug, Clone, Copy)]
struct RaplSample {
    energy_uj: u64,
    at: Instant,
}

/// Recolector con estado: RAPL necesita guardar la muestra anterior.
pub struct PowerCollector {
    powercap_dir: PathBuf,
    hwmon_dir: PathBuf,
    rapl: HashMap<PathBuf, RaplSample>,
}

impl Default for PowerCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerCollector {
    pub fn new() -> Self {
        Self {
            powercap_dir: PathBuf::from(DEFAULT_POWERCAP_DIR),
            hwmon_dir: PathBuf::from(DEFAULT_HWMON_DIR),
            rapl: HashMap::new(),
        }
    }

    /// Variante inyectable para pruebas (sysfs falso en un directorio temporal).
    #[cfg(test)]
    fn with_dirs(powercap: PathBuf, hwmon: PathBuf) -> Self {
        Self {
            powercap_dir: powercap,
            hwmon_dir: hwmon,
            rapl: HashMap::new(),
        }
    }

    /// Toma una muestra de todos los sensores de potencia disponibles.
    pub fn collect(&mut self) -> PowerSnapshot {
        let now = Instant::now();
        let mut rails: Vec<PowerRail> = Vec::new();
        let mut sensors_found = false;
        let mut permission_denied = false;

        let (found, denied) = self.collect_powercap(&mut rails, now);
        sensors_found |= found;
        permission_denied |= denied;
        sensors_found |= self.collect_hwmon_storage(&mut rails);

        let status = if !rails.is_empty() {
            MetricStatus::Available
        } else if permission_denied {
            // RAPL presente pero el kernel restringe `energy_uj` a root
            // (endurecimiento anticanales en varias distros): se anuncia.
            MetricStatus::PermissionDenied
        } else if sensors_found {
            MetricStatus::Available // primera muestra: el delta aún no existe
        } else {
            // Ni RAPL ni hwmon de almacenamiento: métrica no soportada.
            MetricStatus::Unsupported
        };
        let total_watts = rails.iter().map(|r| r.watts).sum();
        PowerSnapshot {
            status,
            rails,
            total_watts,
            denied: permission_denied,
        }
    }

    /// Escanea `/sys/class/powercap`: paquetes (`package-N` → CPU) y
    /// dominios `dram` (→ memoria). Devuelve
    /// (encontró sensores, hubo `energy_uj` ilegible por permisos).
    fn collect_powercap(&mut self, rails: &mut Vec<PowerRail>, now: Instant) -> (bool, bool) {
        let Ok(entries) = std::fs::read_dir(&self.powercap_dir) else {
            return (false, false);
        };
        let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        dirs.sort(); // índices estables entre ticks

        let mut found = false;
        let mut denied = false;
        for dir in &dirs {
            let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            // Solo dominios RAPL de Intel: `intel-rapl:<paq>` o `intel-rapl:<paq>:<dom>`.
            let Some(rest) = name.strip_prefix("intel-rapl:") else {
                continue;
            };
            let mut parts = rest.split(':');
            let Some(pkg) = parts.next() else { continue };
            let domain = parts.next();
            let Ok(index) = pkg.parse::<usize>() else {
                continue;
            };
            let source = match (domain, read_trimmed(&dir.join("name")).as_deref()) {
                (None, Some(n)) if n.starts_with("package") => PowerSource::Cpu,
                // El dominio dram existe solo en algunas plataformas de
                // servidor; core/uncore ya vienen dentro del paquete.
                (Some("dram"), _) => PowerSource::Mem,
                _ => continue,
            };
            found = true;

            // `energy_uj` puede estar restringido a root (endurecimiento
            // anticanales en varios kernels): se registra el denied para
            // que la UI lo anuncie en vez de callarlo.
            let Some(energy_uj) = read_energy_uj(&dir.join("energy_uj"), &mut denied) else {
                continue;
            };
            let max_range_uj = read_u64(&dir.join("max_energy_range_uj")).unwrap_or(0);
            if let Some(prev) = self
                .rapl
                .insert(dir.clone(), RaplSample { energy_uj, at: now })
            {
                if let Some(watts) = rapl_watts(&prev, energy_uj, max_range_uj, now) {
                    rails.push(PowerRail {
                        source,
                        index,
                        watts,
                    });
                }
            }
        }
        // Olvida los directorios que desaparecieron (crecimiento acotado).
        self.rapl.retain(|path, _| dirs.contains(path));
        (found, denied)
    }

    /// Escanea `/sys/class/hwmon` en busca de unidades de almacenamiento con
    /// sensor de potencia. Devuelve si encontró sensores de almacenamiento.
    fn collect_hwmon_storage(&mut self, rails: &mut Vec<PowerRail>) -> bool {
        let Ok(entries) = std::fs::read_dir(&self.hwmon_dir) else {
            return false;
        };
        let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        dirs.sort();

        let mut found = false;
        let mut index = 0usize;
        for dir in dirs {
            let name = read_trimmed(&dir.join("name")).unwrap_or_default();
            // El enlace `device` localiza el bus (nvme/ata); se evalúa en
            // texto plano para no canonicalizar (coste de syscalls).
            let device = std::fs::read_link(dir.join("device"))
                .ok()
                .and_then(|p| p.into_os_string().into_string().ok())
                .unwrap_or_default();
            if !is_storage_hwmon(&name, &device) {
                continue;
            }
            found = true;
            // El índice cuenta dispositivos de almacenamiento, no hwmons.
            let current = index;
            index += 1;
            let Some(microwatts) = read_u64(&dir.join("power1_input"))
                .or_else(|| read_u64(&dir.join("power1_average")))
            else {
                continue; // sensor de temperatura sin potencia: no aporta
            };
            let watts = microwatts as f32 / 1_000_000.0;
            if watts.is_finite() && watts <= MAX_PLAUSIBLE_WATTS {
                rails.push(PowerRail {
                    source: PowerSource::Ssd,
                    index: current,
                    watts,
                });
            }
        }
        found
    }
}

/// Potencia (W) a partir de dos muestras de energía RAPL: delta de µJ
/// dividido los segundos transcurridos, con envolvente del contador.
/// `None` si el intervalo es demasiado corto o el resultado no es plausible.
fn rapl_watts(prev: &RaplSample, cur_uj: u64, max_range_uj: u64, now: Instant) -> Option<f32> {
    let dt = now.duration_since(prev.at);
    if dt < MIN_INTERVAL {
        return None;
    }
    let delta_uj = if cur_uj >= prev.energy_uj {
        cur_uj - prev.energy_uj
    } else if max_range_uj > 0 {
        // El contador envolvió: (rango - previo) + actual.
        (max_range_uj - prev.energy_uj) + cur_uj
    } else {
        return None;
    };
    let watts = delta_uj as f64 / dt.as_secs_f64() / 1_000_000.0;
    if watts.is_finite() && watts <= MAX_PLAUSIBLE_WATTS as f64 {
        Some(watts as f32)
    } else {
        None
    }
}

/// `true` si el hwmon pertenece a un dispositivo de almacenamiento (NVMe,
/// libata o RAID con sensor): se juzga por el `name` del sensor y por la
/// ruta a la que apunta el enlace `device`.
fn is_storage_hwmon(name: &str, device_path: &str) -> bool {
    const STORAGE_NAMES: &[&str] = &[
        "nvme",
        "ahci",
        "ata_piix",
        "ata_generic",
        "mpt3sas",
        "megaraid_sas",
        "megaraid_mm",
        "smartpqi",
        "hpsa",
        "aacraid",
    ];
    STORAGE_NAMES.contains(&name) || device_path.contains("/nvme") || device_path.contains("/ata")
}

fn read_u64(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Lee el contador de energía RAPL marcando `denied` si el kernel restringe
/// `energy_uj` a root (endurecimiento anticanales en varias distros).
fn read_energy_uj(path: &Path, denied: &mut bool) -> Option<u64> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.trim().parse().ok(),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            *denied = true;
            None
        }
        Err(_) => None,
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(energy_uj: u64, at: Instant) -> RaplSample {
        RaplSample { energy_uj, at }
    }

    #[test]
    fn rapl_delta_normal_en_un_segundo() {
        let now = Instant::now();
        let prev = sample(1_000_000, now - Duration::from_secs(1));
        // 2 J en 1 s → 2 W.
        let w = rapl_watts(&prev, 3_000_000, 0, now).expect("debe derivar watts");
        assert!((w - 2.0).abs() < 0.01, "w = {w}");
    }

    #[test]
    fn rapl_mancla_envolvente_del_contador() {
        let now = Instant::now();
        let prev = sample(4_900_000, now - Duration::from_secs(1));
        // Envolvió: (5 M - 4.9 M) + 0.4 M = 0.5 M µJ en 1 s → 0.5 W.
        let w = rapl_watts(&prev, 400_000, 5_000_000, now).expect("debe derivar watts");
        assert!((w - 0.5).abs() < 0.01, "w = {w}");
    }

    #[test]
    fn rapl_rechaza_intervalo_corto_y_basura() {
        let now = Instant::now();
        let prev = sample(0, now);
        assert!(rapl_watts(&prev, 1_000_000, 0, now).is_none()); // dt < 50 ms
        let prev = sample(0, now - Duration::from_secs(1));
        // 200 kW en 1 s: no es plausible → se descarta.
        assert!(rapl_watts(&prev, 200_000_000_000, 0, now).is_none());
    }

    #[test]
    fn hwmon_de_almacenamiento_se_identifica() {
        assert!(is_storage_hwmon("nvme", ""));
        assert!(is_storage_hwmon("ata_piix", ""));
        assert!(is_storage_hwmon("hwmon?", "../../../nvme0"));
        assert!(!is_storage_hwmon("amdgpu", ""));
        assert!(!is_storage_hwmon("coretemp", "../../../cpu"));
    }

    fn write(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn sysfs_falso_produce_railes_cpu_y_ssd() {
        let base = std::env::temp_dir().join(format!("sysscope-power-{}", std::process::id()));
        let powercap = base.join("powercap");
        let hwmon = base.join("hwmon");
        let pkg = powercap.join("intel-rapl:0");
        write(&pkg.join("name"), "package-0\n");
        write(&pkg.join("energy_uj"), "0\n");
        write(&pkg.join("max_energy_range_uj"), "1000000000\n");
        write(&hwmon.join("hwmon1").join("name"), "nvme\n");
        write(&hwmon.join("hwmon1").join("power1_input"), "12500000\n"); // 12.5 W

        let mut collector = PowerCollector::with_dirs(powercap.clone(), hwmon.clone());
        // Primera muestra: el RAPL aún no tiene delta (honesto: sin watts).
        let first = collector.collect();
        assert_eq!(first.status, MetricStatus::Available);
        assert!(
            first.rails.iter().all(|r| r.source != PowerSource::Cpu),
            "sin delta no hay raíl de CPU: {:?}",
            first.rails
        );
        // El SSD instantáneo sí aparece desde la primera lectura.
        let ssd: Vec<&PowerRail> = first
            .rails
            .iter()
            .filter(|r| r.source == PowerSource::Ssd)
            .collect();
        assert_eq!(ssd.len(), 1);
        assert!((ssd[0].watts - 12.5).abs() < 0.01);

        // Segunda muestra 80 ms después: el delta ya da watts de CPU.
        std::thread::sleep(Duration::from_millis(80));
        write(&pkg.join("energy_uj"), "80000\n"); // 80 mJ en ≥80 ms → ≥1 W
        let second = collector.collect();
        let cpu: Vec<&PowerRail> = second
            .rails
            .iter()
            .filter(|r| r.source == PowerSource::Cpu)
            .collect();
        assert_eq!(cpu.len(), 1, "raíles: {:?}", second.rails);
        assert_eq!(cpu[0].label(), "CPU-0");
        assert!(cpu[0].watts >= 0.5 && cpu[0].watts <= 50.0);
        assert!(second.total_watts > 12.5);
        assert!(!second.denied, "sysfs legible: sin denied");

        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn sin_sensores_el_estado_es_unsupported() {
        let base =
            std::env::temp_dir().join(format!("sysscope-power-vacío-{}", std::process::id()));
        let mut collector = PowerCollector::with_dirs(base.join("powercap"), base.join("hwmon"));
        let snapshot = collector.collect();
        assert_eq!(snapshot.status, MetricStatus::Unsupported);
        assert!(snapshot.rails.is_empty());
        assert_eq!(snapshot.total_watts, 0.0);
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn rapl_restringido_a_root_reporta_permission_denied() {
        use std::os::unix::fs::PermissionsExt;

        let base =
            std::env::temp_dir().join(format!("sysscope-power-denied-{}", std::process::id()));
        let powercap = base.join("powercap");
        let pkg = powercap.join("intel-rapl:0");
        write(&pkg.join("name"), "package-0\n");
        write(&pkg.join("energy_uj"), "123\n");
        write(&pkg.join("max_energy_range_uj"), "1000\n");
        let energy = pkg.join("energy_uj");

        // Se recolecta con el archivo ilegible: como root el kernel ignora
        // los permisos, así que el caso solo se afirma para usuarios normales.
        std::fs::set_permissions(&energy, PermissionsExt::from_mode(0o000)).unwrap();
        let readable = std::fs::read_to_string(&energy).is_ok();
        let mut collector = PowerCollector::with_dirs(powercap.clone(), base.join("hwmon"));
        let snapshot = collector.collect();
        std::fs::set_permissions(&energy, PermissionsExt::from_mode(0o644)).ok();
        std::fs::remove_dir_all(&base).ok();

        if readable {
            return;
        }
        assert_eq!(snapshot.status, MetricStatus::PermissionDenied);
        assert!(snapshot.denied, "el denied debe viajar en el snapshot");
        assert!(snapshot.rails.is_empty());
        assert_eq!(snapshot.total_watts, 0.0);
    }
}

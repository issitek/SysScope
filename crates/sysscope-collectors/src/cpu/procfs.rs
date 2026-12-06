//! Lectores puros de `/proc` para CPU.
//!
//! Todas las funciones aquí son deterministas y no tocan el sistema de
//! archivos: reciben el contenido ya leído. Esto las hace fáciles de probar con
//! fixtures (ver `tests/fixtures/`).

use std::collections::BTreeMap;

use sysscope_core::models::CpuTimes;

/// Topología y frecuencias de CPU obtenidas de `/proc/cpuinfo`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuInfo {
    /// Cantidad de núcleos lógicos (bloques `processor`).
    pub logical_cores: u32,
    /// Cantidad de núcleos físicos, si se puede deducir.
    ///
    /// Se calcula sumando `cpu cores` de cada `physical id` distinto, lo que
    /// refleja correctamente el hyper-threading (varios lógicos por físico).
    pub physical_cores: Option<u32>,
    /// Frecuencias "cpu MHz" leídas (una por bloque de procesador).
    pub frequencies_mhz: Vec<f32>,
}

/// Analiza el contenido de `/proc/stat`.
///
/// Devuelve la línea agregada `cpu` y los tiempos de cada núcleo lógico
/// (`cpuN`), identificados por su número. Las demás líneas (`intr`, `ctxt`,
/// `btime`, …) se ignoran.
pub fn parse_stat(content: &str) -> Option<(CpuTimes, Vec<(u32, CpuTimes)>)> {
    let mut aggregate: Option<CpuTimes> = None;
    let mut cores: Vec<(u32, CpuTimes)> = Vec::new();

    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        let label = parts[0];
        if label == "cpu" {
            if let Some(times) = parse_times(&parts[1..]) {
                aggregate = Some(times);
            }
        } else if let Some(rest) = label.strip_prefix("cpu") {
            if let Ok(id) = rest.parse::<u32>() {
                if let Some(times) = parse_times(&parts[1..]) {
                    cores.push((id, times));
                }
            }
        }
    }

    Some((aggregate?, cores))
}

/// Convierte los campos numéricos de una línea de `/proc/stat` en [`CpuTimes`].
///
/// Se esperan al menos 8 valores (user, nice, system, idle, iowait, irq,
/// softirq, steal); los campos `guest`/`guest_nice` adicionales se ignoran
/// porque el kernel ya los incluye en `user`/`nice`.
fn parse_times(fields: &[&str]) -> Option<CpuTimes> {
    if fields.len() < 8 {
        return None;
    }
    Some(CpuTimes {
        user: fields[0].parse().ok()?,
        nice: fields[1].parse().ok()?,
        system: fields[2].parse().ok()?,
        idle: fields[3].parse().ok()?,
        iowait: fields[4].parse().ok()?,
        irq: fields[5].parse().ok()?,
        softirq: fields[6].parse().ok()?,
        steal: fields[7].parse().ok()?,
    })
}

/// Analiza el contenido de `/proc/loadavg`, devolviendo el load average de
/// 1, 5 y 15 minutos.
pub fn parse_loadavg(content: &str) -> Option<[f64; 3]> {
    let mut parts = content.split_whitespace();
    let one = parts.next()?.parse().ok()?;
    let five = parts.next()?.parse().ok()?;
    let fifteen = parts.next()?.parse().ok()?;
    Some([one, five, fifteen])
}

/// Analiza el contenido de `/proc/cpuinfo`.
///
/// Extrae la topología (lógicos/físicos) y las frecuencias reportadas. Los
/// bloques de procesador están separados por líneas en blanco.
pub fn parse_cpuinfo(content: &str) -> CpuInfo {
    let mut info = CpuInfo::default();
    // physical id -> cpu cores de ese paquete (se inserta una sola vez).
    let mut packages: BTreeMap<u32, u32> = BTreeMap::new();
    let mut cur_phys: Option<u32> = None;
    let mut cur_cores: Option<u32> = None;

    for line in content.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "processor" => {
                // Inicio de un nuevo bloque: vuelca el paquete anterior.
                if let (Some(p), Some(c)) = (cur_phys, cur_cores) {
                    packages.entry(p).or_insert(c);
                }
                cur_phys = None;
                cur_cores = None;
                if value.parse::<u32>().is_ok() {
                    info.logical_cores += 1;
                }
            }
            "physical id" => cur_phys = value.parse().ok(),
            "cpu cores" => cur_cores = value.parse().ok(),
            "cpu MHz" => {
                if let Ok(mhz) = value.parse::<f32>() {
                    info.frequencies_mhz.push(mhz);
                }
            }
            _ => {}
        }
    }
    // Vuelca el último paquete.
    if let (Some(p), Some(c)) = (cur_phys, cur_cores) {
        packages.entry(p).or_insert(c);
    }

    info.physical_cores = if packages.is_empty() {
        None
    } else {
        Some(packages.values().sum())
    };
    info
}

/// Frecuencia media a partir de las muestras de `/proc/cpuinfo`, si existen.
pub fn average_frequency(info: &CpuInfo) -> Option<f32> {
    if info.frequencies_mhz.is_empty() {
        None
    } else {
        Some(info.frequencies_mhz.iter().sum::<f32>() / info.frequencies_mhz.len() as f32)
    }
}

/// Analiza el contenido de `/proc/uptime`: el primer campo son los segundos
/// transcurridos desde el arranque (con fracción); devuelve el entero truncado.
pub fn parse_uptime(content: &str) -> Option<u64> {
    content
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
        .map(|secs| secs as u64)
}

/// Drivers hwmon conocidos que reportan la temperatura de la CPU (paquete).
const CPU_HWMON_DRIVERS: &[&str] = &[
    "k10temp",     // AMD
    "coretemp",    // Intel
    "zenpower",    // AMD (driver comunitario)
    "cpu_thermal", // ARM/SoC
    "cpu_thermal_vrm",
    "soc_thermal",
];

/// Rango de cordura para una temperatura de CPU en °C: fuera de él se
/// descarta la lectura (sensores rotos o unidades mal interpretadas).
const TEMP_SANITY_RANGE: (f32, f32) = (0.0, 150.0);

/// Busca la temperatura de la CPU en el árbol hwmon (`root`, p. ej.
/// `/sys/class/hwmon`).
///
/// Explora `hwmon*/name` buscando un driver conocido (k10temp, coretemp, …) y
/// lee su `temp1_input` (milligrados Celsius). Si hay varios sensores que
/// coinciden, devuelve el máximo (temperatura de paquete). Best effort:
/// `None` si no hay nada legible — la UI nunca inventa una temperatura.
///
/// La raíz es un parámetro para poder probarla con árboles de fixtures.
pub fn find_cpu_temperature(root: &str) -> Option<f32> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<f32> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        let Ok(name) = std::fs::read_to_string(dir.join("name")) else {
            continue;
        };
        if !CPU_HWMON_DRIVERS.contains(&name.trim()) {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(dir.join("temp1_input")) else {
            continue;
        };
        let Ok(milli) = raw.trim().parse::<f64>() else {
            continue;
        };
        let celsius = (milli / 1000.0) as f32;
        if !(TEMP_SANITY_RANGE.0..=TEMP_SANITY_RANGE.1).contains(&celsius) {
            continue;
        }
        best = match best {
            Some(b) => Some(b.max(celsius)),
            None => Some(celsius),
        };
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_uptime_trunca_la_fraccion() {
        assert_eq!(parse_uptime("367294.62 145423.10"), Some(367294));
        assert_eq!(parse_uptime("0.00 0.00"), Some(0));
        assert_eq!(parse_uptime(""), None);
        assert_eq!(parse_uptime("basura"), None);
    }

    #[test]
    fn find_cpu_temperature_elige_sensores_conocidos_y_el_maximo() {
        let root = std::env::temp_dir().join(format!("sysscope-hwmon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // hwmon0: AMD k10temp a 45.5 °C → se tiene en cuenta.
        std::fs::create_dir_all(root.join("hwmon0")).unwrap();
        std::fs::write(root.join("hwmon0/name"), "k10temp\n").unwrap();
        std::fs::write(root.join("hwmon0/temp1_input"), "45500").unwrap();
        // hwmon1: sensor no-CPU (NVMe) → se ignora aunque esté más caliente.
        std::fs::create_dir_all(root.join("hwmon1")).unwrap();
        std::fs::write(root.join("hwmon1/name"), "nvme").unwrap();
        std::fs::write(root.join("hwmon1/temp1_input"), "99000").unwrap();
        // hwmon2: coretemp a 52 °C → máximo entre los sensores de CPU.
        std::fs::create_dir_all(root.join("hwmon2")).unwrap();
        std::fs::write(root.join("hwmon2/name"), "coretemp").unwrap();
        std::fs::write(root.join("hwmon2/temp1_input"), "52000").unwrap();
        // hwmon3: driver de CPU con lectura inválida → se descarta sin fallo.
        std::fs::create_dir_all(root.join("hwmon3")).unwrap();
        std::fs::write(root.join("hwmon3/name"), "coretemp").unwrap();
        std::fs::write(root.join("hwmon3/temp1_input"), "no-es-numero").unwrap();
        // hwmon4: lectura fuera del rango de cordura → se descarta.
        std::fs::create_dir_all(root.join("hwmon4")).unwrap();
        std::fs::write(root.join("hwmon4/name"), "k10temp").unwrap();
        std::fs::write(root.join("hwmon4/temp1_input"), "999000000").unwrap();

        assert_eq!(find_cpu_temperature(root.to_str().unwrap()), Some(52.0));
        // Raíz inexistente: None honesto, sin pánico.
        assert_eq!(
            find_cpu_temperature(root.join("no-existe").to_str().unwrap()),
            None
        );
        std::fs::remove_dir_all(&root).ok();
    }
}

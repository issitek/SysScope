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

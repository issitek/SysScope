//! Asociación proceso↔GPU mediante descriptores abiertos (Etapa 6).
//!
//! Un proceso que usa una GPU tiene abierto su nodo de dispositivo:
//!
//! - NVIDIA: `/dev/nvidia<minor>` — el `minor` de cada GPU sale del campo
//!   `Device Minor:` de `/proc/driver/nvidia/gpus/<BDF>/information`.
//! - AMD/Intel (DRM): `/dev/dri/cardN` o `/dev/dri/renderDNN` — cada nodo se
//!   mapea a su BDF siguiendo el symlink sysfs `/sys/class/drm/<node>/device`.
//!
//! Las BDF canónicas (ver [`sysscope_core::models::canonical_bdf`]) son las
//! mismas que identifican a los dispositivos en [`GpuSnapshot`][1], de modo
//! que la UI puede unir carga↔dispositivo sin ambigüedad.
//!
//! El escaneo de `/proc/PID/fd` son syscalls: está pensado para correr fuera
//! del bucle asíncrono (`spawn_blocking`), acotado a los PIDs de las cargas
//! detectadas (típicamente de cero a unos pocos). Sin permisos para leer los
//! fds de un proceso, su enlace queda `None` honesto.
//!
//! [1]: sysscope_core::models::GpuSnapshot

use std::collections::HashMap;
use std::path::Path;

use sysscope_core::models::{canonical_bdf, extract_bdf, AiGpuLink, AiWorkload};

/// Parsea el campo `Device Minor:` del archivo `information` de NVIDIA
/// (`Device Minor:      0`).
pub fn parse_device_minor(content: &str) -> Option<u32> {
    for line in content.lines() {
        if let Some((key, value)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case("device minor") {
                if let Ok(minor) = value.trim().parse() {
                    return Some(minor);
                }
            }
        }
    }
    None
}

/// Mapa `minor` de NVIDIA → BDF canónica, leído de
/// `/proc/driver/nvidia/gpus/<BDF>/information`. Vacío si no hay drivers
/// NVIDIA (fuente honesta, nunca inventada).
pub fn nvidia_minor_map() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(entries) = std::fs::read_dir("/proc/driver/nvidia/gpus") else {
        return map;
    };
    for entry in entries.flatten() {
        // El nombre del directorio ES la BDF (p. ej. `0000:05:00.0`).
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(bdf) = canonical_bdf(&name) else {
            continue;
        };
        let info = entry.path().join("information");
        if let Ok(content) = std::fs::read_to_string(info) {
            if let Some(minor) = parse_device_minor(&content) {
                map.insert(minor, bdf);
            }
        }
    }
    map
}

/// Mapa nodo `/dev/dri` (`cardN`, `renderDNN`) → BDF canónica, siguiendo el
/// symlink sysfs `<nodo>/device`. Vacío si no hay DRM.
pub fn dri_node_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let drm_dir = Path::new("/sys/class/drm");
    let Ok(entries) = std::fs::read_dir(drm_dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let node = entry.file_name().to_string_lossy().to_string();
        // Solo nodos reales (`cardN`/`renderDNN`): los conectores
        // (`card0-HDMI-A-1`) y el resto se descartan.
        if !is_dri_node(&node) {
            continue;
        }
        let device = drm_dir.join(&node).join("device");
        if let Ok(real) = std::fs::canonicalize(&device) {
            if let Some(bdf) = extract_bdf(&real.to_string_lossy()).and_then(|b| canonical_bdf(&b))
            {
                map.insert(node, bdf);
            }
        }
    }
    map
}

/// `true` si `node` es `<prefix>` seguido solo de dígitos (al menos uno).
fn entry_prefix_is(node: &str, prefix: &str) -> bool {
    match node.strip_prefix(prefix) {
        Some(rest) => !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

/// `true` si el nombre es un nodo DRM real: `cardN` o `renderDNN`.
pub fn is_dri_node(node: &str) -> bool {
    entry_prefix_is(node, "card") || entry_prefix_is(node, "renderD")
}

/// Función pura: destino de un descriptor (nodo de dispositivo) → BDF
/// canónica de la GPU, dados los dos mapas. `None` honesto para nodos que no
/// son GPU o que no están en los mapas.
pub fn bdf_for_device_node(
    target: &str,
    nvidia: &HashMap<u32, String>,
    dri: &HashMap<String, String>,
) -> Option<String> {
    if let Some(rest) = target.strip_prefix("/dev/nvidia") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(minor) = rest.parse::<u32>() {
                return nvidia.get(&minor).cloned();
            }
        }
        return None; // p. ej. /dev/nvidiactl: no identifica una GPU
    }
    if let Some(node) = target.strip_prefix("/dev/dri/") {
        return dri.get(node).cloned();
    }
    None
}

/// Primera GPU con descriptor abierto por el proceso. `None`: sin GPU o sin
/// permisos para leer sus fds (honesto, nunca inventado).
pub fn scan_pid_gpus(
    pid: u32,
    nvidia: &HashMap<u32, String>,
    dri: &HashMap<String, String>,
) -> Option<String> {
    let fd_dir = format!("/proc/{pid}/fd");
    let entries = std::fs::read_dir(fd_dir).ok()?;
    for entry in entries.flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else {
            continue;
        };
        if let Some(bdf) = bdf_for_device_node(&target.to_string_lossy(), nvidia, dri) {
            return Some(bdf);
        }
    }
    None
}

/// Escanea los PIDs de las cargas detectadas: un enlace por PID (`gpu: None`
/// si no tiene descriptor de GPU). Los mapas se construyen una vez por escaneo.
pub fn scan_gpu_links(pids: &[u32]) -> Vec<AiGpuLink> {
    let nvidia = nvidia_minor_map();
    let dri = dri_node_map();
    pids.iter()
        .map(|&pid| AiGpuLink {
            pid,
            gpu: scan_pid_gpus(pid, &nvidia, &dri),
        })
        .collect()
}

/// Fusiona los enlaces en las cargas por PID (función pura): las cargas cuyo
/// PID no aparece en los enlaces conservan `gpu: None`.
pub fn apply_links(workloads: &mut [AiWorkload], links: &[AiGpuLink]) {
    for w in workloads.iter_mut() {
        if let Some(link) = links.iter().find(|l| l.pid == w.pid) {
            w.gpu = link.gpu.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::RuntimeKind;

    fn workload(pid: u32) -> AiWorkload {
        AiWorkload {
            pid,
            name: "ollama".to_string(),
            user: "test".to_string(),
            runtime: RuntimeKind::Ollama,
            container: None,
            gpu: None,
        }
    }

    #[test]
    fn parsea_el_minor_de_informacion_nvidia() {
        // Fragmento real del information de la Tesla P100 del banco.
        let content = "Model: \t\t Tesla P100-PCIE-16GB\nIRQ:   \t\t 83\n\
                       Device Minor: \t 0\nGPU Excluded:\t No\n";
        assert_eq!(parse_device_minor(content), Some(0));
        let content2 = "Device Minor: \t 12\n";
        assert_eq!(parse_device_minor(content2), Some(12));
        assert_eq!(parse_device_minor("Model: X\n"), None);
        assert_eq!(parse_device_minor("Device Minor: \t basura\n"), None);
    }

    #[test]
    fn mapea_nodos_de_dispositivo_a_bdf() {
        let mut nvidia = HashMap::new();
        nvidia.insert(0u32, "0000:05:00.0".to_string());
        let mut dri = HashMap::new();
        dri.insert("renderD128".to_string(), "0000:04:00.0".to_string());
        dri.insert("card0".to_string(), "0000:04:00.0".to_string());

        assert_eq!(
            bdf_for_device_node("/dev/nvidia0", &nvidia, &dri).as_deref(),
            Some("0000:05:00.0")
        );
        assert_eq!(
            bdf_for_device_node("/dev/dri/renderD128", &nvidia, &dri).as_deref(),
            Some("0000:04:00.0")
        );
        assert_eq!(
            bdf_for_device_node("/dev/dri/card0", &nvidia, &dri).as_deref(),
            Some("0000:04:00.0")
        );
        // Nodos que no son GPU o que no están en los mapas: None.
        assert!(bdf_for_device_node("/dev/nvidia12", &nvidia, &dri).is_none());
        assert!(bdf_for_device_node("/dev/nvidiactl", &nvidia, &dri).is_none());
        assert!(bdf_for_device_node("/dev/dri/card9", &nvidia, &dri).is_none());
        assert!(bdf_for_device_node("/dev/null", &nvidia, &dri).is_none());
        assert!(bdf_for_device_node("/dev/dri", &nvidia, &dri).is_none());
    }

    #[test]
    fn reconoce_nodos_dri_reales() {
        assert!(is_dri_node("card0"));
        assert!(is_dri_node("card12"));
        assert!(is_dri_node("renderD128"));
        assert!(is_dri_node("renderD254"));
        // Conectores y otros: no.
        assert!(!is_dri_node("card0-HDMI-A-1"));
        assert!(!is_dri_node("card"));
        assert!(!is_dri_node("renderD"));
        assert!(!is_dri_node("version"));
    }

    #[test]
    fn fusiona_enlaces_por_pid() {
        let mut workloads = vec![workload(10), workload(20)];
        let links = vec![
            AiGpuLink {
                pid: 10,
                gpu: Some("0000:05:00.0".to_string()),
            },
            AiGpuLink {
                pid: 99, // carga que ya no existe: se ignora
                gpu: Some("0000:04:00.0".to_string()),
            },
        ];
        apply_links(&mut workloads, &links);
        assert_eq!(workloads[0].gpu.as_deref(), Some("0000:05:00.0"));
        // PID 20 sin enlace: None honesto.
        assert_eq!(workloads[1].gpu, None);
    }

    #[test]
    fn mapas_reales_no_panean_y_el_pid_propio_no_tiene_gpu() {
        // Smoke sobre la máquina real: los mapas se construyen o quedan
        // vacíos, nunca pánico.
        let _ = nvidia_minor_map();
        let _ = dri_node_map();
        // El propio proceso de test no tiene descriptores de GPU.
        let links = scan_gpu_links(&[std::process::id()]);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].pid, std::process::id());
        assert!(links[0].gpu.is_none());
    }
}

//! Recolector de almacenamiento (Etapa 3).
//!
//! Enumera los sistemas de archivos montados con el API de discos de
//! `sysinfo` (que internamente lee `/proc/mounts` y consulta `statvfs` —el
//! equivalente POSIX de `statfs`— para la capacidad) y complementa cada
//! entrada con:
//!
//! - **Filtrado propio**: además de los pseudo-filesystems que sysinfo ya
//!   excluye (rootfs, sysfs, proc, devtmpfs, cgroup, pstore, squashfs,
//!   iso9660, devpts, hugetlbfs, mqueue, rpc_pipefs, montajes bajo `/sys`,
//!   `/proc` y `/run` salvo `/run/media`, y CIFS/NFS/autofs para no bloquearse
//!   en montajes de red caídos), se descartan los overlays de contenedores,
//!   filesystems de namespace/pseudo y variables de firmware.
//! - **Detección de crecimiento**: por punto de montaje se conserva la primera
//!   muestra de la sesión (`baselines`) y se reporta la variación de porcentaje
//!   desde entonces (`growth_percent`).
//! - **E/S por dispositivo**: los totales de lectura/escritura de
//!   `/proc/diskstats` solo tienen sentido en dispositivos de bloque, así que
//!   se rellenan únicamente cuando el dispositivo viene de `/dev/`.
//!
//! La tmpfs sí se incluye (feature `linux-tmpfs`): es almacenamiento real
//! respaldado por RAM y puede llenarse. Los montajes de red (CIFS/NFS) se
//! excluyen a propósito: un `statvfs` colgado congelaría el dashboard.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use sysinfo::{DiskRefreshKind, Disks};
use tracing::debug;

use sysscope_core::models::{DiskSnapshot, FileSystemSnapshot, MetricStatus};

pub mod analyzer;

/// Filesystem types que se descartan además del filtro interno de sysinfo:
/// overlays de contenedores (ruido en el host), filesystems de namespace,
/// pseudo-filesystems restantes y variables de firmware.
const DENIED_FS_TYPES: &[&str] = &[
    "overlay",
    "nsfs",
    "securityfs",
    "selinuxfs",
    "configfs",
    "tracefs",
    "debugfs",
    "binfmt_misc",
    "fusectl",
    "bpf",
    "ramfs",
    "portal",
    "gvfsd-fuse",
    "sunrpc",
    "efivarfs",
    "rpc_pipefs",
    "autofs",
];

/// `true` si el tipo de filesystem merece mostrarse en el dashboard.
///
/// Función pura (testeable): lista de denegación, alineada con lo que muestra
/// `df` por defecto (filesystems de bloque reales + tmpfs).
fn is_interesting_fs(fs_type: &str) -> bool {
    !DENIED_FS_TYPES.contains(&fs_type) && !fs_type.starts_with("fuse.")
}

/// Calcula usado y porcentaje al estilo `df`: `used = total - available`
/// (el disponible excluye el espacio reservado para root) y
/// `percent = used / total`. Función pura, con saturación ante datos raros.
fn usage_stats(total: u64, available: u64) -> (u64, f32) {
    let used = total.saturating_sub(available);
    let percent = if total > 0 {
        (used as f32 / total as f32) * 100.0
    } else {
        0.0
    };
    (used, percent)
}

/// Recolector con estado: conserva la instancia de [`Disks`] entre muestras,
/// la línea base de crecimiento por punto de montaje y los totales de E/S
/// anteriores (para calcular tasas bytes/segundo).
#[derive(Default)]
pub struct StorageCollector {
    /// `None` hasta la primera colectura exitosa (o si falla siempre).
    disks: Option<Disks>,
    /// mount_point -> porcentaje de uso de la primera muestra de la sesión.
    baselines: HashMap<String, f32>,
    /// mount_point -> (totales de lectura/escritura previos, instante de esa
    /// muestra). Las tasas `read_bps`/`write_bps` son el delta entre muestras.
    prev_io: HashMap<String, (u64, u64, Instant)>,
}

impl StorageCollector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toma una muestra: refresca la lista de discos (eliminando los ya
    /// desmontados) y construye el snapshot normalizado.
    pub fn collect(&mut self) -> DiskSnapshot {
        // Capacidad vía statvfs + E/S vía /proc/diskstats. El tipo de unidad
        // (HDD/SSD) no se pide: no se muestra y encarece el refresco.
        let kind = DiskRefreshKind::nothing().with_storage().with_io_usage();
        if self.disks.is_none() {
            match Disks::new_with_refreshed_list_specifics(kind) {
                Ok(disks) => self.disks = Some(disks),
                Err(e) => {
                    debug!(error = %e, "no se pudo inicializar la enumeración de discos");
                    return DiskSnapshot::unavailable(MetricStatus::Error(e.to_string()));
                }
            }
        }
        // `remove_not_listed = true`: vista en vivo (los desmontajes salen).
        let disks = self.disks.as_mut().expect("inicializado arriba");
        disks.refresh_specifics(true, kind);

        let mut filesystems: Vec<FileSystemSnapshot> = Vec::new();
        let now = Instant::now();
        for disk in disks.iter() {
            let fs_type = disk.file_system().to_string_lossy().into_owned();
            if !is_interesting_fs(&fs_type) {
                continue;
            }
            let total = disk.total_space();
            let available = disk.available_space();
            if total == 0 {
                // Pseudo-filesystem sin capacidad significativa (statvfs
                // falló o devuelve 0): fuera.
                continue;
            }
            let (used, percent) = usage_stats(total, available);
            let mount_point = disk.mount_point().to_string_lossy().into_owned();
            let baseline = self.baselines.entry(mount_point.clone()).or_insert(percent);
            let device = disk.name().to_string_lossy().into_owned();
            let usage = disk.usage();
            // Los totales de /proc/diskstats solo existen para dispositivos de
            // bloque; para tmpfs/overlay/etc. serían 0 engañosos.
            let block_device = device.starts_with("/dev/");
            // Tasas entre la muestra anterior y la actual (0.0 en la primera
            // o si el contador del dispositivo se reinició: saturating_sub).
            let (read_bps, write_bps) = if block_device {
                let cur = (usage.total_read_bytes, usage.total_written_bytes);
                let rates = match self.prev_io.get(&mount_point) {
                    Some(&(prev_r, prev_w, prev_t)) => {
                        let dt = now.duration_since(prev_t).as_secs_f64();
                        if dt > 0.001 {
                            (
                                cur.0.saturating_sub(prev_r) as f64 / dt,
                                cur.1.saturating_sub(prev_w) as f64 / dt,
                            )
                        } else {
                            (0.0, 0.0)
                        }
                    }
                    None => (0.0, 0.0),
                };
                self.prev_io
                    .insert(mount_point.clone(), (cur.0, cur.1, now));
                rates
            } else {
                (0.0, 0.0)
            };
            filesystems.push(FileSystemSnapshot {
                mount_point,
                device,
                fs_type,
                total,
                used,
                available,
                usage_percent: percent,
                growth_percent: percent - *baseline,
                read_bytes: block_device.then_some(usage.total_read_bytes),
                write_bytes: block_device.then_some(usage.total_written_bytes),
                read_bps,
                write_bps,
            });
        }

        // Olvida la línea base de montajes que ya no están (evita crecer sin
        // límite tras desmontajes prolongados).
        let live: HashSet<&str> = filesystems.iter().map(|f| f.mount_point.as_str()).collect();
        self.baselines.retain(|m, _| live.contains(m.as_str()));
        self.prev_io.retain(|m, _| live.contains(m.as_str()));

        // Orden determinista y familiar (como `df`): por punto de montaje.
        filesystems.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
        DiskSnapshot {
            status: MetricStatus::Available,
            filesystems,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_filtro_deny_excluye_pseudo_fs_y_conserva_los_reales() {
        // Descartados: overlays de contenedores, namespaces, firmware…
        for fs in [
            "overlay",
            "nsfs",
            "efivarfs",
            "securityfs",
            "portal",
            "gvfsd-fuse",
        ] {
            assert!(!is_interesting_fs(fs), "{fs} debe descartarse");
        }
        assert!(!is_interesting_fs("fuse.blabla"), "fuse.* debe descartarse");
        // Conservados: filesystems de bloque reales y tmpfs (como `df`).
        for fs in [
            "ext4", "xfs", "btrfs", "vfat", "ntfs", "exfat", "f2fs", "zfs", "bcachefs", "tmpfs",
        ] {
            assert!(is_interesting_fs(fs), "{fs} debe conservarse");
        }
    }

    #[test]
    fn usage_stats_calcula_usado_y_porcentaje() {
        // Comparación aproximada: 600/1000 no es exacto en f32.
        let (used, percent) = usage_stats(1000, 400);
        assert_eq!(used, 600);
        assert!((percent - 60.0).abs() < 0.001, "percent = {percent}");
        // total=0: sin división por cero.
        assert_eq!(usage_stats(0, 0), (0, 0.0));
        // available > total (datos raros): saturación, nunca pánico.
        assert_eq!(usage_stats(100, 200), (0, 0.0));
    }

    #[test]
    fn el_recolector_reporta_los_filesystems_reales_de_la_maquina() {
        let mut collector = StorageCollector::new();
        let snap = collector.collect();
        assert_eq!(snap.status, MetricStatus::Available);
        assert!(
            !snap.filesystems.is_empty(),
            "debe encontrar al menos un filesystem montado"
        );
        assert!(
            snap.filesystems.iter().any(|f| f.mount_point == "/"),
            "la raíz `/` debe estar presente"
        );
        for fs in &snap.filesystems {
            assert!(fs.total > 0, "{}: total debe ser > 0", fs.mount_point);
            assert!(fs.used <= fs.total);
            assert!(fs.available <= fs.total);
            assert!(
                (0.0..=100.0).contains(&fs.usage_percent),
                "{}: porcentaje fuera de rango",
                fs.mount_point
            );
            assert!(!DENIED_FS_TYPES.contains(&fs.fs_type.as_str()));
            assert!(fs.growth_percent.is_finite());
            // Los pseudo-device (tmpfs…) no reportan E/S; los /dev/ sí.
            assert_eq!(
                fs.read_bytes.is_some(),
                fs.device.starts_with("/dev/"),
                "{}: E/S incoherente con el dispositivo",
                fs.mount_point
            );
            // Tasas siempre finitas y no negativas (saturating_sub ante
            // reinicios de contador); tmpfs exactamente 0.
            assert!(fs.read_bps.is_finite() && fs.read_bps >= 0.0);
            assert!(fs.write_bps.is_finite() && fs.write_bps >= 0.0);
            if !fs.device.starts_with("/dev/") {
                assert_eq!(
                    fs.read_bps, 0.0,
                    "{}: tmpfs sin tasa de lectura",
                    fs.mount_point
                );
                assert_eq!(
                    fs.write_bps, 0.0,
                    "{}: tmpfs sin tasa de escritura",
                    fs.mount_point
                );
            }
        }
        // Segunda muestra: la línea base ya existe → crecimiento ≈ 0 y estable.
        let snap2 = collector.collect();
        for (a, b) in snap.filesystems.iter().zip(snap2.filesystems.iter()) {
            if a.mount_point == b.mount_point {
                assert!(
                    b.growth_percent.abs() < 50.0,
                    "{}: crecimiento desproporcionado entre muestras",
                    a.mount_point
                );
            }
        }
    }
}

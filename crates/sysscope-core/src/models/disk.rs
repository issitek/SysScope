use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Snapshot de un sistema de archivos montado.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSystemSnapshot {
    /// Punto de montaje (p. ej. `/`).
    pub mount_point: String,
    /// Dispositivo asociado (p. ej. `/dev/nvme0n1p2`).
    pub device: String,
    /// Tipo de filesystem (p. ej. `ext4`, `btrfs`, `xfs`).
    pub fs_type: String,
    /// Capacidad total en bytes.
    pub total: u64,
    /// Espacio usado en bytes.
    pub used: u64,
    /// Espacio disponible en bytes.
    pub available: u64,
    /// Porcentaje ocupado (0.0–100.0).
    pub usage_percent: f32,
    /// Bytes leídos desde el arranque, si el dispositivo lo expone.
    pub read_bytes: Option<u64>,
    /// Bytes escritos desde el arranque, si el dispositivo lo expone.
    pub write_bytes: Option<u64>,
}

/// Snapshot de almacenamiento (sistemas de archivos).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSnapshot {
    pub status: MetricStatus,
    pub filesystems: Vec<FileSystemSnapshot>,
}

impl DiskSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            filesystems: Vec::new(),
        }
    }
}

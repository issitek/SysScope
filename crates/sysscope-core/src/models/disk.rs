use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Snapshot de un sistema de archivos montado.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSystemSnapshot {
    /// Punto de montaje (p. ej. `/`).
    pub mount_point: String,
    /// Dispositivo asociado (p. ej. `/dev/nvme0n1p2`).
    pub device: String,
    /// Tipo de filesystem (p. ej. `ext4`, `btrfs`, `xfs`, `tmpfs`).
    pub fs_type: String,
    /// Capacidad total en bytes.
    pub total: u64,
    /// Espacio usado en bytes (`total - available`; incluye el espacio
    /// reservado para root que los filesystems locales pueden retener).
    pub used: u64,
    /// Espacio disponible en bytes (para usuarios no privilegiados).
    pub available: u64,
    /// Porcentaje ocupado (0.0–100.0).
    pub usage_percent: f32,
    /// Variación del porcentaje ocupado desde la primera observación de este
    /// sistema de archivos en la sesión actual (detecta crecimiento). `0.0`
    /// en la primera muestra; puede ser negativo si el uso disminuye.
    pub growth_percent: f32,
    /// Bytes leídos del dispositivo desde el arranque, si es un dispositivo
    /// de bloque con entradas en `/proc/diskstats` (`None` para tmpfs, etc.).
    pub read_bytes: Option<u64>,
    /// Bytes escritos al dispositivo desde el arranque (mismas condiciones).
    pub write_bytes: Option<u64>,
    /// Tasa de lectura entre muestras (bytes/segundo). `0.0` en la primera
    /// muestra de la sesión y en filesystems sin dispositivo de bloque.
    pub read_bps: f64,
    /// Tasa de escritura entre muestras (bytes/segundo, mismas condiciones).
    pub write_bps: f64,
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

/// Una entrada grande detectada por el analizador de directorios.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryEntryInfo {
    /// Ruta completa del archivo.
    pub path: String,
    /// Tamaño en bytes.
    pub bytes: u64,
}

/// Resultado de un análisis puntual (bajo demanda) de un directorio.
///
/// Lo produce el analizador de la familia de almacenamiento
/// (escaneo acotado, sin seguir enlaces simbólicos) y lo consume la pantalla
/// de Storage. Los errores de lectura parcial se contabilizan en `errors` en
/// lugar de invalidar el resultado completo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryAnalysis {
    /// Directorio raíz analizado (expandido).
    pub root: String,
    /// Suma de tamaños de todos los archivos encontrados.
    pub total_bytes: u64,
    /// Cantidad de archivos escaneados.
    pub file_count: u64,
    /// Cantidad de directorios visitados.
    pub dir_count: u64,
    /// Duración del escaneo en milisegundos.
    pub elapsed_ms: u64,
    /// Los `TOP` archivos más grandes encontrados (orden descendente).
    pub entries: Vec<DirectoryEntryInfo>,
    /// `true` si se alcanzó el tope de archivos y la lista es parcial.
    pub truncated: bool,
    /// Directorios o archivos ilegibles durante el escaneo.
    pub errors: u64,
}

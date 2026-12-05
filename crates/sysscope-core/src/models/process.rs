use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Criterio de ordenación de la lista de procesos (pantalla *Processes*).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessSort {
    /// Uso de CPU.
    #[default]
    Cpu,
    /// Memoria residente.
    Mem,
    /// E/S de disco (suma de tasas de lectura y escritura).
    Io,
    /// Identificador de proceso.
    Pid,
    /// Nombre del proceso.
    Name,
}

impl ProcessSort {
    /// Todos los criterios, en el orden del ciclo de la tecla `s`.
    pub const ALL: [ProcessSort; 5] = [
        ProcessSort::Cpu,
        ProcessSort::Mem,
        ProcessSort::Io,
        ProcessSort::Pid,
        ProcessSort::Name,
    ];

    /// Etiqueta legible para la interfaz.
    pub fn label(&self) -> &'static str {
        match self {
            ProcessSort::Cpu => "CPU",
            ProcessSort::Mem => "RAM",
            ProcessSort::Io => "IO",
            ProcessSort::Pid => "PID",
            ProcessSort::Name => "NAME",
        }
    }

    /// Siguiente criterio en el ciclo.
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    /// Criterio anterior en el ciclo.
    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Snapshot de un único proceso.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Propietario del proceso: nombre de usuario resuelto o UID numérico.
    pub user: String,
    /// Estado del proceso como carácter único: `R`, `S`, `D`, `Z`, `T`, …
    pub state: char,
    /// Porcentaje de uso de CPU en modo Irix: 100 % equivale a un núcleo
    /// lógico completamente ocupado, por lo que un proceso multihilo puede
    /// superarlo. En la primera muestra (sin muestra previa) es 0.
    pub cpu_percent: f32,
    /// Memoria residente en bytes.
    pub mem_bytes: u64,
    /// Tasa de lectura de disco en bytes/segundo entre muestras.
    pub io_read_bps: f64,
    /// Tasa de escritura de disco en bytes/segundo entre muestras.
    pub io_write_bps: f64,
    /// Línea de comandos completa, si es legible.
    pub cmdline: Option<String>,
    /// Identificador de contenedor (cgroup), si pertenece a uno.
    pub container: Option<String>,
}

/// Snapshot de procesos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub status: MetricStatus,
    pub processes: Vec<ProcessInfo>,
}

impl ProcessSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            processes: Vec::new(),
        }
    }
}

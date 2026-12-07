//! Estado compartido de la aplicación y modelo de navegación por pantallas.

use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::events::DataUpdate;
use crate::models::{
    AiGpuLink, AiSnapshot, Alert, CpuSnapshot, DirectoryAnalysis, DiskSnapshot, GpuSnapshot,
    MemorySnapshot, MetricStatus, NetworkSnapshot, PowerRail, PowerSnapshot, PowerSource,
    ProcessSnapshot, SystemSnapshot, TrendSnapshot,
};

/// Las seis pantallas principales de SysScope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    Overview,
    Processes,
    Storage,
    GpuAi,
    Network,
    AlertsHistory,
}

impl Screen {
    /// Todas las pantallas en orden de navegación.
    pub const ALL: [Screen; 6] = [
        Screen::Overview,
        Screen::Processes,
        Screen::Storage,
        Screen::GpuAi,
        Screen::Network,
        Screen::AlertsHistory,
    ];

    /// Título legible para la barra de encabezado.
    pub fn title(&self) -> &'static str {
        match self {
            Screen::Overview => "Overview",
            Screen::Processes => "Processes",
            Screen::Storage => "Storage",
            Screen::GpuAi => "GPU & AI",
            Screen::Network => "Network",
            Screen::AlertsHistory => "Alerts & History",
        }
    }

    /// Etapa de la hoja de ruta en la que queda implementada la pantalla.
    ///
    /// Se usa para mostrar marcadores de posición honestos ("en desarrollo")
    /// en las pantallas aún no conectadas a recolectores reales.
    pub fn stage(&self) -> u8 {
        match self {
            Screen::Overview => 1,
            Screen::Processes => 2,
            Screen::Storage => 3,
            Screen::Network => 4,
            Screen::GpuAi => 6,
            Screen::AlertsHistory => 7,
        }
    }

    /// Pantalla correspondiente a un índice (0-based), si existe.
    pub fn from_index(index: usize) -> Option<Screen> {
        Screen::ALL.get(index).copied()
    }

    /// Índice (0-based) de esta pantalla en [`Screen::ALL`].
    pub fn index(&self) -> usize {
        Screen::ALL.iter().position(|s| s == self).unwrap_or(0)
    }
}

/// Último snapshot disponible por familia de recolectores.
///
/// El bucle de eventos principal es el dueño de este estado y aplica los
/// [`DataUpdate`] a medida que llegan. [`build_snapshot`](Self::build_snapshot)
/// compone un [`SystemSnapshot`] completo, rellenando con placeholders marcados
/// como "temporalmente no disponible" las familias que aún no han reportado.
#[derive(Debug, Clone, Default)]
pub struct SharedState {
    pub cpu: Option<CpuSnapshot>,
    pub memory: Option<MemorySnapshot>,
    /// El listado de procesos se comparte por referencia (ver [`SystemSnapshot`]).
    pub processes: Option<Rc<ProcessSnapshot>>,
    pub disks: Option<DiskSnapshot>,
    pub network: Option<NetworkSnapshot>,
    pub gpus: Option<GpuSnapshot>,
    /// Sensores de consumo eléctrico (CPU/memoria/SSD); las GPUs se componen
    /// desde `gpus` al ensamblar el snapshot (Milestone 0.11).
    pub power: Option<PowerSnapshot>,
    /// Cargas de IA detectadas (las compone el bucle principal a partir del
    /// listado de procesos; ver `sysscope-ai`).
    pub ai: Option<AiSnapshot>,
    /// Últimos enlaces proceso↔GPU escaneados (Etapa 6); se re-aplican a las
    /// cargas en cada refresco de la lista de procesos.
    pub ai_links: Vec<AiGpuLink>,
    /// Alertas activas del motor de analítica (Etapa 7), evaluadas en el bucle
    /// principal sobre el snapshot compuesto.
    pub alerts: Vec<Alert>,
    /// Tendencias del historial persistente (Etapa 7), leídas de SQLite.
    pub trends: Option<TrendSnapshot>,
    /// Último análisis de directorios bajo demanda (Etapa 3), si hubo uno.
    pub analysis: Option<DirectoryAnalysis>,
}

impl SharedState {
    /// Aplica una actualización de datos procedente de un recolector.
    pub fn apply(&mut self, update: DataUpdate) {
        match update {
            DataUpdate::Cpu(s) => self.cpu = Some(s),
            DataUpdate::Memory(s) => self.memory = Some(s),
            DataUpdate::Processes(s) => self.processes = Some(Rc::new(s)),
            DataUpdate::Disks(s) => self.disks = Some(s),
            DataUpdate::Network(s) => self.network = Some(s),
            DataUpdate::Gpus(s) => self.gpus = Some(s),
            DataUpdate::Power(s) => self.power = Some(s),
            DataUpdate::Analysis(s) => self.analysis = Some(s),
            DataUpdate::AiLinks(links) => self.ai_links = links,
            DataUpdate::Trends(s) => self.trends = Some(s),
        }
    }

    /// Compone un snapshot completo a partir de los últimos datos por familia.
    pub fn build_snapshot(&self) -> SystemSnapshot {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        SystemSnapshot {
            timestamp,
            cpu: self
                .cpu
                .clone()
                .unwrap_or_else(|| CpuSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)),
            memory: self.memory.clone().unwrap_or_else(|| {
                MemorySnapshot::unavailable(MetricStatus::TemporarilyUnavailable)
            }),
            disks: self
                .disks
                .clone()
                .unwrap_or_else(|| DiskSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)),
            network: self.network.clone().unwrap_or_else(|| {
                NetworkSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)
            }),
            gpus: self
                .gpus
                .clone()
                .unwrap_or_else(|| GpuSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)),
            power: merge_power(self.power.as_ref(), self.gpus.as_ref()),
            ai: self
                .ai
                .clone()
                .unwrap_or_else(|| AiSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)),
            processes: self.processes.clone().unwrap_or_else(|| {
                Rc::new(ProcessSnapshot::unavailable(
                    MetricStatus::TemporarilyUnavailable,
                ))
            }),
            alerts: self.alerts.clone(),
            trends: self.trends.clone().unwrap_or_else(|| {
                TrendSnapshot::unavailable(MetricStatus::TemporarilyUnavailable)
            }),
            analysis: self.analysis.clone(),
        }
    }
}

/// Orden estable de los raíles en la interfaz: CPU → MEM → GPU → SSD.
fn source_rank(source: PowerSource) -> u8 {
    match source {
        PowerSource::Cpu => 0,
        PowerSource::Mem => 1,
        PowerSource::Gpu => 2,
        PowerSource::Ssd => 3,
    }
}

/// Compone el snapshot de consumo final: raíles del recolector de potencia
/// (CPU/memoria por RAPL, SSD por hwmon) + raíles de GPU (que el recolector
/// de GPU ya mide vía NVML o hwmon amdgpu) + suma total de lo medido.
///
/// El estado es honesto: sin ningún raíl, `Unsupported` si el recolector
/// confirmó que no hay sensores y `TemporarilyUnavailable` si todavía no ha
/// reportado. El total es la suma de raíles medidos —no del equipo completo—
/// porque placa, ventiladores y fuente no tienen sensor estándar.
fn merge_power(power: Option<&PowerSnapshot>, gpus: Option<&GpuSnapshot>) -> PowerSnapshot {
    let mut rails: Vec<PowerRail> = power.map(|p| p.rails.clone()).unwrap_or_default();
    if let Some(gpus) = gpus {
        for (index, device) in gpus.devices.iter().enumerate() {
            if let Some(watts) = device.power_watts {
                rails.push(PowerRail {
                    source: PowerSource::Gpu,
                    index,
                    watts,
                });
            }
        }
    }
    rails.sort_by(|a, b| {
        source_rank(a.source)
            .cmp(&source_rank(b.source))
            .then(a.index.cmp(&b.index))
    });

    let total_watts = rails.iter().map(|r| r.watts).sum();
    let status = if !rails.is_empty() {
        MetricStatus::Available
    } else {
        match power {
            Some(p) if p.status == MetricStatus::Unsupported => MetricStatus::Unsupported,
            Some(p) if p.status == MetricStatus::PermissionDenied => MetricStatus::PermissionDenied,
            _ => MetricStatus::TemporarilyUnavailable,
        }
    };
    PowerSnapshot {
        status,
        rails,
        total_watts,
        // El denied viaja aunque haya raíles de GPU: el panel lo usa para
        // explicar el N/A de CPU/memoria («requiere root»).
        denied: power.is_some_and(|p| p.denied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{GpuDeviceSnapshot, GpuVendor};

    fn rail(source: PowerSource, index: usize, watts: f32) -> PowerRail {
        PowerRail {
            source,
            index,
            watts,
        }
    }

    fn gpu_with_power(power: Option<f32>) -> GpuSnapshot {
        GpuSnapshot {
            status: MetricStatus::Available,
            devices: vec![GpuDeviceSnapshot {
                id: "0000:01:00.0".to_string(),
                name: "Test GPU".to_string(),
                vendor: GpuVendor::Unknown,
                vram_total: None,
                vram_used: None,
                utilization: None,
                temperature_c: None,
                power_watts: power,
                status: MetricStatus::Available,
                processes: Vec::new(),
            }],
        }
    }

    #[test]
    fn mezcla_railes_con_orden_estable_y_total() {
        // SSD y CPU llegan del recolector de potencia; la GPU se compone.
        let power = PowerSnapshot {
            status: MetricStatus::Available,
            rails: vec![
                rail(PowerSource::Ssd, 0, 5.0),
                rail(PowerSource::Cpu, 0, 45.0),
                rail(PowerSource::Cpu, 1, 38.5),
            ],
            total_watts: 88.5,
            denied: false,
        };
        let merged = merge_power(Some(&power), Some(&gpu_with_power(Some(165.3))));
        let labels: Vec<String> = merged.rails.iter().map(|r| r.label()).collect();
        assert_eq!(labels, ["CPU-0", "CPU-1", "GPU-0", "SSD-0"]);
        assert_eq!(merged.total_watts, 45.0 + 38.5 + 165.3 + 5.0);
        assert_eq!(merged.status, MetricStatus::Available);
        assert!(!merged.denied);
    }

    #[test]
    fn el_denied_sobrevive_a_los_railes_de_gpu() {
        // Escenario real del bench: RAPL restringido a root (sin raíles de
        // CPU) + GPU con watts → el panel debe poder explicar el N/A.
        let denied = PowerSnapshot {
            status: MetricStatus::PermissionDenied,
            rails: Vec::new(),
            total_watts: 0.0,
            denied: true,
        };
        let merged = merge_power(Some(&denied), Some(&gpu_with_power(Some(48.0))));
        assert_eq!(merged.status, MetricStatus::Available);
        assert!(merged.denied, "el motivo del N/A debe viajar al UI");
        assert_eq!(merged.total_watts, 48.0);
    }

    #[test]
    fn gpu_sola_basta_para_hacer_el_snapshot_disponible() {
        let merged = merge_power(None, Some(&gpu_with_power(Some(7.5))));
        assert_eq!(merged.rails.len(), 1);
        assert_eq!(merged.rails[0].label(), "GPU-0");
        assert_eq!(merged.total_watts, 7.5);
        assert_eq!(merged.status, MetricStatus::Available);
    }

    #[test]
    fn gpu_sin_sensor_de_potencia_no_aporta_railes() {
        let merged = merge_power(None, Some(&gpu_with_power(None)));
        assert!(merged.rails.is_empty());
        assert_eq!(merged.status, MetricStatus::TemporarilyUnavailable);
    }

    #[test]
    fn sin_sensores_el_estado_es_honesto() {
        let unsupported = PowerSnapshot::unavailable(MetricStatus::Unsupported);
        let merged = merge_power(Some(&unsupported), None);
        assert_eq!(merged.status, MetricStatus::Unsupported);
        assert_eq!(merged.total_watts, 0.0);

        // Aún no ha reportado nada: "temporal", no "no soportado".
        let merged = merge_power(None, None);
        assert_eq!(merged.status, MetricStatus::TemporarilyUnavailable);

        // Sensores presentes pero restringidos a root: se propaga el denied.
        let denied = PowerSnapshot::unavailable(MetricStatus::PermissionDenied);
        let merged = merge_power(Some(&denied), None);
        assert_eq!(merged.status, MetricStatus::PermissionDenied);
    }
}

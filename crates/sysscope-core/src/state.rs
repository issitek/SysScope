//! Estado compartido de la aplicación y modelo de navegación por pantallas.

use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::events::DataUpdate;
use crate::models::{
    AiGpuLink, AiSnapshot, Alert, CpuSnapshot, DirectoryAnalysis, DiskSnapshot, GpuSnapshot,
    MemorySnapshot, MetricStatus, NetworkSnapshot, ProcessSnapshot, SystemSnapshot, TrendSnapshot,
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

//! Recolectores de métricas de Linux.
//!
//! Cada familia de métricas tiene su propio módulo y su propia tarea asíncrona.
//! Los recolectores producen [`DataUpdate`]s que se envían por un canal acotado;
//! si el canal está lleno, la actualización se descarta (semántica *latest-wins*):
//! la interfaz siempre prefiere el dato más reciente.
//!
//! En esta versión (Milestone 0.2) los recolectores de CPU, memoria y
//! procesos son reales (lectores propios de `/proc` más `sysinfo` para los
//! procesos); el resto son marcadores de posición honestos que reportan
//! [`MetricStatus::Unsupported`] hasta sus etapas correspondientes.

pub mod cpu;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod power;
pub mod process;
pub mod sensors;
pub mod storage;

use std::time::Duration;

use sysscope_core::config::Config;
use sysscope_core::events::{AppEvent, DataUpdate};
use tokio::sync::mpsc;
use tracing::debug;

/// Lanza una tarea asíncrona por cada familia de recolector habilitada.
///
/// Cada tarea recolecta en su propio intervalo (independiente del refresco
/// visual) y envía [`DataUpdate`]s por `tx`. Devuelve los `JoinHandle` de cada
/// tarea para su posterior cancelación.
pub fn spawn_collectors(
    config: &Config,
    tx: mpsc::Sender<AppEvent>,
) -> Vec<tokio::task::JoinHandle<()>> {
    let mut handles = Vec::new();

    if config.collectors.cpu.enabled {
        let mut collector = cpu::CpuCollector::new();
        handles.push(spawn_family(
            "cpu",
            config.collectors.cpu.interval_ms,
            tx.clone(),
            move || DataUpdate::Cpu(collector.collect()),
        ));
    }
    if config.collectors.memory.enabled {
        let collector = memory::MemoryCollector::new();
        handles.push(spawn_family(
            "memory",
            config.collectors.memory.interval_ms,
            tx.clone(),
            move || DataUpdate::Memory(collector.collect()),
        ));
    }
    if config.collectors.processes.enabled {
        let mut collector = process::ProcessCollector::new();
        handles.push(spawn_family(
            "processes",
            config.collectors.processes.interval_ms,
            tx.clone(),
            move || DataUpdate::Processes(collector.collect()),
        ));
    }
    if config.collectors.storage.enabled {
        let mut collector = storage::StorageCollector::new();
        handles.push(spawn_family(
            "storage",
            config.collectors.storage.interval_ms,
            tx.clone(),
            move || DataUpdate::Disks(collector.collect()),
        ));
    }
    if config.collectors.network.enabled {
        let mut collector = network::NetworkCollector::new();
        handles.push(spawn_family(
            "network",
            config.collectors.network.interval_ms,
            tx.clone(),
            move || DataUpdate::Network(collector.collect()),
        ));
    }
    if config.collectors.gpu.enabled {
        let mut collector = gpu::GpuCollector::new();
        handles.push(spawn_family(
            "gpu",
            config.collectors.gpu.interval_ms,
            tx.clone(),
            move || DataUpdate::Gpus(collector.collect()),
        ));
    }
    if config.collectors.power.enabled {
        let mut collector = power::PowerCollector::new();
        handles.push(spawn_family(
            "power",
            config.collectors.power.interval_ms,
            tx.clone(),
            move || DataUpdate::Power(collector.collect()),
        ));
    }

    handles
}

/// Lanza una tarea de recolección periódica para una familia.
///
/// `collect` se ejecuta de forma síncrona dentro de la tarea. Las lecturas de
/// `/proc` son baratas y no bloquean (el kernel las sirve desde memoria), así
/// que para la Etapa 1 es apropiado. Los recolectores pesados (p. ej. el escaneo
/// de directorios de la Etapa 3) usarán `spawn_blocking` en su momento.
fn spawn_family<F>(
    name: &'static str,
    interval_ms: u64,
    tx: mpsc::Sender<AppEvent>,
    mut collect: F,
) -> tokio::task::JoinHandle<()>
where
    F: FnMut() -> DataUpdate + Send + 'static,
{
    tokio::spawn(async move {
        let interval = Duration::from_millis(interval_ms.max(50));
        let mut ticker = tokio::time::interval(interval);
        // Si una recolección se retrasa, preferimos-delay a "disparar" todas las
        // ticks perdidas de golpe.
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let update = collect();
            match tx.try_send(AppEvent::Data(update)) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    debug!(
                        family = name,
                        "canal de eventos lleno; actualización descartada"
                    );
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    debug!(family = name, "canal cerrado; el recolector termina");
                    break;
                }
            }
        }
    })
}

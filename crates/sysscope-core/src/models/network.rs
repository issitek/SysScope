use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Snapshot de una interfaz de red.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterfaceSnapshot {
    /// Nombre de la interfaz (p. ej. `eth0`, `wlan0`, `docker0`).
    pub name: String,
    /// Direcciones IPv4.
    pub ipv4: Vec<String>,
    /// Direcciones IPv6.
    pub ipv6: Vec<String>,
    /// Bytes recibidos por segundo, si es calculable.
    pub rx_bytes_per_sec: Option<f64>,
    /// Bytes enviados por segundo, si es calculable.
    pub tx_bytes_per_sec: Option<f64>,
    /// Total de bytes recibidos.
    pub rx_total: u64,
    /// Total de bytes enviados.
    pub tx_total: u64,
    /// Errores de recepción.
    pub rx_errors: u64,
    /// Errores de envío.
    pub tx_errors: u64,
    /// Paquetes descartados en recepción.
    pub rx_dropped: u64,
    /// Paquetes descartados en envío.
    pub tx_dropped: u64,
    /// Si la interfaz está activa.
    pub is_up: bool,
    /// Velocidad del enlace en Mbps, si se expone.
    pub speed_mbps: Option<u64>,
    /// Si es una interfaz virtual (bridge, docker, VPN, etc.).
    pub is_virtual: bool,
}

/// Snapshot de red (interfaces y, en el futuro, conexiones TCP/UDP).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSnapshot {
    pub status: MetricStatus,
    pub interfaces: Vec<InterfaceSnapshot>,
}

impl NetworkSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            interfaces: Vec::new(),
        }
    }
}

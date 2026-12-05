use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Protocolo de internet de una conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetProto {
    Tcp,
    Udp,
}

/// Familia de direcciones IP de una conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IpFamily {
    V4,
    V6,
}

/// Snapshot de una conexión TCP/UDP leída de `/proc/net/{tcp,tcp6,udp,udp6}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionInfo {
    pub proto: NetProto,
    pub family: IpFamily,
    /// Dirección local legible (`127.0.0.1:53`, `[fd7a::1]:22`, `0.0.0.0:*`).
    pub local: String,
    /// Dirección remota legible (`*:*` cuando no aplica, p. ej. UDP sin peers).
    pub remote: String,
    /// Estado TCP (`ESTABLISHED`, `LISTEN`, …). Para UDP es `—` (sin conexión).
    pub state: String,
    /// Bytes en la cola de transmisión del kernel.
    pub tx_queue: u32,
    /// Bytes en la cola de recepción del kernel.
    pub rx_queue: u32,
    /// Usuario propietario (resuelto desde `uid` con `/etc/passwd`; si no, `uid:N`).
    pub user: String,
    /// UID numérico del propietario.
    pub uid: u32,
}

/// Snapshot de una interfaz de red.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterfaceSnapshot {
    /// Nombre de la interfaz (p. ej. `eth0`, `wlan0`, `docker0`).
    pub name: String,
    /// Direcciones IPv4. Todavía no se recaban (pendiente de pulir); la
    /// pantalla de red no las muestra en la Etapa 4.
    pub ipv4: Vec<String>,
    /// Direcciones IPv6. Todavía no se recaban (mismo pendiente que IPv4).
    pub ipv6: Vec<String>,
    /// Bytes recibidos por segundo, si es calculable (`None` en la primera
    /// muestra o si el contador de la interfaz se reinició).
    pub rx_bytes_per_sec: Option<f64>,
    /// Bytes enviados por segundo (mismas condiciones).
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
    /// Si la interfaz está activa (`operstate == "up"` vía sysfs).
    pub is_up: bool,
    /// Velocidad del enlace en Mbps, si se expone (`/sys/class/net/*/speed`).
    pub speed_mbps: Option<u64>,
    /// Si es una interfaz virtual (loopback, VPN, bridge, etc.).
    pub is_virtual: bool,
}

/// Snapshot de red: interfaces con tráfico y conexiones TCP/UDP.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSnapshot {
    pub status: MetricStatus,
    pub interfaces: Vec<InterfaceSnapshot>,
    pub connections: Vec<ConnectionInfo>,
}

impl NetworkSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            interfaces: Vec::new(),
            connections: Vec::new(),
        }
    }
}

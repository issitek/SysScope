//! Recolector de red (Etapa 4).
//!
//! Dos fuentes, ambas con parsers puros testeables en [`procfs`]:
//!
//! - **Interfaces** (`/proc/net/dev`): contadores de bytes/errores/descartes
//!   por interfaz, con tasas calculadas por delta propio (la primera muestra
//!   no tiene tasa — mismo criterio honesto que CPU y procesos). Se complementa
//!   con sysfs (`/sys/class/net/*/operstate` y `speed`) para estado y
//!   velocidad. La fontanería de contenedores (veth, br-*, docker*) se filtra.
//! - **Conexiones** (`/proc/net/{tcp,tcp6,udp,udp6}`): cada socket con sus
//!   direcciones decodificadas, estado TCP, colas del kernel y usuario
//!   (resuelto con la misma tabla `/etc/passwd` que la pantalla de procesos).
//!
//! Las direcciones IP de cada interfaz no se recaban todavía (requieren
//! `getifaddrs` o el árbol `fib_trie`); los campos del modelo quedan vacíos y
//! la pantalla no las muestra en esta etapa.

pub mod procfs;

use std::collections::HashMap;
use std::time::Instant;

use tracing::debug;

use sysscope_core::models::{
    ConnectionInfo, InterfaceSnapshot, IpFamily, MetricStatus, NetProto, NetworkSnapshot,
};

use crate::process::procfs::{rate_per_sec, UidTable};
use procfs::{
    into_connection_info, is_interesting_iface, is_virtual_iface, parse_net_connections,
    parse_net_dev,
};

/// Última muestra de contadores por interfaz, para calcular tasas.
type PrevCounters = HashMap<String, (Instant, u64, u64)>;

#[derive(Default)]
pub struct NetworkCollector {
    prev: PrevCounters,
    users: UidTable,
}

impl NetworkCollector {
    pub fn new() -> Self {
        Self {
            prev: PrevCounters::new(),
            users: UidTable::load(),
        }
    }

    /// Toma una muestra de interfaces y conexiones.
    pub fn collect(&mut self) -> NetworkSnapshot {
        let now = Instant::now();
        let content = match std::fs::read_to_string("/proc/net/dev") {
            Ok(c) => c,
            Err(e) => {
                debug!(error = %e, "no se pudo leer /proc/net/dev");
                return NetworkSnapshot::unavailable(MetricStatus::Error(e.to_string()));
            }
        };

        let mut interfaces = Vec::new();
        for counters in parse_net_dev(&content)
            .into_iter()
            .filter(|c| is_interesting_iface(&c.name))
        {
            let name = counters.name.clone();
            // Tasa por delta propio; `None` en la primera muestra o si los
            // contadores se reiniciaron (interfaz reincidentada).
            let (rx_rate, tx_rate) = match self.prev.get(&name) {
                Some((prev_instant, prev_rx, prev_tx)) => {
                    let elapsed = now.saturating_duration_since(*prev_instant);
                    if counters.rx_bytes >= *prev_rx && counters.tx_bytes >= *prev_tx {
                        (
                            Some(rate_per_sec(counters.rx_bytes - prev_rx, elapsed)),
                            Some(rate_per_sec(counters.tx_bytes - prev_tx, elapsed)),
                        )
                    } else {
                        (None, None)
                    }
                }
                None => (None, None),
            };
            self.prev
                .insert(name.clone(), (now, counters.rx_bytes, counters.tx_bytes));

            // sysfs: estado del enlace y velocidad nominal. `is_up` combina
            // el flag administrativo IFF_UP con el `operstate`: el loopback
            // tiene operstate "unknown" pero está en uso, y una WiFi sin
            // portadora tiene IFF_UP pero state "down" (no pasa tráfico).
            let base = std::path::Path::new("/sys/class/net").join(&name);
            let operstate = std::fs::read_to_string(base.join("operstate")).unwrap_or_default();
            let flags = std::fs::read_to_string(base.join("flags"))
                .ok()
                .and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok())
                .unwrap_or(0);
            let is_up = (flags & 0x1) != 0 && operstate.trim() != "down";
            let speed_mbps = std::fs::read_to_string(base.join("speed"))
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
                .map(|v| v as u64);

            interfaces.push(InterfaceSnapshot {
                name: name.clone(),
                // Direcciones: pendientes de recabar (ver docs del módulo).
                ipv4: Vec::new(),
                ipv6: Vec::new(),
                rx_bytes_per_sec: rx_rate,
                tx_bytes_per_sec: tx_rate,
                rx_total: counters.rx_bytes,
                tx_total: counters.tx_bytes,
                rx_errors: counters.rx_errors,
                tx_errors: counters.tx_errors,
                rx_dropped: counters.rx_dropped,
                tx_dropped: counters.tx_dropped,
                is_up,
                speed_mbps,
                is_virtual: is_virtual_iface(&name),
            });
        }

        // Olvida interfaces que ya no existen (hotplug / nombres reciclados).
        let live: Vec<String> = interfaces.iter().map(|i| i.name.clone()).collect();
        self.prev.retain(|k, _| live.contains(k));
        interfaces.sort_by(|a, b| a.name.cmp(&b.name));

        let connections = self.collect_connections();

        NetworkSnapshot {
            status: MetricStatus::Available,
            interfaces,
            connections,
        }
    }

    /// Lee los cuatro archivos de conexiones del kernel. Un archivo
    /// ilegible (p. ej. sin IPv6) se omite: el resto sigue siendo válido.
    fn collect_connections(&self) -> Vec<ConnectionInfo> {
        let mut out = Vec::new();
        let sources = [
            ("/proc/net/tcp", NetProto::Tcp, IpFamily::V4),
            ("/proc/net/tcp6", NetProto::Tcp, IpFamily::V6),
            ("/proc/net/udp", NetProto::Udp, IpFamily::V4),
            ("/proc/net/udp6", NetProto::Udp, IpFamily::V6),
        ];
        for (path, proto, family) in sources {
            let content = match std::fs::read_to_string(path) {
                Ok(c) => c,
                Err(e) => {
                    debug!(path, error = %e, "no se pudo leer el archivo de conexiones");
                    continue;
                }
            };
            out.extend(
                parse_net_connections(&content, proto, family)
                    .into_iter()
                    .map(|raw| {
                        let user = self.users.lookup(raw.uid);
                        into_connection_info(raw, user)
                    }),
            );
        }
        out
    }
}

//! Parsers puros de los archivos de red del kernel.
//!
//! Todo aquí son funciones puras sobre cadenas (testeables con fixtures
//! reales de `/proc`): contadores de interfaces (`/proc/net/dev`) y
//! conexiones TCP/UDP (`/proc/net/{tcp,tcp6,udp,udp6}`), incluida la
//! decodificación de direcciones hexadecimales del kernel.
//!
//! Convenciones del kernel que respetan estos parsers:
//! - Las direcciones IPv4/IPv6 vienen en hexadecimal con cada palabra de
//!   32 bits en *little-endian* (`0100007F` = `127.0.0.1`).
//! - Los puertos van en hexadecimal *big-endian* tras los dos puntos.
//! - El estado TCP es un código de dos bits… un dígito hex (`0A` = LISTEN).

use sysscope_core::models::{ConnectionInfo, IpFamily, NetProto};

/// Contadores de una interfaz leídos de `/proc/net/dev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDevCounters {
    pub name: String,
    pub rx_bytes: u64,
    pub rx_errors: u64,
    pub rx_dropped: u64,
    pub tx_bytes: u64,
    pub tx_errors: u64,
    pub tx_dropped: u64,
}

/// Conexión cruda antes de resolver el usuario (lo hace el recolector con su
/// tabla de `/etc/passwd`).
#[derive(Debug, Clone)]
pub struct RawConnection {
    pub proto: NetProto,
    pub family: IpFamily,
    pub local: String,
    pub remote: String,
    pub state: String,
    pub tx_queue: u32,
    pub rx_queue: u32,
    pub uid: u32,
}

/// Prefijos de interfaces que se descartan como "fontanería" de contenedores
/// y virtualización (mismo espíritu que el filtro de filesystems del
/// almacenamiento: mostrar lo que administra un humano, no el plumbing).
const DENIED_IFACE_PREFIXES: &[&str] = &[
    "veth", // pares veth de contenedores
    "br-",  // bridges de docker/podman
    "docker", "virbr", // libvirt
    "flannel", "cni", "kube", "lxc",
];

/// `true` si la interfaz merece mostrarse (conserva `lo`, físicos, WiFi y
/// túneles VPN como `tailscale0`/`wg0`/`tun0`).
pub fn is_interesting_iface(name: &str) -> bool {
    !DENIED_IFACE_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// `true` si la interfaz es virtual (todo lo que no sea hardware físico
/// reconocible por prefijo: `en*`, `eth*`, `wl*`, `ww*`).
pub fn is_virtual_iface(name: &str) -> bool {
    !(name.starts_with("en")
        || name.starts_with("eth")
        || name.starts_with("wl")
        || name.starts_with("ww"))
}

/// Nombre del estado TCP a partir del código hex de `/proc/net/tcp`.
pub fn tcp_state_name(code: u8) -> &'static str {
    match code {
        0x01 => "ESTABLISHED",
        0x02 => "SYN_SENT",
        0x03 => "SYN_RECV",
        0x04 => "FIN_WAIT1",
        0x05 => "FIN_WAIT2",
        0x06 => "TIME_WAIT",
        0x07 => "CLOSE",
        0x08 => "CLOSE_WAIT",
        0x09 => "LAST_ACK",
        0x0A => "LISTEN",
        0x0B => "CLOSING",
        _ => "UNKNOWN",
    }
}

/// Convierte 8 hex a 4 bytes en orden de red (palabra little-endian del
/// kernel). Devuelve `None` si la cadena no tiene 8 hexadecimales.
fn ipv4_bytes(hex: &str) -> Option<[u8; 4]> {
    if hex.len() != 8 {
        return None;
    }
    let mut out = [0u8; 4];
    for i in 0..4 {
        out[i] = u8::from_str_radix(&hex[6 - 2 * i..8 - 2 * i], 16).ok()?;
    }
    Some(out)
}

/// Convierte 32 hex a 16 bytes IPv6: cada palabra de 32 bits del kernel va
/// en little-endian, de modo que se invierten los 4 bytes de cada palabra.
fn ipv6_bytes(hex: &str) -> Option<[u8; 16]> {
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for word in 0..4 {
        let chunk = &hex[word * 8..word * 8 + 8];
        for i in 0..4 {
            out[word * 4 + i] = u8::from_str_radix(&chunk[6 - 2 * i..8 - 2 * i], 16).ok()?;
        }
    }
    Some(out)
}

/// Comprime 8 grupos de 16 bits a forma canonical IPv6 (RFC 5952 simplificada:
/// la racha de ceros más larga, si tiene ≥ 2 grupos, se sustituye por `::`).
fn compress_ipv6(groups: [u16; 8]) -> String {
    let mut best_start = usize::MAX;
    let mut best_len = 0usize;
    let mut i = 0;
    while i < 8 {
        if groups[i] == 0 {
            let start = i;
            while i < 8 && groups[i] == 0 {
                i += 1;
            }
            if i - start > best_len {
                best_start = start;
                best_len = i - start;
            }
        } else {
            i += 1;
        }
    }
    if best_len < 2 {
        return groups
            .iter()
            .map(|g| format!("{g:x}"))
            .collect::<Vec<_>>()
            .join(":");
    }
    let left: Vec<String> = groups[..best_start]
        .iter()
        .map(|g| format!("{g:x}"))
        .collect();
    let right: Vec<String> = groups[best_start + best_len..]
        .iter()
        .map(|g| format!("{g:x}"))
        .collect();
    format!("{}::{}", left.join(":"), right.join(":"))
}

/// Puerto hex big-endian a texto; `0` se muestra como `*` (convención `ss`/`netstat`).
fn port_text(hex_port: &str) -> Option<String> {
    let port = u16::from_str_radix(hex_port, 16).ok()?;
    Some(if port == 0 {
        "*".to_string()
    } else {
        port.to_string()
    })
}

/// Decodifica un endpoint del kernel (`<hex-ip>:<hex-puerto>`) a texto legible.
/// IPv6 se entrecomilla con corchetes (`[::1]:80`) como manda la convención.
pub fn decode_endpoint(field: &str, v6: bool) -> Option<String> {
    let (hex_ip, hex_port) = field.rsplit_once(':')?;
    let port = port_text(hex_port)?;
    if v6 {
        let bytes = ipv6_bytes(hex_ip)?;
        let groups: [u16; 8] =
            std::array::from_fn(|i| u16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]]));
        Some(format!("[{}]:{}", compress_ipv6(groups), port))
    } else {
        let b = ipv4_bytes(hex_ip)?;
        Some(format!("{}.{}.{}.{}:{}", b[0], b[1], b[2], b[3], port))
    }
}

/// Parsea `/proc/net/dev`: devuelve los contadores de cada interfaz (se
/// saltan las dos líneas de cabecera y cualquier línea malformada).
pub fn parse_net_dev(content: &str) -> Vec<NetDevCounters> {
    content
        .lines()
        .skip(2)
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let v: Vec<&str> = rest.split_whitespace().collect();
            // Formato: rx(bytes packets errs drop fifo frame compressed multicast)
            //          tx(bytes packets errs drop fifo colls carrier compressed)
            if v.len() < 16 {
                return None;
            }
            Some(NetDevCounters {
                name: name.trim().to_string(),
                rx_bytes: v[0].parse().ok()?,
                rx_errors: v[2].parse().ok()?,
                rx_dropped: v[3].parse().ok()?,
                tx_bytes: v[8].parse().ok()?,
                tx_errors: v[10].parse().ok()?,
                tx_dropped: v[11].parse().ok()?,
            })
        })
        .collect()
}

/// Parsea `/proc/net/{tcp,tcp6,udp,udp6}` (una conexión por línea).
///
/// Columnas útiles: `[1]` local, `[2]` remoto, `[3]` estado (solo TCP),
/// `[4]` colas `tx:rx` en hex, `[7]` uid. La cabecera y las líneas
/// malformadas se descartan.
pub fn parse_net_connections(
    content: &str,
    proto: NetProto,
    family: IpFamily,
) -> Vec<RawConnection> {
    let v6 = family == IpFamily::V6;
    content
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 8 {
                return None;
            }
            let local = decode_endpoint(f[1], v6)?;
            let remote = decode_endpoint(f[2], v6)?;
            let st = u8::from_str_radix(f[3], 16).ok()?;
            // UDP es sin conexión: el código de estado del kernel no aplica.
            let state = if proto == NetProto::Tcp {
                tcp_state_name(st).to_string()
            } else {
                "—".to_string()
            };
            let mut queues = f[4].split(':');
            let tx_queue = u32::from_str_radix(queues.next()?, 16).ok()?;
            let rx_queue = u32::from_str_radix(queues.next()?, 16).ok()?;
            let uid = f[7].parse().ok()?;
            Some(RawConnection {
                proto,
                family,
                local,
                remote,
                state,
                tx_queue,
                rx_queue,
                uid,
            })
        })
        .collect()
}

/// Convierte una conexión cruda en el snapshot normalizado (resuelve el
/// usuario con la tabla de `/etc/passwd`).
pub fn into_connection_info(raw: RawConnection, user: String) -> ConnectionInfo {
    ConnectionInfo {
        proto: raw.proto,
        family: raw.family,
        local: raw.local,
        remote: raw.remote,
        state: raw.state,
        tx_queue: raw.tx_queue,
        rx_queue: raw.rx_queue,
        user,
        uid: raw.uid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodifica_ipv4_en_orden_de_red() {
        // 0100007F little-endian = 127.0.0.1, puerto 0x237B = 9083.
        assert_eq!(
            decode_endpoint("0100007F:237B", false).unwrap(),
            "127.0.0.1:9083"
        );
        // Puerto 0 → '*' (comodín), como netstat/ss.
        assert_eq!(
            decode_endpoint("00000000:0000", false).unwrap(),
            "0.0.0.0:*"
        );
        // Cadena malformada: None, nunca pánico.
        assert!(decode_endpoint(" cort", false).is_none());
    }

    #[test]
    fn decodifica_ipv6_y_comprime_ceros() {
        // ::1 (loopback IPv6) en el formato del kernel.
        assert_eq!(
            decode_endpoint("00000000000000000000000001000000:0050", true).unwrap(),
            "[::1]:80"
        );
        // Todos ceros → "::" + puerto.
        let all_zeros = format!("{}:0000", "0".repeat(32));
        assert_eq!(decode_endpoint(&all_zeros, true).unwrap(), "[::]:*");
        // 32 hex malformados → None.
        assert!(decode_endpoint("0000:0050", true).is_none());
    }

    #[test]
    fn compression_ipv6_cubre_los_casos_canonicos() {
        // Racha larga en el medio.
        let g = [0xfd7a, 0x115c, 0, 0, 0, 0xbc2a, 0x871c, 0x0001];
        assert_eq!(compress_ipv6(g), "fd7a:115c::bc2a:871c:1");
        // Todos ceros.
        assert_eq!(compress_ipv6([0; 8]), "::");
        // Racha de UN solo grupo: no se comprime (RFC 5952).
        let g2 = [1, 0, 2, 3, 4, 5, 6, 7];
        assert_eq!(compress_ipv6(g2), "1:0:2:3:4:5:6:7");
        // Ceros al final.
        assert_eq!(
            compress_ipv6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 0]),
            "2001:db8::"
        );
    }

    #[test]
    fn estados_tcp_mapeados_incluidos() {
        assert_eq!(tcp_state_name(0x0A), "LISTEN");
        assert_eq!(tcp_state_name(0x01), "ESTABLISHED");
        assert_eq!(tcp_state_name(0x06), "TIME_WAIT");
        assert_eq!(tcp_state_name(0x00), "UNKNOWN");
        assert_eq!(tcp_state_name(0xFF), "UNKNOWN");
    }

    #[test]
    fn filtros_de_interfaz_conservan_lo_real() {
        // Fontanería de contenedores fuera.
        for name in [
            "veth02b9604",
            "br-11414878757c",
            "docker0",
            "virbr0",
            "cni0",
            "lxc1",
        ] {
            assert!(!is_interesting_iface(name), "{name} debe descartarse");
        }
        // Físicas, loopback y túneles VPN dentro.
        for name in [
            "enp8s0",
            "eth0",
            "wlp7s0",
            "lo",
            "tailscale0",
            "wg0",
            "tun0",
            "bond0",
        ] {
            assert!(is_interesting_iface(name), "{name} debe conservarse");
        }
        // Clasificación virtual/física.
        assert!(!is_virtual_iface("enp8s0"));
        assert!(!is_virtual_iface("wlp7s0"));
        assert!(is_virtual_iface("lo"));
        assert!(is_virtual_iface("tailscale0"));
    }

    #[test]
    fn parse_net_dev_extrae_contadores_de_las_columnas_correctas() {
        let content = "Inter-|   Receive\n face |bytes packets\n \
            lo: 100 1 2 3 4 5 6 7 80 9 10 11 12 13 14 15\n \
            enp8s0: 53652576991 37216635 0 50 0 0 0 5658 944242290 2854042 0 0 0 0 0 0\n";
        let parsed = parse_net_dev(content);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "lo");
        assert_eq!(parsed[0].rx_bytes, 100);
        assert_eq!(parsed[0].rx_errors, 2);
        assert_eq!(parsed[0].rx_dropped, 3);
        assert_eq!(parsed[0].tx_bytes, 80);
        assert_eq!(parsed[0].tx_errors, 10);
        assert_eq!(parsed[0].tx_dropped, 11);
        assert_eq!(parsed[1].name, "enp8s0");
        assert_eq!(parsed[1].rx_bytes, 53_652_576_991);
        assert_eq!(parsed[1].rx_dropped, 50);
        assert_eq!(parsed[1].tx_bytes, 944_242_290);
    }

    #[test]
    fn parse_net_connections_decodifica_estados_y_colas() {
        let content = "  sl  local_address rem_address   st tx_queue rx_queue tr ...\n \
             0: 0100007F:237B 00000000:0000 0A 00000000:00010002 00:00000000 00000000   193  0 567 1 ...\n";
        let conns = parse_net_connections(content, NetProto::Tcp, IpFamily::V4);
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0].local, "127.0.0.1:9083");
        assert_eq!(conns[0].remote, "0.0.0.0:*");
        assert_eq!(conns[0].state, "LISTEN");
        assert_eq!(conns[0].tx_queue, 0);
        assert_eq!(conns[0].rx_queue, 0x00010002);
        assert_eq!(conns[0].uid, 193);

        // UDP: estado "—" siempre (sin conexión).
        let udp = parse_net_connections(
            "  sl  local_address rem_address   st ...\n 1: 00000000:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000 1000 0 1 2 ...\n",
            NetProto::Udp,
            IpFamily::V4,
        );
        assert_eq!(udp.len(), 1);
        assert_eq!(udp[0].state, "—");
        assert_eq!(udp[0].uid, 1000);
    }
}

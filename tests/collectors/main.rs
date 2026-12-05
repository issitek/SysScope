//! Tests de los parsers de `/proc` usando fixtures reales (Milestones 0.1 y 0.2).
//!
//! Los fixtures viven en `tests/fixtures/` y reproducen el formato exacto de
//! `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/cpuinfo`,
//! `/proc/PID/cgroup` y `/etc/passwd`.

use std::time::Duration;

use sysscope_collectors::cpu::procfs::{
    average_frequency, parse_cpuinfo, parse_loadavg, parse_stat,
};
use sysscope_collectors::memory::procfs::parse_meminfo;
use sysscope_collectors::network::procfs::{
    is_interesting_iface, parse_net_connections, parse_net_dev,
};
use sysscope_collectors::network::NetworkCollector;
use sysscope_collectors::process::procfs::{
    cpu_percent_between, detect_container, rate_per_sec, UidTable,
};
use sysscope_core::models::{CpuTimes, IpFamily, MetricStatus, NetProto};

const PROC_STAT: &str = include_str!("../fixtures/proc_stat.txt");
const PROC_MEMINFO: &str = include_str!("../fixtures/proc_meminfo.txt");
const PROC_LOADAVG: &str = include_str!("../fixtures/proc_loadavg.txt");
const PROC_CPUINFO: &str = include_str!("../fixtures/proc_cpuinfo.txt");
const PROC_CGROUP_DOCKER: &str = include_str!("../fixtures/proc_cgroup_docker.txt");
const PROC_CGROUP_DOCKER_SCOPE: &str = include_str!("../fixtures/proc_cgroup_docker_scope.txt");
const PROC_CGROUP_K8S: &str = include_str!("../fixtures/proc_cgroup_k8s.txt");
const PROC_CGROUP_HOST: &str = include_str!("../fixtures/proc_cgroup_host.txt");
const PROC_PASSWD: &str = include_str!("../fixtures/proc_passwd.txt");
const PROC_NET_DEV: &str = include_str!("../fixtures/proc_net_dev.txt");
const PROC_NET_TCP: &str = include_str!("../fixtures/proc_net_tcp.txt");
const PROC_NET_TCP6: &str = include_str!("../fixtures/proc_net_tcp6.txt");
const PROC_NET_UDP: &str = include_str!("../fixtures/proc_net_udp.txt");

const KB: u64 = 1024;

#[test]
fn parse_stat_extrae_agregado_y_nucleos() {
    let (agg, cores) = parse_stat(PROC_STAT).expect("parse_stat debería succeeder");

    // Línea agregada `cpu`.
    assert_eq!(agg.user, 1000);
    assert_eq!(agg.nice, 50);
    assert_eq!(agg.system, 300);
    assert_eq!(agg.idle, 8000);
    assert_eq!(agg.iowait, 200);
    assert_eq!(agg.irq, 10);
    assert_eq!(agg.softirq, 20);
    assert_eq!(agg.steal, 30);
    assert_eq!(agg.total(), 1000 + 50 + 300 + 8000 + 200 + 10 + 20 + 30);

    // Cinco núcleos lógicos, identificados y con sus propios tiempos.
    assert_eq!(cores.len(), 5);
    assert_eq!(cores[0].0, 0);
    assert_eq!(cores[4].0, 4);
    assert_eq!(cores[0].1.user, 200);
    assert_eq!(cores[0].1.idle, 1600);

    // Las líneas que no son de CPU (`intr`, `ctxt`, `btime`, …) se ignoran.
}

#[test]
fn parse_stat_rechaza_entradas_invalidas() {
    // Sin línea `cpu` agregada no hay snapshot posible.
    assert!(parse_stat("ctxt 123\nbtime 456\n").is_none());
    // Una línea `cpu` con menos de 8 campos numéricos es inválida.
    assert!(parse_stat("cpu 1 2 3\n").is_none());
}

#[test]
fn usage_between_calcula_porcentaje_correctamente() {
    let prev = CpuTimes {
        user: 100,
        nice: 0,
        system: 100,
        idle: 800,
        iowait: 0,
        irq: 0,
        softirq: 0,
        steal: 0,
    };
    let cur = CpuTimes {
        user: 200,
        nice: 0,
        system: 200,
        idle: 1600,
        iowait: 0,
        irq: 0,
        softirq: 0,
        steal: 0,
    };
    // delta total = 2000 - 1000 = 1000; delta idle = 800; busy = 200 → 20 %.
    let usage = CpuTimes::usage_between(&prev, &cur);
    assert!(
        (usage - 20.0).abs() < 0.001,
        "esperado 20.0, obtenido {usage}"
    );

    // iowait cuenta como ocioso.
    let prev2 = CpuTimes {
        idle: 1000,
        iowait: 0,
        ..Default::default()
    };
    let cur2 = CpuTimes {
        idle: 1000,
        iowait: 500,
        ..Default::default()
    };
    let usage2 = CpuTimes::usage_between(&prev2, &cur2);
    assert!(
        (usage2 - 0.0).abs() < 0.001,
        "iowait debería contar como idle, obtenido {usage2}"
    );

    // Sin delta de tiempo el uso es 0 (no hay división por cero).
    assert_eq!(CpuTimes::usage_between(&prev, &prev), 0.0);
}

#[test]
fn parse_loadavg_extrae_tres_valores() {
    let la = parse_loadavg(PROC_LOADAVG).expect("parse_loadavg debería succeeder");
    assert!((la[0] - 1.23).abs() < 1e-9);
    assert!((la[1] - 4.56).abs() < 1e-9);
    assert!((la[2] - 7.89).abs() < 1e-9);

    // Formato inválido → None.
    assert!(parse_loadavg("basura").is_none());
}

#[test]
fn parse_meminfo_calcula_usado_y_disponible() {
    let mem = parse_meminfo(PROC_MEMINFO).expect("parse_meminfo debería succeeder");

    assert_eq!(mem.status, MetricStatus::Available);
    assert_eq!(mem.total, 8_192_000 * KB);
    assert_eq!(mem.available, 6_144_000 * KB);
    assert_eq!(mem.buffers, 256_000 * KB);
    assert_eq!(mem.cached, 3_072_000 * KB);
    assert_eq!(mem.shared, 128_000 * KB);

    // used = total − libre − buffers − caché (fórmula clásica).
    let expected_used = (8_192_000 - 512_000 - 256_000 - 3_072_000) * KB;
    assert_eq!(mem.used, expected_used);

    // Swap.
    assert_eq!(mem.swap_total, 2_048_000 * KB);
    assert_eq!(mem.swap_free, 1_536_000 * KB);
    assert_eq!(mem.swap_used, 512_000 * KB);

    // Porcentajes coherentes.
    let pct = mem.usage_percent();
    assert!(pct > 50.0 && pct < 56.0, "porcentaje inesperado: {pct}");
}

#[test]
fn parse_meminfo_sin_memtotal_falla() {
    assert!(parse_meminfo("MemFree: 100 kB\n").is_none());
}

#[test]
fn parse_cpuinfo_deduce_topologia_con_hyperthreading() {
    let info = parse_cpuinfo(PROC_CPUINFO);

    // Fixture: 8 procesadores lógicos, 2 sockets × 2 núcleos físicos
    // (hyper-threading: 4 lógicos por núcleo físico… aquí 4 lógicos/2 físicos).
    assert_eq!(info.logical_cores, 8);
    assert_eq!(info.physical_cores, Some(4));
    assert_eq!(info.frequencies_mhz.len(), 8);

    let avg = average_frequency(&info).expect("debería haber frecuencias");
    let expected = (2300.0 + 2301.0 + 2299.0 + 2302.0 + 2298.0 + 2303.0 + 2297.0 + 2304.0) / 8.0;
    assert!(
        (avg - expected).abs() < 0.01,
        "esperada media {expected}, obtenida {avg}"
    );
}

#[test]
fn parse_cpuinfo_sin_datos_de_topologia() {
    let info = parse_cpuinfo("processor\t: 0\ncpu MHz\t\t: 1000.000\n");
    assert_eq!(info.logical_cores, 1);
    // Sin `physical id`/`cpu cores` no se deducen núcleos físicos.
    assert_eq!(info.physical_cores, None);
    assert_eq!(info.frequencies_mhz.len(), 1);
}

// ---------------------------------------------------------------------------
// Etapa 2 — procesos: detección de contenedores, tasas y tabla de usuarios.
// ---------------------------------------------------------------------------

#[test]
fn detect_container_docker_v1_y_v2() {
    // Driver `cgroupfs` (cgroup v1 y v2): ruta /docker/<id>.
    assert_eq!(
        detect_container(PROC_CGROUP_DOCKER).as_deref(),
        Some("docker:9f3a2b1c4d5e")
    );
    // Driver `systemd`: docker-<id>.scope dentro de system.slice.
    assert_eq!(
        detect_container(PROC_CGROUP_DOCKER_SCOPE).as_deref(),
        Some("docker:9f3a2b1c4d5e")
    );
}

#[test]
fn detect_container_kubernetes() {
    // kubepods con runtime cri-containerd: gana el marcador más específico.
    assert_eq!(
        detect_container(PROC_CGROUP_K8S).as_deref(),
        Some("cri-containerd:9f3a2b1c4d5e")
    );
}

#[test]
fn detect_container_podman_libpod() {
    let content = "0::/machine.slice/libpod-9f3a2b1c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8.scope\n";
    assert_eq!(
        detect_container(content).as_deref(),
        Some("libpod:9f3a2b1c4d5e")
    );
}

#[test]
fn detect_container_procesos_de_anfitrion() {
    // Sesión de escritorio normal: no es un contenedor.
    assert_eq!(detect_container(PROC_CGROUP_HOST), None);
    // Cgroup raíz.
    assert_eq!(detect_container("0::/\n"), None);
    // Contenido vacío.
    assert_eq!(detect_container(""), None);
}

#[test]
fn cpu_percent_between_es_tasa_por_nucleo() {
    let one_sec = Duration::from_secs(1);
    // 1000 ms de CPU en 1000 ms de parede = un núcleo completo = 100 %.
    let pct = cpu_percent_between(1_000, 2_000, one_sec);
    assert!((pct - 100.0).abs() < 0.01, "esperado 100.0, obtenido {pct}");
    // 1000 ms de CPU en 500 ms de parede = 2 hilos ocupados = 200 % (modo Irix).
    let pct2 = cpu_percent_between(1_000, 2_000, Duration::from_millis(500));
    assert!(
        (pct2 - 200.0).abs() < 0.01,
        "esperado 200.0, obtenido {pct2}"
    );
    // Sin tiempo transcurrido (primera muestra): 0, sin división por cero.
    assert_eq!(cpu_percent_between(1_000, 2_000, Duration::ZERO), 0.0);
    // Contador que "retrocede" (pid reutilizado): saturado a 0.
    assert_eq!(cpu_percent_between(2_000, 1_000, one_sec), 0.0);
}

#[test]
fn rate_per_sec_calcula_bytes_por_segundo() {
    let rate = rate_per_sec(2_048, Duration::from_secs(2));
    assert!(
        (rate - 1_024.0).abs() < 0.01,
        "esperado 1024.0, obtenido {rate}"
    );
    // Sin tiempo transcurrido: 0.
    assert_eq!(rate_per_sec(2_048, Duration::ZERO), 0.0);
}

#[test]
fn uid_table_resuelve_nombres_y_hace_fallback() {
    let table = UidTable::parse(PROC_PASSWD);
    assert_eq!(table.lookup(0), "root");
    assert_eq!(table.lookup(1000), "ancko");
    // UID desconocido: fallback al número (mejor que "-").
    assert_eq!(table.lookup(99_999), "99999");
    // Líneas malformadas se ignoran sin romperse.
    let roto = UidTable::parse(
        "linea-sola\nmalformada:x\nuid-invalido:no-es-numero:x\nok:x:42:42::/:/bin/sh\n",
    );
    assert_eq!(roto.lookup(42), "ok");
    assert_eq!(roto.lookup(7), "7");
}

#[test]
fn el_colector_de_procesos_lista_pid_1_con_datos_reales() {
    // Test de humo end-to-end del recolector sobre el /proc de esta máquina.
    let mut collector = sysscope_collectors::process::ProcessCollector::new();
    let snapshot = collector.collect();
    assert_eq!(snapshot.status, MetricStatus::Available);
    assert!(
        snapshot.processes.iter().any(|p| p.pid == 1),
        "el PID 1 debe estar siempre"
    );
    // El propio binario de test es un proceso visible.
    assert!(
        snapshot
            .processes
            .iter()
            .any(|p| p.pid == std::process::id()),
        "el proceso actual debe estar en la lista"
    );
}

#[test]
fn parse_net_dev_fixture_extrae_interfaces_reales() {
    let counters = parse_net_dev(PROC_NET_DEV);
    // 2 líneas de cabecera + 7 interfaces en el fixture.
    assert_eq!(counters.len(), 7);

    let enp = counters
        .iter()
        .find(|c| c.name == "enp8s0")
        .expect("el fixture debe incluir enp8s0");
    assert_eq!(enp.rx_bytes, 53_658_119_490);
    assert_eq!(enp.rx_dropped, 50);
    assert_eq!(enp.tx_bytes, 944_682_896);

    // En loopback, enviado == recibido.
    let lo = counters.iter().find(|c| c.name == "lo").expect("lo");
    assert_eq!(lo.rx_bytes, lo.tx_bytes);

    // El filtro conserva lo que administra un humano y descarta el plumbing
    // de contenedores (veth, br-*, docker*).
    let kept: Vec<&str> = counters
        .iter()
        .filter(|c| is_interesting_iface(&c.name))
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(kept, vec!["lo", "enp8s0", "wlp7s0", "tailscale0"]);
}

#[test]
fn parse_tcp_fixture_decodifica_estados_direcciones_y_uid() {
    let conns = parse_net_connections(PROC_NET_TCP, NetProto::Tcp, IpFamily::V4);
    assert_eq!(conns.len(), 5); // 4 LISTEN + 1 ESTABLISHED

    let first = &conns[0];
    assert_eq!(first.local, "127.0.0.1:9083"); // 0100007F:237B
    assert_eq!(first.remote, "0.0.0.0:*");
    assert_eq!(first.state, "LISTEN");
    assert_eq!(first.uid, 0);

    // systemd-resolved en 127.0.0.53:53.
    let dns = conns
        .iter()
        .find(|c| c.local == "127.0.0.53:53")
        .expect("el fixture debe incluir el resolver");
    assert_eq!(dns.uid, 193);

    // Escucha en todas las interfaces (wildcard).
    assert!(
        conns
            .iter()
            .any(|c| c.local == "0.0.0.0:27500" && c.state == "LISTEN"),
        "debe decodificar 0.0.0.0:27500"
    );

    // Conexión establecida real: 192.168.1.42:33162 → 104.18.10.66:443.
    let est = conns
        .iter()
        .find(|c| c.state == "ESTABLISHED")
        .expect("el fixture debe incluir una establecida");
    assert_eq!(est.local, "192.168.1.42:33162");
    assert_eq!(est.remote, "104.18.10.66:443");
    assert_eq!(est.uid, 1000);
}

#[test]
fn parse_tcp6_fixture_decodifica_direcciones_v6() {
    let conns = parse_net_connections(PROC_NET_TCP6, NetProto::Tcp, IpFamily::V6);
    assert_eq!(conns.len(), 3); // LISTEN + 2 ESTABLISHED

    let listen = &conns[0];
    assert_eq!(listen.state, "LISTEN");
    assert_eq!(listen.remote, "[::]:*");
    assert!(
        listen.local.starts_with("[fd7a:115c:a1e0::"),
        "local = {}",
        listen.local
    );

    // Conectada remota a un endpoint IPv6 real (decodificación estándar:
    // cada palabra de 32 bits del kernel en little-endian).
    let est = conns
        .iter()
        .find(|c| c.state == "ESTABLISHED")
        .expect("debe haber una establecida");
    assert_eq!(est.remote, "[2607:f740:c::e1b]:443");

    // Loopback IPv6 con puerto 80.
    let loopback = conns
        .iter()
        .find(|c| c.local == "[::1]:80")
        .expect("el fixture debe incluir [::1]:80");
    assert_eq!(loopback.state, "ESTABLISHED");
    assert_eq!(loopback.remote, "[::1]:34226");
}

#[test]
fn parse_udp_fixture_no_tiene_estado_de_conexion() {
    let conns = parse_net_connections(PROC_NET_UDP, NetProto::Udp, IpFamily::V4);
    assert_eq!(conns.len(), 2);
    for c in &conns {
        // UDP es sin conexión: el estado del kernel no aplica.
        assert_eq!(c.state, "—");
        assert_eq!(c.remote, "0.0.0.0:*");
        assert_eq!(c.uid, 1000);
    }
    assert_eq!(conns[0].local, "0.0.0.0:21119"); // 0x527F
    assert_eq!(conns[1].local, "0.0.0.0:36146"); // 0x8D32
}

#[test]
fn el_colector_de_red_reporta_interfaces_y_conexiones_reales() {
    // Test de humo end-to-end sobre el /proc y sysfs de esta máquina.
    let mut collector = NetworkCollector::new();
    let snap = collector.collect();
    assert_eq!(snap.status, MetricStatus::Available);

    // El loopback existe en cualquier Linux con red.
    let lo = snap
        .interfaces
        .iter()
        .find(|i| i.name == "lo")
        .expect("la interfaz 'lo' debe estar listada");
    assert!(lo.is_virtual, "loopback es virtual");
    // IFF_UP + operstate != down: el loopback está en uso aunque su
    // operstate sea "unknown".
    assert!(lo.is_up, "el loopback debe aparecer activo");

    for i in &snap.interfaces {
        assert!(
            is_interesting_iface(&i.name),
            "{} colado en el filtro",
            i.name
        );
        // Primera muestra: sin tasas (honesto, como CPU y procesos).
        assert!(i.rx_bytes_per_sec.is_none() && i.tx_bytes_per_sec.is_none());
        // Direcciones: pendientes de recabar en esta etapa.
        assert!(i.ipv4.is_empty() && i.ipv6.is_empty());
    }

    // Un sistema en ejecución siempre tiene algún socket en el kernel.
    assert!(
        !snap.connections.is_empty(),
        "debe listar al menos una conexión del kernel"
    );
    for c in &snap.connections {
        assert!(
            c.local.contains(':'),
            "dirección local mal formada: {}",
            c.local
        );
        assert!(!c.user.is_empty());
    }

    // Segunda muestra tras un intervalo: las tasas ya son calculables y los
    // contadores son monótonos.
    std::thread::sleep(Duration::from_millis(1100));
    let snap2 = collector.collect();
    if let Some(enp2) = snap2.interfaces.iter().find(|i| i.name == "enp8s0") {
        assert!(enp2.rx_bytes_per_sec.is_some() && enp2.tx_bytes_per_sec.is_some());
    }
    let lo2 = snap2
        .interfaces
        .iter()
        .find(|i| i.name == "lo")
        .expect("lo sigue listado");
    assert!(lo2.rx_total >= lo.rx_total, "los contadores no disminuyen");
}

// ---------------------------------------------------------------------------
// Etapa 5 — GPU: smoke del recolector (NVML + DRM sysfs) sobre la máquina.
// ---------------------------------------------------------------------------

#[test]
fn el_colector_de_gpu_enumera_dispositivos_sin_duplicados() {
    use sysscope_collectors::gpu::GpuCollector;
    use sysscope_core::models::GpuVendor;

    let mut collector = GpuCollector::new();
    let snap = collector.collect();
    assert_eq!(snap.status, MetricStatus::Available);

    // La coordinación NVML↔DRM no debe duplicar tarjetas: los IDs son únicos.
    let mut ids: Vec<&str> = snap.devices.iter().map(|d| d.id.as_str()).collect();
    ids.sort();
    let n = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), n, "dispositivos duplicados: {ids:?}");

    for d in &snap.devices {
        assert!(!d.id.is_empty(), "todo dispositivo tiene ID");
        assert!(!d.name.is_empty(), "todo dispositivo tiene nombre");
        // Valores plausibles cuando se exponen (honestos, nunca absurdos).
        if let (Some(total), Some(used)) = (d.vram_total, d.vram_used) {
            assert!(used <= total, "{}: usada > total", d.name);
        }
        if let Some(t) = d.temperature_c {
            assert!((-50.0..150.0).contains(&t), "{}: temp = {t}", d.name);
        }
        if let Some(u) = d.utilization {
            assert!((0.0..=100.0).contains(&u), "{}: util = {u}", d.name);
        }
        if d.vendor == GpuVendor::Nvidia {
            if let Some(vram) = d.vram_total {
                assert!(
                    vram >= 1024 * 1024 * 1024,
                    "{}: VRAM NVIDIA ridícula",
                    d.name
                );
            }
        }
    }

    // Segunda muestra: estable (NVML reutiliza el manejador; sin deriva).
    let snap2 = collector.collect();
    assert_eq!(snap2.devices.len(), snap.devices.len());
}

//! Motor de umbrales con histéresis (Etapa 7).
//!
//! Cada evaluación del snapshot compuesto produce una lista de **candidatos**
//! (reglas con su valor actual): CPU global, memoria, swap (solo si existe),
//! un disco por punto de montaje y temperatura/VRAM por dispositivo GPU. Las
//! reglas sin dato (métrica no disponible) no se evalúan; las reglas cuyo
//! metric desapareció (un montaje desmontado, una GPU retirada) se limpian
//! solas para no dejar alertas fantasma.
//!
//! **Histéresis**: el disparo es inmediato al cruzar el umbral, pero una
//! alerta activa se mantiene mientras el valor no caiga por debajo del
//! umbral menos `hysteresis`. Un valor oscilando alrededor del umbral
//! conserva la alerta en lugar de parpadear entre encenderla y apagarla. La
//! escalada warning→critical es inmediata y el episodio conserva el `since`
//! original (cuándo empezó, no cuándo cambió de severidad).

use std::collections::HashMap;

use sysscope_core::config::AlertsConfig;
use sysscope_core::models::{Alert, AlertSeverity, AlertState, SystemSnapshot};

/// Estado interno de una regla: severidad activa y inicio del episodio.
#[derive(Debug, Clone, Copy)]
struct RuleState {
    severity: AlertSeverity,
    since: u64,
}

/// Unidad de una regla (define el sufijo del mensaje y el formato).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Percent,
    Celsius,
}

/// Una instancia de regla con su valor actual.
struct Candidate {
    id: String,
    title: String,
    value: f64,
    unit: Unit,
    warning: f64,
    critical: f64,
}

/// Motor de alertas con estado de histéresis entre evaluaciones.
#[derive(Debug, Default)]
pub struct AlertEngine {
    active: HashMap<String, RuleState>,
}

impl AlertEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evalúa el snapshot contra los umbrales y devuelve las alertas activas,
    /// ordenadas por severidad (críticas primero) y por id (orden estable).
    /// `now_ms` es la marca de tiempo del snapshot (para el `since` de las
    /// alertas nuevas).
    pub fn evaluate(
        &mut self,
        snapshot: &SystemSnapshot,
        config: &AlertsConfig,
        now_ms: u64,
    ) -> Vec<Alert> {
        let mut candidates: Vec<Candidate> = Vec::new();
        self.collect_candidates(snapshot, config, &mut candidates);

        let mut alerts: Vec<Alert> = Vec::new();
        for cand in &candidates {
            if let Some((severity, since)) = self.step(cand, config.hysteresis.max(0.0), now_ms) {
                alerts.push(Alert {
                    id: cand.id.clone(),
                    severity,
                    title: cand.title.clone(),
                    message: format_message(cand, severity),
                    timestamp: since,
                    state: AlertState::Active,
                });
            }
        }

        // Reglas cuyo métrica desapareció de la evaluación (montaje desmontado,
        // GPU retirada): se resuelven y se olvidan.
        let live: Vec<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
        self.active.retain(|id, _| live.contains(&id.as_str()));

        alerts.sort_by(|a, b| {
            severity_rank(b.severity)
                .cmp(&severity_rank(a.severity))
                .then(a.id.cmp(&b.id))
        });
        alerts
    }

    /// Avanza una regla por la histéresis y devuelve `(severidad, since)` si
    /// queda activa.
    fn step(
        &mut self,
        cand: &Candidate,
        hysteresis: f64,
        now_ms: u64,
    ) -> Option<(AlertSeverity, u64)> {
        let cur = self.active.get(cand.id.as_str()).copied();
        let next = match cur {
            // Regla inactiva: el disparo es inmediato al cruzar un umbral.
            None => {
                if cand.value >= cand.critical {
                    Some(AlertSeverity::Critical)
                } else if cand.value >= cand.warning {
                    Some(AlertSeverity::Warning)
                } else {
                    None
                }
            }
            // Regla activa: la banda de histéresis protege cada nivel. Una
            // alerta crítica se mantiene mientras `value >= critical − banda`
            // (y análogamente la de aviso); por debajo, de-escala o se resuelve.
            Some(st) => {
                let stay_critical = st.severity == AlertSeverity::Critical
                    && cand.value >= cand.critical - hysteresis;
                let stay_warning = st.severity == AlertSeverity::Warning
                    && cand.value >= cand.warning - hysteresis;
                if cand.value >= cand.critical || stay_critical {
                    Some(AlertSeverity::Critical)
                } else if cand.value >= cand.warning || stay_warning {
                    Some(AlertSeverity::Warning)
                } else {
                    None // resuelta: cae por debajo de la banda
                }
            }
        };
        match next {
            Some(severity) => {
                // El episodio persiste: `since` es el primer disparo, aunque
                // la severidad escale o de-escale después.
                let since = cur.map(|st| st.since).unwrap_or(now_ms);
                self.active
                    .insert(cand.id.clone(), RuleState { severity, since });
                Some((severity, since))
            }
            None => {
                self.active.remove(cand.id.as_str());
                None
            }
        }
    }

    /// Recoge las reglas evaluables del snapshot (las métricas no disponibles
    /// o ausentes simplemente no producen candidato).
    fn collect_candidates(
        &self,
        snapshot: &SystemSnapshot,
        config: &AlertsConfig,
        out: &mut Vec<Candidate>,
    ) {
        if snapshot.cpu.status.is_available() {
            out.push(Candidate {
                id: "cpu".to_string(),
                title: "CPU".to_string(),
                value: snapshot.cpu.total_usage as f64,
                unit: Unit::Percent,
                warning: config.cpu_warning,
                critical: config.cpu_critical,
            });
        }

        if snapshot.memory.status.is_available() {
            if snapshot.memory.total > 0 {
                out.push(Candidate {
                    id: "memory".to_string(),
                    title: "Memoria".to_string(),
                    value: snapshot.memory.usage_percent() as f64,
                    unit: Unit::Percent,
                    warning: config.memory_warning,
                    critical: config.memory_critical,
                });
            }
            // Swap: solo si el sistema lo tiene (total > 0).
            if snapshot.memory.swap_total > 0 {
                let pct =
                    snapshot.memory.swap_used as f64 / snapshot.memory.swap_total as f64 * 100.0;
                out.push(Candidate {
                    id: "swap".to_string(),
                    title: "Swap".to_string(),
                    value: pct,
                    unit: Unit::Percent,
                    warning: config.swap_warning,
                    critical: config.swap_critical,
                });
            }
        }

        if snapshot.disks.status.is_available() {
            for fs in &snapshot.disks.filesystems {
                out.push(Candidate {
                    id: format!("disk:{}", fs.mount_point),
                    title: format!("Disco {}", fs.mount_point),
                    value: fs.usage_percent as f64,
                    unit: Unit::Percent,
                    warning: config.disk_warning,
                    critical: config.disk_critical,
                });
            }
        }

        if snapshot.gpus.status.is_available() {
            for d in &snapshot.gpus.devices {
                if !d.status.is_available() {
                    continue;
                }
                if let Some(t) = d.temperature_c {
                    out.push(Candidate {
                        id: format!("gpu_temp:{}", d.id),
                        title: format!("Temp · {}", d.name),
                        value: t as f64,
                        unit: Unit::Celsius,
                        warning: config.gpu_temp_warning,
                        critical: config.gpu_temp_critical,
                    });
                }
                if let (Some(used), Some(total)) = (d.vram_used, d.vram_total) {
                    if total > 0 {
                        out.push(Candidate {
                            id: format!("gpu_vram:{}", d.id),
                            title: format!("VRAM · {}", d.name),
                            value: used as f64 / total as f64 * 100.0,
                            unit: Unit::Percent,
                            warning: config.gpu_vram_warning,
                            critical: config.gpu_vram_critical,
                        });
                    }
                }
            }
        }
    }
}

/// Orden de severidad para el listado (críticas primero).
fn severity_rank(s: AlertSeverity) -> u8 {
    match s {
        AlertSeverity::Critical => 2,
        AlertSeverity::Warning => 1,
        AlertSeverity::Info => 0,
    }
}

/// Mensaje humano de una alerta: valor, unidad y umbral cruzado.
fn format_message(cand: &Candidate, severity: AlertSeverity) -> String {
    let (suffix, threshold) = match (cand.unit, severity) {
        (Unit::Percent, AlertSeverity::Critical) => ("%", cand.critical),
        (Unit::Percent, _) => ("%", cand.warning),
        (Unit::Celsius, AlertSeverity::Critical) => ("°C", cand.critical),
        (Unit::Celsius, _) => ("°C", cand.warning),
    };
    let kind = if severity == AlertSeverity::Critical {
        "crítico"
    } else {
        "de aviso"
    };
    format!(
        "{:.0} {} ≥ umbral {} {:.0} {}",
        cand.value, suffix, kind, threshold, suffix
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use sysscope_core::models::{
        AiSnapshot, DiskSnapshot, FileSystemSnapshot, GpuDeviceSnapshot, GpuSnapshot, GpuVendor,
        MemorySnapshot, MetricStatus, ProcessSnapshot, TrendSnapshot,
    };

    /// Snapshot base: todo no disponible (solo lo que cada test enciende).
    fn base() -> SystemSnapshot {
        SystemSnapshot {
            timestamp: 0,
            cpu: sysscope_core::models::CpuSnapshot::unavailable(
                MetricStatus::TemporarilyUnavailable,
            ),
            memory: MemorySnapshot::unavailable(MetricStatus::TemporarilyUnavailable),
            disks: DiskSnapshot::unavailable(MetricStatus::TemporarilyUnavailable),
            network: sysscope_core::models::NetworkSnapshot::unavailable(
                MetricStatus::TemporarilyUnavailable,
            ),
            gpus: GpuSnapshot::unavailable(MetricStatus::TemporarilyUnavailable),
            power: sysscope_core::models::PowerSnapshot::unavailable(
                MetricStatus::TemporarilyUnavailable,
            ),
            ai: AiSnapshot::unavailable(MetricStatus::TemporarilyUnavailable),
            processes: Rc::new(ProcessSnapshot::unavailable(
                MetricStatus::TemporarilyUnavailable,
            )),
            alerts: Vec::new(),
            trends: TrendSnapshot::unavailable(MetricStatus::TemporarilyUnavailable),
            analysis: None,
        }
    }

    fn with_cpu(pct: f32) -> SystemSnapshot {
        let mut s = base();
        s.cpu = sysscope_core::models::CpuSnapshot::unavailable(MetricStatus::Available);
        s.cpu.total_usage = pct;
        s
    }

    fn cfg() -> AlertsConfig {
        AlertsConfig::default() // warning 85 / critical 95, histéresis 5
    }

    fn fs(mount: &str, pct: f32) -> FileSystemSnapshot {
        FileSystemSnapshot {
            mount_point: mount.to_string(),
            device: "/dev/test".to_string(),
            fs_type: "ext4".to_string(),
            total: 100,
            used: pct as u64,
            available: 100 - pct as u64,
            usage_percent: pct,
            growth_percent: 0.0,
            read_bytes: None,
            write_bytes: None,
            read_bps: 0.0,
            write_bps: 0.0,
        }
    }

    fn gpu(id: &str, name: &str, temp: Option<f32>, vram_used: Option<u64>) -> GpuDeviceSnapshot {
        GpuDeviceSnapshot {
            id: id.to_string(),
            name: name.to_string(),
            vendor: GpuVendor::Nvidia,
            vram_total: vram_used.map(|_| 16 << 30),
            vram_used,
            utilization: None,
            temperature_c: temp,
            power_watts: None,
            status: MetricStatus::Available,
            processes: Vec::new(),
        }
    }

    #[test]
    fn bajo_umbrales_no_hay_alertas() {
        let mut engine = AlertEngine::new();
        assert!(engine.evaluate(&with_cpu(50.0), &cfg(), 1000).is_empty());
        // Snapshot sin datos: ningún candidato, ninguna alerta.
        assert!(engine.evaluate(&base(), &cfg(), 2000).is_empty());
    }

    #[test]
    fn la_histéresis_mantiene_y_solo_limpia_fuera_de_la_banda() {
        let mut engine = AlertEngine::new();
        let c = cfg();
        // 96 → crítica inmediata en t=1000.
        let a = engine.evaluate(&with_cpu(96.0), &c, 1000);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].severity, AlertSeverity::Critical);
        assert_eq!(a[0].timestamp, 1000);
        // 92 (banda crítica 95−5=90) → sigue crítica, mismo `since`.
        let a = engine.evaluate(&with_cpu(92.0), &c, 2000);
        assert_eq!(a[0].severity, AlertSeverity::Critical);
        assert_eq!(a[0].timestamp, 1000);
        // 88 → de-escala a warning (≥85), el episodio conserva el `since`.
        let a = engine.evaluate(&with_cpu(88.0), &c, 3000);
        assert_eq!(a[0].severity, AlertSeverity::Warning);
        assert_eq!(a[0].timestamp, 1000);
        // 82 (banda de aviso 85−5=80) → sigue en warning.
        let a = engine.evaluate(&with_cpu(82.0), &c, 4000);
        assert_eq!(a[0].severity, AlertSeverity::Warning);
        // 79 (< 80) → resuelta.
        assert!(engine.evaluate(&with_cpu(79.0), &c, 5000).is_empty());
        // 81 (< 85) → no vuelve a disparar (baja del umbral de aviso).
        assert!(engine.evaluate(&with_cpu(81.0), &c, 5500).is_empty());
        // 86 → nuevo episodio con `since` propio.
        let a = engine.evaluate(&with_cpu(86.0), &c, 6000);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].severity, AlertSeverity::Warning);
        assert_eq!(a[0].timestamp, 6000);
    }

    #[test]
    fn el_mensaje_lleva_valor_unidad_y_umbral() {
        let mut engine = AlertEngine::new();
        let a = engine.evaluate(&with_cpu(96.0), &cfg(), 1000);
        assert!(a[0].message.contains("96 %"), "{}", a[0].message);
        assert!(a[0].message.contains("crítico"), "{}", a[0].message);
        assert!(a[0].message.contains("95"), "{}", a[0].message);
        assert_eq!(a[0].state, AlertState::Active);
        assert_eq!(a[0].id, "cpu");
        assert_eq!(a[0].title, "CPU");
    }

    #[test]
    fn las_criticas_se_listan_antes_que_las_advertencias() {
        let mut engine = AlertEngine::new();
        let mut s = with_cpu(96.0);
        s.memory = MemorySnapshot::unavailable(MetricStatus::Available);
        s.memory.total = 100;
        s.memory.used = 88; // warning
        let a = engine.evaluate(&s, &cfg(), 1000);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].id, "cpu");
        assert_eq!(a[0].severity, AlertSeverity::Critical);
        assert_eq!(a[1].id, "memory");
        assert_eq!(a[1].severity, AlertSeverity::Warning);
    }

    #[test]
    fn cada_montaje_es_una_regla_y_desaparecer_la_limpia() {
        let mut engine = AlertEngine::new();
        let mut s = base();
        s.disks = DiskSnapshot::unavailable(MetricStatus::Available);
        s.disks.filesystems = vec![fs("/", 90.0), fs("/home", 40.0)];
        let a = engine.evaluate(&s, &cfg(), 1000);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "disk:/");
        assert_eq!(a[0].title, "Disco /");

        // / se desmonta: la alerta fantasma desaparece.
        s.disks.filesystems = vec![fs("/home", 40.0)];
        assert!(engine.evaluate(&s, &cfg(), 2000).is_empty());
        // ...y el estado interno olvidó la regla.
        assert!(engine.active.is_empty());
    }

    #[test]
    fn gpu_temperatura_y_vram_por_dispositivo() {
        let mut engine = AlertEngine::new();
        let mut s = base();
        s.gpus = GpuSnapshot::unavailable(MetricStatus::Available);
        s.gpus.devices = vec![
            gpu("0000:05:00.0", "Tesla P100", Some(91.0), Some(15 << 30)),
            gpu("0000:04:00.0", "Radeon 540", Some(40.0), Some(1 << 30)),
        ];
        // 15/16 GiB = 93.75 % → warning de VRAM (>85, <95); temp 91 → crítica (>90).
        let a = engine.evaluate(&s, &cfg(), 1000);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].id, "gpu_temp:0000:05:00.0"); // crítica primero
        assert_eq!(a[0].severity, AlertSeverity::Critical);
        assert!(a[0].message.contains("91 °C"), "{}", a[0].message);
        assert_eq!(a[1].id, "gpu_vram:0000:05:00.0");
        assert_eq!(a[1].severity, AlertSeverity::Warning);
        // La Radeon (40 °C, 0.5 GiB/2 GiB = 25 %) no alerta.
    }

    #[test]
    fn swap_solo_regla_si_el_sistema_tiene_swap() {
        let mut engine = AlertEngine::new();
        let mut s = base();
        s.memory = MemorySnapshot::unavailable(MetricStatus::Available);
        s.memory.total = 100;
        s.memory.used = 10;
        // Sin swap: nada que evaluar aunque el uso virtual fuera alto.
        assert!(engine.evaluate(&s, &cfg(), 1000).is_empty());
        // Con swap al 80 %: warning (>70, <90).
        s.memory.swap_total = 100;
        s.memory.swap_used = 80;
        let a = engine.evaluate(&s, &cfg(), 2000);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "swap");
        assert_eq!(a[0].severity, AlertSeverity::Warning);
    }

    #[test]
    fn hysteresis_cero_parity_sin_banda() {
        let mut engine = AlertEngine::new();
        let mut c = cfg();
        c.hysteresis = 0.0;
        let a = engine.evaluate(&with_cpu(96.0), &c, 1000);
        assert_eq!(a[0].severity, AlertSeverity::Critical);
        // 92 < 95 y banda 0 → de-escala directa a warning (≥85).
        let a = engine.evaluate(&with_cpu(92.0), &c, 2000);
        assert_eq!(a[0].severity, AlertSeverity::Warning);
        // 84 < 85 → resuelta de inmediato.
        assert!(engine.evaluate(&with_cpu(84.0), &c, 3000).is_empty());
    }
}

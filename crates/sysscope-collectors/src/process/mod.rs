//! Recolector de procesos: lista real vía `sysinfo` + `/proc/PID/*` (Etapa 2).
//!
//! Diseño conforme a la especificación: `sysinfo` aporta la enumeración y los
//! campos base de cada proceso (nombre, estado, RSS, UID, línea de comandos y
//! contadores de disco), mientras que las **tasas** de CPU y E/S se calculan
//! aquí con deltas propios entre muestras (deterministas y testeables), y la
//! detección de contenedores lee `/proc/PID/cgroup` directamente (sysinfo no
//! expone la ruta del cgroup).
//!
//! CPU y E/S son tasas: requieren dos muestras. La primera recolección
//! reporta 0 (aún no hay muestra previa), igual que el recolector de CPU.

pub mod procfs;

use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use sysscope_core::models::{MetricStatus, ProcessInfo, ProcessSnapshot};
use tracing::debug;

use std::collections::HashMap;

use procfs::{cpu_percent_between, detect_container, rate_per_sec, UidTable};

/// Contadores acumulados de un proceso, para calcular tasas entre muestras.
#[derive(Debug, Clone, Copy)]
struct ProcSample {
    /// Tiempo de CPU acumulado en milisegundos.
    cpu_ms: u64,
    /// Bytes leídos de disco desde el arranque del proceso.
    read_total: u64,
    /// Bytes escritos de disco desde el arranque del proceso.
    write_total: u64,
}

/// Recolector de procesos con estado entre muestras.
pub struct ProcessCollector {
    /// Instancia persistente de `sysinfo` (evita reconstruir su estado base).
    /// `None` si su creación falló; [`collect`](Self::collect) lo reporta.
    system: Option<System>,
    /// Contadores previos por PID.
    prev: HashMap<u32, ProcSample>,
    /// Instante de la muestra anterior (para el tiempo transcurrido).
    last: Option<Instant>,
    /// Tabla uid → nombre de usuario (de `/etc/passwd`).
    users: UidTable,
    /// Caché de detección de contenedores por `(pid, start_time)`: el cgroup
    /// de un proceso no cambia durante su vida, así que `/proc/PID/cgroup` se
    /// lee una sola vez por proceso en lugar de una vez por tick. La clave
    /// incluye el `start_time` para no confundir PIDs reutilizados.
    containers: HashMap<(u32, u64), Option<String>>,
}

impl ProcessCollector {
    pub fn new() -> Self {
        // `System::new()` crea la instancia vacía; los procesos se cargan en
        // cada `refresh_processes_specifics`.
        let system = System::new().ok();
        Self {
            system,
            prev: HashMap::new(),
            last: None,
            users: UidTable::load(),
            containers: HashMap::new(),
        }
    }

    /// Realiza una recolección y devuelve el [`ProcessSnapshot`] resultante.
    pub fn collect(&mut self) -> ProcessSnapshot {
        let Some(system) = self.system.as_mut() else {
            return ProcessSnapshot::unavailable(MetricStatus::Error(
                "no se pudo inicializar la instancia de sysinfo".into(),
            ));
        };

        // Se actualiza únicamente lo que la pantalla necesita. `without_tasks`
        // evita el (costoso) recorrido de `/proc/PID/task`; el tiempo de CPU
        // acumulado y los contadores de disco alimentan nuestras tasas.
        let kind = ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_user(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);

        let now = Instant::now();
        let elapsed = self.last.map_or(Duration::ZERO, |t| now - t);

        let mut processes = Vec::with_capacity(system.processes().len());
        for p in system.processes().values() {
            let pid = p.pid().as_u32();
            let disk = p.disk_usage();
            let sample = ProcSample {
                cpu_ms: p.accumulated_cpu_time(),
                read_total: disk.total_read_bytes,
                write_total: disk.total_written_bytes,
            };

            // Tasas desde la muestra previa (0 en la primera observación).
            let (cpu_percent, io_read, io_write) = match self.prev.get(&pid) {
                Some(prev) => (
                    cpu_percent_between(prev.cpu_ms, sample.cpu_ms, elapsed),
                    rate_per_sec(sample.read_total.saturating_sub(prev.read_total), elapsed),
                    rate_per_sec(sample.write_total.saturating_sub(prev.write_total), elapsed),
                ),
                None => (0.0, 0.0, 0.0),
            };
            self.prev.insert(pid, sample);

            // Línea de comandos: los hilos del kernel no tienen (`cmd` vacío).
            let cmdline = {
                let cmd = p.cmd();
                if cmd.is_empty() {
                    None
                } else {
                    let args: Vec<String> = cmd
                        .iter()
                        .map(|arg| arg.to_string_lossy().into_owned())
                        .collect();
                    Some(args.join(" "))
                }
            };

            // Contenedor: `/proc/PID/cgroup` se lee una sola vez por proceso
            // (caché por `(pid, start_time)`). Best effort: si el proceso
            // murió entre medias o no hay permiso, sin contenedor.
            let key = (pid, p.start_time());
            let container = self
                .containers
                .entry(key)
                .or_insert_with(|| {
                    std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
                        .ok()
                        .and_then(|c| detect_container(&c))
                })
                .clone();

            let user = p
                .user_id()
                .map(|uid| self.users.lookup(**uid))
                .unwrap_or_else(|| "-".to_string());

            processes.push(ProcessInfo {
                pid,
                name: p.name().to_string_lossy().into_owned(),
                user,
                state: state_char(p.status()),
                cpu_percent,
                mem_bytes: p.memory(),
                io_read_bps: io_read,
                io_write_bps: io_write,
                cmdline,
                container,
            });
        }

        // Purga los contadores y la caché de contenedores de los procesos que
        // ya no están en la lista (o cuyo PID fue reutilizado).
        self.prev.retain(|pid, _| {
            system
                .processes()
                .contains_key(&sysinfo::Pid::from_u32(*pid))
        });
        self.containers.retain(|(pid, started), _| {
            system
                .process(sysinfo::Pid::from_u32(*pid))
                .is_some_and(|p| p.start_time() == *started)
        });
        self.last = Some(now);

        debug!(count = processes.len(), "procesos recolectados");
        ProcessSnapshot {
            status: MetricStatus::Available,
            processes,
        }
    }
}

impl Default for ProcessCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Mapea el [`sysinfo::ProcessStatus`] a un carácter único como los que usa
/// `top` en su columna `S`.
fn state_char(status: sysinfo::ProcessStatus) -> char {
    use sysinfo::ProcessStatus::*;
    match status {
        Idle => 'I',                     // hilo del kernel inactivo
        Run => 'R',                      // en ejecución o ejecutable
        Sleep => 'S',                    // dormido (espera interrumpible)
        Stop => 'T',                     // detenido por señal
        Zombie => 'Z',                   // zombie (no reclamado por el padre)
        Tracing => 't',                  // detenido por depurador
        Dead => 'X',                     // muerto (no debería observarse)
        Wakekill => 'W',                 // waking killed (Linux 2.6.33–3.13)
        Waking => 'W',                   // despertando
        Parked => 'P',                   // aparcado (swap)
        LockBlocked => 'L',              // páginas bloqueadas en memoria
        UninterruptibleDiskSleep => 'D', // espera ininterrumpible de E/S
        Suspended => 'X',                // suspendido (raro en Linux)
        // Estado no reconocido por sysinfo: se muestra el carácter de
        // desconocido en lugar de inventar uno.
        sysinfo::ProcessStatus::Unknown(_) => '?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_char_cubre_todos_los_estados() {
        assert_eq!(state_char(sysinfo::ProcessStatus::Run), 'R');
        assert_eq!(state_char(sysinfo::ProcessStatus::Sleep), 'S');
        assert_eq!(
            state_char(sysinfo::ProcessStatus::UninterruptibleDiskSleep),
            'D'
        );
        assert_eq!(state_char(sysinfo::ProcessStatus::Zombie), 'Z');
        assert_eq!(state_char(sysinfo::ProcessStatus::Idle), 'I');
    }

    #[test]
    fn el_colector_reporta_estados_disponibles_con_datos_reales() {
        // Test de humo sobre el `/proc` real: el recolector debe listar
        // procesos (el PID 1 siempre existe en Linux).
        let mut collector = ProcessCollector::new();
        let first = collector.collect();
        assert_eq!(first.status, MetricStatus::Available);
        assert!(!first.processes.is_empty(), "deberían existir procesos");
        // Primera muestra: sin muestra previa, CPU e IO son 0 (honesto).
        assert!(
            first
                .processes
                .iter()
                .all(|p| p.cpu_percent == 0.0 && p.io_read_bps == 0.0),
            "la primera muestra debe reportar tasas 0"
        );

        let second = collector.collect();
        assert!(
            second.processes.iter().any(|p| p.pid == 1),
            "el PID 1 debe estar en la lista"
        );
        assert!(
            second
                .processes
                .iter()
                .all(|p| !p.name.is_empty() && p.cpu_percent.is_finite()),
            "nombres no vacíos y CPU finita"
        );
    }
}

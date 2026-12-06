//! Escritor del historial persistente (Etapa 7).
//!
//! Tarea de fondo que posee la única conexión de escritura de SQLite: consume
//! muestras del bucle principal por un canal acotado (*latest-wins*: si el
//! canal está lleno, la muestra se descarta —son best-effort, la UI nunca
//! depende de ellas—), las agrupa en transacciones (lote o plazo, lo que
//! llegue primero) y poda lo más antiguo según la retención en cada vuelco.
//!
//! La espera del bucle **siempre bloquea** (canal o plazo): no existe una
//! iteración que no espere, para que la tarea nunca queme CPU ni con el
//! historial vacío ni entre muestras.
//!
//! Si la base no se puede abrir (disco lleno, permisos), se registra el error
//! y la tarea termina: la aplicación continúa sin historial y el panel de
//! tendencias lo muestra honestamente («sin historial»).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tracing::{debug, warn};

use super::history::{HistoryDb, SampleRow};

/// Política de vuelco: lote completo o plazo, lo que llegue primero.
const FLUSH_BATCH: usize = 32;
const FLUSH_INTERVAL: Duration = Duration::from_secs(5);

/// Lanza la tarea escritora del historial. Devuelve el `JoinHandle` (la tarea
/// termina sola cuando el canal se cierra, con un vuelco final).
pub fn spawn_writer(
    db_path: PathBuf,
    retention_days: u64,
    mut rx: mpsc::Receiver<SampleRow>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut db = match HistoryDb::open(&db_path) {
            Ok(db) => db,
            Err(e) => {
                warn!(
                    path = %db_path.display(),
                    "no se pudo abrir el historial: {e}; se continúa sin historial"
                );
                return;
            }
        };
        // Retención como milisegundos (mínimo un día: `retention_days = 0`
        // se interpreta como 1, nunca como «borra todo al abrir»).
        let retention_ms = retention_days.max(1) * 86_400_000;

        // Poda al arrancar (la app pudo estar cerrada días).
        let cutoff = now_ms().saturating_sub(retention_ms);
        match db.prune(cutoff) {
            Ok(0) => {}
            Ok(n) => debug!(deleted = n, "historial: retención aplicada al arrancar"),
            Err(e) => warn!("historial: no se pudo podar: {e}"),
        }

        let mut buffer: Vec<SampleRow> = Vec::new();
        let mut last_flush = Instant::now();
        loop {
            let wait = FLUSH_INTERVAL.saturating_sub(last_flush.elapsed());
            if wait.is_zero() {
                // Plazo de vuelco vencido.
                if !buffer.is_empty() {
                    flush_batch(&mut db, &mut buffer, retention_ms);
                    last_flush = Instant::now();
                    continue;
                }
                // Nada que volcar: espera la siguiente muestra **bloqueando**
                // en el canal (sin quemar CPU). El canal cerrado termina la
                // tarea con el vuelco final de abajo.
                match rx.recv().await {
                    Some(row) => buffer.push(row),
                    None => break,
                }
                continue;
            }
            // Espera una muestra o el plazo de vuelco (lo que llegue primero).
            match tokio::time::timeout(wait, rx.recv()).await {
                Ok(Some(row)) => {
                    buffer.push(row);
                    if buffer.len() >= FLUSH_BATCH {
                        flush_batch(&mut db, &mut buffer, retention_ms);
                        last_flush = Instant::now();
                    }
                }
                Ok(None) => break, // canal cerrado: vuelco final abajo
                Err(_) => {}       // plazo vencido: la vuelta siguiente vuelca
            }
        }
        // Vuelco final: el canal se cerró (la aplicación se está apagando).
        if !buffer.is_empty() {
            flush_batch(&mut db, &mut buffer, retention_ms);
        }
    })
}

/// Vuelca el lote en una sola transacción, lo deja vacío y aplica la
/// retención. Con el índice de `ts`, la poda suele borrar 0 filas y cuesta
/// casi nada.
fn flush_batch(db: &mut HistoryDb, buffer: &mut Vec<SampleRow>, retention_ms: u64) {
    match db.insert_samples(buffer) {
        Ok(()) => debug!(rows = buffer.len(), "historial: lote grabado"),
        Err(e) => warn!("historial: no se pudo grabar el lote: {e}"),
    }
    buffer.clear();
    let cutoff = now_ms().saturating_sub(retention_ms);
    if let Err(e) = db.prune(cutoff) {
        warn!("historial: no se pudo podar: {e}");
    }
}

/// Marca de tiempo Unix actual en milisegundos.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

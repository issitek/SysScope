//! Historial persistente en SQLite (Etapa 7).
//!
//! Una tabla `samples` con una fila por muestra: marca de tiempo Unix en ms y
//! las cuatro series de tendencia (CPU %, RAM %, red RX/TX en bytes/segundo).
//! Los valores no disponibles se guardan como `NULL` —nunca como un «0»
//! engañoso— y las lecturas los devuelven como `None`.
//!
//! El modo de escritura (WAL, `synchronous = NORMAL`) lo gestiona [`writer`];
//! la lectura de tendencias abre una conexión de solo lectura propia
//! (WAL permite lectores concurrentes con el escritor) y acota la consulta
//! con ventana temporal + Límite, de modo que un intervalo de muestreo muy
//! agresivo no pueda cargar la UI.

use std::path::Path;

use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sysscope_core::models::{MetricStatus, TrendPoint, TrendSnapshot};

/// Ventana temporal de las tendencias de la pantalla (1 hora).
pub const TREND_WINDOW_MS: u64 = 3_600_000;

/// Máximo de filas leídas por consulta de tendencias (acotación dura).
const QUERY_LIMIT: i64 = 2_000;

const SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS samples (
    ts           INTEGER NOT NULL,
    cpu_percent  REAL,
    mem_percent  REAL,
    net_rx_bps   REAL,
    net_tx_bps   REAL
);
CREATE INDEX IF NOT EXISTS idx_samples_ts ON samples(ts);
";

const INSERT: &str = "INSERT INTO samples (ts, cpu_percent, mem_percent, net_rx_bps, net_tx_bps) \
                      VALUES (?1, ?2, ?3, ?4, ?5)";

/// Una muestra del historial. Los `None` son métricas no disponibles en ese
/// instante (se guardan y se muestran honestamente, no como cero).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SampleRow {
    /// Marca de tiempo Unix en milisegundos.
    pub ts: u64,
    pub cpu_percent: Option<f64>,
    pub mem_percent: Option<f64>,
    pub net_rx_bps: Option<f64>,
    pub net_tx_bps: Option<f64>,
}

/// Base de datos del historial. Una conexión por tarea (el escritor es único;
/// las lecturas de tendencias abren la suya en solo lectura).
pub struct HistoryDb {
    conn: Connection,
}

/// Error de apertura: puede venir del sistema de archivos (creación del
/// directorio) o de SQLite; se usa un error boxed para conservar el mensaje
/// completo de ambos orígenes.
pub type OpenError = Box<dyn std::error::Error + Send + Sync>;

impl HistoryDb {
    /// Abre (creando si hace falta) la base con esquema e índices garantizados
    /// y WAL activado: el escritor y los lectores de tendencias no se bloquean
    /// entre sí.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Abre la base en **solo lectura** (consultas de tendencias). Falla si el
    /// archivo no existe o no tiene esquema: quien llame traduce el error a un
    /// estado honesto («sin historial»).
    pub fn open_read_only(path: &Path) -> Result<Self, OpenError> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { conn })
    }

    /// Inserta un lote de muestras en una sola transacción (barato y atómico).
    pub fn insert_samples(&mut self, rows: &[SampleRow]) -> rusqlite::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(INSERT)?;
            for r in rows {
                stmt.execute(params![
                    r.ts as i64,
                    r.cpu_percent,
                    r.mem_percent,
                    r.net_rx_bps,
                    r.net_tx_bps,
                ])?;
            }
        }
        tx.commit()
    }

    /// Muestras con `ts >= since_ms`, como máximo `limit` (las más recientes
    /// dentro de la ventana), en orden ascendente de tiempo.
    pub fn query_window(&self, since_ms: u64, limit: i64) -> rusqlite::Result<Vec<SampleRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, cpu_percent, mem_percent, net_rx_bps, net_tx_bps
             FROM samples WHERE ts >= ?1 ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![since_ms as i64, limit], |row| {
                Ok(SampleRow {
                    ts: row.get::<_, i64>(0)? as u64,
                    cpu_percent: row.get::<_, Option<f64>>(1)?,
                    mem_percent: row.get::<_, Option<f64>>(2)?,
                    net_rx_bps: row.get::<_, Option<f64>>(3)?,
                    net_tx_bps: row.get::<_, Option<f64>>(4)?,
                })
            })?
            .filter_map(Result::ok)
            .collect::<Vec<_>>();
        // La consulta trae las más recientes primero (tope duro); se devuelven
        // en orden ascendente para la UI.
        Ok(rows.into_iter().rev().collect())
    }

    /// Borra las muestras anteriores a `cutoff_ms` y devuelve cuántas filas
    /// eliminó (retención configurable).
    pub fn prune(&self, cutoff_ms: u64) -> rusqlite::Result<u64> {
        let deleted = self.conn.execute(
            "DELETE FROM samples WHERE ts < ?1",
            params![cutoff_ms as i64],
        )?;
        Ok(deleted as u64)
    }
}

/// Convierte filas de la base en el snapshot de tendencias que consume la UI.
/// Con filas, el estado es `Available` (aunque las series estén parciales:
/// cada `None` es un hueco honesto).
pub fn to_trend_snapshot(rows: &[SampleRow]) -> TrendSnapshot {
    let map = |sel: fn(&SampleRow) -> Option<f64>| {
        rows.iter()
            .map(|r| TrendPoint {
                ts: r.ts,
                value: sel(r),
            })
            .collect::<Vec<_>>()
    };
    TrendSnapshot {
        status: MetricStatus::Available,
        cpu: map(|r| r.cpu_percent),
        memory: map(|r| r.mem_percent),
        net_rx: map(|r| r.net_rx_bps),
        net_tx: map(|r| r.net_tx_bps),
    }
}

/// Lee la ventana de tendencias desde la base de datos. Cualquier error
/// (archivo inexistente, sin esquema, bloqueo) se traduce al estado honesto
/// `TemporarilyUnavailable`: la UI nunca depende del historial.
pub fn fetch_trends(path: &Path, since_ms: u64) -> TrendSnapshot {
    let unavailable = || TrendSnapshot::unavailable(MetricStatus::TemporarilyUnavailable);
    let Ok(db) = HistoryDb::open_read_only(path) else {
        return unavailable();
    };
    match db.query_window(since_ms, QUERY_LIMIT) {
        Ok(rows) => to_trend_snapshot(&rows),
        Err(_) => unavailable(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// Base temporal única por test (los tests paralelos no colisionan).
    fn temp_db() -> (std::path::PathBuf, HistoryDb) {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sysscope-history-test-{}-{n}.db",
            std::process::id()
        ));
        // Limpia restos de ejecuciones anteriores.
        let _ = std::fs::remove_file(&path);
        let db = HistoryDb::open(&path).expect("debe crear la base temporal");
        (path, db)
    }

    fn row(ts: u64, cpu: Option<f64>) -> SampleRow {
        SampleRow {
            ts,
            cpu_percent: cpu,
            mem_percent: Some(42.0),
            net_rx_bps: Some(1024.0),
            net_tx_bps: None,
        }
    }

    #[test]
    fn abrir_dos_veces_es_idempotente() {
        let (path, mut db) = temp_db();
        db.insert_samples(&[row(1, Some(10.0))]).unwrap();
        drop(db);
        // Reabrir: el esquema `IF NOT EXISTS` no duplica ni borra datos.
        let db2 = HistoryDb::open(&path).unwrap();
        let rows = db2.query_window(0, 100).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cpu_percent, Some(10.0));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn lote_con_null_y_orden_ascending() {
        let (path, mut db) = temp_db();
        let rows = vec![
            row(300, Some(30.0)),
            row(100, None), // métrica no disponible: NULL honesto
            row(200, Some(20.0)),
        ];
        db.insert_samples(&rows).unwrap();
        let got = db.query_window(0, 100).unwrap();
        assert_eq!(got.len(), 3);
        // Ascendente por ts.
        assert_eq!(got[0].ts, 100);
        assert_eq!(got[2].ts, 300);
        assert_eq!(got[0].cpu_percent, None);
        assert_eq!(got[1].cpu_percent, Some(20.0));
        assert_eq!(got[0].net_tx_bps, None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn la_ventana_acota_por_tiempo_y_limite() {
        let (path, mut db) = temp_db();
        let rows: Vec<SampleRow> = (0..10).map(|i| row(i * 100, Some(i as f64))).collect();
        db.insert_samples(&rows).unwrap();
        // Ventana desde ts=500: solo 5 filas (500..900).
        assert_eq!(db.query_window(500, 100).unwrap().len(), 5);
        // Límite duro: las 3 más recientes, en orden ascendente.
        let got = db.query_window(0, 3).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].ts, 700);
        assert_eq!(got[2].ts, 900);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prune_borra_lo_antiguo_y_cuenta_filas() {
        let (path, mut db) = temp_db();
        let rows: Vec<SampleRow> = (0..10).map(|i| row(i * 100, Some(1.0))).collect();
        db.insert_samples(&rows).unwrap();
        // Cutoff en ts=500: borra 0..400 (5 filas).
        assert_eq!(db.prune(500).unwrap(), 5);
        assert_eq!(db.query_window(0, 100).unwrap().len(), 5);
        // Podar otra vez sin novedades: 0 filas.
        assert_eq!(db.prune(500).unwrap(), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn lectura_solo_lectura_rechaza_escritura() {
        let (path, mut db) = temp_db();
        db.insert_samples(&[row(1, Some(5.0))]).unwrap();
        drop(db);
        let mut ro = HistoryDb::open_read_only(&path).unwrap();
        assert_eq!(ro.query_window(0, 10).unwrap().len(), 1);
        // Escribir por la conexión de solo lectura debe fallar (honesto).
        assert!(ro.insert_samples(&[row(2, Some(6.0))]).is_err());
        // Y una base inexistente en solo lectura también falla (sin pánico).
        assert!(HistoryDb::open_read_only(Path::new("/nonexistent/x.db")).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn to_trend_snapshot_conserva_los_huecos() {
        let rows = vec![row(100, None), row(200, Some(55.0))];
        let snap = to_trend_snapshot(&rows);
        assert!(snap.status.is_available());
        assert_eq!(snap.cpu.len(), 2);
        assert_eq!(snap.cpu[0].value, None);
        assert_eq!(snap.cpu[1].value, Some(55.0));
        assert_eq!(snap.sample_count(), 1); // solo los puntos con dato
        assert_eq!(snap.memory.len(), 2);
        assert_eq!(snap.net_tx[0].value, None);
    }
}

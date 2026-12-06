//! `sysscope-analytics`: motor de alertas e historial persistente (Etapa 7).
//!
//! Tres piezas:
//!
//! - [`alerts`]: motor de umbrales con **histéresis** sobre el snapshot
//!   compuesto (CPU, memoria, swap, discos por montaje y temperatura/VRAM de
//!   GPU). Lógica pura salvo su estado interno de histéresis: una alerta se
//!   dispara al cruzar el umbral y solo se resuelve cuando el valor cae por
//!   debajo del umbral menos la banda de histéresis, de modo que un valor
//!   oscilando alrededor del umbral no parpadea.
//! - [`history`]: base de datos SQLite del historial (muestras de CPU, RAM y
//!   red con retención configurable) y lectura de ventanas para tendencias.
//! - [`writer`]: tarea que consume muestras del bucle principal, las agrupa
//!   en transacciones y poda lo más antiguo según la retención.
//!
//! La detección de anomalías (crecimiento, estacionalidad) queda fuera del
//! alcance de la v1.0: el motor de umbrales cubre las alertas del contrato.

pub mod alerts;
pub mod history;
pub mod writer;

pub use alerts::AlertEngine;
pub use history::{fetch_trends, to_trend_snapshot, HistoryDb, SampleRow, TREND_WINDOW_MS};
pub use writer::spawn_writer;

//! `sysscope-core`: modelos normalizados de métricas, eventos, estado y configuración.
//!
//! Este crate no depende de la terminal ni del runtime asíncrono. Define el
//! contrato de datos común que producen los recolectores y consume la interfaz.

pub mod config;
pub mod errors;
pub mod events;
pub mod models;
pub mod state;

pub use errors::Result;

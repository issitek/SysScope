//! `sysscope-ui`: dashboard de terminal de SysScope (Ratatui).
//!
//! La interfaz nunca lee hardware directamente: consume los [`SystemSnapshot`]
//! que preparan los recolectores y los presenta en seis pantallas navegables.
//!
//! [`SystemSnapshot`]: sysscope_core::models::SystemSnapshot

pub mod app;
pub mod components;
pub mod input;
pub mod layout;
pub mod screens;
pub mod themes;

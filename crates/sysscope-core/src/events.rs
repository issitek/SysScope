//! Sistema de eventos.
//!
//! El núcleo de la aplicación se comunica mediante [`AppEvent`]: ticks
//! periódicos, entrada de teclado, redimensionado de la terminal y actualizaciones
//! de datos provenientes de los recolectores. La interfaz consume estos eventos;
//! los recolectores producen [`DataUpdate`]s.

use crate::models::{
    AiGpuLink, CpuSnapshot, DirectoryAnalysis, DiskSnapshot, GpuSnapshot, MemorySnapshot,
    NetworkSnapshot, PowerSnapshot, ProcessSnapshot, TrendSnapshot,
};

/// Tecla del teclado abstraída de la librería de terminal.
///
/// La capa de UI mapea los eventos de `crossterm` a esta enumeración, lo que
/// mantiene el núcleo independiente de la implementación de la terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Alt(char),
    F(u8),
    Tab,
    BackTab,
    Esc,
    Enter,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Backspace,
    Other,
}

impl Key {
    /// `true` si la tecla solicita salir de la aplicación.
    pub fn is_quit(&self) -> bool {
        matches!(*self, Key::Char('q') | Key::Char('Q') | Key::Ctrl('c'))
    }

    /// Índice de pantalla (0-based) si la tecla selecciona una de las 6
    /// pantallas principales. Acepta los dígitos `1`–`6` y las teclas de
    /// función `F1`–`F6`.
    pub fn screen_index(&self) -> Option<usize> {
        match *self {
            Key::Char(c) if ('1'..='6').contains(&c) => Some(c as usize - '1' as usize),
            Key::F(n) if (1..=6).contains(&n) => Some((n - 1) as usize),
            _ => None,
        }
    }
}

/// Actualización de datos producida por una familia de recolectores.
#[derive(Debug, Clone)]
pub enum DataUpdate {
    Cpu(CpuSnapshot),
    Memory(MemorySnapshot),
    Processes(ProcessSnapshot),
    Disks(DiskSnapshot),
    Network(NetworkSnapshot),
    Gpus(GpuSnapshot),
    /// Consumo eléctrico medido (CPU/memoria/SSD por sensor; las GPUs las
    /// aporta su propio recolector al ensamblar el snapshot). Milestone 0.11.
    Power(PowerSnapshot),
    /// Resultado de un análisis de directorios bajo demanda (Etapa 3).
    Analysis(DirectoryAnalysis),
    /// Asociación proceso↔GPU: descriptores abiertos de las cargas de IA
    /// detectadas (Etapa 6), escaneados fuera del bucle asíncrono.
    AiLinks(Vec<AiGpuLink>),
    /// Tendencias leídas del historial persistente SQLite (Etapa 7).
    Trends(TrendSnapshot),
}

/// Evento de la aplicación consumido por el bucle de eventos principal.
#[derive(Debug)]
pub enum AppEvent {
    /// Tick de refresco periódico.
    Tick,
    /// Entrada de teclado.
    Key(Key),
    /// Redimensionado de la terminal.
    Resize,
    /// Actualización de datos de un recolector.
    Data(DataUpdate),
}

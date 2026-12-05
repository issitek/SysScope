//! Layouts reutilizables: chrome del dashboard (encabezado/cuerpo/pie) y
//! partición de paneles.

use ratatui::layout::{Constraint, Layout, Rect};

/// Chrome del dashboard: encabezado de 1 línea, cuerpo y pie de 1 línea.
#[derive(Debug, Clone, Copy)]
pub struct Chrome {
    pub header: Rect,
    pub body: Rect,
    pub footer: Rect,
}

/// Calcula el layout del chrome para un `area` de terminal.
pub fn chrome(area: Rect) -> Chrome {
    let areas = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .split(area);
    Chrome {
        header: areas[0],
        body: areas[1],
        footer: areas[2],
    }
}

/// Particiona `area` verticalmente según proporciones (porcentajes).
///
/// Los valores de `ratios` son relativos; la suma ideal es 100.
pub fn split_vertical(area: Rect, ratios: &[u8]) -> Vec<Rect> {
    split(area, ratios, false)
}

/// Particiona `area` horizontalmente según proporciones (porcentajes).
pub fn split_horizontal(area: Rect, ratios: &[u8]) -> Vec<Rect> {
    split(area, ratios, true)
}

fn split(area: Rect, ratios: &[u8], horizontal: bool) -> Vec<Rect> {
    if ratios.is_empty() {
        return Vec::new();
    }
    let constraints: Vec<Constraint> = ratios
        .iter()
        .map(|&r| Constraint::Percentage(r.min(100) as u16))
        .collect();
    let layout = if horizontal {
        Layout::horizontal(constraints)
    } else {
        Layout::vertical(constraints)
    };
    layout.split(area).to_vec()
}

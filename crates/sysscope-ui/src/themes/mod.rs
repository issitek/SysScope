//! Tema visual del dashboard de SysScope.

use ratatui::style::{Color, Modifier, Style};

/// Paleta de colores utilizada en todo el dashboard.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Texto principal.
    pub fg: Color,
    /// Texto secundario / atenuado.
    pub dim: Color,
    /// Borde de paneles sin foco.
    pub border: Color,
    /// Borde del panel con foco.
    pub border_focus: Color,
    /// Color de acento (títulos, sparklines).
    pub accent: Color,
    /// Verde para uso normal.
    pub ok: Color,
    /// Amarillo para uso elevado.
    pub warning: Color,
    /// Rojo para uso crítico.
    pub critical: Color,
    /// Fondo de la fila seleccionada (lista de procesos).
    pub selection: Color,
}

/// Tema oscuro (el único en el Milestone 0.1).
pub const DARK: Theme = Theme {
    fg: Color::White,
    dim: Color::DarkGray,
    border: Color::DarkGray,
    border_focus: Color::Cyan,
    accent: Color::Cyan,
    ok: Color::Green,
    warning: Color::Yellow,
    critical: Color::Red,
    selection: Color::DarkGray,
};

/// Devuelve el tema por nombre. Actualmente solo existe `"dark"`; cualquier
/// otro valor recurre al tema oscuro para no romper arranques.
pub fn theme_from_name(name: &str) -> Theme {
    let _ = name; // Reservado para futuros temas ("light", etc.).
    DARK
}

impl Theme {
    /// Color según el porcentaje de uso (umbrales 60 % / 85 %).
    pub fn usage_color(&self, percent: f32) -> Color {
        if percent >= 85.0 {
            self.critical
        } else if percent >= 60.0 {
            self.warning
        } else {
            self.ok
        }
    }

    /// Estilo del borde de un panel, resaltándolo si tiene el foco.
    pub fn border_style(&self, focused: bool) -> Style {
        Style::default().fg(if focused {
            self.border_focus
        } else {
            self.border
        })
    }

    /// Estilo de los títulos de panel.
    pub fn title_style(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }
}

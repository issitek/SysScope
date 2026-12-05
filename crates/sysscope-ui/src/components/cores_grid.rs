//! Rejilla de barras verticales: una por núcleo lógico.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::CoreUsage;

/// Dibuja la rejilla de uso por núcleo dentro de `area`.
///
/// Cada núcleo es una barra vertical de 1 carácter de ancho más 1 espacio de
/// separación. Las barras se disponen en filas que caben en el ancho disponible;
/// si hay más núcleos que caben en una fila, se crean filas adicionales.
pub fn draw_cores_grid(frame: &mut Frame, area: Rect, cores: &[CoreUsage], theme: &Theme) {
    if area.width < 2 || area.height == 0 || cores.is_empty() {
        return;
    }
    let cols = (area.width / 2) as usize;
    let bar_rows = cores.len().div_ceil(cols);
    let bar_height = ((area.height / (bar_rows as u16)).max(1)) as usize;

    let mut lines: Vec<Line> = Vec::new();
    for row_cores in cores.chunks(cols) {
        for level in 0..bar_height {
            let mut spans: Vec<Span> = Vec::with_capacity(row_cores.len() * 2);
            for core in row_cores {
                let filled = filled_height(core.usage, bar_height);
                let is_filled = level >= bar_height.saturating_sub(filled);
                let (ch, color) = if is_filled {
                    ('█', theme.usage_color(core.usage))
                } else {
                    ('░', theme.dim)
                };
                spans.push(Span::styled(ch.to_string(), Style::default().fg(color)));
                spans.push(Span::raw(" "));
            }
            lines.push(Line::from(spans));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// Altura (en celdas) que corresponde llenar para un porcentaje dado.
fn filled_height(percent: f32, bar_height: usize) -> usize {
    let h = (percent.clamp(0.0, 100.0) / 100.0 * bar_height as f32).round() as usize;
    h.min(bar_height)
}

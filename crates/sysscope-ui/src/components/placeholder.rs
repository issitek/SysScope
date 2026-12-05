//! Panel de marcador de posición para módulos aún no implementados.

use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::components::panel_block;
use crate::themes::Theme;

/// Dibuja un panel de marcador de posición que indica que un módulo se
/// implementará en cierta etapa de la hoja de ruta.
pub fn render_placeholder(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    stage: u8,
    theme: &Theme,
    focused: bool,
) {
    let block = panel_block(title, theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Centea verticalmente un pequeño bloque de texto.
    let text_height = 3u16;
    let y = inner.y + inner.height.saturating_sub(text_height) / 2;
    let text_area = Rect::new(inner.x, y, inner.width, text_height.min(inner.height));

    let paragraph = Paragraph::new(vec![
        Line::from(vec![Span::styled(
            "En desarrollo",
            Style::default()
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )]),
        Line::from(""),
        Line::from(vec![Span::styled(
            format!("Este módulo se implementa en la Etapa {}.", stage),
            Style::default().fg(theme.dim),
        )]),
    ])
    .alignment(Alignment::Center);
    frame.render_widget(paragraph, text_area);
}

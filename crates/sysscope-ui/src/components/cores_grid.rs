//! Rejilla fija por núcleo: cada núcleo ocupa un hueco permanente —su
//! número y una barra horizontal con su uso— que NO se mueve entre ticks.
//!
//! Estabilidad antes que ranking: un número fijo permite seguir un núcleo
//! sin cazarlo; la barra muestra su porcentaje (relleno = uso, color =
//! degradado por valor: en reposo tenue, activo esmeralda→ámbar→rojo).
//! Cuando el ancho no da para todos, se recorta con un tenue «+N más»
//! (el recorte nunca es silencioso).

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::CoreUsage;

/// Dibuja la rejilla fija de núcleos dentro de `area`.
///
/// Cada núcleo es `NN` (su número, tenue) seguido de una barra de
/// `bar_w` celdas: llenas con el color del degradado de su uso, vacías
/// tenues. La posición es estable: el núcleo `i` ocupa siempre el mismo
/// hueco (fila `i / per_row`, columna `i % per_row`).
pub fn draw_cores_grid(frame: &mut Frame, area: Rect, cores: &[CoreUsage], theme: &Theme) {
    if area.height == 0 || cores.is_empty() {
        return;
    }
    let rows = area.height as usize;
    let width = area.width as usize;

    // Dígitos del número (mínimo 2; crece si hay más de 99 núcleos).
    let max_id = cores.iter().map(|c| c.id).max().unwrap_or(0);
    let id_w = ((max_id as f64).log10().floor() as usize + 1).max(2);

    // Núcleos por fila: los mínimos que caben todos; si el ancho no da ni
    // para una barra de 1 celda, se reducen y el resto se anuncia.
    let per_row = cores
        .len()
        .div_ceil(rows)
        .min((width / (id_w + 1)).max(1))
        .max(1);
    let slot = width / per_row;
    if slot < id_w + 1 {
        return;
    }
    let bar_w = slot - id_w;

    let capacity = per_row * rows;
    let total = cores.len();
    let truncated = total > capacity;
    let visible = if truncated { capacity } else { total };

    let mut lines: Vec<Line> = Vec::with_capacity(rows.min(visible));
    for chunk in cores[..visible].chunks(per_row) {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(chunk.len() * 2);
        for core in chunk {
            let usage = core.usage.clamp(0.0, 100.0);
            let filled = ((usage / 100.0) * bar_w as f32).round() as usize;
            // El número va tenue y fijo: la barra carga la señal de color,
            // así lo activo destaca sin que todo brille.
            spans.push(Span::styled(
                format!("{:0>width$}", core.id, width = id_w),
                Style::default().fg(theme.dim),
            ));
            if filled > 0 {
                spans.push(Span::styled(
                    "█".repeat(filled),
                    Style::default().fg(theme.usage_color(usage)),
                ));
            }
            if filled < bar_w {
                spans.push(Span::styled(
                    "░".repeat(bar_w - filled),
                    Style::default().fg(theme.faint),
                ));
            }
        }
        lines.push(Line::from(spans));
    }

    if truncated {
        // El indicador viaja al final de la última fila; si no cupiera,
        // el Paragraph lo recorta (el recorte se anuncia, no se oculta).
        if let Some(last) = lines.last_mut() {
            last.spans.push(Span::styled(
                format!(" +{} más", total - visible),
                Style::default().fg(theme.dim),
            ));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

//! Detalle por núcleo: lista numerada ordenada por uso descendente.
//!
//! Cada entrada indica de forma explícita qué núcleo es y cuánto ocupa
//! (`05: 87%`): solo con color no se puede identificar un núcleo ni leer
//! su valor exacto. Los núcleos en reposo se pintan tenues y los activos
//! con el degradado de uso —si todo brillara, nada destacaría—. Cuando no
//! caben todos, se muestran los de mayor uso y el resto se anuncia con un
//! tenue `+N más`: el recorte nunca es silencioso.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::CoreUsage;

/// Dibuja el detalle por núcleo dentro de `area`.
///
/// Las entradas tienen ancho fijo (`NN: XXX%`: número de núcleo y
/// porcentaje entero) y se ordenan por uso descendente, llenando cada fila
/// hasta el ancho disponible.
pub fn draw_cores_list(frame: &mut Frame, area: Rect, cores: &[CoreUsage], theme: &Theme) {
    if area.height == 0 || cores.is_empty() {
        return;
    }

    // Orden por uso descendente; estable: a igual uso se conserva el
    // orden de núcleos (id).
    let mut sorted: Vec<&CoreUsage> = cores.iter().collect();
    sorted.sort_by(|a, b| b.usage.total_cmp(&a.usage));

    // Ancho de entrada: id (mínimo 2 dígitos, crece si hay >99 núcleos)
    // + ":" + espacio + porcentaje de 3 dígitos + "%".
    let max_id = sorted.iter().map(|c| c.id).max().unwrap_or(0);
    let id_w = ((max_id as f64).log10().floor() as usize + 1).max(2);
    let entry_w = id_w + 6;
    let slot_w = entry_w + 1; // + separador entre entradas
    if (area.width as usize) < entry_w {
        return; // no cabe ni una entrada completa
    }
    let per_row = ((area.width as usize + 1) / slot_w).max(1);
    let capacity = per_row * area.height as usize;

    let total = sorted.len();
    let truncated = total > capacity;
    // Si hay recorte, se cede un hueco al indicador "+N más".
    let visible = if truncated { capacity - 1 } else { total };

    let mut items: Vec<Span<'static>> = Vec::with_capacity(visible + 1);
    for core in sorted.iter().take(visible) {
        let usage = core.usage.clamp(0.0, 100.0);
        let text = format!("{:0>width$}: {:>3.0}%", core.id, usage, width = id_w);
        // En reposo (<1 %), tenue: lo activo destaca sin que todo brille.
        let color = if usage < 1.0 {
            theme.dim
        } else {
            theme.usage_color(usage)
        };
        items.push(Span::styled(text, Style::default().fg(color)));
    }
    if truncated {
        items.push(Span::styled(
            format!("+{} más", total - visible),
            Style::default().fg(theme.dim),
        ));
    }

    let mut lines: Vec<Line> = Vec::new();
    for chunk in items.chunks(per_row) {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(chunk.len() * 2 - 1);
        for (i, span) in chunk.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw(" "));
            }
            spans.push(span.clone());
        }
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

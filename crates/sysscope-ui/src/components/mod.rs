//! Componentes visuales reutilizables y helpers de panel.

pub mod cores_grid;
pub mod gauge;
pub mod placeholder;
pub mod sparkline;

use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::symbols::border::ROUNDED;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::{GpuVendor, MetricStatus};

pub use cores_grid::draw_cores_grid;
pub use gauge::draw_gauge;
pub use placeholder::render_placeholder;
pub use sparkline::sparkline_string;

/// Crea un panel con borde redondeado y título (estilo btop). Resalta el
/// borde si tiene el foco.
pub fn panel_block(title: &str, theme: &Theme, focused: bool) -> Block<'static> {
    Block::bordered()
        .border_set(ROUNDED)
        .title(format!(" {} ", title))
        .border_style(theme.border_style(focused))
}

/// Dibuja un mensaje dentro del área de contenido de un panel, según el estado
/// de la métrica. No hace nada si el estado es [`MetricStatus::Available`].
pub fn render_status_message(frame: &mut Frame, area: Rect, status: &MetricStatus, theme: &Theme) {
    let (text, color) = match status {
        MetricStatus::Available => return,
        MetricStatus::Unsupported => ("No disponible en esta versión.".to_string(), theme.dim),
        MetricStatus::PermissionDenied => (
            "Permiso denegado para leer esta métrica.".to_string(),
            theme.warning,
        ),
        MetricStatus::TemporarilyUnavailable => {
            ("Esperando datos del recolector…".to_string(), theme.dim)
        }
        MetricStatus::Error(msg) => (format!("Error de recolección: {msg}"), theme.critical),
    };
    let paragraph = Paragraph::new(Line::from(vec![Span::styled(
        text,
        Style::default().fg(color),
    )]))
    .alignment(Alignment::Center);
    frame.render_widget(paragraph, area);
}

/// Formatea bytes en una forma legible (unidades binarias: KiB, MiB, GiB, TiB).
pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} {}", UNITS[0]);
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{:.1} {}", value, UNITS[unit])
}

/// Formatea bytes de forma compacta para tablas (1.2G, 340M, 512K, 999B).
pub fn fmt_bytes_compact(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    if bytes < 1024 {
        return format!("{bytes}B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{:.1}{}", value, UNITS[unit])
}

/// Formatea una tasa de bytes por segundo de forma compacta (1.2M/s).
/// Las tasas menores de 1 B/s se muestran como `0`.
pub fn fmt_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec < 1.0 {
        return "0".to_string();
    }
    format!("{}/s", fmt_bytes_compact(bytes_per_sec as u64))
}

/// Ajusta `text` a exactamente `width` caracteres: sustituye los caracteres
/// de control por espacios (romperían la fila), trunca con `…` si es más
/// largo y rellena con espacios para alinear a la izquierda o derecha.
pub fn fit(text: &str, width: usize, right: bool) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let count = clean.chars().count();
    let mut s: String = if count > width {
        if width == 0 {
            return String::new();
        }
        let mut truncated: String = clean.chars().take(width - 1).collect();
        truncated.push('…');
        truncated
    } else {
        clean
    };
    let pad = width.saturating_sub(s.chars().count());
    if right {
        let mut out = String::with_capacity(width);
        for _ in 0..pad {
            out.push(' ');
        }
        out.push_str(&s);
        out
    } else {
        for _ in 0..pad {
            s.push(' ');
        }
        s
    }
}

/// Barra de uso de caracteres (`█` lleno, `░` vacío) para porcentajes 0–100.
///
/// `width` es el ancho total en caracteres; se redondea al porcentaje real.
pub fn usage_bar(percent: f32, width: usize) -> String {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f32).round() as usize;
    let mut bar = String::with_capacity(width);
    for i in 0..width {
        bar.push(if i < filled { '█' } else { '░' });
    }
    bar
}

/// Etiqueta estable del fabricante de GPU para filas y desgloses.
pub fn gpu_vendor_label(vendor: GpuVendor) -> &'static str {
    match vendor {
        GpuVendor::Nvidia => "NVIDIA",
        GpuVendor::Amd => "AMD",
        GpuVendor::Intel => "Intel",
        GpuVendor::Unknown => "—",
    }
}

/// Formatea un uptime en segundos como texto compacto con dos unidades:
/// `12d 3h`, `3h 12m`, `12m 5s` o `45s`.
pub fn fmt_uptime(seconds: u64) -> String {
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

/// Barra de uso con color por umbral (estilo btop): la parte llena usa
/// [`Theme::usage_color`] y la vacía se atenúa. Devuelve *spans* listos para
/// componer una `Line` (una cadena no puede llevar dos colores).
pub fn usage_bar_spans(percent: f32, width: usize, theme: &Theme) -> Vec<Span<'static>> {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f32).round() as usize;
    let mut spans = Vec::with_capacity(2);
    if filled > 0 {
        spans.push(Span::styled(
            "█".repeat(filled),
            Style::default().fg(theme.usage_color(percent)),
        ));
    }
    if filled < width {
        spans.push(Span::styled(
            "░".repeat(width - filled),
            Style::default().fg(theme.dim),
        ));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn gpu_vendor_label_estable() {
        assert_eq!(gpu_vendor_label(GpuVendor::Nvidia), "NVIDIA");
        assert_eq!(gpu_vendor_label(GpuVendor::Amd), "AMD");
        assert_eq!(gpu_vendor_label(GpuVendor::Intel), "Intel");
        assert_eq!(gpu_vendor_label(GpuVendor::Unknown), "—");
    }

    #[test]
    fn fit_ajusta_trunca_y_sanea() {
        // Rellena a la izquierda/derecha exactamente al ancho.
        assert_eq!(fit("ab", 5, false), "ab   ");
        assert_eq!(fit("ab", 5, true), "   ab");
        // Trunca con ellipsis cuando excede el ancho.
        assert_eq!(fit("abcdef", 4, false), "abc…");
        // Los caracteres de control no rompen la fila (5 chars = ancho exacto).
        assert_eq!(fit("a\nb\tc", 5, false), "a b c");
        // Ancho cero: siempre vacío.
        assert_eq!(fit("algo", 0, false), "");
    }

    #[test]
    fn usage_bar_dibuja_bloques_proporcionales() {
        assert_eq!(usage_bar(0.0, 10), "░░░░░░░░░░");
        assert_eq!(usage_bar(100.0, 10), "██████████");
        assert_eq!(usage_bar(50.0, 10), "█████░░░░░");
        // Fuera de rango: se acota, nunca paniquea.
        assert_eq!(usage_bar(-5.0, 4), "░░░░");
        assert_eq!(usage_bar(140.0, 4), "████");
        // Redondeo al bloque más cercano.
        assert_eq!(usage_bar(45.0, 10), "█████░░░░░");
    }

    #[test]
    fn fmt_uptime_usa_dos_unidades_compactas() {
        assert_eq!(fmt_uptime(0), "0s");
        assert_eq!(fmt_uptime(45), "45s");
        assert_eq!(fmt_uptime(65), "1m 5s");
        assert_eq!(fmt_uptime(3600), "1h 0m");
        assert_eq!(fmt_uptime(3 * 3600 + 12 * 60), "3h 12m");
        assert_eq!(fmt_uptime(86400), "1d 0h");
        assert_eq!(fmt_uptime(12 * 86400 + 3 * 3600), "12d 3h");
    }

    #[test]
    fn usage_bar_spans_colorea_por_umbral() {
        let theme = crate::themes::DARK;
        // 50 % de 10: lleno verde + vacío atenuado.
        let spans = usage_bar_spans(50.0, 10, &theme);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].content, "█████");
        assert_eq!(spans[0].style.fg, Some(Color::Green));
        assert_eq!(spans[1].content, "░░░░░");
        assert_eq!(spans[1].style.fg, Some(Color::DarkGray));
        // 0 %: solo vacío (un span).
        let spans = usage_bar_spans(0.0, 4, &theme);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].content, "░░░░");
        // 100 %: solo lleno (un span), color crítico ≥ 85.
        let spans = usage_bar_spans(90.0, 4, &theme);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].content, "████");
        assert_eq!(spans[0].style.fg, Some(Color::Red));
        // Ancho cero: sin spans, sin pánico.
        assert!(usage_bar_spans(50.0, 0, &theme).is_empty());
    }
}

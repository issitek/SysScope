//! Componentes visuales reutilizables y helpers de panel.

pub mod cores_grid;
pub mod gauge;
pub mod placeholder;
pub mod sparkline;

use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::{GpuVendor, MetricStatus};

pub use cores_grid::draw_cores_grid;
pub use gauge::draw_gauge;
pub use placeholder::render_placeholder;
pub use sparkline::sparkline_string;

/// Crea un panel con borde y título. Resalta el borde si tiene el foco.
pub fn panel_block(title: &str, theme: &Theme, focused: bool) -> Block<'static> {
    Block::bordered()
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

#[cfg(test)]
mod tests {
    use super::*;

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
}

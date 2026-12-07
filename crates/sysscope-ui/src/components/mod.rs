//! Componentes visuales reutilizables y helpers de panel.

pub mod cores_grid;
pub mod graph;
pub mod placeholder;
pub mod ring;
pub mod sparkline;
pub mod treemap;

use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::border::ROUNDED;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::themes::Theme;
use sysscope_core::models::{GpuVendor, MetricStatus};

pub use cores_grid::draw_cores_grid;
pub use graph::{auto_scale, render_series, GraphStyle};
pub use placeholder::render_placeholder;
pub use ring::{ring_chars, ring_pattern};
pub use sparkline::sparkline_string;
pub use treemap::{label_fits, treemap, TreeMapItem};

/// Texto canónico para una métrica no disponible: «N/A» en gris, nunca un
/// «0» engañoso (detalle de producto profesional).
pub const NA: &str = "N/A";

/// Crea un panel con borde redondeado y título. El panel con foco destaca
/// con el cian de identidad (borde + título en negrita); en reposo el título
/// queda gris discreto: si todo brillara, nada destacarían.
pub fn panel_block(title: &str, theme: &Theme, focused: bool) -> Block<'static> {
    let title_style = if focused {
        theme.title_style()
    } else {
        theme.title_style_idle()
    };
    Block::bordered()
        .border_set(ROUNDED)
        .title(Span::styled(format!(" {title} "), title_style))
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

/// Etiqueta estable del fabricante de GPU para filas y desgloses.
pub fn gpu_vendor_label(vendor: GpuVendor) -> &'static str {
    match vendor {
        GpuVendor::Nvidia => "NVIDIA",
        GpuVendor::Amd => "AMD",
        GpuVendor::Intel => "Intel",
        GpuVendor::Unknown => NA,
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

/// Formatea potencia eléctrica: watts con 1 decimal; a partir de 1000 W
/// cambia a kilowatts con 2 decimales (`1.23 kW`).
pub fn fmt_watts(watts: f32) -> String {
    if watts >= 1000.0 {
        format!("{:.2} kW", watts / 1000.0)
    } else {
        format!("{:.1} W", watts)
    }
}

/// Barra de uso con **degradado por celda** (identidad visual SysScope):
/// cada carácter lleno toma el color de la rampa que le corresponde en la
/// escala (verde → esmeralda → amarillo → ámbar → rojo), de modo que el
/// extremo derecho de la barra siempre marks el 100 %. La parte vacía se
/// dibuja tenue. Devuelve *spans* listos para componer una `Line`.
pub fn usage_bar_spans(percent: f32, width: usize, theme: &Theme) -> Vec<Span<'static>> {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f32).round() as usize;
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(width.min(64));
    for i in 0..filled {
        let cell_pct = ((i + 1) as f32 / width.max(1) as f32) * 100.0;
        spans.push(Span::styled(
            "█",
            Style::default().fg(theme.usage_gradient(cell_pct)),
        ));
    }
    if filled < width {
        spans.push(Span::styled(
            "░".repeat(width - filled),
            Style::default().fg(theme.faint),
        ));
    }
    spans
}

/// Barra de uso con degradado por celda y etiqueta centrada en negrita
/// (blanco, sin fondo) encima del trazo. Sustituye al `Gauge` de ratatui
/// (un solo color) por el indicador cuantitativo de la identidad visual.
pub fn draw_usage_bar(frame: &mut Frame, area: Rect, percent: f32, label: String, theme: &Theme) {
    let bar = usage_bar_spans(percent, area.width as usize, theme);
    frame.render_widget(Paragraph::new(Line::from(bar)), area);
    let label_style = Style::default().fg(theme.fg).add_modifier(Modifier::BOLD);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(label, label_style))).alignment(Alignment::Center),
        area,
    );
}

/// Dibuja la línea base tenue (─) que cierra visualmente un gráfico temporal:
/// toda gráfica necesita una base y una escala identificable para no ser
/// engañosa.
pub fn render_baseline(frame: &mut Frame, area: Rect, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(area.width as usize),
            Style::default().fg(theme.faint),
        ))),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_vendor_label_estable() {
        assert_eq!(gpu_vendor_label(GpuVendor::Nvidia), "NVIDIA");
        assert_eq!(gpu_vendor_label(GpuVendor::Amd), "AMD");
        assert_eq!(gpu_vendor_label(GpuVendor::Intel), "Intel");
        assert_eq!(gpu_vendor_label(GpuVendor::Unknown), "N/A");
    }

    #[test]
    fn fmt_watts_cambia_a_kilowatts() {
        assert_eq!(fmt_watts(45.25), "45.2 W"); // redondeo par (round-half-to-even)
        assert_eq!(fmt_watts(165.0), "165.0 W");
        assert_eq!(fmt_watts(1234.5), "1.23 kW");
        assert_eq!(fmt_watts(0.0), "0.0 W");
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
    fn usage_bar_spans_lleva_degradado_por_celda() {
        let theme = crate::themes::DARK;
        // 50 % de 10: cinco celdas llenas con el color de su posición en la
        // rampa + un span vacío tenue.
        let spans = usage_bar_spans(50.0, 10, &theme);
        let filled: Vec<&Span> = spans.iter().filter(|s| s.content.contains('█')).collect();
        assert_eq!(filled.len(), 5);
        assert_eq!(filled[0].style.fg, Some(theme.usage_gradient(10.0)));
        assert_eq!(filled[4].style.fg, Some(theme.usage_gradient(50.0)));
        // El degradado distingue celdas: el color de la 1ª ≠ el de la 5ª.
        assert_ne!(filled[0].style.fg, filled[4].style.fg);
        let empty: Vec<&Span> = spans.iter().filter(|s| s.content.contains('░')).collect();
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].content, "░░░░░");
        assert_eq!(empty[0].style.fg, Some(theme.faint));
        // 0 %: solo vacío tenue (un span).
        let spans = usage_bar_spans(0.0, 4, &theme);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].style.fg, Some(theme.faint));
        // 100 %: sin parte vacía.
        let spans = usage_bar_spans(100.0, 4, &theme);
        assert!(spans.iter().all(|s| !s.content.contains('░')));
        // Ancho cero: sin spans, sin pánico.
        assert!(usage_bar_spans(50.0, 0, &theme).is_empty());
        // La variante mono también degrada (en grises).
        let mono = crate::themes::MONO;
        let spans = usage_bar_spans(60.0, 6, &mono);
        let filled: Vec<&Span> = spans.iter().filter(|s| s.content.contains('█')).collect();
        assert_eq!(filled.len(), 4); // round(0.6·6) = 4
    }
}

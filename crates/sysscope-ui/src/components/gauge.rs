//! Gauge horizontal para porcentajes de uso.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Gauge;
use ratatui::Frame;

use crate::themes::Theme;

/// Dibuja un [`Gauge`] de uso (0–100) con una etiqueta.
///
/// El color del relleno depende del umbral (ver [`Theme::usage_color`]).
pub fn draw_gauge(frame: &mut Frame, area: Rect, percent: f32, label: String, theme: &Theme) {
    let gauge = Gauge::default()
        .ratio((percent.clamp(0.0, 100.0) / 100.0) as f64)
        .label(label)
        .gauge_style(Style::default().fg(theme.usage_color(percent)));
    frame.render_widget(gauge, area);
}

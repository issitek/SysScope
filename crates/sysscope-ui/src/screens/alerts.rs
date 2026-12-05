//! Alerts & History — marcador de posición (Etapa 7).
//!
//! La pantalla real mostrará la bandeja de alertas (condiciones, umbrales,
//! histéresis), tendencias y el historial persistente en SQLite con retención
//! configurable.

use ratatui::layout::Rect;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::render_placeholder;

pub fn render(frame: &mut Frame, area: Rect, _snapshot: &SystemSnapshot, app: &App) {
    render_placeholder(frame, area, "Alerts & History", 7, &app.theme, true);
}

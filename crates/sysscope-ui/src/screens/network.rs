//! Network — marcador de posición (Etapa 4).
//!
//! La pantalla real mostrará interfaces, velocidades de entrada/salida,
//! tráfico acumulado, errores/descartes y conexiones TCP/UDP.

use ratatui::layout::Rect;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::render_placeholder;

pub fn render(frame: &mut Frame, area: Rect, _snapshot: &SystemSnapshot, app: &App) {
    render_placeholder(frame, area, "Network", 4, &app.theme, true);
}

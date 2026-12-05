//! Processes — marcador de posición (Etapa 2).
//!
//! La pantalla real mostrará procesos ordenables por CPU, RAM e IO, con
//! filtros, leyendo `/proc/PID/*` y una instancia persistente de `sysinfo`.

use ratatui::layout::Rect;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::render_placeholder;

pub fn render(frame: &mut Frame, area: Rect, _snapshot: &SystemSnapshot, app: &App) {
    render_placeholder(frame, area, "Processes", 2, &app.theme, true);
}

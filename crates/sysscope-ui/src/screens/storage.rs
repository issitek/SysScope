//! Storage — marcador de posición (Etapa 3).
//!
//! La pantalla real mostrará sistemas de archivos, capacidad por unidad y el
//! analizador de directorios con detección de crecimiento (Storage Intelligence).

use ratatui::layout::Rect;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::render_placeholder;

pub fn render(frame: &mut Frame, area: Rect, _snapshot: &SystemSnapshot, app: &App) {
    render_placeholder(frame, area, "Storage", 3, &app.theme, true);
}

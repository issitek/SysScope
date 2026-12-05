//! GPU & AI — marcador de posición (Etapa 5 GPU, Etapa 6 IA).
//!
//! La pantalla real mostrará GPUs (NVIDIA vía NVML, AMD/Intel vía DRM), VRAM,
//! temperatura, potencia y procesos por GPU, además de los runtimes de IA
//! detectados (llama.cpp, Ollama, vLLM, Docker, PyTorch, TensorRT).

use ratatui::layout::Rect;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::render_placeholder;

pub fn render(frame: &mut Frame, area: Rect, _snapshot: &SystemSnapshot, app: &App) {
    render_placeholder(frame, area, "GPU & AI", 5, &app.theme, true);
}

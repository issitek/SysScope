use serde::{Deserialize, Serialize};

use super::MetricStatus;

/// Runtime de IA identificado en un proceso (Etapa 6).
///
/// La detección es por firma sobre `comm` + `cmdline` (ver `sysscope-ai`):
/// cubre los runtimes conocidos de la hoja de ruta. Los procesos que usan la
/// GPU sin un runtime reconocible (p. ej. CUDA directo) se reportan a nivel de
/// dispositivo en [`super::GpuDeviceSnapshot::processes`], no como carga.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Llamacpp,
    Ollama,
    Vllm,
    Pytorch,
    Tensorrt,
}

impl RuntimeKind {
    /// Nombre comercial estable del runtime (producto, no se traduce).
    pub fn label(&self) -> &'static str {
        match self {
            RuntimeKind::Llamacpp => "llama.cpp",
            RuntimeKind::Ollama => "Ollama",
            RuntimeKind::Vllm => "vLLM",
            RuntimeKind::Pytorch => "PyTorch",
            RuntimeKind::Tensorrt => "TensorRT",
        }
    }
}

/// Una carga de IA: proceso identificado como un runtime conocido.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiWorkload {
    pub pid: u32,
    /// Nombre del proceso (`comm`, truncado a 15 caracteres por el kernel).
    pub name: String,
    /// Propietario del proceso (nombre de usuario resuelto o UID).
    pub user: String,
    pub runtime: RuntimeKind,
    /// Identificador de contenedor (cgroup) si el proceso vive en uno.
    pub container: Option<String>,
    /// Dirección PCI canónica de la GPU que usa (asociación proceso↔GPU por
    /// descriptores abiertos, Etapa 6), si se conoce.
    pub gpu: Option<String>,
}

/// Resultado puntual de la asociación proceso↔GPU (escaneo de `/proc/PID/fd`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiGpuLink {
    pub pid: u32,
    /// BDF canónica de la GPU con descriptor abierto, si la hay.
    pub gpu: Option<String>,
}

/// Snapshot de cargas de IA (todos los procesos con runtime conocido).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiSnapshot {
    pub status: MetricStatus,
    pub workloads: Vec<AiWorkload>,
}

impl AiSnapshot {
    /// Snapshot para cuando aún no hay datos o la métrica no es soportada.
    pub fn unavailable(status: MetricStatus) -> Self {
        Self {
            status,
            workloads: Vec::new(),
        }
    }
}

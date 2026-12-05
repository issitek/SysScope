//! `sysscope-ai`: detección y monitorización de cargas de trabajo de IA
//! (Etapa 6).
//!
//! Dos piezas puras y testeables:
//!
//! - [`runtime`]: detección de runtimes conocidos (llama.cpp, Ollama, vLLM,
//!   PyTorch, TensorRT) por firmas sobre `comm` + `cmdline`. El listado de
//!   procesos ya lo produce el recolector de procesos, así que la detección
//!   no añade syscalls.
//! - [`gpu_links`]: asociación proceso↔GPU mediante descriptores abiertos
//!   (`/proc/PID/fd` → `/dev/nvidiaN`, `/dev/dri/cardN|renderDNN`), con mapas
//!   minor→BDF (NVIDIA) y nodo→BDF (sysfs DRM). Está pensado para correr fuera
//!   del bucle asíncrono (`spawn_blocking`).
//!
//! El bucle principal las conecta: detecta al llegar cada listado de procesos
//! y escanea los descriptores de las cargas encontradas. Docker/Podman no es
//! un runtime en sí: los procesos de IA dentro de contenedores se detectan
//! igual y su identificador de contenedor viaja en el campo `container` de
//! [`sysscope_core::models::AiWorkload`].

pub mod gpu_links;
pub mod runtime;

pub use gpu_links::{apply_links, scan_gpu_links};
pub use runtime::{detect, detect_workloads};

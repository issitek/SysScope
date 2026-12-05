//! Detección de runtimes de IA por firma sobre `comm` + `cmdline`.
//!
//! Las firmas cubren los runtimes de la hoja de ruta y son deliberadamente
//! conservadoras: mejor no detectar (y mostrar «Sin cargas de IA») que
//! inventar una carga falsa. Limitaciones honestas:
//!
//! - Un script de Python que solo hace `import torch` sin dejar rastro en la
//!   cmdline **no** se detecta como PyTorch (la librería no es cmdline).
//! - `ollama runner` es un binario de llama.cpp renombrado: gana la firma de
//!   Ollama (prioridad) porque su cmdline menciona `ollama`.
//! - Los procesos GPU que no corresponden a un runtime conocido (CUDA
//!   directo, gráficos) no son cargas de IA detectables por firma; se ven a
//!   nivel de dispositivo vía NVML (`GpuDeviceSnapshot::processes`).
//!
//! La búsqueda de subcadenas es insensible a mayúsculas y sin asignaciones
//! (las agujas son ASCII: los bytes de continuación UTF-8 nunca las matchean).

use sysscope_core::models::{AiWorkload, ProcessSnapshot, RuntimeKind};

/// Búsqueda de subcadena insensible a mayúsculas, sin asignaciones.
fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len()
        && haystack
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Identifica el runtime de un proceso a partir de su `comm` y su `cmdline`.
///
/// Prioridad: vLLM → Ollama → llama.cpp → TensorRT → PyTorch. El orden
/// importa: el runner de Ollama es llama.cpp renombrado y debe quedarse con
/// la firma de Ollama.
pub fn detect(name: &str, cmdline: Option<&str>) -> Option<RuntimeKind> {
    let cmd = cmdline.unwrap_or("");
    let comm = name.to_ascii_lowercase();

    // vLLM: `vllm serve`, `python -m vllm.entrypoints…` (el comm puede ser
    // python, pero la cmdline menciona el módulo o el ejecutable `vllm`).
    if comm == "vllm" || contains_ci(cmd, "vllm") {
        return Some(RuntimeKind::Vllm);
    }

    // Ollama: servidor (`ollama serve`) y runner (`ollama runner --model …`).
    if comm.starts_with("ollama") || contains_ci(cmd, "ollama") {
        return Some(RuntimeKind::Ollama);
    }

    // llama.cpp: binarios `llama-*` (server, cli, quantize, imatrix…), ruta
    // `llama.cpp`, o el binario clásico `main` con un modelo `.gguf`.
    if comm.starts_with("llama")
        || contains_ci(cmd, "llama.cpp")
        || contains_ci(cmd, "llama-server")
        || contains_ci(cmd, "llama-cli")
        || (comm == "main" && contains_ci(cmd, ".gguf"))
    {
        return Some(RuntimeKind::Llamacpp);
    }

    // TensorRT: `trtexec`, TensorRT-LLM (`trtllm-*`), rutas/librerias.
    if comm.starts_with("trt")
        || contains_ci(cmd, "trtexec")
        || contains_ci(cmd, "trtllm")
        || contains_ci(cmd, "tensorrt")
    {
        return Some(RuntimeKind::Tensorrt);
    }

    // PyTorch: `torchrun`, `torch.distributed`, `pytorch`, o python con
    // `torch` en los argumentos (ver limitación en la documentación).
    if comm == "torchrun"
        || contains_ci(cmd, "torchrun")
        || contains_ci(cmd, "torch.distributed")
        || contains_ci(cmd, "pytorch")
        || (comm.starts_with("python") && contains_ci(cmd, "torch"))
    {
        return Some(RuntimeKind::Pytorch);
    }

    None
}

/// Detecta todas las cargas de IA de un snapshot de procesos, ordenadas por
/// runtime y PID (orden estable entre muestras). La asociación con GPUs se
/// completa después con [`crate::gpu_links::apply_links`].
pub fn detect_workloads(snapshot: &ProcessSnapshot) -> Vec<AiWorkload> {
    let mut out = Vec::new();
    for p in &snapshot.processes {
        if let Some(runtime) = detect(&p.name, p.cmdline.as_deref()) {
            out.push(AiWorkload {
                pid: p.pid,
                name: p.name.clone(),
                user: p.user.clone(),
                runtime,
                container: p.container.clone(),
                gpu: None,
            });
        }
    }
    out.sort_by(|a, b| {
        a.runtime
            .label()
            .cmp(b.runtime.label())
            .then(a.pid.cmp(&b.pid))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::{MetricStatus, ProcessInfo};

    fn proc(pid: u32, name: &str, cmdline: Option<&str>) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.to_string(),
            user: "test".to_string(),
            state: 'S',
            cpu_percent: 0.0,
            mem_bytes: 0,
            io_read_bps: 0.0,
            io_write_bps: 0.0,
            cmdline: cmdline.map(str::to_string),
            container: None,
        }
    }

    fn snap(procs: Vec<ProcessInfo>) -> ProcessSnapshot {
        ProcessSnapshot {
            status: MetricStatus::Available,
            processes: procs,
        }
    }

    #[test]
    fn detecta_llamacpp_por_binario_ruta_o_modelo_gguf() {
        // Binario oficial llama-server (comm truncado a 15 por el kernel).
        assert_eq!(
            detect(
                "llama-server",
                Some("/usr/local/bin/llama-server -m /models/qwen.gguf --port 8080")
            ),
            Some(RuntimeKind::Llamacpp)
        );
        // Build clásico: binario `main` con modelo .gguf.
        assert_eq!(
            detect("main", Some("./main -m llama-3-8b.gguf -ngl 99")),
            Some(RuntimeKind::Llamacpp)
        );
        // Ruta de build con llama.cpp.
        assert_eq!(
            detect(
                "llama-cli",
                Some("/home/user/llama.cpp/build/bin/llama-cli -m m.gguf")
            ),
            Some(RuntimeKind::Llamacpp)
        );
        // Sin cmdline (solo comm): la firma del comm basta.
        assert_eq!(detect("llama-quantize", None), Some(RuntimeKind::Llamacpp));
    }

    #[test]
    fn detecta_ollama_servidor_y_runner() {
        assert_eq!(
            detect("ollama", Some("/usr/local/bin/ollama serve")),
            Some(RuntimeKind::Ollama)
        );
        // El runner es llama.cpp renombrado: la cmdline menciona ollama y la
        // prioridad de Ollama debe gana a la firma de llama.cpp.
        assert_eq!(
            detect(
                "ollama",
                Some("/usr/share/ollama/lib/ollama/ollama runner --model llama3:8b")
            ),
            Some(RuntimeKind::Ollama)
        );
    }

    #[test]
    fn detecta_vllm_y_tensorrt() {
        assert_eq!(
            detect(
                "python3",
                Some("python3 -m vllm.entrypoints.openai.api_server --model X")
            ),
            Some(RuntimeKind::Vllm)
        );
        assert_eq!(
            detect("vllm", Some("vllm serve meta-llama/X")),
            Some(RuntimeKind::Vllm)
        );
        assert_eq!(
            detect(
                "trtexec",
                Some("/usr/src/tensorrt/bin/trtexec --onnx=model.onnx")
            ),
            Some(RuntimeKind::Tensorrt)
        );
        // TensorRT-LLM (trtllm-*).
        assert_eq!(
            detect("trtllm-build", Some("trtllm-build --checkpoint_dir /ckpt")),
            Some(RuntimeKind::Tensorrt)
        );
    }

    #[test]
    fn detecta_pytorch_por_launcher_o_modulo() {
        assert_eq!(
            detect("torchrun", Some("torchrun --nproc_per_node=4 train.py")),
            Some(RuntimeKind::Pytorch)
        );
        assert_eq!(
            detect("python3", Some("python3 -m torch.distributed.run train.py")),
            Some(RuntimeKind::Pytorch)
        );
        // Python con torch en los argumentos (heurística documentada).
        assert_eq!(
            detect("python3", Some("python3 train_torch.py --backend pytorch")),
            Some(RuntimeKind::Pytorch)
        );
    }

    #[test]
    fn no_inventa_cargas() {
        // Procesos normales: None, nunca un falso positivo.
        assert_eq!(detect("python3", Some("python3 manage.py runserver")), None);
        assert_eq!(detect("bash", Some("bash -c 'echo hola'")), None);
        assert_eq!(detect("node", Some("node server.js")), None);
        assert_eq!(detect("sshd", Some("sshd -D")), None);
        // Kernel threads: comm sin firma y cmdline vacía.
        assert_eq!(detect("kworker/0:1", None), None);
        assert_eq!(detect("", Some("")), None);
        // `main` SIN modelo .gguf no es llama.cpp.
        assert_eq!(detect("main", Some("./main --config app.yml")), None);
        // Mayúsculas en la cmdline no engañan al revés: la detección sí
        // funciona ignorando mayúsculas.
        assert_eq!(
            detect("LLAMA-Server", Some("/opt/LLAMA.cpp/llama-server")),
            Some(RuntimeKind::Llamacpp)
        );
    }

    #[test]
    fn detecta_cargas_reales_en_un_snapshot() {
        let s = snap(vec![
            proc(100, "ollama", Some("/usr/local/bin/ollama serve")),
            proc(101, "llama-server", Some("/usr/bin/llama-server -m m.gguf")),
            proc(102, "python3", Some("python3 manage.py runserver")), // no carga
            proc(103, "vllm", Some("vllm serve X")),
            proc(104, "bash", Some("bash")), // no carga
        ]);
        let w = detect_workloads(&s);
        assert_eq!(w.len(), 3);
        // Orden estable: runtime (alfabético por etiqueta) y luego PID.
        let labels: Vec<&str> = w.iter().map(|x| x.runtime.label()).collect();
        assert_eq!(labels, vec!["Ollama", "llama.cpp", "vLLM"]);
        assert!(
            w.iter().all(|x| x.gpu.is_none()),
            "la GPU la pone apply_links"
        );
        assert_eq!(w[0].pid, 100);
        assert_eq!(w[0].user, "test");
    }

    #[test]
    fn propaga_contenedor_y_ordena_por_pid_a_empate() {
        let mut p = proc(7, "ollama", Some("ollama serve"));
        p.container = Some("container:abc123".to_string());
        let q = proc(3, "ollama", Some("ollama runner"));
        let s = snap(vec![p, q]);
        let w = detect_workloads(&s);
        assert_eq!(w.len(), 2);
        // Mismo runtime: orden por PID ascendente (3 antes que 7).
        assert_eq!(w[0].pid, 3);
        assert_eq!(w[1].pid, 7);
        assert_eq!(w[1].container.as_deref(), Some("container:abc123"));
    }

    #[test]
    fn snapshot_vacio_o_no_disponible_no_panica() {
        let empty = snap(vec![]);
        assert!(detect_workloads(&empty).is_empty());
        let mut unavail = snap(vec![]);
        unavail.status = MetricStatus::TemporarilyUnavailable;
        assert!(detect_workloads(&unavail).is_empty());
    }
}

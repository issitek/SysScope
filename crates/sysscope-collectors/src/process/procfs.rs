//! Lectores puros de datos por proceso de `/proc` (Etapa 2).
//!
//! Funciones deterministas que reciben el contenido ya leído (o deltas de
//! contadores), lo que las hace fáciles de probar con fixtures (ver
//! `tests/fixtures/`). La enumeración y los campos base de cada proceso los
//! proporciona `sysinfo`; aquí viven el cálculo de tasas y la detección de
//! contenedores a partir de `/proc/PID/cgroup`.

use std::collections::HashMap;
use std::time::Duration;

/// Porcentaje de uso de CPU entre dos muestras de tiempo de CPU acumulado.
///
/// `prev_ms`/`cur_ms` son milisegundos de CPU (como los reporta
/// `sysinfo` en `accumulated_cpu_time`). El resultado está en modo Irix:
/// 100 % equivale a un núcleo lógico completamente ocupado, de modo que un
/// proceso con varios hilos activos puede superar el 100 %. Devuelve 0 si no
/// hay tiempo transcurrido entre muestras (primera muestra).
pub fn cpu_percent_between(prev_ms: u64, cur_ms: u64, elapsed: Duration) -> f32 {
    let elapsed_ms = elapsed.as_millis() as u64;
    if elapsed_ms == 0 {
        return 0.0;
    }
    let delta_ms = cur_ms.saturating_sub(prev_ms) as f64;
    (delta_ms / elapsed_ms as f64 * 100.0) as f32
}

/// Tasa en bytes por segundo a partir del delta de un contador y el tiempo
/// transcurrido entre dos muestras.
pub fn rate_per_sec(delta_bytes: u64, elapsed: Duration) -> f64 {
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 {
        return 0.0;
    }
    delta_bytes as f64 / secs
}

/// Marcadores de runtimes de contenedores conocidos en rutas de cgroup.
///
/// El orden determina la prioridad de detección (más específico primero):
/// `containerd` es subcadena de `cri-containerd`, por ejemplo.
const CONTAINER_MARKERS: [&str; 8] = [
    "docker",
    "podman",
    "libpod",
    "cri-containerd",
    "containerd",
    "crio",
    "lxc",
    "kubepods",
];

/// Detecta un contenedor a partir del contenido de `/proc/PID/cgroup`.
///
/// Devuelve una etiqueta como `"docker:9f3a2b1c4d5e"` (runtime más los 12
/// primeros caracteres del identificador hexadecimal de 64), o solo el runtime
/// si no hay identificador. Devuelve `None` si el proceso no pertenece a un
/// contenedor: los cgroups del anfitrión (`/`, `/user.slice/…`,
/// `/system.slice/sshd.service`) se ignoran.
///
/// La detección es heurística y deliberadamente tolerante: cubre Docker,
/// Podman, containerd/CRI-O, LXC y Kubernetes (cgroup v1 y v2, con drivers
/// `cgroupfs` y `systemd`).
pub fn detect_container(cgroup_content: &str) -> Option<String> {
    let lower = cgroup_content.to_ascii_lowercase();

    // Marcador de mayor prioridad presente en el contenido.
    let runtime = CONTAINER_MARKERS
        .iter()
        .copied()
        .find(|marker| lower.contains(marker));

    // Primera secuencia contínua de 64 caracteres hexadecimales
    // (identificador de contenedor de Docker/Podman/containerd).
    let id = find_hex_run(&lower, 64).map(|hex| hex.chars().take(12).collect::<String>());

    match (runtime, id) {
        (Some(rt), Some(id)) => Some(format!("{rt}:{id}")),
        (Some(rt), None) => Some(rt.to_string()),
        (None, Some(id)) => Some(format!("container:{id}")),
        (None, None) => None,
    }
}

/// Busca la primera secuencia contínua de al menos `min_len` caracteres
/// hexadecimales y devuelve sus primeros `min_len` caracteres, o `None` si
/// ninguna secuencia los alcanza.
fn find_hex_run(s: &str, min_len: usize) -> Option<String> {
    let mut run = String::new();
    for c in s.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
            if run.len() >= min_len {
                return Some(run);
            }
        } else {
            run.clear();
        }
    }
    None
}

/// Tabla mínima uid → nombre de usuario, leída de `/etc/passwd`.
#[derive(Debug, Default)]
pub struct UidTable {
    names: HashMap<u32, String>,
}

impl UidTable {
    /// Lee `/etc/passwd` con mejor esfuerzo. Si no puede leerse, la tabla
    /// queda vacía y [`lookup`](Self::lookup) devuelve el UID numérico.
    pub fn load() -> Self {
        let content = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        Self::parse(&content)
    }

    /// Analiza un contenido de `/etc/passwd` (función pura, testeable).
    ///
    /// Cada línea tiene el formato `nombre:x:uid:gid:…` (el segundo campo es
    /// la contraseña, normalmente `x`); se ignoran las líneas malformadas y
    /// solo se registra el primer uid repetido.
    pub fn parse(content: &str) -> Self {
        let mut names = HashMap::new();
        for line in content.lines() {
            let mut parts = line.split(':');
            // nombre : contraseña(no usada) : uid
            let (Some(name), Some(_password), Some(uid_str)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if let Ok(uid) = uid_str.parse::<u32>() {
                names.entry(uid).or_insert_with(|| name.to_string());
            }
        }
        Self { names }
    }

    /// Resuelve un UID a su nombre de usuario; si no existe, devuelve el UID
    /// numérico como cadena (mejor que mostrar "-").
    pub fn lookup(&self, uid: u32) -> String {
        self.names
            .get(&uid)
            .cloned()
            .unwrap_or_else(|| uid.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_hex_run_exige_longitud_minima() {
        // Devuelve los primeros `min_len` caracteres de la secuencia.
        assert_eq!(find_hex_run("abc", 2).as_deref(), Some("ab"));
        assert_eq!(find_hex_run("ab cd", 2).as_deref(), Some("ab"));
        // 63 hex: no alcanza el mínimo.
        let short = "f".repeat(63);
        assert_eq!(find_hex_run(&short, 64), None);
        // Secuencia más larga que el mínimo: trunca al mínimo.
        let long = "a".repeat(70);
        assert_eq!(find_hex_run(&long, 64).map(|s| s.len()), Some(64));
    }
}

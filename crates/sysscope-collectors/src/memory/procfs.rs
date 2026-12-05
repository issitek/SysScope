//! Lectores puros de `/proc/meminfo`.

use sysscope_core::models::{MemorySnapshot, MetricStatus};

const KB: u64 = 1024;

/// Analiza el contenido de `/proc/meminfo` y devuelve un [`MemorySnapshot`].
///
/// Distingue memoria *usada* de memoria *disponible*: Linux usa la RAM libre
/// como caché recuperable, por eso `used` se calcula descontando libre, buffers
/// y caché, mientras `available` proviene de `MemAvailable` (la estimación del
/// kernel de memoria disponible sin swap).
///
/// Devuelve `None` si no se encuentra `MemTotal` (formato no reconocido).
pub fn parse_meminfo(content: &str) -> Option<MemorySnapshot> {
    let mut total: Option<u64> = None;
    let mut free: Option<u64> = None;
    let mut available: Option<u64> = None;
    let mut buffers: Option<u64> = None;
    let mut cached: Option<u64> = None;
    let mut shmem: Option<u64> = None;
    let mut swap_total: Option<u64> = None;
    let mut swap_free: Option<u64> = None;

    for line in content.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let value_kb = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok());
        let Some(v) = value_kb else { continue };
        match key.trim() {
            "MemTotal" => total = Some(v),
            "MemFree" => free = Some(v),
            "MemAvailable" => available = Some(v),
            "Buffers" => buffers = Some(v),
            "Cached" => cached = Some(v),
            "Shmem" => shmem = Some(v),
            "SwapTotal" => swap_total = Some(v),
            "SwapFree" => swap_free = Some(v),
            _ => {}
        }
    }

    let total_kb = total?;
    let total = total_kb.saturating_mul(KB);
    let free = free.unwrap_or(0).saturating_mul(KB);
    let buffers = buffers.unwrap_or(0).saturating_mul(KB);
    let cached = cached.unwrap_or(0).saturating_mul(KB);
    let available = available
        .map(|a| a.saturating_mul(KB))
        .unwrap_or_else(|| free.saturating_add(buffers).saturating_add(cached));
    let used = total
        .saturating_sub(free)
        .saturating_sub(buffers)
        .saturating_sub(cached);
    let shared = shmem.unwrap_or(0).saturating_mul(KB);
    let swap_total = swap_total.unwrap_or(0).saturating_mul(KB);
    let swap_free = swap_free.unwrap_or(0).saturating_mul(KB);
    let swap_used = swap_total.saturating_sub(swap_free);

    Some(MemorySnapshot {
        status: MetricStatus::Available,
        total,
        used,
        available,
        buffers,
        cached,
        shared,
        swap_total,
        swap_used,
        swap_free,
    })
}

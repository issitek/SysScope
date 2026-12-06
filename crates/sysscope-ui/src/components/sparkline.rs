//! Sparkline dibujada con caracteres de bloque.

/// Caracteres de bloque de vacío a lleno (8 niveles + espacio).
pub(crate) const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// Construye una sparkline como cadena de caracteres a partir de una serie.
///
/// `max` es el tope de la escala; los valores que lo superan se recortan. Una
/// serie vacía produce una cadena vacía.
pub fn sparkline_string(values: &[u64], max: u64) -> String {
    let max = max.max(1);
    values
        .iter()
        .map(|&v| {
            let ratio = (v.min(max) as f32) / (max as f32);
            let idx = (ratio * (BLOCKS.len() - 1) as f32).round() as usize;
            BLOCKS[idx.min(BLOCKS.len() - 1)]
        })
        .collect()
}

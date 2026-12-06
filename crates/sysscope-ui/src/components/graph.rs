//! Gráficos de series temporales: braille (alta densidad), bloques Unicode
//! y ASCII (compatibilidad), con **downsampling que conserva picos y
//! valles**: cuando hay más muestras que posiciones, cada posición agrupa
//! un rango `[mín, máx]` y se dibuja como segmento vertical continuo (un
//! pico nunca se pierde por promediado).
//!
//! Resolución braille: 1 celda = 2×4 puntos → `width` celdas cuben
//! `2·width` posiciones horizontales y `4·height` niveles verticales. La
//! serie va alineada a la derecha (lo más reciente pegado al borde).

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::sparkline::BLOCKS;

/// Estilo de gráfico configurable (`[ui] graphics`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphStyle {
    /// Caracteres braille (2×4 puntos por celda).
    #[default]
    Braille,
    /// Bloques Unicode (`▁▂▃▄▅▆▇█`), una fila por serie.
    Blocks,
    /// ASCII puro (`. -=+*#@`), una fila por serie.
    Ascii,
}

impl GraphStyle {
    /// Resuelve el nombre de configuración; lo desconocido cae en braille.
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "blocks" => Self::Blocks,
            "ascii" => Self::Ascii,
            _ => Self::Braille,
        }
    }
}

/// Bits de los puntos de una celda braille, por fila del punto (0 arriba).
/// Columna izquierda: 1,2,3,7 · derecha: 4,5,6,8 (numeración braille).
const LEFT_BITS: [u16; 4] = [0x01, 0x02, 0x04, 0x40];
const RIGHT_BITS: [u16; 4] = [0x08, 0x10, 0x20, 0x80];

/// Escala automática: máximo de la serie con suelo (para que el reposo no
/// sature el gráfico con ruido).
pub fn auto_scale(values: &[u64], floor: u64) -> u64 {
    values.iter().copied().max().unwrap_or(0).max(floor)
}

/// Nivel vertical (0 = arriba) de un valor dentro de `levels` niveles.
fn level_of(value: u64, scale: u64, levels: usize) -> usize {
    if levels <= 1 {
        return 0;
    }
    let scale = (scale.max(1)) as f64;
    let ratio = (value as f64).min(scale) / scale;
    let from_bottom = (ratio * (levels as f64 - 1.0)).round() as usize;
    (levels - 1).saturating_sub(from_bottom).min(levels - 1)
}

/// Agrupa `values` en exactamente `buckets` posiciones conservando picos y
/// valles: cada posición devuelve el rango `[mín, máx]` de su grupo. La
/// lista sale **alineada a la derecha** (posiciones `None` al principio si
/// hay menos muestras que posiciones); el resto se absorbe en el último
/// grupo, de modo que la muestra más reciente nunca se descarta.
pub fn bucket_ranges(values: &[u64], buckets: usize) -> Vec<Option<(u64, u64)>> {
    let n = values.len();
    if buckets == 0 {
        return Vec::new();
    }
    let mut out: Vec<Option<(u64, u64)>> = vec![None; buckets];
    if n == 0 {
        return out;
    }
    if n <= buckets {
        // Menos muestras que posiciones: las últimas n, pegadas a la derecha.
        for (i, &v) in values.iter().enumerate() {
            out[buckets - n + i] = Some((v, v));
        }
        return out;
    }
    let k = n / buckets; // ≥ 1
                         // Grupos de `k` muestras; el resto (n % buckets) engorda el último
                         // grupo: nada se descarta y la muestra más reciente cae siempre al final.
    let (full, last) = values.split_at((buckets - 1) * k);
    for (slot, group) in out.iter_mut().zip(full.chunks(k)) {
        let lo = group.iter().copied().min().unwrap_or(0);
        let hi = group.iter().copied().max().unwrap_or(0);
        *slot = Some((lo, hi));
    }
    let lo = last.iter().copied().min().unwrap_or(0);
    let hi = last.iter().copied().max().unwrap_or(0);
    if let Some(slot) = out.last_mut() {
        *slot = Some((lo, hi));
    }
    out
}

/// Patrones braille (1 por celda) de una serie: cada celda representa dos
/// posiciones horizontales; un rango `[mín, máx]` dibuja el segmento
/// vertical completo (preserva picos).
pub fn braille_columns(values: &[u64], width: usize, height: usize, scale: u64) -> Vec<u16> {
    let positions = width.saturating_mul(2);
    let ranges = bucket_ranges(values, positions);
    let levels = height.saturating_mul(4);
    let mut cells = vec![0u16; width * height];
    if levels == 0 {
        return cells;
    }
    for (x, range) in ranges.iter().enumerate() {
        let Some((lo, hi)) = range else { continue };
        let y_hi = level_of(*hi, scale, levels);
        let y_lo = level_of(*lo, scale, levels);
        let bits = if x % 2 == 0 { LEFT_BITS } else { RIGHT_BITS };
        for y in y_hi..=y_lo.min(levels - 1) {
            let cell_row = y / 4;
            if cell_row >= height {
                break;
            }
            let bit = bits[y % 4];
            let cell = cell_row * width + x / 2;
            if cell < cells.len() {
                cells[cell] |= bit;
            }
        }
    }
    cells
}

/// Convierte patrones braille a caracteres (U+2800 + bits).
pub fn braille_chars(patterns: &[u16]) -> String {
    patterns
        .iter()
        .map(|&p| char::from_u32(0x2800 + p as u32).unwrap_or(' '))
        .collect()
}

/// Fila de bloques Unicode (1 posición por celda, nivel por el **máximo**
/// del grupo: los picos sobreviven al downsampling).
pub fn blocks_row(values: &[u64], width: usize, scale: u64) -> String {
    let ranges = bucket_ranges(values, width);
    let scale = scale.max(1) as f64;
    ranges
        .iter()
        .map(|r| match r {
            None => ' ',
            Some((_, hi)) => {
                let idx = ((*hi as f64) / scale * (BLOCKS.len() as f64 - 1.0)).round() as usize;
                BLOCKS[idx.min(BLOCKS.len() - 1)]
            }
        })
        .collect()
}

/// Fila ASCII (mismo mapeo de picos que `blocks_row`).
pub fn ascii_row(values: &[u64], width: usize, scale: u64) -> String {
    const RAMP: [char; 9] = [' ', '.', '-', ':', '=', '+', '*', '#', '@'];
    let ranges = bucket_ranges(values, width);
    let scale = scale.max(1) as f64;
    ranges
        .iter()
        .map(|r| match r {
            None => ' ',
            Some((_, hi)) => {
                let idx = ((*hi as f64) / scale * (RAMP.len() as f64 - 1.0)).round() as usize;
                RAMP[idx.min(RAMP.len() - 1)]
            }
        })
        .collect()
}

/// Renderiza una serie como exactamente `height` líneas de `width` celdas.
///
/// Braille usa todas las filas; bloques y ASCII dibujan en la **última**
/// fila (alineación con la línea base), dejando las superiores vacías.
/// `stroke` estiliza el trazo de la serie.
pub fn render_series(
    style: GraphStyle,
    values: &[u64],
    width: usize,
    height: usize,
    scale: u64,
    stroke: Style,
) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(height);
    match style {
        GraphStyle::Braille => {
            let cells = braille_columns(values, width, height, scale);
            let text = braille_chars(&cells);
            // `width·height` caracteres: trocear por caracteres (braille es
            // multi-byte) en filas de `width`.
            let chars: Vec<char> = text.chars().collect();
            for row in chars.chunks(width) {
                lines.push(Line::from(Span::styled(
                    row.iter().collect::<String>(),
                    stroke,
                )));
            }
        }
        GraphStyle::Blocks => {
            let text = blocks_row(values, width, scale);
            for _ in 0..height.saturating_sub(1) {
                lines.push(Line::from(""));
            }
            lines.push(Line::from(Span::styled(text, stroke)));
        }
        GraphStyle::Ascii => {
            let text = ascii_row(values, width, scale);
            for _ in 0..height.saturating_sub(1) {
                lines.push(Line::from(""));
            }
            lines.push(Line::from(Span::styled(text, stroke)));
        }
    }
    while lines.len() < height {
        lines.push(Line::from(""));
    }
    lines.truncate(height);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn graph_style_resuelve_nombres() {
        assert_eq!(GraphStyle::from_name("braille"), GraphStyle::Braille);
        assert_eq!(GraphStyle::from_name("BLOCKS"), GraphStyle::Blocks);
        assert_eq!(GraphStyle::from_name(" ascii "), GraphStyle::Ascii);
        // Desconocido → braille (nunca rompe).
        assert_eq!(GraphStyle::from_name("klingon"), GraphStyle::Braille);
        assert_eq!(GraphStyle::default(), GraphStyle::Braille);
    }

    #[test]
    fn bucket_ranges_derecha_picos_y_resto() {
        // Menos muestras que posiciones: alineadas a la derecha.
        let r = bucket_ranges(&[5, 9], 4);
        assert_eq!(r, vec![None, None, Some((5, 5)), Some((9, 9))]);
        // Menos muestras que posiciones: sin pérdidas.
        let r = bucket_ranges(&[1, 2, 3, 4], 4);
        assert_eq!(r[0], Some((1, 1)));
        assert_eq!(r[3], Some((4, 4)));
        // Más muestras: cada grupo conserva el rango [mín, máx].
        let v = vec![1, 5, 2, 8, 3, 9, 4, 7];
        let r = bucket_ranges(&v, 4);
        assert_eq!(r[0], Some((1, 5)));
        assert_eq!(r[1], Some((2, 8)));
        assert_eq!(r[2], Some((3, 9)));
        // El resto (5 % 3 = 2) engorda el último grupo: nada se descarta y
        // la muestra más reciente siempre cae al final.
        let v = vec![1, 2, 3, 4, 5];
        let r = bucket_ranges(&v, 3);
        assert_eq!(r.len(), 3);
        assert_eq!(r[2], Some((3, 5)));
        // Vacío y cero posiciones: sin pánico.
        assert!(bucket_ranges(&[], 4).iter().all(|x| x.is_none()));
        assert!(bucket_ranges(&[1], 0).is_empty());
    }

    #[test]
    fn braille_conserva_picos_unicos() {
        // Un pico de 1 muestra en un mar de ceros: el grupo que lo contiene
        // debe encender puntos (el pico no se diluye).
        let mut v = vec![0u64; 60];
        v[30] = 100;
        let cells = braille_columns(&v, 20, 2, 100); // 40 posiciones, 8 niveles
        let any_lit = cells.iter().any(|&c| c != 0);
        assert!(any_lit, "el pico debe dibujarse");
        // Con downsampling fuerte el pico sobrevive porque el grupo
        // [mín, máx] incluye el máximo.
        let ranges = bucket_ranges(&v, 40);
        assert!(ranges.iter().any(|r| r.is_some_and(|(_, hi)| hi == 100)));
    }

    #[test]
    fn braille_patrones_validos_y_vacio() {
        // Serie vacía: todas las celdas en blanco (U+2800).
        let cells = braille_columns(&[], 5, 2, 100);
        assert_eq!(cells, vec![0u16; 10]);
        assert!(braille_chars(&cells).chars().all(|c| c == '\u{2800}'));
        // Patrón exacto con 4 muestras (2 celdas × 2 columnas) y escala
        // llena: la serie va alineada a la derecha.
        //   x=0,1,2 → valor 0 (nivel inferior) · x=3 → 100 (nivel superior).
        //   celda 0 = punto 7 izq (0x40) | punto 8 der (0x80) = 0xC0
        //   celda 1 = punto 7 izq (0x40) | punto 8 der arriba (0x08) = 0x48
        let cells = braille_columns(&[0, 0, 0, 100], 2, 1, 100);
        assert_eq!(cells[0], 0xC0);
        assert_eq!(cells[1], 0x48);
    }

    #[test]
    fn bloques_y_ascii_sigue_al_maximo_del_grupo() {
        // pico al máximo de la escala → carácter máximo.
        let row = blocks_row(&[0, 100], 2, 100);
        assert_eq!(row.chars().last().unwrap(), BLOCKS[8]);
        let row = ascii_row(&[0, 100], 2, 100);
        assert_eq!(row.chars().last().unwrap(), '@');
        // Cero → bloque mínimo ('▁' idx 1? 0/scale → idx 0 = ' ').
        let row = ascii_row(&[0], 1, 100);
        assert_eq!(row, " ");
    }

    #[test]
    fn render_series_devuelve_exactamente_height_lineas() {
        let stroke = Style::default().fg(Color::Red);
        for style in [GraphStyle::Braille, GraphStyle::Blocks, GraphStyle::Ascii] {
            let lines = render_series(style, &[50, 80, 100], 10, 3, 100, stroke);
            assert_eq!(lines.len(), 3, "{style:?}");
            // La última fila siempre lleva la serie (alineada a la derecha).
            let last: String = lines[2].spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(!last.trim().is_empty(), "{style:?}");
        }
        // height 0 → sin líneas, sin pánico.
        assert!(render_series(GraphStyle::Braille, &[1], 5, 0, 100, stroke).is_empty());
    }

    #[test]
    fn auto_scale_respeta_el_suelo() {
        assert_eq!(auto_scale(&[], 1024), 1024);
        assert_eq!(auto_scale(&[10, 20], 1024), 1024);
        assert_eq!(auto_scale(&[10, 99_000], 1024), 99_000);
    }
}

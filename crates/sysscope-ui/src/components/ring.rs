//! Indicador circular en braille: un arco del 0 % al 100 % que arranca a
//! las 12 y avanza en sentido horario. Pensado para magnitudes instantáneas
//! (VRAM, temperatura) junto a su número grande.
//!
//! El lienzo de `w×h` celdas son `2w×4h` puntos braille; el anillo se
//! inscribe en el lienzo con espesor de ~1 punto y cada punto se enciende
//! si su ángulo cae dentro del arco.

/// Bits de los puntos de una celda braille por fila (0 = arriba).
/// Columna izquierda: 1,2,3,7 · derecha: 4,5,6,8.
const LEFT_BITS: [u16; 4] = [0x01, 0x02, 0x04, 0x40];
const RIGHT_BITS: [u16; 4] = [0x08, 0x10, 0x20, 0x80];

/// Patrones braille (uno por celda, orden fila-prior-fila) del anillo de
/// `percent` % sobre un lienzo de `w×h` celdas. `0` y fuera de rango se
/// acotan; lienzos vacíos devuelven lista vacía.
pub fn ring_pattern(percent: f32, w: usize, h: usize) -> Vec<u16> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let x_dots = w * 2;
    let y_dots = h * 4;
    let cx = (x_dots as f32 - 1.0) / 2.0;
    let cy = (y_dots as f32 - 1.0) / 2.0;
    let r_out = (x_dots.min(y_dots) as f32) / 2.0 - 0.5;
    let r_in = r_out - 1.2; // espesor del anillo (~1 punto)
    let pct = percent.clamp(0.0, 100.0);
    let arc = pct / 100.0 * std::f32::consts::TAU;
    let mut cells = vec![0u16; w * h];
    if r_out <= 0.0 {
        return cells;
    }
    for y in 0..y_dots {
        for x in 0..x_dots {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let r = (dx * dx + dy * dy).sqrt();
            if !(r_in..=r_out + 0.6).contains(&r) {
                continue;
            }
            // Ángulo desde las 12 en sentido horario: 0 arriba, π/2 a la derecha.
            let theta = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
            if theta > arc && pct < 100.0 {
                continue;
            }
            let cell = (y / 4) * w + x / 2;
            let bits = if x % 2 == 0 { LEFT_BITS } else { RIGHT_BITS };
            cells[cell] |= bits[y % 4];
        }
    }
    cells
}

/// Cuenta los puntos encendidos de un lienzo (utilidad de test y de
/// indicadores compactos).
pub fn lit_dots(patterns: &[u16]) -> usize {
    patterns.iter().map(|&p| p.count_ones() as usize).sum()
}

/// Convierte patrones a caracteres braille (U+2800 + bits).
pub fn ring_chars(patterns: &[u16]) -> String {
    patterns
        .iter()
        .map(|&p| char::from_u32(0x2800 + p as u32).unwrap_or(' '))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vacio_y_cero_no_encienden_nada() {
        assert!(ring_pattern(50.0, 0, 2).is_empty());
        assert!(ring_pattern(50.0, 2, 0).is_empty());
        let zero = ring_pattern(0.0, 3, 2);
        assert_eq!(zero.len(), 6);
        assert_eq!(lit_dots(&zero), 0, "0 % no debe encender puntos");
    }

    #[test]
    fn cien_por_ciento_es_todos_los_puntos_del_anillo() {
        let full = ring_pattern(100.0, 3, 2);
        let over = ring_pattern(150.0, 3, 2); // clamp
        assert_eq!(full, over);
        assert!(lit_dots(&full) > 0);
        // Un lienzo 2×1 (8×4 puntos) con anillo completo: cada punto del
        // anillo enciende; el centro no.
        let tiny = ring_pattern(100.0, 2, 1);
        assert!(lit_dots(&tiny) < 8 * 4);
    }

    #[test]
    fn mas_porcentaje_mas_puntos_monotonamente() {
        let counts: Vec<usize> = [0.0, 25.0, 50.0, 75.0, 100.0]
            .iter()
            .map(|&p| lit_dots(&ring_pattern(p, 4, 3)))
            .collect();
        for w in counts.windows(2) {
            assert!(w[0] <= w[1], "monotonía: {counts:?}");
        }
        assert!(counts[0] == 0 && counts[4] > counts[3]);
    }

    #[test]
    fn el_arco_empieza_a_las_doce_y_gira_a_la_derecha() {
        // Con 25 % (cuarto de volta horario) los puntos encendidos deben
        // estar en el cuadrante superior-derecho del lienzo.
        let patterns = ring_pattern(25.0, 4, 3); // 8×12 puntos
        let w = 4;
        let mut top_right = 0;
        let mut top_left = 0;
        for (i, &p) in patterns.iter().enumerate() {
            let x = (i % w) * 2;
            let y = (i / w) * 4;
            let cx = 3.5f32;
            let cy = 5.5f32;
            if (y as f32) < cy && (x as f32) > cx && lit_dots(&[p]) > 0 {
                top_right += 1;
            }
            if (y as f32) < cy && (x as f32) < cx && lit_dots(&[p]) > 0 {
                top_left += 1;
            }
        }
        assert!(
            top_right > 0,
            "el 25 % enciende el cuadrante superior derecho"
        );
        assert_eq!(top_left, 0, "y no toca el superior izquierdo");
    }
}

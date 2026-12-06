//! Mapa de ocupación (treemap *slice-and-dice* de un nivel) para
//! almacenamiento: cada filesystem recibe un rectángulo proporcional a su
//! tamaño usado dentro del área, dispuesto en columnas por el lado ancho.
//!
//! Los valores cero (o los rectángulos que redondean a 0 celdas) no se
//! dibujan —honestidad: sin espacio no hay nada que representar—. La
//! tiling es exacta: las posiciones acumuladas garantizan que los
//! rectángulos cubren el span sin solapes ni huecos por redondeo.

use ratatui::layout::Rect;

/// Un rectángulo del treemap con el índice del elemento original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeMapRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    /// Índice del elemento en la lista de entrada.
    pub item: usize,
}

/// Elemento a distribuir: índice original + valor (bytes usados) + etiqueta.
pub struct TreeMapItem<'a> {
    pub index: usize,
    pub value: u64,
    pub label: &'a str,
}

/// Calcula el treemap de `items` dentro de `area`: partición única a lo
/// largo del ancho (columnas proporcionales al valor). Elementos con valor
/// cero se omiten; área o suma total cero → lista vacía.
///
/// Los rectángulos devueltos son **relativos al área** (`x`/`y` desde su
/// esquina superior izquierda); quien renderiza aplica el offset.
pub fn treemap(items: &[TreeMapItem<'_>], area: Rect) -> Vec<TreeMapRect> {
    let total: u64 = items.iter().map(|i| i.value).sum();
    if total == 0 || area.width == 0 || area.height == 0 {
        return Vec::new();
    }
    let span = area.width as u64;
    let mut out = Vec::new();
    // Posiciones acumuladas con redondeo: la tiling es exacta (sin huecos).
    let mut cum_before: u64 = 0;
    let mut cum_start = 0u64;
    for (idx, item) in items.iter().enumerate() {
        cum_before += item.value;
        let cum_after = if idx == items.len() - 1 {
            span // el último cierra el span exacto
        } else {
            (cum_before * span) / total
        };
        let size = cum_after.saturating_sub(cum_start);
        cum_start = cum_after;
        if item.value == 0 || size == 0 {
            continue;
        }
        out.push(TreeMapRect {
            x: (cum_start - size) as u16,
            y: 0,
            w: size as u16,
            h: area.height,
            item: item.index,
        });
    }
    out
}

/// Etiqueta de una celda si tiene tamaño legible (≥ 9×2 celdas).
pub fn label_fits(w: u16, h: u16) -> bool {
    w >= 9 && h >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(i: usize, v: u64) -> TreeMapItem<'static> {
        TreeMapItem {
            index: i,
            value: v,
            label: "",
        }
    }

    #[test]
    fn un_elemento_ocupa_el_area_completa() {
        let area = Rect::new(0, 0, 40, 10);
        let rects = treemap(&[item(0, 100)], area);
        assert_eq!(rects.len(), 1);
        assert_eq!(
            (rects[0].x, rects[0].y, rects[0].w, rects[0].h),
            (0, 0, 40, 10)
        );
    }

    #[test]
    fn particion_horizontal_proporcional_sin_huecos() {
        let area = Rect::new(0, 0, 40, 8);
        let items = vec![item(0, 30), item(1, 10)]; // 3:1
        let rects = treemap(&items, area);
        assert_eq!(rects.len(), 2);
        // El primero ocupa 3/4 del ancho (30), el segundo 1/4 (10).
        assert_eq!(rects[0].w, 30);
        assert_eq!(rects[1].w, 10);
        assert_eq!(rects[0].x, 0);
        assert_eq!(rects[1].x, 30);
        // Tiling exacta: la suma de anchos es el span completo.
        assert_eq!(rects.iter().map(|r| r.w as u64).sum::<u64>(), 40);
        // Sin solapes.
        assert!(rects[0].x + rects[0].w <= rects[1].x);
    }

    #[test]
    fn valores_cero_no_reciben_rectangulo() {
        let area = Rect::new(2, 3, 20, 6);
        let items = vec![item(0, 0), item(1, 50)];
        let rects = treemap(&items, area);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0].item, 1);
        // Coordenadas relativas al área (quien renderiza aplica el offset).
        assert_eq!((rects[0].x, rects[0].y), (0, 0));
        assert_eq!(rects[0].w, 20);
    }

    #[test]
    fn casos_degenerados_sin_panico() {
        let area = Rect::new(0, 0, 10, 5);
        assert!(treemap(&[], area).is_empty());
        assert!(treemap(&[item(0, 0), item(1, 0)], area).is_empty());
        assert!(treemap(&[item(0, 10)], Rect::new(0, 0, 0, 5)).is_empty());
        assert!(treemap(&[item(0, 10)], Rect::new(0, 0, 10, 0)).is_empty());
    }

    #[test]
    fn muchos_elementos_cubren_el_area_exactamente() {
        let area = Rect::new(0, 0, 47, 9);
        // Valores uniformes y suficientemente grandes: todos reciben al
        // menos una columna (los que redondean a 0 se omiten por diseño).
        let items: Vec<TreeMapItem> = (0..12).map(|i| item(i, 10)).collect();
        let rects = treemap(&items, area);
        assert_eq!(rects.len(), 12);
        // Cada índice presente una vez.
        let mut idxs: Vec<usize> = rects.iter().map(|r| r.item).collect();
        idxs.sort_unstable();
        assert_eq!(idxs, (0..12).collect::<Vec<_>>());
        // Suma de anchos == span (partición exacta del nivel raíz).
        assert_eq!(rects.iter().map(|r| r.w as u64).sum::<u64>(), 47);
        // Todos dentro del área.
        for r in &rects {
            assert!(r.x + r.w <= area.width);
            assert!(r.y + r.h <= area.height);
            assert!(r.w > 0 && r.h > 0);
        }
    }

    #[test]
    fn label_fits_exige_un_minimo_legible() {
        assert!(label_fits(9, 2));
        assert!(!label_fits(8, 2));
        assert!(!label_fits(9, 1));
    }
}

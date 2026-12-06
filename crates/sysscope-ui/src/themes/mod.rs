//! Identidad visual de SysScope: *Futuristic Minimal / Cyber Operations*.
//!
//! Paleta de 256 colores con degradados cuantizados: la rampa de uso se
//! interpola en **RGB** (los índices ANSI no son lineales) y cada paso se
//! cuantiza al índice de 256 colores más cercano. Con `NO_COLOR` se activa
//! una variante monocromática que conserva la jerarquía mediante negritas.
//!
//! Roles de color:
//! - **Identidad**: cian (37) — marca, foco y tráfico RX.
//! - **Secundaria**: violeta (177) — reservada a GPU, IA y tráfico TX.
//! - **Funcionales**: esmeralda (78) normal, ámbar (214) aviso, rojo (196)
//!   crítico. El rojo nunca decorativo.
//! - **Gráficos**: la rampa de uso se reserva para indicadores cuantitativos.

use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};

/// Paleta base ANSI-16 en RGB (para la cuantización).
const BASE_16: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (128, 0, 0),
    (0, 128, 0),
    (128, 128, 0),
    (0, 0, 128),
    (128, 0, 128),
    (0, 128, 128),
    (192, 192, 192),
    (128, 128, 128),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (0, 0, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

/// Valores RGB del índice 256 de la paleta xterm.
///
/// 0–15: ANSI base · 16–231: cubo 6×6×6 · 232–255: escala de grises.
pub fn palette_rgb(index: u8) -> (u8, u8, u8) {
    match index {
        0..=15 => BASE_16[index as usize],
        16..=231 => {
            const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let n = (index - 16) as usize;
            (STEPS[n / 36], STEPS[(n / 6) % 6], STEPS[n % 6])
        }
        _ => {
            let gray = 8 + (index - 232) * 10;
            (gray, gray, gray)
        }
    }
}

/// Índice de 256 colores más cercano a un RGB (cuantización; en empate gana
/// el índice menor).
pub fn nearest_index(rgb: (u8, u8, u8)) -> u8 {
    let mut best = 0u8;
    let mut best_dist = u32::MAX;
    for i in 0..=255u8 {
        let (r, g, b) = palette_rgb(i);
        let dr = r as i32 - rgb.0 as i32;
        let dg = g as i32 - rgb.1 as i32;
        let db = b as i32 - rgb.2 as i32;
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best = i;
        }
    }
    best
}

/// Stops de la rampa de uso en RGB curado (verde oscuro → esmeralda →
/// amarillo → ámbar → naranja → rojo). Se interpolan en RGB y se cuantizan;
/// nunca se interpolan índices ANSI directamente.
const RAMP_STOPS: [(u8, u8, u8); 9] = [
    (10, 70, 55),   // 0 %   verde azulado muy oscuro
    (0, 150, 85),   // ~12 % verde
    (0, 215, 95),   // ~25 % esmeralda (≈41)
    (140, 215, 70), // ~37 % verde-amarillo
    (215, 210, 45), // ~50 % amarillo
    (255, 175, 30), // ~62 % ámbar (≈214)
    (255, 100, 25), // ~75 % naranja (≈208)
    (235, 50, 20),  // ~87 % rojo profundo
    (255, 0, 0),    // 100 % rojo puro (índice 9/196: mismo RGB)
];

/// Rampa monocromática (`NO_COLOR`): gris oscuro → blanco (más uso, más
/// brillo; la jerarquía la sostienen las negritas y los bordes).
const MONO_STOPS: [(u8, u8, u8); 4] = [
    (100, 100, 100),
    (160, 160, 160),
    (215, 215, 215),
    (255, 255, 255),
];

/// Pasos de la rampa (0..=100 %).
const RAMP_STEPS: usize = 101;

fn build_ramp(stops: &[(u8, u8, u8)]) -> Vec<Color> {
    (0..RAMP_STEPS)
        .map(|p| {
            let pos = (p as f32 / (RAMP_STEPS - 1) as f32) * (stops.len() - 1) as f32;
            let i = pos.floor() as usize;
            let j = (i + 1).min(stops.len() - 1);
            let t = pos - i as f32;
            let lerp = |a: u8, b: u8| a as f32 + (b as f32 - a as f32) * t;
            let rgb = (
                lerp(stops[i].0, stops[j].0) as u8,
                lerp(stops[i].1, stops[j].1) as u8,
                lerp(stops[i].2, stops[j].2) as u8,
            );
            Color::Indexed(nearest_index(rgb))
        })
        .collect()
}

static COLOR_RAMP: OnceLock<Vec<Color>> = OnceLock::new();
static MONO_RAMP: OnceLock<Vec<Color>> = OnceLock::new();

fn color_ramp() -> &'static [Color] {
    COLOR_RAMP.get_or_init(|| build_ramp(&RAMP_STOPS))
}

fn mono_ramp() -> &'static [Color] {
    MONO_RAMP.get_or_init(|| build_ramp(&MONO_STOPS))
}

/// Paleta de colores utilizada en todo el dashboard.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Fondo conceptual de la aplicación (negro azulado).
    pub bg: Color,
    /// Texto principal (blanco suave).
    pub fg: Color,
    /// Texto secundario / atenuado.
    pub dim: Color,
    /// Texto tenue: barras vacías y separadores.
    pub faint: Color,
    /// Borde de paneles sin foco (gris azulado).
    pub border: Color,
    /// Borde del panel con foco (cian de identidad).
    pub border_focus: Color,
    /// Color de identidad SysScope (cian): marca, foco, títulos activos.
    pub accent: Color,
    /// Color de identidad secundaria (violeta): GPU, IA y tráfico TX.
    pub secondary: Color,
    /// Verde esmeralda para actividad normal (41 = (0,215,95) en xterm-256;
    /// el 78 que sugería la tabla es (95,215,135), un verde menos esmeralda).
    pub ok: Color,
    /// Ámbar para advertencias.
    pub warning: Color,
    /// Rojo únicamente para situaciones críticas.
    pub critical: Color,
    /// Fondo de la fila seleccionada (azul pizarra).
    pub selection: Color,
    /// Serie RX (cian).
    pub rx: Color,
    /// Serie TX (violeta).
    pub tx: Color,
    /// `true` en la variante monocromática (`NO_COLOR`).
    pub mono: bool,
}

/// Tema oscuro «Cyber Operations» (256 colores).
pub const DARK: Theme = Theme {
    bg: Color::Indexed(234),
    fg: Color::Indexed(252),
    dim: Color::Indexed(244),
    faint: Color::Indexed(236),
    border: Color::Indexed(238),
    border_focus: Color::Indexed(37),
    accent: Color::Indexed(37),
    secondary: Color::Indexed(177),
    ok: Color::Indexed(41),
    warning: Color::Indexed(214),
    critical: Color::Indexed(196),
    selection: Color::Indexed(23),
    rx: Color::Indexed(37),
    tx: Color::Indexed(177),
    mono: false,
};

/// Variante monocromática: misma jerarquía en grises + atributos.
pub const MONO: Theme = Theme {
    bg: Color::Indexed(235),
    fg: Color::Indexed(253),
    dim: Color::Indexed(247),
    faint: Color::Indexed(241),
    border: Color::Indexed(239),
    border_focus: Color::Indexed(255),
    accent: Color::Indexed(255),
    secondary: Color::Indexed(250),
    ok: Color::Indexed(250),
    warning: Color::Indexed(252),
    critical: Color::Indexed(255),
    selection: Color::Indexed(240),
    rx: Color::Indexed(250),
    tx: Color::Indexed(252),
    mono: true,
};

/// ¿El entorno pidió salida monocroma? (`NO_COLOR` con valor no vacío).
pub fn no_color_requested() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
}

/// Devuelve el tema por nombre. `"mono"` fuerza la variante monocroma; con
/// `NO_COLOR` cualquier tema recurre a MONO. Valores desconocidos caen en el
/// tema oscuro para no romper arranques.
pub fn theme_from_name(name: &str) -> Theme {
    if name.eq_ignore_ascii_case("mono") || no_color_requested() {
        MONO
    } else {
        DARK
    }
}

impl Theme {
    /// Color según el porcentaje de uso: rampa continua de 101 pasos
    /// (verde → esmeralda → amarillo → ámbar → rojo), cuantizada a 256
    /// colores. Sustituye a las antiguas 3 bandas planas.
    pub fn usage_gradient(&self, percent: f32) -> Color {
        let idx = percent.clamp(0.0, 100.0).round() as usize;
        let ramp = if self.mono { mono_ramp() } else { color_ramp() };
        ramp[idx]
    }

    /// Alias semántico: el color de un porcentaje de uso es el de la rampa.
    pub fn usage_color(&self, percent: f32) -> Color {
        self.usage_gradient(percent)
    }

    /// Estilo del borde de un panel, resaltándolo si tiene el foco.
    pub fn border_style(&self, focused: bool) -> Style {
        Style::default().fg(if focused {
            self.border_focus
        } else {
            self.border
        })
    }

    /// Estilo de los títulos de panel activos (cian/negrita).
    pub fn title_style(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    /// Estilo de los títulos de panel en reposo (gris, sin brillo: si todo
    /// brilla, nada destaca).
    pub fn title_style_idle(&self) -> Style {
        Style::default().fg(self.dim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_rgb_conoce_las_tres_regiones() {
        assert_eq!(palette_rgb(0), (0, 0, 0)); // negro ANSI
        assert_eq!(palette_rgb(15), (255, 255, 255)); // blanco ANSI
        assert_eq!(palette_rgb(16), (0, 0, 0)); // inicio del cubo 6×6×6
        assert_eq!(palette_rgb(231), (255, 255, 255)); // fin del cubo
        assert_eq!(palette_rgb(196), (255, 0, 0)); // rojo exacto
        assert_eq!(palette_rgb(41), (0, 215, 95)); // esmeralda
        assert_eq!(palette_rgb(37), (0, 175, 175)); // cian identidad
        assert_eq!(palette_rgb(177), (215, 135, 255)); // violeta identidad
        assert_eq!(palette_rgb(232), (8, 8, 8)); // inicio grises
        assert_eq!(palette_rgb(255), (238, 238, 238)); // fin grises
    }

    #[test]
    fn nearest_index_cuantiza_al_mas_cercano() {
        // Colores exactos de la paleta → su propio índice (en empate gana el
        // menor: el rojo puro (255,0,0) está en el 9 ANSI y en el 196 del
        // cubo; ambos renderizan igual).
        assert_eq!(nearest_index((255, 0, 0)), 9);
        assert_eq!(nearest_index((0, 215, 95)), 41);
        assert_eq!(nearest_index((128, 128, 128)), 8); // gris ANSI exacto
        assert_eq!(nearest_index((127, 127, 127)), 8); // casi exacto → sigue 8
                                                       // Empate perfecto (blanco ANSI == cubo) → gana el índice menor.
        assert_eq!(nearest_index((255, 255, 255)), 15);
        // Un verde intermedio cae en el cubo, no en grises.
        let idx = nearest_index((0, 200, 80));
        assert!((16..232).contains(&idx), "debe caer en el cubo 6×6×6");
        // Un gris casi puro prefiere la zona de grises (sin empate exacto).
        let idx = nearest_index((118, 118, 118));
        assert!((232..=255).contains(&idx), "debe caer en grises");
    }

    #[test]
    fn rampa_color_extremos_y_monotonia_aproximada() {
        let theme = DARK;
        let low = theme.usage_gradient(0.0);
        let high = theme.usage_gradient(100.0);
        // 0 % es verde oscuro y 100 % rojo: nunca al revés.
        assert_eq!(low, Color::Indexed(nearest_index(RAMP_STOPS[0])));
        assert_eq!(high, Color::Indexed(nearest_index(RAMP_STOPS[8])));
        assert_ne!(low, high);
        // La componente roja domina en el extremo alto.
        let (r, g, b) = palette_rgb(match high {
            Color::Indexed(i) => i,
            _ => panic!("debe ser indexed"),
        });
        assert!(r > g && r > b, "el 100 % debe tender a rojo");
        // Clamping: fuera de rango no paniquea.
        let _ = theme.usage_gradient(-20.0);
        let _ = theme.usage_gradient(140.0);
    }

    #[test]
    fn rampa_mono_es_escala_de_grises() {
        let theme = MONO;
        assert!(theme.mono);
        for p in [0.0, 25.0, 50.0, 75.0, 100.0] {
            if let Color::Indexed(i) = theme.usage_gradient(p) {
                let (r, g, b) = palette_rgb(i);
                // Gris puro: r == g == b (cubo neutro o zona de grises).
                assert_eq!(r, g);
                assert_eq!(g, b);
            } else {
                panic!("la variante mono solo usa indexed");
            }
        }
        // Más uso → más brillo (la jerarquía sobrevive sin color).
        let lum = |c: Color| match c {
            Color::Indexed(i) => palette_rgb(i).0,
            _ => 0,
        };
        assert!(lum(theme.usage_gradient(0.0)) < lum(theme.usage_gradient(100.0)));
    }

    #[test]
    fn theme_from_name_resuelve_mono_y_desconocidos() {
        // "mono" (en cualquier casing) fuerza la variante monocroma.
        assert!(theme_from_name("mono").mono);
        assert!(theme_from_name("MONO").mono);
        // Desconocido → oscuro (salvo NO_COLOR, que manda).
        let t = theme_from_name("no-existe");
        assert_eq!(t.mono, no_color_requested());
        if !no_color_requested() {
            assert_eq!(t.fg, DARK.fg);
        }
    }
}

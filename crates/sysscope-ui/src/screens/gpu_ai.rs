//! GPU & AI — GPUs reales (Etapa 5) + runtimes de IA (Etapa 6, pendiente).
//!
//! Panel superior **GPU**: cada dispositivo con nombre comercial (NVML o
//! `pci.ids`), fabricante, VRAM usada/total, utilización, temperatura y
//! consumo — datos de `snapshot.gpus` (recolector NVML + DRM sysfs); esta
//! pantalla nunca lee el sistema directamente. Panel inferior **Cargas de
//! IA**: marcador de posición honesto hasta la Etapa 6 (asociación
//! proceso↔GPU y detección de runtimes).
//!
//! Las GPU son pocas y informativas: sin filtro ni selección (a diferencia
//! de procesos/conexiones). `Tab` resalta el panel enfocado.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{GpuDeviceSnapshot, GpuSnapshot, GpuVendor, SystemSnapshot};

use crate::app::App;
use crate::components::{fit, fmt_bytes_compact, panel_block, render_placeholder};
use crate::layout;
use crate::themes::Theme;

/// Altura mínima del área para mostrar el panel de IA bajo el de GPUs.
const MIN_HEIGHT_SPLIT: u16 = 10;

/// Columnas de la tabla de GPUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GCol {
    Model,
    Vendor,
    Vram,
    Util,
    Temp,
    Power,
    Pci,
}

impl GCol {
    fn title(&self) -> &'static str {
        match self {
            GCol::Model => "GPU",
            GCol::Vendor => "FAB",
            GCol::Vram => "VRAM",
            GCol::Util => "UTIL",
            GCol::Temp => "TEMP",
            GCol::Power => "POT",
            GCol::Pci => "PCI",
        }
    }

    /// Ancho fijo en caracteres (0 para `Model`, que toma el resto).
    fn width(&self) -> u16 {
        match self {
            GCol::Model => 0,
            GCol::Vendor => 7,
            GCol::Vram => 12,
            GCol::Util => 5,
            GCol::Temp => 5,
            GCol::Power => 7,
            GCol::Pci => 12,
        }
    }

    /// `true` si los valores se alinean a la derecha.
    fn right(&self) -> bool {
        matches!(self, GCol::Vram | GCol::Util | GCol::Temp | GCol::Power)
    }
}

/// Selección de columnas según el ancho (la VRAM y la temperatura son las
/// métricas que nunca se ocultan: son las que justifican mirar la pantalla).
fn gpu_columns(width: u16) -> Vec<GCol> {
    use GCol::*;
    if width >= 80 {
        vec![Model, Vendor, Vram, Util, Temp, Power, Pci]
    } else if width >= 58 {
        vec![Model, Vendor, Vram, Util, Temp, Power]
    } else if width >= 34 {
        vec![Model, Vram, Temp]
    } else {
        vec![Model]
    }
}

/// Ancho de la columna `Model`: resto menos fijas y separadores.
fn model_width(cols: &[GCol], width: u16) -> u16 {
    let fixed: u16 = cols.iter().map(|c| c.width()).sum();
    let separators = cols.len().saturating_sub(1) as u16;
    width.saturating_sub(fixed + separators)
}

/// Recuento por fabricante para la línea de estado (solo los presentes,
/// en orden fijo). Función pura (testeable).
pub fn vendor_breakdown(devices: &[GpuDeviceSnapshot]) -> Vec<(&'static str, usize)> {
    let mut nvidia = 0;
    let mut amd = 0;
    let mut intel = 0;
    let mut other = 0;
    for d in devices {
        match d.vendor {
            GpuVendor::Nvidia => nvidia += 1,
            GpuVendor::Amd => amd += 1,
            GpuVendor::Intel => intel += 1,
            GpuVendor::Unknown => other += 1,
        }
    }
    let mut out = Vec::new();
    if nvidia > 0 {
        out.push(("NVIDIA", nvidia));
    }
    if amd > 0 {
        out.push(("AMD", amd));
    }
    if intel > 0 {
        out.push(("Intel", intel));
    }
    if other > 0 {
        out.push(("otros", other));
    }
    out
}

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    // Distribución adaptativa: GPUs arriba (55 %) y panel de IA abajo (45 %).
    let (gpu_area, ai_area) = if area.height < MIN_HEIGHT_SPLIT {
        (area, None)
    } else {
        let parts = layout::split_vertical(area, &[55, 45]);
        (parts[0], Some(parts[1]))
    };

    render_gpus(frame, gpu_area, snapshot, app, app.focused_panel == 0);
    if let Some(a) = ai_area {
        // Panel honesto: la detección de runtimes y la asociación
        // proceso↔GPU llegan en la Etapa 6.
        render_placeholder(
            frame,
            a,
            "Cargas de IA",
            6,
            &app.theme,
            app.focused_panel == 1,
        );
    }
}

/// Panel de GPUs: estado, cabecera y una fila por dispositivo.
fn render_gpus(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App, focused: bool) {
    let theme = &app.theme;
    let block = panel_block("GPU", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para una tabla útil: solo el borde.
    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let gpus = &snapshot.gpus;
    if !gpus.status.is_available() {
        crate::components::render_status_message(frame, inner, &gpus.status, theme);
        return;
    }

    let cols = gpu_columns(inner.width);
    let model_w = model_width(&cols, inner.width);

    // Bloque fijo: estado + cabecera (mismo patrón que la pantalla de red).
    frame.render_widget(
        Paragraph::new(vec![
            status_line(gpus, theme),
            header_line(&cols, model_w, theme),
        ]),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 2,
        },
    );

    let lines: Vec<Line<'static>> = if gpus.devices.is_empty() {
        vec![Line::from(Span::styled(
            fit("Sin GPUs detectadas", inner.width as usize, false),
            Style::default().fg(theme.dim),
        ))]
    } else {
        gpus.devices
            .iter()
            .map(|d| gpu_row(d, &cols, model_w, theme))
            .collect()
    };
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            x: inner.x,
            y: inner.y + 2,
            width: inner.width,
            height: inner.height - 2,
        },
    );
}

/// Línea de estado: recuento y desglose por fabricante.
fn status_line(gpus: &GpuSnapshot, theme: &Theme) -> Line<'static> {
    let n = gpus.devices.len();
    let mut spans = vec![
        Span::styled(
            format!(" {n} "),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if n == 1 { "GPU" } else { "GPUs" },
            Style::default().fg(theme.fg),
        ),
    ];
    for (label, count) in vendor_breakdown(&gpus.devices) {
        spans.push(Span::styled(
            format!(" · {label} {count}"),
            Style::default().fg(theme.dim),
        ));
    }
    Line::from(spans)
}

/// Cabecera de la tabla.
fn header_line(cols: &[GCol], model_w: u16, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let w = if *col == GCol::Model {
            model_w as usize
        } else {
            col.width() as usize
        };
        spans.push(Span::styled(
            fit(col.title(), w, col.right()),
            Style::default().fg(theme.dim).add_modifier(Modifier::BOLD),
        ));
    }
    Line::from(spans)
}

/// Fila de un dispositivo GPU.
fn gpu_row(d: &GpuDeviceSnapshot, cols: &[GCol], model_w: u16, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let w = if *col == GCol::Model {
            model_w as usize
        } else {
            col.width() as usize
        };
        let (text, style) = gpu_cell(*col, d, theme);
        spans.push(Span::styled(fit(&text, w, col.right()), style));
    }
    Line::from(spans)
}

/// Contenido y estilo de una celda.
fn gpu_cell(col: GCol, d: &GpuDeviceSnapshot, theme: &Theme) -> (String, Style) {
    let fg = Style::default().fg(theme.fg);
    let dim = Style::default().fg(theme.dim);
    match col {
        GCol::Model => {
            if d.status.is_available() {
                (d.name.clone(), fg)
            } else {
                (format!("{} (sin datos)", d.name), dim)
            }
        }
        GCol::Vendor => (
            crate::components::gpu_vendor_label(d.vendor).to_string(),
            dim,
        ),
        GCol::Vram => match (d.vram_used, d.vram_total) {
            (Some(used), Some(total)) => (
                format!("{}/{}", fmt_bytes_compact(used), fmt_bytes_compact(total)),
                fg,
            ),
            (None, Some(total)) => (fmt_bytes_compact(total), fg),
            _ => ("—".to_string(), dim),
        },
        GCol::Util => match d.utilization {
            Some(u) => (
                format!("{u:.0}%"),
                Style::default().fg(theme.usage_color(u)),
            ),
            None => ("—".to_string(), dim),
        },
        GCol::Temp => match d.temperature_c {
            Some(t) => {
                let color = if t >= 85.0 {
                    theme.critical
                } else if t >= 70.0 {
                    theme.warning
                } else {
                    theme.fg
                };
                (format!("{t:.0}°C"), Style::default().fg(color))
            }
            None => ("—".to_string(), dim),
        },
        GCol::Power => match d.power_watts {
            Some(w) => (format!("{w:.1}W"), fg),
            None => ("—".to_string(), dim),
        },
        GCol::Pci => (d.id.clone(), dim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::MetricStatus;

    fn gpu(vendor: GpuVendor, name: &str) -> GpuDeviceSnapshot {
        GpuDeviceSnapshot {
            id: "0000:04:00.0".to_string(),
            name: name.to_string(),
            vendor,
            vram_total: Some(2 << 30),
            vram_used: Some(1 << 30),
            utilization: Some(42.0),
            temperature_c: Some(55.0),
            power_watts: Some(12.5),
            status: MetricStatus::Available,
            processes: Vec::new(),
        }
    }

    #[test]
    fn el_desglose_por_fabricante_solo_lista_presentes() {
        let devices = vec![
            gpu(GpuVendor::Nvidia, "Tesla P100"),
            gpu(GpuVendor::Amd, "Radeon"),
            gpu(GpuVendor::Intel, "UHD"),
        ];
        assert_eq!(
            vendor_breakdown(&devices),
            vec![("NVIDIA", 1), ("AMD", 1), ("Intel", 1)]
        );
        // Sin dispositivos: desglose vacío.
        assert!(vendor_breakdown(&[]).is_empty());
        // Varios del mismo fabricante se acumulan.
        let devices = vec![
            gpu(GpuVendor::Nvidia, "a"),
            gpu(GpuVendor::Nvidia, "b"),
            gpu(GpuVendor::Unknown, "c"),
        ];
        assert_eq!(
            vendor_breakdown(&devices),
            vec![("NVIDIA", 2), ("otros", 1)]
        );
    }

    #[test]
    fn las_columnas_se_adaptan_al_ancho() {
        assert_eq!(gpu_columns(100).len(), 7);
        assert_eq!(gpu_columns(70).len(), 6);
        assert_eq!(gpu_columns(40).len(), 3);
        assert_eq!(gpu_columns(20).len(), 1);
        // El ancho del modelo nunca paniquea en anchos raros.
        let cols = gpu_columns(20);
        let w = model_width(&cols, 20);
        assert!(w <= 20);
        let tiny = gpu_columns(18);
        assert!(model_width(&tiny, 18) <= 18);
    }

    #[test]
    fn las_celdas_formatean_valores_reales() {
        let d = gpu(GpuVendor::Nvidia, "Tesla P100-PCIE-16GB");
        let (vram, _) = gpu_cell(GCol::Vram, &d, &crate::themes::DARK);
        assert_eq!(vram, "1.0G/2.0G");
        let (temp, _) = gpu_cell(GCol::Temp, &d, &crate::themes::DARK);
        assert_eq!(temp, "55°C");
        let (power, _) = gpu_cell(GCol::Power, &d, &crate::themes::DARK);
        assert_eq!(power, "12.5W");
        let (util, _) = gpu_cell(GCol::Util, &d, &crate::themes::DARK);
        assert_eq!(util, "42%");
        // Métricas ausentes: guion largo (nunca un «0» engañoso).
        let mut sin_datos = gpu(GpuVendor::Amd, "x");
        sin_datos.vram_total = None;
        sin_datos.vram_used = None;
        sin_datos.temperature_c = None;
        let (v, _) = gpu_cell(GCol::Vram, &sin_datos, &crate::themes::DARK);
        assert_eq!(v, "—");
        let (t, _) = gpu_cell(GCol::Temp, &sin_datos, &crate::themes::DARK);
        assert_eq!(t, "—");
    }
}

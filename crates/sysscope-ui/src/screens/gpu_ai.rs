//! GPU & AI — GPUs reales (Etapa 5) + cargas de IA (Etapa 6).
//!
//! Panel superior **GPU**: cada dispositivo con nombre comercial (NVML o
//! `pci.ids`), fabricante, VRAM usada/total, utilización, temperatura y
//! consumo — datos de `snapshot.gpus` (recolector NVML + DRM sysfs). Panel
//! inferior **Cargas de IA**: procesos identificados como runtimes conocidos
//! (llama.cpp, Ollama, vLLM, PyTorch, TensorRT) mediante firmas sobre
//! `comm`/`cmdline` (`sysscope-ai`), con la asociación proceso↔GPU por
//! descriptores abiertos y la VRAM por proceso (NVIDIA vía NVML) — datos de
//! `snapshot.ai`. Esta pantalla nunca lee el sistema directamente.
//!
//! Las GPU son pocas y informativas: sin filtro ni selección (a diferencia
//! de procesos/conexiones). `Tab` resalta el panel enfocado.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{
    AiSnapshot, AiWorkload, GpuDeviceSnapshot, GpuSnapshot, GpuVendor, SystemSnapshot,
};

use crate::app::App;
use crate::components::{fit, fmt_bytes_compact, panel_block};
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
        render_ai_workloads(frame, a, snapshot, app, app.focused_panel == 1);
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

// ---------------------------------------------------------------------------
// Panel «Cargas de IA» (Etapa 6): runtimes detectados por `sysscope-ai`,
// asociación proceso↔GPU y VRAM por proceso (NVIDIA vía NVML).
// ---------------------------------------------------------------------------

/// Columnas de la tabla de cargas de IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AICol {
    Runtime,
    Pid,
    Process,
    User,
    Gpu,
    Vram,
    Cont,
}

impl AICol {
    fn title(&self) -> &'static str {
        match self {
            AICol::Runtime => "RUNTIME",
            AICol::Pid => "PID",
            AICol::Process => "PROCESO",
            AICol::User => "USUARIO",
            AICol::Gpu => "GPU",
            AICol::Vram => "VRAM",
            AICol::Cont => "CONT",
        }
    }

    /// Ancho fijo en caracteres (0 para `Gpu`, que toma el resto cuando está
    /// presente; `Process` es la columna flexible en el nivel más estrecho).
    fn width(&self) -> u16 {
        match self {
            AICol::Runtime => 9, // «llama.cpp» es la etiqueta más larga
            AICol::Pid => 6,
            // `comm` ya viene truncado a 15 caracteres por el kernel.
            AICol::Process => 15,
            AICol::User => 10,
            AICol::Gpu => 0,
            AICol::Vram => 9,
            AICol::Cont => 12,
        }
    }

    /// `true` si los valores se alinean a la derecha.
    fn right(&self) -> bool {
        matches!(self, AICol::Pid | AICol::Vram)
    }
}

/// Selección de columnas según el ancho. El runtime y el PID nunca se
/// ocultan (identidad de la fila); la GPU se oculta antes que el usuario.
fn ai_columns(width: u16) -> Vec<AICol> {
    use AICol::*;
    if width >= 90 {
        vec![Runtime, Pid, Process, User, Gpu, Vram, Cont]
    } else if width >= 66 {
        vec![Runtime, Pid, Process, User, Gpu, Vram]
    } else if width >= 48 {
        vec![Runtime, Pid, Process, Gpu]
    } else if width >= 30 {
        vec![Runtime, Pid, Process]
    } else {
        vec![Runtime, Pid]
    }
}

/// Columna que toma el ancho restante: `Gpu` cuando está (los nombres de
/// dispositivo son largos) y `Process` en el nivel más estrecho de tabla.
fn ai_flex_col(cols: &[AICol]) -> Option<AICol> {
    if cols.contains(&AICol::Gpu) {
        Some(AICol::Gpu)
    } else if cols.contains(&AICol::Process) {
        Some(AICol::Process)
    } else {
        None
    }
}

/// Ancho de la columna flexible: resto menos fijas y separadores.
fn ai_flex_width(cols: &[AICol], width: u16) -> u16 {
    let Some(flex) = ai_flex_col(cols) else {
        return 0;
    };
    let fixed: u16 = cols
        .iter()
        .map(|c| if *c == flex { 0 } else { c.width() })
        .sum();
    let separators = cols.len().saturating_sub(1) as u16;
    width.saturating_sub(fixed + separators)
}

/// Datos de visualización de una carga: nombre de la GPU (unión por BDF con
/// el snapshot), VRAM del proceso (NVIDIA vía NVML) y si el dispositivo se
/// encontró. Unión pura (testeable): sin GPU conocida, guion largo honesto.
pub fn gpu_display(w: &AiWorkload, gpus: &GpuSnapshot) -> (String, Option<u64>, bool) {
    let Some(bdf) = &w.gpu else {
        return ("—".to_string(), None, false);
    };
    match gpus.devices.iter().find(|d| &d.id == bdf) {
        Some(d) => {
            let vram = d
                .processes
                .iter()
                .find(|p| p.pid == w.pid)
                .and_then(|p| p.memory_bytes);
            (d.name.clone(), vram, true)
        }
        // Enlace conocido pero el dispositivo no está en el snapshot
        // (p. ej. la GPU desapareció): se muestra la BDF honestamente.
        None => (bdf.clone(), None, false),
    }
}

/// Panel de cargas de IA: estado, cabecera y una fila por carga detectada.
fn render_ai_workloads(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block("Cargas de IA", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para una tabla útil: solo el borde.
    if inner.width < 18 || inner.height < 3 {
        return;
    }

    let ai = &snapshot.ai;
    if !ai.status.is_available() {
        crate::components::render_status_message(frame, inner, &ai.status, theme);
        return;
    }

    let cols = ai_columns(inner.width);
    let flex_w = ai_flex_width(&cols, inner.width);

    // Bloque fijo: estado + cabecera (mismo patrón que el panel de GPU).
    frame.render_widget(
        Paragraph::new(vec![
            ai_status_line(ai, theme),
            ai_header_line(&cols, flex_w, theme),
        ]),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 2,
        },
    );

    let lines: Vec<Line<'static>> = if ai.workloads.is_empty() {
        vec![
            Line::from(Span::styled(
                fit("Sin cargas de IA detectadas", inner.width as usize, false),
                Style::default().fg(theme.dim),
            )),
            Line::from(Span::styled(
                fit(
                    "(llama.cpp, Ollama, vLLM, PyTorch, TensorRT)",
                    inner.width as usize,
                    false,
                ),
                Style::default().fg(theme.dim),
            )),
        ]
    } else {
        ai.workloads
            .iter()
            .map(|load| ai_row(load, &cols, flex_w, &snapshot.gpus, theme))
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

/// Línea de estado: recuento de cargas (el desglose por runtime vive en la
/// propia columna RUNTIME, que nunca se oculta).
fn ai_status_line(ai: &AiSnapshot, theme: &Theme) -> Line<'static> {
    let n = ai.workloads.len();
    Line::from(vec![
        Span::styled(
            format!(" {n} "),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if n == 1 {
                "carga de IA"
            } else {
                "cargas de IA"
            },
            Style::default().fg(theme.fg),
        ),
    ])
}

/// Cabecera de la tabla de cargas.
fn ai_header_line(cols: &[AICol], flex_w: u16, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let w = if Some(*col) == ai_flex_col(cols) {
            flex_w as usize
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

/// Fila de una carga de IA.
fn ai_row(
    load: &AiWorkload,
    cols: &[AICol],
    flex_w: u16,
    gpus: &GpuSnapshot,
    theme: &Theme,
) -> Line<'static> {
    let (gpu_text, vram, gpu_known) = gpu_display(load, gpus);
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(" "));
        }
        let w = if Some(*col) == ai_flex_col(cols) {
            flex_w as usize
        } else {
            col.width() as usize
        };
        let (text, style) = ai_cell(*col, load, &gpu_text, vram, gpu_known, theme);
        spans.push(Span::styled(fit(&text, w, col.right()), style));
    }
    Line::from(spans)
}

/// Contenido y estilo de una celda de carga.
fn ai_cell(
    col: AICol,
    load: &AiWorkload,
    gpu_text: &str,
    vram: Option<u64>,
    gpu_known: bool,
    theme: &Theme,
) -> (String, Style) {
    let fg = Style::default().fg(theme.fg);
    let dim = Style::default().fg(theme.dim);
    match col {
        AICol::Runtime => (
            load.runtime.label().to_string(),
            Style::default().fg(theme.accent),
        ),
        AICol::Pid => (load.pid.to_string(), dim),
        AICol::Process => (load.name.clone(), fg),
        AICol::User => (load.user.clone(), dim),
        AICol::Gpu => (gpu_text.to_string(), if gpu_known { fg } else { dim }),
        AICol::Vram => match vram {
            Some(m) => (fmt_bytes_compact(m), fg),
            None => ("—".to_string(), dim),
        },
        AICol::Cont => match &load.container {
            // La etiqueta llega como `<runtime>:<id>` (p. ej.
            // `docker:23a3ff90bc8e`): la columna muestra solo el id —la
            // etiqueta completa se ve en el detalle de la pantalla de
            // Procesos—.
            Some(c) => (
                c.split_once(':').map(|(_, id)| id).unwrap_or(c).to_string(),
                dim,
            ),
            None => ("—".to_string(), dim),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::{MetricStatus, RuntimeKind};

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

    // --- Panel de cargas de IA (Etapa 6) -----------------------------------

    fn carga(pid: u32, runtime: RuntimeKind, gpu: Option<&str>) -> AiWorkload {
        AiWorkload {
            pid,
            name: "ollama".to_string(),
            user: "dev".to_string(),
            runtime,
            container: None,
            gpu: gpu.map(str::to_string),
        }
    }

    fn gpus_con_proceso() -> GpuSnapshot {
        let mut d = gpu(GpuVendor::Nvidia, "Tesla P100-PCIE-16GB");
        d.id = "0000:05:00.0".to_string();
        d.processes = vec![sysscope_core::models::GpuProcess {
            pid: 4242,
            name: "ollama".to_string(),
            memory_bytes: Some(8 << 30),
            process_type: Some("compute".to_string()),
        }];
        GpuSnapshot {
            status: MetricStatus::Available,
            devices: vec![d],
        }
    }

    #[test]
    fn las_columnas_de_ia_se_adaptan_al_ancho() {
        use AICol::*;
        assert_eq!(
            ai_columns(100),
            vec![Runtime, Pid, Process, User, Gpu, Vram, Cont]
        );
        assert_eq!(ai_columns(70), vec![Runtime, Pid, Process, User, Gpu, Vram]);
        assert_eq!(ai_columns(50), vec![Runtime, Pid, Process, Gpu]);
        assert_eq!(ai_columns(35), vec![Runtime, Pid, Process]);
        assert_eq!(ai_columns(20), vec![Runtime, Pid]);
        // La columna flexible nunca paniquea en anchos raros y la fila
        // completa cabe siempre en el área.
        for width in [18u16, 20, 30, 35, 48, 66, 90, 120] {
            let cols = ai_columns(width);
            let flex = ai_flex_width(&cols, width);
            let total: u16 = cols
                .iter()
                .map(|c| {
                    if Some(*c) == ai_flex_col(&cols) {
                        flex
                    } else {
                        c.width()
                    }
                })
                .sum::<u16>()
                + cols.len().saturating_sub(1) as u16;
            assert!(total <= width, "fila de {total} > {width} columnas");
        }
    }

    #[test]
    fn gpu_display_hace_join_con_el_snapshot() {
        let gpus = gpus_con_proceso();
        // Carga con GPU conocida y proceso NVML: nombre + VRAM.
        let w = carga(4242, RuntimeKind::Ollama, Some("0000:05:00.0"));
        let (text, vram, known) = gpu_display(&w, &gpus);
        assert_eq!(text, "Tesla P100-PCIE-16GB");
        assert_eq!(vram, Some(8 << 30));
        assert!(known);
        // GPU conocida pero sin entrada de proceso: VRAM honesta `None`.
        let w = carga(999, RuntimeKind::Ollama, Some("0000:05:00.0"));
        let (_, vram, known) = gpu_display(&w, &gpus);
        assert_eq!(vram, None);
        assert!(known);
        // Enlace a un dispositivo que ya no está en el snapshot: BDF a la vista.
        let w = carga(1, RuntimeKind::Vllm, Some("0000:99:00.0"));
        let (text, vram, known) = gpu_display(&w, &gpus);
        assert_eq!(text, "0000:99:00.0");
        assert_eq!(vram, None);
        assert!(!known);
        // Sin asociación: guion largo.
        let w = carga(1, RuntimeKind::Pytorch, None);
        let (text, vram, known) = gpu_display(&w, &gpus);
        assert_eq!(text, "—");
        assert_eq!(vram, None);
        assert!(!known);
    }

    #[test]
    fn las_celdas_de_la_carga_formatean_valores() {
        let theme = &crate::themes::DARK;
        let gpus = gpus_con_proceso();
        let mut w = carga(4242, RuntimeKind::Llamacpp, Some("0000:05:00.0"));
        w.container = Some("container:abc123def456".to_string());
        let (runtime, _) = ai_cell(AICol::Runtime, &w, "", None, false, theme);
        assert_eq!(runtime, "llama.cpp");
        let (cont, _) = ai_cell(AICol::Cont, &w, "", None, false, theme);
        assert_eq!(cont, "abc123def456"); // solo el id, sin prefijo
                                          // Etiqueta real de Docker: mismo tratamiento (solo el id).
        let mut docker = w.clone();
        docker.container = Some("docker:23a3ff90bc8e".to_string());
        let (cont, _) = ai_cell(AICol::Cont, &docker, "", None, false, theme);
        assert_eq!(cont, "23a3ff90bc8e");
        let mut sin_cont = w.clone();
        sin_cont.container = None;
        let (cont, _) = ai_cell(AICol::Cont, &sin_cont, "", None, false, theme);
        assert_eq!(cont, "—");
        let (vram, _) = ai_cell(AICol::Vram, &w, "", Some(8 << 30), true, theme);
        assert_eq!(vram, "8.0G");
        let (vram, _) = ai_cell(AICol::Vram, &w, "", None, false, theme);
        assert_eq!(vram, "—");
        let (pid, _) = ai_cell(AICol::Pid, &w, "", None, false, theme);
        assert_eq!(pid, "4242");
        // La fila entera se construye sin pánico en todos los niveles.
        for width in [20u16, 35, 50, 70, 100] {
            let cols = ai_columns(width);
            let flex = ai_flex_width(&cols, width);
            let row = ai_row(&w, &cols, flex, &gpus, theme);
            assert!(!row.spans.is_empty());
        }
    }
}

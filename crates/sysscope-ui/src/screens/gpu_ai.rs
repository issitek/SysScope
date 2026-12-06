//! GPU & AI — GPUs reales (Etapa 5) + cargas de IA (Etapa 6).
//!
//! Pantalla estrella: **tarjetas por GPU** con nombre comercial (NVML o
//! `pci.ids`), LED de actividad, gráfico braille de utilización en violeta
//! (color de identidad para GPU), estadísticas (uso, temperatura, consumo) y
//! barra degradada de VRAM — datos de `snapshot.gpus` (recolector NVML + DRM
//! sysfs). Panel inferior **Cargas de IA**: procesos identificados como
//! runtimes conocidos (llama.cpp, Ollama, vLLM, PyTorch, TensorRT) mediante
//! firmas sobre `comm`/`cmdline` (`sysscope-ai`), con la asociación
//! proceso↔GPU por descriptores abiertos y la VRAM por proceso (NVIDIA vía
//! NVML) — datos de `snapshot.ai`. Esta pantalla nunca lee el sistema
//! directamente.
//!
//! Las tarjetas son de solo visualización (las GPU son pocas e informativas);
//! `Tab` enfoca el panel de cargas de IA. Sin espacio para tarjetas, un
//! fallback compacto muestra una fila por dispositivo.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{
    AiSnapshot, AiWorkload, GpuDeviceSnapshot, GpuSnapshot, GpuVendor, SystemSnapshot,
};

use crate::app::App;
use crate::components::{
    draw_usage_bar, fit, fmt_bytes_compact, gpu_vendor_label, panel_block, render_series, NA,
};
use crate::layout;
use crate::themes::Theme;

/// Altura mínima del área para mostrar el panel de IA bajo el de GPUs.
const MIN_HEIGHT_SPLIT: u16 = 10;

/// Ancho mínimo por tarjeta (con borde) para el reparto lado a lado.
const MIN_CARD_W: u16 = 26;

/// Tope de altura del gráfico de utilización dentro de la tarjeta (las
/// tarjetas crecen hasta ~17 filas útiles en terminales de 45 líneas).
const MAX_CARD_GRAPH: u16 = 16;

/// Reparto porcentual de las tarjetas: base igual y el residuo a la última
/// (la suma es siempre 100; sin huecos ni desbordes). Función pura (testeable).
pub fn gpu_card_ratios(n: usize) -> Vec<u8> {
    let n = n.max(1);
    let base = (100 / n) as u16;
    let mut v = vec![base as u8; n];
    let rem = 100 - base * n as u16;
    v[n - 1] = (base + rem) as u8;
    v
}

/// Textos de las estadísticas de una GPU (función pura, testeable): uso,
/// temperatura y consumo. Lo no disponible es «N/A» (nunca un «0» falso).
pub fn gpu_stat_texts(d: &GpuDeviceSnapshot) -> (String, String, String) {
    let util = d
        .utilization
        .map(|u| format!("{u:.0}%"))
        .unwrap_or_else(|| NA.to_string());
    let temp = d
        .temperature_c
        .map(|t| format!("{t:.0}°C"))
        .unwrap_or_else(|| NA.to_string());
    let power = d
        .power_watts
        .map(|w| format!("{w:.1}W"))
        .unwrap_or_else(|| NA.to_string());
    (util, temp, power)
}

/// Texto de VRAM usada/total, o `None` si no hay dato (la tarjeta muestra
/// «VRAM N/A» en gris).
pub fn gpu_vram_text(d: &GpuDeviceSnapshot) -> Option<String> {
    match (d.vram_used, d.vram_total) {
        (Some(used), Some(total)) if total > 0 => Some(format!(
            "{}/{}",
            fmt_bytes_compact(used),
            fmt_bytes_compact(total)
        )),
        _ => None,
    }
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
    // Distribución adaptativa: tarjetas de GPU arriba (55 %) y panel de IA
    // abajo (45 %).
    let (gpu_area, ai_area) = if area.height < MIN_HEIGHT_SPLIT {
        (area, None)
    } else {
        let parts = layout::split_vertical(area, &[55, 45]);
        (parts[0], Some(parts[1]))
    };

    render_gpus(frame, gpu_area, snapshot, app);
    if let Some(a) = ai_area {
        render_ai_workloads(frame, a, snapshot, app, app.focused_panel == 0);
    }
}

/// Panel de GPUs: línea de estado + tarjetas (o fallback compacto). Las
/// tarjetas son de solo visualización: `Tab` enfoca el panel de IA.
fn render_gpus(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("GPU", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para un panel útil: solo el borde.
    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let gpus = &snapshot.gpus;
    if !gpus.status.is_available() {
        crate::components::render_status_message(frame, inner, &gpus.status, theme);
        return;
    }

    // Línea de estado fija: recuento y desglose por fabricante.
    frame.render_widget(
        Paragraph::new(status_line(gpus, theme)),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );
    let cards_area = Rect {
        x: inner.x,
        y: inner.y + 1,
        width: inner.width,
        height: inner.height - 1,
    };

    if gpus.devices.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                fit("Sin GPU detectadas", cards_area.width as usize, false),
                Style::default().fg(theme.dim),
            ))),
            cards_area,
        );
        return;
    }

    let n = gpus.devices.len();
    if cards_area.height < 3 || cards_area.width < n as u16 * MIN_CARD_W {
        // Sin espacio para tarjetas legibles: una fila compacta por dispositivo.
        render_gpu_fallback(frame, cards_area, gpus, app);
        return;
    }
    let cards = layout::split_horizontal(cards_area, &gpu_card_ratios(n));
    for (i, card) in cards.iter().enumerate().take(n) {
        render_gpu_card(frame, *card, &gpus.devices[i], app, i);
    }
}

/// Tarjeta de una GPU: LED de actividad + nombre, gráfico braille de
/// utilización (violeta, escala 0–100 %), estadísticas y barra degradada de
/// VRAM ancladas abajo. El gráfico crece con la tarjeta (tope
/// [`MAX_CARD_GRAPH`]).
fn render_gpu_card(frame: &mut Frame, area: Rect, d: &GpuDeviceSnapshot, app: &App, index: usize) {
    let theme = &app.theme;
    let title = format!(
        "GPU {} · {} · {}",
        index + 1,
        gpu_vendor_label(d.vendor),
        d.id
    );
    let block = panel_block(&title, theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 10 || inner.height < 2 {
        return;
    }
    let w = inner.width;

    // Fila 0: LED de actividad + nombre comercial (violeta de identidad GPU).
    let active = d.utilization.is_some_and(|u| u > 0.0);
    let (led, led_color) = if active {
        ("●", theme.secondary)
    } else {
        ("○", theme.faint)
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(led, Style::default().fg(led_color)),
            Span::styled(
                fit(&format!(" {}", d.name), w as usize, false),
                Style::default().fg(theme.secondary),
            ),
        ])),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );

    // Finales anclados abajo: estadísticas y barra de VRAM.
    let with_bar = inner.height >= 3;
    let stats_y = if with_bar {
        inner.y + inner.height - 2
    } else {
        inner.y + inner.height - 1
    };
    frame.render_widget(
        Paragraph::new(stats_line(d, app)),
        Rect {
            x: inner.x,
            y: stats_y,
            width: inner.width,
            height: 1,
        },
    );
    if with_bar {
        render_vram_bar(
            frame,
            d,
            app,
            Rect {
                x: inner.x,
                y: inner.y + inner.height - 1,
                width: inner.width,
                height: 1,
            },
        );
    }

    // Centro: gráfico braille de utilización (historial acotado por GPU).
    let graph_h = stats_y.saturating_sub(inner.y + 1).min(MAX_CARD_GRAPH);
    if graph_h > 0 {
        let hist: Vec<u64> = app
            .gpu_util_history
            .get(&d.id)
            .map(|h| h.iter().copied().collect())
            .unwrap_or_default();
        if !hist.is_empty() {
            let lines = render_series(
                app.graphics,
                &hist,
                w as usize,
                graph_h as usize,
                100,
                Style::default().fg(theme.secondary),
            );
            frame.render_widget(
                Paragraph::new(lines),
                Rect {
                    x: inner.x,
                    y: inner.y + 1,
                    width: inner.width,
                    height: graph_h,
                },
            );
        }
    }
}

/// Línea de estadísticas: uso (rampa suavizada por EMA), temperatura
/// (umbral semántico: ≥85 crítico, ≥70 aviso) y consumo. Ausente → «N/A»
/// gris.
fn stats_line(d: &GpuDeviceSnapshot, app: &App) -> Line<'static> {
    let theme = &app.theme;
    let (util, temp, power) = gpu_stat_texts(d);
    let util_color = d
        .utilization
        .map(|u| theme.usage_gradient(app.color_value(&format!("gpu:{}", d.id), u)))
        .unwrap_or(theme.dim);
    let temp_color = match d.temperature_c {
        Some(t) if t >= 85.0 => theme.critical,
        Some(t) if t >= 70.0 => theme.warning,
        Some(_) => theme.fg,
        None => theme.dim,
    };
    let power_color = if d.power_watts.is_some() {
        theme.fg
    } else {
        theme.dim
    };
    let dim = Style::default().fg(theme.dim);
    Line::from(vec![
        Span::styled(format!(" {util}"), Style::default().fg(util_color)),
        Span::styled(" · ", dim),
        Span::styled(temp, Style::default().fg(temp_color)),
        Span::styled(" · ", dim),
        Span::styled(power, Style::default().fg(power_color)),
    ])
}

/// Barra degradada de VRAM con etiqueta; sin dato, «VRAM N/A» gris.
fn render_vram_bar(frame: &mut Frame, d: &GpuDeviceSnapshot, app: &App, area: Rect) {
    let theme = &app.theme;
    if let (Some(used), Some(total)) = (d.vram_used, d.vram_total) {
        if total > 0 {
            let pct = (used as f32 / total as f32) * 100.0;
            let label = match gpu_vram_text(d) {
                Some(t) => format!("VRAM {t} ({pct:.0}%)"),
                None => format!("VRAM ({pct:.0}%)"),
            };
            draw_usage_bar(frame, area, pct, label, theme);
            return;
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" VRAM {NA}"),
            Style::default().fg(theme.dim),
        ))),
        area,
    );
}

/// Fallback compacto: una fila por dispositivo (nombre + estadísticas) cuando
/// no hay espacio para tarjetas legibles.
fn render_gpu_fallback(frame: &mut Frame, area: Rect, gpus: &GpuSnapshot, app: &App) {
    let theme = &app.theme;
    let lines: Vec<Line> = gpus
        .devices
        .iter()
        .take(area.height as usize)
        .map(|d| {
            let (util, temp, power) = gpu_stat_texts(d);
            let vram = gpu_vram_text(d).unwrap_or_else(|| NA.to_string());
            Line::from(vec![
                Span::styled(
                    fit(&d.name, 22, false),
                    Style::default().fg(theme.secondary),
                ),
                Span::styled(
                    format!(" · {util} · {vram} · {temp} · {power}"),
                    Style::default().fg(theme.fg),
                ),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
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
/// encontró. Unión pura (testeable): sin GPU conocida, «N/A» honesto.
pub fn gpu_display(w: &AiWorkload, gpus: &GpuSnapshot) -> (String, Option<u64>, bool) {
    let Some(bdf) = &w.gpu else {
        return (NA.to_string(), None, false);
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

    // Bloque fijo: estado + cabecera.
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
            None => (NA.to_string(), dim),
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
            None => (NA.to_string(), dim),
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
    fn las_tarjetas_se_reparten_el_ancho_exacto() {
        // Suma siempre 100 (sin huecos) para 1..=8 tarjetas.
        for n in 1..=8 {
            let ratios = gpu_card_ratios(n);
            assert_eq!(ratios.len(), n);
            let sum: u16 = ratios.iter().map(|&r| r as u16).sum();
            assert_eq!(sum, 100, "n={n}");
            // Ninguna tarjeta por debajo del mínimo legible con el reparto.
            assert!(ratios.iter().all(|&r| r >= 12), "n={n}");
        }
        // n=0 se comporta como 1 (nunca paniquea).
        assert_eq!(gpu_card_ratios(0), vec![100]);
    }

    #[test]
    fn las_estadisticas_formatean_valores_reales() {
        let d = gpu(GpuVendor::Nvidia, "Tesla P100-PCIE-16GB");
        let (util, temp, power) = gpu_stat_texts(&d);
        assert_eq!(util, "42%");
        assert_eq!(temp, "55°C");
        assert_eq!(power, "12.5W");
        assert_eq!(gpu_vram_text(&d).as_deref(), Some("1.0G/2.0G"));
        // Métricas ausentes: «N/A» (nunca un «0» engañoso).
        let mut sin_datos = gpu(GpuVendor::Amd, "x");
        sin_datos.vram_total = None;
        sin_datos.vram_used = None;
        sin_datos.temperature_c = None;
        sin_datos.utilization = None;
        sin_datos.power_watts = None;
        let (util, temp, power) = gpu_stat_texts(&sin_datos);
        assert_eq!(util, "N/A");
        assert_eq!(temp, "N/A");
        assert_eq!(power, "N/A");
        assert_eq!(gpu_vram_text(&sin_datos), None);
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
        // Sin asociación: «N/A» honesto.
        let w = carga(1, RuntimeKind::Pytorch, None);
        let (text, vram, known) = gpu_display(&w, &gpus);
        assert_eq!(text, "N/A");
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
        assert_eq!(cont, "N/A");
        let (vram, _) = ai_cell(AICol::Vram, &w, "", Some(8 << 30), true, theme);
        assert_eq!(vram, "8.0G");
        let (vram, _) = ai_cell(AICol::Vram, &w, "", None, false, theme);
        assert_eq!(vram, "N/A");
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

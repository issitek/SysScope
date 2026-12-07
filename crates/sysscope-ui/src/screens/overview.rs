//! Overview — resumen ejecutivo: CPU, memoria, red, disco, GPU y top de
//! procesos con la identidad visual «Cyber Operations».
//!
//! Layout adaptativo en tres niveles ([`tier_for`]): **Full** (CPU|MEM,
//! NET|DISK|GPU y top de procesos), **Medium** (igual sin la fila de top de
//! procesos) y **Small** (solo CPU y memoria apiladas). Los mini-paneles son
//! de solo visualización: no participan en el foco de Tab (`panel_count` = 2).
//!
//! Elementos visuales: barras de degradado por celda para las magnitudes,
//! gráficos braille con línea base y escala (0–100 % en CPU/MEM; auto-escala
//! con leyenda en Red), violeta de identidad para GPU y micrográficos de CPU
//! en el top de procesos. Con alertas críticas activas, una banda contextual
//! de una línea ocupa la fila superior: resaltar, no decorar.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{
    Alert, AlertSeverity, AlertState, FileSystemSnapshot, GpuDeviceSnapshot, MemorySnapshot,
    MetricStatus, NetworkSnapshot, PowerSource, ProcessInfo, SystemSnapshot,
};

use crate::app::App;
use crate::components::{
    draw_cores_grid, draw_usage_bar, fit, fmt_bytes, fmt_bytes_compact, fmt_rate, fmt_uptime,
    fmt_watts, panel_block, render_baseline, render_series, render_status_message,
    sparkline_string, usage_bar_spans, NA,
};
use crate::layout;
use crate::themes::Theme;

// ---------------------------------------------------------------------------
// Niveles de layout adaptativo
// ---------------------------------------------------------------------------

/// Nivel de layout de la Overview según el tamaño del terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverviewTier {
    /// Completo: CPU|MEM, NET|DISK|GPU y top de procesos.
    Full,
    /// Medio: CPU|MEM y NET|DISK|GPU (sin fila de top de procesos).
    Medium,
    /// Reducido: solo CPU y memoria, apiladas.
    Small,
}

/// Ancho mínimo (cuerpo) para que los mini-paneles sean legibles (3 en fila).
const MIN_W_MINI: u16 = 100;
/// Altura mínima (cuerpo) para la fila de paneles (bajo eso: CPU+MEM).
const MIN_H_PANELS: u16 = 22;
/// Altura mínima (cuerpo) para añadir la fila del top de procesos.
const MIN_H_TOP: u16 = 27;

/// Determina el nivel de layout a partir del área del cuerpo (pura, testeable).
pub fn tier_for(width: u16, height: u16) -> OverviewTier {
    if height < MIN_H_PANELS || width < MIN_W_MINI {
        OverviewTier::Small
    } else if height >= MIN_H_TOP {
        OverviewTier::Full
    } else {
        OverviewTier::Medium
    }
}

/// Alertas críticas activas (para la banda contextual de la Overview).
fn active_criticals(snapshot: &SystemSnapshot) -> Vec<&Alert> {
    snapshot
        .alerts
        .iter()
        .filter(|a| a.severity == AlertSeverity::Critical && a.state == AlertState::Active)
        .collect()
}

/// Banda contextual de alertas críticas: una sola línea en rojo sobre fondo
/// rojo oscuro. Elegante y siempre visible: no pinta la pantalla de rojo.
fn render_alert_banner(frame: &mut Frame, area: Rect, criticals: &[&Alert], app: &App) {
    let theme = &app.theme;
    let mut text = String::from("⚠ CRÍTICO");
    for a in criticals {
        text.push_str(&format!(" · {}: {}", a.title, a.message));
    }
    let line = Line::from(Span::styled(
        fit(&text, area.width as usize, false),
        Style::default()
            .fg(theme.critical)
            // Rojo oscuro de fondo (52): alerta presente sin neón.
            .bg(Color::Indexed(52))
            .add_modifier(Modifier::BOLD),
    ));
    frame.render_widget(Paragraph::new(line), area);
}

/// Renderiza la Overview según el nivel adaptativo. Si hay alertas críticas
/// activas, una banda de una línea ocupa la fila superior del cuerpo.
pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let criticals = active_criticals(snapshot);
    let (body, banner_area) = if criticals.is_empty() {
        (area, None)
    } else {
        let rects = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(area);
        (rects[1], Some(rects[0]))
    };
    if let Some(area) = banner_area {
        render_alert_banner(frame, area, &criticals, app);
    }
    match tier_for(body.width, body.height) {
        OverviewTier::Full => {
            let rows = layout::split_vertical(body, &[46, 30, 24]);
            let top = layout::split_horizontal(rows[0], &[62, 38]);
            render_cpu(frame, top[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, top[1], snapshot, app, app.focused_panel == 1);
            let mid = layout::split_horizontal(rows[1], &[29, 25, 23, 23]);
            render_net_mini(frame, mid[0], snapshot, app);
            render_disk_mini(frame, mid[1], snapshot, app);
            render_gpu_mini(frame, mid[2], snapshot, app);
            render_power_mini(frame, mid[3], snapshot, app);
            render_top_mini(frame, rows[2], snapshot, app);
        }
        OverviewTier::Medium => {
            let rows = layout::split_vertical(body, &[56, 44]);
            let top = layout::split_horizontal(rows[0], &[62, 38]);
            render_cpu(frame, top[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, top[1], snapshot, app, app.focused_panel == 1);
            let mid = layout::split_horizontal(rows[1], &[29, 25, 23, 23]);
            render_net_mini(frame, mid[0], snapshot, app);
            render_disk_mini(frame, mid[1], snapshot, app);
            render_gpu_mini(frame, mid[2], snapshot, app);
            render_power_mini(frame, mid[3], snapshot, app);
        }
        OverviewTier::Small => {
            let panels = layout::split_vertical(body, &[58, 42]);
            render_cpu(frame, panels[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, panels[1], snapshot, app, app.focused_panel == 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Panel CPU (barra degradada + topología + rejilla fija por núcleo + braille)
// ---------------------------------------------------------------------------

fn render_cpu(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App, focused: bool) {
    let theme = &app.theme;
    let cpu = &snapshot.cpu;
    let block = panel_block("CPU", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if !cpu.status.is_available() {
        render_status_message(frame, inner, &cpu.status, theme);
        return;
    }

    // Altura del gráfico braille: crece con el panel (2 filas a 120×30,
    // 3 a 160×45). Escala fija 0–100 %: la barra de arriba la hace legible.
    // La rejilla fija por núcleo es la que absorbe el espacio sobrante: el
    // gráfico queda pegado a su línea base (geometría determinista).
    let graph_h = (inner.height / 5).clamp(1, 3);
    let rows = Layout::vertical([
        Constraint::Length(1),       // barra de uso con degradado + etiqueta
        Constraint::Length(1),       // topología / carga / frecuencia / uptime / temp
        Constraint::Min(1),          // rejilla fija por núcleo (absorbe el sobrante)
        Constraint::Length(graph_h), // historial braille (escala 0–100 %)
        Constraint::Length(1),       // línea base
    ])
    .split(inner);

    draw_usage_bar(
        frame,
        rows[0],
        cpu.total_usage,
        format!("CPU {:.1}%", cpu.total_usage),
        theme,
    );

    let mut info = format!(
        "{}C/{}T",
        cpu.physical_cores.unwrap_or(cpu.logical_cores),
        cpu.logical_cores
    );
    if let Some(mhz) = cpu.frequency_mhz {
        info.push_str(&format!(" · {:.0} MHz", mhz));
    }
    if let Some([l1, l5, l15]) = cpu.load_avg {
        info.push_str(&format!(" · load {:.2} {:.2} {:.2}", l1, l5, l15));
    }
    if let Some(up) = cpu.uptime_seconds {
        info.push_str(&format!(" · up {}", fmt_uptime(up)));
    }
    if let Some(t) = cpu.temperature_c {
        info.push_str(&format!(" · {:.0}°C", t));
    }
    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            info,
            Style::default().fg(theme.dim),
        )])),
        rows[1],
    );

    draw_cores_grid(frame, rows[2], &cpu.cores, theme);

    if !app.cpu_history.is_empty() {
        // Verde esmeralda: actividad normal (identidad funcional).
        let lines = render_series(
            app.graphics,
            &app.cpu_history,
            inner.width as usize,
            graph_h as usize,
            100,
            Style::default().fg(theme.ok),
        );
        frame.render_widget(Paragraph::new(lines), rows[3]);
    }
    render_baseline(frame, rows[4], theme);
}

// ---------------------------------------------------------------------------
// Panel Memoria (barra RAM degradada + detalles + swap + braille)
// ---------------------------------------------------------------------------

fn render_memory(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let mem = &snapshot.memory;
    let block = panel_block("Memoria", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if !mem.status.is_available() {
        render_status_message(frame, inner, &mem.status, theme);
        return;
    }

    // RAM/swap: la etiqueta va ARRIBA y la barra degradada DEBAJO, a todo
    // lo ancho —sin texto encima de la barra—; el porcentaje se pinta con
    // el valor suavizado (EMA, clave "mem"), mismo criterio que la sección
    // de disco. La barra y los bytes reflejan siempre la medición real.
    // El hueco flexible absorbe el espacio sobrante: el gráfico queda
    // siempre pegado a su línea base (geometría determinista).
    let graph_h = if inner.height >= 16 { 3 } else { 2 };
    let rows = Layout::vertical([
        Constraint::Length(1),       // etiqueta RAM: usado / total (%)
        Constraint::Length(1),       // barra RAM (degradado a todo lo ancho)
        Constraint::Length(1),       // disponible / caché / buffers
        Constraint::Length(1),       // etiqueta swap
        Constraint::Length(1),       // barra swap (degradado a todo lo ancho)
        Constraint::Min(1),          // hueco (absorbe el sobrante)
        Constraint::Length(graph_h), // historial braille
        Constraint::Length(1),       // línea base
    ])
    .split(inner);

    let used_pct = mem.usage_percent();
    let smooth_mem = app.color_value("mem", used_pct);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("RAM ", Style::default().fg(theme.dim)),
            Span::styled(
                format!("{} / {}", fmt_bytes(mem.used), fmt_bytes(mem.total)),
                Style::default().fg(theme.fg),
            ),
            Span::styled(
                format!(" ({:.0}%)", used_pct),
                Style::default()
                    .fg(theme.usage_gradient(smooth_mem))
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(usage_bar_spans(
            used_pct,
            inner.width as usize,
            theme,
        ))),
        rows[1],
    );

    let detail = memory_detail(mem, inner.width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            detail,
            Style::default().fg(theme.dim),
        )])),
        rows[2],
    );

    // Swap: mismo estilo. Su porcentaje va crudo (el swap apenas varía
    // momento a momento; no tiene clave EMA propia).
    let swap_pct = mem.swap_percent();
    let swap_head = if mem.swap_total == 0 {
        Line::from(Span::styled(
            "Swap: no configurado",
            Style::default().fg(theme.dim),
        ))
    } else {
        Line::from(vec![
            Span::styled("Swap ", Style::default().fg(theme.dim)),
            Span::styled(
                format!(
                    "{} / {}",
                    fmt_bytes(mem.swap_used),
                    fmt_bytes(mem.swap_total)
                ),
                Style::default().fg(theme.fg),
            ),
            Span::styled(
                format!(" ({:.0}%)", swap_pct),
                Style::default()
                    .fg(theme.usage_gradient(swap_pct))
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    };
    frame.render_widget(Paragraph::new(swap_head), rows[3]);
    frame.render_widget(
        Paragraph::new(Line::from(usage_bar_spans(
            swap_pct,
            inner.width as usize,
            theme,
        ))),
        rows[4],
    );

    if !app.mem_history.is_empty() {
        // Cian de identidad: memoria como serie principal del panel.
        let lines = render_series(
            app.graphics,
            &app.mem_history,
            inner.width as usize,
            graph_h as usize,
            100,
            Style::default().fg(theme.accent),
        );
        frame.render_widget(Paragraph::new(lines), rows[6]);
    }
    render_baseline(frame, rows[7], theme);
}

/// Línea de detalles de memoria adaptada al ancho del panel: completa →
/// compacta → mínima, siempre cabiendo en `width` (función pura, testeable).
pub fn memory_detail(mem: &MemorySnapshot, width: usize) -> String {
    let full = format!(
        "Disponible {} · Caché {} · Buffers {} · Compartida {}",
        fmt_bytes(mem.available),
        fmt_bytes(mem.cached),
        fmt_bytes(mem.buffers),
        fmt_bytes(mem.shared),
    );
    if full.chars().count() <= width {
        return full;
    }
    let compact = format!(
        "Disp {} · Caché {} · Buf {}",
        fmt_bytes_compact(mem.available),
        fmt_bytes_compact(mem.cached),
        fmt_bytes_compact(mem.buffers),
    );
    if compact.chars().count() <= width {
        return compact;
    }
    let mini = format!(
        "Disp {} · Caché {}",
        fmt_bytes_compact(mem.available),
        fmt_bytes_compact(mem.cached),
    );
    fit(&mini, width, false)
}

// ---------------------------------------------------------------------------
// Mini-panel Red (doble serie RX/TX sobre escala común + recuentos)
// ---------------------------------------------------------------------------

/// Tasa agregada (bytes/segundo) de las interfaces activas, sumando RX y TX
/// por separado. `None` si ninguna interfaz up tiene tasa medible (p. ej. en
/// la primera muestra del recolector): la UI muestra «N/A» en vez de un «0»
/// engañoso. Las interfaces virtuales cuentan: su tráfico es real.
pub fn aggregate_net_rates(network: &NetworkSnapshot) -> Option<(f64, f64)> {
    let mut rx = 0.0;
    let mut tx = 0.0;
    let mut measurable = false;
    for iface in &network.interfaces {
        if !iface.is_up {
            continue;
        }
        if let Some(r) = iface.rx_bytes_per_sec {
            rx += r;
            measurable = true;
        }
        if let Some(t) = iface.tx_bytes_per_sec {
            tx += t;
            measurable = true;
        }
    }
    measurable.then_some((rx, tx))
}

/// Escala automática de las gráficas de red (estilo `net_auto` de btop):
/// el máximo de ambas series con suelo de 10 KiB/s para que el reposo no
/// sature el gráfico con ruido.
pub fn net_scale(rx: &[u64], tx: &[u64]) -> u64 {
    rx.iter()
        .chain(tx.iter())
        .copied()
        .max()
        .unwrap_or(0)
        .max(10 * 1024)
}

fn render_net_mini(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Red", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let net = &snapshot.network;
    if !net.status.is_available() {
        render_status_message(frame, inner, &net.status, theme);
        return;
    }

    // Dos series apiladas (RX cian / TX violeta) sobre la MISMA escala, con
    // leyenda, valores actuales y máximo visible en la fila superior. El
    // hueco flexible absorbe el sobrante: las series quedan pegadas a su
    // línea base (alturas simétricas y deterministas).
    let graph_h = (inner.height.saturating_sub(3) / 2).clamp(1, 3);
    let rows = Layout::vertical([
        Constraint::Length(1),       // leyenda: ↓ RX · ↑ TX · máx
        Constraint::Length(graph_h), // serie RX (cian)
        Constraint::Length(graph_h), // serie TX (violeta)
        Constraint::Min(1),          // hueco (absorbe el sobrante)
        Constraint::Length(1),       // línea base
        Constraint::Length(1),       // interfaces · conexiones
    ])
    .split(inner);

    let scale = net_scale(&app.net_rx_history, &app.net_tx_history);
    let dim = Style::default().fg(theme.dim);
    let mut legend: Vec<Span> = vec![Span::styled("↓ ", Style::default().fg(theme.rx))];
    match aggregate_net_rates(net) {
        Some((rx, tx)) => {
            legend.push(Span::styled(fmt_rate(rx), Style::default().fg(theme.fg)));
            legend.push(Span::styled("  ↑ ", Style::default().fg(theme.tx)));
            legend.push(Span::styled(fmt_rate(tx), Style::default().fg(theme.fg)));
        }
        None => {
            // Sin tasa medible todavía: «N/A» gris, nunca un «0» engañoso.
            legend.push(Span::styled(NA, dim));
            legend.push(Span::styled("  ↑ ", Style::default().fg(theme.tx)));
            legend.push(Span::styled(NA, dim));
        }
    }
    legend.push(Span::styled(
        format!(" · máx {}", fmt_rate(scale as f64)),
        dim,
    ));
    frame.render_widget(Paragraph::new(Line::from(legend)), rows[0]);

    let rx_style = Style::default().fg(theme.rx);
    let tx_style = Style::default().fg(theme.tx);
    let rx_lines = render_series(
        app.graphics,
        &app.net_rx_history,
        inner.width as usize,
        graph_h as usize,
        scale,
        rx_style,
    );
    frame.render_widget(Paragraph::new(rx_lines), rows[1]);
    let tx_lines = render_series(
        app.graphics,
        &app.net_tx_history,
        inner.width as usize,
        graph_h as usize,
        scale,
        tx_style,
    );
    frame.render_widget(Paragraph::new(tx_lines), rows[2]);
    render_baseline(frame, rows[4], theme);

    let up = net.interfaces.iter().filter(|i| i.is_up).count();
    let info = format!("{up} interfaces · {} conexiones", net.connections.len());
    frame.render_widget(Paragraph::new(Line::from(Span::styled(info, dim))), rows[5]);
}

// ---------------------------------------------------------------------------
// Mini-panel Disco (uso por filesystem con degradado + E/S agregada)
// ---------------------------------------------------------------------------

fn render_disk_mini(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Disco", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let disks = &snapshot.disks;
    if !disks.status.is_available() {
        render_status_message(frame, inner, &disks.status, theme);
        return;
    }
    if disks.filesystems.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Sin filesystems montados",
                Style::default().fg(theme.dim),
            ))),
            inner,
        );
        return;
    }

    // Pie de E/S agregada si hay tráfico medible (≥ 1 B/s).
    let total_io: (f64, f64) = disks
        .filesystems
        .iter()
        .fold((0.0, 0.0), |(r, w), f| (r + f.read_bps, w + f.write_bps));
    let has_io = total_io.0 >= 1.0 || total_io.1 >= 1.0;
    let max_rows = inner.height.saturating_sub(if has_io { 1 } else { 0 }) as usize;

    let mut lines: Vec<Line> = disks
        .filesystems
        .iter()
        .take(max_rows)
        .map(|fs| {
            // El % se pinta con el valor suavizado (EMA): sin saltos de
            // color por variaciones momentáneas. La medición no se altera.
            let smooth = app.color_value(&format!("disk:{}", fs.mount_point), fs.usage_percent);
            disk_line(fs, inner.width as usize, theme, smooth)
        })
        .collect();
    if has_io {
        lines.push(Line::from(vec![
            Span::styled("E/S ", Style::default().fg(theme.dim)),
            Span::styled(
                format!("↓ {}  ↑ {}", fmt_rate(total_io.0), fmt_rate(total_io.1)),
                Style::default().fg(theme.fg),
            ),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Fila de un filesystem: montaje(8) + barra degradada + % + usado/total.
/// `smooth_pct` es el uso suavizado (EMA) que tiñe el porcentaje; la barra
/// y los bytes reflejan siempre la medición real.
fn disk_line(
    fs: &FileSystemSnapshot,
    width: usize,
    theme: &Theme,
    smooth_pct: f32,
) -> Line<'static> {
    let size = format!(
        "{}/{}",
        fmt_bytes_compact(fs.used),
        fmt_bytes_compact(fs.total)
    );
    let pct = format!("{:>4.0}%", fs.usage_percent);
    // montaje(8) + espacios(3) + pct(4) + size → la barra toma el resto.
    let bar_w = width.saturating_sub(8 + 3 + 4 + size.chars().count());
    let mut spans = vec![
        Span::styled(
            fit(&fs.mount_point, 8, false),
            Style::default().fg(theme.fg),
        ),
        Span::raw(" "),
    ];
    if bar_w > 0 {
        spans.extend(usage_bar_spans(fs.usage_percent, bar_w, theme));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(
        pct,
        Style::default().fg(theme.usage_gradient(smooth_pct)),
    ));
    spans.push(Span::raw(" "));
    spans.push(Span::styled(size, Style::default().fg(theme.dim)));
    Line::from(spans)
}

// ---------------------------------------------------------------------------
// Mini-panel GPU (una fila por dispositivo: uso, VRAM y temperatura)
// ---------------------------------------------------------------------------

fn render_gpu_mini(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("GPU", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let gpus = &snapshot.gpus;
    if !gpus.status.is_available() {
        render_status_message(frame, inner, &gpus.status, theme);
        return;
    }
    if gpus.devices.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Sin GPU detectada",
                Style::default().fg(theme.dim),
            ))),
            inner,
        );
        return;
    }

    let lines: Vec<Line> = {
        // Dos líneas por dispositivo (nombre completo + estadísticas); caben
        // tantos como permita la altura del panel.
        let per_device = 2usize;
        let max_devices = (inner.height as usize) / per_device;
        let mut lines = Vec::new();
        for d in gpus.devices.iter().take(max_devices) {
            lines.extend(gpu_lines(d, inner.width as usize, theme));
        }
        lines
    };
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Dos líneas por dispositivo: nombre completo (violeta de identidad GPU) y
/// estadísticas (uso · VRAM usada/total · temperatura). Lo no disponible se
/// muestra como «N/A» gris (nunca un «0» engañoso).
fn gpu_lines(d: &GpuDeviceSnapshot, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let util = match d.utilization {
        Some(u) => format!("{:.0}%", u),
        None => NA.to_string(),
    };
    let vram = match (d.vram_used, d.vram_total) {
        (Some(used), Some(total)) if total > 0 => {
            format!("{}/{}", fmt_bytes_compact(used), fmt_bytes_compact(total))
        }
        _ => NA.to_string(),
    };
    let temp = match d.temperature_c {
        Some(t) => format!("{:.0}°C", t),
        None => NA.to_string(),
    };
    let stats = format!("{util} · {vram} · {temp}");
    let stats_color = match d.utilization {
        Some(u) => theme.usage_gradient(u),
        None => theme.dim,
    };
    vec![
        Line::from(Span::styled(
            fit(&d.name, width, false),
            Style::default().fg(theme.secondary),
        )),
        Line::from(Span::styled(stats, Style::default().fg(stats_color))),
    ]
}

// ---------------------------------------------------------------------------
// Mini-panel Consumo (raíles medidos + total; Milestone 0.11)
// ---------------------------------------------------------------------------

fn render_power_mini(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Consumo", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let power = &snapshot.power;
    if power.rails.is_empty() {
        // Mensaje honesto: sin raíles no hay watts que mostrar (la primera
        // muestra RAPL aún no tiene delta: se anuncia, no se inventa).
        let text = match power.status {
            MetricStatus::TemporarilyUnavailable => "Midiendo… (primera muestra)",
            MetricStatus::PermissionDenied => "Permiso denegado para leer los sensores.",
            _ => "Sin sensores de consumo.",
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                fit(text, inner.width as usize, false),
                Style::default().fg(theme.dim),
            ))),
            inner,
        );
        return;
    }

    let height = inner.height as usize;
    if height == 0 {
        return;
    }

    let rail_line = |label: String, value: String, color: Color, bold: bool| {
        let mut style = Style::default().fg(color);
        if bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        Line::from(vec![
            Span::styled(format!("{label:<6}"), Style::default().fg(theme.dim)),
            Span::styled(format!("{value:>10}"), style),
        ])
    };

    // Filas unificadas en orden de rango estable (CPU → MEM → GPU → SSD):
    // cada fuente con sensor aporta sus raíles medidos; cada fuente sin
    // sensor (o con permiso denegado) aporta su fila N/A honesta —la
    // ausencia se anuncia, no se calla—.
    let mut rail_lines: Vec<Line> = Vec::with_capacity(power.rails.len());
    let mut na_lines: Vec<Line> = Vec::new();
    for (source, label) in [
        (PowerSource::Cpu, "CPU"),
        (PowerSource::Mem, "MEM"),
        (PowerSource::Gpu, "GPU"),
        (PowerSource::Ssd, "SSD"),
    ] {
        if !power.rails.iter().any(|r| r.source == source) {
            // RAPL restringido a root: el N/A de CPU/memoria explica el
            // motivo (con sudo aparecen los raíles reales de cada socket).
            let value = if power.denied && matches!(source, PowerSource::Cpu | PowerSource::Mem) {
                format!("{NA} (root)")
            } else {
                NA.to_string()
            };
            na_lines.push(rail_line(label.to_string(), value, theme.faint, false));
        } else {
            for rail in power.rails.iter().filter(|r| r.source == source) {
                rail_lines.push(rail_line(
                    rail.label(),
                    fmt_watts(rail.watts),
                    theme.fg,
                    false,
                ));
            }
        }
    }
    let total_line = rail_line(
        "TOTAL".to_string(),
        fmt_watts(power.total_watts),
        theme.accent,
        true,
    );

    // Composición con prioridad: raíles medidos → N/A (solo si hay hueco)
    // → TOTAL siempre como última línea. Si no cabiera todo, se sacrifican
    // primero las N/A y después se anuncian raíles omitidos («+R más»).
    let omitted = power.rails.len().saturating_sub(height.saturating_sub(2));
    let shown = power.rails.len() - omitted;
    let mut out: Vec<Line> = Vec::new();
    if height >= 3 {
        out.extend(rail_lines[..shown].iter().cloned());
        if omitted > 0 {
            out.push(Line::from(Span::styled(
                format!("+{omitted} más"),
                Style::default().fg(theme.dim),
            )));
        }
        if omitted == 0 {
            let na_fit = na_lines.len().min(height.saturating_sub(out.len() + 1));
            out.extend(na_lines[..na_fit].iter().cloned());
        }
    }
    out.push(total_line);
    frame.render_widget(Paragraph::new(out), inner);
}

// ---------------------------------------------------------------------------
// Mini-panel Top procesos (N mayores por CPU, con RAM)
// ---------------------------------------------------------------------------

/// Los `n` procesos con mayor uso de CPU (descendente); empates por memoria.
/// Función pura (testeable): ordena referencias, no copia la lista.
pub fn top_processes(processes: &[ProcessInfo], n: usize) -> Vec<&ProcessInfo> {
    let mut sorted: Vec<&ProcessInfo> = processes.iter().collect();
    sorted.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then(b.mem_bytes.cmp(&a.mem_bytes))
    });
    sorted.truncate(n);
    sorted
}

/// Ancho del micrográfico de CPU del top de procesos (12 muestras ≈ 12 s,
/// igual que `PROC_HIST_LEN` en `app.rs`).
const TOP_MICRO_W: usize = 12;

fn render_top_mini(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Top procesos", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let procs = &snapshot.processes;
    if !procs.status.is_available() {
        render_status_message(frame, inner, &procs.status, theme);
        return;
    }
    if procs.processes.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Sin procesos",
                Style::default().fg(theme.dim),
            ))),
            inner,
        );
        return;
    }

    let max_rows = (inner.height as usize).saturating_sub(1).min(5);
    let top = top_processes(&procs.processes, max_rows);
    let width = inner.width as usize;
    let mut lines = vec![top_header_line(width, theme)];
    lines.extend(
        top.iter()
            .map(|p| top_line(p, width, theme, app.process_cpu_history.get(&p.pid))),
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Columnas fijas del top de procesos:
/// PID(6) + NAME(flex) + micro(12) + CPU%(6) + RAM(7).
fn top_line(
    p: &ProcessInfo,
    width: usize,
    theme: &Theme,
    hist: Option<&std::collections::VecDeque<u8>>,
) -> Line<'static> {
    let name_w = width
        .saturating_sub(6 + 1 + TOP_MICRO_W + 1 + 6 + 1 + 7 + 2)
        .max(4);
    let cpu = format!("{:>5.1}%", p.cpu_percent);
    let mem = fmt_bytes_compact(p.mem_bytes);
    // Micrográfico de CPU (categoría C de la identidad: tablas y procesos).
    let micro = match hist {
        Some(h) if !h.is_empty() => {
            let samples: Vec<u64> = h.iter().map(|&v| u64::from(v)).collect();
            fit(&sparkline_string(&samples, 100), TOP_MICRO_W, false)
        }
        // Sin historia aún (primer tick): espacio neutro, nunca un dato falso.
        _ => " ".repeat(TOP_MICRO_W),
    };
    Line::from(vec![
        Span::styled(
            fit(&p.pid.to_string(), 6, true),
            Style::default().fg(theme.dim),
        ),
        Span::raw(" "),
        Span::styled(fit(&p.name, name_w, false), Style::default().fg(theme.fg)),
        Span::raw(" "),
        Span::styled(
            fit(&micro, TOP_MICRO_W, false),
            Style::default().fg(theme.accent),
        ),
        Span::raw(" "),
        Span::styled(
            fit(&cpu, 6, true),
            Style::default().fg(theme.usage_gradient(p.cpu_percent)),
        ),
        Span::raw(" "),
        Span::styled(fit(&mem, 7, true), Style::default().fg(theme.dim)),
    ])
}

fn top_header_line(width: usize, theme: &Theme) -> Line<'static> {
    let name_w = width
        .saturating_sub(6 + 1 + TOP_MICRO_W + 1 + 6 + 1 + 7 + 2)
        .max(4);
    Line::from(vec![
        Span::styled(fit("PID", 6, true), Style::default().fg(theme.dim)),
        Span::raw(" "),
        Span::styled(fit("NAME", name_w, false), Style::default().fg(theme.dim)),
        Span::raw(" "),
        Span::styled(
            fit("CPU·12s", TOP_MICRO_W, false),
            Style::default().fg(theme.dim),
        ),
        Span::raw(" "),
        Span::styled(fit("CPU%", 6, true), Style::default().fg(theme.dim)),
        Span::raw(" "),
        Span::styled(fit("RAM", 7, true), Style::default().fg(theme.dim)),
    ])
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::{InterfaceSnapshot, MetricStatus};

    #[test]
    fn tier_for_respet_a_los_umbrales() {
        // Full: alto y ancho suficientes.
        assert_eq!(tier_for(120, 30), OverviewTier::Full);
        assert_eq!(tier_for(100, 27), OverviewTier::Full);
        // Medium: ancho justo, altura media.
        assert_eq!(tier_for(100, 26), OverviewTier::Medium);
        assert_eq!(tier_for(160, 22), OverviewTier::Medium);
        // Small: poco alto o poco ancho.
        assert_eq!(tier_for(120, 21), OverviewTier::Small);
        assert_eq!(tier_for(99, 30), OverviewTier::Small);
        assert_eq!(tier_for(80, 24), OverviewTier::Small);
    }

    fn mem_sample() -> MemorySnapshot {
        MemorySnapshot {
            status: MetricStatus::Available,
            total: 80 * 1024 * 1024 * 1024,
            used: 52 * 1024 * 1024 * 1024,
            available: 13 * 1024 * 1024 * 1024,
            cached: 26 * 1024 * 1024 * 1024,
            buffers: 1024 * 1024 * 1024,
            shared: 300 * 1024 * 1024,
            swap_total: 8 * 1024 * 1024 * 1024,
            swap_used: 8 * 1024 * 1024 * 1024,
            swap_free: 0,
        }
    }

    #[test]
    fn memory_detail_se_adapta_al_ancho() {
        let mem = mem_sample();
        // Ancho generoso: línea completa.
        let full = memory_detail(&mem, 200);
        assert!(full.starts_with("Disponible "));
        assert!(full.contains("Compartida"));
        // Ancho medio: versión compacta (cabe y no dice «Disponible»).
        let compact = memory_detail(&mem, 45);
        assert!(compact.chars().count() <= 45);
        assert!(compact.starts_with("Disp "));
        // Ancho mínimo: se trunca con ellipsis, sin exceder el ancho.
        let mini = memory_detail(&mem, 12);
        assert!(mini.chars().count() <= 12);
    }

    fn iface(up: bool, rx: Option<f64>, tx: Option<f64>) -> InterfaceSnapshot {
        InterfaceSnapshot {
            name: "eth0".to_string(),
            ipv4: Vec::new(),
            ipv6: Vec::new(),
            rx_bytes_per_sec: rx,
            tx_bytes_per_sec: tx,
            rx_total: 0,
            tx_total: 0,
            rx_errors: 0,
            tx_errors: 0,
            rx_dropped: 0,
            tx_dropped: 0,
            is_up: up,
            speed_mbps: None,
            is_virtual: false,
        }
    }

    fn net_with(ifaces: Vec<InterfaceSnapshot>) -> NetworkSnapshot {
        NetworkSnapshot {
            status: MetricStatus::Available,
            interfaces: ifaces,
            connections: Vec::new(),
        }
    }

    #[test]
    fn aggregate_suma_solo_interfaces_activas_con_tasa() {
        // Dos activas con tasa + una caída: solo suman las activas.
        let net = net_with(vec![
            iface(true, Some(1000.0), Some(500.0)),
            iface(true, Some(200.0), None),
            iface(false, Some(9999.0), Some(9999.0)),
        ]);
        assert_eq!(aggregate_net_rates(&net), Some((1200.0, 500.0)));
        // Activas sin tasa medible (primera muestra): None honesto.
        let net = net_with(vec![
            iface(true, None, None),
            iface(false, Some(5.0), Some(5.0)),
        ]);
        assert_eq!(aggregate_net_rates(&net), None);
        // Sin interfaces: None.
        assert_eq!(aggregate_net_rates(&net_with(vec![])), None);
    }

    #[test]
    fn net_scale_tiene_suelo_y_sigue_el_maximo() {
        assert_eq!(net_scale(&[], &[]), 10 * 1024);
        assert_eq!(net_scale(&[5000], &[100]), 10 * 1024);
        assert_eq!(net_scale(&[50_000], &[9000]), 50_000);
        assert_eq!(net_scale(&[100], &[70_000]), 70_000);
    }

    fn proc(pid: u32, name: &str, cpu: f32, mem: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.to_string(),
            user: "test".to_string(),
            state: 'R',
            cpu_percent: cpu,
            mem_bytes: mem,
            io_read_bps: 0.0,
            io_write_bps: 0.0,
            cmdline: None,
            container: None,
        }
    }

    #[test]
    fn top_processes_ordena_por_cpu_y_empata_por_memoria() {
        let procs = vec![
            proc(1, "bajo", 1.0, 100),
            proc(2, "alto", 45.5, 200),
            proc(3, "medio", 10.0, 300),
            proc(4, "empate_alto", 45.5, 900),
            proc(5, "otro", 0.5, 400),
        ];
        let top = top_processes(&procs, 3);
        let pids: Vec<u32> = top.iter().map(|p| p.pid).collect();
        // CPU descendente; el empate 45.5 se decide por memoria (900 > 200).
        assert_eq!(pids, vec![4, 2, 3]);
        // n mayor que la lista: devuelve todo ordenado.
        assert_eq!(top_processes(&procs, 99).len(), 5);
        // n = 0 y lista vacía: sin pánico.
        assert!(top_processes(&procs, 0).is_empty());
        assert!(top_processes(&[], 5).is_empty());
    }
}

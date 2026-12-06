//! Overview — dashboard estilo btop: CPU, memoria y mini-paneles vivos.
//!
//! Layout adaptativo en tres niveles ([`tier_for`]): **Full** (CPU|MEM,
//! NET|DISK|GPU y top de procesos), **Medium** (igual sin la fila de top de
//! procesos) y **Small** (solo CPU y memoria apiladas). Los mini-paneles son
//! de solo visualización: no participan en el foco de Tab (`panel_count` = 2).
//!
//! Todos los datos vienen del snapshot compuesto (cero lecturas extra en la
//! UI); cada panel refleja el estado honesto de su métrica y las barras se
//! colorean por umbral como en btop.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{
    FileSystemSnapshot, GpuDeviceSnapshot, MemorySnapshot, NetworkSnapshot, ProcessInfo,
    SystemSnapshot,
};

use crate::app::App;
use crate::components::{
    draw_cores_grid, draw_gauge, fit, fmt_bytes, fmt_bytes_compact, fmt_rate, fmt_uptime,
    panel_block, render_status_message, sparkline_string, usage_bar_spans,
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

/// Renderiza la Overview según el nivel adaptativo.
pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    match tier_for(area.width, area.height) {
        OverviewTier::Full => {
            let rows = layout::split_vertical(area, &[46, 30, 24]);
            let top = layout::split_horizontal(rows[0], &[62, 38]);
            render_cpu(frame, top[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, top[1], snapshot, app, app.focused_panel == 1);
            let mid = layout::split_horizontal(rows[1], &[34, 33, 33]);
            render_net_mini(frame, mid[0], snapshot, app);
            render_disk_mini(frame, mid[1], snapshot, app);
            render_gpu_mini(frame, mid[2], snapshot, app);
            render_top_mini(frame, rows[2], snapshot, app);
        }
        OverviewTier::Medium => {
            let rows = layout::split_vertical(area, &[56, 44]);
            let top = layout::split_horizontal(rows[0], &[62, 38]);
            render_cpu(frame, top[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, top[1], snapshot, app, app.focused_panel == 1);
            let mid = layout::split_horizontal(rows[1], &[34, 33, 33]);
            render_net_mini(frame, mid[0], snapshot, app);
            render_disk_mini(frame, mid[1], snapshot, app);
            render_gpu_mini(frame, mid[2], snapshot, app);
        }
        OverviewTier::Small => {
            let panels = layout::split_vertical(area, &[58, 42]);
            render_cpu(frame, panels[0], snapshot, app, app.focused_panel == 0);
            render_memory(frame, panels[1], snapshot, app, app.focused_panel == 1);
        }
    }
}

// ---------------------------------------------------------------------------
// Panel CPU (gauge + topología + rejilla por núcleo + uptime/temp + sparkline)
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

    let rows = Layout::vertical([
        Constraint::Length(1), // gauge de uso global
        Constraint::Length(1), // topología / carga / frecuencia / uptime / temp
        Constraint::Min(1),    // rejilla por núcleo
        Constraint::Length(1), // sparkline de historial
    ])
    .split(inner);

    draw_gauge(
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
        let spark = sparkline_string(&app.cpu_history, 100);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" CPU ", Style::default().fg(theme.dim)),
                Span::styled(spark, Style::default().fg(theme.accent)),
            ])),
            rows[3],
        );
    }
}

// ---------------------------------------------------------------------------
// Panel Memoria (gauge RAM + detalles + swap + sparkline)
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

    let rows = Layout::vertical([
        Constraint::Length(1), // gauge de RAM
        Constraint::Length(1), // disponible / caché / buffers
        Constraint::Length(1), // gauge de swap
        Constraint::Min(1),    // sparkline de historial
    ])
    .split(inner);

    let used_pct = mem.usage_percent();
    draw_gauge(
        frame,
        rows[0],
        used_pct,
        format!(
            "RAM {} / {} ({:.0}%)",
            fmt_bytes(mem.used),
            fmt_bytes(mem.total),
            used_pct
        ),
        theme,
    );

    let detail = memory_detail(mem, inner.width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(vec![Span::styled(
            detail,
            Style::default().fg(theme.dim),
        )])),
        rows[1],
    );

    let swap_label = if mem.swap_total == 0 {
        "Swap: no configurado".to_string()
    } else {
        format!(
            "Swap {} / {} ({:.0}%)",
            fmt_bytes(mem.swap_used),
            fmt_bytes(mem.swap_total),
            mem.swap_percent()
        )
    };
    draw_gauge(frame, rows[2], mem.swap_percent(), swap_label, theme);

    if !app.mem_history.is_empty() {
        let spark = sparkline_string(&app.mem_history, 100);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" RAM ", Style::default().fg(theme.dim)),
                Span::styled(spark, Style::default().fg(theme.accent)),
            ])),
            rows[3],
        );
    }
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
// Mini-panel Red (tasas agregadas + sparklines + recuentos)
// ---------------------------------------------------------------------------

/// Tasa agregada (bytes/segundo) de las interfaces activas, sumando RX y TX
/// por separado. `None` si ninguna interfaz up tiene tasa medible (p. ej. en
/// la primera muestra del recolector): la UI muestra «—» en vez de un «0»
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

/// Escala automática de las sparklines de red (estilo `net_auto` de btop):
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

    let rows = Layout::vertical([
        Constraint::Length(1), // ↓ RX  ↑ TX
        Constraint::Length(1), // sparkline RX
        Constraint::Length(1), // sparkline TX
        Constraint::Min(1),    // interfaces · conexiones
    ])
    .split(inner);

    let rates = match aggregate_net_rates(net) {
        Some((rx, tx)) => format!("↓ {}   ↑ {}", fmt_rate(rx), fmt_rate(tx)),
        None => "↓ —   ↑ —".to_string(),
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            rates,
            Style::default().fg(theme.fg),
        ))),
        rows[0],
    );

    let scale = net_scale(&app.net_rx_history, &app.net_tx_history);
    if !app.net_rx_history.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("RX ", Style::default().fg(theme.dim)),
                Span::styled(
                    sparkline_string(&app.net_rx_history, scale),
                    Style::default().fg(theme.accent),
                ),
            ])),
            rows[1],
        );
    }
    if !app.net_tx_history.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("TX ", Style::default().fg(theme.dim)),
                Span::styled(
                    sparkline_string(&app.net_tx_history, scale),
                    Style::default().fg(theme.accent),
                ),
            ])),
            rows[2],
        );
    }

    let up = net.interfaces.iter().filter(|i| i.is_up).count();
    let info = format!("{up} interfaces · {} conexiones", net.connections.len());
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            info,
            Style::default().fg(theme.dim),
        ))),
        rows[3],
    );
}

// ---------------------------------------------------------------------------
// Mini-panel Disco (uso por filesystem + E/S agregada)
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
        .map(|fs| disk_line(fs, inner.width as usize, theme))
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

/// Fila de un filesystem: montaje(8) + barra coloreada + % + usado/total.
fn disk_line(fs: &FileSystemSnapshot, width: usize, theme: &Theme) -> Line<'static> {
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
        Style::default().fg(theme.usage_color(fs.usage_percent)),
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

/// Dos líneas por dispositivo: nombre completo y estadísticas
/// (uso · VRAM usada/total · temperatura). Lo no disponible se muestra
/// como «—» (nunca un «0» engañoso).
fn gpu_lines(d: &GpuDeviceSnapshot, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let util = match d.utilization {
        Some(u) => format!("{:.0}%", u),
        None => "—".to_string(),
    };
    let vram = match (d.vram_used, d.vram_total) {
        (Some(used), Some(total)) if total > 0 => {
            format!("{}/{}", fmt_bytes_compact(used), fmt_bytes_compact(total))
        }
        _ => "—".to_string(),
    };
    let temp = match d.temperature_c {
        Some(t) => format!("{:.0}°C", t),
        None => "—".to_string(),
    };
    let stats = format!("{util} · {vram} · {temp}");
    let stats_color = match d.utilization {
        Some(u) => theme.usage_color(u),
        None => theme.dim,
    };
    vec![
        Line::from(Span::styled(
            fit(&d.name, width, false),
            Style::default().fg(theme.fg),
        )),
        Line::from(Span::styled(stats, Style::default().fg(stats_color))),
    ]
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
    lines.extend(top.iter().map(|p| top_line(p, width, theme)));
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Columnas fijas del top de procesos: PID(6) + NAME(flex) + CPU%(6) + RAM(7).
fn top_line(p: &ProcessInfo, width: usize, theme: &Theme) -> Line<'static> {
    let name_w = width.saturating_sub(6 + 1 + 6 + 1 + 7 + 2).max(4);
    let cpu = format!("{:>5.1}%", p.cpu_percent);
    let mem = fmt_bytes_compact(p.mem_bytes);
    Line::from(vec![
        Span::styled(
            fit(&p.pid.to_string(), 6, true),
            Style::default().fg(theme.dim),
        ),
        Span::raw(" "),
        Span::styled(fit(&p.name, name_w, false), Style::default().fg(theme.fg)),
        Span::raw(" "),
        Span::styled(
            fit(&cpu, 6, true),
            Style::default().fg(theme.usage_color(p.cpu_percent)),
        ),
        Span::raw(" "),
        Span::styled(fit(&mem, 7, true), Style::default().fg(theme.dim)),
    ])
}

fn top_header_line(width: usize, theme: &Theme) -> Line<'static> {
    let name_w = width.saturating_sub(6 + 1 + 6 + 1 + 7 + 2).max(4);
    Line::from(vec![
        Span::styled(fit("PID", 6, true), Style::default().fg(theme.dim)),
        Span::raw(" "),
        Span::styled(fit("NAME", name_w, false), Style::default().fg(theme.dim)),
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

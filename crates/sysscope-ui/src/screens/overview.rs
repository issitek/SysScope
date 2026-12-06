//! Overview — resumen real de CPU y RAM (Milestone 0.1).
//!
//! Los demás módulos (procesos, almacenamiento, red, GPU) aparecen como
//! marcadores de posición compactos que indican su etapa de implementación.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::SystemSnapshot;

use crate::app::App;
use crate::components::{
    draw_cores_grid, draw_gauge, fmt_bytes, panel_block, render_status_message, sparkline_string,
};
use crate::layout;
use crate::themes::Theme;

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    // Layout adaptativo: si hay altura vertical suficiente se muestra un tercer
    // panel con el resumen de los demás módulos; si no, se prioriza CPU y RAM.
    if area.height >= 22 {
        let panels = layout::split_vertical(area, &[50, 28, 22]);
        render_cpu(frame, panels[0], snapshot, app, app.focused_panel == 0);
        render_memory(frame, panels[1], snapshot, app, app.focused_panel == 1);
        render_modules(frame, panels[2], snapshot, app);
    } else {
        let panels = layout::split_vertical(area, &[58, 42]);
        render_cpu(frame, panels[0], snapshot, app, app.focused_panel == 0);
        render_memory(frame, panels[1], snapshot, app, app.focused_panel == 1);
    }
}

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
        Constraint::Length(1), // topología / carga / frecuencia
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

    let detail = format!(
        "Disponible {} · Caché {} · Buffers {} · Compartida {}",
        fmt_bytes(mem.available),
        fmt_bytes(mem.cached),
        fmt_bytes(mem.buffers),
        fmt_bytes(mem.shared),
    );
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

fn render_modules(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Módulos", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let lines = vec![
        module_line(
            "Procesos",
            2,
            snapshot.processes.status.is_available(),
            theme,
        ),
        module_line(
            "Almacenamiento",
            3,
            snapshot.disks.status.is_available(),
            theme,
        ),
        module_line("Red", 4, snapshot.network.status.is_available(), theme),
        module_line("GPU & AI", 6, snapshot.gpus.status.is_available(), theme),
        // Etapa 7: el módulo está implementado; la pantalla muestra los
        // estados honestos cuando proceda (historial desactivado, etc.).
        module_line("Alertas & Historial", 7, true, theme),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

fn module_line(name: &str, stage: u8, available: bool, theme: &Theme) -> Line<'static> {
    let state = if available {
        Span::styled("activo", Style::default().fg(theme.ok))
    } else {
        Span::styled(format!("etapa {stage}"), Style::default().fg(theme.dim))
    };
    Line::from(vec![
        Span::styled(format!("{name:<20}"), Style::default().fg(theme.fg)),
        state,
    ])
}

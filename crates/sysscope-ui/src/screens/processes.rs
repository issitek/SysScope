//! Processes — lista real de procesos (Etapa 2).
//!
//! Tabla ordenable por CPU, RAM, E/S, PID y nombre, con búsqueda viva (por
//! nombre, usuario, PID o línea de comandos), navegación con teclado y línea
//! de detalle con la cmdline y el contenedor del proceso seleccionado.
//!
//! Los datos vienen de `snapshot.processes` (recolector con `sysinfo` +
//! `/proc/PID/*`); esta pantalla nunca lee el sistema directamente.

use std::cmp::Ordering;

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{ProcessInfo, ProcessSort, SystemSnapshot};

use crate::app::App;
use crate::components::{fmt_bytes_compact, fmt_rate, panel_block, render_status_message};
use crate::themes::Theme;

/// Altura del bloque fijo superior (línea de estado + cabecera de tabla).
const HEAD_HEIGHT: u16 = 2;

/// Columnas de la tabla de procesos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Pid,
    User,
    Cpu,
    Mem,
    IoRead,
    IoWrite,
    State,
    Name,
}

impl Column {
    fn title(&self) -> &'static str {
        match self {
            Column::Pid => "PID",
            Column::User => "USER",
            Column::Cpu => "CPU%",
            Column::Mem => "MEM",
            Column::IoRead => "IO R",
            Column::IoWrite => "IO W",
            Column::State => "ST",
            Column::Name => "NAME",
        }
    }

    /// Ancho fijo de la columna en caracteres (0 para `Name`, que toma el
    /// resto del ancho disponible).
    fn width(&self) -> u16 {
        match self {
            Column::Pid => 7,
            Column::User => 10,
            Column::Cpu => 6,
            Column::Mem => 10,
            Column::IoRead => 10,
            Column::IoWrite => 10,
            Column::State => 2,
            Column::Name => 0,
        }
    }

    /// `true` si los valores se alinean a la derecha.
    fn right(&self) -> bool {
        matches!(
            self,
            Column::Cpu | Column::Mem | Column::IoRead | Column::IoWrite
        )
    }

    /// Criterio de ordenación asociado a la columna (si lo tiene).
    fn sort_key(&self) -> Option<ProcessSort> {
        match self {
            Column::Cpu => Some(ProcessSort::Cpu),
            Column::Mem => Some(ProcessSort::Mem),
            // Las dos columnas de E/S comparten criterio (suma de tasas).
            Column::IoRead | Column::IoWrite => Some(ProcessSort::Io),
            Column::Pid => Some(ProcessSort::Pid),
            Column::Name => Some(ProcessSort::Name),
            Column::User | Column::State => None,
        }
    }
}

/// Selección de columnas según el ancho disponible (layout adaptativo:
/// en terminales estrechas se ocultan USER y las columnas de E/S).
fn table_columns(width: u16) -> Vec<Column> {
    use Column::*;
    if width >= 78 {
        vec![Pid, User, Cpu, Mem, IoRead, IoWrite, State, Name]
    } else if width >= 54 {
        vec![Pid, Cpu, Mem, State, Name]
    } else {
        vec![Pid, Cpu, Mem, Name]
    }
}

/// Ancho disponible para la columna NAME (el resto del ancho menos las
/// columnas fijas y los separadores).
fn name_width(cols: &[Column], width: u16) -> u16 {
    let fixed: u16 = cols
        .iter()
        .filter(|c| **c != Column::Name)
        .map(|c| c.width())
        .sum();
    let separators = cols.len().saturating_sub(1) as u16;
    width.saturating_sub(fixed + separators)
}

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Procesos", theme, app.focused_panel == 0);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para una tabla útil: solo el borde.
    if inner.width < 24 || inner.height < HEAD_HEIGHT + 2 {
        return;
    }

    let ps = &snapshot.processes;
    if !ps.status.is_available() {
        render_status_message(frame, inner, &ps.status, theme);
        return;
    }

    // Distribución vertical del panel interior.
    let show_detail = inner.height >= 8;
    let detail_height = if show_detail { 1 } else { 0 };
    let rows_height = inner.height.saturating_sub(HEAD_HEIGHT + detail_height);
    if rows_height == 0 {
        return;
    }

    let rows = visible_rows(&ps.processes, app.sort, app.sort_desc, &app.filter);
    // Índice de selección acotado a la lista visible.
    let sel = if rows.is_empty() {
        0
    } else {
        app.selected.min(rows.len() - 1)
    };
    // Ventana de desplazamiento que mantiene la selección a la vista.
    let scroll = sel.saturating_sub(rows_height as usize - 1);
    let cols = table_columns(inner.width);

    // Bloque fijo: estado + cabecera.
    let head = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: HEAD_HEIGHT,
    };
    frame.render_widget(
        Paragraph::new(vec![
            status_line(app, rows.len(), ps.processes.len(), theme),
            header_line(&cols, app.sort, app.sort_desc, theme, inner.width),
        ]),
        head,
    );

    // Cuerpo de la tabla (desplazable).
    let body = Rect {
        x: inner.x,
        y: inner.y + HEAD_HEIGHT,
        width: inner.width,
        height: rows_height,
    };
    let body_lines: Vec<Line<'static>> = if rows.is_empty() {
        vec![empty_line(&app.filter, theme, inner.width)]
    } else {
        rows.iter()
            .enumerate()
            .map(|(i, p)| {
                row_line(
                    p,
                    i == sel,
                    &cols,
                    snapshot.memory.total,
                    theme,
                    inner.width,
                )
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(body_lines).scroll((scroll as u16, 0)), body);

    // Detalle del proceso seleccionado: cmdline completa + contenedor.
    if show_detail {
        if let Some(p) = rows.get(sel) {
            let detail = Rect {
                x: inner.x,
                y: inner.y + inner.height - 1,
                width: inner.width,
                height: 1,
            };
            frame.render_widget(Paragraph::new(detail_line(p, theme, inner.width)), detail);
        }
    }
}

/// Línea de estado: recuento, filtro activo y criterio de ordenación.
fn status_line(app: &App, visible: usize, total: usize, theme: &Theme) -> Line<'static> {
    // Con filtro activo se muestra "N de M" para dar contexto.
    let count = if visible == total {
        format!(" {visible} ")
    } else {
        format!(" {visible} de {total} ")
    };
    let mut spans = vec![
        Span::styled(
            count,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if visible == 1 { "proceso" } else { "procesos" },
            Style::default().fg(theme.fg),
        ),
    ];
    if app.filter_active {
        // Búfer de búsqueda en vivo (el cursor dibuja el bloque de edición).
        spans.push(Span::styled(
            format!(" · /{}█ ", app.filter),
            Style::default().fg(theme.accent),
        ));
    } else if !app.filter.is_empty() {
        spans.push(Span::styled(
            format!(" · filtro: /{} ", app.filter),
            Style::default().fg(theme.accent),
        ));
    }
    let arrow = if app.sort_desc { "▼" } else { "▲" };
    spans.push(Span::styled(
        format!(" · orden: {} {arrow} ", app.sort.label()),
        Style::default().fg(theme.dim),
    ));
    Line::from(spans)
}

/// Cabecera de la tabla, con indicador de orden en la columna activa.
fn header_line(
    cols: &[Column],
    sort: ProcessSort,
    desc: bool,
    theme: &Theme,
    width: u16,
) -> Line<'static> {
    let name_w = name_width(cols, width);
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        // La flecha de orden solo se muestra en una de las columnas de E/S
        // (comparten criterio) para no duplicarla.
        let active = col.sort_key() == Some(sort) && *col != Column::IoWrite;
        let arrow = if active {
            if desc {
                " ▼"
            } else {
                " ▲"
            }
        } else {
            ""
        };
        let title = format!("{}{}", col.title(), arrow);
        let w = if *col == Column::Name {
            name_w as usize
        } else {
            col.width() as usize
        };
        let style = if active {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.dim).add_modifier(Modifier::BOLD)
        };
        spans.push(Span::styled(fit(&title, w, col.right()), style));
    }
    Line::from(spans)
}

/// Fila de la tabla: una celda por columna, con resaltado si está seleccionada.
fn row_line(
    p: &ProcessInfo,
    selected: bool,
    cols: &[Column],
    total_mem: u64,
    theme: &Theme,
    width: u16,
) -> Line<'static> {
    let base = if selected {
        Style::default().bg(theme.selection)
    } else {
        Style::default()
    };
    let name_w = name_width(cols, width);
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", base));
        }
        let w = if *col == Column::Name {
            name_w as usize
        } else {
            col.width() as usize
        };
        let text = cell_text(*col, p, total_mem);
        spans.push(Span::styled(fit(&text, w, col.right()), base));
    }
    Line::from(spans)
}

/// Texto de una celda según la columna.
fn cell_text(col: Column, p: &ProcessInfo, total_mem: u64) -> String {
    match col {
        Column::Pid => p.pid.to_string(),
        Column::User => p.user.clone(),
        Column::Cpu => format!("{:.1}", p.cpu_percent),
        Column::Mem => {
            if total_mem > 0 {
                let pct = (p.mem_bytes as f64 / total_mem as f64 * 100.0).round() as i64;
                format!("{}({}%)", fmt_bytes_compact(p.mem_bytes), pct.clamp(0, 100))
            } else {
                fmt_bytes_compact(p.mem_bytes)
            }
        }
        Column::IoRead => fmt_rate(p.io_read_bps),
        Column::IoWrite => fmt_rate(p.io_write_bps),
        Column::State => p.state.to_string(),
        // La cmdline completa (si existe) es más informativa que el nombre;
        // se trunca al ancho de la columna y se muestra entera en el detalle.
        Column::Name => p
            .cmdline
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or(&p.name)
            .to_string(),
    }
}

/// Línea de detalle: cmdline del proceso seleccionado + contenedor, si lo hay.
fn detail_line(p: &ProcessInfo, theme: &Theme, width: u16) -> Line<'static> {
    let mut text = match &p.cmdline {
        Some(c) if !c.is_empty() => c.clone(),
        _ => p.name.clone(),
    };
    if let Some(container) = &p.container {
        text.push_str(&format!("  [{container}]"));
    }
    Line::from(Span::styled(
        fit(&text, width as usize, false),
        Style::default()
            .fg(theme.dim)
            .add_modifier(Modifier::ITALIC),
    ))
}

/// Mensaje cuando la lista (filtrada) está vacía.
fn empty_line(filter: &str, theme: &Theme, width: u16) -> Line<'static> {
    let text = if filter.is_empty() {
        "Sin procesos que mostrar".to_string()
    } else {
        format!("Sin coincidencias para «{filter}»")
    };
    Line::from(Span::styled(
        fit(&text, width as usize, false),
        Style::default().fg(theme.dim),
    ))
}

/// Ajusta `text` a exactamente `width` caracteres: sustituye los caracteres
/// de control por espacios (romperían la fila), trunca con `…` si es más
/// largo y rellena con espacios para alinear a la izquierda o derecha.
fn fit(text: &str, width: usize, right: bool) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let count = clean.chars().count();
    let mut s: String = if count > width {
        if width == 0 {
            return String::new();
        }
        let mut truncated: String = clean.chars().take(width - 1).collect();
        truncated.push('…');
        truncated
    } else {
        clean
    };
    let pad = width.saturating_sub(s.chars().count());
    if right {
        let mut out = String::with_capacity(width);
        for _ in 0..pad {
            out.push(' ');
        }
        out.push_str(&s);
        out
    } else {
        for _ in 0..pad {
            s.push(' ');
        }
        s
    }
}

/// Filtra y ordena la lista de procesos para mostrarla.
///
/// Función pura (testeable sin terminal): el filtro es una coincidencia
/// insensible a mayúsculas en nombre, usuario, PID o cmdline; el orden usa
/// el criterio elegido y, en caso de empate, el PID ascendente para que la
/// lista sea estable y determinista.
pub fn visible_rows<'a>(
    processes: &'a [ProcessInfo],
    sort: ProcessSort,
    desc: bool,
    filter: &str,
) -> Vec<&'a ProcessInfo> {
    let needle = filter.trim().to_ascii_lowercase();
    let mut rows: Vec<&ProcessInfo> = processes
        .iter()
        .filter(|p| {
            needle.is_empty()
                || p.name.to_ascii_lowercase().contains(&needle)
                || p.user.to_ascii_lowercase().contains(&needle)
                || p.pid.to_string().contains(&needle)
                || p.cmdline
                    .as_deref()
                    .is_some_and(|c| c.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    rows.sort_by(|a, b| {
        let ord = match sort {
            ProcessSort::Cpu => a
                .cpu_percent
                .partial_cmp(&b.cpu_percent)
                .unwrap_or(Ordering::Equal),
            ProcessSort::Mem => a.mem_bytes.cmp(&b.mem_bytes),
            ProcessSort::Io => (a.io_read_bps + a.io_write_bps)
                .partial_cmp(&(b.io_read_bps + b.io_write_bps))
                .unwrap_or(Ordering::Equal),
            ProcessSort::Pid => a.pid.cmp(&b.pid),
            ProcessSort::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
        };
        if desc {
            ord.reverse().then_with(|| a.pid.cmp(&b.pid))
        } else {
            ord.then_with(|| a.pid.cmp(&b.pid))
        }
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, name: &str, cpu: f32, mem: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.to_string(),
            user: "root".to_string(),
            state: 'S',
            cpu_percent: cpu,
            mem_bytes: mem,
            io_read_bps: 0.0,
            io_write_bps: 0.0,
            cmdline: None,
            container: None,
        }
    }

    #[test]
    fn ordena_por_cpu_con_desempate_por_pid() {
        let ps = vec![
            proc(3, "c", 10.0, 0),
            proc(1, "a", 50.0, 0),
            proc(2, "b", 50.0, 0),
        ];
        let desc: Vec<u32> = visible_rows(&ps, ProcessSort::Cpu, true, "")
            .iter()
            .map(|p| p.pid)
            .collect();
        assert_eq!(desc, vec![1, 2, 3]);
        let asc: Vec<u32> = visible_rows(&ps, ProcessSort::Cpu, false, "")
            .iter()
            .map(|p| p.pid)
            .collect();
        assert_eq!(asc, vec![3, 1, 2]);
    }

    #[test]
    fn ordena_por_nombre_y_memoria() {
        let ps = vec![
            proc(1, "zebra", 0.0, 500),
            proc(2, "alpha", 0.0, 1500),
            proc(3, "mid", 0.0, 100),
        ];
        let names: Vec<&str> = visible_rows(&ps, ProcessSort::Name, false, "")
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, vec!["alpha", "mid", "zebra"]);
        let mem: Vec<u32> = visible_rows(&ps, ProcessSort::Mem, true, "")
            .iter()
            .map(|p| p.pid)
            .collect();
        assert_eq!(mem, vec![2, 1, 3]);
    }

    #[test]
    fn el_filtro_busca_en_nombre_pid_y_cmdline() {
        let mut py = proc(4242, "python3", 0.0, 0);
        py.cmdline = Some("python3 /opt/train.py --lr 0.1".to_string());
        let ps = vec![py, proc(7, "nginx", 0.0, 0)];

        assert_eq!(visible_rows(&ps, ProcessSort::Pid, false, "ngin").len(), 1);
        // Búsqueda por substring del PID.
        assert_eq!(visible_rows(&ps, ProcessSort::Pid, false, "242").len(), 1);
        // Búsqueda dentro de la cmdline.
        assert_eq!(
            visible_rows(&ps, ProcessSort::Pid, false, "train.py").len(),
            1
        );
        // Insensible a mayúsculas.
        assert_eq!(visible_rows(&ps, ProcessSort::Pid, false, "NGINX").len(), 1);
        // Sin coincidencias y filtro vacío.
        assert!(visible_rows(&ps, ProcessSort::Pid, false, "nada").is_empty());
        assert_eq!(visible_rows(&ps, ProcessSort::Pid, false, "").len(), 2);
    }

    #[test]
    fn fit_ajusta_trunca_y_sanea() {
        // Rellena a la izquierda/derecha exactamente al ancho.
        assert_eq!(fit("ab", 5, false), "ab   ");
        assert_eq!(fit("ab", 5, true), "   ab");
        // Trunca con ellipsis cuando excede el ancho.
        assert_eq!(fit("abcdef", 4, false), "abc…");
        // Los caracteres de control no rompen la fila (5 chars = ancho exacto).
        assert_eq!(fit("a\nb\tc", 5, false), "a b c");
        // Ancho cero: siempre vacío.
        assert_eq!(fit("algo", 0, false), "");
    }

    #[test]
    fn las_columnas_se_adaptan_al_ancho() {
        assert_eq!(table_columns(100).len(), 8);
        assert_eq!(table_columns(60).len(), 5);
        assert_eq!(table_columns(30).len(), 4);
        // NAME siempre recibe el resto (nunca paniquea en anchos raros).
        let cols = table_columns(24);
        let _ = name_width(&cols, 24);
    }
}

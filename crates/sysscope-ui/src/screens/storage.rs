//! Storage — sistemas de archivos y analizador de directorios (Etapa 3).
//!
//! Mapa de ocupación (treemap): franja superior de solo visualización con
//! un rectángulo proporcional al espacio usado por filesystem, teñido con
//! la rampa de uso. Panel izquierdo: tabla de filesystems montados (montaje,
//! tipo, usado/total, barra degradada, tendencia de la sesión y crecimiento
//! desde la primera muestra). Panel derecho: resultado del análisis de
//! directorios bajo demanda (tecla `a`).
//!
//! Los datos vienen de `snapshot.disks` (recolector con `statvfs` +
//! `/proc/diskstats`) y `snapshot.analysis`; esta pantalla nunca lee el
//! sistema directamente.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use sysscope_core::models::{FileSystemSnapshot, SystemSnapshot};

use crate::app::App;
use crate::components::{
    fit, fmt_bytes_compact, label_fits, panel_block, render_status_message, sparkline_string,
    treemap, usage_bar_spans, TreeMapItem,
};
use crate::themes::{palette_rgb, Theme};

/// Altura mínima del área de la pantalla para mostrar el panel del analizador.
const MIN_HEIGHT_SPLIT: u16 = 12;

/// Altura mínima del cuerpo para añadir el mapa de ocupación (treemap).
const MIN_HEIGHT_TREEMAP: u16 = 18;

/// Altura del panel del mapa de ocupación (borde + 4 filas útiles).
const TREEMAP_HEIGHT: u16 = 6;

/// Columnas de la tabla de filesystems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Col {
    Mount,
    FsType,
    Size,
    Usage,
    Trend,
    Delta,
}

/// Selección de columnas según el ancho disponible (layout adaptativo: en
/// terminales estrechas se ocultan tipo, tendencia y crecimiento).
fn table_columns(width: u16) -> Vec<Col> {
    use Col::*;
    if width >= 88 {
        vec![Mount, FsType, Size, Usage, Trend, Delta]
    } else if width >= 56 {
        vec![Mount, Size, Usage]
    } else if width >= 36 {
        vec![Mount, Usage]
    } else {
        vec![Mount]
    }
}

/// Ancho fijo de una columna (0 para `Mount`, que toma el resto).
fn col_width(col: Col) -> u16 {
    match col {
        Col::Mount => 0,
        Col::FsType => 8,
        // Suficiente para "999.9G / 999.9G" sin truncar.
        Col::Size => 16,
        Col::Usage => 15,
        Col::Trend => 12,
        Col::Delta => 6,
    }
}

/// Ancho disponible para la columna MONTAJE (resto menos fijas y separadores).
fn mount_width(cols: &[Col], width: u16) -> u16 {
    let fixed: u16 = cols
        .iter()
        .filter(|c| **c != Col::Mount)
        .map(|c| col_width(*c))
        .sum();
    let separators = cols.len().saturating_sub(1) as u16;
    width.saturating_sub(fixed + separators)
}

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    // Mapa de ocupación (solo visualización) arriba cuando hay altura y
    // datos de uso; el resto se reparte como siempre.
    let disks = &snapshot.disks;
    let has_fs = disks.status.is_available() && !disks.filesystems.is_empty();
    let (main_area, map_area) = if area.height >= MIN_HEIGHT_TREEMAP && has_fs {
        let r =
            Layout::vertical([Constraint::Length(TREEMAP_HEIGHT), Constraint::Min(0)]).split(area);
        (r[1], Some(r[0]))
    } else {
        (area, None)
    };

    // Distribución adaptativa: con altura suficiente se añade el panel del
    // analizador (lado a lado si hay ancho, apilado si no).
    let (fs_area, an_area) = if main_area.height < MIN_HEIGHT_SPLIT {
        (main_area, None)
    } else if main_area.width >= 88 {
        let r = Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(main_area);
        (r[0], Some(r[1]))
    } else {
        let r = Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(main_area);
        (r[0], Some(r[1]))
    };

    render_filesystems(frame, fs_area, snapshot, app, app.focused_panel == 0);
    if let Some(a) = an_area {
        render_analyzer(frame, a, snapshot, app, app.focused_panel == 1);
    }
    if let Some(t) = map_area {
        render_treemap(frame, t, snapshot, app);
    }
}

/// Mapa de ocupación tipo treemap: un rectángulo por filesystem con área
/// proporcional a su espacio usado, teñido con la rampa de uso (suavizada
/// por EMA solo en el matiz). Las etiquetas se dibujan cuando la celda es
/// legible; el texto se adapta (negro/blanco) al brillo del fondo.
fn render_treemap(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Mapa de ocupación", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let disks = &snapshot.disks;
    if !disks.status.is_available() {
        render_status_message(frame, inner, &disks.status, theme);
        return;
    }
    let items: Vec<TreeMapItem> = disks
        .filesystems
        .iter()
        .enumerate()
        .filter(|(_, fs)| fs.used > 0)
        .map(|(i, fs)| TreeMapItem {
            index: i,
            value: fs.used,
            label: &fs.mount_point,
        })
        .collect();
    let rects = treemap(&items, inner);
    if rects.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Sin espacio usado",
                Style::default().fg(theme.dim),
            ))),
            inner,
        );
        return;
    }
    for r in rects {
        let fs = &disks.filesystems[r.item];
        let cell = Rect::new(inner.x + r.x, inner.y + r.y, r.w, r.h);
        let smooth = app.color_value(&format!("disk:{}", fs.mount_point), fs.usage_percent);
        let bg = theme.usage_gradient(smooth);
        frame.render_widget(Block::default().style(Style::default().bg(bg)), cell);
        if label_fits(r.w, r.h) {
            let (pr, pg, pb) = palette_rgb(match bg {
                Color::Indexed(i) => i,
                _ => 0,
            });
            let lum = (pr as u32 * 299 + pg as u32 * 587 + pb as u32 * 114) / 1000;
            let fg = if lum > 120 {
                Color::Black
            } else {
                Color::White
            };
            let label = format!(
                " {} {:.0}%",
                fit(&fs.mount_point, r.w.saturating_sub(7) as usize, false),
                fs.usage_percent
            );
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    label,
                    Style::default().fg(fg).add_modifier(Modifier::BOLD),
                ))),
                cell,
            );
        }
    }
}

/// Panel de sistemas de archivos montados.
fn render_filesystems(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block("Sistemas de archivos", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let disks = &snapshot.disks;
    if !disks.status.is_available() {
        render_status_message(frame, inner, &disks.status, theme);
        return;
    }

    let cols = table_columns(inner.width);
    let header = header_line(&cols, theme, inner.width);
    let mut lines = Vec::with_capacity(disks.filesystems.len() + 1);
    lines.push(header);
    if disks.filesystems.is_empty() {
        lines.push(fit_line(
            "Sin sistemas de archivos montados",
            inner.width as usize,
            theme.dim,
            false,
        ));
    } else {
        for fs in &disks.filesystems {
            lines.push(row_line(fs, &cols, app, theme, inner.width));
        }
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Cabecera de la tabla de filesystems.
fn header_line(cols: &[Col], theme: &Theme, width: u16) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let w = if *col == Col::Mount {
            mount_width(cols, width)
        } else {
            col_width(*col)
        };
        let title = match col {
            Col::Mount => "MONTAJE",
            Col::FsType => "TIPO",
            Col::Size => "USADO/TOTAL",
            Col::Usage => "USO",
            Col::Trend => "TREN",
            Col::Delta => "Δ",
        };
        spans.push(Span::styled(
            fit(
                title,
                w as usize,
                matches!(col, Col::Size | Col::Usage | Col::Delta),
            ),
            Style::default().fg(theme.dim).add_modifier(Modifier::BOLD),
        ));
    }
    Line::from(spans)
}

/// Fila de un filesystem: una celda por columna visible. La columna USO lleva
/// la barra con degradado por celda y el porcentaje teñido con el valor
/// suavizado (EMA); la tendencia mantiene el micrográfico de bloques.
fn row_line(
    fs: &FileSystemSnapshot,
    cols: &[Col],
    app: &App,
    theme: &Theme,
    width: u16,
) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let w = if *col == Col::Mount {
            mount_width(cols, width)
        } else {
            col_width(*col)
        };
        // USO: varios spans (degradado por celda + % suavizado).
        if *col == Col::Usage {
            let smooth = app.color_value(&format!("disk:{}", fs.mount_point), fs.usage_percent);
            spans.extend(usage_bar_spans(fs.usage_percent, 10, theme));
            spans.push(Span::styled(
                format!(" {:3.0}%", fs.usage_percent),
                Style::default().fg(theme.usage_gradient(smooth)),
            ));
            continue;
        }
        let (text, style) = match col {
            Col::Mount => (fs.mount_point.clone(), Style::default().fg(theme.fg)),
            Col::FsType => (fs.fs_type.clone(), Style::default().fg(theme.dim)),
            Col::Size => (
                format!(
                    "{} / {}",
                    fmt_bytes_compact(fs.used),
                    fmt_bytes_compact(fs.total)
                ),
                Style::default().fg(theme.fg),
            ),
            Col::Usage => (String::new(), Style::default()), // inalcanzable: ramificada antes
            Col::Trend => {
                let t = trend_string(app.disk_history.get(&fs.mount_point), 12);
                (
                    if t.is_empty() { "…".to_string() } else { t },
                    Style::default().fg(theme.accent),
                )
            }
            Col::Delta => {
                let color = if fs.growth_percent >= 0.5 {
                    theme.warning
                } else if fs.growth_percent <= -0.5 {
                    theme.ok
                } else {
                    theme.dim
                };
                (
                    format!("{:+.1}", fs.growth_percent),
                    Style::default().fg(color),
                )
            }
        };
        spans.push(Span::styled(
            fit(
                &text,
                w as usize,
                matches!(col, Col::Size | Col::Usage | Col::Delta),
            ),
            style,
        ));
    }
    Line::from(spans)
}

/// Sparkline de tendencia de un montaje: escala relativa a su propio máximo y
/// ventana de los últimos `width` caracteres (la serie completa llega hasta
/// `HISTORY_LEN` muestras).
fn trend_string(history: Option<&Vec<u64>>, width: usize) -> String {
    let Some(vals) = history.filter(|v| v.len() >= 2) else {
        return String::new();
    };
    let max = vals.iter().copied().max().unwrap_or(1).max(1);
    let s = sparkline_string(vals, max);
    let chars: Vec<char> = s.chars().collect();
    chars[chars.len().saturating_sub(width)..].iter().collect()
}

/// Panel del analizador de directorios (resultados bajo demanda).
fn render_analyzer(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block("Analizador de directorios", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    if app.analysis_busy {
        lines.push(fit_line(
            &format!("Analizando {}…", app.analyze_dir),
            inner.width as usize,
            theme.accent,
            false,
        ));
        lines.push(fit_line(
            "escaneo acotado en segundo plano",
            inner.width as usize,
            theme.dim,
            false,
        ));
    } else if let Some(a) = &snapshot.analysis {
        lines.push(fit_line(&a.root, inner.width as usize, theme.accent, true));
        lines.push(fit_line(
            &format!(
                "{} · {} {} · {} {} · {:.1} s",
                fmt_bytes_compact(a.total_bytes),
                a.file_count,
                if a.file_count == 1 {
                    "archivo"
                } else {
                    "archivos"
                },
                a.dir_count,
                if a.dir_count == 1 { "dir" } else { "dirs" },
                a.elapsed_ms as f64 / 1000.0,
            ),
            inner.width as usize,
            theme.fg,
            false,
        ));
        if a.truncated {
            lines.push(fit_line(
                "⚠ tope de archivos alcanzado: lista parcial",
                inner.width as usize,
                theme.warning,
                false,
            ));
        }
        if a.errors > 0 {
            lines.push(fit_line(
                &format!(
                    "{} {} de acceso",
                    a.errors,
                    if a.errors == 1 { "error" } else { "errores" }
                ),
                inner.width as usize,
                theme.dim,
                false,
            ));
        }
        lines.push(Line::from(""));
        if a.entries.is_empty() {
            lines.push(fit_line(
                "Sin archivos que mostrar",
                inner.width as usize,
                theme.dim,
                false,
            ));
        } else {
            for e in &a.entries {
                let text = format!("{:>9}  {}", fmt_bytes_compact(e.bytes), e.path);
                lines.push(fit_line(&text, inner.width as usize, theme.fg, false));
            }
        }
    } else {
        let dir = if app.analyze_dir.is_empty() {
            "el directorio configurado".to_string()
        } else {
            app.analyze_dir.clone()
        };
        lines.push(fit_line(
            &format!("Pulsa 'a' para analizar: {dir}"),
            inner.width as usize,
            theme.dim,
            false,
        ));
        lines.push(fit_line(
            "totales, recuentos y mayores archivos",
            inner.width as usize,
            theme.dim,
            false,
        ));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Como [`fit`], pero directo a una [`Line`] con estilo.
fn fit_line(text: &str, width: usize, color: ratatui::style::Color, bold: bool) -> Line<'static> {
    let mut style = Style::default().fg(color);
    if bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    Line::from(Span::styled(fit(text, width, false), style))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_columnas_se_adaptan_al_ancho() {
        assert_eq!(table_columns(100).len(), 6);
        assert_eq!(table_columns(60).len(), 3);
        assert_eq!(table_columns(40).len(), 2);
        assert_eq!(table_columns(24).len(), 1);
        // MONTAJE siempre recibe el resto (nunca paniquea en anchos raros).
        let cols = table_columns(88);
        let w = mount_width(&cols, 88);
        assert!(w > 0);
        // Con las 6 columnas el resto debe dar justo el ancho disponible.
        let fixed: u16 = cols.iter().map(|c| col_width(*c)).sum();
        assert_eq!(w + fixed + (cols.len() as u16 - 1), 88);
    }

    #[test]
    fn la_tendencia_ventana_los_ultimos_valores() {
        // Serie corta: se muestra completa (10/40 = 25% → ▂, 40/40 → █).
        assert_eq!(trend_string(Some(&vec![10, 40]), 12), "▂█");
        // Serie larga: solo la ventana final.
        let long: Vec<u64> = (0..50).collect();
        let t = trend_string(Some(&long), 5);
        assert_eq!(t.chars().count(), 5);
        // Menos de 2 muestras o None: vacío (la UI muestra "…").
        assert_eq!(trend_string(None, 12), "");
        assert_eq!(trend_string(Some(&vec![7]), 12), "");
    }
}

//! Alerts & History — bandeja de alertas + tendencias del historial
//! persistente (Etapa 7).
//!
//! Panel superior **Alertas**: alertas activas del motor de umbrales con
//! histéresis (`sysscope-analytics`), ordenadas por severidad, con su valor,
//! el umbral cruzado y la hora de inicio del episodio. Panel inferior
//! **Tendencias**: gráfico braille por métrica (CPU, RAM, RX y TX) con sus
//! estadísticas (media · máx), leído del historial SQLite
//! (`snapshot.trends`, ventana de 1 h). El submuestreo conserva picos y
//! valles (min-max por grupo); la escala es fija 0–100 % en CPU/RAM y
//! relativa al máximo de la serie en las tasas de red (visible en «máx»).
//!
//! Con el historial desactivado (`--no-history` o `[history] enabled =
//! false`) el panel de tendencias lo muestra honestamente; las métricas no
//! disponibles en una muestra son huecos (`None`), nunca ceros. Las alertas
//! resueltas por histéresis desaparecen solas de la bandeja. `Tab` resalta el
//! panel enfocado.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{Alert, AlertSeverity, MetricStatus, SystemSnapshot, TrendPoint};

use crate::app::App;
use crate::components::{fit, fmt_rate, panel_block, render_series, render_status_message};
use crate::layout;
use crate::themes::Theme;

/// Altura mínima del área para mostrar los dos paneles (debajo: solo la
/// bandeja de alertas, que es el motivo de mirar la pantalla).
const MIN_HEIGHT_SPLIT: u16 = 12;

/// Etiqueta de la ventana de tendencias (debe reflejar `TREND_WINDOW_MS` en
/// `sysscope-analytics`).
const WINDOW_LABEL: &str = "1 h";

/// Ancho reservado al campo de estadísticas de cada fila de tendencia
/// ("media X · máx Y", la forma más larga razonable).
const STATS_WIDTH: usize = 31;

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    // Distribución adaptativa: alertas arriba (55 %) y tendencias abajo
    // (45 %). En terminales muy pequeñas solo la bandeja.
    let (alerts_area, trends_area) = if area.height < MIN_HEIGHT_SPLIT {
        (area, None)
    } else {
        let parts = layout::split_vertical(area, &[55, 45]);
        (parts[0], Some(parts[1]))
    };

    render_alerts(frame, alerts_area, snapshot, app, app.focused_panel == 0);
    if let Some(t) = trends_area {
        render_trends(frame, t, snapshot, app, app.focused_panel == 1);
    }
}

/// Panel de alertas: línea de estado + una fila por alerta (críticas primero,
/// ya las entrega el motor ordenadas).
fn render_alerts(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block("Alertas", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para una lista útil: solo el borde.
    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let alerts = &snapshot.alerts;
    let mut lines = vec![alerts_status_line(alerts, theme)];
    for a in alerts {
        lines.push(alert_line(a, theme));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Línea de estado de la bandeja: resumen por severidad o "todo en verde".
fn alerts_status_line(alerts: &[Alert], theme: &Theme) -> Line<'static> {
    if alerts.is_empty() {
        return Line::from(Span::styled(
            "Sin alertas activas — todo dentro de umbrales",
            Style::default().fg(theme.ok),
        ));
    }
    let crit = alerts
        .iter()
        .filter(|a| a.severity == AlertSeverity::Critical)
        .count();
    let warn = alerts
        .iter()
        .filter(|a| a.severity == AlertSeverity::Warning)
        .count();
    let mut parts = vec![format!(
        "{} activa{}",
        alerts.len(),
        if alerts.len() == 1 { "" } else { "s" }
    )];
    if crit > 0 {
        parts.push(format!(
            "{crit} crítica{}",
            if crit == 1 { "" } else { "s" }
        ));
    }
    if warn > 0 {
        parts.push(format!(
            "{warn} advertencia{}",
            if warn == 1 { "" } else { "s" }
        ));
    }
    Line::from(Span::styled(
        parts.join(" · "),
        Style::default()
            .fg(if crit > 0 {
                theme.critical
            } else {
                theme.warning
            })
            .add_modifier(Modifier::BOLD),
    ))
}

/// Una alerta: severidad con color, título, mensaje y inicio del episodio.
fn alert_line(alert: &Alert, theme: &Theme) -> Line<'static> {
    let color = match alert.severity {
        AlertSeverity::Critical => theme.critical,
        AlertSeverity::Warning => theme.warning,
        AlertSeverity::Info => theme.accent,
    };
    let since = chrono::DateTime::from_timestamp_millis(alert.timestamp as i64)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "——:——:——".to_string());
    Line::from(vec![
        Span::styled("● ", Style::default().fg(color)),
        Span::styled(
            format!("{}: ", alert.title),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(alert.message.clone()),
        Span::styled(format!("  desde {since}"), Style::default().fg(theme.dim)),
    ])
}

/// Panel de tendencias: estado + una fila por métrica (sparkline + stats).
fn render_trends(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block(
        &format!("Tendencias (última {WINDOW_LABEL})"),
        theme,
        focused,
    );
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 20 || inner.height < 3 {
        return;
    }

    let trends = &snapshot.trends;
    if !trends.status.is_available() {
        if trends.status == MetricStatus::Unsupported {
            // Historial desactivado: estado honesto, no «esperando datos».
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "Historial desactivado (--no-history o [history] enabled = false)",
                    Style::default().fg(theme.dim),
                ))),
                inner,
            );
        } else {
            render_status_message(frame, inner, &trends.status, theme);
        }
        return;
    }

    let n = trends.sample_count();
    let status = if n == 0 {
        format!("Aún no hay muestras en la ventana de {WINDOW_LABEL}")
    } else {
        format!(
            "{n} muestra{} · ventana {WINDOW_LABEL}",
            if n == 1 { "" } else { "s" }
        )
    };

    let graph_w = spark_width(inner.width as usize);
    // Altura del gráfico por métrica: crece con el panel (1–3 filas) dejando
    // una fila para el estado; cada bloque comparte su primera fila con la
    // etiqueta y las estadísticas.
    let graph_h = ((inner.height as usize).saturating_sub(1) / 4).clamp(1, 3);
    let mut lines = vec![Line::from(Span::styled(
        status,
        Style::default().fg(theme.dim),
    ))];

    push_trend_block(
        &mut lines,
        "CPU",
        &trends.cpu,
        Some(100),
        graph_w,
        graph_h,
        app,
        theme,
    );
    push_trend_block(
        &mut lines,
        "RAM",
        &trends.memory,
        Some(100),
        graph_w,
        graph_h,
        app,
        theme,
    );
    push_trend_block(
        &mut lines,
        "RX",
        &trends.net_rx,
        None,
        graph_w,
        graph_h,
        app,
        theme,
    );
    push_trend_block(
        &mut lines,
        "TX",
        &trends.net_tx,
        None,
        graph_w,
        graph_h,
        app,
        theme,
    );
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Un bloque de tendencia: etiqueta + estadísticas en la primera fila y
/// debajo el gráfico (braille/blocks/ascii según `[ui] graphics`) con el
/// color de identidad de la métrica (CPU esmeralda, RAM/RX cian, TX
/// violeta). `fixed_scale` = tope fijo de la escala (porcentajes); `None` =
/// escala relativa al máximo de la propia serie (tasas de red, cuyo máximo
/// muestran las estadísticas). Sin datos: solo la fila de estadísticas
/// honesta, nunca un gráfico de ceros inventados.
#[allow(clippy::too_many_arguments)]
fn push_trend_block(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    points: &[TrendPoint],
    fixed_scale: Option<u64>,
    graph_w: usize,
    graph_h: usize,
    app: &App,
    theme: &Theme,
) {
    let stats = match series_stats(points) {
        None => "sin datos".to_string(),
        Some((avg, max)) => match fixed_scale {
            Some(_) => format!("media {avg:.0} % · máx {max:.0} %"),
            None => format!("media {} · máx {}", fmt_rate(avg), fmt_rate(max)),
        },
    };

    // Huecos honestos: los puntos sin dato se omiten (la serie se
    // comprime; el valor nunca se inventa).
    let vals: Vec<u64> = points
        .iter()
        .filter_map(|p| p.value)
        .map(|v| v as u64)
        .collect();
    if vals.is_empty() || graph_w == 0 {
        lines.push(Line::from(vec![
            Span::styled(format!("{label:<4} "), Style::default().fg(theme.fg)),
            Span::styled(
                fit(&stats, STATS_WIDTH, true),
                Style::default().fg(theme.dim),
            ),
        ]));
        return;
    }

    let scale = fixed_scale.unwrap_or_else(|| vals.iter().copied().max().unwrap_or(1).max(1));
    let stroke = Style::default().fg(match label {
        "CPU" => theme.ok,
        "RAM" => theme.accent,
        "RX" => theme.rx,
        _ => theme.tx,
    });
    // El submuestreo min-max (preserva picos y valles) vive en `render_series`.
    let graph = render_series(app.graphics, &vals, graph_w, graph_h, scale, stroke);

    // Primera fila: etiqueta + fila superior del gráfico + estadísticas.
    let mut spans = vec![Span::styled(
        format!("{label:<4} "),
        Style::default().fg(theme.fg),
    )];
    if let Some(g) = graph.first() {
        spans.extend(g.spans.iter().cloned());
    }
    spans.push(Span::styled(
        fit(&stats, STATS_WIDTH, true),
        Style::default().fg(theme.dim),
    ));
    lines.push(Line::from(spans));
    // Filas restantes del gráfico, alineadas bajo la etiqueta.
    for g in graph.iter().skip(1) {
        let mut row = vec![Span::raw(" ".repeat(5))];
        row.extend(g.spans.iter().cloned());
        lines.push(Line::from(row));
    }
}

/// Ancho disponible para el gráfico: tras la etiqueta y el campo de
/// estadísticas. Debajo de un mínimo razonable, mejor sin gráfico.
fn spark_width(total: usize) -> usize {
    let available = total.saturating_sub(5 + STATS_WIDTH);
    if available < 8 {
        0
    } else {
        available
    }
}

/// `(media, máximo)` de los puntos con dato; `None` si la serie no tiene
/// ninguno (huecos honestos, no ceros).
fn series_stats(points: &[TrendPoint]) -> Option<(f64, f64)> {
    let mut sum = 0.0;
    let mut max = f64::MIN;
    let mut n = 0usize;
    for p in points {
        if let Some(v) = p.value {
            sum += v;
            max = max.max(v);
            n += 1;
        }
    }
    (n > 0).then(|| (sum / n as f64, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(ts: u64, value: Option<f64>) -> TrendPoint {
        TrendPoint { ts, value }
    }

    #[test]
    fn las_estadisticas_ignoran_los_huecos() {
        assert_eq!(series_stats(&[]), None);
        assert_eq!(series_stats(&[pt(1, None), pt(2, None)]), None);
        let s = series_stats(&[pt(1, Some(10.0)), pt(2, None), pt(3, Some(20.0))]);
        assert_eq!(s, Some((15.0, 20.0)));
    }

    #[test]
    fn el_ancho_para_la_sparkline_respeta_el_minimo() {
        assert_eq!(spark_width(20), 0); // demasiado estrecha
        assert!(spark_width(116) >= 8); // terminal típica: hay gráfico
    }

    #[test]
    fn el_estado_de_la_bandeja_resume_por_severidad() {
        let theme = crate::themes::DARK;
        let empty = alerts_status_line(&[], &theme);
        assert!(empty.to_string().contains("Sin alertas activas"));

        let alerts = vec![
            Alert {
                id: "cpu".into(),
                severity: AlertSeverity::Critical,
                title: "CPU".into(),
                message: "96 % ≥ umbral crítico 95 %".into(),
                timestamp: 0,
                state: sysscope_core::models::AlertState::Active,
            },
            Alert {
                id: "memory".into(),
                severity: AlertSeverity::Warning,
                title: "Memoria".into(),
                message: "88 % ≥ umbral de aviso 85 %".into(),
                timestamp: 0,
                state: sysscope_core::models::AlertState::Active,
            },
            Alert {
                id: "swap".into(),
                severity: AlertSeverity::Warning,
                title: "Swap".into(),
                message: "75 % ≥ umbral de aviso 70 %".into(),
                timestamp: 0,
                state: sysscope_core::models::AlertState::Active,
            },
        ];
        let line = alerts_status_line(&alerts, &theme).to_string();
        assert!(line.contains("3 activas"), "{line}");
        assert!(line.contains("1 crítica "), "{line}"); // singular
        assert!(line.contains("2 advertencias"), "{line}");
        // Singular: "1 activa" (no "1 activas").
        let one = &alerts[..1];
        let line = alerts_status_line(one, &theme).to_string();
        assert!(line.starts_with("1 activa ·"), "{line}");
    }
}

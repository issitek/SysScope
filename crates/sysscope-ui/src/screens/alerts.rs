//! Alerts & History — bandeja de alertas + tendencias del historial
//! persistente (Etapa 7).
//!
//! Panel superior **Alertas**: alertas activas del motor de umbrales con
//! histéresis (`sysscope-analytics`), ordenadas por severidad, con su valor,
//! el umbral cruzado y la hora de inicio del episodio. Panel inferior
//! **Tendencias**: sparklines de CPU, RAM y red (RX/TX) leídas del historial
//! SQLite (`snapshot.trends`, ventana de 1 h).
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
use crate::components::{fit, fmt_rate, panel_block, render_status_message, sparkline_string};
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
    let mut lines = vec![Line::from(Span::styled(
        status,
        Style::default().fg(theme.dim),
    ))];

    let spark_w = spark_width(inner.width as usize);
    push_trend_row(&mut lines, "CPU", &trends.cpu, Some(100.0), spark_w, theme);
    push_trend_row(
        &mut lines,
        "RAM",
        &trends.memory,
        Some(100.0),
        spark_w,
        theme,
    );
    push_trend_row(&mut lines, "RX", &trends.net_rx, None, spark_w, theme);
    push_trend_row(&mut lines, "TX", &trends.net_tx, None, spark_w, theme);
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Una fila de tendencia: etiqueta, sparkline (si hay ancho) y estadísticas a
/// la derecha. `fixed_scale` = tope fijo de la escala (porcentajes); `None` =
/// escala relativa al máximo de la propia serie (tasas de red).
fn push_trend_row(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    points: &[TrendPoint],
    fixed_scale: Option<f64>,
    spark_w: usize,
    theme: &Theme,
) {
    let stats = match series_stats(points) {
        None => "sin datos".to_string(),
        Some((avg, max)) => match fixed_scale {
            Some(_) => format!("media {avg:.0} % · máx {max:.0} %"),
            None => format!("media {} · máx {}", fmt_rate(avg), fmt_rate(max)),
        },
    };

    let mut spans = vec![Span::styled(
        format!("{label:<4} "),
        Style::default().fg(theme.fg),
    )];
    if spark_w > 0 {
        let vals = bucket_values(points, spark_w);
        let scale = match fixed_scale {
            Some(s) => s,
            None => vals
                .iter()
                .map(|&v| v as f64)
                .fold(0.0_f64, f64::max)
                .max(1.0),
        };
        let spark = sparkline_string(&vals, scale as u64);
        spans.push(Span::styled(spark, Style::default().fg(theme.accent)));
    }
    spans.push(Span::styled(
        fit(&stats, STATS_WIDTH, true),
        Style::default().fg(theme.dim),
    ));
    lines.push(Line::from(spans));
}

/// Ancho disponible para la sparkline: tras la etiqueta y el campo de
/// estadísticas. Debajo de un mínimo razonable, mejor sin gráfico.
fn spark_width(total: usize) -> usize {
    let available = total.saturating_sub(5 + STATS_WIDTH);
    if available < 8 {
        0
    } else {
        available
    }
}

/// Remuestra una serie a como máximo `buckets` valores promediando grupos
/// contiguos por índice (el muestreo del historial es aproximadamente
/// uniforme). Los puntos sin dato se omiten: los huecos se comprimen en el
/// gráfico —honestos en el valor, no en el tiempo.
fn bucket_values(points: &[TrendPoint], buckets: usize) -> Vec<u64> {
    let vals: Vec<f64> = points.iter().filter_map(|p| p.value).collect();
    if vals.is_empty() || buckets == 0 {
        return Vec::new();
    }
    if vals.len() <= buckets {
        return vals.iter().map(|&v| v as u64).collect();
    }
    let n = vals.len();
    (0..buckets)
        .map(|b| {
            let start = b * n / buckets;
            let end = (((b + 1) * n) / buckets).max(start + 1);
            vals[start..end].iter().sum::<f64>() / (end - start) as f64
        })
        .map(|v| v as u64)
        .collect()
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
    fn bucket_vacia_o_cero_da_serie_vacia() {
        assert!(bucket_values(&[], 10).is_empty());
        assert!(bucket_values(&[pt(1, Some(5.0))], 0).is_empty());
    }

    #[test]
    fn serie_corta_pasa_sin_remuestro() {
        let pts = vec![pt(1, Some(10.0)), pt(2, Some(20.5)), pt(3, None)];
        // Solo los puntos con dato: 10 y 20 (el hueco se omite).
        assert_eq!(bucket_values(&pts, 10), vec![10, 20]);
    }

    #[test]
    fn serie_larga_se_promedia_por_grupos_contiguos() {
        let pts: Vec<TrendPoint> = (0..10).map(|i| pt(i, Some(1.0))).collect();
        let b = bucket_values(&pts, 5);
        assert_eq!(b.len(), 5);
        assert_eq!(b, vec![1, 1, 1, 1, 1]);
        // Con valores distintos: grupos de 2 → medias 3 y 7.
        let pts: Vec<TrendPoint> = vec![
            pt(0, Some(2.0)),
            pt(1, Some(4.0)),
            pt(2, Some(6.0)),
            pt(3, Some(8.0)),
        ];
        assert_eq!(bucket_values(&pts, 2), vec![3, 7]);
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

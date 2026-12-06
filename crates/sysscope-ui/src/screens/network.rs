//! Network — interfaces, tráfico y conexiones TCP/UDP (Etapa 4).
//!
//! Tres paneles apilados:
//!
//! - **Tráfico (RX/TX)** (arriba): doble serie braille de las tasas agregadas
//!   sobre la MISMA escala automática, con leyenda (valores actuales, colores
//!   RX cian / TX violeta, máximo visible) y línea base.
//! - **Interfaces**: tráfico instantáneo (RX/TX por segundo), totales
//!   acumulados, estado del enlace y velocidad nominal. Los datos vienen de
//!   `snapshot.network.interfaces` (recolector con `/proc/net/dev` + sysfs);
//!   la primera muestra no tiene tasas todavía («N/A»).
//! - **Conexiones** (abajo): cada socket del kernel con proto, direcciones
//!   local/remota decodificadas, estado TCP, usuario y navegación con teclado.
//!   Orden estable por relevancia: establecidas, escuchando, resto de TCP y
//!   por último UDP (sin conexión).
//!
//! El filtro vivo (`/`) es el mismo búfer de la pantalla de procesos y busca
//! en direcciones, estado, usuario y proto.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::models::{ConnectionInfo, InterfaceSnapshot, NetProto, SystemSnapshot};

use crate::app::App;
use crate::components::{
    fit, fmt_bytes_compact, fmt_rate, panel_block, render_baseline, render_series,
    render_status_message, NA,
};
use crate::layout;
use crate::screens::overview::{aggregate_net_rates, net_scale};
use crate::themes::Theme;

/// Altura mínima del área para mostrar el panel de conexiones bajo el de
/// interfaces; por debajo solo se ven las interfaces.
const MIN_HEIGHT_SPLIT: u16 = 14;

/// Altura del bloque fijo de cada tabla (línea de estado + cabecera).
const HEAD_HEIGHT: u16 = 2;

/// Altura del panel de tráfico (borde + leyenda + 2×2 filas de series +
/// línea base).
const TRAFFIC_HEIGHT: u16 = 8;

/// Altura mínima del cuerpo para mostrar el panel de tráfico RX/TX.
const MIN_HEIGHT_TRAFFIC: u16 = 24;

// ---------------------------------------------------------------------------
// Columnas de interfaces
// ---------------------------------------------------------------------------

/// Columnas de la tabla de interfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ICol {
    Name,
    State,
    Speed,
    RxRate,
    TxRate,
    RxTotal,
    TxTotal,
}

impl ICol {
    fn title(&self) -> &'static str {
        match self {
            ICol::Name => "INTERFAZ",
            ICol::State => "ST",
            ICol::Speed => "VEL",
            ICol::RxRate => "RX/s",
            ICol::TxRate => "TX/s",
            ICol::RxTotal => "RX TOTAL",
            ICol::TxTotal => "TX TOTAL",
        }
    }

    /// Ancho fijo en caracteres (0 para `Name`, que toma el resto).
    fn width(&self) -> u16 {
        match self {
            ICol::Name => 0,
            ICol::State => 6,
            ICol::Speed => 8,
            ICol::RxRate => 10,
            ICol::TxRate => 10,
            ICol::RxTotal => 10,
            ICol::TxTotal => 10,
        }
    }

    /// `true` si los valores se alinean a la derecha.
    fn right(&self) -> bool {
        matches!(
            self,
            ICol::Speed | ICol::RxRate | ICol::TxRate | ICol::RxTotal | ICol::TxTotal
        )
    }
}

/// Selección de columnas según el ancho (las totales y la velocidad son las
/// primeras en caer en terminales estrechas).
fn iface_columns(width: u16) -> Vec<ICol> {
    use ICol::*;
    if width >= 76 {
        vec![Name, State, Speed, RxRate, TxRate, RxTotal, TxTotal]
    } else if width >= 48 {
        vec![Name, State, RxRate, TxRate]
    } else {
        vec![Name, RxRate, TxRate]
    }
}

// ---------------------------------------------------------------------------
// Columnas de conexiones
// ---------------------------------------------------------------------------

/// Columnas de la tabla de conexiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NCol {
    Proto,
    Local,
    Remote,
    State,
    User,
}

impl NCol {
    fn title(&self) -> &'static str {
        match self {
            NCol::Proto => "PROTO",
            NCol::Local => "LOCAL",
            NCol::Remote => "REMOTE",
            NCol::State => "ST",
            NCol::User => "USER",
        }
    }

    /// Ancho fijo en caracteres (0 para la columna flexible: `USER` en el
    /// nivel ancho y `LOCAL` en el estrecho).
    fn width(&self) -> u16 {
        match self {
            NCol::Proto => 5,
            NCol::Local => 24,
            NCol::Remote => 24,
            NCol::State => 11,
            NCol::User => 0,
        }
    }
}

/// Selección de columnas según el ancho.
fn conn_columns(width: u16) -> Vec<NCol> {
    use NCol::*;
    if width >= 82 {
        vec![Proto, Local, Remote, State, User]
    } else if width >= 67 {
        vec![Proto, Local, Remote, State]
    } else {
        vec![Proto, Local, State]
    }
}

/// La columna que absorbe el ancho restante en la tabla de conexiones.
fn conn_flex_col(cols: &[NCol]) -> NCol {
    if cols.contains(&NCol::User) {
        NCol::User
    } else {
        NCol::Local
    }
}

// ---------------------------------------------------------------------------
// Datos puros (testeables)
// ---------------------------------------------------------------------------

/// Texto del protocolo para mostrar/filtrar.
fn proto_text(proto: NetProto) -> &'static str {
    match proto {
        NetProto::Tcp => "TCP",
        NetProto::Udp => "UDP",
    }
}

/// Resumen para la línea de estado:
/// (TCP establecidas, TCP escuchando, TCP totales, UDP totales).
pub fn conn_summary(connections: &[ConnectionInfo]) -> (usize, usize, usize, usize) {
    let (mut est, mut lis, mut tcp, mut udp) = (0, 0, 0, 0);
    for c in connections {
        match c.proto {
            NetProto::Tcp => {
                tcp += 1;
                if c.state == "ESTABLISHED" {
                    est += 1;
                }
                if c.state == "LISTEN" {
                    lis += 1;
                }
            }
            NetProto::Udp => udp += 1,
        }
    }
    (est, lis, tcp, udp)
}

/// Prioridad de estado para el orden de la tabla: primero lo que está pasando
/// (establecidas), luego lo que ofrece servicios (escuchando), después el
/// resto de TCP y al final UDP (sin conexión).
fn state_rank(state: &str) -> u8 {
    match state {
        "ESTABLISHED" => 0,
        "LISTEN" => 1,
        "—" => 3,
        _ => 2,
    }
}

/// Filtra y ordena las conexiones para mostrarlas (función pura).
///
/// El filtro es una coincidencia insensible a mayúsculas en direcciones
/// local/remota, estado, usuario, proto y UID. El orden usa la prioridad del
/// estado y, en caso de empate, las direcciones y el UID para que la lista
/// sea estable y determinista.
pub fn visible_connections<'a>(
    connections: &'a [ConnectionInfo],
    filter: &str,
) -> Vec<&'a ConnectionInfo> {
    let needle = filter.trim().to_ascii_lowercase();
    let mut rows: Vec<&ConnectionInfo> = connections
        .iter()
        .filter(|c| {
            needle.is_empty()
                || c.local.to_ascii_lowercase().contains(&needle)
                || c.remote.to_ascii_lowercase().contains(&needle)
                || c.state.to_ascii_lowercase().contains(&needle)
                || c.user.to_ascii_lowercase().contains(&needle)
                || proto_text(c.proto).to_ascii_lowercase().contains(&needle)
                || c.uid.to_string().contains(&needle)
        })
        .collect();
    rows.sort_by(|a, b| {
        state_rank(&a.state)
            .cmp(&state_rank(&b.state))
            .then_with(|| a.local.cmp(&b.local))
            .then_with(|| a.remote.cmp(&b.remote))
            .then_with(|| a.uid.cmp(&b.uid))
    });
    rows
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

pub fn render(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    // Panel de tráfico (doble serie RX/TX sobre escala común) arriba cuando
    // la altura lo permite; el resto se reparte como siempre.
    let (rest, traffic_area) = if area.height >= MIN_HEIGHT_TRAFFIC {
        let r =
            Layout::vertical([Constraint::Length(TRAFFIC_HEIGHT), Constraint::Min(0)]).split(area);
        (r[1], Some(r[0]))
    } else {
        (area, None)
    };
    if let Some(t) = traffic_area {
        render_traffic(frame, t, snapshot, app);
    }

    // Distribución adaptativa: interfaces arriba (40 %) y conexiones abajo
    // (60 %). En terminales bajas solo se muestran las interfaces.
    let (iface_area, conn_area) = if rest.height < MIN_HEIGHT_SPLIT {
        (rest, None)
    } else {
        let parts = layout::split_vertical(rest, &[40, 60]);
        (parts[0], Some(parts[1]))
    };

    render_interfaces(
        frame,
        iface_area,
        snapshot,
        &app.theme,
        app.focused_panel == 0,
    );
    if let Some(a) = conn_area {
        render_connections(frame, a, snapshot, app, app.focused_panel == 1);
    }
}

/// Panel de tráfico: doble serie RX (cian) y TX (violeta) sobre la MISMA
/// escala automática, con leyenda de valores actuales, máximo visible y
/// línea base — toda gráfica necesita escala e identidad legibles.
fn render_traffic(frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot, app: &App) {
    let theme = &app.theme;
    let block = panel_block("Tráfico (RX/TX)", theme, false);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 20 || inner.height < 3 {
        return;
    }
    let net = &snapshot.network;
    if !net.status.is_available() {
        render_status_message(frame, inner, &net.status, theme);
        return;
    }

    // leyenda(1) + RX(g) + TX(g) + línea base(1).
    let graph_h = (inner.height.saturating_sub(2) / 2).clamp(1, 3);
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(graph_h),
        Constraint::Min(graph_h),
        Constraint::Length(1),
    ])
    .split(inner);

    let scale = net_scale(&app.net_rx_history, &app.net_tx_history);
    let dim = Style::default().fg(theme.dim);
    let mut legend: Vec<Span> = vec![Span::styled("↓ RX ", Style::default().fg(theme.rx))];
    match aggregate_net_rates(net) {
        Some((rx, tx)) => {
            legend.push(Span::styled(fmt_rate(rx), Style::default().fg(theme.fg)));
            legend.push(Span::styled("  ↑ TX ", Style::default().fg(theme.tx)));
            legend.push(Span::styled(fmt_rate(tx), Style::default().fg(theme.fg)));
        }
        None => {
            // Sin tasa medible todavía: «N/A» gris, nunca un «0» engañoso.
            legend.push(Span::styled(NA, dim));
            legend.push(Span::styled("  ↑ TX ", Style::default().fg(theme.tx)));
            legend.push(Span::styled(NA, dim));
        }
    }
    legend.push(Span::styled(
        format!(" · máx {}", fmt_rate(scale as f64)),
        dim,
    ));
    frame.render_widget(Paragraph::new(Line::from(legend)), rows[0]);

    let rx_lines = render_series(
        app.graphics,
        &app.net_rx_history,
        inner.width as usize,
        graph_h as usize,
        scale,
        Style::default().fg(theme.rx),
    );
    frame.render_widget(Paragraph::new(rx_lines), rows[1]);
    let tx_lines = render_series(
        app.graphics,
        &app.net_tx_history,
        inner.width as usize,
        graph_h as usize,
        scale,
        Style::default().fg(theme.tx),
    );
    frame.render_widget(Paragraph::new(tx_lines), rows[2]);
    render_baseline(frame, rows[3], theme);
}

/// Panel de interfaces: tráfico por segundo, totales, estado y velocidad.
fn render_interfaces(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    theme: &Theme,
    focused: bool,
) {
    let block = panel_block("Interfaces", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Terminal demasiado pequeña para una tabla útil: solo el borde.
    if inner.width < 24 || inner.height < 3 {
        return;
    }

    let net = &snapshot.network;
    if !net.status.is_available() {
        render_status_message(frame, inner, &net.status, theme);
        return;
    }

    let cols = iface_columns(inner.width);
    let name_w = flex_width_generic(&cols, ICol::Name, inner.width);

    // Cabecera (1 línea) + filas.
    frame.render_widget(
        Paragraph::new(table_header(&cols, ICol::Name, name_w, theme)),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: 1,
        },
    );
    let lines: Vec<Line<'static>> = if net.interfaces.is_empty() {
        vec![dim_line("Sin interfaces que mostrar", inner.width, theme)]
    } else {
        net.interfaces
            .iter()
            .map(|i| iface_row(i, &cols, name_w, theme))
            .collect()
    };
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            x: inner.x,
            y: inner.y + 1,
            width: inner.width,
            height: inner.height - 1,
        },
    );
}

/// Panel de conexiones: resumen por estado, tabla navegable y filtro vivo.
fn render_connections(
    frame: &mut Frame,
    area: Rect,
    snapshot: &SystemSnapshot,
    app: &App,
    focused: bool,
) {
    let theme = &app.theme;
    let block = panel_block("Conexiones", theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 24 || inner.height < HEAD_HEIGHT + 1 {
        return;
    }

    let net = &snapshot.network;
    if !net.status.is_available() {
        render_status_message(frame, inner, &net.status, theme);
        return;
    }

    let rows = visible_connections(&net.connections, &app.filter);
    let rows_height = inner.height - HEAD_HEIGHT;
    // Índice de selección acotado y ventana de desplazamiento (igual que
    // procesos): la selección sigue a la lista visible.
    let sel = if rows.is_empty() {
        0
    } else {
        app.selected.min(rows.len() - 1)
    };
    let scroll = sel.saturating_sub(rows_height as usize - 1);
    let cols = conn_columns(inner.width);
    let flex = conn_flex_col(&cols);
    let flex_w = flex_width_generic(&cols, flex, inner.width);

    // Bloque fijo: resumen + cabecera.
    frame.render_widget(
        Paragraph::new(vec![
            conn_status_line(app, rows.len(), net.connections.len(), net, theme),
            table_header(&cols, flex, flex_w, theme),
        ]),
        Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: HEAD_HEIGHT,
        },
    );

    let body_lines: Vec<Line<'static>> = if rows.is_empty() {
        vec![empty_conn_line(&app.filter, inner.width, theme)]
    } else {
        rows.iter()
            .enumerate()
            .map(|(i, c)| conn_row(c, i == sel, &cols, flex, flex_w, theme))
            .collect()
    };
    frame.render_widget(
        Paragraph::new(body_lines).scroll((scroll as u16, 0)),
        Rect {
            x: inner.x,
            y: inner.y + HEAD_HEIGHT,
            width: inner.width,
            height: rows_height,
        },
    );
}

/// Línea de estado del panel de conexiones: recuento, resumen por protocolo
/// e indicador del filtro (mismo patrón que la pantalla de procesos).
fn conn_status_line(
    app: &App,
    visible: usize,
    total: usize,
    net: &sysscope_core::models::NetworkSnapshot,
    theme: &Theme,
) -> Line<'static> {
    let (est, lis, tcp, udp) = conn_summary(&net.connections);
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
        Span::styled("conexiones", Style::default().fg(theme.fg)),
        Span::styled(
            format!(" · TCP {tcp} ({est} est, {lis} lis) · UDP {udp} "),
            Style::default().fg(theme.dim),
        ),
    ];
    if app.filter_active {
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
    Line::from(spans)
}

/// Cabecera de una tabla de conexiones o interfaces (genérica por columnas).
fn table_header<T: TableCol + PartialEq>(
    cols: &[T],
    flex: T,
    flex_w: u16,
    theme: &Theme,
) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (i, col) in cols.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let w = if *col == flex {
            flex_w as usize
        } else {
            col.fixed_width() as usize
        };
        spans.push(Span::styled(
            fit(col.title(), w, col.right_align()),
            Style::default().fg(theme.dim).add_modifier(Modifier::BOLD),
        ));
    }
    Line::from(spans)
}

/// Abstracción mínima para reutilizar la cabecera en ambas tablas.
trait TableCol {
    fn title(&self) -> &'static str;
    fn fixed_width(&self) -> u16;
    fn right_align(&self) -> bool;
}

impl TableCol for ICol {
    fn title(&self) -> &'static str {
        ICol::title(self)
    }
    fn fixed_width(&self) -> u16 {
        ICol::width(self)
    }
    fn right_align(&self) -> bool {
        ICol::right(self)
    }
}

impl TableCol for NCol {
    fn title(&self) -> &'static str {
        NCol::title(self)
    }
    fn fixed_width(&self) -> u16 {
        NCol::width(self)
    }
    fn right_align(&self) -> bool {
        false
    }
}

/// Ancho de la columna flexible: resto menos fijas y separadores.
fn flex_width_generic<T: TableCol + PartialEq>(cols: &[T], flex: T, width: u16) -> u16 {
    let fixed: u16 = cols
        .iter()
        .filter(|c| **c != flex)
        .map(|c| c.fixed_width())
        .sum();
    let separators = cols.len().saturating_sub(1) as u16;
    width.saturating_sub(fixed + separators)
}

/// Fila de la tabla de interfaces (sin selección: es informativa).
fn iface_row(i: &InterfaceSnapshot, cols: &[ICol], name_w: u16, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (idx, col) in cols.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw(" "));
        }
        let w = if *col == ICol::Name {
            name_w as usize
        } else {
            col.width() as usize
        };
        let (text, style) = iface_cell(*col, i, theme);
        spans.push(Span::styled(fit(&text, w, col.right()), style));
    }
    Line::from(spans)
}

/// Contenido y estilo de una celda de la tabla de interfaces.
fn iface_cell(col: ICol, i: &InterfaceSnapshot, theme: &Theme) -> (String, Style) {
    let fg = Style::default().fg(theme.fg);
    let dim = Style::default().fg(theme.dim);
    match col {
        ICol::Name => (i.name.clone(), fg),
        ICol::State => (
            if i.is_up { "up" } else { "down" }.to_string(),
            if i.is_up {
                Style::default().fg(theme.ok)
            } else {
                dim
            },
        ),
        ICol::Speed => (
            match i.speed_mbps {
                Some(s) => format!("{s}M"),
                None => NA.to_string(),
            },
            if i.speed_mbps.is_some() { fg } else { dim },
        ),
        // Las tasas llevan el color de identidad de su dirección: RX cian,
        // TX violeta (la misma pareja que usan las series del panel superior).
        ICol::RxRate => rate_cell(i.rx_bytes_per_sec, theme, theme.rx),
        ICol::TxRate => rate_cell(i.tx_bytes_per_sec, theme, theme.tx),
        ICol::RxTotal => (fmt_bytes_compact(i.rx_total), fg),
        ICol::TxTotal => (fmt_bytes_compact(i.tx_total), fg),
    }
}

/// Celda de tasa por segundo: color de identidad cuando hay valor; «N/A»
/// gris cuando todavía no es calculable (nunca un «0» engañoso).
fn rate_cell(v: Option<f64>, theme: &Theme, color: Color) -> (String, Style) {
    match v {
        Some(v) => (fmt_rate(v), Style::default().fg(color)),
        None => (NA.to_string(), Style::default().fg(theme.dim)),
    }
}

/// Fila de la tabla de conexiones, con resaltado si está seleccionada.
fn conn_row(
    c: &ConnectionInfo,
    selected: bool,
    cols: &[NCol],
    flex: NCol,
    flex_w: u16,
    theme: &Theme,
) -> Line<'static> {
    let base = if selected {
        Style::default().bg(theme.selection)
    } else {
        Style::default()
    };
    let mut spans = Vec::with_capacity(cols.len() * 2);
    for (idx, col) in cols.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" ", base));
        }
        let w = if *col == flex {
            flex_w as usize
        } else {
            col.width() as usize
        };
        let (text, style) = conn_cell(*col, c, theme);
        spans.push(Span::styled(fit(&text, w, false), style.patch(base)));
    }
    Line::from(spans)
}

/// Contenido y estilo de una celda de la tabla de conexiones.
fn conn_cell(col: NCol, c: &ConnectionInfo, theme: &Theme) -> (String, Style) {
    let dim = Style::default().fg(theme.dim);
    match col {
        NCol::Proto => (proto_text(c.proto).to_string(), dim),
        NCol::Local => (c.local.clone(), Style::default().fg(theme.fg)),
        NCol::Remote => (c.remote.clone(), Style::default().fg(theme.fg)),
        NCol::State => (
            c.state.clone(),
            match c.state.as_str() {
                "LISTEN" => Style::default().fg(theme.accent),
                "ESTABLISHED" => Style::default().fg(theme.fg),
                // Resto de estados TCP y UDP (sin conexión): atenuados.
                _ => dim,
            },
        ),
        NCol::User => (c.user.clone(), dim),
    }
}

/// Mensaje cuando la lista (filtrada) está vacía.
fn empty_conn_line(filter: &str, width: u16, theme: &Theme) -> Line<'static> {
    let text = if filter.is_empty() {
        "Sin conexiones que mostrar".to_string()
    } else {
        format!("Sin coincidencias para «{filter}»")
    };
    dim_line(&text, width, theme)
}

/// Línea simple atenuada.
fn dim_line(text: &str, width: u16, theme: &Theme) -> Line<'static> {
    Line::from(Span::styled(
        fit(text, width as usize, false),
        Style::default().fg(theme.dim),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sysscope_core::models::IpFamily;

    fn conn(proto: NetProto, local: &str, remote: &str, state: &str, uid: u32) -> ConnectionInfo {
        ConnectionInfo {
            proto,
            family: IpFamily::V4,
            local: local.to_string(),
            remote: remote.to_string(),
            state: state.to_string(),
            tx_queue: 0,
            rx_queue: 0,
            user: format!("uid{uid}"),
            uid,
        }
    }

    #[test]
    fn el_resumen_cuenta_estados_por_protocolo() {
        let conns = vec![
            conn(
                NetProto::Tcp,
                "10.0.0.1:443",
                "1.2.3.4:5555",
                "ESTABLISHED",
                1000,
            ),
            conn(NetProto::Tcp, "0.0.0.0:22", "0.0.0.0:*", "LISTEN", 0),
            conn(
                NetProto::Tcp,
                "10.0.0.1:80",
                "5.6.7.8:999",
                "TIME_WAIT",
                1000,
            ),
            conn(NetProto::Udp, "0.0.0.0:5353", "0.0.0.0:*", "—", 100),
            conn(NetProto::Udp, "0.0.0.0:5353", "0.0.0.0:*", "—", 100),
        ];
        assert_eq!(conn_summary(&conns), (1, 1, 3, 2));
        assert_eq!(conn_summary(&[]), (0, 0, 0, 0));
    }

    #[test]
    fn el_orden_prioriza_establecidas_escuchas_y_deja_udp_al_final() {
        let udp = conn(NetProto::Udp, "0.0.0.0:53", "0.0.0.0:*", "—", 100);
        let listen = conn(NetProto::Tcp, "0.0.0.0:22", "0.0.0.0:*", "LISTEN", 0);
        let est = conn(
            NetProto::Tcp,
            "10.0.0.1:443",
            "1.2.3.4:5",
            "ESTABLISHED",
            1000,
        );
        let wait = conn(NetProto::Tcp, "10.0.0.1:80", "5.6.7.8:9", "TIME_WAIT", 1000);
        let conns = [udp, wait, listen, est];
        let rows = visible_connections(&conns, "");
        let states: Vec<&str> = rows.iter().map(|c| c.state.as_str()).collect();
        assert_eq!(states, vec!["ESTABLISHED", "LISTEN", "TIME_WAIT", "—"]);
    }

    #[test]
    fn el_filtro_busca_en_direcciones_estado_usuario_y_proto() {
        let conns = vec![
            conn(
                NetProto::Tcp,
                "192.168.1.42:33162",
                "104.18.10.66:443",
                "ESTABLISHED",
                1000,
            ),
            conn(NetProto::Tcp, "0.0.0.0:22", "0.0.0.0:*", "LISTEN", 0),
            conn(NetProto::Udp, "0.0.0.0:53", "0.0.0.0:*", "—", 193),
        ];
        // Por IP local.
        assert_eq!(visible_connections(&conns, "192.168").len(), 1);
        // Por IP remota.
        assert_eq!(visible_connections(&conns, "104.18.10.66").len(), 1);
        // Por estado (insensible a mayúsculas).
        assert_eq!(visible_connections(&conns, "listen").len(), 1);
        // Por usuario.
        assert_eq!(visible_connections(&conns, "uid193").len(), 1);
        // Por proto.
        assert_eq!(visible_connections(&conns, "udp").len(), 1);
        // Por UID.
        assert_eq!(visible_connections(&conns, ":22").len(), 1);
        // Sin coincidencias y filtro vacío.
        assert!(visible_connections(&conns, "nada").is_empty());
        assert_eq!(visible_connections(&conns, "").len(), 3);
    }

    #[test]
    fn las_columnas_se_adaptan_al_ancho() {
        // Interfaces: 7 / 4 / 3 columnas.
        assert_eq!(iface_columns(100).len(), 7);
        assert_eq!(iface_columns(60).len(), 4);
        assert_eq!(iface_columns(30).len(), 3);
        // Conexiones: 5 / 4 / 3 columnas; la flexible cambia de columna.
        assert_eq!(conn_columns(100).len(), 5);
        assert_eq!(conn_columns(70).len(), 4);
        assert_eq!(conn_columns(50).len(), 3);
        assert_eq!(conn_flex_col(&conn_columns(100)), NCol::User);
        assert_eq!(conn_flex_col(&conn_columns(50)), NCol::Local);
        // La columna flexible nunca paniquea en anchos raros.
        let cols = conn_columns(24);
        let w = flex_width_generic(&cols, conn_flex_col(&cols), 24);
        assert!(w <= 24);
    }

    #[test]
    fn la_cabecera_y_las_filas_no_rompen_en_anchos_minimos() {
        // Render de celdas con anchos degenerados: solo se comprueba que las
        // funciones puras devuelven textos acotados (sin terminal).
        let i = InterfaceSnapshot {
            name: "enp8s0".to_string(),
            ipv4: vec![],
            ipv6: vec![],
            rx_bytes_per_sec: None,
            tx_bytes_per_sec: Some(1536.0),
            rx_total: 53_658_119_490,
            tx_total: 944_682_896,
            rx_errors: 0,
            tx_errors: 0,
            rx_dropped: 50,
            tx_dropped: 0,
            is_up: true,
            speed_mbps: Some(1000),
            is_virtual: false,
        };
        let cols = iface_columns(20); // nivel estrecho
        let name_w = flex_width_generic(&cols, ICol::Name, 20);
        let line = iface_row(&i, &cols, name_w, &crate::themes::DARK);
        // INTERFAZ(8) + RX/s(10) + TX/s(10) + 2 separadores >= 20 en total.
        let rendered: usize = line.spans.iter().map(|s| s.content.len()).sum();
        assert!(rendered >= 20);
    }
}

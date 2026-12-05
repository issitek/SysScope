//! Estado de la aplicación: navegación, foco de paneles e historial visual.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use sysscope_core::events::Key;
use sysscope_core::models::SystemSnapshot;
use sysscope_core::state::Screen;

use crate::layout;
use crate::screens;
use crate::themes::{self, Theme};

/// Tope de la serie de historial usada en las sparklines.
const HISTORY_LEN: usize = 120;

/// Estado de la interfaz: pantalla actual, panel con foco e historial visual.
pub struct App {
    pub screen: Screen,
    pub focused_panel: usize,
    pub cpu_history: Vec<u64>,
    pub mem_history: Vec<u64>,
    pub theme: Theme,
}

impl App {
    pub fn new(theme_name: &str) -> Self {
        Self {
            screen: Screen::Overview,
            focused_panel: 0,
            cpu_history: Vec::new(),
            mem_history: Vec::new(),
            theme: themes::theme_from_name(theme_name),
        }
    }

    /// Procesa una tecla. Devuelve `false` si la aplicación debe salir.
    pub fn handle_key(&mut self, key: Key) -> bool {
        if key.is_quit() {
            return false;
        }
        if let Some(idx) = key.screen_index() {
            if let Some(screen) = Screen::from_index(idx) {
                self.screen = screen;
                self.focused_panel = 0;
            }
            return true;
        }
        match key {
            Key::Tab => {
                let n = self.panel_count();
                if n > 0 {
                    self.focused_panel = (self.focused_panel + 1) % n;
                }
            }
            Key::BackTab => {
                let n = self.panel_count();
                if n > 0 {
                    self.focused_panel = (self.focused_panel + n - 1) % n;
                }
            }
            _ => {}
        }
        true
    }

    /// Cantidad de paneles enfocables de la pantalla actual.
    fn panel_count(&self) -> usize {
        match self.screen {
            Screen::Overview => 2,
            _ => 1,
        }
    }

    /// Registra una muestra para las sparklines (se invoca una vez por tick).
    pub fn push_history(&mut self, snapshot: &SystemSnapshot) {
        if snapshot.cpu.status.is_available() {
            push_sample(&mut self.cpu_history, snapshot.cpu.total_usage as u64);
        }
        if snapshot.memory.status.is_available() && snapshot.memory.total > 0 {
            push_sample(
                &mut self.mem_history,
                snapshot.memory.usage_percent() as u64,
            );
        }
    }

    /// Renderiza el dashboard completo.
    pub fn render(&self, frame: &mut Frame, snapshot: &SystemSnapshot) {
        let area = frame.area();
        let chrome = layout::chrome(area);
        self.render_header(frame, chrome.header, snapshot);
        match self.screen {
            Screen::Overview => screens::overview::render(frame, chrome.body, snapshot, self),
            Screen::Processes => screens::processes::render(frame, chrome.body, snapshot, self),
            Screen::Storage => screens::storage::render(frame, chrome.body, snapshot, self),
            Screen::GpuAi => screens::gpu_ai::render(frame, chrome.body, snapshot, self),
            Screen::Network => screens::network::render(frame, chrome.body, snapshot, self),
            Screen::AlertsHistory => screens::alerts::render(frame, chrome.body, snapshot, self),
        }
        self.render_footer(frame, chrome.footer);
    }

    fn render_header(&self, frame: &mut Frame, area: Rect, snapshot: &SystemSnapshot) {
        let theme = &self.theme;
        let clock = chrono::Local::now().format("%H:%M:%S").to_string();
        let mut spans = vec![
            Span::styled(
                " SYSSCOPE ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("· ", Style::default().fg(theme.dim)),
            Span::styled(
                self.screen.title(),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" · {clock} "), Style::default().fg(theme.dim)),
        ];
        if snapshot.cpu.status.is_available() {
            spans.push(Span::styled(
                format!("CPU {:.0}%", snapshot.cpu.total_usage),
                Style::default().fg(theme.usage_color(snapshot.cpu.total_usage)),
            ));
            spans.push(Span::styled(" · ", Style::default().fg(theme.dim)));
        }
        if snapshot.memory.status.is_available() {
            spans.push(Span::styled(
                format!("RAM {:.0}%", snapshot.memory.usage_percent()),
                Style::default().fg(theme.usage_color(snapshot.memory.usage_percent())),
            ));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_footer(&self, frame: &mut Frame, area: Rect) {
        let theme = &self.theme;
        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(
                " 1-6 pantallas · Tab panel · q salir ",
                Style::default().fg(theme.dim),
            )])),
            area,
        );
    }
}

fn push_sample(buf: &mut Vec<u64>, value: u64) {
    if buf.len() == HISTORY_LEN {
        buf.remove(0);
    }
    buf.push(value);
}

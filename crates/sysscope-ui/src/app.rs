//! Estado de la aplicación: navegación, foco de paneles e historial visual.

use std::collections::{HashMap, HashSet, VecDeque};

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use sysscope_core::events::Key;
use sysscope_core::models::{
    DiskSnapshot, GpuSnapshot, ProcessSnapshot, ProcessSort, SystemSnapshot,
};
use sysscope_core::state::Screen;

use crate::components::GraphStyle;
use crate::layout;
use crate::screens;
use crate::themes::{self, Theme};

/// Tope de la serie de historial usada en los gráficos braille.
const HISTORY_LEN: usize = 120;

/// Muestras de historial de CPU por proceso (micrográficos de las tablas).
const PROC_HIST_LEN: usize = 12;

/// Muestras de historial de utilización por GPU (tarjetas de GPU & AI).
const GPU_HIST_LEN: usize = 60;

/// Factor de la media móvil exponencial del suavizado visual de color.
const EMA_ALPHA: f32 = 0.4;

/// Salto de la selección de listas con PageUp/PageDown (procesos y conexiones).
const PAGE_STEP: usize = 10;

/// Longitud máxima del filtro de búsqueda (procesos y conexiones).
const FILTER_MAX_LEN: usize = 64;

/// Estado de la interfaz: pantalla actual, panel con foco e historial visual.
pub struct App {
    pub screen: Screen,
    pub focused_panel: usize,
    pub cpu_history: Vec<u64>,
    pub mem_history: Vec<u64>,
    /// Historial de tasas agregadas de red (bytes/segundo RX y TX) para las
    /// sparklines del mini-panel Red de la Overview.
    pub net_rx_history: Vec<u64>,
    pub net_tx_history: Vec<u64>,
    pub theme: Theme,
    /// Criterio de ordenación de la pantalla de procesos.
    pub sort: ProcessSort,
    /// `true` si la ordenación es descendente (▼) o ascendente (▲).
    pub sort_desc: bool,
    /// Texto del filtro de búsqueda de procesos (coincidencia viva).
    pub filter: String,
    /// `true` mientras el usuario escribe el filtro (modo entrada).
    pub filter_active: bool,
    /// Índice deseado de la fila seleccionada de procesos (se acota al
    /// renderizar según la lista visible).
    pub selected: usize,
    /// Historial de porcentaje usado por punto de montaje (sparklines de la
    /// pantalla Storage; se acota a `HISTORY_LEN` muestras por montaje).
    pub disk_history: HashMap<String, Vec<u64>>,
    /// `true` cuando el usuario pidió (con `a`) un análisis de directorios y
    /// el bucle principal aún no lo ha recogido.
    pub analysis_requested: bool,
    /// `true` mientras hay un análisis de directorios en curso.
    pub analysis_busy: bool,
    /// Directorio configurable del analizador (lo fija `main` al arrancar).
    pub analyze_dir: String,
    /// Ticks de refresco recibidos: alimenta el indicador de actividad del
    /// encabezado (● / ○), sin animaciones continuas.
    pub tick_count: u64,
    /// Estilo de gráficos temporales (`[ui] graphics`).
    pub graphics: GraphStyle,
    /// Suavizado visual de color (`[ui] color_smoothing`).
    pub smoothing: bool,
    /// Historial acotado de CPU por proceso (micrográficos de las tablas).
    /// Los PIDs que desaparecen se expulsan para no crecer sin límite.
    pub process_cpu_history: HashMap<u32, VecDeque<u8>>,
    /// Historial acotado de utilización (%) por GPU (tarjetas de GPU & AI).
    pub gpu_util_history: HashMap<String, VecDeque<u64>>,
    /// Valores suavizados (EMA) usados **solo** para decidir colores de
    /// barras: evita saltos bruscos sin alterar ninguna medición.
    pub color_ema: HashMap<String, f32>,
}

impl App {
    pub fn new(theme_name: &str, graphics: GraphStyle, smoothing: bool) -> Self {
        Self {
            screen: Screen::Overview,
            focused_panel: 0,
            cpu_history: Vec::new(),
            mem_history: Vec::new(),
            net_rx_history: Vec::new(),
            net_tx_history: Vec::new(),
            theme: themes::theme_from_name(theme_name),
            sort: ProcessSort::default(),
            sort_desc: true,
            filter: String::new(),
            filter_active: false,
            selected: 0,
            disk_history: HashMap::new(),
            analysis_requested: false,
            analysis_busy: false,
            analyze_dir: String::new(),
            tick_count: 0,
            graphics,
            smoothing,
            process_cpu_history: HashMap::new(),
            gpu_util_history: HashMap::new(),
            color_ema: HashMap::new(),
        }
    }

    /// Procesa una tecla. Devuelve `false` si la aplicación debe salir.
    pub fn handle_key(&mut self, key: Key) -> bool {
        // Modo de entrada de filtro: todas las teclas van al búfer de
        // búsqueda, salvo Ctrl+C, que siempre sale de la aplicación.
        if self.filter_active {
            return self.handle_filter_key(key);
        }
        if key.is_quit() {
            return false;
        }
        if let Some(idx) = key.screen_index() {
            if let Some(screen) = Screen::from_index(idx) {
                self.screen = screen;
                self.focused_panel = 0;
                // Red de seguridad: cambiar de pantalla nunca deja una
                // búsqueda a medias colgando (el modo filtro ya intercepta
                // todas las teclas mientras está activo).
                self.filter_active = false;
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
            _ => {
                if self.screen == Screen::Processes {
                    self.handle_processes_key(key);
                } else if self.screen == Screen::Storage {
                    self.handle_storage_key(key);
                } else if self.screen == Screen::Network {
                    self.handle_network_key(key);
                }
            }
        }
        true
    }

    /// Teclas exclusivas de la pantalla de almacenamiento: `a` lanza el
    /// análisis bajo demanda del directorio configurado (se ignora si ya hay
    /// uno en curso: el escaneo no se puede cancelar y está acotado).
    fn handle_storage_key(&mut self, key: Key) {
        let analyze = matches!(key, Key::Char('a') | Key::Char('A'));
        if analyze && !self.analysis_busy {
            self.analysis_requested = true;
        }
    }

    /// Recoge (y limpia) la petición de análisis pendiente. El bucle principal
    /// la consulta tras procesar cada tecla para lanzar el escaneo.
    pub fn take_analysis_request(&mut self) -> bool {
        std::mem::take(&mut self.analysis_requested)
    }

    /// Teclas exclusivas de la pantalla de procesos: orden, búsqueda y
    /// navegación de la selección.
    fn handle_processes_key(&mut self, key: Key) {
        match key {
            Key::Char('/') => self.filter_active = true,
            Key::Char('s') => {
                self.sort = self.sort.next();
                self.selected = 0;
            }
            Key::Char('S') => {
                self.sort = self.sort.prev();
                self.selected = 0;
            }
            Key::Char('r') => self.sort_desc = !self.sort_desc,
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = self.selected.saturating_add(1),
            Key::PageUp => self.selected = self.selected.saturating_sub(PAGE_STEP),
            Key::PageDown => self.selected = self.selected.saturating_add(PAGE_STEP),
            Key::Home => self.selected = 0,
            // `usize::MAX` se acota al final de la lista al renderizar.
            Key::End => self.selected = usize::MAX,
            _ => {}
        }
    }

    /// Teclas exclusivas de la pantalla de red: búsqueda (mismo búfer que
    /// procesos) y navegación de la selección de conexiones.
    fn handle_network_key(&mut self, key: Key) {
        match key {
            Key::Char('/') => self.filter_active = true,
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = self.selected.saturating_add(1),
            Key::PageUp => self.selected = self.selected.saturating_sub(PAGE_STEP),
            Key::PageDown => self.selected = self.selected.saturating_add(PAGE_STEP),
            Key::Home => self.selected = 0,
            // `usize::MAX` se acota al final de la lista al renderizar.
            Key::End => self.selected = usize::MAX,
            _ => {}
        }
    }

    /// Teclas mientras se escribe el filtro. Devuelve `false` solo para
    /// Ctrl+C (salida de emergencia, siempre disponible).
    fn handle_filter_key(&mut self, key: Key) -> bool {
        match key {
            Key::Ctrl('c') => return false,
            Key::Esc => {
                // Esc limpia la búsqueda y sale del modo de entrada.
                self.filter.clear();
                self.filter_active = false;
            }
            Key::Enter => {
                // Enter conserva el filtro aplicado y sale del modo de entrada.
                self.filter_active = false;
            }
            Key::Backspace | Key::Ctrl('h') => {
                self.filter.pop();
            }
            Key::Char(c) if !c.is_control() && self.filter.chars().count() < FILTER_MAX_LEN => {
                self.filter.push(c);
            }
            _ => {}
        }
        true
    }

    /// Cantidad de paneles enfocables de la pantalla actual.
    fn panel_count(&self) -> usize {
        match self.screen {
            Screen::Overview => 2,
            Screen::Storage => 2,
            Screen::Network => 2,
            Screen::GpuAi => 1,
            Screen::AlertsHistory => 2,
            _ => 1,
        }
    }

    /// Registra una muestra para los gráficos temporales (se invoca una vez
    /// por tick): CPU, memoria, red, discos, procesos, GPUs y EMA de color.
    pub fn push_history(&mut self, snapshot: &SystemSnapshot) {
        self.tick_count += 1;
        if snapshot.cpu.status.is_available() {
            push_sample(&mut self.cpu_history, snapshot.cpu.total_usage as u64);
        }
        if snapshot.memory.status.is_available() && snapshot.memory.total > 0 {
            push_sample(
                &mut self.mem_history,
                snapshot.memory.usage_percent() as u64,
            );
        }
        // Tasas agregadas de red (None en la primera muestra: no se registra).
        if let Some((rx, tx)) = screens::overview::aggregate_net_rates(&snapshot.network) {
            push_sample(&mut self.net_rx_history, rx as u64);
            push_sample(&mut self.net_tx_history, tx as u64);
        }
        self.push_disk_history(&snapshot.disks);
        self.push_process_history(&snapshot.processes);
        self.push_gpu_history(&snapshot.gpus);
        self.update_color_ema(snapshot);
    }

    /// Historial acotado de CPU por proceso (micrográficos): los PIDs que
    /// desaparecen se expulsan y cada cola vive como máximo `PROC_HIST_LEN`
    /// muestras. `cpu_percent` es Irix-style (puede superar 100 %); se
    /// satura a 255 para caber en el micrográfico.
    pub fn push_process_history(&mut self, processes: &ProcessSnapshot) {
        if !processes.status.is_available() {
            return;
        }
        let live: HashSet<u32> = processes.processes.iter().map(|p| p.pid).collect();
        self.process_cpu_history.retain(|pid, _| live.contains(pid));
        for p in &processes.processes {
            let buf = self.process_cpu_history.entry(p.pid).or_default();
            if buf.len() == PROC_HIST_LEN {
                buf.pop_front();
            }
            buf.push_back(p.cpu_percent as u8); // NaN/negativos → 0 (cast saturante)
        }
    }

    /// Historial acotado de utilización (%) por GPU para las tarjetas de la
    /// pantalla GPU & AI. Solo se registran dispositivos que exponen el dato
    /// (nunca se inventa un 0); los que desaparecen se expulsan.
    pub fn push_gpu_history(&mut self, gpus: &GpuSnapshot) {
        if !gpus.status.is_available() {
            return;
        }
        let live: HashSet<&str> = gpus
            .devices
            .iter()
            .filter(|g| g.utilization.is_some())
            .map(|g| g.id.as_str())
            .collect();
        self.gpu_util_history
            .retain(|id, _| live.contains(id.as_str()));
        for g in &gpus.devices {
            let Some(util) = g.utilization else { continue };
            let buf = self.gpu_util_history.entry(g.id.clone()).or_default();
            if buf.len() == GPU_HIST_LEN {
                buf.pop_front();
            }
            buf.push_back(util.clamp(0.0, 100.0) as u64);
        }
    }

    /// Actualiza la EMA de color (`[ui] color_smoothing`). Solo afecta a la
    /// **decisión de color** de las barras; los valores mostrados son siempre
    /// los medidos. Claves: `cpu`, `mem`, `disk:{montaje}`, `gpu:{id}` y
    /// `gpuv:{id}` (VRAM).
    pub fn update_color_ema(&mut self, snapshot: &SystemSnapshot) {
        if !self.smoothing {
            return;
        }
        if snapshot.cpu.status.is_available() {
            ema_update(&mut self.color_ema, "cpu", snapshot.cpu.total_usage);
        }
        if snapshot.memory.status.is_available() && snapshot.memory.total > 0 {
            ema_update(&mut self.color_ema, "mem", snapshot.memory.usage_percent());
        }
        if snapshot.disks.status.is_available() {
            for fs in &snapshot.disks.filesystems {
                ema_update(
                    &mut self.color_ema,
                    &format!("disk:{}", fs.mount_point),
                    fs.usage_percent,
                );
            }
        }
        if snapshot.gpus.status.is_available() {
            for g in &snapshot.gpus.devices {
                if let Some(util) = g.utilization {
                    ema_update(&mut self.color_ema, &format!("gpu:{}", g.id), util);
                }
                if let (Some(used), Some(total)) = (g.vram_used, g.vram_total) {
                    if total > 0 {
                        let pct = (used as f32 / total as f32) * 100.0;
                        ema_update(&mut self.color_ema, &format!("gpuv:{}", g.id), pct);
                    }
                }
            }
        }
    }

    /// Valor suavizado para decidir el **color** de una barra. Sin historia
    /// (o con el suavizado desactivado) devuelve el valor real: la función
    /// nunca inventa mediciones, solo amortigua el matiz.
    pub fn color_value(&self, key: &str, current: f32) -> f32 {
        self.color_ema.get(key).copied().unwrap_or(current)
    }

    /// Registra el porcentaje usado de cada filesystem (sparkline de tendencia
    /// por montaje). Los montajes que desaparecen se olvidan para no crecer
    /// sin límite.
    pub fn push_disk_history(&mut self, disks: &DiskSnapshot) {
        if !disks.status.is_available() {
            return;
        }
        let live: std::collections::HashSet<&str> = disks
            .filesystems
            .iter()
            .map(|f| f.mount_point.as_str())
            .collect();
        self.disk_history.retain(|m, _| live.contains(m.as_str()));
        for fs in &disks.filesystems {
            let buf = self.disk_history.entry(fs.mount_point.clone()).or_default();
            push_sample(buf, fs.usage_percent as u64);
        }
    }

    /// Renderiza el dashboard completo.
    pub fn render(&self, frame: &mut Frame, snapshot: &SystemSnapshot) {
        let area = frame.area();
        // Fondo negro azulado de la identidad visual: lienzo uniforme antes
        // que cualquier widget (los paneles dibujan encima).
        frame.render_widget(
            Block::default().style(Style::default().fg(self.theme.fg).bg(self.theme.bg)),
            area,
        );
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
        // Indicador de actividad: un punto que alterna ● / ○ en cada tick de
        // refresco. Sin animaciones continuas: solo pulsa cuando hay datos.
        let (dot, dot_style) = if self.tick_count.is_multiple_of(2) {
            ("●", Style::default().fg(theme.accent))
        } else {
            ("○", Style::default().fg(theme.faint))
        };
        let mut spans = vec![
            Span::styled(
                " SYSSCOPE ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" {dot} "), dot_style),
            Span::styled("· ", Style::default().fg(theme.dim)),
            Span::styled(
                self.screen.title(),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" · {clock} "), Style::default().fg(theme.dim)),
        ];
        // Colores con suavizado EMA (solo el matiz; los números son crudos).
        if snapshot.cpu.status.is_available() {
            let smooth = self.color_value("cpu", snapshot.cpu.total_usage);
            spans.push(Span::styled(
                format!("CPU {:.0}%", snapshot.cpu.total_usage),
                Style::default().fg(theme.usage_gradient(smooth)),
            ));
            spans.push(Span::styled(" · ", Style::default().fg(theme.dim)));
        }
        if snapshot.memory.status.is_available() {
            let smooth = self.color_value("mem", snapshot.memory.usage_percent());
            spans.push(Span::styled(
                format!("RAM {:.0}%", snapshot.memory.usage_percent()),
                Style::default().fg(theme.usage_gradient(smooth)),
            ));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn render_footer(&self, frame: &mut Frame, area: Rect) {
        let theme = &self.theme;
        let help = match self.screen {
            Screen::Processes | Screen::Network if self.filter_active => {
                format!(
                    " /{}█  Enter aplica · Esc limpia · Ctrl+C sale ",
                    self.filter
                )
            }
            Screen::Processes => {
                " s orden · r sentido · / buscar · ↑↓ navegar · q salir ".to_string()
            }
            Screen::Storage if self.analysis_busy => {
                " analizando directorio… · 1-6 pantallas · q salir ".to_string()
            }
            Screen::Storage => " a analizar · 1-6 pantallas · Tab panel · q salir ".to_string(),
            Screen::Network => {
                " / buscar · ↑↓ navegar · Tab panel · 1-6 pantallas · q salir ".to_string()
            }
            _ => " 1-6 pantallas · Tab panel · q salir ".to_string(),
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(
                help,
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

/// Un paso de media móvil exponencial: `ema = α·valor + (1−α)·anterior`.
fn ema_update(map: &mut HashMap<String, f32>, key: &str, value: f32) {
    let prev = map.get(key).copied().unwrap_or(value);
    map.insert(
        key.to_string(),
        EMA_ALPHA * value + (1.0 - EMA_ALPHA) * prev,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_en_procesos() -> App {
        let mut app = App::new("dark", GraphStyle::default(), true);
        app.screen = Screen::Processes;
        app
    }

    #[test]
    fn en_el_filtro_las_letras_escriben_y_q_no_sale() {
        let mut app = app_en_procesos();
        assert!(app.handle_key(Key::Char('/')));
        assert!(app.filter_active);
        // 'q' y los dígitos van al búfer, no ejecutan su acción global.
        assert!(app.handle_key(Key::Char('q')));
        assert!(app.handle_key(Key::Char('2')));
        assert_eq!(app.filter, "q2");
        assert_eq!(app.screen, Screen::Processes);
        // Backspace borra el último carácter.
        assert!(app.handle_key(Key::Backspace));
        assert_eq!(app.filter, "q");
        // Enter aplica el filtro y sale del modo de entrada.
        assert!(app.handle_key(Key::Enter));
        assert!(!app.filter_active);
        assert_eq!(app.filter, "q");
    }

    #[test]
    fn esc_limpia_el_filtro_y_ctrl_c_siempre_sale() {
        let mut app = app_en_procesos();
        app.handle_key(Key::Char('/'));
        app.handle_key(Key::Char('x'));
        assert!(app.handle_key(Key::Esc));
        assert!(!app.filter_active);
        assert!(app.filter.is_empty());

        let mut app2 = app_en_procesos();
        app2.handle_key(Key::Char('/'));
        assert!(!app2.handle_key(Key::Ctrl('c')), "Ctrl+C debe salir");
    }

    #[test]
    fn el_filtro_absorbe_teclas_y_sobrevive_al_cambiar_de_pantalla() {
        let mut app = app_en_procesos();
        // Con el filtro activo, los dígitos se escriben: no cambian de pantalla.
        app.handle_key(Key::Char('/'));
        app.handle_key(Key::Char('s'));
        assert!(app.handle_key(Key::Char('1')));
        assert_eq!(app.filter, "s1");
        assert_eq!(app.screen, Screen::Processes);
        // Enter conserva el filtro aplicado.
        assert!(app.handle_key(Key::Enter));
        assert!(!app.filter_active);
        assert_eq!(app.filter, "s1");
        // Esc limpia el filtro…
        app.handle_key(Key::Char('/'));
        assert!(app.handle_key(Key::Esc));
        assert!(app.filter.is_empty());
        // …y fuera del modo de entrada '1' sí cambia de pantalla.
        assert!(app.handle_key(Key::Char('1')));
        assert_eq!(app.screen, Screen::Overview);
    }

    #[test]
    fn orden_y_direccion_ciclan_en_procesos() {
        let mut app = app_en_procesos();
        assert_eq!(app.sort, ProcessSort::Cpu);
        assert!(app.sort_desc);
        app.handle_key(Key::Char('s'));
        assert_eq!(app.sort, ProcessSort::Mem);
        app.handle_key(Key::Char('r'));
        assert!(!app.sort_desc);
        app.handle_key(Key::Char('S'));
        assert_eq!(app.sort, ProcessSort::Cpu);
        // Fuera de la pantalla de procesos estas teclas no hacen nada.
        app.screen = Screen::Overview;
        app.handle_key(Key::Char('s'));
        assert_eq!(app.sort, ProcessSort::Cpu);
    }

    #[test]
    fn navegacion_de_seleccion_satura_y_no_panica() {
        let mut app = app_en_procesos();
        for _ in 0..3 {
            app.handle_key(Key::Up);
        }
        assert_eq!(app.selected, 0); // saturating_sub: no desborda
        app.handle_key(Key::PageDown);
        assert_eq!(app.selected, PAGE_STEP);
        app.handle_key(Key::Home);
        assert_eq!(app.selected, 0);
        app.handle_key(Key::End);
        assert_eq!(app.selected, usize::MAX);
    }

    fn app_en_storage() -> App {
        let mut app = App::new("dark", GraphStyle::default(), true);
        app.screen = Screen::Storage;
        app
    }

    #[test]
    fn la_tecla_a_pide_un_analisis_y_estar_ocupado_lo_bloquea() {
        let mut app = app_en_storage();
        assert!(app.handle_key(Key::Char('a')));
        assert!(app.analysis_requested);
        // La petición se recoge una sola vez.
        assert!(app.take_analysis_request());
        assert!(!app.take_analysis_request());
        // Con un análisis en curso, 'a' se ignora.
        app.analysis_busy = true;
        app.handle_key(Key::Char('A'));
        assert!(!app.analysis_requested);
        // Fuera de la pantalla Storage la tecla no hace nada.
        app.analysis_busy = false;
        app.screen = Screen::Overview;
        app.handle_key(Key::Char('a'));
        assert!(!app.analysis_requested);
    }

    fn fs_snap(mount: &str, percent: f32) -> sysscope_core::models::FileSystemSnapshot {
        sysscope_core::models::FileSystemSnapshot {
            mount_point: mount.to_string(),
            device: format!("/dev/test-{mount}"),
            fs_type: "ext4".to_string(),
            total: 1000,
            used: (percent as u64) * 10,
            available: 1000u64.saturating_sub((percent as u64) * 10),
            usage_percent: percent,
            growth_percent: 0.0,
            read_bytes: None,
            write_bytes: None,
            read_bps: 0.0,
            write_bps: 0.0,
        }
    }

    fn disks_snap(mounts: &[(&str, f32)]) -> DiskSnapshot {
        DiskSnapshot {
            status: sysscope_core::models::MetricStatus::Available,
            filesystems: mounts.iter().map(|(m, p)| fs_snap(m, *p)).collect(),
        }
    }

    #[test]
    fn el_historial_de_discos_se_acota_y_olvida_montajes() {
        let mut app = App::new("dark", GraphStyle::default(), true);
        // Primera y segunda muestra: una entrada por montaje.
        app.push_disk_history(&disks_snap(&[("/", 36.0), ("/home", 36.0)]));
        app.push_disk_history(&disks_snap(&[("/", 37.0), ("/home", 36.0)]));
        assert_eq!(app.disk_history["/"], vec![36, 37]);
        assert_eq!(app.disk_history["/home"], vec![36, 36]);
        // Un montaje desmontado desaparece del historial.
        app.push_disk_history(&disks_snap(&[("/", 38.0)]));
        assert!(!app.disk_history.contains_key("/home"));
        assert_eq!(app.disk_history["/"], vec![36, 37, 38]);
        // Tope de historial: se descarta la muestra más antigua.
        for i in 0..(HISTORY_LEN + 5) {
            app.push_disk_history(&disks_snap(&[("/", i as f32)]));
        }
        assert_eq!(app.disk_history["/"].len(), HISTORY_LEN);
        assert_eq!(app.disk_history["/"][0], 5);
        // Snapshots no disponibles no tocan el historial.
        let no_data = DiskSnapshot {
            status: sysscope_core::models::MetricStatus::TemporarilyUnavailable,
            filesystems: vec![],
        };
        let before = app.disk_history["/"].clone();
        app.push_disk_history(&no_data);
        assert_eq!(app.disk_history["/"], before);
    }

    #[test]
    fn la_pantalla_storage_tiene_dos_paneles_enfocables() {
        let mut app = app_en_storage();
        assert_eq!(app.panel_count(), 2);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 1);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 0);
    }

    fn app_en_network() -> App {
        let mut app = App::new("dark", GraphStyle::default(), true);
        app.screen = Screen::Network;
        app
    }

    #[test]
    fn las_teclas_de_red_filtran_y_navegan() {
        let mut app = app_en_network();
        // '/' activa el modo filtro y las teclas van al búfer compartido.
        app.handle_key(Key::Char('/'));
        assert!(app.filter_active);
        app.handle_key(Key::Char('l'));
        app.handle_key(Key::Char('s'));
        assert_eq!(app.filter, "ls");
        app.handle_key(Key::Enter);
        assert!(!app.filter_active);
        assert_eq!(app.filter, "ls");
        // La navegación mueve la selección igual que en procesos.
        app.handle_key(Key::Down);
        app.handle_key(Key::PageDown);
        assert_eq!(app.selected, 1 + PAGE_STEP);
        app.handle_key(Key::Home);
        assert_eq!(app.selected, 0);
        // Teclas de otras pantallas no interfieren.
        app.handle_key(Key::Char('a'));
        assert!(!app.analysis_requested);
    }

    #[test]
    fn la_pantalla_network_tiene_dos_paneles_enfocables() {
        let mut app = app_en_network();
        assert_eq!(app.panel_count(), 2);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 1);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 0);
    }

    #[test]
    fn la_pantalla_gpu_tiene_un_solo_panel_enfocable() {
        // Las tarjetas de GPU son de solo visualización: `Tab` enfoca el
        // panel de cargas de IA (el único enfocable de la pantalla).
        let mut app = App::new("dark", GraphStyle::default(), true);
        app.screen = Screen::GpuAi;
        assert_eq!(app.panel_count(), 1);
        // Tab sobre un panel único no altera el foco.
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 0);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 0);
    }

    #[test]
    fn la_pantalla_alertas_tiene_dos_paneles_enfocables() {
        let mut app = App::new("dark", GraphStyle::default(), true);
        app.screen = Screen::AlertsHistory;
        assert_eq!(app.panel_count(), 2);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 1);
        app.handle_key(Key::Tab);
        assert_eq!(app.focused_panel, 0);
    }
}

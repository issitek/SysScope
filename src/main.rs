//! SysScope — monitor avanzado de infraestructura Linux.
//!
//! Punto de entrada del binario: CLI, logging, ciclo de vida de la terminal y
//! bucle de eventos principal. La arquitectura sigue la regla fundamental de la
//! especificación: **la interfaz nunca lee hardware directamente**. Los
//! recolectores producen [`AppEvent::Data`] que el bucle aplica al estado
//! compartido y presenta como snapshots.

use std::io::{self, Stdout};
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event as CtEvent};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use sysscope_analytics::{fetch_trends, AlertEngine, SampleRow, TREND_WINDOW_MS};
use sysscope_core::config::{expand_tilde, AlertsConfig, Config};
use sysscope_core::events::{AppEvent, DataUpdate};
use sysscope_core::models::{AiSnapshot, Alert, MetricStatus, SystemSnapshot, TrendSnapshot};
use sysscope_core::state::{Screen, SharedState};
use sysscope_ui::app::App;
use sysscope_ui::input::map_key;
use tokio::sync::mpsc;
use tracing::info;

/// Monitor avanzado de infraestructura Linux desde la terminal.
#[derive(Parser, Debug)]
#[command(
    name = "sysscope",
    version,
    about = "Monitor avanzado de infraestructura Linux desde la terminal"
)]
struct Cli {
    /// Ruta del archivo de configuración (por defecto: ~/.config/sysscope/config.toml).
    #[arg(short, long, value_name = "PATH")]
    config: Option<std::path::PathBuf>,

    /// Intervalo de refresco del dashboard en milisegundos (sobrescribe la config).
    #[arg(short, long, value_name = "MS")]
    interval: Option<u64>,

    /// Desactiva el historial persistente para esta ejecución (escritura y
    /// lectura de tendencias).
    #[arg(long)]
    no_history: bool,
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        // Asegura la restauración de la terminal antes de reportar el error.
        restore_terminal();
        eprintln!("sysscope: error: {err:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    // 1. Configuración.
    let mut config =
        Config::load(cli.config.as_deref()).context("no se pudo cargar la configuración")?;
    if let Some(ms) = cli.interval {
        config.general.update_interval_ms = ms.max(50);
    }
    if cli.no_history {
        // La bandera toma efecto en la Etapa 7: se integra en la
        // configuración para que el resto del bucle solo mire un sitio.
        config.history.enabled = false;
    }

    // 2. Logging (archivo en el directorio de estado + stderr opcional vía RUST_LOG).
    let _log_guard = setup_logging(&config)?;
    info!("SysScope v{} iniciando", env!("CARGO_PKG_VERSION"));

    // 3. Runtime asíncrono y bucle de eventos.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("no se pudo crear el runtime de tokio")?;
    rt.block_on(run_async(config))
}

async fn run_async(config: Config) -> Result<()> {
    let mut terminal = setup_terminal()?;
    install_panic_hook();

    let result = event_loop(&mut terminal, &config).await;

    // Restauración de la terminal al salir normalmente (o transmissionar un error del bucle).
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
    result
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<Stdout>>> {
    enable_raw_mode().context("no se pudo activar el modo crudo de la terminal")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, Hide)
        .context("no se pudo configurar la pantalla alternativa")?;
    let backend = CrosstermBackend::new(stdout);
    let terminal = Terminal::new(backend).context("no se pudo crear la terminal")?;
    Ok(terminal)
}

/// Instala un hook de pánico que restaura la terminal antes de propagar el error.
///
/// Garantiza que un fallo inesperado no deje la terminal del usuario en un
/// estado roto (sin modo crudo, fuera de la pantalla alternativa, cursor visible).
fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        restore_terminal();
        original(panic_info);
    }));
}

/// Restaura la terminal a su estado normal (mejor esfuerzo, ignora errores).
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
}

/// Bucle de eventos principal: ticks de refresco, entrada de teclado y datos
/// de los recolectores, todos a través de un único canal acotado.
async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    config: &Config,
) -> Result<()> {
    // Canal acotado: si se llena, los recolectores descartan actualizaciones
    // (semántica latest-wins) en lugar de acumular eventos.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(64);

    // Recolectores: una tarea independiente por familia habilitada.
    let _collectors = sysscope_collectors::spawn_collectors(config, tx.clone());

    // Hilo de entrada: lee la terminal de forma bloqueante y reenvía los eventos.
    // Se usa un hilo de OS (no una tarea) porque `crossterm::event::read` bloquea.
    let tx_input = tx.clone();
    std::thread::spawn(move || loop {
        match event::read() {
            Ok(CtEvent::Key(key)) => {
                if let Some(k) = map_key(key) {
                    if tx_input.blocking_send(AppEvent::Key(k)).is_err() {
                        break;
                    }
                }
            }
            Ok(CtEvent::Resize(_, _)) => {
                if tx_input.blocking_send(AppEvent::Resize).is_err() {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    });
    // `tx` original se mantiene viva en este ámbito: garantiza que `rx` no se
    // cierre mientras el bucle corre (evita un bucle ocupado en `recv`).

    // Historial persistente (Etapa 7): la tarea escritora posee la única
    // conexión de escritura; el bucle principal le envía muestras por un canal
    // acotado (best-effort: si se llena, se descarta la muestra). Con el
    // historial desactivado (`--no-history` o config) no hay escritor ni
    // lecturas y el panel de tendencias lo muestra honestamente.
    let history_db_path = Config::history_db_path();
    let tx_history: Option<mpsc::Sender<SampleRow>> = if config.history.enabled {
        let (tx_h, rx_h) = mpsc::channel::<SampleRow>(64);
        sysscope_analytics::writer::spawn_writer(
            history_db_path.clone(),
            config.history.retention_days,
            rx_h,
        );
        Some(tx_h)
    } else {
        None
    };

    let mut state = SharedState::default();
    if !config.history.enabled {
        // Estado honesto desde el primer frame: «historial desactivado»,
        // no «esperando datos».
        state.apply(DataUpdate::Trends(TrendSnapshot::unavailable(
            MetricStatus::Unsupported,
        )));
    }
    let mut app = App::new(
        &config.ui.theme,
        sysscope_ui::components::GraphStyle::from_name(&config.ui.graphics),
        config.ui.color_smoothing,
    );
    // Escaneo de asociación proceso↔GPU (Etapa 6): un escaneo a la vez y
    // conjunto de PIDs recordado para no repetir el mismo sin cambios.
    let mut ai_scan_busy = false;
    let mut ai_scan_pids: Vec<u32> = Vec::new();
    // Motor de umbrales (Etapa 7): su estado de histéresis vive entre ticks.
    let mut alert_engine = AlertEngine::new();
    // Lectura de tendencias (Etapa 7): a lo sumo una consulta a la vez, solo
    // con la pantalla de alertas visible.
    let mut trends_busy = false;
    let mut last_sample_ms: u64 = 0;
    // Directorio del analizador bajo demanda (tecla `a` en Storage): se resuelve
    // una vez al arrancar. Si la configuración viene vacía, se usa `~`.
    let configured = if config.storage.analyze_dir.trim().is_empty() {
        "~"
    } else {
        config.storage.analyze_dir.as_str()
    };
    let analyze_dir = expand_tilde(configured);
    app.analyze_dir = analyze_dir.display().to_string();
    let mut tick = tokio::time::interval(Duration::from_millis(
        config.general.update_interval_ms.max(50),
    ));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // Renderizado inicial (muestra "esperando datos" hasta que lleguen los primeros datos).
    render_once(terminal, &app, &state.build_snapshot())?;

    loop {
        tokio::select! {
            _ = tick.tick() => {
                let mut snapshot = state.build_snapshot();
                // Motor de umbrales (Etapa 7): evaluación pura sobre el
                // snapshot compuesto. El resultado se guarda en el estado
                // (los frames posteriores lo heredan) y en este snapshot
                // (el frame actual ya lo muestra).
                let alerts = evaluate_alerts(&snapshot, &mut alert_engine, &config.alerts);
                state.alerts = alerts.clone();
                snapshot.alerts = alerts;
                app.push_history(&snapshot);
                // Muestra del historial (Etapa 7): al ritmo configurado,
                // best-effort por canal acotado.
                maybe_record_sample(
                    &tx_history,
                    &snapshot,
                    config.history.sample_interval_ms,
                    &mut last_sample_ms,
                );
                // Tendencias (Etapa 7): solo con la pantalla de alertas
                // visible y sin consulta en vuelo.
                maybe_fetch_trends(
                    app.screen,
                    &history_db_path,
                    &tx,
                    &mut trends_busy,
                    snapshot.timestamp,
                    config.history.enabled,
                );
                render_once(terminal, &app, &snapshot)?;
            }
            ev = rx.recv() => {
                match ev {
                    Some(AppEvent::Data(update)) => {
                        // El resultado del analizador libera el indicador de
                        // "ocupado" (antes de aplicarlo al estado).
                        if matches!(update, DataUpdate::Analysis(_)) {
                            app.analysis_busy = false;
                        }
                        // Lo mismo para el escaneo proceso↔GPU (Etapa 6).
                        if matches!(update, DataUpdate::AiLinks(_)) {
                            ai_scan_busy = false;
                        }
                        // Y para la lectura de tendencias (Etapa 7).
                        if matches!(update, DataUpdate::Trends(_)) {
                            trends_busy = false;
                        }
                        // `apply` consume el update: las banderas se capturan
                        // antes.
                        let is_processes = matches!(update, DataUpdate::Processes(_));
                        let is_ai_links = matches!(update, DataUpdate::AiLinks(_));
                        state.apply(update);
                        // Detección de cargas de IA (Etapa 6): lógica pura
                        // sobre datos ya recolectados (cmdline/comm vienen
                        // del recolector de procesos). Se refresca cuando
                        // llega una lista nueva o los enlaces de GPU.
                        if is_processes {
                            refresh_ai_workloads(&mut state);
                            maybe_scan_ai_gpus(
                                &state,
                                &tx,
                                &mut ai_scan_busy,
                                &mut ai_scan_pids,
                            );
                        } else if is_ai_links {
                            refresh_ai_workloads(&mut state);
                        }
                        render_once(terminal, &app, &state.build_snapshot())?;
                    }
                    Some(AppEvent::Key(key)) => {
                        if !app.handle_key(key) {
                            break; // tecla de salida
                        }
                        // Petición de análisis de directorios (tecla `a` en
                        // Storage): escaneo pesado fuera del runtime asíncrono.
                        if app.take_analysis_request() {
                            app.analysis_busy = true;
                            let dir = analyze_dir.clone();
                            let tx_scan = tx.clone();
                            tokio::task::spawn_blocking(move || {
                                let report =
                                    sysscope_collectors::storage::analyzer::analyze(&dir);
                                // `blocking_send` es válido dentro de
                                // `spawn_blocking` y garantiza la entrega: si
                                // se descartara, el indicador de "ocupado" no
                                // se liberaría nunca. Si el canal está cerrado
                                // la aplicación se está apagando: no hay nada
                                // que hacer.
                                let _ =
                                    tx_scan.blocking_send(AppEvent::Data(DataUpdate::Analysis(
                                        report,
                                    )));
                            });
                        }
                        render_once(terminal, &app, &state.build_snapshot())?;
                    }
                    Some(AppEvent::Resize) => {
                        render_once(terminal, &app, &state.build_snapshot())?;
                    }
                    Some(AppEvent::Tick) => {}
                    None => break, // canal cerrado (red de seguridad)
                }
            }
        }
    }
    Ok(())
}

/// Renderiza un snapshot en la terminal.
fn render_once(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    app: &App,
    snapshot: &SystemSnapshot,
) -> Result<()> {
    terminal
        .draw(|frame| app.render(frame, snapshot))
        .context("no se pudo renderizar el dashboard")?;
    Ok(())
}

/// Detecta las cargas de IA (Etapa 6) a partir del último listado de
/// procesos y re-fusiona los enlaces GPU más conocidos. Lógica pura sobre
/// datos ya recolectados (`comm`/`cmdline` vienen del recolector de
/// procesos): cero syscalls adicionales.
fn refresh_ai_workloads(state: &mut SharedState) {
    let Some(processes) = &state.processes else {
        return; // aún no hay lista: el snapshot conserva «esperando datos»
    };
    let mut workloads = sysscope_ai::detect_workloads(processes);
    sysscope_ai::apply_links(&mut workloads, &state.ai_links);
    state.ai = Some(AiSnapshot {
        status: MetricStatus::Available,
        workloads,
    });
}

/// Pide el escaneo asíncrono de `/proc/PID/fd` para las cargas detectadas
/// (Etapa 6). Un escaneo a la vez y sin repetir el mismo conjunto de PIDs:
/// las cargas de IA son procesos de larga duración y sus enlaces no cambian
/// mientras el conjunto sea el mismo. El escaneo corre en `spawn_blocking`
/// (syscalls fuera del bucle asíncrono) y devuelve `DataUpdate::AiLinks`
/// con `blocking_send` —si se descartara, el indicador «ocupado» nunca se
/// liberaría—; mismo patrón que el analizador de directorios.
fn maybe_scan_ai_gpus(
    state: &SharedState,
    tx: &mpsc::Sender<AppEvent>,
    busy: &mut bool,
    last_pids: &mut Vec<u32>,
) {
    if *busy {
        return;
    }
    let Some(ai) = &state.ai else { return };
    let mut pids: Vec<u32> = ai.workloads.iter().map(|w| w.pid).collect();
    pids.sort_unstable();
    if pids.is_empty() {
        *last_pids = pids; // sin cargas: no hay nada que escanear
        return;
    }
    if pids == *last_pids {
        return; // mismo conjunto: los enlaces siguen válidos
    }
    *last_pids = pids.clone();
    *busy = true;
    let tx_scan = tx.clone();
    tokio::task::spawn_blocking(move || {
        let links = sysscope_ai::scan_gpu_links(&pids);
        let _ = tx_scan.blocking_send(AppEvent::Data(DataUpdate::AiLinks(links)));
    });
}

/// Evalúa el motor de umbrales (Etapa 7) sobre el snapshot compuesto. Con
/// `[alerts] enabled = false` no se evalúa nada: bandeja vacía.
fn evaluate_alerts(
    snapshot: &SystemSnapshot,
    engine: &mut AlertEngine,
    config: &AlertsConfig,
) -> Vec<Alert> {
    if !config.enabled {
        return Vec::new();
    }
    engine.evaluate(snapshot, config, snapshot.timestamp)
}

/// Registra una muestra del historial (Etapa 7), como máximo una cada
/// `interval_ms`. Best-effort: si el canal está lleno o cerrado, la muestra se
/// descarta —la UI nunca depende del historial—. Las métricas no disponibles
/// se guardan como `None` (NULL honesto), nunca como cero.
fn maybe_record_sample(
    tx: &Option<mpsc::Sender<SampleRow>>,
    snapshot: &SystemSnapshot,
    interval_ms: u64,
    last: &mut u64,
) {
    let Some(tx) = tx else { return };
    if snapshot.timestamp.saturating_sub(*last) < interval_ms {
        return;
    }
    *last = snapshot.timestamp;
    let row = SampleRow {
        ts: snapshot.timestamp,
        cpu_percent: snapshot
            .cpu
            .status
            .is_available()
            .then_some(snapshot.cpu.total_usage as f64),
        mem_percent: (snapshot.memory.status.is_available() && snapshot.memory.total > 0)
            .then(|| snapshot.memory.usage_percent() as f64),
        net_rx_bps: net_rate_total(snapshot, true),
        net_tx_bps: net_rate_total(snapshot, false),
    };
    let _ = tx.try_send(row);
}

/// Bytes/segundo RX (o TX, si `rx` es `false`) sumados entre las interfaces
/// con dato de tasa. `None` si la red no está disponible o ninguna interface
/// tiene tasa calculada todavía (primeras muestras).
fn net_rate_total(snapshot: &SystemSnapshot, rx: bool) -> Option<f64> {
    if !snapshot.network.status.is_available() {
        return None;
    }
    let mut total = 0.0;
    let mut any = false;
    for iface in &snapshot.network.interfaces {
        let rate = if rx {
            iface.rx_bytes_per_sec
        } else {
            iface.tx_bytes_per_sec
        };
        if let Some(r) = rate {
            total += r;
            any = true;
        }
    }
    any.then_some(total)
}

/// Pide la lectura de tendencias (Etapa 7) cuando la pantalla de alertas está
/// visible: consulta acotada en solo lectura vía `spawn_blocking` (SQLite
/// fuera del bucle asíncrono; WAL permite leer mientras el escritor graba) y
/// devuelve `DataUpdate::Trends` con `blocking_send` —si se descartara, el
/// indicador «ocupado» nunca se liberaría—. Mismo patrón que el analizador y
/// el escaneo de GPUs.
fn maybe_fetch_trends(
    screen: Screen,
    db_path: &std::path::Path,
    tx: &mpsc::Sender<AppEvent>,
    busy: &mut bool,
    now_ms: u64,
    history_enabled: bool,
) {
    if *busy || !history_enabled || screen != Screen::AlertsHistory {
        return;
    }
    *busy = true;
    let tx_trends = tx.clone();
    let path = db_path.to_path_buf();
    let since = now_ms.saturating_sub(TREND_WINDOW_MS);
    tokio::task::spawn_blocking(move || {
        let trends = fetch_trends(&path, since);
        let _ = tx_trends.blocking_send(AppEvent::Data(DataUpdate::Trends(trends)));
    });
}

/// Configura el logging: archivo rotado diariamente en el directorio de estado
/// y filtro de nivel (RUST_LOG tiene prioridad sobre la configuración).
fn setup_logging(config: &Config) -> Result<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::EnvFilter;

    let state_dir = Config::state_dir();
    std::fs::create_dir_all(&state_dir).with_context(|| {
        format!(
            "no se pudo crear el directorio de logs {}",
            state_dir.display()
        )
    })?;

    let file_appender = tracing_appender::rolling::daily(&state_dir, "sysscope.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&config.logging.level));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(non_blocking)
        .with_ansi(false)
        .with_target(false)
        .init();

    Ok(guard)
}

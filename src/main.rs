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
use sysscope_core::config::{expand_tilde, Config};
use sysscope_core::events::{AppEvent, DataUpdate};
use sysscope_core::models::{AiSnapshot, MetricStatus, SystemSnapshot};
use sysscope_core::state::SharedState;
use sysscope_ui::app::App;
use sysscope_ui::input::map_key;
use tokio::sync::mpsc;
use tracing::{info, warn};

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

    /// Desactiva el historial persistente (reservado para la Etapa 7; aún sin efecto).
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
        warn!("--no-history: el historial persistente se implementa en la Etapa 7; se ignora por ahora");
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

    let mut state = SharedState::default();
    let mut app = App::new(&config.ui.theme);
    // Escaneo de asociación proceso↔GPU (Etapa 6): un escaneo a la vez y
    // conjunto de PIDs recordado para no repetir el mismo sin cambios.
    let mut ai_scan_busy = false;
    let mut ai_scan_pids: Vec<u32> = Vec::new();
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
                let snapshot = state.build_snapshot();
                app.push_history(&snapshot);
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

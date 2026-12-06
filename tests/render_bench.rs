//! Banco de pruebas de renderizado (Milestone 0.10).
//!
//! Renderiza las 6 pantallas con **datos reales** (colectores de verdad,
//! sin mocks) sobre el backend `TestBackend` de ratatui y mide el tiempo
//! por frame. El umbral es deliberadamente holgado (línea base real: ~2,3 ms
//! de media en perfil optimizado — ver [`UMBRAL_MS_RELEASE`]): el objetivo
//! es cazar regresiones catastróficas (explosiones algorítmicas,
//! asignaciones por frame que no terminan), no el ruido de medición.
//!
//! Además hace smoke de los layouts adaptativos en un terminal pequeño
//! (80×24): cada pantalla debe renderizar sin pánico con cualquier tier.

use std::time::{Duration, Instant};

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use sysscope_collectors::spawn_collectors;
use sysscope_core::config::Config;
use sysscope_core::events::AppEvent;
use sysscope_core::models::SystemSnapshot;
use sysscope_core::state::{Screen, SharedState};
use sysscope_ui::app::App;
use sysscope_ui::components::GraphStyle;

/// Frames renderizados por pantalla en el bucle cronometrado.
const FRAMES_POR_PANTALLA: u32 = 30;

/// Umbral holgado del tiempo medio por frame (ms) según el perfil de
/// compilación. Línea base medida (perfil optimizado, 160×45, banco con
/// ~2300 procesos y ~1400 conexiones): Overview ~1,1 ms, Processes ~7,6 ms,
/// Storage ~0,6 ms, GpuAi ~0,8 ms, Network ~3,0 ms, Alerts ~0,4 ms → media
/// ~2,3 ms. El tope deja ~2× de margen; el perfil *debug* es intrínsecamente
/// ~7× más lento y aquí solo se cazaría una regresión catastrófica.
const UMBRAL_MS_RELEASE: u128 = 5;
const UMBRAL_MS_DEBUG: u128 = 60;

fn umbral_ms() -> u128 {
    if cfg!(debug_assertions) {
        UMBRAL_MS_DEBUG
    } else {
        UMBRAL_MS_RELEASE
    }
}

/// Recoge datos reales durante `duracion` y compone un snapshot completo.
async fn snapshot_real(duracion: Duration) -> SystemSnapshot {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<AppEvent>(64);
    let _handles = spawn_collectors(&Config::default(), tx);
    let mut state = SharedState::default();
    let deadline = tokio::time::Instant::now() + duracion;
    while tokio::time::Instant::now() < deadline {
        // Los recolectores envían con `try_send` (latest-wins); aquí solo
        // nos interesa aplicar lo que llegue en la ventana.
        if let Ok(Some(AppEvent::Data(update))) =
            tokio::time::timeout(Duration::from_millis(250), rx.recv()).await
        {
            state.apply(update);
        }
    }
    state.build_snapshot()
}

fn pantallas() -> [Screen; 6] {
    [
        Screen::Overview,
        Screen::Processes,
        Screen::Storage,
        Screen::GpuAi,
        Screen::Network,
        Screen::AlertsHistory,
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn el_renderizado_de_las_6_pantallas_mantiene_el_presupuesto() {
    // 1. Datos reales: 4 s de colectores (≥2 muestras → tasas y gráficos).
    let snapshot = snapshot_real(Duration::from_secs(4)).await;

    // 2. Historial visual (30 muestras) para que gráficos, micrográficos y
    //    barras tengan series que dibujar.
    let mut app = App::new("dark", GraphStyle::default(), true);
    for _ in 0..30 {
        app.push_history(&snapshot);
    }

    // 3. Bucle cronometrado: todas las pantallas a 160×45 (tier completo),
    //    con desglose por pantalla (diagnóstico de regresiones).
    let screens = pantallas();
    let mut terminal = Terminal::new(TestBackend::new(160, 45)).unwrap();
    let frames = (screens.len() * FRAMES_POR_PANTALLA as usize) as u32;
    let start = Instant::now();
    let mut por_pantalla: Vec<(Screen, Duration)> =
        screens.iter().map(|&s| (s, Duration::ZERO)).collect();
    let mut contadores = vec![0u32; screens.len()];
    for i in 0..frames {
        let idx = i as usize % screens.len();
        app.screen = screens[idx];
        let t0 = Instant::now();
        terminal.draw(|f| app.render(f, &snapshot)).unwrap();
        por_pantalla[idx].1 += t0.elapsed();
        contadores[idx] += 1;
    }
    let promedio = start.elapsed() / frames;
    for (idx, (s, d)) in por_pantalla.iter().enumerate() {
        eprintln!(
            "  {:?}: {:.2} ms/frame ({} frames)",
            s,
            d.as_secs_f64() * 1000.0 / contadores[idx] as f64,
            contadores[idx]
        );
    }
    assert!(
        promedio.as_millis() < umbral_ms(),
        "render medio de {:.2} ms supera el umbral de {} ms",
        promedio.as_secs_f64() * 1000.0,
        umbral_ms()
    );

    // 4. Smoke de layouts adaptativos: terminal pequeño (80×24, tiers
    //    reducido/mediano) — cada pantalla renderiza sin pánico.
    let mut small = Terminal::new(TestBackend::new(80, 24)).unwrap();
    for s in screens {
        app.screen = s;
        small.draw(|f| app.render(f, &snapshot)).unwrap();
    }
}

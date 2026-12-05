//! Smoke tests de integración del binario `sysscope` (Milestone 0.1).
//!
//! Verifican que el binario arranca y responde a las banderas básicas, y que
//! el ciclo de carga/guardado de la configuración TOML funciona de ponta a
//! punta con una ruta explícita (sin tocar variables de entorno).

use std::path::PathBuf;
use std::process::Command;

use sysscope_core::config::{Config, DEFAULT_CONFIG_TOML};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_sysscope")
}

#[test]
fn help_sale_con_cero_y_menciona_el_uso() {
    let output = Command::new(bin())
        .arg("--help")
        .output()
        .expect("no se pudo ejecutar sysscope --help");
    assert!(output.status.success(), "--help debería salir con 0");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lower = stdout.to_lowercase();
    assert!(
        lower.contains("usage") || lower.contains("uso") || lower.contains("sysscope"),
        "--help debería mencionar el uso: {stdout}"
    );
    // Las banderas documentadas deben aparecer en la ayuda.
    assert!(stdout.contains("--config"), "falta --config en la ayuda");
    assert!(
        stdout.contains("--interval"),
        "falta --interval en la ayuda"
    );
    assert!(
        stdout.contains("--no-history"),
        "falta --no-history en la ayuda"
    );
}

#[test]
fn version_imprime_nombre_y_version() {
    let output = Command::new(bin())
        .arg("--version")
        .output()
        .expect("no se pudo ejecutar sysscope --version");
    assert!(output.status.success(), "--version debería salir con 0");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("sysscope"),
        "--version debería mencionar sysscope: {stdout}"
    );
    assert!(
        stdout.contains(env!("CARGO_PKG_VERSION")),
        "--version debería incluir la versión del paquete: {stdout}"
    );
}

#[test]
fn config_ruta_inexistente_es_error() {
    let result = Config::load(Some(&PathBuf::from("/nonexistent/sysscope/config.toml")));
    assert!(
        result.is_err(),
        "una ruta explícita inexistente debe fallar"
    );
}

#[test]
fn config_roundtrip_con_valores_por_defecto() {
    let dir = std::env::temp_dir().join(format!("sysscope-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("no se pudo crear el directorio temporal");
    let path = dir.join("config.toml");

    // 1. Escribir la configuración por defecto (la embebida en el binario).
    std::fs::write(&path, DEFAULT_CONFIG_TOML).expect("no se pudo escribir");

    // 2. Cargarla: debe parsear sin errores.
    let config = Config::load(Some(&path)).expect("la config por defecto debe cargar");
    assert_eq!(config.general.update_interval_ms, 1000);
    assert!(config.collectors.cpu.enabled);
    assert_eq!(config.collectors.storage.interval_ms, 15_000);
    assert_eq!(config.ui.theme, "dark");
    assert_eq!(config.logging.level, "info");

    // 3. Modificar un valor y recargar: el override debe reflejarse.
    let modificado =
        DEFAULT_CONFIG_TOML.replace("update_interval_ms = 1000", "update_interval_ms = 250");
    std::fs::write(&path, modificado).expect("no se pudo reescribir");
    let config2 = Config::load(Some(&path)).expect("la config modificada debe cargar");
    assert_eq!(config2.general.update_interval_ms, 250);
    // El resto de valores sigue con sus defaults.
    assert_eq!(config2.collectors.storage.interval_ms, 15_000);

    // 4. Limpieza.
    let _ = std::fs::remove_dir_all(&dir);
}

//! Configuración TOML de SysScope.
//!
//! SysScope funciona sin configuración previa: si no existe archivo de
//! configuración, crea uno con los valores por defecto en
//! `~/.config/sysscope/config.toml`. Todos los campos son opcionales; los
//! ausentes usan los valores por defecto.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::Result;

/// Configuración por defecto embebida (contenido de `config/default.toml`).
///
/// Se incrusta en tiempo de compilación para que el binario sea autónomo y
/// pueda crear el archivo de configuración en el primer arranque.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("../../../config/default.toml");

/// Configuración completa de SysScope.
///
/// `Default` se deriva: cada campo tiene su propio default manual. Se
/// implementa a propósito **sin** volver a analizar `DEFAULT_CONFIG_TOML`,
/// porque `#[serde(default)]` invoca `Default::default()` para rellenar los
/// campos ausentes y parsear dentro de `default()` provocaría recursión
/// infinita (stack overflow) con cualquier campo ausente.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub collectors: CollectorsConfig,
    pub storage: StorageConfig,
    pub alerts: AlertsConfig,
    pub history: HistoryConfig,
    pub ui: UiConfig,
    pub logging: LoggingConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Intervalo de refresco del dashboard, en milisegundos.
    pub update_interval_ms: u64,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            update_interval_ms: 1000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectorsConfig {
    pub cpu: CollectorTuning,
    pub memory: CollectorTuning,
    pub processes: CollectorTuning,
    pub storage: CollectorTuning,
    pub network: CollectorTuning,
    pub gpu: CollectorTuning,
    /// Consumo eléctrico (RAPL/hwmon); el RAPL necesita dos muestras para
    /// derivar watts, por eso su intervalo no debe superar el de refresco.
    pub power: CollectorTuning,
}

impl Default for CollectorsConfig {
    fn default() -> Self {
        Self {
            cpu: CollectorTuning::default(),
            memory: CollectorTuning::default(),
            processes: CollectorTuning::default(),
            storage: CollectorTuning {
                enabled: true,
                interval_ms: 15_000,
            },
            network: CollectorTuning::default(),
            gpu: CollectorTuning::default(),
            power: CollectorTuning::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectorTuning {
    pub enabled: bool,
    pub interval_ms: u64,
}

impl Default for CollectorTuning {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_ms: 1000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageConfig {
    /// Directorio que analiza la tecla `a` en la pantalla Storage.
    /// Se expande `~` al directorio home del usuario.
    pub analyze_dir: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            analyze_dir: "~".to_string(),
        }
    }
}

/// Umbrales del motor de alertas (Etapa 7). Cada métrica tiene un par
/// warning/critical; la histéresis es la banda (en puntos porcentuales o
/// grados) por debajo del umbral en la que una alerta activa se mantiene en
/// lugar, para que un valor oscilando alrededor del umbral no parpadee.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertsConfig {
    /// Activar o desactivar la evaluación de umbrales.
    pub enabled: bool,
    /// Banda de histéresis (puntos porcentuales o °C).
    pub hysteresis: f64,
    pub cpu_warning: f64,
    pub cpu_critical: f64,
    pub memory_warning: f64,
    pub memory_critical: f64,
    pub swap_warning: f64,
    pub swap_critical: f64,
    pub disk_warning: f64,
    pub disk_critical: f64,
    pub gpu_temp_warning: f64,
    pub gpu_temp_critical: f64,
    pub gpu_vram_warning: f64,
    pub gpu_vram_critical: f64,
}

impl Default for AlertsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hysteresis: 5.0,
            cpu_warning: 85.0,
            cpu_critical: 95.0,
            memory_warning: 85.0,
            memory_critical: 95.0,
            swap_warning: 70.0,
            swap_critical: 90.0,
            disk_warning: 85.0,
            disk_critical: 95.0,
            gpu_temp_warning: 80.0,
            gpu_temp_critical: 90.0,
            gpu_vram_warning: 85.0,
            gpu_vram_critical: 95.0,
        }
    }
}

/// Historial persistente en SQLite (Etapa 7). La base vive en
/// `~/.local/share/sysscope/history.db` (o `$XDG_DATA_HOME/sysscope/`);
/// `--no-history` desactiva la escritura para esta ejecución.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    /// Activar o desactivar la escritura del historial.
    pub enabled: bool,
    /// Intervalo entre muestras del historial, en milisegundos.
    pub sample_interval_ms: u64,
    /// Retención de las muestras: se borra lo más antiguo.
    pub retention_days: u64,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            sample_interval_ms: 5_000,
            retention_days: 7,
        }
    }
}

/// Expande un `~` inicial al directorio home (`$HOME`, o `.` si no está
/// definido). El resto de rutas se devuelven tal cual.
pub fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// Tema visual: `"dark"` (256 colores) o `"mono"` (también forzado por
    /// la variable de entorno `NO_COLOR`).
    pub theme: String,
    /// Estilo de gráficos temporales: `"braille"` (alta densidad),
    /// `"blocks"` (bloques Unicode) o `"ascii"` (máxima compatibilidad).
    /// Un valor desconocido usa `"braille"`.
    pub graphics: String,
    /// Suavizado visual del color de las barras (EMA): evita saltos de
    /// verde a rojo por variaciones momentáneas. No altera los valores
    /// medidos, solo la decisión de color.
    pub color_smoothing: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            graphics: "braille".to_string(),
            color_smoothing: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    /// Nivel de `tracing`: error, warn, info, debug o trace.
    pub level: String,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_string(),
        }
    }
}

impl Config {
    /// Carga la configuración desde `path` o desde la ubicación por defecto.
    ///
    /// - Si `path` es `Some`, lee ese archivo (error si no existe o es inválido).
    /// - Si `path` es `None`, usa `~/.config/sysscope/config.toml`. Si no existe,
    ///   intenta crearlo con los valores por defecto y continúa con ellos.
    pub fn load(path: Option<&Path>) -> Result<Config> {
        match path {
            Some(p) => {
                let content = std::fs::read_to_string(p).map_err(|e| {
                    anyhow::anyhow!("no se pudo leer la configuración '{}': {}", p.display(), e)
                })?;
                let config: Config = toml::from_str(&content).map_err(|e| {
                    anyhow::anyhow!("configuración inválida '{}': {}", p.display(), e)
                })?;
                Ok(config)
            }
            None => {
                let default_path = Self::default_config_path();
                if default_path.exists() {
                    let content = std::fs::read_to_string(&default_path).map_err(|e| {
                        anyhow::anyhow!(
                            "no se pudo leer la configuración '{}': {}",
                            default_path.display(),
                            e
                        )
                    })?;
                    let config: Config = toml::from_str(&content).map_err(|e| {
                        anyhow::anyhow!(
                            "configuración inválida '{}': {}",
                            default_path.display(),
                            e
                        )
                    })?;
                    Ok(config)
                } else {
                    // Primer arranque: intenta crear el archivo por defecto.
                    // Si falla (p. ej. sistema de solo lectura), continúa con
                    // los valores por defecto en memoria.
                    let _ = Self::write_default_config(&default_path);
                    Ok(Config::default())
                }
            }
        }
    }

    /// Ruta del archivo de configuración por defecto.
    pub fn default_config_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    /// Directorio de configuración (`~/.config/sysscope`).
    pub fn config_dir() -> PathBuf {
        xdg_dir("XDG_CONFIG_HOME", ".config").join("sysscope")
    }

    /// Directorio de estado (`~/.local/state/sysscope`), para logs.
    pub fn state_dir() -> PathBuf {
        xdg_dir("XDG_STATE_HOME", ".local/state").join("sysscope")
    }

    /// Directorio de datos (`~/.local/share/sysscope`), para el historial.
    pub fn data_dir() -> PathBuf {
        xdg_dir("XDG_DATA_HOME", ".local/share").join("sysscope")
    }

    /// Ruta de la base de datos del historial persistente (Etapa 7).
    pub fn history_db_path() -> PathBuf {
        Self::data_dir().join("history.db")
    }

    fn write_default_config(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, DEFAULT_CONFIG_TOML)?;
        Ok(())
    }
}

/// Resuelve un directorio XDG: usa la variable de entorno si está definida y no
/// vacía; si no, recurre a `$HOME/<fallback>`.
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            home.join(fallback)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_configuracion_embebida_parsea_sin_errores() {
        let config: Config =
            toml::from_str(DEFAULT_CONFIG_TOML).expect("la config embebida debe ser TOML válido");
        assert_eq!(config.general.update_interval_ms, 1000);
        assert_eq!(config.collectors.storage.interval_ms, 15_000);
        assert!(config.collectors.power.enabled);
        assert_eq!(config.collectors.power.interval_ms, 1_000);
        assert_eq!(config.storage.analyze_dir, "~");
        assert!(config.alerts.enabled);
        assert_eq!(config.alerts.hysteresis, 5.0);
        assert_eq!(config.alerts.cpu_critical, 95.0);
        assert!(config.history.enabled);
        assert_eq!(config.history.sample_interval_ms, 5_000);
        assert_eq!(config.history.retention_days, 7);
        assert_eq!(config.ui.theme, "dark");
        assert_eq!(config.ui.graphics, "braille");
        assert!(config.ui.color_smoothing);
        assert_eq!(config.logging.level, "info");
    }

    #[test]
    fn una_configuracion_parcial_se_completa_con_defaults() {
        // Solo [general]: el resto de campos ausentes debe rellenarse con los
        // defaults manuales (este test protege contra la recursión
        // `Default::default()` ↔ `toml::from_str`).
        let parcial = "[general]\nupdate_interval_ms = 500\n";
        let config: Config = toml::from_str(parcial).expect("debe aceptar config parcial");
        assert_eq!(config.general.update_interval_ms, 500);
        assert_eq!(config.collectors.storage.interval_ms, 15_000);
        assert!(config.collectors.cpu.enabled);
        assert_eq!(config.storage.analyze_dir, "~");
        // Defaults manuales de la Etapa 7 (misma trampa de recursión: no
        // pueden venir de parsear `DEFAULT_CONFIG_TOML`).
        assert!(config.alerts.enabled);
        assert_eq!(config.alerts.hysteresis, 5.0);
        assert_eq!(config.alerts.gpu_temp_critical, 90.0);
        assert!(config.history.enabled);
        assert_eq!(config.history.sample_interval_ms, 5_000);
        assert_eq!(config.history.retention_days, 7);
        assert_eq!(config.ui.theme, "dark");
        assert_eq!(config.ui.graphics, "braille");
        assert!(config.ui.color_smoothing);
        assert_eq!(config.logging.level, "info");
    }

    #[test]
    fn expand_tilde_resuelve_home_y_deja_rutas_absolutas() {
        // Rutas absolutas y relativas: sin cambios.
        assert_eq!(expand_tilde("/var/log"), PathBuf::from("/var/log"));
        assert_eq!(expand_tilde("relativa/dir"), PathBuf::from("relativa/dir"));
        // `~` y `~/x` dependen de $HOME (definido en el entorno de test).
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let Some(home) = home {
            assert_eq!(expand_tilde("~"), home);
            assert_eq!(expand_tilde("~/datos"), home.join("datos"));
        }
    }

    #[test]
    fn una_configuracion_vacia_usa_todos_los_defaults() {
        let config: Config = toml::from_str("").expect("TOML vacío debe ser válido");
        let esperado = Config::default();
        assert_eq!(
            config.general.update_interval_ms,
            esperado.general.update_interval_ms
        );
        assert_eq!(
            config.collectors.storage.interval_ms,
            esperado.collectors.storage.interval_ms
        );
        assert_eq!(config.ui.theme, esperado.ui.theme);
        assert_eq!(config.logging.level, esperado.logging.level);
    }
}

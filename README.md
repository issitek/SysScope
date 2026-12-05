# SysScope

Monitor avanzado de infraestructura Linux ejecutado desde la terminal.

SysScope reúne en una sola herramienta TUI el estado de **CPU, memoria,
procesos, almacenamiento, red, GPU y cargas de IA**, con un dashboard oscuro de
seis pantallas, sistema de alertas e historial persistente. Está escrito en
Rust y produce un único binario autónomo.

> **Principio rector:** la interfaz **nunca** lee hardware directamente. Unos
> recolectores asíncronos producen *snapshots* normalizados y la UI los
> presenta. Cada métrica transporta su propio estado de disponibilidad
> (`Available`, `Unsupported`, `PermissionDenied`, `TemporarilyUnavailable`,
> `Error`), de modo que el dashboard jamás muestra un «0» engañoso para una
> métrica que el hardware no expone.

---

## Estado actual — Milestone 0.1 (Etapa 1: SysScope Core)

Este hito entrega el esqueleto completo y funcional de la aplicación, con datos
**reales** de CPU y memoria:

| Área | Estado |
|------|--------|
| Workspace modular (5 crates) + binario | ✅ Implementado |
| CLI (`--config`, `--interval`, `--no-history`) | ✅ Implementado |
| Configuración TOML con rutas XDG y auto-creación | ✅ Implementado |
| Sistema de eventos (canal acotado, *latest-wins*) | ✅ Implementado |
| Recolector de **CPU** real (`/proc/stat`, `/proc/loadavg`, `/proc/cpuinfo`) | ✅ Datos reales |
| Recolector de **memoria** real (`/proc/meminfo`) | ✅ Datos reales |
| Dashboard de 6 pantallas con navegación y foco | ✅ Implementado |
| Ciclo de vida de terminal a prueba de fallos | ✅ Implementado |
| Procesos (Etapa 2) | ⏳ Placeholder honesto |
| Almacenamiento (Etapa 3) | ⏳ Placeholder honesto |
| Red (Etapa 4) | ⏳ Placeholder honesto |
| GPU (Etapa 5) y cargas de IA (Etapa 6) | ⏳ Placeholder honesto |
| Alertas + historial SQLite (Etapa 7) | ⏳ Placeholder honesto |
| Empaquetado y distribución (Etapa 8) | ⏳ Pendiente |

Las pantallas aún no conectadas muestran un marcador de posición que indica su
etapa de implementación («En desarrollo — Etapa N»), en lugar de inventar
métricas.

---

## Requisitos

- **Linux** (los recolectores leen `/proc` y, en etapas posteriores, `/sys`).
- **Rust** (edición 2021). El repositorio incluye `rust-toolchain.toml`.

No se necesita `sysinfo`, SQLite ni ninguna biblioteca de GPU en esta etapa:
los lectores de CPU y memoria son propios sobre `/proc`.

---

## Compilar

```sh
# Depuración (rápido, con debuginfo)
cargo build

# Liberación (binario optimizado en target/release/sysscope)
cargo build --release
```

El binario resultante es `target/release/sysscope` (o `target/debug/sysscope`).

### Compilar y probar

```sh
cargo build --workspace     # compila todas las crates del workspace
cargo test  --workspace     # 15 tests: parsers de /proc + smoke + config
cargo clippy --workspace --all-targets -- -D warnings   # lint estricto
cargo fmt --all             # formato
```

Los tests incluyen *fixtures* reales de `/proc/stat`, `/proc/meminfo`,
`/proc/loadavg` y `/proc/cpuinfo` (ver `tests/fixtures/`) que validan los
parsers de forma determinista, incluida la deducción de topología con
hyper-threading.

---

## Uso

```sh
# Arranca el dashboard (crea la config por defecto en el primer arranque)
sysscope

# Con opciones
sysscope --config /ruta/mi/config.toml   # archivo de configuración explícito
sysscope --interval 500                  # refresco cada 500 ms (sobrescribe config)
sysscope --no-history                    # desactiva el historial (reservado, Etapa 7)
sysscope --help                          # ayuda
sysscope --version                       # versión
```

### Teclas

| Tecla | Acción |
|-------|--------|
| `1`–`6` / `F1`–`F6` | Cambiar de pantalla |
| `Tab` / `Shift+Tab` | Mover el foco entre paneles |
| `q` / `Q` / `Ctrl+C` | Salir |

### Pantallas

1. **Overview** — resumen de CPU (uso global, rejilla por núcleo, frecuencia,
   load average) y memoria (RAM, swap, caché). *Datos reales en 0.1.*
2. **Processes** — procesos ordenables por CPU/RAM/IO. *(Etapa 2)*
3. **Storage** — sistemas de archivos y analizador de crecimiento. *(Etapa 3)*
4. **GPU & AI** — GPUs (VRAM, temperatura, potencia) y runtimes de IA. *(Etapas 5–6)*
5. **Network** — interfaces, tráfico y conexiones. *(Etapa 4)*
6. **Alerts & History** — bandeja de alertas, tendencias e historial. *(Etapa 7)*

---

## Configuración y rutas (XDG)

SysScope funciona sin configuración previa. En el primer arranque crea un
archivo con los valores por defecto. Todas las claves son opcionales; las
ausentes usan los defaults, y las claves desconocidas se toleran.

| Propósito | Ruta por defecto | Variable XDG |
|-----------|------------------|--------------|
| Configuración | `~/.config/sysscope/config.toml` | `XDG_CONFIG_HOME` |
| Logs (rotación diaria) | `~/.local/state/sysscope/` | `XDG_STATE_HOME` |
| Historial (Etapa 7) | `~/.local/share/sysscope/history.db` | `XDG_DATA_HOME` |

Ejemplo de `config.toml`:

```toml
[general]
update_interval_ms = 1000        # refresco del dashboard

[collectors.cpu]
enabled = true
interval_ms = 1000

[collectors.storage]
enabled = true
interval_ms = 15000              # los escaneos de almacenamiento son más lentos

[ui]
theme = "dark"

[logging]
level = "info"                   # RUST_LOG tiene prioridad sobre este valor
```

El nivel de log también se controla con la variable de entorno `RUST_LOG`
(p. ej. `RUST_LOG=debug sysscope`).

---

## Arquitectura

Workspace de Cargo con cinco crates modulares más el binario raíz:

```
sysscope/
├── src/main.rs               # binario: CLI, logging, terminal, bucle de eventos
├── config/default.toml       # configuración por defecto (embevida en el binario)
├── tests/                    # fixtures de /proc + tests de parsers e integración
└── crates/
    ├── sysscope-core/         # modelos normalizados, eventos, estado, config
    ├── sysscope-collectors/   # recolectores de /proc (CPU, memoria) + stubs
    ├── sysscope-ui/           # dashboard Ratatui: pantallas, componentes, temas
    ├── sysscope-ai/           # detección de cargas de IA (esqueleto, Etapa 6)
    └── sysscope-analytics/    # alertas y tendencias (esqueleto, Etapa 7)
```

**Flujo de datos:** cada familia de recolector corre en su propia tarea
asíncrona (Tokio) con intervalo independiente del refresco visual. Producen
`snapshots` que se envían por un **canal acotado**; si el canal se llena, la
actualización se descarta (*latest-wins*) para no acumular eventos ni congelar
la UI. El bucle principal consume ticks, teclado y datos, compone un
`SystemSnapshot` y renderiza.

**Ciclo de vida de la terminal:** se activa el modo crudo y la pantalla
alternativa al iniciar, y se restauran de forma garantizada al salir —incluido
ante un pánico (mediante un *panic hook*)— para no dejar la terminal del
usuario en un estado roto.

---

## Hoja de ruta

- ✅ **Etapa 1 — SysScope Core** *(este hito, v0.1)*: workspace, CLI, config,
  eventos, CPU/RAM reales, dashboard de 6 pantallas y ciclo de vida seguro.
- ⬜ **Etapa 2 — Procesos**: lista real de procesos (`sysinfo` + `/proc/PID/*`),
  orden y filtros por CPU, RAM e IO.
- ⬜ **Etapa 3 — Almacenamiento**: sistemas de archivos (`statfs`) y analizador
  de directorios con detección de crecimiento.
- ⬜ **Etapa 4 — Red**: interfaces, tráfico de entrada/salida y conexiones
  TCP/UDP.
- ⬜ **Etapa 5 — GPU**: NVIDIA vía NVML y AMD/Intel vía DRM (VRAM, temperatura,
  potencia, procesos por GPU).
- ⬜ **Etapa 6 — IA**: detección de runtimes (llama.cpp, Ollama, vLLM, Docker,
  PyTorch, TensorRT) y asociación proceso↔GPU.
- ⬜ **Etapa 7 — Alertas e historial**: motor de analítica (umbrales, histéresis)
  e historial persistente en SQLite con retención configurable.
- ⬜ **Etapa 8 — Empaquetado**: distribución como binario único/paquetes y
  verificación de los objetivos de rendimiento (CPU en reposo, RAM, estabilidad
  24 h).

---

## Licencia

MIT. Veáse el archivo [LICENSE](LICENSE).

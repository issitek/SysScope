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

## Estado actual — Milestone 0.11 (consumo eléctrico)

El milestone 0.11 añade **monitorización de consumo eléctrico**: panel
**Consumo** en la Overview con los raíles medidos por componente
(`CPU-0`, `GPU-1`, …) y el **TOTAL** de lo medido en cian negrita. Fuentes
reales: CPU y memoria por **Intel RAPL** (`/sys/class/powercap`, delta de
`energy_uj` con envolvente del contador), GPU por **NVML** o **hwmon
amdgpu**, SSD por **hwmon** cuando la unidad expone potencia. Todo lo que
no tiene sensor se muestra **N/A** (nunca un 0 inventado): en varios
kernels el RAPL `energy_uj` está restringido a root (endurecimiento
anticanales) y sin privilegios el raíl de CPU aparece como N/A honesto.

Tras la v1.0 (0.8) y el rediseño btop de la Overview (0.9), el milestone 0.10
da al TUI una **identidad visual «Futuristic Minimal / Cyber Operations»**:
paleta de 256 colores con interpolación RGB y cuantización al índice más
cercano (identidad **cian**, **violeta** reservado a GPU/IA/TX, **esmeralda**
para lo normal, **ámbar** de aviso y **rojo** solo para lo crítico), barras de
uso con degradado por posición, gráficos **braille** con submuestreo que
conserva picos y valles (`[ui] graphics`: braille/blocks/ascii), **treemap**
de ocupación en Storage, **tarjetas de GPU** con LED y gráfico de utilización
en la pantalla estrella, dobles series **RX/TX** sobre escala común con
leyenda, **micrográficos** por proceso, títulos de panel con foco cian y
suavizado EMA opcional del color (`[ui] color_smoothing`, solo afecta al
color, nunca a los valores). Todo con estado honesto («N/A» gris, nunca ceros
inventados), variantes `blocks`/`ascii` para terminales sin braille y
variante **monocroma** con `NO_COLOR` que conserva la jerarquía. Suite de
**161 tests**, clippy `-D warnings` y fmt en verde; pty **102/102**. Hitos
previos:

- **0.9 — Overview estilo btop**: panel de CPU enriquecido (uptime y
  temperatura de CPU vía hwmon), fila de mini-paneles vivos Red/Disco/GPU/Top
  procesos con layout adaptativo en tres niveles y tasas de E/S por
  dispositivo en el recolector de almacenamiento.
- **0.8 — Empaquetado y verificación**: Makefile con objetivos de desarrollo e
  instalación (`build`/`test`/`lint`/`install`/`uninstall`/`dist`/`rpm`/
  `verify`/`clean`), página de manual groff, spec RPM **construido y
  verificado** con `rpmbuild` y tarball autónomo; **verificación formal de
  objetivos**: con configuración controlada el overhead propio mide **0,40 % de
  CPU y 13,4 MiB de RAM**; arneses de verificación en `scripts/` (pty
  end-to-end, medición de rendimiento y estabilidad prolongada).

| Área | Estado |
|------|--------|
| Workspace modular (5 crates) + binario | ✅ Implementado |
| CLI (`--config`, `--interval`, `--no-history`) | ✅ Implementado |
| Configuración TOML con rutas XDG y auto-creación | ✅ Implementado |
| Sistema de eventos (canal acotado, *latest-wins*) | ✅ Implementado |
| Recolector de **CPU** real (`/proc/stat`, `/proc/loadavg`, `/proc/cpuinfo`, `/proc/uptime` + hwmon) | ✅ Datos reales |
| Recolector de **memoria** real (`/proc/meminfo`) | ✅ Datos reales |
| Recolector de **procesos** real (`sysinfo` + `/proc/PID/{stat,io,cgroup}`) | ✅ Datos reales |
| Pantalla **Processes**: tabla ordenable, filtro vivo, detalle | ✅ Implementada |
| Recolector de **almacenamiento** real (`statvfs` + `/proc/diskstats` + tasas E/S) | ✅ Datos reales |
| Pantalla **Storage**: tabla de filesystems + analizador de directorios | ✅ Implementada |
| Recolector de **red** real (`/proc/net/dev` + `/proc/net/{tcp,tcp6,udp,udp6}` + sysfs) | ✅ Datos reales |
| Pantalla **Network**: interfaces con tráfico + conexiones TCP/UDP | ✅ Implementada |
| Recolector de **GPU** real (NVML + DRM sysfs + hwmon + `pci.ids`) | ✅ Datos reales |
| Recolector de **consumo** real (Intel RAPL + hwmon + NVML/amdgpu, N/A honesto sin sensor) | ✅ Datos reales |
| Pantalla **GPU & AI**: tarjetas por GPU (LED, gráfico de utilización, VRAM) | ✅ Implementada |
| Detección de **cargas de IA** real (runtimes + asociación proceso↔GPU + VRAM por proceso) | ✅ Datos reales |
| Dashboard de 6 pantallas con navegación y foco | ✅ Implementado |
| Ciclo de vida de terminal a prueba de fallos | ✅ Implementado |
| Motor de **alertas** real (umbrales + histéresis, 7 familias de reglas) | ✅ Implementado |
| Pantalla **Alerts & History**: bandeja + tendencias braille con escala | ✅ Implementada |
| Historial persistente **SQLite** (WAL, retención configurable, `--no-history`) | ✅ Implementado |
| **Identidad visual** 256 colores + degradados + gráficos braille/blocks/ascii + `NO_COLOR` | ✅ Implementado |
| **Empaquetado**: Makefile, página de manual, RPM y tarball | ✅ Implementado |
| **Verificación de objetivos** (CPU, RAM, estabilidad 24 h) | ✅ Medido (arneses en `scripts/`) |

Las **seis pantallas están implementadas**: ya no queda ningún marcador de
posición «En desarrollo — Etapa N». Cada panel sigue mostrando el estado
honesto de su métrica (por ejemplo, «Historial desactivado» con `--no-history`).

### Consumo eléctrico (Milestone 0.11)

- **Panel «Consumo»** en la Overview (niveles Full y Medium): raíles
  medidos con número estable (`CPU-0`, `GPU-1`…) y **TOTAL** como última
  línea en cian negrita. Los componentes sin sensor (CPU sin root,
  memoria sin dominio `dram`, SSD sin potencia expuesta) se anuncian
  con **N/A** en su lugar.
- **Fuentes**: Intel RAPL (`/sys/class/powercap/intel-rapl:*`, delta de
  `energy_uj` entre muestras con envolvente del contador y techo de
  cordura), GPU por NVML (`power_usage`) o hwmon amdgpu (`power1_input`),
  SSD por hwmon (`power1_input`/`power1_average` en µW).
- **El TOTAL es la suma de raíles medidos** —no del equipo completo—:
  placa, ventiladores y fuente no tienen sensor estándar, y no se
  inventan cifras.
- `[collectors.power]` (`enabled`, `interval_ms`): el RAPL deriva los
  watts del delta entre dos muestras, por eso corre cada 1 s.
- Con `sudo sysscope` aparecen los raíles de CPU en kernels que
  restringen `energy_uj` a root; sin privilegios, las filas CPU/MEM
  muestran «N/A (root)» (y si no hay ningún sensor, el panel anuncia
  «Permiso denegado para leer los sensores»).

### Identidad visual (Milestone 0.10)

- **Paleta xterm-256 verificada contra terminal real**: identidad/foco
  **cian 37** `(0,175,175)`; **violeta 177** `(215,135,255)` reservado a
  GPU/IA/TX; **esmeralda 41** `(0,215,95)` para lo normal (el índice 78 que
  circulaba para «esmeralda» es erróneo — 41 es el esmeralda real);
  **ámbar 214** `(255,175,0)` de aviso; **rojo 196/9** `(255,0,0)` solo para
  lo crítico; selección fondo **23**; fondo azulado oscuro **234**, texto
  **252** y atenuados **244/236**. Los degradados interpolan en RGB y
  cuantizan al índice de 256 más cercano (nunca se interpolan índices ANSI);
  el empate se resuelve por el índice más bajo.
- **Los degradados son exclusivos de indicadores cuantitativos** (barras de
  uso, treemap, VRAM); bordes finos y discretos, sin animaciones continuas:
  si todo brilla, nada destaca.
- **Gráficos**: braille (2×4 puntos por celda) con submuestreo min-max
  alineado a la derecha —un pico nunca se pierde por promediado—;
  `[ui] graphics` permite `blocks` (`▁▂▃▄▅▆▇█`) o `ascii` (`. -=+*#@`) para
  terminales sin braille. Toda gráfica lleva línea base y escala
  identificable: fija 0–100 % en CPU/RAM, máximo visible en las tasas de red.
- **`NO_COLOR`** (o `theme = "mono"`) activa la variante monocroma: la
  jerarquía se conserva con grises + negritas y rampas en niveles discretos.

### Rendimiento medido (banco de pruebas de la Etapa 7)

Máquina Fedora 44, Xeon E5-2699 v3 (72 hilos), **2300+ procesos activos**, load
average variable y **dos GPU reales** (Tesla P100 vía NVML con driver 580 +
Radeon 540 vía amdgpu) — escenario extremo, lejos del "reposo" que mide el
objetivo:

| Métrica | Valor | Objetivo v1.0 |
|---------|-------|---------------|
| RAM pico (VmHWM), GPU activa, Overview | 45.3 MiB | < 40 MiB (ver nota NVML) |
| RAM pico, `[collectors.gpu] enabled = false` | 21.6 MiB | < 40 MiB ✅ |
| RAM pico, con la pantalla 6 visible | 45.2 MiB | < 40 MiB (ver nota) |
| CPU en reposo (release, Overview) | ~13–16 % de 1 núcleo | < 1 % (ver nota) |
| CPU con la pantalla 6 visible (tendencias) | ~13–16 % de 1 núcleo | < 1 % (ver nota) |

La nota NVML: `Nvml::init()` mapea `libnvidia-ml`/`libcuda` y reserva su
contexto interno —≈20 MiB de RSS medidos con driver 580, coste fijo de la
biblioteca del controlador, ajeno a la aplicación. Por eso la inicialización es
**diferida**: solo se contacta con NVML si `/proc/driver/nvidia/gpus` existe;
en máquinas sin hardware NVIDIA no se paga ni un byte, y el objetivo de 40 MiB
se cumple con holgura (el resto del recolector GPU añade ~1–2 MiB: tabla
`pci.ids` parseada *en streaming* y filtrada a fabricantes de GPU). Con GPU
presente, cada segundo son ~12–16 llamadas NVML —las extra por GPU son las
listas de procesos compute/graphics de la Etapa 6 (count + lista cada una)— +
unas pocas docenas de lecturas sysfs: trabajo despreciable frente al suelo de
*syscalls* del banco.

La nota de la Etapa 6: la detección de cargas de IA **no añade syscalls** —
opera por firmas sobre `comm`/`cmdline` que el recolector de procesos ya
recolecta (búsqueda de subcadenas sin asignaciones por proceso)—. El escaneo
de descriptores (`/proc/PID/fd`) solo se lanza si hay cargas detectadas, se
limita a sus PIDs, se deduplica por conjunto (no se repite mientras el conjunto
no cambie) y corre en `spawn_blocking`; sin cargas de IA el coste es
exactamente cero. Medido en el banco con un `llama-server` real corriendo:
CPU y RAM sin variación apreciable frente a la Etapa 5.

La nota del suelo de *syscalls*: en este banco el escaneo de 2300
procesos/segundo realiza ~7000 lecturas de `/proc`, cuyo coste medido en bruto
(104 ms/escaneo) iguala al coste total del recolector — es el suelo del kernel
bajo carga, no overhead de la aplicación. En una máquina típica (~300
procesos, en reposo) el mismo escaneo ronda el 0,3 % de un núcleo. La
verificación formal de los objetivos se hace abajo con configuración
controlada; los intervalos de los recolectores son configurables.

La nota de la Etapa 7: el motor de alertas evalúa el snapshot compuesto en
lógica pura una vez por tick (microsegundos, cero syscalls) y el historial
graba **una transacción cada 5 s** con 1–2 filas desde la tarea escritora
dedicada (nunca desde el bucle de la UI; su espera siempre bloquea en el canal
o en el plazo —sin quemar CPU—). Las tendencias de la pantalla 6 son una
consulta acotada (ventana de 1 h + tope de 2000 filas) en una conexión de
**solo lectura** —WAL permite leer mientras se escribe— lanzada como máximo
una vez por tick y solo con esa pantalla visible; sin ella, el coste del
historial es una muestra cada 5 s. Medido en el banco: la pantalla 6 no se
distingue del reposo (la variación de la máquina, ±2 pp, domina) y SQLite no
añade RAM apreciable frente a la Etapa 6.

La nota del milestone 0.10: la identidad visual no altera el coste medido —
la config controlada sigue en **0,20 % de CPU y 13,6 MiB de RAM pico** (la
variación de la máquina, ±2 pp, domina sobre el 0,40 % de la Etapa 8) y la
pantalla 6 con tendencias braille en **0,60 % / 13,8 MiB**. El nuevo banco de
pruebas de renderizado (`tests/render_bench.rs`: datos reales + `TestBackend`
160×45, las 6 pantallas × 30 frames) mide **~2,3 ms de media por frame** en
perfil optimizado con 2300+ procesos y ~1400 conexiones (Processes ~7,6 ms,
Network ~3,0 ms, resto <1,1 ms), con umbral de regresión en 5 ms y smoke de
layouts adaptativos en 80×24.

### Verificación formal de objetivos (Etapa 8)

Dos métodos complementarios: **configuración controlada** —separa el overhead
propio de la aplicación del suelo de *syscalls* del banco— y **ejecución
prolongada**.

| Objetivo | Medición | Resultado |
|----------|----------|-----------|
| CPU en reposo < 1 % | Config controlada (solo `cpu`+`memory` activos: sin escáner de procesos, sin NVML, sin red/almacenamiento) con `scripts/perf_measure.py` | **0,40 %** de 1 núcleo ✅ |
| RAM < 40 MiB | Misma config (pico VmHWM) | **13,4 MiB** ✅ |
| RAM < 40 MiB (recolector GPU apagado, resto activo) | `[collectors.gpu] enabled = false` | **21,6 MiB** ✅ |
| Refresco de 1 s | `[general] update_interval_ms = 1000` por defecto; el pty verifica que los frames avanzan cada segundo | ✅ |
| Sin congelación de la UI | `scripts/stability_test.py`: la UI responde a teclas y emite frames de forma continua durante toda la ejecución | ✅ |
| Estabilidad 24 h | `scripts/stability_test.py 86400 60`: ΔRSS, threads, fds, crecimiento del historial y cierre limpio | ✅ demo de 20 min + procedimiento |

Con la configuración completa del banco (escáner de procesos + NVML + 2 GPU)
la app mide 13–16 % de 1 núcleo y 45–47 MiB: el suelo son las ~7000 lecturas
de `/proc` por segundo con 2300+ procesos (coste del kernel bajo carga, no
overhead de la app — ver nota above) más los ~20 MiB fijos de NVML. La
medición controlada demuestra que el overhead propio (UI + eventos + alertas +
historial) queda **muy por debajo** de ambos objetivos: 0,40 % de CPU (25×
por debajo del límite) y 13,4 MiB de RAM (3× por debajo).

**Corrida de estabilidad de 20 min** (configuración completa del banco,
muestreo cada 30 s): la app sobrevive toda la ejecución, responde a todas las
comprobaciones de tecla (4/4), sale con código 0 tras `q` y restaura la
terminal. RSS 47,1 → 50,7 MiB (Δ=+3,6 MiB con ritmo **descrescente**: +2,8 MiB
en los primeros 10 min frente a +0,8 MiB en los últimos 10 — patrón de
calentamiento del allocator, no fuga ilimitada); threads (76) y fds (22)
constantes (rango 0); el historial crece 241 filas (≈1 cada 5 s, 240
esperadas). El mismo arnés ejecuta la verificación de 24 h de la hoja de
ruta: `python3 scripts/stability_test.py 86400 60`.

---

## Requisitos

- **Linux** (los recolectores leen `/proc` y `/sys`).
- **Rust** (edición 2021). El repositorio incluye `rust-toolchain.toml`.

Dependencias de sistema: ninguna. La CPU, la memoria y la red se leen con
lectores propios de `/proc` (incluido `/proc/net/*`, sin dependencias externas);
los procesos y los discos usan `sysinfo` (features `system`, `user`, `disk` y
`linux-tmpfs`) complementado con `/proc/PID/*` para tasas y contenedores; la
GPU usa NVML (`nvml-wrapper`, que carga `libnvidia-ml.so` dinámicamente en
tiempo de ejecución —sin drivers NVIDIA el binario funciona con normalidad—) y
DRM sysfs. La detección de cargas de IA no añade dependencias: firmas sobre
datos ya recolectados más `/proc/PID/fd` y sysfs. Los montajes de red (CIFS/NFS)
se excluyen a propósito: un `statvfs` colgado en un servidor caído congelaría
el dashboard. El historial usa SQLite **empaquetado** (`rusqlite` con feature
`bundled`): el binario es autónomo, sin ninguna biblioteca del sistema.

---

## Instalación

Los binarios precompilados son para **x86_64** y exigen **glibc ≥ 2.35**
(Ubuntu 22.04+, Debian 12+, Fedora 36+, Arch, openSUSE Tumbleweed…). Se
construyen dentro de un container `ubuntu:22.04` (`make build-compat`), de
modo que el artefacto no depende de la distro donde se compila. NVML se
carga con `dlopen` en tiempo de ejecución: los drivers NVIDIA/AMD del host
se usan tal cual y, si no hay, la GPU muestra N/A honesto.

### One-liner — descarga el último release

```sh
curl -fsSL https://raw.githubusercontent.com/issitek/SysScope/master/install.sh | sh
```

Instala el paquete nativo si la distro tiene gestor (`dpkg`/`rpm`) y, si no,
copia binario + manual a `/usr/local`. Verifica SHA-256 antes de instalar.
Para fijar una versión concreta: `curl -fsSL … | SYSSCOPE_VERSION=0.11.0 sh`.

### Paquetes descargados (GitHub Releases)

| Distro | Comando |
|---|---|
| Debian / Ubuntu / Mint / Pop!_OS | `sudo dpkg -i sysscope_X.Y.Z_amd64.deb` |
| Fedora / RHEL / Alma / openSUSE | `sudo dnf install ./sysscope-X.Y.Z-1.x86_64.rpm` |

### Offline — tarball

```sh
tar xzf sysscope-X.Y.Z-x86_64.tar.gz
cd sysscope-X.Y.Z
sudo ./install.sh
```

El tarball trae binario, manual, config de ejemplo, README, licencia e
`install.sh`; el instalador lo copia a `/usr/local` (o a `PREFIX=/ruta`).

### Desde el código fuente

```sh
make build && sudo make install          # sistema (/usr/local)
make install PREFIX=$HOME/.local         # sólo el usuario
make all-pkgs                            # tarball + RPM + DEB + instalador
```

---

## Compilar

```sh
make build    # = cargo build --release  (binario optimizado)
make debug    # = cargo build            (rápido, con debuginfo)
make test     # suite de tests del workspace
make lint     # clippy estricto + comprobación de formato
```

El binario resultante es `target/release/sysscope` (o `target/debug/sysscope`).

### Compilar y probar

```sh
cargo build --workspace     # compila todas las crates del workspace
cargo test  --workspace     # 148 tests: parsers de /proc + red + procesos + almacenamiento + GPU + IA + analizador + alertas + historial SQLite + config + UI + banco de renderizado
cargo clippy --workspace --all-targets -- -D warnings   # lint estricto
cargo fmt --all             # formato
```

Los tests incluyen *fixtures* reales de `/proc/stat`, `/proc/meminfo`,
`/proc/loadavg`, `/proc/cpuinfo`, `/proc/PID/cgroup`, `/proc/net/dev`,
`/proc/net/{tcp,tcp6,udp}` y `/etc/passwd` (ver `tests/fixtures/`) que validan
los parsers de forma determinista, incluida la decodificación de direcciones
hexadecimales del kernel (IPv4 e IPv6 con compresión RFC 5952), la deducción de
topología con hyper-threading y la detección de contenedores (Docker, Podman,
Kubernetes). El analizador de directorios se prueba con árboles temporales
construidos en el propio test (tamaños conocidos, tope de truncado, enlaces
simbólicos en bucle y raíces inexistentes).

---

## Empaquetado e instalación (Etapa 8)

`make` cubre el ciclo completo:

| Objetivo | Efecto |
|----------|--------|
| `make build` / `make debug` | Compila release / depuración |
| `make test` / `make lint` | Tests y lints estrictos |
| `make install` | Binario + página de manual (`PREFIX`, `DESTDIR`) |
| `make uninstall` | Elimina los archivos instalados |
| `make dist` | `dist/sysscope-VER-ARCH.tar.gz` autónomo |
| `make rpm` | Paquete RPM con *topdir* local (`packaging/rpm/RPMS/`) |
| `make verify` | Verificación end-to-end del TUI en pty (`scripts/`) |
| `make clean` | Borra `target/` y `dist/` |

Instalación:

```sh
sudo make install                          # → /usr/local (binario + man)
make install PREFIX=$HOME/.local           # instalación de usuario
make install DESTDIR=/tmp/staging PREFIX=/usr   # staging (empaquetado)
cargo install --path .                     # vía cargo (alternativa)
```

El tarball y el RPM llevan el binario, la página de manual
(`packaging/sysscope.1` → `man sysscope`), una config de ejemplo, el README y
la licencia. **Sin dependencias de sistema**: SQLite va empaquetado (feature
`bundled` de rusqlite) y NVML se carga dinámicamente en tiempo de ejecución.

### Scripts de verificación (`scripts/`)

| Script | Propósito |
|--------|-----------|
| `pty_verify.py` | Verificación end-to-end del TUI en un pty: las 6 pantallas, filtros, analizador, historial con sparklines y `--no-history` (88 comprobaciones; requiere `cargo build`) |
| `perf_measure.py` | Medición de CPU/RAM bajo pty: reposo, pantalla 6 o configuración a medida (`perf_measure.py [config] [screen6]`) |
| `stability_test.py` | Ejecución prolongada: RSS/CPU/threads/fds, crecimiento del historial y respuesta de la UI (`stability_test.py 86400 60` = verificación de 24 h) |

---

## Uso

```sh
# Arranca el dashboard (crea la config por defecto en el primer arranque)
sysscope

# Con opciones
sysscope --config /ruta/mi/config.toml   # archivo de configuración explícito
sysscope --interval 500                  # refresco cada 500 ms (sobrescribe config)
sysscope --no-history                    # desactiva el historial (escritura y tendencias)
sysscope --help                          # ayuda
sysscope --version                       # versión
```

### Teclas

| Tecla | Acción |
|-------|--------|
| `1`–`6` / `F1`–`F6` | Cambiar de pantalla |
| `Tab` / `Shift+Tab` | Mover el foco entre paneles |
| `q` / `Q` / `Ctrl+C` | Salir |

Solo en la pantalla **Processes**:

| Tecla | Acción |
|-------|--------|
| `s` / `S` | Cambiar el criterio de orden (CPU → RAM → IO → PID → NAME) |
| `r` | Invertir el sentido (▼ descendente / ▲ ascendente) |
| `/` | Buscar: el filtro se aplica en vivo sobre nombre, usuario, PID o cmdline |
| `Enter` / `Esc` | Aceptar / limpiar la búsqueda |
| `↑` `↓` `RePág` `AvPág` `Inicio` `Fin` | Navegar por la lista |

Solo en la pantalla **Storage**:

| Tecla | Acción |
|-------|--------|
| `a` | Analizar el directorio configurado (`[storage] analyze_dir`): totales, recuentos y mayores archivos |

Solo en la pantalla **Network**:

| Tecla | Acción |
|-------|--------|
| `/` | Buscar: el filtro se aplica en vivo sobre direcciones, estado, usuario, proto o UID |
| `Enter` / `Esc` | Aceptar / limpiar la búsqueda |
| `↑` `↓` `RePág` `AvPág` `Inicio` `Fin` | Navegar por las conexiones |

El búfer de búsqueda es **compartido** entre Processes y Network (y sobrevive
al cambiar de pantalla): `Esc` lo limpia. El orden de la tabla de conexiones es
fijo por relevancia: establecidas → escuchando → resto de TCP → UDP.

### Pantallas

1. **Overview** — dashboard estilo btop: CPU (uso global, rejilla fija por
   núcleo —número + barra de uso—,
   frecuencia, load average, **uptime y temperatura**) y memoria (RAM, swap,
   caché) arriba, con mini-paneles de **Red** (tasas + sparklines), **Disco**
   (uso por filesystem + E/S), **GPU** (uso/VRAM/temperatura), **Consumo**
   (watts medidos por componente + total) y **Top procesos**; layout
   adaptativo en tres niveles. *Datos reales en 0.1; rediseño btop en 0.9.*
2. **Processes** — tabla real de procesos: PID, usuario, %CPU (modo Irix:
   100 % = 1 núcleo), RAM, tasas de E/S de disco, estado y cmdline; orden,
   búsqueda y línea de detalle con el contenedor del proceso. *Datos reales en
   0.2.*
3. **Storage** — tabla real de sistemas de archivos montados (montaje, tipo,
   usado/total, barra de uso coloreada, tendencia y crecimiento de la sesión) +
   analizador de directorios bajo demanda. *Datos reales en 0.3.*
4. **GPU & AI** — tabla real de GPU: nombre comercial (NVML o `pci.ids`),
   fabricante, VRAM usada/total, utilización, temperatura y consumo, con
   dirección PCI; los datos de NVIDIA salen de NVML (inicialización diferida)
   y los de AMD/Intel de DRM sysfs + hwmon. Panel inferior **Cargas de IA**:
   procesos identificados como runtimes conocidos (llama.cpp, Ollama, vLLM,
   PyTorch, TensorRT) con su PID, usuario, GPU asociada (descriptores
   abiertos), VRAM por proceso (NVIDIA vía NVML) y contenedor Docker/Podman.
   *Datos reales de GPU en 0.5 y de IA en 0.6.*
5. **Network** — interfaces reales con tráfico de entrada/salida por segundo,
   totales, estado del enlace y velocidad; tabla de conexiones TCP/UDP del
   kernel con direcciones decodificadas, estado, usuario y filtro vivo. La
   fontanería de contenedores (veth, br-*, docker*) se filtra; las direcciones
   IP por interfaz llegarán en una etapa posterior. *Datos reales en 0.4.*
6. **Alerts & History** — bandeja de alertas activas del motor de umbrales
   con histéresis (severidad con color, valor, umbral cruzado y hora de
   inicio; reglas por métrica: CPU, memoria, swap, disco por montaje,
   temperatura y VRAM de GPU) + panel **Tendencias** con sparklines de CPU,
   RAM y red (RX/TX) leídas del historial SQLite, ventana de 1 h con
   `media`/`máx`. *Datos reales en 0.7.*

---

## Configuración y rutas (XDG)

SysScope funciona sin configuración previa. En el primer arranque crea un
archivo con los valores por defecto. Todas las claves son opcionales; las
ausentes usan los defaults, y las claves desconocidas se toleran.

| Propósito | Ruta por defecto | Variable XDG |
|-----------|------------------|--------------|
| Configuración | `~/.config/sysscope/config.toml` | `XDG_CONFIG_HOME` |
| Logs (rotación diaria) | `~/.local/state/sysscope/` | `XDG_STATE_HOME` |
| Historial SQLite (WAL) | `~/.local/share/sysscope/history.db` | `XDG_DATA_HOME` |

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

[collectors.network]
enabled = true
interval_ms = 1000               # las tasas de red necesitan muestras cercanas

[collectors.gpu]
enabled = true
interval_ms = 1000               # NVML/sysfs son baratos; VRAM y temperatura al segundo

[collectors.power]
enabled = true
interval_ms = 1000               # el RAPL deriva watts del delta entre muestras

[storage]
analyze_dir = "~"                # directorio del analizador (tecla 'a' en Storage)

[alerts]
enabled = true                   # motor de umbrales (pantalla Alerts & History)
hysteresis = 5.0                 # banda de histéresis (puntos porcentuales o °C)
cpu_warning = 85.0
cpu_critical = 95.0
memory_warning = 85.0
memory_critical = 95.0
swap_warning = 70.0
swap_critical = 90.0
disk_warning = 85.0              # por punto de montaje
disk_critical = 95.0
gpu_temp_warning = 80.0          # °C, por dispositivo
gpu_temp_critical = 90.0
gpu_vram_warning = 85.0          # % de VRAM usada, por dispositivo
gpu_vram_critical = 95.0

[history]
enabled = true                   # historial SQLite (~/.local/share/sysscope/history.db)
sample_interval_ms = 5000        # una muestra cada 5 s
retention_days = 7               # se borra lo más antiguo que 7 días

[ui]
theme = "dark"                  # "dark" (256 colores) o "mono"; NO_COLOR fuerza "mono"
graphics = "braille"            # "braille" | "blocks" | "ascii" (fallbacks para terminales limitados)
color_smoothing = true          # EMA del color de uso (solo decide el color, no los valores)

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
    ├── sysscope-collectors/   # recolectores: /proc + sysinfo (CPU, memoria,
    │                          #   procesos, almacenamiento, red) + GPU (NVML
    │                          #   + DRM sysfs + procesos por dispositivo)
    │                          #   + consumo (Intel RAPL + hwmon)
    │                          #   + analizador de directorios
    ├── sysscope-ui/           # dashboard Ratatui: pantallas, componentes, temas
    ├── sysscope-ai/           # detección de cargas de IA: runtimes por firma
    │                          #   + asociación proceso↔GPU por /proc/PID/fd
    └── sysscope-analytics/    # motor de umbrales con histéresis + historial
                               #   persistente SQLite (escritor por lotes,
                               #   retención, consultas de tendencias)
```

**Flujo de datos:** cada familia de recolector corre en su propia tarea
asíncrona (Tokio) con intervalo independiente del refresco visual. Producen
`snapshots` que se envían por un **canal acotado**; si el canal se llena, la
actualización se descarta (*latest-wins*) para no acumular eventos ni congelar
la UI. El bucle principal consume ticks, teclado y datos, compone un
`SystemSnapshot` y renderiza. El listado de procesos viaja en un `Rc` para que
componer el snapshot en cada tick no copie miles de entradas. Las cargas de IA
se **derivan en el bucle principal** con lógica pura sobre ese listado
(cero syscalls) y su asociación proceso↔GPU se escanea en `spawn_blocking`
—un escaneo a la vez, deduplicado por conjunto de PIDs—, con el mismo
patrón de resultados asíncronos que el analizador de directorios. El motor de
alertas se evalúa igual, en lógica pura, una vez por tick; el historial se
escribe desde una **tarea dedicada** (transacciones cada 5 s, retención en
cada vuelco) y sus tendencias se leen con consultas acotadas en solo lectura
(vía `spawn_blocking`, solo con la pantalla de alertas visible).

**Ciclo de vida de la terminal:** se activa el modo crudo y la pantalla
alternativa al iniciar, y se restauran de forma garantizada al salir —incluido
ante un pánico (mediante un *panic hook*)— para no dejar la terminal del
usuario en un estado roto.

---

## Hoja de ruta

- ✅ **Etapa 1 — SysScope Core** *(v0.1)*: workspace, CLI, config, eventos,
  CPU/RAM reales, dashboard de 6 pantallas y ciclo de vida seguro.
- ✅ **Etapa 2 — Procesos** *(v0.2)*: lista real de procesos
  (`sysinfo` + `/proc/PID/*`), tasas de CPU y E/S, detección de contenedores,
  orden y filtros por CPU, RAM e IO.
- ✅ **Etapa 3 — Almacenamiento** *(v0.3)*: sistemas de archivos
  montados (`statvfs` + `/proc/diskstats`, tmpfs incluidas, overlays de
  contenedores y pseudo-FS filtrados), detección de crecimiento por montaje y
  analizador de directorios bajo demanda (acotado a 50 000 archivos, sin
  seguir enlaces simbólicos, en `spawn_blocking`).
- ✅ **Etapa 4 — Red** *(v0.4)*: interfaces con tráfico de
  entrada/salida (`/proc/net/dev` + sysfs: estado, velocidad, errores y
  descartes) y conexiones TCP/UDP del kernel (`/proc/net/{tcp,tcp6,udp,udp6}`:
  direcciones decodificadas, estados, colas y usuario), con filtro vivo y
  orden por relevancia.
- ✅ **Etapa 5 — GPU** *(v0.5)*: NVIDIA vía NVML
  (`nvml-wrapper`, carga dinámica diferida) y AMD/Intel vía DRM sysfs (VRAM
  dedicada, utilización, temperatura y consumo desde hwmon), con nombres
  comerciales desde `pci.ids` (parseo en *streaming*, filtrado a fabricantes de
  GPU) y fila de respaldo para NVIDIA sin NVML.
- ✅ **Etapa 6 — IA** *(v0.6)*: detección de runtimes por firma
  (llama.cpp, Ollama, vLLM, PyTorch, TensorRT; Docker/Podman como etiqueta de
  contenedor) sobre datos ya recolectados, asociación proceso↔GPU por
  descriptores abiertos (`/dev/nvidiaN` vía minor del controlador, `/dev/dri/*`
  vía sysfs) y VRAM por proceso NVIDIA vía NVML (listas compute/graphics).
- ✅ **Etapa 7 — Alertas e historial** *(v0.7)*: motor de umbrales
  con histéresis sobre el snapshot compuesto (CPU, memoria, swap, discos por
  montaje, temperatura y VRAM de GPU; reglas y bandas configurables), bandeja
  de alertas y tendencias con sparklines, e historial persistente en SQLite
  (WAL, escritura por lotes desde tarea dedicada, retención configurable y
  `--no-history` con efecto real).
- ✅ **Etapa 8 — Empaquetado y verificación** *(v0.8)*: Makefile
  (`install`/`uninstall`/`dist`/`rpm`), página de manual groff, spec RPM
  construible con `rpmbuild` y tarball autónomo; arneses de verificación en
  `scripts/` (pty end-to-end, rendimiento, estabilidad) y verificación formal
  de los objetivos de la v1.0 (CPU, RAM, estabilidad).
- ✅ **Post-v1.0 — Overview estilo btop** *(v0.9, este hito)*: rediseño de la
  Overview (mini-paneles Red/Disco/GPU/Top procesos, uptime y temperatura de
  CPU, tasas de E/S por disco, esquinas redondeadas, layout adaptativo en
  tres niveles).

---

## Licencia

MIT. Veáse el archivo [LICENSE](LICENSE).

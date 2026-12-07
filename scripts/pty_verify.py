#!/usr/bin/env python3
"""Verificación del TUI de SysScope en un pty (Milestone 0.7 — Etapa 7: Alertas e historial).

Arranca el binario en un pseudo-terminal 120x30, espera a los recolectores,
navega por la pantalla de Procesos (orden s/r, filtro vivo '/'), pasa por la
pantalla de Storage (tabla de filesystems + analizador de directorios con 'a')
y por la pantalla de Network (interfaces con tráfico + conexiones TCP/UDP con
resumen por estado y filtro vivo), GPU & AI, y Alerts & History (bandeja de
alertas + tendencias del historial SQLite). Después arranca una segunda
instancia con `--no-history` para verificar que la bandera desactiva el
historial de forma honesta. Usa un emulador de terminal
mínimo (rejilla de celdas) para comprobar el contenido visible de cada fase sin
confundirse con los diffs de frames de ratatui.

Comprobaciones:
  1. Overview estilo btop con datos reales: topología, MHz, RAM, load, uptime,
     temperatura y mini-paneles Red/Disco/GPU/Top procesos.
  2. Pantalla Processes real: columnas, recuento, ordenación (s/r) y pie contextual.
  3. Filtro vivo: coincidencia por nombre/cmdline y cmdline en la línea de detalle.
  4. Pantalla Storage real: paneles, tabla de filesystems con barra de uso,
     overlays de contenedores filtrados y pie contextual.
  5. Analizador de directorios bajo demanda: estado "Analizando" y resultado
     con totales, recuentos y mayores archivos.
  6. Pantalla Network real: paneles Interfaces/Conexiones, interfaz física con
     estado 'up', resumen TCP/UDP por estado, direcciones decodificadas y
     filtro vivo por estado.
  7. Pantalla GPU & AI real: GPUs NVML/DRM con VRAM/TEMP/POT y cargas de IA
     detectadas (llama.cpp, columna CONT).
  8. Pantalla Alerts & History real: bandeja de alertas con estado, tendencias
     con muestras del historial SQLite (gráficos braille + media/máx) y ventana
     1 h.
  9. `--no-history`: panel de tendencias informa "Historial desactivado".
  10. Salida limpia con código 0 tras 'q' + terminal restaurada (ICANON/ECHO,
     alternate screen abandonado).
  11. Config, logs e historial (history.db) creados en las rutas XDG esperadas.
"""

import codecs
import fcntl
import os
import pty
import re
import select
import signal
import struct
import sys
import termios
import time

BIN = os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "target", "debug", "sysscope")
ROWS, COLS = 30, 120


class Grid:
    """Emulador mínimo de terminal: rejilla visible + cursor + secuencias CSI.

    Máquina de estados: normal → ESC → CSI (o OSC). Un CSI termina en un
    byte final 0x40–0x7E; los bytes de parámetro (0x30–0x3F) e intermedios
    (0x20–0x2F) forman parte de la secuencia.
    """

    def __init__(self, rows, cols):
        self.rows, self.cols = rows, cols
        self.grid = [[" "] * cols for _ in range(rows)]
        self.row = self.col = 0
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.state = "normal"  # normal | esc | csi | osc
        self.seq = bytearray()

    def feed(self, data: bytes):
        pending = bytearray()
        for b in data:
            if self.state == "csi":
                self.seq.append(b)
                if 0x40 <= b <= 0x7E:  # byte final: ejecuta
                    self._csi(bytes(self.seq))
                    self.state = "normal"
                elif not (0x30 <= b <= 0x3F or 0x20 <= b <= 0x2F):
                    self.state = "normal"  # secuencia malformada
                continue
            if self.state == "osc":
                if b == 0x07 or b == 0x1B:  # BEL o ST: termina
                    self.state = "normal"
                continue
            if self.state == "esc":
                if b == 0x5B:  # '[' → CSI
                    self.state = "csi"
                    self.seq = bytearray(b"\x1b[")
                elif b == 0x5D:  # ']' → OSC
                    self.state = "osc"
                else:
                    self.state = "normal"  # p. ej. ESC ( B: se descarta
                continue
            # estado normal
            if b == 0x1B:
                self._flush(pending)
                self.state = "esc"
            elif b < 0x20:
                self._flush(pending)
                if b == 0x0D:
                    self.col = 0
                elif b == 0x0A:
                    self.row = min(self.row + 1, self.rows - 1)
                elif b == 0x08:
                    self.col = max(self.col - 1, 0)
                elif b == 0x09:
                    self.col = min((self.col // 8 + 1) * 8, self.cols - 1)
            else:
                pending.append(b)
        self._flush(pending)

    def _flush(self, pending: bytearray):
        if not pending:
            return
        for ch in self.decoder.decode(bytes(pending)):
            if self.col >= self.cols:
                self.col = self.cols - 1  # clamp: ratatui posiciona explícitamente
            self.grid[self.row][self.col] = ch
            self.col += 1
        pending.clear()

    def _csi(self, seq: bytes):
        body = seq[2:].decode("ascii", "replace")
        if not body:
            return
        final = body[-1]
        nums = [int(p) for p in re.findall(r"\d+", body[:-1])]
        if final in "Hf":  # cursor position
            r = nums[0] - 1 if len(nums) >= 1 and nums[0] > 0 else 0
            c = nums[1] - 1 if len(nums) >= 2 and nums[1] > 0 else 0
            self.row = max(0, min(r, self.rows - 1))
            self.col = max(0, min(c, self.cols - 1))
        elif final == "J":  # erase display
            mode = nums[0] if nums else 0
            if mode == 2:
                self.grid = [[" "] * self.cols for _ in range(self.rows)]
            elif mode == 0:
                for c in range(self.col, self.cols):
                    self.grid[self.row][c] = " "
                for r in range(self.row + 1, self.rows):
                    self.grid[r] = [" "] * self.cols
            elif mode == 1:
                for r in range(0, self.row):
                    self.grid[r] = [" "] * self.cols
                for c in range(0, min(self.col + 1, self.cols)):
                    self.grid[self.row][c] = " "
        elif final == "K":  # erase line
            mode = nums[0] if nums else 0
            if mode == 0:
                for c in range(self.col, self.cols):
                    self.grid[self.row][c] = " "
            elif mode == 1:
                for c in range(0, min(self.col + 1, self.cols)):
                    self.grid[self.row][c] = " "
            else:
                self.grid[self.row] = [" "] * self.cols
        elif final == "A":
            self.row = max(0, self.row - (nums[0] if nums else 1))
        elif final == "B":
            self.row = min(self.rows - 1, self.row + (nums[0] if nums else 1))
        elif final == "C":
            self.col = min(self.cols - 1, self.col + (nums[0] if nums else 1))
        elif final == "D":
            self.col = max(0, self.col - (nums[0] if nums else 1))
        elif final == "d":
            if nums:
                self.row = max(0, min(nums[0] - 1, self.rows - 1))

    def text(self) -> str:
        return "\n".join("".join(row).rstrip() for row in self.grid)


def read_for(fd, seconds):
    data = b""
    end = time.time() + seconds
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.1)
        if r:
            try:
                chunk = os.read(fd, 65536)
            except OSError:
                break
            if not chunk:
                break
            data += chunk
    return data


def main():
    results = []

    def check(name, ok, extra=""):
        results.append(ok)
        print(("OK   " if ok else "FAIL ") + name + ((" — " + extra) if extra else ""))

    pid, fd = pty.fork()
    if pid == 0:
        os.execv(BIN, [BIN])
        os._exit(127)

    # Tamaño de ventana 120x30.
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))

    grid = Grid(ROWS, COLS)
    raw = b""

    def pump(seconds):
        nonlocal raw
        chunk = read_for(fd, seconds)
        raw += chunk
        grid.feed(chunk)

    def send(data, seconds):
        os.write(fd, data)
        pump(seconds)

    # --- Fase 0: arranque y Overview con datos reales -----------------------
    pump(3.0)
    t_overview = grid.text()

    # --- Fase 1: pantalla Processes ------------------------------------------
    send(b"2", 1.5)
    t_proc = grid.text()

    # --- Fase 2: ordenación (s = criterio, r = sentido) ----------------------
    send(b"s", 0.4)
    send(b"r", 0.4)
    t_sort = grid.text()

    # --- Fase 3: filtro vivo "/sysscope" + Enter -----------------------------
    send(b"/", 0.2)
    send(b"sysscope", 0.6)
    t_typing = grid.text()  # prompt de búsqueda con cursor visible
    send(b"\r", 0.8)
    t_filter = grid.text()

    # --- Fase 4: pantalla Storage (Etapa 3) ----------------------------------
    send(b"3", 2.0)
    t_storage = grid.text()

    # --- Fase 5: analizador de directorios bajo demanda ('a') ----------------
    send(b"a", 0.4)
    t_busy = grid.text()
    # El escaneo (tope 50 000 archivos) puede tardar segundos en un home grande:
    # se sondea hasta que aparece el resultado ("N archivos"), con límite.
    t_analyzed = t_busy
    deadline = time.time() + 30
    while time.time() < deadline and "archivos" not in t_analyzed:
        pump(0.5)
        t_analyzed = grid.text()

    # --- Fase 6: pantalla Network (Etapa 4, tecla 5) -------------------------
    # El búfer de filtro es compartido y sobrevive entre pantallas (diseño de
    # la Etapa 2): aquí arrastra "sysscope" de la fase 3, así que se limpia
    # con '/' + Esc para ver las conexiones reales antes de comprobar.
    send(b"5", 1.0)
    send(b"/", 0.2)
    send(b"\x1b", 0.5)
    pump(1.5)
    t_net = grid.text()

    # --- Fase 7: filtro vivo de conexiones "/" + "listen" + Enter ------------
    send(b"/", 0.2)
    send(b"listen", 0.5)
    send(b"\r", 0.8)
    t_net_filter = grid.text()

    # --- Fase 7b: pantalla GPU & AI (Etapa 5+6, tecla 4) ----------------------
    # 3.0 s para dos muestras del recolector GPU (intervalo 1000 ms) y al
    # menos un ciclo de procesos+detección de IA: NVML, DRM sysfs y las
    # cargas detectadas ya habrán rellenado sus snapshots al entrar.
    send(b"4", 3.0)
    t_gpu = grid.text()

    # --- Fase 7c: pantalla Alerts & History (Etapa 7, tecla 6) ----------------
    # 10 s para acumular muestras del historial (intervalo de muestreo 5 s):
    # la primera muestra se graba al arrancar y el escritor vuelca cada 5 s;
    # con la pantalla visible, las tendencias se refrescan en cada tick.
    send(b"6", 10.0)
    t_alerts = grid.text()

    # --- Fase 8: volver a Overview y salir -----------------------------------
    send(b"1", 0.8)
    os.write(fd, b"q")

    status = None
    deadline = time.time() + 5
    while time.time() < deadline and status is None:
        r, _, _ = select.select([fd], [], [], 0.1)
        if r:
            try:
                chunk = os.read(fd, 65536)
                if chunk:
                    raw += chunk
                    grid.feed(chunk)
            except OSError:
                pass  # EIO: el hijo terminó; el waitpid de abajo lo confirma
        wpid, st = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            status = st
        time.sleep(0.05)
    if status is None:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        check("salida tras 'q'", False, "la app no terminó en 5 s")
    else:
        code = os.waitstatus_to_exitcode(status) if status >= 0 else -1
        check("salida tras 'q' con código 0", code == 0, f"exit={code}")

    todo = (
        t_overview
        + t_proc
        + t_sort
        + t_typing
        + t_filter
        + t_storage
        + t_busy
        + t_analyzed
        + t_net
        + t_net_filter
        + t_gpu
        + t_alerts
    ).lower()

    # 1. Overview con datos reales.
    check("encabezado SYSSCOPE", "SYSSCOPE" in t_overview)
    m = re.search(r"\b\d+C/\d+T\b", t_overview)
    check("topología real (xC/yT)", m is not None, m.group(0) if m else "")
    check("frecuencia en MHz", "MHz" in t_overview)
    check("load average", "load" in t_overview)
    check(
        "panel Memoria/RAM con GiB",
        ("Memoria" in t_overview or "RAM" in t_overview) and "GiB" in t_overview,
    )
    check(
        "gauge CPU con %",
        re.search(r"CPU \d+\.\d%", t_overview) is not None,
    )
    check(
        "núcleos fijos: número + barra (NN█…)",
        re.search(r"\b\d{1,3}[█░]", t_overview) is not None,
    )
    check(
        "panel Consumo (raíles medidos + TOTAL)",
        "Consumo" in t_overview and re.search(r"TOTAL\s+\d", t_overview) is not None,
    )
    # En el bench `energy_uj` (RAPL) es solo-root, así que el N/A del CPU
    # explica el motivo. Si se abre la lectura (sudo/udev), actualizar aquí.
    check(
        "Consumo: CPU N/A explica «(root)» sin privilegios",
        re.search(r"CPU\s+N/A \(root\)", t_overview) is not None,
    )
    # --- Overview estilo btop (Milestone 0.9): uptime, temperatura y
    #     mini-paneles Red/Disco/GPU/Top procesos --------------------------
    check(
        "uptime en la línea de CPU",
        re.search(r"\d+d \d+h|\d+h \d+m|\d+m \d+s", t_overview) is not None,
    )
    check(
        "mini-panel Red (tasas + conexiones)",
        "Red" in t_overview
        and "conexiones" in t_overview
        and "↓" in t_overview,
    )
    check("mini-panel Disco", "Disco" in t_overview)
    check(
        "mini-panel GPU (dispositivos o ausencia honesta)",
        "GPU" in t_overview
        and (
            re.search(r"\d+(\.\d+)?[KMG]/\d+(\.\d+)?[KMG]", t_overview)
            or "Sin GPU" in t_overview
        ),
    )
    check(
        "top de procesos con columnas",
        all(h in t_overview for h in ("PID", "NAME", "CPU%", "RAM")),
    )
    # --- Identidad visual 0.10: punto de actividad + gráficos braille ------
    check(
        "punto de actividad en el encabezado (●/○ por tick)",
        ("●" in t_overview) or ("○" in t_overview),
    )
    check(
        "gráficos braille en Overview (CPU/Memoria/Red)",
        any(0x2800 <= ord(c) <= 0x2BFF for c in t_overview),
    )

    # 2. Pantalla Processes real.
    check("panel Procesos", "Procesos" in t_proc)
    check("cabeceras de tabla (PID/USER/CPU%)",
          all(h in t_proc for h in ("PID", "USER", "CPU%")))
    check("columnas E/S y estado (IO R/IO W/ST)",
          all(h in t_proc for h in ("IO R", "IO W", "ST")))
    check("orden inicial CPU descendente", "orden: CPU ▼" in t_proc)
    check("orden tras s+r → RAM ascendente", "orden: RAM ▲" in t_sort)
    m = re.search(r"\d+ procesos", t_proc)
    check("recuento de procesos", m is not None, m.group(0) if m else "")
    check("pie contextual de procesos", "s orden" in t_proc and "/ buscar" in t_proc)
    check(
        "micrográfico por proceso (columna CPU·12s)",
        "CPU·12s" in t_proc,
    )

    # 3. Filtro vivo.
    check("prompt de búsqueda con cursor", "/sysscope█" in t_typing)
    check("filtro aplicado tras Enter", "filtro: /sysscope" in t_filter)
    # El filtro casa al menos la propia instancia; en la máquina puede haber
    # más instancias de sysscope corriendo (el recuento exacto no es
    # determinista), por eso se exige N ≥ 1 y no un valor fijo.
    m = re.search(r"[1-9]\d* de \d+ proceso", t_filter)
    check("recuento filtrado 'N de M'", m is not None, m.group(0) if m else "")
    # La cmdline del primer match depende de qué instancia sysscope esté en
    # ejecución (el banco puede tener una instancia suelta de release con menos
    # RAM que la del propio arnés): lo determinista es que la línea de detalle
    # muestre la cmdline COMPLETA de algún binario sysscope conocido.
    check("detalle muestra la cmdline del binario",
          any(s in t_filter for s in ("debug/sysscope", "release/sysscope",
                                      "target/debug", "target/release")))

    # 4. Pantalla Storage real (Etapa 3).
    check("panel Sistemas de archivos", "Sistemas de archivos" in t_storage)
    check("panel Analizador de directorios", "Analizador de directorios" in t_storage)
    check(
        "treemap de ocupación (Mapa de ocupación)",
        "Mapa de ocupación" in t_storage,
    )
    check("cabeceras de la tabla de filesystems",
          all(h in t_storage for h in ("MONTAJE", "USADO/TOTAL", "USO")))
    check("barra de uso dibujada (█/░)", "█" in t_storage or "░" in t_storage)
    check("fila del montaje raíz '/'", "│/" in t_storage)
    check("pista del analizador con la tecla 'a'",
          "Pulsa 'a' para analizar" in t_storage)
    check("pie contextual de storage", "a analizar" in t_storage)
    check("overlays de contenedores filtrados", "overlay" not in t_storage)
    check("porcentajes de uso presentes", re.search(r"\d+%", t_storage) is not None)

    # 5. Analizador de directorios bajo demanda.
    check("analizador: estado 'Analizando' o resultado ya visible",
          ("Analizando" in t_busy) or ("archivos" in t_busy))
    m = re.search(r"\d+ archivos", t_analyzed)
    check("analizador: resultado con recuento de archivos",
          m is not None, m.group(0) if m else "sin resultado tras 30 s")
    check("analizador: recuento de directorios",
          re.search(r"\d+ dirs", t_analyzed) is not None)
    check("analizador: tamaño total en formato compacto",
          re.search(r"\d+(\.\d+)?[BKMG] · ", t_analyzed) is not None)
    check("analizador: ruta raíz visible en el resultado",
          re.search(r"/\S+", t_analyzed) is not None)

    # 6. Pantalla Network real (Etapa 4).
    check("panel Interfaces", "Interfaces" in t_net)
    check("panel Conexiones", "Conexiones" in t_net)
    check("panel Tráfico (RX/TX)", "Tráfico (RX/TX)" in t_net)
    check(
        "leyenda de tráfico con escala máxima",
        re.search(r"↓ RX .*· máx", t_net) is not None,
    )
    check(
        "cabeceras de interfaces (INTERFAZ/RX/s/TX/s)",
        all(h in t_net for h in ("INTERFAZ", "RX/s", "TX/s")),
    )
    m = re.search(r"\b(lo|eth\d+|enp\w+|wlp\w+|wl\w+)\b", t_net)
    check("interfaz real listada", m is not None, m.group(0) if m else "")
    check("estado de enlace 'up'", re.search(r"\bup\b", t_net) is not None)
    check(
        "cabeceras de conexiones (PROTO/LOCAL/REMOTE)",
        all(h in t_net for h in ("PROTO", "LOCAL", "REMOTE")),
    )
    m = re.search(r"TCP \d+ \(\d+ est, \d+ lis\) · UDP \d+", t_net)
    check("resumen por protocolo/estado", m is not None, m.group(0) if m else "")
    check(
        "estados TCP reales (LISTEN/ESTABLISHED)",
        ("LISTEN" in t_net) or ("ESTABLISHED" in t_net),
    )
    m = re.search(r"(\d{1,3}\.){3}\d{1,3}:\d+", t_net)
    check("direcciones IPv4 decodificadas", m is not None, m.group(0) if m else "")
    check("pie contextual de red", "/ buscar" in t_net)
    check("plumbing de contenedores filtrado", "veth" not in t_net)

    # 7. Filtro vivo de conexiones.
    check("filtro aplicado en conexiones", "filtro: /listen" in t_net_filter)
    m = re.search(r"\d+ de \d+ conexiones", t_net_filter)
    check("recuento filtrado 'N de M conexiones'", m is not None, m.group(0) if m else "")

    # 8. Pantalla GPU & AI real (Etapa 5).
    check("panel GPU", "GPU" in t_gpu)
    check("panel Cargas de IA", "Cargas de IA" in t_gpu)
    check(
        "tarjeta por GPU (título 'GPU n · fabricante')",
        re.search(r"GPU \d+ · ", t_gpu) is not None,
    )
    m = re.search(r"\b\d+ GPUs?\b", t_gpu)
    check("recuento de GPUs", m is not None, m.group(0) if m else "")
    # El banco de pruebas tiene una Tesla P100 (NVML) y una Radeon 540
    # (amdgpu + nombres de pci.ids): ambas deben listar con datos reales.
    check("Tesla P100 detectada vía NVML", "P100" in t_gpu)
    check("Radeon detectada vía DRM sysfs", ("Radeon" in t_gpu) or ("Lexa" in t_gpu))
    check("desglose por fabricante", "NVIDIA" in t_gpu and "AMD" in t_gpu)
    check("temperatura en °C", "°C" in t_gpu)
    check("consumo en W", re.search(r"\d+(\.\d+)?W", t_gpu) is not None)
    check("VRAM usada/total",
          re.search(r"\d+(\.\d+)?[BKMG]/\d+(\.\d+)?[BKMG]", t_gpu) is not None)
    check("dirección PCI visible",
          re.search(r"\b\d{4}:[0-9a-fA-F]{2}:[0-9a-fA-F]{2}\.[0-9a-fA-F]\b", t_gpu) is not None)

    # 8b. Panel «Cargas de IA» real (Etapa 6). El banco de pruebas tiene un
    #     llama-server de verdad corriendo dentro de un contenedor Docker, así
    #     que la detección por firma debe listar una carga con su runtime y su
    #     columna CONT (id de contenedor de 12 hex).
    m = re.search(r"\d+ cargas? de IA", t_gpu)
    check("recuento de cargas de IA", m is not None, m.group(0) if m else "")
    check(
        "cabeceras de la tabla de cargas (RUNTIME/PID/PROCESO)",
        all(h in t_gpu for h in ("RUNTIME", "PID", "PROCESO")),
    )
    check("runtime llama.cpp detectado", "llama.cpp" in t_gpu)
    check("proceso llama-server listado", "llama-server" in t_gpu)
    check("columna CONT presente", "CONT" in t_gpu)

    # 8c. Pantalla Alerts & History real (Etapa 7). La bandeja puede traer 0
    #     alertas o varias (la VRAM de la P100 ronda el 90 % en el banco); lo
    #     determinista es el estado del panel y las tendencias con muestras.
    check("pantalla Alerts & History (título)", "Alerts & History" in t_alerts)
    check("panel Alertas", "Alertas" in t_alerts)
    check("panel Tendencias (última 1 h)", "Tendencias (última 1 h)" in t_alerts)
    m = re.search(r"Sin alertas activas|\d+ activas?\b", t_alerts)
    check("estado de la bandeja de alertas", m is not None, m.group(0) if m else "")
    m = re.search(r"([1-9]\d*) muestras? · ventana 1 h", t_alerts)
    check(
        "tendencias con muestras del historial SQLite",
        m is not None,
        m.group(0) if m else "sin muestras tras 10 s",
    )
    check(
        "filas de tendencia (CPU/RAM/RX/TX)",
        all(h in t_alerts for h in ("CPU", "RAM", "RX", "TX")),
    )
    check(
        "estadísticas media/máx en las tendencias",
        ("media" in t_alerts) and ("máx" in t_alerts),
    )
    check(
        "gráficos de tendencia dibujados (braille o bloques)",
        any(0x2800 <= ord(c) <= 0x2BFF for c in t_alerts)
        or any(c in t_alerts for c in "▁▂▃▄▅▆▇█"),
    )
    # Banner crítico condicional (0.10): si la bandeja tiene alguna alerta
    # crítica, la Overview debe llevar siempre visible el banner ⚠ CRÍTICO.
    m_crit = re.search(r"(\d+) crítica", t_alerts)
    n_crit = int(m_crit.group(1)) if m_crit else 0
    check(
        "banner ⚠ CRÍTICO en Overview si hay alerta crítica",
        ("⚠ CRÍTICO" in t_overview) if n_crit >= 1 else True,
        f"críticas={n_crit}",
    )

    # 9. Placeholders honestos: eliminados los de etapas cerradas (las etapas
    #    2-7 ya son reales: no queda ningún «en desarrollo» ni «etapa N»).
    check("ya no aparece el placeholder 'Etapa 2'", "etapa 2" not in todo)
    check("ya no aparece el placeholder 'Etapa 3'", "etapa 3" not in todo)
    check("ya no aparece el placeholder 'Etapa 4'", "etapa 4" not in todo)
    check("ya no aparece el placeholder 'Etapa 5'", "etapa 5" not in todo)
    check("ya no aparece el placeholder 'Etapa 6'", "etapa 6" not in todo)
    check("ya no aparece el placeholder 'Etapa 7'", "etapa 7" not in todo)
    check("no queda 'en desarrollo' en GPU & AI",
          ("en desarrollo" not in t_gpu.lower()) and ("etapa 6" not in t_gpu.lower()))
    check("no queda 'en desarrollo' en Alerts & History",
          "en desarrollo" not in t_alerts.lower())

    # 10. Restauración de la terminal.
    check("alternate screen abandonado al salir", b"\x1b[?1049l" in raw)
    try:
        attrs = termios.tcgetattr(fd)
        flags = attrs[3]
        check(
            "terminal restaurada (ICANON+ECHO)",
            bool(flags & termios.ICANON) and bool(flags & termios.ECHO),
        )
    except OSError as e:
        check("terminal restaurada (ICANON+ECHO)", False, str(e))
    os.close(fd)

    # --- Fase 10: segunda instancia con --no-history (Etapa 7) ----------------
    # La bandera debe desactivar escritor y lecturas: el panel de tendencias
    # informa "Historial desactivado" desde el primer frame (estado honesto,
    # no «esperando datos»).
    pid2, fd2 = pty.fork()
    if pid2 == 0:
        os.execv(BIN, [BIN, "--no-history"])
        os._exit(127)
    fcntl.ioctl(fd2, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))
    grid2 = Grid(ROWS, COLS)
    raw2 = b""

    def pump2(seconds):
        nonlocal raw2
        chunk = read_for(fd2, seconds)
        raw2 += chunk
        grid2.feed(chunk)

    pump2(2.5)
    os.write(fd2, b"6")
    pump2(1.5)
    t_nohist = grid2.text()
    os.write(fd2, b"q")
    status2 = None
    deadline = time.time() + 5
    while time.time() < deadline and status2 is None:
        r, _, _ = select.select([fd2], [], [], 0.1)
        if r:
            try:
                chunk = os.read(fd2, 65536)
                if chunk:
                    raw2 += chunk
                    grid2.feed(chunk)
            except OSError:
                pass  # EIO: el hijo terminó; el waitpid de abajo lo confirma
        wpid, st = os.waitpid(pid2, os.WNOHANG)
        if wpid == pid2:
            status2 = st
        time.sleep(0.05)
    if status2 is None:
        os.kill(pid2, signal.SIGKILL)
        os.waitpid(pid2, 0)
        check("--no-history: salida tras 'q'", False, "la app no terminó en 5 s")
    else:
        code = os.waitstatus_to_exitcode(status2) if status2 >= 0 else -1
        check("--no-history: salida con código 0", code == 0, f"exit={code}")
    check("--no-history: panel informa «Historial desactivado»",
          "Historial desactivado" in t_nohist)
    check("--no-history: bandeja de alertas visible", "Alertas" in t_nohist)
    check("--no-history: alternate screen abandonado", b"\x1b[?1049l" in raw2)
    os.close(fd2)

    # 11. Config + logs + historial en rutas XDG.
    home = os.path.expanduser("~")
    cfg = os.environ.get("XDG_CONFIG_HOME", os.path.join(home, ".config"))
    state = os.environ.get("XDG_STATE_HOME", os.path.join(home, ".local", "state"))
    cfg_path = os.path.join(cfg, "sysscope", "config.toml")
    state_dir = os.path.join(state, "sysscope")
    check("config creada en primer arranque", os.path.isfile(cfg_path), cfg_path)
    check("directorio de logs creado", os.path.isdir(state_dir), state_dir)
    log_files = [f for f in os.listdir(state_dir)] if os.path.isdir(state_dir) else []
    check(
        "archivo de log escrito",
        any(f.startswith("sysscope.log") for f in log_files),
        ", ".join(log_files[:3]),
    )
    # Historial persistente (Etapa 7): la base SQLite vive en el directorio de
    # datos XDG y la crea el escritor al arrancar.
    data = os.environ.get("XDG_DATA_HOME", os.path.join(home, ".local", "share"))
    db_path = os.path.join(data, "sysscope", "history.db")
    check("historial SQLite creado", os.path.isfile(db_path), db_path)

    failed = results.count(False)
    print(f"\n{len(results) - failed}/{len(results)} comprobaciones OK")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

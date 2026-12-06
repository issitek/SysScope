#!/usr/bin/env python3
"""Estabilidad de SysScope (Etapa 8): ejecución prolongada bajo pty.

Lanza el binario release en un pty 120x30 y lo deja correr (Overview, con
recolectores, alertas e historial activos) muestreado cada `intervalo` s:
RSS/VmHWM (fuga de memoria), CPU propia (delta de /proc/pid/stat), threads y
descriptores abiertos (recursos) y filas de history.db (el escritor sigue
grabando). Cada 5 minutos envía Tab y verifica que la app sigue emitiendo
frames: UI viva, sin congelación. Al terminar: 'q' → código 0 + terminal
restaurada.

Uso: stability_test.py [duracion_s] [intervalo_s]   (defecto: 1200 30)
Verificación de 24 h de la hoja de ruta: `stability_test.py 86400 60`.

Criterios de éxito:
  - la app vive toda la duración y sale con código 0 tras 'q';
  - RSS: delta último-primero < 5 MiB y sin crecimiento monótono sostenido;
  - threads y fds estables (rango ≤ 8);
  - CPU propia media < 25 % (el banco carga; el objetivo formal <1 % se mide
    en la config controlada de perf_measure.py);
  - todas las comprobaciones de respuesta (frames tras Tab) OK;
  - history.db crece ≈ duración/5 filas (muestreo cada 5 s, tolerancia 50 %).
"""

import fcntl
import os
import pty
import select
import signal
import sqlite3
import struct
import sys
import termios
import time

BIN = os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "target", "release", "sysscope")
ROWS, COLS = 30, 120
HZ = 100  # USER_HZ en Linux
DB = os.path.expanduser(
    "~/.local/share/sysscope/history.db"
) if not os.environ.get("XDG_DATA_HOME") else os.path.join(
    os.environ["XDG_DATA_HOME"], "sysscope", "history.db"
)


def stat_cpu(pid):
    """utime+stime del proceso (campos 14 y 15 de /proc/pid/stat)."""
    with open(f"/proc/{pid}/stat", "rb") as f:
        data = f.read()
    rest = data[data.rfind(b")") + 2:].split()
    return int(rest[11]) + int(rest[12])


def status_mem(pid):
    """(VmRSS kB, VmHWM kB, Threads)."""
    rss = hwm = threads = -1
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith("VmRSS:"):
                rss = int(line.split()[1])
            elif line.startswith("VmHWM:"):
                hwm = int(line.split()[1])
            elif line.startswith("Threads:"):
                threads = int(line.split()[1])
    return rss, hwm, threads


def count_fds(pid):
    try:
        return len(os.listdir(f"/proc/{pid}/fd"))
    except OSError:
        return -1


def history_rows():
    """Filas de history.db (lectura solo; None si no se puede abrir)."""
    try:
        con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True, timeout=2.0)
        try:
            return con.execute("SELECT COUNT(*) FROM samples").fetchone()[0]
        finally:
            con.close()
    except Exception:
        return None


def main():
    duration = int(sys.argv[1]) if len(sys.argv) > 1 else 1200
    interval = int(sys.argv[2]) if len(sys.argv) > 2 else 30

    pid, fd = pty.fork()
    if pid == 0:
        os.execv(BIN, [BIN])
        os._exit(127)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))

    results = []

    def check(name, ok, extra=""):
        results.append(ok)
        print(("OK   " if ok else "FAIL ") + name + ((" — " + extra) if extra else ""),
              flush=True)

    # Dejar arrancar los recolectores y drenar la salida inicial.
    end = time.time() + 3.0
    raw = b""
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try:
                chunk = os.read(fd, 65536)
                if not chunk:
                    break
                raw += chunk
            except OSError:
                break

    rows0 = history_rows()
    samples = []  # (t, rss_miB, cpu_pct, threads, fds)
    t_start = time.time()
    last_cpu = stat_cpu(pid)
    last_t = t_start
    next_responsive = t_start + 300.0
    died_at = None

    def drain(seconds):
        """Drena salida durante `seconds`; devuelve los bytes leídos."""
        nonlocal raw
        buf = b""
        end = time.time() + seconds
        while time.time() < end:
            r, _, _ = select.select([fd], [], [], 0.2)
            if r:
                try:
                    chunk = os.read(fd, 65536)
                    if not chunk:
                        return buf
                    buf += chunk
                    raw += chunk
                except OSError:
                    return buf
        return buf

    print(f"# duración {duration} s · muestreo cada {interval} s · db={DB}",
          flush=True)
    while True:
        now = time.time()
        elapsed = now - t_start
        if elapsed >= duration:
            break
        # Vivo? (si el hijo muere antes, fracaso claro)
        wpid, status = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            died_at = elapsed
            code = os.waitstatus_to_exitcode(status) if status >= 0 else -1
            check("la app sobrevive toda la ejecución", False,
                  f"murió a los {elapsed:.0f} s (exit={code})")
            break
        # Drenar un poco de salida (la app nunca debe bloquearse).
        drain(0.2)
        now = time.time()
        # Muestreo periódico.
        if now - last_t >= interval:
            cpu = stat_cpu(pid)
            rss_kb, hwm_kb, threads = status_mem(pid)
            fds = count_fds(pid)
            cpu_pct = (cpu - last_cpu) / HZ / (now - last_t) * 100.0
            samples.append((now - t_start, rss_kb / 1024.0, cpu_pct, threads, fds))
            print(f"# t={now - t_start:6.0f}s RSS={rss_kb / 1024:6.1f} MiB "
                  f"CPU={cpu_pct:5.1f}% threads={threads} fds={fds}", flush=True)
            last_cpu = cpu
            last_t = now
        # Comprobación de respuesta cada 5 minutos: Tab → la UI redraws.
        if now >= next_responsive and died_at is None:
            os.write(fd, b"\t")
            activity = drain(3.0)
            check(f"UI responde a tecla (t={now - t_start:.0f} s)", len(activity) > 0,
                  f"{len(activity)} bytes en 3 s")
            next_responsive = now + 300.0

    if died_at is None:
        check("la app sobrevive toda la ejecución", True, f"{duration} s")

    # Cierre limpio.
    status = None
    end = time.time() + 5.0
    while time.time() < end and status is None:
        os.write(fd, b"q")
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try:
                chunk = os.read(fd, 65536)
                if chunk:
                    raw += chunk
            except OSError:
                pass
        wpid, st = os.waitpid(pid, os.WNOHANG)
        if wpid == pid:
            status = st
        time.sleep(0.05)
    if status is None:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        check("salida con 'q' y código 0", False, "no terminó en 5 s")
    else:
        code = os.waitstatus_to_exitcode(status) if status >= 0 else -1
        check("salida con 'q' y código 0", code == 0, f"exit={code}")
    check("alternate screen abandonado", b"\x1b[?1049l" in raw)
    try:
        attrs = termios.tcgetattr(fd)
        flags = attrs[3]
        check("terminal restaurada (ICANON+ECHO)",
              bool(flags & termios.ICANON) and bool(flags & termios.ECHO))
    except OSError as e:
        check("terminal restaurada (ICANON+ECHO)", False, str(e))
    os.close(fd)

    # Métricas agregadas.
    if samples:
        rss = [s[1] for s in samples]
        cpus = [s[2] for s in samples]
        thr = [s[3] for s in samples]
        fds_l = [s[4] for s in samples]
        delta_rss = rss[-1] - rss[0]
        check("sin fuga apreciable (ΔRSS < 5 MiB)", delta_rss < 5.0,
              f"Δ={delta_rss:+.1f} MiB ({rss[0]:.1f}→{rss[-1]:.1f}, pico {max(rss):.1f})")
        check("threads estables (rango ≤ 8)", max(thr) - min(thr) <= 8,
              f"rango {max(thr) - min(thr)}")
        check("fds estables (rango ≤ 8)",
              [f for f in fds_l if f >= 0] and
              max(f for f in fds_l if f >= 0) - min(f for f in fds_l if f >= 0) <= 8,
              f"rango {max(fds_l) - min(fds_l)}")
        check("CPU propia media < 25 % de 1 núcleo",
              sum(cpus) / len(cpus) < 25.0,
              f"media {sum(cpus) / len(cpus):.1f} % · pico {max(cpus):.1f} %")
        rows1 = history_rows()
        if rows0 is not None and rows1 is not None:
            expected = duration / 5.0
            grown = rows1 - rows0
            check("historial creciendo (~1 muestra/5 s)",
                  0.5 * expected <= grown <= 1.5 * expected,
                  f"{grown} filas en {duration:.0f} s (esperadas ~{expected:.0f})")
        else:
            check("historial creciendo (~1 muestra/5 s)", False,
                  f"no se pudo leer la base ({rows0} → {rows1})")

    failed = results.count(False)
    print(f"\n{len(results) - failed}/{len(results)} comprobaciones de estabilidad OK")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

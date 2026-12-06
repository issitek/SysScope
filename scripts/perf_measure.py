#!/usr/bin/env python3
"""Medición de rendimiento de SysScope (release): CPU y RAM pico en reposo.

Lanza el binario en un pty 120x30, lo deja correr en la pantalla de Overview
(con los recolectores activos) y mide:
  - CPU: utime+stime de /proc/<pid>/stat entre dos instantes (fracción de
    1 núcleo).
  - RAM: VmHWM (pico residente) y VmRSS de /proc/<pid>/status.
"""
import os, pty, fcntl, struct, termios, sys, time

BIN = os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "target", "release", "sysscope")
ROWS, COLS = 30, 120
HZ = 100  # USER_HZ en Linux

def stat_cpu(pid):
    with open(f"/proc/{pid}/stat", "rb") as f:
        data = f.read()
    # comm puede contener espacios: se busca el último ')'.
    rest = data[data.rfind(b")") + 2:].split()
    utime, stime = int(rest[11]), int(rest[12])  # campos 14 y 15 (0-based 11,12 tras state)
    return utime + stime

def status_mem(pid):
    out = {}
    with open(f"/proc/{pid}/status") as f:
        for line in f:
            if line.startswith(("VmHWM", "VmRSS")):
                out[line.split(":")[0]] = int(line.split()[1])  # kB
    return out

def main():
    # Argumento opcional: ruta de configuración (se pasa con --config al binario).
    # Segundo argumento opcional: "screen6" mide con la pantalla de Alertas &
    # History visible (consultas de tendencias cada segundo + render).
    args = sys.argv[1:]
    extra_args = []
    if args and not args[0].startswith("screen"):
        extra_args = ["--config", args[0]]
    screen6 = "screen6" in args

    pid, fd = pty.fork()
    if pid == 0:
        os.execv(BIN, [BIN] + extra_args)
        os._exit(127)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0))

    # Drenar la salida para que el hijo nunca se bloquee.
    stop = time.time() + 25
    while time.time() < stop:
        import select
        r, _, _ = select.select([fd], [], [], 0.2)
        if r:
            try:
                if not os.read(fd, 65536):
                    break
            except OSError:
                break

    if screen6:
        os.write(fd, b"6")
        time.sleep(2.0)  # dejar que se asienten tendencias y sparklines

    # Medición en dos ventanas de 5 s.
    t0 = time.time()
    c0 = stat_cpu(pid)
    time.sleep(5)
    c1 = stat_cpu(pid)
    t1 = time.time()
    wall = t1 - t0
    cpu_pct = (c1 - c0) / HZ / wall * 100.0

    mem = status_mem(pid)
    os.write(fd, b"q")
    time.sleep(0.5)
    try:
        os.kill(pid, 9)
    except ProcessLookupError:
        pass
    try:
        os.waitpid(pid, 0)
    except ChildProcessError:
        pass
    os.close(fd)

    nproc = sum(1 for e in os.listdir("/proc") if e.isdigit())
    label = "pantalla 6 (Alertas & History)" if screen6 else "reposo (Overview)"
    print(f"procesos en el sistema: {nproc}")
    print(f"CPU sysscope (release, {label}): {cpu_pct:.2f} % de 1 núcleo "
          f"({(c1 - c0) / HZ:.2f} s de CPU en {wall:.1f} s de parede)")
    print(f"RAM pico (VmHWM): {mem.get('VmHWM', 0) / 1024:.1f} MiB · "
          f"RSS actual: {mem.get('VmRSS', 0) / 1024:.1f} MiB")
    ok_cpu = cpu_pct < 1.0
    ok_ram = mem.get("VmHWM", 1 << 30) < 40 * 1024
    print(f"objetivo CPU <1%: {'OK' if ok_cpu else 'NO'} · "
          f"objetivo RAM <40 MiB: {'OK' if ok_ram else 'NO'}")
    sys.exit(0 if (ok_cpu and ok_ram) else 1)

if __name__ == "__main__":
    main()

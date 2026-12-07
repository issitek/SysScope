#!/bin/sh
# SysScope — build baseline para compatibilidad amplia de distros (glibc 2.35).
#
# Compila el binario release dentro de un container ubuntu:22.04 (podman o
# docker): el resultado solo exige glibc >= 2.35 y corre en Ubuntu 22.04+,
# Debian 12+, Fedora 36+, Arch, openSUSE… sea cual sea la distro anfitriona.
#
# La imagen con toolchain (packaging/Dockerfile.compat) se construye una vez
# y queda cacheada; la cache de cargo persiste en target/compat-cache, así
# que los builds siguientes son incrementales y sin descargar nada.
#
# Salida: target/release-compat/sysscope, verificada con objdump (símbolo
# GLIBC máximo <= 2.35) y con una prueba de humo dentro del mismo container.
set -eu

REPO=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$REPO"

if [ -n "${CONTAINER:-}" ]; then
    :
elif command -v podman >/dev/null 2>&1; then
    CONTAINER=podman
else
    CONTAINER=docker
fi
command -v "$CONTAINER" >/dev/null 2>&1 || {
    echo "build-compat: se necesita podman o docker (o CONTAINER=…)" >&2
    exit 1
}

IMAGE=${COMPAT_IMAGE:-sysscope-compat:latest}
if ! "$CONTAINER" image inspect "$IMAGE" >/dev/null 2>&1; then
    echo "build-compat: construyendo imagen $IMAGE (solo la primera vez)…"
    "$CONTAINER" build -t "$IMAGE" -f packaging/Dockerfile.compat .
fi

CACHE=target/compat-cache
OUT=target/release-compat
mkdir -p "$CACHE" "$OUT"

"$CONTAINER" run --rm \
    -v "$REPO:/workspace:ro,Z" \
    -v "$REPO/$CACHE:/cache:rw,Z" \
    -e CARGO_HOME=/cache/cargo \
    -e CARGO_TARGET_DIR=/cache/target \
    -w /workspace \
    "$IMAGE" \
    cargo build --release --locked

cp "$CACHE/target/release/sysscope" "$OUT/sysscope"

# Verificación 1: el símbolo GLIBC máximo debe ser <= 2.35.
MAX_GLIBC=$(objdump -T "$OUT/sysscope" \
    | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)*' \
    | sed 's/^GLIBC_//' \
    | sort -V | tail -1)
[ -n "$MAX_GLIBC" ] || { echo "build-compat: sin símbolos GLIBC" >&2; exit 1; }
NEWEST=$(printf '%s\n2.35\n' "$MAX_GLIBC" | sort -V | tail -1)
if [ "$NEWEST" != "2.35" ]; then
    echo "build-compat: FALLA — símbolo GLIBC máximo $MAX_GLIBC (> 2.35)" >&2
    exit 1
fi
echo "build-compat: GLIBC máximo $MAX_GLIBC ✓"

# Verificación 2 (humo): el binario arranca dentro de la distro baseline.
"$CONTAINER" run --rm -v "$REPO/$OUT:/b:ro,Z" "$IMAGE" /b/sysscope --version

echo "build-compat: → $OUT/sysscope"

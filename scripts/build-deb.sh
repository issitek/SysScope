#!/bin/sh
# SysScope — paquete DEB (amd64).
#
# Monta el árbol (binario + manual + documentación + control) y lo construye
# con dpkg-deb. Usa dpkg-deb del host si existe; si no, lo ejecuta dentro de
# un container debian:bookworm (podman/docker), de modo que el DEB puede
# construirse incluso en distros sin dpkg (como Fedora).
#
# NVML no va en Depends: libnvidia-ml.so se carga con dlopen en tiempo de
# ejecución solo si el host tiene drivers NVIDIA (ausente → N/A honesto).
#
# Uso: scripts/build-deb.sh <versión> <ruta-del-binario>
set -eu

REPO=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$REPO"

VERSION=${1:?uso: build-deb.sh <versión> <binario>}
BIN=${2:?uso: build-deb.sh <versión> <binario>}
[ -f "$BIN" ] || { echo "build-deb: binario no encontrado: $BIN" >&2; exit 1; }

PKG=sysscope_${VERSION}_amd64
STAGE=target/deb-stage/$PKG
rm -rf target/deb-stage
mkdir -p "$STAGE/DEBIAN" \
    "$STAGE/usr/bin" \
    "$STAGE/usr/share/man/man1" \
    "$STAGE/usr/share/doc/sysscope"

install -m 755 "$BIN" "$STAGE/usr/bin/sysscope"
gzip -9nc packaging/sysscope.1 > "$STAGE/usr/share/man/man1/sysscope.1.gz"
cp LICENSE "$STAGE/usr/share/doc/sysscope/copyright"
cp config/default.toml "$STAGE/usr/share/doc/sysscope/config.example.toml"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: sysscope
Version: $VERSION
Architecture: amd64
Maintainer: SysScope Dev <dev@sysscope.local>
Section: utils
Priority: optional
Depends: libc6 (>= 2.35)
Homepage: https://github.com/issitek/SysScope
Description: monitor de infraestructura Linux avanzado para la terminal
 SysScope es un TUI de solo lectura que monitorea CPU, memoria, procesos,
 almacenamiento, red, GPU (NVIDIA NVML / AMD) y consumo eléctrico (Intel
 RAPL), con alertas, historial persistente y tendencias. Datos reales o
 N/A honesto — nunca cifras inventadas.
EOF

mkdir -p dist
OUT=dist/$PKG.deb
if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --build --root-owner-group "$STAGE" "$OUT"
else
    if [ -n "${CONTAINER:-}" ]; then
        :
    elif command -v podman >/dev/null 2>&1; then
        CONTAINER=podman
    else
        CONTAINER=docker
    fi
    command -v "$CONTAINER" >/dev/null 2>&1 || {
        echo "build-deb: se necesita dpkg-deb, podman o docker" >&2
        exit 1
    }
    # SELinux (Fedora): la etiqueta Z relablela el volumen para el container.
    "$CONTAINER" run --rm -v "$REPO:/workspace:rw,Z" debian:bookworm \
        dpkg-deb --build --root-owner-group "/workspace/$STAGE" "/workspace/$OUT"
fi
echo "build-deb: → $OUT"

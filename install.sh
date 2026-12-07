#!/bin/sh
# SysScope — instalador universal (x86_64, cualquier distro).
#
# Usos:
#   sudo ./install.sh                     desde el tarball o un directorio
#                                         con artefactos (.deb/.rpm/binario)
#   curl -fsSL <url>/install.sh | sh      descarga el último release de
#                                         GitHub, verifica SHA-256 e instala
#
# Estrategia: paquete nativo si hay (dpkg/rpm → mejor integración: deps,
# manual, docs); si no, fallback sin paquete: binario + manual a /usr/local
# (la misma lógica que `make install`). Se auto-evala con sudo comando a
# comando, así funciona igual pipado por curl que ejecutado a mano.
#
# Variables opcionales:
#   SYSSCOPE_VERSION=X.Y.Z   instala una versión concreta (por defecto,
#                            la del último release)
#   SYSSCOPE_REPO=dueño/repo slug alternativo (por defecto issitek/SysScope)
#   PREFIX=/ruta             solo afecta al fallback (/usr/local por defecto)
set -eu

REPO_SLUG=${SYSSCOPE_REPO:-issitek/SysScope}
PREFIX=${PREFIX:-/usr/local}
BINDIR=$PREFIX/bin
MANDIR=$PREFIX/share/man

msg() { printf '==> %s\n' "$*"; }
fail() { printf 'sysscope install: %s\n' "$*" >&2; exit 1; }

# Privilegios por comando (funciona pipado por curl, donde no hay $0 real
# para re-ejecutar con sudo).
SUDO=""
if [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then
        SUDO=sudo
    else
        fail "se necesita root o sudo"
    fi
fi

# ---------------------------------------------------------------------------
# Instaladores
# ---------------------------------------------------------------------------

# native_install <dir>: paquete nativo si existe en <dir> y hay gestor.
native_install() {
    if command -v dpkg >/dev/null 2>&1; then
        for f in "$1"/sysscope_*_amd64.deb; do
            [ -f "$f" ] || continue
            msg "instalando nativo: $(basename "$f")"
            $SUDO dpkg -i "$f"
            done_msg
            return 0
        done
    fi
    if command -v rpm >/dev/null 2>&1; then
        for f in "$1"/sysscope-*.x86_64.rpm; do
            [ -f "$f" ] || continue
            msg "instalando nativo: $(basename "$f")"
            $SUDO rpm -Uvh "$f"
            done_msg
            return 0
        done
    fi
    return 1
}

# fallback_install <dir>: binario + manual a PREFIX (tarball sin gestor
# nativo, o máquina sin dpkg/rpm).
fallback_install() {
    bin=$(find "$1" -maxdepth 2 -type f -name sysscope 2>/dev/null | head -1)
    [ -n "$bin" ] || fail "no se encontró el binario 'sysscope' en $1"
    msg "instalando $bin → $BINDIR/sysscope"
    $SUDO install -Dm755 "$bin" "$BINDIR/sysscope"
    man=$(find "$1" -maxdepth 3 -type f \( -name 'sysscope.1' -o -name 'sysscope.1.gz' \) 2>/dev/null | head -1)
    if [ -n "$man" ]; then
        case $man in
            *.gz) $SUDO install -Dm644 "$man" "$MANDIR/man1/sysscope.1.gz" ;;
            *)    $SUDO install -Dm644 "$man" "$MANDIR/man1/sysscope.1" ;;
        esac
    fi
    done_msg
}

done_msg() {
    sysscope_bin=$(command -v sysscope 2>/dev/null || echo "$BINDIR/sysscope")
    msg "listo: $sysscope_bin"
    if sysscope_ver=$("$sysscope_bin" --version 2>/dev/null); then
        msg "$sysscope_ver"
    else
        msg "ADVERTENCIA: el binario no pudo ejecutarse."
        msg "SysScope necesita glibc >= 2.35 (Ubuntu 22.04+, Debian 12+, Fedora 36+…"
        msg "en Alpine/musl: «apk add glibc»; en distros antiguas, actualiza glibc)."
    fi
    msg "ejecuta: sysscope"
}

# ---------------------------------------------------------------------------
# Modo remoto: último release de GitHub con verificación de checksum
# ---------------------------------------------------------------------------

remote_install() {
    arch=$(uname -m)
    [ "$arch" = "x86_64" ] || fail "los binarios precompilados son para x86_64 (esta máquina es $arch)"

    command -v curl >/dev/null 2>&1 && DL=curl || DL=""
    [ -n "$DL" ] || { command -v wget >/dev/null 2>&1 && DL=wget || DL=""; }
    [ -n "$DL" ] || fail "se necesita curl o wget para descargar"

    fetch() {
        if [ "$DL" = curl ]; then
            curl -fsSL --max-time 180 -o "$2" "$1"
        else
            wget -qO "$2" --timeout=180 "$1"
        fi
    }

    if [ -n "${SYSSCOPE_VERSION:-}" ]; then
        tag="v${SYSSCOPE_VERSION#v}"
    else
        msg "consultando el último release de $REPO_SLUG…"
        api="https://api.github.com/repos/$REPO_SLUG/releases/latest"
        if [ "$DL" = curl ]; then
            tag=$(curl -fsSL --max-time 20 "$api" | tr ',' '\n' | grep -m1 '"tag_name"' | cut -d'"' -f4)
        else
            tag=$(wget -qO- --timeout=20 "$api" | tr ',' '\n' | grep -m1 '"tag_name"' | cut -d'"' -f4)
        fi
    fi
    [ -n "$tag" ] || fail "no se pudo determinar la última versión (¿conexión? ¿repo público? prueba SYSSCOPE_VERSION=X.Y.Z)"
    ver=${tag#v}
    base="https://github.com/$REPO_SLUG/releases/download/$tag"
    msg "versión $ver"

    tmp=$(mktemp -d) || fail "no se pudo crear directorio temporal"
    # shellcheck disable=SC2064
    trap "rm -rf '$tmp'" EXIT INT TERM

    # 1) paquete nativo si la distro tiene gestor (mejor integración).
    asset=""
    if command -v dpkg >/dev/null 2>&1; then
        asset="sysscope_${ver}_amd64.deb"
    elif command -v rpm >/dev/null 2>&1; then
        asset="sysscope-${ver}-1.x86_64.rpm"
    fi
    if [ -n "$asset" ] && fetch "$base/$asset" "$tmp/$asset" 2>/dev/null; then
        msg "descargado $asset"
        native_install "$tmp"
        return 0
    fi

    # 2) fallback: tarball verificado con SHA-256.
    tarball="sysscope-${ver}-x86_64.tar.gz"
    fetch "$base/$tarball" "$tmp/$tarball" || fail "no se pudo descargar $base/$tarball"
    fetch "$base/sha256sums.txt" "$tmp/sha256sums.txt" 2>/dev/null || true
    if [ -f "$tmp/sha256sums.txt" ]; then
        expected=$(awk -v f="$tarball" '$2 == f {print $1}' "$tmp/sha256sums.txt")
        if [ -n "$expected" ]; then
            if command -v sha256sum >/dev/null 2>&1; then
                actual=$(sha256sum "$tmp/$tarball" | awk '{print $1}')
            elif command -v shasum >/dev/null 2>&1; then
                actual=$(shasum -a 256 "$tmp/$tarball" | awk '{print $1}')
            elif command -v openssl >/dev/null 2>&1; then
                actual=$(openssl dgst -sha256 "$tmp/$tarball" | awk '{print $NF}')
            else
                fail "sin herramienta sha256 (sha256sum/shasum/openssl) para verificar la descarga"
            fi
            [ "$expected" = "$actual" ] || fail "SHA-256 no coincide para $tarball (descarga corrupta o manipulada)"
            msg "SHA-256 verificado"
        fi
    fi
    tar -xzf "$tmp/$tarball" -C "$tmp" || fail "no se pudo extraer $tarball"
    fallback_install "$tmp"
}

# ---------------------------------------------------------------------------
# Punto de entrada: artefactos locales primero; si no, descarga.
# ---------------------------------------------------------------------------

dir=$(CDPATH= cd -- "$(dirname -- "$0")" 2>/dev/null && pwd) || dir=.

if native_install "$dir"; then
    exit 0
fi
if [ -n "$(find "$dir" -maxdepth 2 -type f -name sysscope 2>/dev/null | head -1)" ]; then
    fallback_install "$dir"
    exit 0
fi

remote_install

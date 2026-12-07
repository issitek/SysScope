# SysScope — tareas de desarrollo y empaquetado (Etapa 8).
#
#   make build        compila el binario release (target/release/sysscope)
#   make debug        compila en modo depuración
#   make test         suite de tests del workspace
#   make lint         clippy estricto + comprobación de formato
#   make install      instala binario y página de manual (PREFIX, DESTDIR)
#   make uninstall    elimina los archivos instalados
#   make build-compat binario baseline glibc 2.35 (container ubuntu:22.04)
#   make dist         tarball con binario baseline, manual, config, README,
#                     licencia e install.sh (COMPAT_BIN lo sobrescribe)
#   make rpm          paquete RPM (requiere rpmbuild; construye vía make dist)
#   make deb          paquete DEB amd64 (dpkg-deb local o container debian)
#   make all-pkgs     set completo en dist/: tarball + RPM + DEB + install.sh
#                     + sha256sums.txt (para publicar en un release)
#   make verify       verificación end-to-end del TUI en pty (scripts/pty_verify.py)
#   make clean        borra target/ y dist/
#
# Instalación típica:  sudo make install            → /usr/local
# Instalación de user: make install PREFIX=$HOME/.local
# Paquetización:       make rpm                     → packaging/rpm/RPMS/...
#                     make deb                     → dist/...
# Instalador universal: ./install.sh (local o curl|sh; ver install.sh)

PREFIX  ?= /usr/local
DESTDIR ?=
BINDIR     ?= $(PREFIX)/bin
MANDIR     ?= $(PREFIX)/share/man

NAME    := sysscope
VERSION := $(shell awk '/^\[workspace.package\]/{f=1} f && /^version/{match($$0, /"[^"]+"/); print substr($$0, RSTART+1, RLENGTH-2); exit}' Cargo.toml)
ARCH    := $(shell uname -m)
DISTDIR ?= dist
TARBALL := $(DISTDIR)/$(NAME)-$(VERSION)-$(ARCH).tar.gz
# Binario baseline que viaja en los artefactos (glibc 2.35 vía ubuntu:22.04).
# El CI de GitHub (runner ubuntu-22.04) sobrescribe: COMPAT_BIN=target/release/sysscope
COMPAT_BIN ?= target/release-compat/$(NAME)

.PHONY: all build debug test lint fmt install uninstall build-compat dist rpm deb all-pkgs verify clean

all: build

build:
	cargo build --release

debug:
	cargo build

test:
	cargo test --workspace

lint:
	cargo clippy --workspace --all-targets -- -D warnings
	cargo fmt --all -- --check

fmt:
	cargo fmt --all

install: build
	install -Dm755 target/release/$(NAME) $(DESTDIR)$(BINDIR)/$(NAME)
	install -Dm644 packaging/$(NAME).1 $(DESTDIR)$(MANDIR)/man1/$(NAME).1

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/$(NAME)
	rm -f $(DESTDIR)$(MANDIR)/man1/$(NAME).1

# Binario baseline glibc 2.35 (container ubuntu:22.04): los artefactos
# viajan con este binario, no con el del host (que exige el glibc local).
build-compat:
	./scripts/build-compat.sh

# Tarball autónomo: binario baseline + manual + config de ejemplo +
# documentación + instalador. El directorio interior es name-version SIN la
# arquitectura: %setup de rpm recorta el sufijo de arch del nombre de
# Source0 y espera ese directorio.
dist:
	@test -f $(COMPAT_BIN) || { \
	    echo "falta $(COMPAT_BIN): corre 'make build-compat' primero"; \
	    echo "(o sobrescribe: make dist COMPAT_BIN=target/release/$(NAME))"; \
	    exit 1; }
	@mkdir -p $(DISTDIR)/$(NAME)-$(VERSION)
	cp $(COMPAT_BIN) $(DISTDIR)/$(NAME)-$(VERSION)/$(NAME)
	cp packaging/$(NAME).1 $(DISTDIR)/$(NAME)-$(VERSION)/
	cp config/default.toml $(DISTDIR)/$(NAME)-$(VERSION)/config.example.toml
	cp README.md LICENSE install.sh $(DISTDIR)/$(NAME)-$(VERSION)/
	tar -czf $(TARBALL) -C $(DISTDIR) $(NAME)-$(VERSION)
	@rm -rf $(DISTDIR)/$(NAME)-$(VERSION)
	@echo "==> $(TARBALL)"

# Paquete RPM con topdir local (no ensucia ~/.rpmmacros ni necesita root).
# El spec re-empaqueta el binario del tarball: rpmbuild no recompila.
# La versión del spec se mantiene en sync con Cargo.toml en cada release.
# El spec usa `Release: 1` sin %{?dist}: el nombre del RPM es idéntico en
# cualquier distro (sysscope-VERSIÓN-1.x86_64.rpm), como pide un release
# vendor-neutral publicado en GitHub (lo esperan install.sh y el CI).
rpm: dist
	@mkdir -p packaging/rpm/BUILD packaging/rpm/BUILDROOT packaging/rpm/RPMS \
	          packaging/rpm/SOURCES packaging/rpm/SPECS packaging/rpm/SRPMS
	cp $(TARBALL) packaging/rpm/SOURCES/
	cp packaging/$(NAME).spec packaging/rpm/SPECS/
	rpmbuild -bb packaging/rpm/SPECS/$(NAME).spec \
		--define "_topdir $(CURDIR)/packaging/rpm"
	@echo "==> paquetes en packaging/rpm/RPMS/"

# Paquete DEB amd64 (Debian/Ubuntu/Mint…): árbol + control los monta
# scripts/build-deb.sh; lo construye dpkg-deb del host o, si no existe
# (p. ej. Fedora), dentro de un container debian:bookworm.
deb:
	@test -f $(COMPAT_BIN) || { \
	    echo "falta $(COMPAT_BIN): corre 'make build-compat' primero"; \
	    exit 1; }
	./scripts/build-deb.sh $(VERSION) $(COMPAT_BIN)

# Set completo listo para publicar (release de GitHub o copia offline):
# tarball + RPM + DEB + install.sh + sha256sums.txt, todo en dist/.
all-pkgs: build-compat rpm deb
	@cp install.sh $(DISTDIR)/
	@cp packaging/rpm/RPMS/$(ARCH)/$(NAME)-$(VERSION)-1*.rpm $(DISTDIR)/
	@cd $(DISTDIR) && sha256sum \
	    $(NAME)-$(VERSION)-$(ARCH).tar.gz \
	    $(NAME)_$(VERSION)_amd64.deb \
	    $(NAME)-$(VERSION)-1*.rpm \
	    install.sh > sha256sums.txt
	@echo "==> set completo en $(DISTDIR)/"

# Verificación end-to-end del TUI en un pty (el binario de debug debe estar
# compilado: `make debug`).
verify:
	python3 scripts/pty_verify.py

clean:
	cargo clean
	rm -rf $(DISTDIR) packaging/rpm

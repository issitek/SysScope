# SysScope — tareas de desarrollo y empaquetado (Etapa 8).
#
#   make build      compila el binario release (target/release/sysscope)
#   make debug      compila en modo depuración
#   make test       suite de tests del workspace
#   make lint       clippy estricto + comprobación de formato
#   make install    instala binario y página de manual (PREFIX, DESTDIR)
#   make uninstall  elimina los archivos instalados
#   make dist       tarball con binario, manual, config de ejemplo, README y licencia
#   make rpm        paquete RPM (requiere rpmbuild; construye vía make dist)
#   make verify     verificación end-to-end del TUI en pty (scripts/pty_verify.py)
#   make clean      borra target/ y dist/
#
# Instalación típica:  sudo make install            → /usr/local
# Instalación de user: make install PREFIX=$HOME/.local
# Paquetización:       make rpm                     → packaging/rpm/RPMS/...

PREFIX  ?= /usr/local
DESTDIR ?=
BINDIR     ?= $(PREFIX)/bin
MANDIR     ?= $(PREFIX)/share/man

NAME    := sysscope
VERSION := $(shell awk '/^\[workspace.package\]/{f=1} f && /^version/{match($$0, /"[^"]+"/); print substr($$0, RSTART+1, RLENGTH-2); exit}' Cargo.toml)
ARCH    := $(shell uname -m)
DISTDIR ?= dist
TARBALL := $(DISTDIR)/$(NAME)-$(VERSION)-$(ARCH).tar.gz

.PHONY: all build debug test lint fmt install uninstall dist rpm verify clean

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

# Tarball autónomo: binario + manual + config de ejemplo + documentación.
# El directorio interior es name-version SIN la arquitectura: %setup de rpm
# recorta el sufijo de arch del nombre de Source0 y espera ese directorio.
dist: build
	@mkdir -p $(DISTDIR)/$(NAME)-$(VERSION)
	cp target/release/$(NAME) $(DISTDIR)/$(NAME)-$(VERSION)/
	cp packaging/$(NAME).1 $(DISTDIR)/$(NAME)-$(VERSION)/
	cp config/default.toml $(DISTDIR)/$(NAME)-$(VERSION)/config.example.toml
	cp README.md LICENSE $(DISTDIR)/$(NAME)-$(VERSION)/
	tar -czf $(TARBALL) -C $(DISTDIR) $(NAME)-$(VERSION)
	@rm -rf $(DISTDIR)/$(NAME)-$(VERSION)
	@echo "==> $(TARBALL)"

# Paquete RPM con topdir local (no ensucia ~/.rpmmacros ni necesita root).
# El spec re-empaqueta el binario del tarball: rpmbuild no recompila.
# La versión del spec se mantiene en sync con Cargo.toml en cada release.
rpm: dist
	@mkdir -p packaging/rpm/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}
	cp $(TARBALL) packaging/rpm/SOURCES/
	cp packaging/$(NAME).spec packaging/rpm/SPECS/
	rpmbuild -bb packaging/rpm/SPECS/$(NAME).spec \
		--define "_topdir $(CURDIR)/packaging/rpm"
	@echo "==> paquetes en packaging/rpm/RPMS/"

# Verificación end-to-end del TUI en un pty (88 comprobaciones; el binario
# de debug debe estar compilado: `make debug`).
verify:
	python3 scripts/pty_verify.py

clean:
	cargo clean
	rm -rf $(DISTDIR) packaging/rpm

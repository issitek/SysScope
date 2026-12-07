# Spec RPM de SysScope (Etapa 8).
#
# Construcción: `make rpm` — compila (vía `make build`/`make dist`) y
# rpmbuild re-empaqueta el tarball de distribución en packaging/rpm/RPMS/.
# El RPM es un paquete de binario: rpmbuild NO recompila (el tarball no
# lleva fuentes), por eso no hay sección %build ni BuildRequires.
#
# Mantener `Version` en sync con [workspace.package] de Cargo.toml en cada
# release (mismo commit que sube la versión del workspace).

Name:           sysscope
Version:        0.11.0
Release:        1%{?dist}
Summary:        Monitor avanzado de infraestructura Linux desde la terminal
License:        MIT

# El binario release ya viene stripped (perfil strip=true de cargo): no hay
# debuginfo que extraer y find-debuginfo dejaría listas vacías.
%global debug_package %{nil}

Source0:        %{name}-%{version}-%{_target_cpu}.tar.gz

# Sin dependencias de sistema: SQLite va empaquetado (rusqlite "bundled") y
# NVML se carga dinámicamente en tiempo de ejecución.

%description
SysScope reúne en una sola herramienta TUI el estado de CPU, memoria,
procesos, almacenamiento, red, GPU y cargas de IA, con un dashboard oscuro
de seis pantallas: motor de alertas por umbrales con histéresis, historial
persistente en SQLite y una interfaz de solo lectura que nunca deja la
terminal en un estado roto.

%prep
%setup -q

%install
# CWD = directorio del tarball desempaquetaado (binario + manual + docs).
install -Dm755 %{name} %{buildroot}%{_bindir}/%{name}
install -Dm644 %{name}.1 %{buildroot}%{_mandir}/man1/%{name}.1
install -Dm644 config.example.toml \
    %{buildroot}%{_datadir}/doc/%{name}/config.example.toml

%files
%license LICENSE
%doc README.md
%{_bindir}/%{name}
# Glob: los hooks de rpm comprimen los man pages (sysscope.1.gz).
%{_mandir}/man1/%{name}.1.*
%{_datadir}/doc/%{name}/config.example.toml

%changelog
* Sun Dec 06 2026 SysScope Dev <dev@sysscope.local> - 0.11.0-1
- Monitorización de consumo eléctrico (Milestone 0.11): panel «Consumo»
  en la Overview con raíles medidos por componente y TOTAL de lo medido.
- Fuentes reales: CPU/memoria vía Intel RAPL (delta de `energy_uj` con
  envolvente del contador, `[collectors.power]`), GPU vía NVML o hwmon
  amdgpu, SSD vía hwmon cuando la unidad expone potencia.
- Honestidad: sin sensor se muestra N/A (nunca ceros inventados); el RAPL
  `energy_uj` restringido a root se anuncia como permiso denegado y las
  filas CPU/MEM llevan «N/A (root)» cuando hay otros sensores medidos.

* Sun Dec 06 2026 SysScope Dev <dev@sysscope.local> - 0.10.0-1
- Identidad visual profesional «Futuristic Minimal»: paleta de 256 colores
  con interpolación RGB (cian de identidad, violeta reservado a GPU/IA/TX,
  esmeralda normal, ámbar de aviso, rojo solo crítico) y variante
  monocroma para NO_COLOR.
- Gráficos braille con submuestreo que conserva picos y valles
  (`[ui] graphics`: braille/blocks/ascii), dobles series RX/TX sobre escala
  común con leyenda, líneas base y escalas identificables.
- Treemap de ocupación en Storage, tarjetas de GPU con LED y gráfico de
  utilización, micrográficos por proceso y barras de uso con degradado.
- Suavizado EMA opcional del color (`[ui] color_smoothing`) y banco de
  pruebas de renderizado con datos reales (tests/render_bench.rs).

* Sat Dec 05 2026 SysScope Dev <dev@sysscope.local> - 0.9.0-1
- Overview rediseñada al estilo de btop: mini-paneles Red, Disco, GPU y
  Top procesos, con layout adaptativo en tres niveles.
- Nueva información del sistema: uptime y temperatura de CPU (hwmon) en el
  panel CPU, y tasas de E/S por dispositivo en el recolector de almacenamiento.
- Paneles con esquinas redondeadas y barras de uso coloreadas por umbral.

* Sat Dec 05 2026 SysScope Dev <dev@sysscope.local> - 0.8.0-1
- Primer empaquetado: binario único, página de manual y config de ejemplo.
- Motor de alertas con histéresis, historial SQLite con retención
  configurable y bandera --no-history.

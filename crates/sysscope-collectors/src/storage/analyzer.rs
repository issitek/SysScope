//! Analizador de directorios bajo demanda (Etapa 3).
//!
//! Recorre un árbol de directorios de forma iterativa (sin recursión: ni las
//! pilas de llamadas ni los árboles profundos lo rompen) y reporta el tamaño
//! total, los recuentos y los mayores archivos encontrados.
//!
//! Garantías de seguridad para un monitor de terminal:
//! - **Acotado**: deja de escanear al superar [`MAX_FILES`] archivos y marca
//!   el resultado como truncado.
//! - **Sin seguir enlaces simbólicos**: evita bucles y doble conteo.
//! - **Errores parciales**: los directorios ilegibles se contabilizan y el
//!   análisis continúa.
//! - **Fuera del bucle de eventos**: quien lo lance debe usar `spawn_blocking`
//!   (el escaneo puede tardar segundos en árboles grandes).

use std::path::Path;
use std::time::Instant;

use sysscope_core::models::{DirectoryAnalysis, DirectoryEntryInfo};

/// Máximo de archivos escaneados (acota el trabajo en árboles enormes).
pub const MAX_FILES: usize = 50_000;

/// Cantidad de mayores archivos que se conservan en el resultado.
pub const TOP: usize = 20;

/// Analiza `root` con los límites por defecto ([`MAX_FILES`], [`TOP`]).
pub fn analyze(root: &Path) -> DirectoryAnalysis {
    analyze_with(root, MAX_FILES, TOP)
}

/// Analiza `root` con límites personalizados (para tests y uso futuro).
pub fn analyze_with(root: &Path, max_files: usize, top: usize) -> DirectoryAnalysis {
    let start = Instant::now();
    let mut total_bytes: u64 = 0;
    let mut file_count: u64 = 0;
    let mut dir_count: u64 = 0;
    let mut errors: u64 = 0;
    let mut truncated = false;
    // Top mantenido ordenado de forma descendente por tamaño.
    let mut top_entries: Vec<(String, u64)> = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        dir_count += 1;
        let read = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => {
                errors += 1;
                continue;
            }
        };
        for entry in read {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => {
                    errors += 1;
                    continue;
                }
            };
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(_) => {
                    errors += 1;
                    continue;
                }
            };
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                // Los enlaces simbólicos (y otros tipos especiales) no se
                // siguen: se ignoran por completo.
                let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                total_bytes = total_bytes.saturating_add(len);
                file_count += 1;
                push_top(
                    &mut top_entries,
                    entry.path().to_string_lossy().into_owned(),
                    len,
                    top,
                );
                if file_count >= max_files as u64 {
                    truncated = true;
                    break;
                }
            }
        }
        if truncated {
            break;
        }
    }

    DirectoryAnalysis {
        root: root.to_string_lossy().into_owned(),
        total_bytes,
        file_count,
        dir_count,
        elapsed_ms: start.elapsed().as_millis() as u64,
        entries: top_entries
            .into_iter()
            .map(|(path, bytes)| DirectoryEntryInfo { path, bytes })
            .collect(),
        truncated,
        errors,
    }
}

/// Inserta `(path, bytes)` en la lista de mayores, manteniéndola ordenada de
/// forma descendente y con tope `cap` elementos. Lista de tamaño `TOP` (20):
/// ordenar tras cada inserción es más barato que cualquier estructura compleja.
fn push_top(entries: &mut Vec<(String, u64)>, path: String, bytes: u64, cap: usize) {
    if cap == 0 {
        return;
    }
    if entries.len() < cap {
        entries.push((path, bytes));
    } else {
        match entries.last() {
            Some(last) if bytes > last.1 => {
                entries.pop();
                entries.push((path, bytes));
            }
            // No supera al menor del top: se descarta.
            _ => return,
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.1));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Árbol temporal único por proceso de test; se limpia al empezar y al
    /// acabar (sin dependencias externas).
    fn temp_tree() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "sysscope-analyzer-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub").join("d")).unwrap();
        std::fs::write(root.join("a.txt"), vec![7u8; 3_000]).unwrap();
        std::fs::write(root.join("b.txt"), vec![3u8; 1_000]).unwrap();
        std::fs::write(root.join("sub").join("c.txt"), vec![5u8; 20_000]).unwrap();
        std::fs::write(root.join("sub").join("d").join("deep.bin"), vec![1u8; 500]).unwrap();
        root
    }

    #[test]
    fn analiza_un_arbol_y_reporta_los_mayores_archivos() {
        let root = temp_tree();
        let result = analyze_with(&root, 100, 3);
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(result.total_bytes, 3_000 + 1_000 + 20_000 + 500);
        assert_eq!(result.file_count, 4);
        assert_eq!(result.dir_count, 3); // root, sub, sub/d
        assert!(!result.truncated);
        assert_eq!(result.errors, 0);
        let names: Vec<&str> = result.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            names,
            vec![
                root.join("sub").join("c.txt").to_string_lossy(),
                root.join("a.txt").to_string_lossy(),
                root.join("b.txt").to_string_lossy(),
            ]
        );
        assert_eq!(result.entries[0].bytes, 20_000);
    }

    #[test]
    fn el_tope_de_archivos_marca_truncado() {
        let root = temp_tree();
        let result = analyze_with(&root, 2, 10);
        let _ = std::fs::remove_dir_all(&root);

        assert!(result.truncated);
        assert_eq!(result.file_count, 2);
        assert!(result.entries.len() <= 2);
        // El total también es parcial: no puede superar el árbol completo.
        assert!(result.total_bytes < 23_500);
    }

    #[test]
    fn una_raiz_inexistente_reporta_error_sin_paniquear() {
        let result = analyze_with(Path::new("/nope/que/no/existe/sysscope"), 100, 10);
        assert_eq!(result.errors, 1);
        assert_eq!(result.file_count, 0);
        assert_eq!(result.total_bytes, 0);
        assert!(result.entries.is_empty());
        assert!(!result.truncated);
    }

    #[test]
    fn los_enlaces_simbolicos_no_cuelgan_en_bucles() {
        let root = temp_tree();
        // Enlace al propio árbol raíz: si se siguiera, el recorrido no
        // terminaría. El analizador debe ignorarlo y completar.
        symlink(root.join("sub"), root.join("loop")).unwrap();
        symlink(&root, root.join("self")).unwrap();
        let result = analyze_with(&root, 100, 10);
        let _ = std::fs::remove_dir_all(&root);

        // Solo los 4 archivos reales; los enlaces no se cuentan ni recorren.
        assert_eq!(result.file_count, 4);
        assert!(!result.truncated);
        assert!(result.entries.iter().all(|e| !e.path.contains("loop")));
    }
}

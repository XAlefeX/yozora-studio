//! Player embutido (libmpv dentro da janela do app).
//! Ver `docs/ESTADO.md` (armadilhas) e a spec v2.1, seção D.

pub mod aniskip;
pub mod anime4k;
pub mod layout;
pub mod manager;
pub mod mpv_client;
pub mod mpv_ffi;
pub mod progress;
#[cfg(windows)]
pub mod embed_win;
#[cfg(all(windows, debug_assertions))]
pub mod spike;

use std::path::{Path, PathBuf};

pub const LIBMPV_DLL: &str = "libmpv-2.dll";

/// Pastas onde procurar o `libmpv-2.dll`, em ordem de preferência:
/// ao lado do exe, `lib/` ao lado do exe e, em debug, `src-tauri/lib`.
pub fn libmpv_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![exe_dir.to_path_buf(), exe_dir.join("lib")];
    if cfg!(debug_assertions) {
        dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("lib"));
    }
    dirs
}

/// Primeiro candidato que realmente contém a DLL.
pub fn resolve_libmpv_path(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().map(|d| d.join(LIBMPV_DLL)).find(|p| p.is_file())
}

/// Caminho do libmpv a partir do exe em execução.
pub fn find_libmpv() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    resolve_libmpv_path(&libmpv_candidates(exe.parent()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_libmpv_path_prefers_first_dir_with_dll() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        std::fs::write(b.path().join(LIBMPV_DLL), b"x").unwrap();
        let found = resolve_libmpv_path(&[a.path().to_path_buf(), b.path().to_path_buf()]);
        assert_eq!(found, Some(b.path().join(LIBMPV_DLL)));
        std::fs::write(a.path().join(LIBMPV_DLL), b"x").unwrap();
        let found = resolve_libmpv_path(&[a.path().to_path_buf(), b.path().to_path_buf()]);
        assert_eq!(found, Some(a.path().join(LIBMPV_DLL)));
    }

    #[test]
    fn libmpv_candidates_start_with_exe_dir() {
        let exe = Path::new("C:/Apps/Yozora");
        let c = libmpv_candidates(exe);
        assert_eq!(c[0], exe.to_path_buf());
        assert!(c.contains(&exe.join("lib")));
    }
}

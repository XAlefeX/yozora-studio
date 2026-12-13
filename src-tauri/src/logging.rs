//! Log em arquivo: `%APPDATA%\io.yozora.anime\logs\yozora.log`, rotação
//! 1 MB × 3 arquivos, pânicos do Rust e erros do React (ErrorBoundary).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_LOG_BYTES: u64 = 1_048_576;
pub const KEEP_FILES: usize = 3;

pub struct Logger {
    dir: PathBuf,
    max_bytes: u64,
    file: Option<File>,
    size: u64,
}

impl Logger {
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let mut l = Logger { dir, max_bytes, file: None, size: 0 };
        l.reopen();
        l
    }

    fn path(&self, n: usize) -> PathBuf {
        if n == 0 { self.dir.join("yozora.log") } else { self.dir.join(format!("yozora.{n}.log")) }
    }

    fn reopen(&mut self) {
        let path = self.path(0);
        self.size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.file = OpenOptions::new().create(true).append(true).open(&path).ok();
    }

    fn rotate(&mut self) {
        self.file = None; // fecha antes de renomear (Windows)
        let _ = std::fs::remove_file(self.path(KEEP_FILES - 1));
        for n in (1..KEEP_FILES).rev() {
            let _ = std::fs::rename(self.path(n - 1), self.path(n));
        }
        self.reopen();
    }

    pub fn write_line(&mut self, level: &str, msg: &str) {
        let line = format!("{} [{level}] {msg}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        if self.size + line.len() as u64 > self.max_bytes {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut()
            && f.write_all(line.as_bytes()).is_ok()
        {
            self.size += line.len() as u64;
        }
    }

    /// Últimas `n` linhas do arquivo atual.
    pub fn tail(&self, n: usize) -> Vec<String> {
        let text = std::fs::read_to_string(self.path(0)).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

static GLOBAL: OnceLock<Mutex<Logger>> = OnceLock::new();

/// Liga o log global e o registro de pânicos. Chamado uma vez no setup.
pub fn init(dir: PathBuf) {
    if GLOBAL.set(Mutex::new(Logger::new(dir, MAX_LOG_BYTES))).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let where_ = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "pânico".into());
        write("PANIC", &format!("{what} em {where_}"));
        previous(info);
    }));
    write("INFO", &format!("Yozora {} iniciado", env!("CARGO_PKG_VERSION")));
}

pub fn write(level: &str, msg: &str) {
    if let Some(m) = GLOBAL.get()
        && let Ok(mut l) = m.lock()
    {
        l.write_line(level, msg);
    }
}

pub fn tail(n: usize) -> Vec<String> {
    GLOBAL.get().and_then(|m| m.lock().ok().map(|l| l.tail(n))).unwrap_or_default()
}

pub fn dir() -> Option<PathBuf> {
    GLOBAL.get().and_then(|m| m.lock().ok().map(|l| l.dir().to_path_buf()))
}

#[tauri::command]
pub fn log_frontend_error(message: String) {
    write("FRONT", &message.chars().take(4_000).collect::<String>());
}

#[tauri::command]
pub fn logs_folder_path() -> Option<String> {
    dir().map(|d| d.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_rotation_keeps_three_files() {
        let d = tempfile::tempdir().unwrap();
        let mut l = Logger::new(d.path().to_path_buf(), 200);
        for i in 0..60 {
            l.write_line("INFO", &format!("linha número {i} com algum texto"));
        }
        assert!(d.path().join("yozora.log").exists());
        assert!(d.path().join("yozora.1.log").exists());
        assert!(d.path().join("yozora.2.log").exists());
        assert!(!d.path().join("yozora.3.log").exists(), "só 3 arquivos");
        assert!(std::fs::metadata(d.path().join("yozora.log")).unwrap().len() <= 200);
        assert!(l.tail(1)[0].contains("linha número 59"));
    }
}

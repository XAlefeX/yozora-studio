//! Varredura rápida de pastas de episódios: UMA passada por pasta (episódios,
//! dicas de título e lista de vídeos juntos), `DirEntry::file_type()` em vez de
//! `path.is_dir()` (sem `stat` extra no Windows) e cache validado pelo mtime da
//! pasta e das subpastas. Usado pelo scanner da biblioteca, pelo hub do anime e
//! pelo auto-sync.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::episode_matcher::{
    EpisodeKind, extract_title_hint_from_video_filename, is_video_filename, parse_torrent_release,
    season_is_compatible,
};

const MAX_DEPTH: u8 = 2;
/// Mesmo com mtime igual, revarre de tempos em tempos (arquivo que cresce sem renomear).
const CACHE_TTL: Duration = Duration::from_secs(600);
const INCOMPLETE_EXT: [&str; 6] = [".part", ".aria2", ".!qb", ".tmp", ".crdownload", ".download"];
const LIBRARY_VIDEO_EXT: [&str; 6] = [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts"];

struct CachedScan {
    /// Pasta e subpastas visitadas com o mtime no momento da varredura.
    dirs: Vec<(PathBuf, Option<SystemTime>)>,
    scan: FolderScan,
    at: Instant,
}

type CacheKey = (PathBuf, Option<u32>);
static CACHE: LazyLock<Mutex<HashMap<CacheKey, CachedScan>>> = LazyLock::new(Default::default);
static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
    rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .thread_name(|i| format!("yozora-scan-{i}"))
        .build()
        .expect("pool de varredura")
});

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderScan {
    /// Episódios encontrados (compatíveis com a temporada esperada).
    pub episodes: BTreeSet<u32>,
    /// Até 3 títulos extraídos dos nomes dos vídeos.
    pub hints: Vec<String>,
    /// Vídeos completos (sem `.part` etc., > 0 bytes), até 2 níveis de subpasta.
    pub video_files: Vec<String>,
}

/// Pool limitado a 4 threads para não disputar disco/CPU com o resto do app.
pub fn scan_pool() -> &'static rayon::ThreadPool {
    &POOL
}

pub fn scan_folder(dir: &Path, expected_season: Option<u32>) -> FolderScan {
    scan_folder_with_cache(dir, expected_season).0
}

/// Igual a `scan_folder`, mas diz se o resultado veio do cache.
pub(crate) fn scan_folder_with_cache(dir: &Path, expected_season: Option<u32>) -> (FolderScan, bool) {
    let key = (dir.to_path_buf(), expected_season);
    if let Ok(cache) = CACHE.lock()
        && let Some(c) = cache.get(&key)
        && c.at.elapsed() < CACHE_TTL
        && c.dirs.iter().all(|(p, t)| mtime(p) == *t)
    {
        return (c.scan.clone(), true);
    }
    let mut scan = FolderScan::default();
    let mut dirs = Vec::new();
    let root_mtime = mtime(dir);
    if root_mtime.is_some() {
        dirs.push((dir.to_path_buf(), root_mtime));
        walk(dir, expected_season, 0, &mut scan, &mut dirs);
    }
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() > 4000 {
            cache.clear();
        }
        cache.insert(key, CachedScan { dirs, scan: scan.clone(), at: Instant::now() });
    }
    (scan, false)
}

fn walk(
    dir: &Path,
    season: Option<u32>,
    depth: u8,
    scan: &mut FolderScan,
    dirs: &mut Vec<(PathBuf, Option<SystemTime>)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                let sub = entry.path();
                // mtime via stat (o índice do diretório pode estar atrasado no NTFS)
                dirs.push((sub.clone(), mtime(&sub)));
                walk(&sub, season, depth + 1, scan, dirs);
            }
            continue;
        }
        let name = entry.file_name();
        let Some(fname) = name.to_str() else { continue };
        if entry.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
            continue;
        }
        let low = fname.to_lowercase();
        if LIBRARY_VIDEO_EXT.iter().any(|e| low.ends_with(e)) && !INCOMPLETE_EXT.iter().any(|e| low.ends_with(e)) {
            scan.video_files.push(fname.to_string());
        }
        if !is_video_filename(&low) {
            continue;
        }
        if scan.hints.len() < 3
            && let Some(hint) = extract_title_hint_from_video_filename(fname)
            && !scan.hints.iter().any(|h| h.eq_ignore_ascii_case(&hint))
        {
            scan.hints.push(hint);
        }
        let parsed = parse_torrent_release(fname);
        if !season_is_compatible(season, &parsed) {
            continue;
        }
        match parsed.kind {
            EpisodeKind::Single(ep) => {
                scan.episodes.insert(ep);
            }
            EpisodeKind::Range(a, b) => scan.episodes.extend(a..=b),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), b"x").unwrap();
    }

    fn eps(scan: &FolderScan) -> Vec<u32> {
        scan.episodes.iter().copied().collect()
    }

    #[test]
    fn folder_scan_cache_hits_without_changes() {
        let d = tempfile::tempdir().unwrap();
        for ep in 1..=3 {
            touch(d.path(), &format!("[SubsPlease] Frieren - {ep:02} (1080p).mkv"));
        }
        let (first, hit1) = scan_folder_with_cache(d.path(), None);
        assert!(!hit1);
        assert_eq!(eps(&first), vec![1, 2, 3]);
        assert_eq!(first.video_files.len(), 3);
        let (second, hit2) = scan_folder_with_cache(d.path(), None);
        assert!(hit2, "sem mudança no disco o resultado vem do cache");
        assert_eq!(second, first);
    }

    #[test]
    fn folder_scan_cache_invalidates_on_new_file() {
        let d = tempfile::tempdir().unwrap();
        touch(d.path(), "[SubsPlease] Frieren - 01 (1080p).mkv");
        touch(d.path(), "[SubsPlease] Frieren - 02 (1080p).mkv");
        assert_eq!(eps(&scan_folder(d.path(), None)), vec![1, 2]);
        std::thread::sleep(Duration::from_millis(30));
        touch(d.path(), "[SubsPlease] Frieren - 03 (1080p).mkv");
        let (scan, hit) = scan_folder_with_cache(d.path(), None);
        assert!(!hit, "arquivo novo muda o mtime da pasta");
        assert_eq!(eps(&scan), vec![1, 2, 3]);
    }

    #[test]
    fn folder_scan_reads_subfolders_and_skips_partial_and_empty_files() {
        let d = tempfile::tempdir().unwrap();
        let season = d.path().join("Season 1");
        std::fs::create_dir(&season).unwrap();
        touch(&season, "[SubsPlease] Frieren - 01 (1080p).mkv");
        touch(d.path(), "[SubsPlease] Frieren - 02 (1080p).mkv.part");
        std::fs::write(d.path().join("[SubsPlease] Frieren - 03 (1080p).mkv"), b"").unwrap();
        let scan = scan_folder(d.path(), None);
        assert_eq!(eps(&scan), vec![1]);
        assert_eq!(scan.video_files, vec!["[SubsPlease] Frieren - 01 (1080p).mkv".to_string()]);
        assert!(!scan.hints.is_empty());
    }

    #[test]
    fn scan_300_folders_second_pass_under_300ms() {
        let root = tempfile::tempdir().unwrap();
        let mut dirs = Vec::new();
        for i in 0..300 {
            let d = root.path().join(format!("Anime {i:03}"));
            std::fs::create_dir(&d).unwrap();
            for ep in 1..=12 {
                touch(&d, &format!("[Grupo] Anime {i:03} - {ep:02} (1080p).mkv"));
            }
            dirs.push(d);
        }
        use rayon::prelude::*;
        scan_pool().install(|| dirs.par_iter().for_each(|d| assert_eq!(scan_folder(d, None).episodes.len(), 12)));
        let t = Instant::now();
        let hits = scan_pool().install(|| dirs.par_iter().filter(|d| scan_folder_with_cache(d, None).1).count());
        let elapsed = t.elapsed();
        assert_eq!(hits, 300);
        assert!(elapsed < Duration::from_millis(300), "segunda passada levou {elapsed:?}");
    }
}

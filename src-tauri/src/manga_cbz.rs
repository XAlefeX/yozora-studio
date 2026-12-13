use base64::Engine;
use chrono::Utc;
use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::manga_api::{
    MangaChapterItem, MangaChapterPage, MangaChapterPagesResponse, fetch_manga_chapter_pages,
    fetch_manga_page_bytes,
};
use crate::mihon_backup::{extract_first_chapter_float, format_chapter_unit};
use crate::torrent_engine::sanitize_windows_folder_name;
use crate::user_library::UserLibraryStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CbzDownloadJob {
    pub job_id: String,
    pub manga_title: String,
    pub cover_url: Option<String>,
    pub source_id: String,
    pub target_folder: String,
    pub total_chapters: usize,
    pub completed_chapters: usize,
    pub failed_chapters: usize,
    pub skipped_existing: usize,
    pub current_chapter_title: Option<String>,
    pub downloaded_bytes: u64,
    pub state: String, // "downloading" | "completed" | "cancelled" | "error"
    pub error_message: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineCbzChapter {
    pub title: String,
    pub chapter_number: Option<f32>,
    pub unit_key: String,
    pub cbz_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub page_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineMangaFolder {
    pub manga_title: String,
    pub folder_path: String,
    pub cover_url: Option<String>,
    pub chapter_count: usize,
    pub total_size_bytes: u64,
    pub chapters: Vec<OfflineCbzChapter>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCbzChapterReq {
    pub title: String,
    pub chapter_number: Option<f32>,
    pub unit_key: String,
    pub source_id: String,
    pub url: String,
}

pub struct MangaCbzManager {
    jobs: Arc<Mutex<Vec<CbzDownloadJob>>>,
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl MangaCbzManager {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(Mutex::new(Vec::new())),
            cancel_flags: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn snapshot(&self) -> Vec<CbzDownloadJob> {
        self.jobs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn cancel_job(&self, job_id: &str) -> bool {
        if let Ok(guard) = self.cancel_flags.lock()
            && let Some(flag) = guard.get(job_id)
        {
            flag.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }

    /// Cancela (se rodando) e tira o job da lista. Devolve a lista atualizada.
    pub fn remove_job(&self, job_id: &str) -> Vec<CbzDownloadJob> {
        self.cancel_job(job_id);
        if let Ok(mut guard) = self.jobs.lock() {
            guard.retain(|j| j.job_id != job_id);
            return guard.clone();
        }
        Vec::new()
    }

    pub fn clear_finished(&self) -> Vec<CbzDownloadJob> {
        if let Ok(mut guard) = self.jobs.lock() {
            guard.retain(|j| j.state == "downloading");
            return guard.clone();
        }
        Vec::new()
    }

    /// Starts an ultra-fast parallel background CBZ batch download (1 chapter, custom range, or
    /// the entire manga of 100–500+ chapters!), auto-creating `<manga_root>/<Manga Title>/` and
    /// emitting live `manga-cbz-downloads-tick` progress to the Downloads tab!
    #[allow(clippy::too_many_arguments)]
    pub fn start_batch_download(
        &self,
        app: AppHandle,
        http: Client,
        manga_title: String,
        cover_url: Option<String>,
        chapters: Vec<BatchCbzChapterReq>,
        manga_root: PathBuf,
    ) -> AppResult<CbzDownloadJob> {
        if chapters.is_empty() {
            return Err(AppError::Validation(
                "Nenhum capítulo selecionado para download em CBZ".into(),
            ));
        }

        let safe_manga = sanitize_windows_folder_name(&manga_title);
        let target_dir = manga_root.join(&safe_manga);
        fs::create_dir_all(&target_dir)?;

        // Detect chapters already saved on disk so re-runs / resumes skip them in 0ms!
        let existing_keys: HashSet<String> = scan_folder_cbz_chapters(&target_dir)
            .into_iter()
            .map(|c| c.unit_key)
            .collect();

        // Sort oldest -> newest so Cap 1 downloads first (pleasant sequential reading while downloading!)
        let mut sorted_ch = chapters;
        sorted_ch.sort_by(|a, b| match (a.chapter_number, b.chapter_number) {
            (Some(fa), Some(fb)) => fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal),
            _ => a.title.cmp(&b.title),
        });

        let job_id = format!("cbz_{}", Utc::now().timestamp_millis());
        let source_id = sorted_ch
            .first()
            .map(|c| c.source_id.clone())
            .unwrap_or_else(|| "mgeko".to_string());

        let initial_job = CbzDownloadJob {
            job_id: job_id.clone(),
            manga_title: manga_title.clone(),
            cover_url,
            source_id,
            target_folder: target_dir.to_string_lossy().to_string(),
            total_chapters: sorted_ch.len(),
            completed_chapters: 0,
            failed_chapters: 0,
            skipped_existing: 0,
            current_chapter_title: sorted_ch.first().map(|c| c.title.clone()),
            downloaded_bytes: 0,
            state: "downloading".to_string(),
            error_message: None,
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
        };

        let cancel_flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut flags) = self.cancel_flags.lock() {
            flags.insert(job_id.clone(), Arc::clone(&cancel_flag));
        }
        if let Ok(mut list) = self.jobs.lock() {
            list.insert(0, initial_job.clone());
            if list.len() > 40 {
                list.truncate(40);
            }
            let _ = app.emit("manga-cbz-downloads-tick", &*list);
        }

        let jobs_arc = Arc::clone(&self.jobs);
        let flags_arc = Arc::clone(&self.cancel_flags);
        let jid = job_id.clone();

        tauri::async_runtime::spawn(async move {
            let emit_snapshot = |jobs: &Arc<Mutex<Vec<CbzDownloadJob>>>, app: &AppHandle| {
                if let Ok(g) = jobs.lock() {
                    let _ = app.emit("manga-cbz-downloads-tick", &*g);
                }
            };

            // Partition skipped-existing vs to-download
            let mut to_download = Vec::new();
            let mut skipped = 0usize;
            for ch in sorted_ch {
                if existing_keys.contains(&ch.unit_key) {
                    skipped += 1;
                } else {
                    to_download.push(ch);
                }
            }

            if skipped > 0 {
                if let Ok(mut g) = jobs_arc.lock()
                    && let Some(j) = g.iter_mut().find(|x| x.job_id == jid)
                {
                    j.skipped_existing = skipped;
                    j.completed_chapters = skipped;
                }
                emit_snapshot(&jobs_arc, &app);
            }

            // Ultra-fast concurrent chapter worker (2 chapters concurrently x 8 pages concurrently = 16 parallel streams!)
            stream::iter(to_download)
                .for_each_concurrent(2, |ch| {
                    let http_c = http.clone();
                    let target_c = target_dir.clone();
                    let safe_m = safe_manga.clone();
                    let jobs_c = Arc::clone(&jobs_arc);
                    let flag_c = Arc::clone(&cancel_flag);
                    let app_c = app.clone();
                    let jid_c = jid.clone();

                    async move {
                        if flag_c.load(Ordering::SeqCst) {
                            return;
                        }
                        if let Ok(mut g) = jobs_c.lock()
                            && let Some(j) = g.iter_mut().find(|x| x.job_id == jid_c)
                        {
                            j.current_chapter_title = Some(ch.title.clone());
                        }
                        emit_snapshot(&jobs_c, &app_c);

                        match download_single_chapter_fast_cbz(
                            &http_c,
                            &safe_m,
                            &ch,
                            &target_c,
                            &flag_c,
                        )
                        .await
                        {
                            Ok(bytes_written) => {
                                if let Ok(mut g) = jobs_c.lock()
                                    && let Some(j) = g.iter_mut().find(|x| x.job_id == jid_c)
                                {
                                    j.completed_chapters += 1;
                                    j.downloaded_bytes =
                                        j.downloaded_bytes.saturating_add(bytes_written);
                                }
                            }
                            Err(_) => {
                                if !flag_c.load(Ordering::SeqCst)
                                    && let Ok(mut g) = jobs_c.lock()
                                    && let Some(j) = g.iter_mut().find(|x| x.job_id == jid_c)
                                {
                                    j.failed_chapters += 1;
                                }
                            }
                        }
                        emit_snapshot(&jobs_c, &app_c);
                    }
                })
                .await;

            let cancelled = cancel_flag.load(Ordering::SeqCst);
            if let Ok(mut g) = jobs_arc.lock()
                && let Some(j) = g.iter_mut().find(|x| x.job_id == jid)
            {
                j.current_chapter_title = None;
                j.finished_at = Some(Utc::now().to_rfc3339());
                j.state = if cancelled {
                    "cancelled".to_string()
                } else if j.completed_chapters == 0 && j.failed_chapters > 0 {
                    j.error_message = Some("Falha ao baixar páginas desta fonte".into());
                    "error".to_string()
                } else {
                    "completed".to_string()
                };
            }
            if let Ok(mut flags) = flags_arc.lock() {
                flags.remove(&jid);
            }
            emit_snapshot(&jobs_arc, &app);
        });

        Ok(initial_job)
    }
}

async fn download_single_chapter_fast_cbz(
    client: &Client,
    safe_manga: &str,
    ch: &BatchCbzChapterReq,
    target_dir: &Path,
    cancel_flag: &AtomicBool,
) -> AppResult<u64> {
    if cancel_flag.load(Ordering::SeqCst) {
        return Err(AppError::Validation("Cancelado".into()));
    }
    let chap_pages = fetch_manga_chapter_pages(client, &ch.source_id, &ch.url).await?;
    if chap_pages.pages.is_empty() {
        return Err(AppError::Validation("Capítulo sem páginas".into()));
    }

    // Download 8 pages concurrently for blazing speed!
    let mut downloaded: Vec<(usize, String, Vec<u8>)> = stream::iter(chap_pages.pages)
        .map(|pg| {
            let http = client.clone();
            async move {
                let Ok((mime, bytes)) =
                    fetch_manga_page_bytes(&http, &pg.image_url, &pg.referer).await
                else {
                    return None;
                };
                let ext = if mime.contains("png") {
                    "png"
                } else if mime.contains("webp") {
                    "webp"
                } else {
                    "jpg"
                };
                Some((pg.index, ext.to_string(), bytes))
            }
        })
        .buffer_unordered(8)
        .filter_map(|x| async move { x })
        .collect()
        .await;

    if cancel_flag.load(Ordering::SeqCst) {
        return Err(AppError::Validation("Cancelado".into()));
    }

    downloaded.sort_by_key(|(idx, _, _)| *idx);
    if downloaded.is_empty() {
        return Err(AppError::Validation("Falha ao baixar páginas".into()));
    }

    let chap_prefix = ch
        .chapter_number
        .map(|n| {
            if (n - n.round()).abs() < 0.001 {
                format!("Cap {:04}", n.round() as u32)
            } else {
                format!("Cap {:06.1}", n)
            }
        })
        .unwrap_or_else(|| sanitize_windows_folder_name(&ch.title));
    let safe_chap = sanitize_windows_folder_name(&ch.title);
    let file_name = if safe_chap.to_ascii_lowercase().starts_with("cap")
        || safe_chap.to_ascii_lowercase().starts_with("ch")
    {
        format!("{chap_prefix} - {safe_manga}.cbz")
    } else {
        format!("{chap_prefix} - {safe_chap}.cbz")
    };

    let tmp_path = target_dir.join(format!("{file_name}.part"));
    let out_path = target_dir.join(&file_name);

    let file = File::create(&tmp_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (idx, ext, bytes) in downloaded {
        let entry_name = format!("{:03}.{ext}", idx + 1);
        zip.start_file(entry_name, opts)
            .map_err(|e| AppError::Parse(format!("Erro CBZ: {e}")))?;
        zip.write_all(&bytes)?;
    }
    zip.finish()
        .map_err(|e| AppError::Parse(format!("Erro ao finalizar CBZ: {e}")))?;
    let _ = fs::rename(&tmp_path, &out_path);
    Ok(fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0))
}

fn is_cbz_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cbz" | "zip"))
}

fn is_image_entry_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    !low.contains("__macosx")
        && !low.ends_with('/')
        && (low.ends_with(".jpg")
            || low.ends_with(".jpeg")
            || low.ends_with(".png")
            || low.ends_with(".webp")
            || low.ends_with(".gif")
            || low.ends_with(".avif"))
}

fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut in_num = false;
    for ch in s.chars() {
        let is_d = ch.is_ascii_digit();
        if !buf.is_empty() && is_d != in_num {
            if in_num {
                parts.push((0, buf.parse::<u64>().unwrap_or(0), String::new()));
            } else {
                parts.push((1, 0, buf.to_ascii_lowercase()));
            }
            buf.clear();
        }
        in_num = is_d;
        buf.push(ch);
    }
    if !buf.is_empty() {
        if in_num {
            parts.push((0, buf.parse::<u64>().unwrap_or(0), String::new()));
        } else {
            parts.push((1, 0, buf.to_ascii_lowercase()));
        }
    }
    parts
}

fn count_cbz_image_entries(path: &Path) -> usize {
    let Ok(f) = File::open(path) else {
        return 0;
    };
    let Ok(archive) = ZipArchive::new(f) else {
        return 0;
    };
    (0..archive.len())
        .filter(|&i| {
            archive
                .name_for_index(i)
                .is_some_and(is_image_entry_name)
        })
        .count()
}

pub fn scan_folder_cbz_chapters(folder: &Path) -> Vec<OfflineCbzChapter> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut chapters = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() || !is_cbz_archive(&p) {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file_name)
            .to_string();
        let ch_num = extract_first_chapter_float(&stem);
        let unit_key = ch_num
            .map(format_chapter_unit)
            .unwrap_or_else(|| normalize_search_text(&stem));
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let page_count = count_cbz_image_entries(&p);
        let title = ch_num
            .map(|n| format!("Chapter {}", format_chapter_unit(n)))
            .unwrap_or(stem);
        chapters.push(OfflineCbzChapter {
            title,
            chapter_number: ch_num,
            unit_key,
            cbz_path: p.to_string_lossy().to_string(),
            file_name,
            size_bytes,
            page_count,
        });
    }
    // Newest chapter first (matches online reader chapter lists!)
    chapters.sort_by(|a, b| match (b.chapter_number, a.chapter_number) {
        (Some(fb), Some(fa)) => fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal),
        _ => natural_key(&b.file_name).cmp(&natural_key(&a.file_name)),
    });
    chapters
}

/// Automatically scans the user's Manga folder on disk to detect all offline-downloaded mangas & CBZ chapters!
pub fn scan_offline_manga_library(
    manga_root: &Path,
    library: &Arc<Mutex<UserLibraryStore>>,
) -> Vec<OfflineMangaFolder> {
    if !manga_root.exists() {
        return Vec::new();
    }

    // Build fast normalized-title -> cover lookup from UserLibraryStore
    let cover_lookup: HashMap<String, String> = library
        .lock()
        .map(|g| {
            let mut m = HashMap::new();
            for e in g.data().entries.values() {
                if e.media_kind == "manga" && !e.cover_url.is_empty() {
                    m.insert(normalize_search_text(&e.title), e.cover_url.clone());
                    for a in &e.aliases {
                        m.insert(normalize_search_text(a), e.cover_url.clone());
                    }
                }
            }
            m
        })
        .unwrap_or_default();

    let mut folders = Vec::new();
    let Ok(entries) = fs::read_dir(manga_root) else {
        return folders;
    };

    let mut loose_root_cbz = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let chapters = scan_folder_cbz_chapters(&p);
            if chapters.is_empty() {
                continue;
            }
            let manga_title = entry.file_name().to_string_lossy().to_string();
            let norm = normalize_search_text(&manga_title);
            let cover_url = cover_lookup.get(&norm).cloned();
            let total_size_bytes: u64 = chapters.iter().map(|c| c.size_bytes).sum();
            folders.push(OfflineMangaFolder {
                manga_title,
                folder_path: p.to_string_lossy().to_string(),
                cover_url,
                chapter_count: chapters.len(),
                total_size_bytes,
                chapters,
            });
        } else if p.is_file() && is_cbz_archive(&p) {
            loose_root_cbz.push(p);
        }
    }

    if !loose_root_cbz.is_empty() {
        let chapters = scan_folder_cbz_chapters(manga_root);
        let total_size_bytes: u64 = chapters.iter().map(|c| c.size_bytes).sum();
        folders.push(OfflineMangaFolder {
            manga_title: "Arquivos CBZ Avulsos".to_string(),
            folder_path: manga_root.to_string_lossy().to_string(),
            cover_url: None,
            chapter_count: chapters.len(),
            total_size_bytes,
            chapters,
        });
    }

    folders.sort_by_key(|a| a.manga_title.to_lowercase());
    folders
}

/// Finds all offline `.cbz` chapters already downloaded on disk for a specific manga title!
pub fn find_offline_chapters_for_manga(
    manga_root: &Path,
    manga_title: &str,
    aliases: &[String],
) -> Vec<OfflineCbzChapter> {
    if !manga_root.exists() {
        return Vec::new();
    }
    let direct = manga_root.join(sanitize_windows_folder_name(manga_title));
    if direct.is_dir() {
        let chs = scan_folder_cbz_chapters(&direct);
        if !chs.is_empty() {
            return chs;
        }
    }
    let mut norms: Vec<String> = vec![normalize_search_text(manga_title)];
    for a in aliases {
        let na = normalize_search_text(a);
        if na.len() >= 3 && !norms.contains(&na) {
            norms.push(na);
        }
    }
    if let Ok(entries) = fs::read_dir(manga_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            let nf = normalize_search_text(&fname);
            if norms.iter().any(|n| n == &nf) {
                return scan_folder_cbz_chapters(&p);
            }
        }
    }
    Vec::new()
}

/// Encodes a local CBZ page as a `cbz://` virtual URL understood by both the reader AND the AI OCR translator!
pub fn encode_cbz_page_url(cbz_path: &str, entry_name: &str) -> String {
    let p_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(cbz_path.as_bytes());
    let e_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(entry_name.as_bytes());
    format!("cbz://{p_b64}/{e_b64}")
}

pub fn decode_cbz_page_url(virtual_url: &str) -> Option<(PathBuf, String)> {
    let rest = virtual_url.strip_prefix("cbz://")?;
    let (p_b64, e_b64) = rest.split_once('/')?;
    let p_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(p_b64)
        .ok()?;
    let e_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(e_b64)
        .ok()?;
    let path_str = String::from_utf8(p_bytes).ok()?;
    let entry_str = String::from_utf8(e_bytes).ok()?;
    Some((PathBuf::from(path_str), entry_str))
}

/// Lists all naturally sorted image pages inside any local `.cbz`/`.zip` archive for instant offline reading!
pub fn list_cbz_chapter_pages(cbz_path: &str) -> AppResult<MangaChapterPagesResponse> {
    let path = PathBuf::from(cbz_path.trim());
    if !path.is_file() {
        return Err(AppError::Validation(format!(
            "Arquivo CBZ não encontrado: {cbz_path}"
        )));
    }
    let file = File::open(&path)?;
    let archive = ZipArchive::new(file)
        .map_err(|e| AppError::Parse(format!("CBZ/ZIP inválido: {e}")))?;

    let mut names: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.name_for_index(i).map(str::to_string))
        .filter(|name| is_image_entry_name(name))
        .collect();
    names.sort_by_key(|n| natural_key(n));

    let pages: Vec<MangaChapterPage> = names
        .into_iter()
        .enumerate()
        .map(|(idx, entry)| MangaChapterPage {
            index: idx,
            image_url: encode_cbz_page_url(cbz_path, &entry),
            referer: "offline://cbz".to_string(),
        })
        .collect();

    Ok(MangaChapterPagesResponse {
        chapter_url: cbz_path.to_string(),
        source_id: "local_cbz".to_string(),
        referer: "offline://cbz".to_string(),
        pages,
    })
}

/// Reads raw image bytes + MIME directly out of a local `.cbz` archive (used by offline reader & AI OCR!)
pub fn read_cbz_page_bytes(cbz_path: &Path, entry_name: &str) -> AppResult<(String, Vec<u8>)> {
    let file = File::open(cbz_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| AppError::Parse(format!("CBZ/ZIP inválido: {e}")))?;
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|e| AppError::Parse(format!("Página '{entry_name}' ausente no CBZ: {e}")))?;
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes)?;

    let low = entry_name.to_ascii_lowercase();
    let mime = if low.ends_with(".png") {
        "image/png"
    } else if low.ends_with(".webp") {
        "image/webp"
    } else if low.ends_with(".gif") {
        "image/gif"
    } else if low.ends_with(".avif") {
        "image/avif"
    } else {
        "image/jpeg"
    };
    Ok((mime.to_string(), bytes))
}

/// Converts an `OfflineCbzChapter` into a `MangaChapterItem` directly playable inside `MangaReaderModal`!
#[allow(dead_code)]
pub fn offline_chapter_to_reader_item(ch: &OfflineCbzChapter) -> MangaChapterItem {
    MangaChapterItem {
        id: format!("local_cbz:{}", ch.cbz_path),
        source_id: "local_cbz".to_string(),
        source_name: "Offline CBZ".to_string(),
        title: ch.title.clone(),
        chapter_number: ch.chapter_number,
        unit_key: ch.unit_key.clone(),
        url: ch.cbz_path.clone(),
        date_label: Some(format!("Offline · {} págs", ch.page_count)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn creates_scans_and_reads_offline_cbz_with_natural_page_order() {
        let dir = tempdir().expect("tmp");
        let manga_dir = dir.path().join("Solo Leveling");
        fs::create_dir_all(&manga_dir).expect("mkdir");
        let cbz_path = manga_dir.join("Cap 0012 - Solo Leveling.cbz");

        {
            let f = File::create(&cbz_path).expect("create cbz");
            let mut z = ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            // Write out of lexicographic order (10.jpg before 2.jpg) to prove natural sort!
            for name in ["10.jpg", "2.jpg", "1.png"] {
                z.start_file(name, opts).expect("entry");
                z.write_all(name.as_bytes()).expect("write");
            }
            z.finish().expect("finish");
        }

        let scanned = scan_folder_cbz_chapters(&manga_dir);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].chapter_number, Some(12.0));
        assert_eq!(scanned[0].unit_key, "12");
        assert_eq!(scanned[0].page_count, 3);

        let pages = list_cbz_chapter_pages(&scanned[0].cbz_path).expect("list pages");
        assert_eq!(pages.pages.len(), 3);
        let (_, e0) = decode_cbz_page_url(&pages.pages[0].image_url).expect("decode 0");
        let (_, e1) = decode_cbz_page_url(&pages.pages[1].image_url).expect("decode 1");
        let (_, e2) = decode_cbz_page_url(&pages.pages[2].image_url).expect("decode 2");
        assert_eq!(e0, "1.png");
        assert_eq!(e1, "2.jpg");
        assert_eq!(e2, "10.jpg");

        let (mime, raw) = read_cbz_page_bytes(&cbz_path, &e0).expect("read page");
        assert_eq!(mime, "image/png");
        assert_eq!(raw, b"1.png");
    }
}

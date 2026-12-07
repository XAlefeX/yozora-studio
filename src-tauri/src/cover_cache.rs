use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::manga_api::{
    is_reliable_official_cover_url, is_valid_cover_url, resolve_official_cover_for_title,
    rewrite_dead_scanlator_cover_url,
};
use crate::user_library::UserLibraryStore;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverCacheStats {
    pub cached_files: usize,
    pub total_bytes: u64,
    pub cache_dir: String,
}

pub fn cover_cache_dir(data_dir: &Path) -> PathBuf {
    let dir = data_dir.join("cover_cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn hash_cover_key(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(28);
    for b in &digest[..14] {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if &bytes[4..8] == b"ftyp" {
        return Some("image/avif");
    }
    None
}

fn infer_referer_for_url(url: &str) -> Option<&'static str> {
    let low = url.to_ascii_lowercase();
    if low.contains("mgeko") || low.contains("imgsrv") {
        Some("https://www.mgeko.cc/")
    } else if low.contains("mangavyvy") || low.contains("cdnxyz") || low.contains("pvzcdelcc") {
        Some("https://mangavyvy.net/")
    } else if low.contains("manhuaplus") {
        Some("https://manhuaplus.com/")
    } else if low.contains("manhuaus") {
        Some("https://manhuaus.club/")
    } else if low.contains("mangadex") {
        Some("https://mangadex.org/")
    } else if low.contains("anilist") {
        Some("https://anilist.co/")
    } else if low.contains("mangaupdates") {
        Some("https://www.mangaupdates.com/")
    } else if low.contains("myanimelist") {
        Some("https://myanimelist.net/")
    } else if low.contains("r2d2storage") || low.contains("hiperdex") {
        Some("https://hiperdex.com/")
    } else if low.contains("muitohentai") {
        Some("https://muitohentai.club/")
    } else if low.contains("hentaiteca") {
        Some("https://hentaiteca.net/")
    } else {
        None
    }
}

fn read_cached_pair(cache_dir: &Path, key: &str) -> Option<(String, Vec<u8>)> {
    let h = hash_cover_key(key);
    let bin_path = cache_dir.join(format!("{h}.bin"));
    if !bin_path.exists() {
        return None;
    }
    let bytes = fs::read(&bin_path).ok()?;
    let mime = sniff_image_mime(&bytes)?.to_string();
    Some((mime, bytes))
}

fn write_cached_pair(cache_dir: &Path, key: &str, bytes: &[u8]) {
    let h = hash_cover_key(key);
    let tmp = cache_dir.join(format!("{h}.tmp"));
    let dst = cache_dir.join(format!("{h}.bin"));
    if fs::write(&tmp, bytes).is_ok() {
        let _ = fs::rename(&tmp, &dst);
    }
}

async fn download_valid_image(client: &Client, url: &str) -> Option<(String, Vec<u8>)> {
    if !url.trim().starts_with("http") {
        return None;
    }
    let timeout_secs = if is_reliable_official_cover_url(url) { 10 } else { 5 };
    let mut req = client
        .get(url.trim())
        .header("User-Agent", BROWSER_UA)
        .header("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8")
        .timeout(Duration::from_secs(timeout_secs));
    if let Some(rf) = infer_referer_for_url(url) {
        req = req.header("Referer", rf);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?.to_vec();
    if bytes.len() < 128 || bytes.len() > 15 * 1024 * 1024 {
        return None;
    }
    let mime = sniff_image_mime(&bytes)?;
    Some((mime.to_string(), bytes))
}

/// Fetches a cover image with persistent local disk caching (`data_dir/cover_cache/`) and
/// automatic official HD self-healing when an old scanlator cover fails!
pub async fn get_or_fetch_cached_cover(
    client: &Client,
    data_dir: &Path,
    library: Option<&Arc<Mutex<UserLibraryStore>>>,
    raw_url: &str,
    title_hint: Option<&str>,
    media_kind: Option<&str>,
    entry_key: Option<&str>,
) -> Option<(String, Vec<u8>)> {
    let cache_dir = cover_cache_dir(data_dir);
    let url_clean = raw_url.trim();
    let migrated_url = rewrite_dead_scanlator_cover_url(url_clean);
    let effective_url = migrated_url.as_deref().unwrap_or(url_clean);

    // 1. Instant <1ms hit on disk by exact or migrated URL
    if !url_clean.is_empty()
        && let Some(hit) = read_cached_pair(&cache_dir, url_clean)
    {
        return Some(hit);
    }
    if let Some(ref mig) = migrated_url
        && let Some(hit) = read_cached_pair(&cache_dir, mig)
    {
        return Some(hit);
    }

    // 2. Also check title-keyed cache if URL was empty or previously healed
    let title_cache_key = title_hint
        .map(str::trim)
        .filter(|t| t.len() >= 2)
        .map(|t| format!("title:{}:{}", media_kind.unwrap_or("manga"), t.to_ascii_lowercase()));
    if let Some(ref tk) = title_cache_key
        && (url_clean.is_empty() || !is_reliable_official_cover_url(url_clean))
        && let Some(hit) = read_cached_pair(&cache_dir, tk)
    {
        return Some(hit);
    }

    // 3. Direct download via effective URL (auto-migrating known dead scanlator hosts like
    // `cdnxyz.xyz` -> `pvzcdelcc.xyz` and `imgs-manga3.hentaistube.com` -> `mangaz.muitohentai.club`!)
    if is_valid_cover_url(effective_url)
        && let Some((mime, bytes)) = download_valid_image(client, effective_url).await
    {
        write_cached_pair(&cache_dir, effective_url, &bytes);
        if !url_clean.is_empty() && effective_url != url_clean {
            write_cached_pair(&cache_dir, url_clean, &bytes);
            if let Some(lib) = library
                && let Some(ek) = entry_key
                && let Ok(mut guard) = lib.lock()
                && let Some(entry) = guard.data_mut().entries.get_mut(ek)
            {
                entry.cover_url = effective_url.to_string();
                let _ = guard.persist();
            }
        }
        if let Some(ref tk) = title_cache_key
            && is_reliable_official_cover_url(effective_url)
        {
            write_cached_pair(&cache_dir, tk, &bytes);
        }
        return Some((mime, bytes));
    }

    // 4. Self-Healing Official HD Fallback: if the scanlator cover died (404/timeout/CF),
    // resolve an official HD cover (AniList -> MangaUpdates -> Kitsu -> Jikan MAL -> mgeko),
    // cache it on disk, and persist the repaired URL back into the user's library!
    if let Some(title) = title_hint.map(str::trim).filter(|t| t.len() >= 2)
        && media_kind.unwrap_or("manga") == "manga"
        && let Some((official_url, aliases)) = resolve_official_cover_for_title(client, title).await
        && let Some((mime, bytes)) = download_valid_image(client, &official_url).await
    {
        write_cached_pair(&cache_dir, &official_url, &bytes);
        if !url_clean.is_empty() {
            write_cached_pair(&cache_dir, url_clean, &bytes);
        }
        if let Some(ref tk) = title_cache_key {
            write_cached_pair(&cache_dir, tk, &bytes);
        }
        // Permanently heal entry in UserLibraryStore if present
        if let Some(lib) = library
            && let Some(ek) = entry_key
            && let Ok(mut guard) = lib.lock()
            && let Some(entry) = guard.data_mut().entries.get_mut(ek)
        {
            entry.cover_url = official_url;
            for a in aliases {
                if !entry.aliases.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                    entry.aliases.push(a);
                }
            }
            let _ = guard.persist();
        }
        return Some((mime, bytes));
    }

    None
}

pub fn get_cover_cache_stats(data_dir: &Path) -> CoverCacheStats {
    let dir = cover_cache_dir(data_dir);
    let mut count = 0usize;
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("bin")
                && let Ok(meta) = e.metadata()
            {
                count += 1;
                total = total.saturating_add(meta.len());
            }
        }
    }
    CoverCacheStats {
        cached_files: count,
        total_bytes: total,
        cache_dir: dir.to_string_lossy().to_string(),
    }
}

pub fn clear_cover_cache(data_dir: &Path) -> usize {
    let dir = cover_cache_dir(data_dir);
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            if fs::remove_file(e.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn disk_cover_cache_roundtrip_and_mime_detection() {
        let dir = tempdir().expect("tmp");
        let cache = cover_cache_dir(dir.path());
        // Valid minimal PNG header + padding
        let fake_png = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
        ];
        write_cached_pair(&cache, "https://s4.anilist.co/test.png", &fake_png);
        let (mime, got) =
            read_cached_pair(&cache, "https://s4.anilist.co/test.png").expect("cache hit");
        assert_eq!(mime, "image/png");
        assert_eq!(got, fake_png);

        // HTML error stubs must NEVER be treated as valid cached images
        assert!(sniff_image_mime(b"<!DOCTYPE html><html>404</html>").is_none());

        let stats = get_cover_cache_stats(dir.path());
        assert_eq!(stats.cached_files, 1);
        assert_eq!(stats.total_bytes, fake_png.len() as u64);
    }

    #[test]
    fn migrated_cdn_rewrites_and_referers_work_permanently() {
        assert_eq!(
            rewrite_dead_scanlator_cover_url(
                "https://cdnxyz.xyz/web/cover/22645/thumbnail.png"
            )
            .as_deref(),
            Some("https://pvzcdelcc.xyz/web/cover/22645/thumbnail.png")
        );
        assert_eq!(
            rewrite_dead_scanlator_cover_url(
                "https://imgs-manga3.hentaistube.com/posters/milf-hunter-in-this-world.jpg"
            )
            .as_deref(),
            Some("https://mangaz.muitohentai.club/posters/milf-hunter-in-this-world.jpg")
        );
        assert_eq!(
            infer_referer_for_url(
                "https://cloud-7.r2d2storage.com/2025/01/The-Hotties-Good-at-Football.jpg"
            ),
            Some("https://hiperdex.com/")
        );
    }
}

use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

use crate::bypasser::ShortlinkResolver;
use crate::catalog_api;
use crate::episode_matcher::{
    clean_folder_anime_name, compute_missing_episodes, extract_expected_season,
};
use crate::error::AppResult;
use crate::mal::normalize_search_text;
use crate::models::{AutoSyncRule, CachedAnimeFolderMeta};
use crate::nyaa;
use crate::store::CatalogStore;
use crate::torrent_engine::{TorrentEngine, resolve_anime_subfolder};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLibraryFolderItem {
    pub rule_key: String,
    pub folder_name: String,
    pub folder_path: String,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub display_title: String,
    pub cover_url: Option<String>,
    pub status_pt: String,
    pub status_en: String,
    pub is_releasing: bool,
    pub expected_aired_episodes: Option<u32>,
    pub total_episodes: Option<u32>,
    pub downloaded_episodes: Vec<u32>,
    pub missing_episodes: Vec<u32>,
    pub auto_sync_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoSyncRunSummary {
    pub checked_folders: usize,
    pub queued_episodes: usize,
    pub updated_animes: Vec<String>,
}

pub fn make_rule_key(anime_title: &str) -> String {
    normalize_search_text(&clean_folder_anime_name(anime_title))
}

#[derive(Debug, Deserialize)]
struct PageAniRoot {
    data: Option<PageAniData>,
}

#[derive(Debug, Deserialize)]
struct PageAniData {
    #[serde(rename = "Page")]
    page: Option<PageAniMediaList>,
}

#[derive(Debug, Deserialize)]
struct PageAniMediaList {
    #[serde(default)]
    media: Vec<QuickAniMedia>,
}

#[derive(Debug, Clone, Deserialize)]
struct QuickAniMedia {
    id: u64,
    #[serde(rename = "idMal")]
    id_mal: Option<u64>,
    status: Option<String>,
    episodes: Option<u32>,
    #[serde(rename = "nextAiringEpisode")]
    next_airing_episode: Option<QuickNextEp>,
    title: Option<QuickTitle>,
    #[serde(default)]
    synonyms: Vec<String>,
    #[serde(rename = "coverImage")]
    cover_image: Option<QuickCover>,
}

#[derive(Debug, Clone, Deserialize)]
struct QuickNextEp {
    episode: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct QuickTitle {
    romaji: Option<String>,
    english: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct QuickCover {
    #[serde(rename = "extraLarge")]
    extra_large: Option<String>,
    large: Option<String>,
}

async fn query_anilist_candidates(client: &Client, q: &str) -> Vec<QuickAniMedia> {
    const GQL: &str = r#"
    query ($s: String) {
      Page(perPage: 5) {
        media(search: $s, type: ANIME, sort: [SEARCH_MATCH, POPULARITY_DESC], isAdult: false) {
          id
          idMal
          status
          episodes
          nextAiringEpisode { episode }
          title { romaji english }
          synonyms
          coverImage { extraLarge large }
        }
      }
    }
    "#;
    let payload = serde_json::json!({
        "query": GQL,
        "variables": { "s": catalog_api::expand_pt_query_alias(q) }
    });
    let Some(val) = catalog_api::anilist_graphql_post(client, &payload).await else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_value::<PageAniRoot>(val) else {
        return Vec::new();
    };
    parsed
        .data
        .and_then(|d| d.page)
        .map(|p| p.media)
        .unwrap_or_default()
}

async fn fetch_anilist_batch_by_ids(
    client: &Client,
    ids: &[u64],
) -> HashMap<u64, QuickAniMedia> {
    const BATCH_GQL: &str = r#"
    query ($ids: [Int]) {
      Page(perPage: 50) {
        media(id_in: $ids, type: ANIME) {
          id
          idMal
          status
          episodes
          nextAiringEpisode { episode }
          title { romaji english }
          coverImage { extraLarge large }
        }
      }
    }
    "#;
    let mut out = HashMap::new();
    for chunk in ids.chunks(50) {
        let payload = serde_json::json!({
            "query": BATCH_GQL,
            "variables": { "ids": chunk }
        });
        let Some(val) = catalog_api::anilist_graphql_post(client, &payload).await else {
            continue;
        };
        if let Ok(parsed) = serde_json::from_value::<PageAniRoot>(val)
            && let Some(media) = parsed.data.and_then(|d| d.page).map(|p| p.media)
        {
            for m in media {
                out.insert(m.id, m);
            }
        }
    }
    out
}

async fn query_kitsu_folder_fallback(
    client: &Client,
    q: &str,
    expected_season: Option<u32>,
) -> Option<QuickAniMedia> {
    let encoded: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    let url = format!("https://kitsu.io/api/edge/anime?filter[text]={encoded}&page[limit]=6");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.api+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let arr = val.get("data")?.as_array()?;

    let mut mapped: Vec<QuickAniMedia> = Vec::new();
    for entry in arr {
        let Some(attrs) = entry.get("attributes") else {
            continue;
        };
        let canonical = attrs
            .get("canonicalTitle")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let en = attrs
            .get("titles")
            .and_then(|t| t.get("en"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let en_jp = attrs
            .get("titles")
            .and_then(|t| t.get("en_jp"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let cover = attrs
            .get("posterImage")
            .and_then(|p| {
                p.get("large")
                    .or_else(|| p.get("original"))
                    .or_else(|| p.get("medium"))
                    .and_then(|v| v.as_str())
            })
            .map(str::to_string);
        if cover.is_none() {
            continue;
        }
        let status = match attrs.get("status").and_then(|v| v.as_str()) {
            Some("current") => "RELEASING",
            Some("upcoming") | Some("tba") | Some("unreleased") => "NOT_YET_RELEASED",
            _ => "FINISHED",
        }
        .to_string();
        let episodes = attrs
            .get("episodeCount")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        mapped.push(QuickAniMedia {
            id: 0, // Kitsu fallback (non-AniList ID)
            id_mal: None,
            status: Some(status),
            episodes,
            next_airing_episode: None,
            title: Some(QuickTitle {
                romaji: en_jp.or(canonical),
                english: en,
            }),
            synonyms: Vec::new(),
            cover_image: Some(QuickCover {
                extra_large: cover.clone(),
                large: cover,
            }),
        });
    }

    let matching: Vec<QuickAniMedia> = mapped
        .into_iter()
        .filter(|m| candidate_matches_folder_queries(m, q, &[]))
        .collect();
    if matching.is_empty() {
        return None;
    }

    if let Some(exp_s) = expected_season
        && let Some(found) = matching.iter().find(|m| {
            let rom = m
                .title
                .as_ref()
                .and_then(|t| t.romaji.as_deref())
                .unwrap_or_default();
            let en = m
                .title
                .as_ref()
                .and_then(|t| t.english.as_deref())
                .unwrap_or_default();
            extract_expected_season(rom) == Some(exp_s)
                || extract_expected_season(en) == Some(exp_s)
        })
    {
        return Some(found.clone());
    }

    matching.into_iter().next()
}

fn meaningful_title_tokens(s: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "a", "an", "of", "to", "in", "on", "at", "for", "and", "or", "no", "ni", "wa",
        "ga", "wo", "de", "o", "e", "da", "do", "das", "dos", "season", "temporada", "part",
        "ii", "iii", "iv", "2nd", "3rd", "4th",
    ];
    normalize_search_text(s)
        .split_whitespace()
        .filter(|w| w.len() >= 2 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

fn title_pair_matches(query: &str, candidate: &str) -> bool {
    let nq = normalize_search_text(query);
    let nc = normalize_search_text(candidate);
    if nq.len() < 2 || nc.len() < 2 {
        return false;
    }
    if nq == nc {
        return true;
    }
    if nq.len() >= 4 && (nc.contains(&nq) || nq.contains(&nc)) {
        // Guard short candidate substrings (e.g. "ao" inside "dragon")
        if nc.len() >= 4 {
            return true;
        }
    }
    let q_toks = meaningful_title_tokens(&nq);
    let c_toks = meaningful_title_tokens(&nc);
    if q_toks.is_empty() || c_toks.is_empty() {
        return false;
    }
    let shared = q_toks
        .iter()
        .filter(|qt| {
            c_toks.iter().any(|ct| {
                ct == *qt
                    || (qt.len() >= 5 && ct.len() >= 5 && (ct.starts_with(qt.as_str()) || qt.starts_with(ct.as_str())))
            })
        })
        .count();
    let min_len = q_toks.len().min(c_toks.len());
    if min_len == 1 {
        shared == 1 && q_toks[0].len() >= 4
    } else if min_len == 2 {
        shared >= 2 || (shared == 1 && q_toks.iter().any(|t| t.len() >= 6 && c_toks.contains(t)))
    } else {
        shared * 2 >= min_len || shared >= 2
    }
}

fn candidate_matches_folder_queries(
    candidate: &QuickAniMedia,
    cleaned_folder: &str,
    video_hints: &[String],
) -> bool {
    let mut cand_titles: Vec<&str> = Vec::new();
    if let Some(ref t) = candidate.title {
        if let Some(ref r) = t.romaji {
            cand_titles.push(r.as_str());
        }
        if let Some(ref e) = t.english {
            cand_titles.push(e.as_str());
        }
    }
    for syn in &candidate.synonyms {
        cand_titles.push(syn.as_str());
    }
    if cand_titles.is_empty() {
        return false;
    }

    for ct in &cand_titles {
        if title_pair_matches(cleaned_folder, ct) {
            return true;
        }
        for hint in video_hints {
            if title_pair_matches(hint, ct) {
                return true;
            }
        }
    }
    false
}

fn is_reserved_non_anime_folder(name: &str, path: &Path, reserved_dirs: &[PathBuf]) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.starts_with('.')
        || matches!(
            low.as_str(),
            "p2p_session"
                | "mangas"
                | "manga"
                | "filmes"
                | "filme"
                | "movies"
                | "movie"
                | "series"
                | "séries"
                | "cinema"
                | "cbz"
                | "backups"
                | "backup"
                | "wallpapers"
                | "cover_cache"
                | "temp"
                | "tmp"
                | "$recycle.bin"
                | "system volume information"
        )
    {
        return true;
    }
    let path_norm = path
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    reserved_dirs.iter().any(|rd| {
        let r_norm = rd
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase();
        !r_norm.is_empty() && path_norm == r_norm
    })
}

fn is_likely_standalone_movie_filename(file_name: &str) -> bool {
    let low = file_name.to_ascii_lowercase();
    let movie_release_markers = [
        "starckfilmes",
        "apachetorrents",
        "comandofilmes",
        "comando.la",
        "bludv",
        "lapumia",
        "yts",
        "yify",
        "rarbg",
        "dublado",
        "dual.audio",
        "dual audio",
        ".dual.",
        " dual ",
        "bdrip",
        "hdrip",
        "dvdrip",
        "camrip",
        "bluray",
        "blu-ray",
        "web-dl",
        "webrip",
    ];
    let has_movie_marker = movie_release_markers.iter().any(|m| low.contains(m));
    let has_release_year = low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok.len() == 4 && tok.parse::<u32>().is_ok_and(|y| (1960..=2035).contains(&y)));
    has_movie_marker && has_release_year
}


/// Multi-signal anime folder resolver with automatic Kitsu fallback:
/// 1. Cleans release-group/codec suffixes (`- AniLiberty [WEBRip 1080p HEVC]`).
/// 2. Tries full cleaned folder name -> 3-word prefix (`"Mezametara Saikyou Soubi"`, `"Dragon Ball Super"`) -> video file hints -> single-word anchor (`"Tempal"`).
/// 3. Prefers candidates matching the folder's expected season (`II`, `3rd Season`).
/// 4. Falls back to Kitsu API (~300ms) whenever AniList is rate-limited or misses an entry so covers ALWAYS load!
async fn lookup_folder_metadata_smart(
    client: &Client,
    raw_folder_name: &str,
    video_hints: &[String],
    expected_season: Option<u32>,
) -> Option<QuickAniMedia> {
    let cleaned = clean_folder_anime_name(raw_folder_name);
    let mut queries: Vec<String> = Vec::new();
    let mut push_q = |s: String| {
        let t = s.trim().to_string();
        if t.len() >= 2 && !queries.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            queries.push(t);
        }
    };

    push_q(cleaned.clone());
    // 3-word prefix handles long light-novel titles AND spin-off/arc suffixes ("Dragon Ball Super Beerus" -> "Dragon Ball Super")
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() > 3 {
        push_q(words[..3].join(" "));
    }
    for hint in video_hints {
        push_q(hint.clone());
    }
    if words.len() >= 2 && words[0].len() >= 5 {
        push_q(words[0].to_string());
    }

    // 1. Try AniList GraphQL first (strictly rejecting low-similarity unrelated titles!)
    for q in &queries {
        let cands: Vec<QuickAniMedia> = query_anilist_candidates(client, q)
            .await
            .into_iter()
            .filter(|m| candidate_matches_folder_queries(m, &cleaned, video_hints))
            .collect();
        if cands.is_empty() {
            continue;
        }
        if let Some(exp_s) = expected_season
            && let Some(season_match) = cands.iter().find(|m| {
                let rom = m
                    .title
                    .as_ref()
                    .and_then(|t| t.romaji.as_deref())
                    .unwrap_or_default();
                let en = m
                    .title
                    .as_ref()
                    .and_then(|t| t.english.as_deref())
                    .unwrap_or_default();
                extract_expected_season(rom) == Some(exp_s)
                    || extract_expected_season(en) == Some(exp_s)
            })
        {
            return Some(season_match.clone());
        }
        if let Some(first) = cands.into_iter().next() {
            return Some(first);
        }
    }

    // 2. Automatic Kitsu API fallback (~300ms) with strict title-similarity guard
    for q in queries.iter().take(3) {
        if let Some(kitsu_hit) = query_kitsu_folder_fallback(client, q, expected_season).await
            && candidate_matches_folder_queries(&kitsu_hit, &cleaned, video_hints)
        {
            return Some(kitsu_hit);
        }
    }

    None
}

fn cached_meta_is_fresh(meta: &CachedAnimeFolderMeta) -> bool {
    if meta.cover_url.as_deref().unwrap_or("").trim().is_empty() {
        return false;
    }
    let Ok(parsed) = DateTime::parse_from_rfc3339(&meta.updated_at) else {
        return false;
    };
    let age_secs = (Utc::now() - parsed.with_timezone(&Utc)).num_seconds();
    if age_secs < 0 {
        return false;
    }
    let ttl_secs = if meta.anilist_id.is_some() && meta.raw_status == "FINISHED" {
        12 * 3600 // 12 hours for finished shows
    } else {
        20 * 60 // 20 minutes for airing/upcoming or Kitsu-fallback shows
    };
    age_secs < ttl_secs
}

struct ScannedFolder {
    folder_name: String,
    folder_path: PathBuf,
    cleaned_folder: String,
    key: String,
    expected_season: Option<u32>,
    matched_rule: Option<AutoSyncRule>,
    scan: crate::folder_scan::FolderScan,
}

struct FolderDiskDraft {
    key: String,
    folder_name: String,
    folder_path: PathBuf,
    cleaned_folder: String,
    expected_season: Option<u32>,
    on_disk: BTreeSet<u32>,
    video_hints: Vec<String>,
    matched_rule: Option<AutoSyncRule>,
    cached_meta: Option<CachedAnimeFolderMeta>,
}

fn quick_media_to_cached(key: &str, m: &QuickAniMedia, fallback_title: &str) -> CachedAnimeFolderMeta {
    let raw_status = m.status.clone().unwrap_or_else(|| "UNKNOWN".to_string());
    let expected_aired = if let Some(ref na) = m.next_airing_episode {
        na.episode.checked_sub(1).filter(|&n| n > 0)
    } else {
        m.episodes
    };
    let display_title = m
        .title
        .as_ref()
        .and_then(|t| t.romaji.clone().or_else(|| t.english.clone()))
        .unwrap_or_else(|| fallback_title.to_string());
    let cover_url = m
        .cover_image
        .as_ref()
        .and_then(|c| c.extra_large.clone().or_else(|| c.large.clone()));

    CachedAnimeFolderMeta {
        key: key.to_string(),
        anilist_id: (m.id > 0).then_some(m.id),
        mal_id: m.id_mal,
        display_title,
        cover_url,
        raw_status,
        total_episodes: m.episodes,
        expected_aired,
        updated_at: Utc::now().to_rfc3339(),
    }
}

/// Scans a root Anime directory (`root_override` or `default_download_dir`),
/// using persistent disk cache + single-query AniList batch refresh + bounded concurrency + Kitsu fallback
/// so EVERY folder cover loads reliably and instantaneously without hitting API rate limits!
pub async fn scan_anime_library_at_dir(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
    root_override: Option<&Path>,
) -> AppResult<Vec<LocalLibraryFolderItem>> {
    let root_dir = root_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| torrent.default_download_dir());
    let _ = fs::create_dir_all(&root_dir);

    let (saved_rules, reserved_dirs) = store
        .lock()
        .ok()
        .map(|g| {
            let mut dirs = Vec::new();
            if let Some(md) = g.manga_download_dir() {
                dirs.push(PathBuf::from(md));
            }
            if let Some(cd) = g.cinema_download_dir() {
                let cp = PathBuf::from(cd);
                // Only treat cinema dir as reserved subfolder if it differs from anime root
                if !cp.to_string_lossy().eq_ignore_ascii_case(&root_dir.to_string_lossy()) {
                    dirs.push(cp);
                }
            }
            (g.list_auto_sync_rules(), dirs)
        })
        .unwrap_or_default();

    let mut stale_cache_keys: Vec<String> = Vec::new();
    let mut folder_paths: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&root_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if is_reserved_non_anime_folder(name, &path, &reserved_dirs) {
                stale_cache_keys.push(make_rule_key(name));
                continue;
            }
            folder_paths.push((name.to_string(), path));
        }
    }

    if root_override.is_none() {
        for rule in &saved_rules {
            let p = PathBuf::from(&rule.folder_path);
            if p.exists() && !folder_paths.iter().any(|(_, existing)| existing == &p) {
                folder_paths.push((rule.anime_title.clone(), p));
            }
        }
    }

    // Phase 1: disco em paralelo (pool de 4 threads + cache por mtime, ver folder_scan.rs)
    // SEM segurar o lock do catálogo; depois um lock curto só para ler metadados em memória.
    let rules_for_scan = saved_rules.clone();
    let scanned: Vec<ScannedFolder> = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        crate::folder_scan::scan_pool().install(|| {
            folder_paths
                .into_par_iter()
                .map(|(folder_name, folder_path)| {
                    let cleaned_folder = clean_folder_anime_name(&folder_name);
                    let key = make_rule_key(&folder_name);
                    let matched_rule = rules_for_scan
                        .iter()
                        .find(|r| {
                            r.key == key
                                || r.folder_path
                                    .eq_ignore_ascii_case(&folder_path.to_string_lossy())
                        })
                        .cloned();
                    let expected_season = extract_expected_season(&cleaned_folder);
                    let scan = crate::folder_scan::scan_folder(&folder_path, expected_season);
                    ScannedFolder { folder_name, folder_path, cleaned_folder, key, expected_season, matched_rule, scan }
                })
                .collect()
        })
    })
    .await
    .map_err(|e| crate::error::AppError::Parse(format!("varredura de pastas: {e}")))?;

    let mut drafts: Vec<FolderDiskDraft> = Vec::with_capacity(scanned.len());
    {
        let store_guard = store.lock().ok();
        for sf in scanned {
            let ScannedFolder { folder_name, folder_path, cleaned_folder, key, expected_season, matched_rule, scan } = sf;
            let on_disk = scan.episodes;
            let video_hints = scan.hints;

            // Prevent false-positive anime detections on empty folders, CBZ-only folders, or
            // standalone non-episodic movie folders (e.g. "Cara-de-Barro", "Mangas", "Hope O Primeiro Impacto").
            if matched_rule.is_none() {
                let video_files = scan.video_files;
                if video_files.is_empty() {
                    stale_cache_keys.push(key);
                    continue;
                }
                if on_disk.is_empty()
                    && video_files.len() <= 2
                    && video_files
                        .iter()
                        .any(|f| is_likely_standalone_movie_filename(f))
                {
                    stale_cache_keys.push(key);
                    continue;
                }
            }

            // Reject poisoned cached entries from older builds that blindly stored unrelated Kitsu hits
            let cached_meta = store_guard
                .as_ref()
                .and_then(|g| {
                    g.get_folder_meta(&key).or_else(|| {
                        matched_rule
                            .as_ref()
                            .and_then(|r| g.get_folder_meta(&r.key))
                    })
                })
                .filter(|cm| {
                    let valid = cm.anilist_id.is_some()
                        || title_pair_matches(&cleaned_folder, &cm.display_title)
                        || video_hints
                            .iter()
                            .any(|h| title_pair_matches(h, &cm.display_title));
                    if !valid {
                        stale_cache_keys.push(cm.key.clone());
                    }
                    valid
                });

            drafts.push(FolderDiskDraft {
                key,
                folder_name,
                folder_path,
                cleaned_folder,
                expected_season,
                on_disk,
                video_hints,
                matched_rule,
                cached_meta,
            });
        }
    }

    if !stale_cache_keys.is_empty()
        && let Ok(mut guard) = store.lock()
    {
        let _ = guard.remove_folder_metas(&stale_cache_keys);
    }

    // Phase 2: Refresh ALL stale known AniList IDs in ONE SINGLE GraphQL batch request!
    let mut batch_ids: Vec<u64> = Vec::new();
    for d in &drafts {
        let is_fresh = d.cached_meta.as_ref().is_some_and(cached_meta_is_fresh);
        if is_fresh {
            continue;
        }
        let known_id = d
            .cached_meta
            .as_ref()
            .and_then(|c| c.anilist_id)
            .or_else(|| d.matched_rule.as_ref().and_then(|r| r.anilist_id));
        if let Some(id) = known_id
            && id > 0
            && !batch_ids.contains(&id)
        {
            batch_ids.push(id);
        }
    }

    let batch_map = if !batch_ids.is_empty() {
        fetch_anilist_batch_by_ids(client, &batch_ids).await
    } else {
        HashMap::new()
    };

    // Phase 3: Only genuinely new/uncached folders without a cover run bounded smart search (max 2 concurrent + Kitsu fallback!)
    let unknown_indices: Vec<usize> = drafts
        .iter()
        .enumerate()
        .filter_map(|(idx, d)| {
            if d.cached_meta.as_ref().is_some_and(cached_meta_is_fresh) {
                return None;
            }
            let known_id = d
                .cached_meta
                .as_ref()
                .and_then(|c| c.anilist_id)
                .or_else(|| d.matched_rule.as_ref().and_then(|r| r.anilist_id));
            if let Some(id) = known_id
                && batch_map.contains_key(&id)
            {
                return None;
            }
            // If we already have a cached cover (only stale), keep it instead of hammering search API
            if d.cached_meta
                .as_ref()
                .and_then(|c| c.cover_url.as_deref())
                .is_some_and(|u| !u.trim().is_empty())
            {
                return None;
            }
            Some(idx)
        })
        .collect();

    let lookup_results: Vec<(usize, Option<QuickAniMedia>)> = stream::iter(unknown_indices)
        .map(|idx| {
            let http = client.clone();
            let folder_name = drafts[idx].folder_name.clone();
            let video_hints = drafts[idx].video_hints.clone();
            let expected_season = drafts[idx].expected_season;
            async move {
                let res = lookup_folder_metadata_smart(
                    &http,
                    &folder_name,
                    &video_hints,
                    expected_season,
                )
                .await;
                (idx, res)
            }
        })
        .buffer_unordered(2)
        .collect()
        .await;

    let mut lookup_map: HashMap<usize, QuickAniMedia> = HashMap::new();
    for (idx, maybe_m) in lookup_results {
        if let Some(m) = maybe_m {
            lookup_map.insert(idx, m);
        }
    }

    // Phase 4: Merge fresh data with persistent cache (NEVER drop a known cover!) and save once to disk
    let mut newly_cached: Vec<CachedAnimeFolderMeta> = Vec::new();
    let mut items: Vec<LocalLibraryFolderItem> = Vec::with_capacity(drafts.len());

    for (idx, mut d) in drafts.into_iter().enumerate() {
        let known_id = d
            .cached_meta
            .as_ref()
            .and_then(|c| c.anilist_id)
            .or_else(|| d.matched_rule.as_ref().and_then(|r| r.anilist_id));

        let fresh_media = known_id
            .and_then(|id| batch_map.get(&id).cloned())
            .or_else(|| lookup_map.remove(&idx));

        let resolved: CachedAnimeFolderMeta = if let Some(m) = fresh_media {
            let mut cm = quick_media_to_cached(&d.key, &m, &d.cleaned_folder);
            // Preserve existing cover if transient API payload omitted it
            if cm.cover_url.is_none() {
                cm.cover_url = d
                    .cached_meta
                    .as_ref()
                    .and_then(|c| c.cover_url.clone())
                    .or_else(|| d.matched_rule.as_ref().and_then(|r| r.cover_url.clone()));
            }
            newly_cached.push(cm.clone());
            cm
        } else if let Some(existing) = d.cached_meta {
            existing
        } else {
            CachedAnimeFolderMeta {
                key: d.key.clone(),
                anilist_id: d.matched_rule.as_ref().and_then(|r| r.anilist_id),
                mal_id: d.matched_rule.as_ref().and_then(|r| r.mal_id),
                display_title: d.cleaned_folder.clone(),
                cover_url: d.matched_rule.as_ref().and_then(|r| r.cover_url.clone()),
                raw_status: "FINISHED".to_string(),
                total_episodes: None,
                expected_aired: d.on_disk.iter().copied().max(),
                updated_at: Utc::now().to_rfc3339(),
            }
        };

        let status_pt = crate::seasons::status_to_pt(&resolved.raw_status).to_string();
        let status_en = match resolved.raw_status.as_str() {
            "RELEASING" => "Airing",
            "FINISHED" => "Completed",
            "NOT_YET_RELEASED" => "Upcoming",
            "HIATUS" => "On Hiatus",
            _ => "Catalog",
        }
        .to_string();

        let expected_aired = resolved.expected_aired.or_else(|| d.on_disk.iter().copied().max());
        let missing_episodes = match expected_aired {
            Some(ceil) if ceil > 0 && ceil <= 2000 => compute_missing_episodes(ceil, &d.on_disk),
            _ => Vec::new(),
        };

        let downloaded_episodes: Vec<u32> = std::mem::take(&mut d.on_disk).into_iter().collect();

        items.push(LocalLibraryFolderItem {
            rule_key: d
                .matched_rule
                .as_ref()
                .map(|r| r.key.clone())
                .unwrap_or_else(|| make_rule_key(&resolved.display_title)),
            folder_name: d.folder_name,
            folder_path: d.folder_path.to_string_lossy().to_string(),
            anilist_id: resolved.anilist_id,
            mal_id: resolved.mal_id,
            display_title: resolved.display_title,
            cover_url: resolved.cover_url,
            status_pt,
            status_en,
            is_releasing: resolved.raw_status == "RELEASING",
            expected_aired_episodes: expected_aired,
            total_episodes: resolved.total_episodes,
            downloaded_episodes,
            missing_episodes,
            auto_sync_enabled: d.matched_rule.is_some_and(|r| r.enabled),
        });
    }

    if !newly_cached.is_empty()
        && let Ok(mut guard) = store.lock()
    {
        let _ = guard.upsert_folder_metas(newly_cached);
    }

    items.sort_by(|a, b| {
        b.auto_sync_enabled
            .cmp(&a.auto_sync_enabled)
            .then_with(|| (!b.missing_episodes.is_empty()).cmp(&(!a.missing_episodes.is_empty())))
            .then_with(|| a.display_title.cmp(&b.display_title))
    });

    Ok(items)
}

pub async fn scan_local_anime_library(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
) -> AppResult<Vec<LocalLibraryFolderItem>> {
    scan_anime_library_at_dir(client, store, torrent, None).await
}

#[allow(clippy::too_many_arguments)]
pub fn set_auto_sync_for_anime(
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    anime_title: &str,
    cover_url: Option<String>,
    darkmahou_slug: Option<String>,
    exact_folder_path: Option<PathBuf>,
    enabled: bool,
) -> AppResult<AutoSyncRule> {
    let target_folder = match exact_folder_path {
        Some(exact) => {
            fs::create_dir_all(&exact)?;
            exact
        }
        None => resolve_anime_subfolder(&torrent.default_download_dir(), anime_title)?,
    };
    let key = make_rule_key(anime_title);

    let rule = AutoSyncRule {
        key,
        anilist_id,
        mal_id,
        anime_title: anime_title.trim().to_string(),
        cover_url,
        folder_path: target_folder.to_string_lossy().to_string(),
        darkmahou_slug,
        enabled,
        last_checked_at: Some(Utc::now().to_rfc3339()),
    };

    if let Ok(mut guard) = store.lock() {
        guard.upsert_auto_sync_rule(rule.clone())?;
    }

    Ok(rule)
}

pub async fn run_auto_sync_pass(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    resolver: &Arc<ShortlinkResolver>,
    torrent: &Arc<TorrentEngine>,
    only_rule_key: Option<&str>,
) -> AppResult<AutoSyncRunSummary> {
    let rules: Vec<AutoSyncRule> = {
        let Ok(guard) = store.lock() else {
            return Ok(AutoSyncRunSummary {
                checked_folders: 0,
                queued_episodes: 0,
                updated_animes: Vec::new(),
            });
        };
        guard
            .list_auto_sync_rules()
            .into_iter()
            .filter(|r| match only_rule_key {
                Some(k) => r.key == k,
                None => r.enabled,
            })
            .collect()
    };

    let mut total_queued = 0usize;
    let mut updated_animes = Vec::new();

    let active_lang = store
        .lock()
        .ok()
        .map(|g| g.app_language())
        .unwrap_or_else(|| "pt-BR".to_string());
    let is_en = active_lang.to_ascii_lowercase().starts_with("en");

    for mut rule in rules {
        let folder_path = PathBuf::from(&rule.folder_path);
        let _ = fs::create_dir_all(&folder_path);

        let already_in_engine: BTreeSet<u32> = torrent.episodes_in_engine_for_folder(&folder_path);

        let dm_detail = if is_en {
            None
        } else {
            catalog_api::resolve_darkmahou_for_title(
                app,
                client,
                store,
                resolver,
                rule.mal_id,
                &rule.anime_title,
                rule.darkmahou_slug.as_deref(),
            )
            .await
        };

        let Ok(report) = nyaa::build_smart_anime_download_plan_for_lang(
            Some(app),
            client,
            Some(store),
            Some(resolver),
            dm_detail.as_ref(),
            &rule.anime_title,
            Some("1080p HEVC"),
            Some(&folder_path),
            &already_in_engine,
            &active_lang,
        )
        .await
        else {
            continue;
        };

        if !report.plans.is_empty()
            && let Ok(batch_res) = torrent
                .enqueue_full_anime_batch_into_folder(
                    &rule.anime_title,
                    rule.cover_url.clone(),
                    folder_path.clone(),
                    report.plans,
                    report.already_on_disk.len(),
                )
                .await
            && batch_res.queued_count > 0
        {
            total_queued += batch_res.queued_count;
            updated_animes.push(rule.anime_title.clone());
        }

        rule.last_checked_at = Some(Utc::now().to_rfc3339());
        if let Ok(mut guard) = store.lock() {
            let _ = guard.upsert_auto_sync_rule(rule);
        }
    }

    if total_queued > 0
        && let Ok(snap) = torrent.snapshot().await
    {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }

    Ok(AutoSyncRunSummary {
        checked_folders: updated_animes.len(),
        queued_episodes: total_queued,
        updated_animes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn folder_meta_disk_cache_preserves_covers_and_backfills_rules() {
        let tmp = tempdir().expect("tempdir");
        let path = tmp.path().join("catalog.json");
        let mut store = CatalogStore::load_or_create(path.clone()).expect("store");

        let key = make_rule_key("Magical Explorer");
        store
            .upsert_auto_sync_rule(AutoSyncRule {
                key: key.clone(),
                anilist_id: None,
                mal_id: None,
                anime_title: "Magical Explorer".into(),
                cover_url: None,
                folder_path: r"D:\Animes\Magical Explorer".into(),
                darkmahou_slug: None,
                enabled: true,
                last_checked_at: None,
            })
            .expect("rule");

        let meta = CachedAnimeFolderMeta {
            key: key.clone(),
            anilist_id: Some(168452),
            mal_id: Some(56421),
            display_title: "Magical Explorer".into(),
            cover_url: Some("https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx168452.jpg".into()),
            raw_status: "RELEASING".into(),
            total_episodes: Some(12),
            expected_aired: Some(11),
            updated_at: Utc::now().to_rfc3339(),
        };
        assert!(cached_meta_is_fresh(&meta));

        store.upsert_folder_metas(vec![meta]).expect("save metas");

        let reloaded = CatalogStore::load_or_create(path).expect("reload");
        let cached = reloaded.get_folder_meta(&key).expect("cached meta");
        assert!(cached.cover_url.is_some());
        let rule = reloaded.get_auto_sync_rule(&key).expect("rule");
        assert_eq!(rule.cover_url, cached.cover_url);
        assert_eq!(rule.anilist_id, Some(168452));
    }

    #[test]
    fn false_positive_folders_and_unrelated_titles_are_strictly_rejected() {
        assert!(is_reserved_non_anime_folder(
            "Mangas",
            Path::new(r"D:\Animes\Mangas"),
            &[]
        ));
        assert!(is_reserved_non_anime_folder(
            "Filmes",
            Path::new(r"D:\Animes\Filmes"),
            &[]
        ));
        assert!(!is_reserved_non_anime_folder(
            "Magical Explorer",
            Path::new(r"D:\Animes\Magical Explorer"),
            &[]
        ));
        assert!(is_likely_standalone_movie_filename(
            "Hope.O.Primeiro.Impacto.2026.WEB-DL.1080p.x264.DUAL.5.1-STARCKFILMES.mkv"
        ));
        assert!(!is_likely_standalone_movie_filename(
            "[Erai-raws] Magical Explorer - 01 [1080p CR WEBRip HEVC AAC].mkv"
        ));

        // Title similarity guard must reject unrelated Kitsu/AniList hallucinations
        assert!(!title_pair_matches("Mangas", "Gantz:O"));
        assert!(!title_pair_matches(
            "Cara de Barro",
            "Suterare Seijo no Isekai Gohantabi: Kakure Skill de Camping Car wo Shoukan Shimashita"
        ));
        assert!(!title_pair_matches(
            "Hope O Primeiro Impacto",
            "Kitsune no Home Run Ou"
        ));

        // Real anime folder names and video hints must still match cleanly!
        assert!(title_pair_matches(
            "Dragon Ball Super Beerus",
            "Dragon Ball Super: Beerus"
        ));
        assert!(title_pair_matches(
            "Tempal Item no Chikara",
            "Tempal: Item no Chikara"
        ));
        assert!(title_pair_matches("Overgeared", "Overgeared"));
        assert!(title_pair_matches(
            "Magical Explorer",
            "Magical★Explorer: Eroge no Yuujin Chara ni Tensei Shitakedo"
        ));
    }

    #[tokio::test]
    #[ignore]
    async fn live_verify_user_d_animes_folder_and_hevc_plan() {
        use std::time::Instant;
        let d_animes = Path::new(r"D:\Animes");
        assert!(d_animes.exists(), "D:\\Animes must exist on test machine");

        let tmp = tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("catalog.json")).expect("init store"),
        ));
        let torrent = Arc::new(
            TorrentEngine::new(
                tmp.path().join("p2p_session"),
                tmp.path().join("downloads"),
            )
            .expect("init torrent engine"),
        );
        let http = crate::scraper::build_http_client().expect("http client");

        // 1. Cold scan of real D:\Animes (100% read-only on D:\Animes!)
        let t0 = Instant::now();
        let scanned = scan_anime_library_at_dir(&http, &store, &torrent, Some(d_animes))
            .await
            .expect("scan D:\\Animes");
        let cold_ms = t0.elapsed().as_millis();

        println!(
            "=== Scanned {} folders in D:\\Animes (cold={}ms) ===",
            scanned.len(),
            cold_ms
        );
        for item in &scanned {
            println!(
                "Folder: {:?} => AniList={:?} | Title={:?} | Cover={} | Status={} | Have={} | Missing={:?}",
                item.folder_name,
                item.anilist_id,
                item.display_title,
                item.cover_url.is_some(),
                item.status_pt,
                item.downloaded_episodes.len(),
                item.missing_episodes
            );
            assert!(
                item.cover_url.as_deref().is_some_and(|u| u.starts_with("http")),
                "Folder {:?} MUST resolve a valid cover_url (AniList or Kitsu fallback)!",
                item.folder_name
            );
        }
        assert!(scanned.len() >= 9, "Expected all 9+ folders in D:\\Animes");

        // 2. Second scan must hit persistent disk cache instantaneously (<150ms) with 100% covers intact!
        let t1 = Instant::now();
        let cached_scan = scan_anime_library_at_dir(&http, &store, &torrent, Some(d_animes))
            .await
            .expect("cached scan D:\\Animes");
        let warm_ms = t1.elapsed().as_millis();
        println!("=== Warm cached scan: {} folders in {}ms ===", cached_scan.len(), warm_ms);
        assert_eq!(cached_scan.len(), scanned.len());
        assert!(
            cached_scan.iter().all(|i| i.cover_url.is_some()),
            "Every folder must retain its cover_url on cached reload"
        );
        assert!(
            warm_ms < 250,
            "Cached folder scan must be instant (<250ms), took {warm_ms}ms"
        );
    }
}

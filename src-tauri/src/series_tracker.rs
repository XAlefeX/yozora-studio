use chrono::Utc;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

use crate::cinema_api::{self, CinemaSeriesEpisode, today_brt_date};
use crate::episode_matcher::{EpisodeKind, extract_expected_season, parse_torrent_release};
use crate::error::AppResult;
use crate::models::SeriesAutoSyncRule;
use crate::store::CatalogStore;
use crate::subtitles;
use crate::torrent_engine::{
    TorrentEngine, find_existing_matching_subfolder, resolve_anime_subfolder,
    sanitize_windows_folder_name,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesFolderStatus {
    pub imdb_id: String,
    pub title: String,
    pub title_original: String,
    pub poster_url: Option<String>,
    pub folder_path: String,
    pub folder_exists: bool,
    pub season: u32,
    pub downloaded_episodes: Vec<u32>,
    pub aired_episodes: Vec<u32>,
    pub missing_episodes: Vec<u32>,
    pub next_episode_label_pt: Option<String>,
    pub next_episode_label_en: Option<String>,
    pub auto_sync_enabled: bool,
    pub auto_subtitle_ptbr: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesBatchResult {
    pub title: String,
    pub season: u32,
    pub target_folder: String,
    pub queued_count: usize,
    pub skipped_existing_count: usize,
    pub subtitles_downloaded: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesAutoSyncSummary {
    pub checked_series: usize,
    pub queued_episodes: usize,
    pub updated_series: Vec<String>,
}

fn is_video_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mkv" | "mp4" | "avi" | "webm" | "mov" | "m4v" | "ts"
            )
        })
        .unwrap_or(false)
}

fn parse_season_ep_from_filename(name: &str, folder_season: Option<u32>) -> Option<(Option<u32>, u32)> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    // 1. S02E04 / S2E4
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b's' && bytes[i + 1].is_ascii_digit() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if !prev_ok {
                continue;
            }
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let Ok(s) = lower[i + 1..j].parse::<u32>() else {
                continue;
            };
            if j < bytes.len() && bytes[j] == b'e' {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1
                    && let Ok(ep) = lower[j + 1..k].parse::<u32>()
                    && ep > 0
                {
                    return Some((Some(s), ep));
                }
            }
        }
    }

    // 2. 2x04 pattern
    for i in 1..bytes.len().saturating_sub(2) {
        if bytes[i] == b'x' && bytes[i - 1].is_ascii_digit() && bytes[i + 1].is_ascii_digit() {
            let mut s_start = i - 1;
            while s_start > 0 && bytes[s_start - 1].is_ascii_digit() {
                s_start -= 1;
            }
            let mut e_end = i + 1;
            while e_end < bytes.len() && bytes[e_end].is_ascii_digit() {
                e_end += 1;
            }
            if let (Ok(s), Ok(ep)) = (
                lower[s_start..i].parse::<u32>(),
                lower[i + 1..e_end].parse::<u32>(),
            ) && (1..=50).contains(&s)
                && (1..=300).contains(&ep)
            {
                return Some((Some(s), ep));
            }
        }
    }

    // 3. Explicit "Ep 02", "Episodio 02", "Episode 02", "E02" markers anywhere (including start of filename)
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for (idx, w) in words.iter().enumerate() {
        if matches!(*w, "ep" | "episode" | "episodio" | "episódio" | "e")
            && let Some(next) = words.get(idx + 1)
            && let Ok(ep) = next.parse::<u32>()
            && (1..=300).contains(&ep)
        {
            return Some((folder_season, ep));
        }
        for prefix in ["ep", "e"] {
            if let Some(rest) = w.strip_prefix(prefix)
                && !rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
                && let Ok(ep) = rest.parse::<u32>()
                && (1..=300).contains(&ep)
            {
                return Some((folder_season, ep));
            }
        }
    }

    // 4. Fallback: battle-tested episode_matcher
    let parsed = parse_torrent_release(name);
    if let EpisodeKind::Single(ep) = parsed.kind {
        return Some((parsed.detected_season.or(folder_season), ep));
    }

    None
}

/// Scans `<SeriesFolder>` AND season subfolders (`Temporada 01`, `Season 01`, `S01`, `1ª Temporada`)
/// to detect all downloaded episode numbers for `target_season`.
pub fn scan_series_folder_episodes(series_dir: &Path, target_season: u32) -> BTreeSet<u32> {
    let mut found = BTreeSet::new();
    if !series_dir.exists() {
        return found;
    }

    let mut dirs_to_scan: Vec<(PathBuf, Option<u32>)> = vec![(series_dir.to_path_buf(), None)];

    if let Ok(entries) = fs::read_dir(series_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let sub_name = entry.file_name().to_string_lossy().to_string();
                let sub_season = extract_expected_season(&sub_name).or_else(|| {
                    let low = sub_name.to_ascii_lowercase();
                    for prefix in ["temporada ", "season ", "s", "t"] {
                        if let Some(rest) = low.strip_prefix(prefix) {
                            let digits: String =
                                rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                            if let Ok(n) = digits.parse::<u32>()
                                && (1..=60).contains(&n)
                            {
                                return Some(n);
                            }
                        }
                    }
                    None
                });
                if sub_season == Some(target_season) || sub_season.is_none() {
                    dirs_to_scan.push((path, sub_season));
                }
            }
        }
    }

    for (dir, dir_season) in dirs_to_scan {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || !is_video_file(&path) {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            if let Some((detected_s, ep)) = parse_season_ep_from_filename(&file_name, dir_season)
                && (detected_s == Some(target_season)
                    || (detected_s.is_none() && (dir_season == Some(target_season) || target_season == 1)))
            {
                found.insert(ep);
            }
        }
    }

    found
}

pub fn resolve_series_root_dir(
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
    imdb_id: &str,
    title_pt: &str,
    title_original: &str,
) -> PathBuf {
    if let Ok(guard) = store.lock()
        && let Some(rule) = guard.get_series_auto_sync_rule(imdb_id)
        && !rule.folder_path.trim().is_empty()
    {
        return PathBuf::from(rule.folder_path);
    }

    let root = store
        .lock()
        .ok()
        .and_then(|g| g.cinema_download_dir())
        .map(PathBuf::from)
        .unwrap_or_else(|| torrent.default_download_dir());
    let mut names = vec![title_pt.to_string()];
    if !title_original.is_empty() && !title_original.eq_ignore_ascii_case(title_pt) {
        names.push(title_original.to_string());
    }
    find_existing_matching_subfolder(&root, &names)
        .unwrap_or_else(|| root.join(sanitize_windows_folder_name(title_pt)))
}

pub fn compute_aired_season_episodes(
    episodes: &[CinemaSeriesEpisode],
    target_season: u32,
) -> Vec<u32> {
    let today_iso = today_brt_date().format("%Y-%m-%d").to_string();
    let mut eps: Vec<u32> = episodes
        .iter()
        .filter(|ep| {
            ep.season == target_season
                && ep
                    .released
                    .as_deref()
                    .map(|d| d <= today_iso.as_str())
                    .unwrap_or(true)
        })
        .map(|ep| ep.episode)
        .collect();
    eps.sort_unstable();
    eps.dedup();
    eps
}

#[allow(clippy::too_many_arguments)]
pub fn inspect_series_folder_status(
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
    imdb_id: &str,
    title_pt: &str,
    title_original: &str,
    poster_url: Option<String>,
    season: u32,
    aired_episodes: Vec<u32>,
    next_episode_label_pt: Option<String>,
    next_episode_label_en: Option<String>,
) -> SeriesFolderStatus {
    let series_dir = resolve_series_root_dir(store, torrent, imdb_id, title_pt, title_original);
    let folder_exists = series_dir.exists();
    let downloaded_set = scan_series_folder_episodes(&series_dir, season);

    let missing_episodes: Vec<u32> = aired_episodes
        .iter()
        .copied()
        .filter(|ep| !downloaded_set.contains(ep))
        .collect();

    let (auto_sync_enabled, auto_subtitle_ptbr) = store
        .lock()
        .ok()
        .and_then(|g| g.get_series_auto_sync_rule(imdb_id))
        .map(|r| (r.enabled, r.auto_subtitle_ptbr))
        .unwrap_or((false, true));

    SeriesFolderStatus {
        imdb_id: imdb_id.to_string(),
        title: title_pt.to_string(),
        title_original: title_original.to_string(),
        poster_url,
        folder_path: series_dir.to_string_lossy().to_string(),
        folder_exists,
        season,
        downloaded_episodes: downloaded_set.into_iter().collect(),
        aired_episodes,
        missing_episodes,
        next_episode_label_pt,
        next_episode_label_en,
        auto_sync_enabled,
        auto_subtitle_ptbr,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn set_series_auto_sync(
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
    imdb_id: &str,
    title: &str,
    title_original: &str,
    poster_url: Option<String>,
    season: u32,
    auto_subtitle_ptbr: bool,
    custom_root_dir: Option<PathBuf>,
    enabled: bool,
) -> AppResult<SeriesAutoSyncRule> {
    let is_en = store
        .lock()
        .ok()
        .map(|g| g.app_language().to_ascii_lowercase().starts_with("en"))
        .unwrap_or(false);
    let root_dir = custom_root_dir.unwrap_or_else(|| torrent.default_download_dir());
    let series_dir = if enabled {
        let dir = resolve_anime_subfolder(&root_dir, title)?;
        let pt_sub = dir.join(format!("Temporada {season:02}"));
        let en_sub = dir.join(format!("Season {season:02}"));
        let season_dir = if pt_sub.exists() {
            pt_sub
        } else if en_sub.exists() || is_en {
            en_sub
        } else {
            pt_sub
        };
        let _ = fs::create_dir_all(&season_dir);
        dir
    } else {
        resolve_series_root_dir(store, torrent, imdb_id, title, title_original)
    };

    let rule = SeriesAutoSyncRule {
        imdb_id: imdb_id.to_string(),
        title: title.to_string(),
        title_original: title_original.to_string(),
        poster_url,
        folder_path: series_dir.to_string_lossy().to_string(),
        season: season.max(1),
        auto_subtitle_ptbr,
        enabled,
        last_checked_at: Some(Utc::now().to_rfc3339()),
    };

    if let Ok(mut guard) = store.lock() {
        guard.upsert_series_auto_sync_rule(rule.clone())?;
    }

    Ok(rule)
}

#[allow(clippy::too_many_arguments)]
pub async fn download_missing_series_episodes(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
    imdb_id: &str,
    title_pt: &str,
    title_original: &str,
    year: Option<&str>,
    poster_url: Option<String>,
    season: u32,
    aired_episodes_hint: Option<Vec<u32>>,
    auto_subtitle_ptbr: bool,
    custom_root_dir: Option<PathBuf>,
    lang: &str,
) -> AppResult<SeriesBatchResult> {
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let display_title = if is_en && !title_original.trim().is_empty() {
        title_original
    } else {
        title_pt
    };
    let root_dir = custom_root_dir.unwrap_or_else(|| torrent.default_download_dir());
    let series_dir = if store
        .lock()
        .ok()
        .and_then(|g| g.get_series_auto_sync_rule(imdb_id))
        .is_some()
    {
        resolve_series_root_dir(store, torrent, imdb_id, display_title, title_original)
    } else {
        resolve_anime_subfolder(&root_dir, display_title)?
    };
    let pt_sub = series_dir.join(format!("Temporada {season:02}"));
    let en_sub = series_dir.join(format!("Season {season:02}"));
    let season_dir = if pt_sub.exists() {
        pt_sub
    } else if en_sub.exists() || is_en {
        en_sub
    } else {
        pt_sub
    };
    fs::create_dir_all(&season_dir)?;

    let aired_episodes = match aired_episodes_hint {
        Some(list) if !list.is_empty() => list,
        _ => {
            if imdb_id.starts_with("tt") {
                cinema_api::fetch_cinema_meta(client, store, imdb_id, "series", lang)
                    .await
                    .map(|m| compute_aired_season_episodes(&m.episodes, season))
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        }
    };

    let on_disk = scan_series_folder_episodes(&series_dir, season);
    let skipped_existing_count = on_disk.len();
    let missing: Vec<u32> = aired_episodes
        .iter()
        .copied()
        .filter(|ep| !on_disk.contains(ep))
        .collect();

    let mut queued_count = 0usize;
    let mut subtitles_downloaded = 0usize;

    // 1. If the season folder is currently empty (or episode list unknown), try a verified Full Season Pack first!
    if on_disk.is_empty() && (missing.len() >= 2 || aired_episodes.is_empty()) {
        let pack_summary = cinema_api::fetch_cinema_torrents_summary(
            client,
            imdb_id,
            "series",
            title_pt,
            title_original,
            year,
            Some(season),
            None,
            None,
            None,
            lang,
        )
        .await?;

        if let Some(best_pack) = pack_summary
            .torrents
            .iter()
            .find(|t| t.is_season_pack && !t.is_cam_or_low_quality)
        {
            let ep_label = Some(if is_en {
                format!("Season {season} Complete · {}", best_pack.quality_label)
            } else {
                format!("{season}ª Temporada Completa · {}", best_pack.quality_label)
            });
            let _ = torrent
                .add_download_into_folder(
                    &best_pack.magnet_uri,
                    display_title,
                    ep_label,
                    None,
                    poster_url.clone(),
                    season_dir.clone(),
                )
                .await?;
            queued_count += 1;

            if auto_subtitle_ptbr && best_pack.needs_external_subtitle && imdb_id.starts_with("tt") {
                for ep in missing.iter().copied().take(16) {
                    if subtitles::download_best_subtitle_for_lang(
                        client,
                        imdb_id,
                        "series",
                        display_title,
                        Some(season),
                        Some(ep),
                        Some(&best_pack.title),
                        &season_dir,
                        lang,
                    )
                    .await
                    .ok()
                    .flatten()
                    .is_some()
                    {
                        subtitles_downloaded += 1;
                    }
                }
            }

            if let Ok(snap) = torrent.snapshot().await {
                let _ = app.emit("p2p-downloads-tick", &snap);
            }

            return Ok(SeriesBatchResult {
                title: display_title.to_string(),
                season,
                target_folder: season_dir.to_string_lossy().to_string(),
                queued_count,
                skipped_existing_count,
                subtitles_downloaded,
            });
        }
    }

    // 2. Otherwise queue each missing aired episode in ascending order (strictly 1-at-a-time P2P queue)
    for ep in missing {
        let Ok(summary) = cinema_api::fetch_cinema_torrents_summary(
            client,
            imdb_id,
            "series",
            title_pt,
            title_original,
            year,
            Some(season),
            Some(ep),
            None,
            None,
            lang,
        )
        .await
        else {
            continue;
        };

        let Some(best) = summary
            .torrents
            .iter()
            .find(|t| !t.is_cam_or_low_quality && !t.is_season_pack)
            .or_else(|| summary.torrents.iter().find(|t| !t.is_cam_or_low_quality))
        else {
            continue;
        };

        let ep_label = Some(if is_en {
            format!("Season {season} · Ep {ep:02} · {}", best.quality_label)
        } else {
            format!("{season}ª Temporada · Ep {ep:02} · {}", best.quality_label)
        });
        if torrent
            .add_download_into_folder(
                &best.magnet_uri,
                display_title,
                ep_label,
                Some(ep),
                poster_url.clone(),
                season_dir.clone(),
            )
            .await
            .is_ok()
        {
            queued_count += 1;
            if auto_subtitle_ptbr
                && best.needs_external_subtitle
                && imdb_id.starts_with("tt")
                && subtitles::download_best_subtitle_for_lang(
                    client,
                    imdb_id,
                    "series",
                    display_title,
                    Some(season),
                    Some(ep),
                    Some(&best.title),
                    &season_dir,
                    lang,
                )
                .await
                .ok()
                .flatten()
                .is_some()
            {
                subtitles_downloaded += 1;
            }
        }
    }

    if queued_count > 0
        && let Ok(snap) = torrent.snapshot().await
    {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }

    Ok(SeriesBatchResult {
        title: display_title.to_string(),
        season,
        target_folder: season_dir.to_string_lossy().to_string(),
        queued_count,
        skipped_existing_count,
        subtitles_downloaded,
    })
}

pub async fn list_tracked_series_folders(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
) -> AppResult<Vec<SeriesFolderStatus>> {
    let rules = store
        .lock()
        .ok()
        .map(|g| g.list_series_auto_sync_rules())
        .unwrap_or_default();

    let mut out = Vec::with_capacity(rules.len());
    for rule in rules {
        let (aired, next_pt, next_en) = if rule.imdb_id.starts_with("tt") {
            match cinema_api::fetch_cinema_meta(client, store, &rule.imdb_id, "series", "pt-BR")
                .await
            {
                Ok(meta) => (
                    compute_aired_season_episodes(&meta.episodes, rule.season),
                    meta.next_episode_label_pt,
                    meta.next_episode_label_en,
                ),
                Err(_) => (Vec::new(), None, None),
            }
        } else {
            (Vec::new(), None, None)
        };

        out.push(inspect_series_folder_status(
            store,
            torrent,
            &rule.imdb_id,
            &rule.title,
            &rule.title_original,
            rule.poster_url,
            rule.season,
            aired,
            next_pt,
            next_en,
        ));
    }

    Ok(out)
}

pub async fn run_series_auto_sync_pass(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &TorrentEngine,
    only_imdb_id: Option<&str>,
) -> AppResult<SeriesAutoSyncSummary> {
    let rules: Vec<SeriesAutoSyncRule> = store
        .lock()
        .ok()
        .map(|g| {
            g.list_series_auto_sync_rules()
                .into_iter()
                .filter(|r| {
                    r.enabled
                        && only_imdb_id
                            .map(|id| id == r.imdb_id)
                            .unwrap_or(true)
                })
                .collect()
        })
        .unwrap_or_default();

    let mut checked_series = 0usize;
    let mut queued_episodes = 0usize;
    let mut updated_series = Vec::new();

    let active_lang = store
        .lock()
        .ok()
        .map(|g| g.app_language())
        .unwrap_or_else(|| "pt-BR".to_string());

    for mut rule in rules {
        checked_series += 1;
        if let Ok(res) = download_missing_series_episodes(
            app,
            client,
            store,
            torrent,
            &rule.imdb_id,
            &rule.title,
            &rule.title_original,
            None,
            rule.poster_url.clone(),
            rule.season,
            None,
            rule.auto_subtitle_ptbr,
            None,
            &active_lang,
        )
        .await
            && res.queued_count > 0
        {
            queued_episodes += res.queued_count;
            updated_series.push(rule.title.clone());
        }

        rule.last_checked_at = Some(Utc::now().to_rfc3339());
        if let Ok(mut guard) = store.lock() {
            let _ = guard.upsert_series_auto_sync_rule(rule);
        }
    }

    Ok(SeriesAutoSyncSummary {
        checked_series,
        queued_episodes,
        updated_series,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scans_series_episodes_across_root_and_season_subfolders() {
        let dir = tempdir().expect("tempdir");
        let s_root = dir.path().join("Breaking Bad");
        let s2_dir = s_root.join("Temporada 02");
        fs::create_dir_all(&s2_dir).unwrap();
        fs::write(s2_dir.join("Breaking.Bad.S02E01.1080p.DUAL.mkv"), b"").unwrap();
        fs::write(s2_dir.join("Ep 02 - Grilled.mp4"), b"").unwrap();
        fs::write(s_root.join("Breaking.Bad.2x03.1080p.mkv"), b"").unwrap();
        fs::write(s_root.join("Breaking.Bad.S01E05.1080p.mkv"), b"").unwrap();
        fs::write(s2_dir.join("Breaking.Bad.S02E01.srt"), b"").unwrap();

        let eps = scan_series_folder_episodes(&s_root, 2);
        assert_eq!(eps, BTreeSet::from([1, 2, 3]));
    }
}

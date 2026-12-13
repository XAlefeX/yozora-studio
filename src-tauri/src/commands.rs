use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;

use crate::bypasser::{self, ShortlinkResolver};
use crate::catalog_api::{self, UnifiedAnimeHub, UnifiedCatalogResponse};
use crate::cinema_api::{
    self, CinemaCatalogResponse, CinemaHubDetail, CinemaMetaDetail, CinemaScheduleResponse,
    CinemaTorrentsSummary,
};
use crate::cinema_torrents;
use crate::cloud_sync::{
    self, CloudProviderCatalogItem, CloudQuotaStatus, CloudSyncResult, DetectedLocalCloudFolder,
};
use crate::cover_cache::{self, CoverCacheStats};
use crate::error::{AppError, AppResult};
use crate::library_scanner::{self, AutoSyncRunSummary, LocalLibraryFolderItem};
use crate::mal::{expand_search_terms, normalize_search_text, resolve_bilingual_titles};
use crate::manga_api::{
    self, CbzDownloadResult, MangaCatalogResponse, MangaChapterPagesResponse, MangaHubDetail,
    MangaSchedulePageResponse, MangaScheduleUpdateItem,
};
use crate::manga_cbz::{
    self, BatchCbzChapterReq, CbzDownloadJob, MangaCbzManager, OfflineCbzChapter,
    OfflineMangaFolder,
};
use crate::manga_ocr::{self, MangaPageTranslationResult, OcrEngineStatus};
use crate::mobile_sync::{MobileSyncBridge, MobileSyncStatus};
use crate::models::{
    AnimeDetail, AnimeSummary, AutoSyncRule, BypassResult, CatalogStats, HomeFeed,
    NewReleasesReport, ScheduleDay, SearchResponse, SeriesAutoSyncRule,
};
use crate::nekobt;
use crate::nyaa::{self, NyaaSearchResponse};
use crate::scraper;
use crate::seasons::{self, AiringDayGroup, SeasonalFeedResponse, WallpaperItem};
use crate::series_tracker::{
    self, SeriesAutoSyncSummary, SeriesBatchResult, SeriesFolderStatus,
};
use crate::store::{CatalogStore, score_anime_match};
use crate::subtitles::{self, DownloadedSubtitleResult};
use crate::torrent_engine::{
    BatchEnqueueResult, P2pDownloadItem, P2pSessionSnapshot, TorrentEngine,
    resolve_anime_subfolder,
};
use crate::user_library::{
    CloudAccountConfig, CustomList, LibraryEntry, LibraryPageResponse, LibrarySettings,
    LibraryStatsSummary, MihonImportReport, UpsertEntryInput, UserLibraryStore,
    decode_library_bytes,
};

pub struct AppState {
    pub http: reqwest::Client,
    pub store: Arc<Mutex<CatalogStore>>,
    pub library: Arc<Mutex<UserLibraryStore>>,
    pub data_dir: PathBuf,
    pub resolver: Arc<ShortlinkResolver>,
    pub torrent: Arc<TorrentEngine>,
    pub manga_cbz: Arc<MangaCbzManager>,
    pub mobile_sync: Arc<MobileSyncBridge>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDownloadDirs {
    pub anime_dir: String,
    pub cinema_dir: String,
    pub manga_dir: String,
}

fn resolve_cinema_root_dir(state: &AppState, custom_root_dir: Option<String>) -> PathBuf {
    if let Some(dir) = custom_root_dir.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
    state
        .store
        .lock()
        .ok()
        .and_then(|g| g.cinema_download_dir())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.torrent.default_download_dir())
}

fn resolve_manga_root_dir(state: &AppState, custom_root_dir: Option<String>) -> PathBuf {
    if let Some(dir) = custom_root_dir.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return PathBuf::from(dir);
    }
    state
        .store
        .lock()
        .ok()
        .and_then(|g| g.manga_download_dir())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.torrent.default_download_dir().join("Mangas"))
}

#[tauri::command]
pub async fn get_media_download_dirs(state: State<'_, AppState>) -> AppResult<MediaDownloadDirs> {
    let anime_dir = state.torrent.default_download_dir().to_string_lossy().to_string();
    let cinema_dir = resolve_cinema_root_dir(&state, None).to_string_lossy().to_string();
    let manga_dir = resolve_manga_root_dir(&state, None).to_string_lossy().to_string();
    Ok(MediaDownloadDirs {
        anime_dir,
        cinema_dir,
        manga_dir,
    })
}

#[tauri::command]
pub async fn set_cinema_download_dir(
    state: State<'_, AppState>,
    folder_path: String,
) -> AppResult<String> {
    let trimmed = folder_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Caminho de pasta inválido".into()));
    }
    let pb = PathBuf::from(trimmed);
    fs::create_dir_all(&pb)?;
    if let Ok(mut guard) = state.store.lock() {
        guard.set_cinema_download_dir(trimmed.to_string())?;
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub async fn set_manga_download_dir(
    state: State<'_, AppState>,
    folder_path: String,
) -> AppResult<String> {
    let trimmed = folder_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("Caminho de pasta inválido".into()));
    }
    let pb = PathBuf::from(trimmed);
    fs::create_dir_all(&pb)?;
    if let Ok(mut guard) = state.store.lock() {
        guard.set_manga_download_dir(trimmed.to_string())?;
    }
    Ok(trimmed.to_string())
}

#[tauri::command]
pub async fn get_cover_cache_stats(state: State<'_, AppState>) -> AppResult<CoverCacheStats> {
    Ok(cover_cache::get_cover_cache_stats(&state.data_dir))
}

#[tauri::command]
pub async fn clear_cover_cache(state: State<'_, AppState>) -> AppResult<usize> {
    Ok(cover_cache::clear_cover_cache(&state.data_dir))
}

#[tauri::command]
pub async fn get_home_feed(app: AppHandle, state: State<'_, AppState>) -> AppResult<HomeFeed> {
    let mut feed = scraper::fetch_home_feed(&state.http).await?;
    let mut combined = Vec::with_capacity(
        feed.latest_releases.len()
            + feed.new_animes.len()
            + feed.new_movies.len()
            + feed.recommendations.len(),
    );
    combined.extend(feed.latest_releases.iter().cloned());
    combined.extend(feed.new_animes.iter().cloned());
    combined.extend(feed.new_movies.iter().cloned());
    combined.extend(feed.recommendations.iter().cloned());

    let report = {
        let mut guard = state
            .store
            .lock()
            .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
        let report = guard.detect_new_releases(&combined);
        let new_slugs: HashSet<String> = report
            .new_animes
            .iter()
            .map(|a| a.slug.clone())
            .chain(report.updated_episodes.iter().map(|u| u.slug.clone()))
            .collect();

        for list in [
            &mut feed.latest_releases,
            &mut feed.new_animes,
            &mut feed.new_movies,
            &mut feed.recommendations,
        ] {
            for item in list.iter_mut() {
                if new_slugs.contains(&item.slug) {
                    item.is_new = true;
                }
            }
        }
        let _ = guard.persist();
        report
    };

    if !report.new_animes.is_empty() || !report.updated_episodes.is_empty() {
        let _ = app.emit("new-releases-detected", &report);
    }

    Ok(feed)
}

#[tauri::command]
pub async fn get_ongoing(state: State<'_, AppState>) -> AppResult<Vec<AnimeSummary>> {
    let items = scraper::fetch_ongoing(&state.http).await?;
    if let Ok(mut guard) = state.store.lock() {
        guard.upsert_summaries(&items, false);
        let _ = guard.persist();
    }
    Ok(items)
}

#[tauri::command]
pub async fn get_popular(state: State<'_, AppState>) -> AppResult<Vec<AnimeSummary>> {
    let items = scraper::fetch_popular(&state.http).await?;
    if let Ok(mut guard) = state.store.lock() {
        guard.upsert_summaries(&items, false);
        let _ = guard.persist();
    }
    Ok(items)
}

#[tauri::command]
pub async fn get_schedule(state: State<'_, AppState>) -> AppResult<Vec<ScheduleDay>> {
    let days = scraper::fetch_schedule(&state.http).await?;
    let flat: Vec<AnimeSummary> = days.iter().flat_map(|d| d.items.iter().cloned()).collect();
    if let Ok(mut guard) = state.store.lock() {
        guard.upsert_summaries(&flat, false);
        let _ = guard.persist();
    }
    Ok(days)
}

#[tauri::command]
pub async fn sync_full_catalog(state: State<'_, AppState>) -> AppResult<CatalogStats> {
    let entries = scraper::fetch_all_sitemap_entries(&state.http).await?;
    let mut guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    guard.upsert_summaries(&entries, true);
    guard.mark_sync_completed();
    guard.persist()?;
    Ok(guard.stats())
}

#[tauri::command]
pub async fn check_new_releases(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<NewReleasesReport> {
    let (home_res, ongoing_res) = tokio::join!(
        scraper::fetch_home_feed(&state.http),
        scraper::fetch_ongoing(&state.http)
    );

    let mut fresh = Vec::new();
    if let Ok(home) = home_res {
        fresh.extend(home.latest_releases);
        fresh.extend(home.new_animes);
        fresh.extend(home.new_movies);
    }
    if let Ok(ongoing) = ongoing_res {
        fresh.extend(ongoing);
    }

    if fresh.is_empty() {
        return Err(AppError::Parse(
            "não foi possível obter lançamentos do darkmahou.io".into(),
        ));
    }

    let report = {
        let mut guard = state
            .store
            .lock()
            .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
        let report = guard.detect_new_releases(&fresh);
        let _ = guard.persist();
        report
    };

    if !report.new_animes.is_empty() || !report.updated_episodes.is_empty() {
        let _ = app.emit("new-releases-detected", &report);
    }

    Ok(report)
}

#[tauri::command]
pub async fn get_local_catalog(
    state: State<'_, AppState>,
    filter: Option<String>,
    only_new: Option<bool>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> AppResult<Vec<AnimeSummary>> {
    let guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    Ok(guard.list_catalog(
        filter.as_deref(),
        only_new.unwrap_or(false),
        offset.unwrap_or(0),
        limit.unwrap_or(80),
    ))
}

#[tauri::command]
pub async fn get_catalog_stats(state: State<'_, AppState>) -> AppResult<CatalogStats> {
    let guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    Ok(guard.stats())
}

#[tauri::command]
pub async fn search_animes(state: State<'_, AppState>, query: String) -> AppResult<SearchResponse> {
    let trimmed = query.trim().to_string();
    if trimmed.len() < 2 {
        return Ok(SearchResponse {
            query: trimmed,
            mal_matches: Vec::new(),
            results: Vec::new(),
            searched_terms: Vec::new(),
        });
    }

    // 1. Resolve EN <-> Romaji <-> JP via MyAnimeList + AniList concurrently
    let mal_matches = resolve_bilingual_titles(&state.http, &trimmed).await;
    let searched_terms = expand_search_terms(&trimmed, &mal_matches);
    let mal_ids: Vec<u64> = mal_matches.iter().map(|m| m.mal_id).collect();

    // 2. Query local catalog index immediately
    let local_results = {
        let guard = state
            .store
            .lock()
            .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
        guard.search_local(&searched_terms, &mal_ids, 40)
    };

    // 3. Concurrently search darkmahou.io/?s=<term> for up to 3 top bilingual terms
    let remote_futs = searched_terms.iter().take(3).map(|term| {
        let client = state.http.clone();
        let term = term.clone();
        async move {
            scraper::fetch_site_search(&client, &term)
                .await
                .unwrap_or_default()
        }
    });
    let remote_batches = futures::future::join_all(remote_futs).await;

    let mut merged_map: HashMap<String, AnimeSummary> = HashMap::new();
    for item in local_results {
        merged_map.insert(item.slug.clone(), item);
    }

    let mut freshly_discovered = Vec::new();
    for batch in remote_batches {
        for item in batch {
            freshly_discovered.push(item.clone());
            merged_map
                .entry(item.slug.clone())
                .and_modify(|existing| {
                    if !item.cover_url.is_empty() {
                        existing.cover_url = item.cover_url.clone();
                    }
                    if item.score.is_some() {
                        existing.score = item.score.clone();
                    }
                    if item.episode_badge.is_some() {
                        existing.episode_badge = item.episode_badge.clone();
                    }
                    if item.format.is_some() {
                        existing.format = item.format.clone();
                    }
                    if item.status.is_some() {
                        existing.status = item.status.clone();
                    }
                })
                .or_insert(item);
        }
    }

    if !freshly_discovered.is_empty()
        && let Ok(mut guard) = state.store.lock()
    {
        guard.upsert_summaries(&freshly_discovered, false);
        let _ = guard.persist();
    }

    let norm_terms: Vec<String> = searched_terms
        .iter()
        .map(|t| normalize_search_text(t))
        .filter(|t| !t.is_empty())
        .collect();

    let mut ranked: Vec<(i32, AnimeSummary)> = merged_map
        .into_values()
        .map(|item| {
            let mut s = score_anime_match(&item, &norm_terms, &mal_ids);
            if s == 0 {
                // Returned by darkmahou.io live search for one of the MAL-expanded variants
                s = 180;
            }
            if !item.cover_url.is_empty() {
                s += 15;
            }
            (s, item)
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.score.cmp(&a.1.score))
            .then_with(|| a.1.title.cmp(&b.1.title))
    });

    let results = ranked.into_iter().take(48).map(|(_, a)| a).collect();

    Ok(SearchResponse {
        query: trimmed,
        mal_matches,
        results,
        searched_terms,
    })
}

#[tauri::command]
pub async fn get_anime_detail(
    state: State<'_, AppState>,
    slug_or_url: String,
    force_refresh: Option<bool>,
) -> AppResult<AnimeDetail> {
    let slug = scraper::extract_slug(&slug_or_url);
    if !force_refresh.unwrap_or(false) {
        let cached = {
            state.store.lock().ok().and_then(|mut guard| {
                guard.clear_new_flag(&slug);
                guard.get_detail(&slug)
            })
        };
        if let Some(mut detail) = cached {
            let instant_matches = nekobt::populate_instant_magnets(&state.http, &mut detail).await;
            if !instant_matches.is_empty()
                && let Ok(mut guard) = state.store.lock()
            {
                nekobt::persist_instant_matches(&mut guard, &instant_matches);
                guard.upsert_detail(&detail);
                let _ = guard.persist();
            }
            return Ok(detail);
        }
    }

    let mut detail = scraper::fetch_anime_detail(&state.http, &slug_or_url).await?;
    if let Ok(guard) = state.store.lock() {
        guard.apply_saved_magnets(&mut detail);
    }

    // Zero-wait instant PT-BR magnet resolution (~0.4s, no countdown!)
    let instant_matches = nekobt::populate_instant_magnets(&state.http, &mut detail).await;

    if let Ok(mut guard) = state.store.lock() {
        guard.clear_new_flag(&detail.slug);
        if !instant_matches.is_empty() {
            nekobt::persist_instant_matches(&mut guard, &instant_matches);
        }
        guard.apply_saved_magnets(&mut detail);
        guard.upsert_detail(&detail);
        let _ = guard.persist();
    }

    Ok(detail)
}

#[tauri::command]
pub async fn resolve_episode_link(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    link_id: Option<String>,
    open_torrent: Option<bool>,
) -> AppResult<BypassResult> {
    let result = state
        .resolver
        .resolve(Some(&app), &state.store, &url, link_id.as_deref())
        .await?;

    if open_torrent.unwrap_or(false) {
        app.opener()
            .open_url(&result.magnet_uri, None::<&str>)
            .map_err(|e| AppError::Opener(e.to_string()))?;
    }

    Ok(result)
}

#[tauri::command]
pub async fn resolve_batch_links(
    app: AppHandle,
    state: State<'_, AppState>,
    raw_input: String,
    open_when_single: Option<bool>,
) -> AppResult<Vec<BypassResult>> {
    let urls = bypasser::extract_shortlinks_from_text(&raw_input);
    if urls.is_empty() {
        return Err(AppError::Validation(
            "nenhum link do otakufilmes.org ou magnet válido encontrado no texto".into(),
        ));
    }

    let futs = urls.iter().map(|u| {
        let resolver = Arc::clone(&state.resolver);
        let store = Arc::clone(&state.store);
        let app_ref = app.clone();
        async move { resolver.resolve(Some(&app_ref), &store, u, None).await }
    });

    let outcomes = futures::future::join_all(futs).await;
    let mut results = Vec::with_capacity(outcomes.len());
    let mut first_err: Option<AppError> = None;

    for outcome in outcomes {
        match outcome {
            Ok(res) => results.push(res),
            Err(err) if first_err.is_none() => first_err = Some(err),
            Err(_) => {}
        }
    }

    if results.is_empty()
        && let Some(err) = first_err
    {
        return Err(err);
    }

    if open_when_single.unwrap_or(false)
        && results.len() == 1
        && let Some(single) = results.first()
    {
        let _ = app.opener().open_url(&single.magnet_uri, None::<&str>);
    }

    Ok(results)
}

#[tauri::command]
pub async fn prefetch_all_anime_magnets(
    app: AppHandle,
    state: State<'_, AppState>,
    slug_or_url: String,
) -> AppResult<usize> {
    let slug = scraper::extract_slug(&slug_or_url);
    let cached = state.store.lock().ok().and_then(|g| g.get_detail(&slug));
    let detail = match cached {
        Some(d) => d,
        None => {
            let mut fetched = scraper::fetch_anime_detail(&state.http, &slug_or_url).await?;
            if let Ok(mut guard) = state.store.lock() {
                guard.apply_saved_magnets(&mut fetched);
                guard.upsert_detail(&fetched);
                let _ = guard.persist();
            }
            fetched
        }
    };

    Ok(state
        .resolver
        .spawn_prefetch_for_detail(app, Arc::clone(&state.store), &detail, None))
}

#[tauri::command]
pub async fn save_episode_magnet(
    state: State<'_, AppState>,
    link_id: String,
    magnet_uri: Option<String>,
) -> AppResult<()> {
    let mut guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    guard.save_magnet(&link_id, magnet_uri)
}

#[tauri::command]
pub async fn open_external_link(app: AppHandle, target_url: String) -> AppResult<()> {
    let trimmed = target_url.trim();
    let lower = trimmed.to_lowercase();
    if !(lower.starts_with("magnet:")
        || lower.starts_with("https://")
        || lower.starts_with("http://"))
    {
        return Err(AppError::Validation(
            "apenas links magnet:, https:// ou http:// são permitidos".into(),
        ));
    }
    app.opener()
        .open_url(trimmed, None::<&str>)
        .map_err(|e| AppError::Opener(e.to_string()))
}

#[tauri::command]
pub async fn open_folder_in_explorer(app: AppHandle, folder_path: String) -> AppResult<()> {
    let trimmed = folder_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("caminho da pasta vazio".into()));
    }
    app.opener()
        .open_path(trimmed, None::<&str>)
        .map_err(|e| AppError::Opener(e.to_string()))
}

#[tauri::command]
pub async fn get_seasonal_animes(
    state: State<'_, AppState>,
    mode: String,
    custom_season: Option<String>,
    custom_year: Option<i32>,
) -> AppResult<SeasonalFeedResponse> {
    let mut feed = seasons::fetch_seasonal_animes(
        &state.http,
        &mode,
        custom_season.as_deref(),
        custom_year,
        None,
    )
    .await?;

    if let Ok(guard) = state.store.lock() {
        for item in &mut feed.items {
            let mut terms = vec![item.title_romaji.clone()];
            if let Some(en) = &item.title_english {
                terms.push(en.clone());
            }
            let mal_ids: Vec<u64> = item.mal_id.into_iter().collect();
            if let Some(hit) = guard.search_local(&terms, &mal_ids, 1).into_iter().next() {
                let hn = normalize_search_text(&hit.title);
                let rn = normalize_search_text(&item.title_romaji);
                if (hit.mal_id.is_some() && hit.mal_id == item.mal_id)
                    || hn == rn
                    || hn.starts_with(&rn)
                    || rn.starts_with(&hn)
                {
                    item.matched_slug = Some(hit.slug);
                }
            }
        }
    }

    Ok(feed)
}

#[tauri::command]
pub async fn get_live_airing_calendar(
    state: State<'_, AppState>,
) -> AppResult<Vec<AiringDayGroup>> {
    let mut groups = seasons::fetch_live_airing_calendar(&state.http, None).await?;
    if let Ok(guard) = state.store.lock() {
        for group in &mut groups {
            for item in &mut group.items {
                let mut terms = vec![item.title_romaji.clone()];
                if let Some(en) = &item.title_english {
                    terms.push(en.clone());
                }
                let mal_ids: Vec<u64> = item.mal_id.into_iter().collect();
                if let Some(hit) = guard.search_local(&terms, &mal_ids, 1).into_iter().next() {
                    let hn = normalize_search_text(&hit.title);
                    let rn = normalize_search_text(&item.title_romaji);
                    if (hit.mal_id.is_some() && hit.mal_id == item.mal_id)
                        || hn == rn
                        || hn.starts_with(&rn)
                        || rn.starts_with(&hn)
                    {
                        item.matched_slug = Some(hit.slug);
                    }
                }
            }
        }
    }
    Ok(groups)
}

#[tauri::command]
pub async fn get_panoramic_wallpapers(state: State<'_, AppState>) -> AppResult<Vec<WallpaperItem>> {
    seasons::fetch_panoramic_wallpapers(&state.http, None).await
}

#[tauri::command]
pub async fn search_nyaa_ptbr(
    state: State<'_, AppState>,
    query: String,
    pt_only: Option<bool>,
    lang: Option<String>,
) -> AppResult<NyaaSearchResponse> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    nyaa::search_nyaa_for_lang(&state.http, &query, pt_only.unwrap_or(true), &active_lang).await
}

#[tauri::command]
pub async fn p2p_get_default_dir(state: State<'_, AppState>) -> AppResult<String> {
    Ok(state
        .torrent
        .default_download_dir()
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
pub async fn p2p_set_default_dir(state: State<'_, AppState>, path: String) -> AppResult<String> {
    let clean = path.trim();
    if clean.is_empty() {
        return Err(AppError::Validation("caminho inválido".into()));
    }
    let updated = state
        .torrent
        .set_default_download_dir(PathBuf::from(clean))?;
    if let Ok(mut guard) = state.store.lock() {
        let _ = guard.set_default_download_dir(updated.clone());
    }
    Ok(updated)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn p2p_add_download(
    app: AppHandle,
    state: State<'_, AppState>,
    magnet_or_url: String,
    anime_title: String,
    episode_label: Option<String>,
    episode_number: Option<u32>,
    cover_url: Option<String>,
    custom_root_dir: Option<String>,
    exact_target_folder: Option<String>,
) -> AppResult<P2pDownloadItem> {
    let item = if let Some(exact) = exact_target_folder
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        state
            .torrent
            .add_download_into_folder(
                &magnet_or_url,
                &anime_title,
                episode_label,
                episode_number,
                cover_url,
                PathBuf::from(exact),
            )
            .await?
    } else {
        let root = custom_root_dir
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        state
            .torrent
            .add_download(
                &magnet_or_url,
                &anime_title,
                episode_label,
                episode_number,
                cover_url,
                root,
            )
            .await?
    };
    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }
    Ok(item)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn p2p_download_full_anime(
    app: AppHandle,
    state: State<'_, AppState>,
    slug_or_url: Option<String>,
    fallback_title: String,
    mal_id: Option<u64>,
    cover_url: Option<String>,
    preferred_codec: Option<String>,
    custom_root_dir: Option<String>,
    exact_target_folder: Option<String>,
    lang: Option<String>,
) -> AppResult<BatchEnqueueResult> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let is_en = active_lang.to_ascii_lowercase().starts_with("en");
    let clean_title = fallback_title.trim().to_string();

    let resolved_detail = if is_en {
        None
    } else {
        catalog_api::resolve_darkmahou_for_title(
            &app,
            &state.http,
            &state.store,
            &state.resolver,
            mal_id,
            &clean_title,
            slug_or_url.as_deref(),
        )
        .await
    };

    let final_cover = cover_url.or_else(|| {
        resolved_detail
            .as_ref()
            .map(|d| d.cover_url.clone())
            .filter(|c| !c.is_empty())
    });

    let target_anime_folder = if let Some(exact) = exact_target_folder
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(exact);
        std::fs::create_dir_all(&p)?;
        p
    } else {
        let effective_root = custom_root_dir
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| state.torrent.default_download_dir());
        crate::torrent_engine::resolve_anime_subfolder(&effective_root, &clean_title)?
    };

    let already_in_engine = state
        .torrent
        .episodes_in_engine_for_folder(&target_anime_folder);

    // Default codec preference is "1080p HEVC" (automatically falls back to "1080p" normal if unavailable)
    let effective_codec = preferred_codec
        .filter(|c| c != "Todos" && c != "All" && !c.trim().is_empty())
        .unwrap_or_else(|| "1080p HEVC".to_string());

    let report = nyaa::build_smart_anime_download_plan_for_lang(
        Some(&app),
        &state.http,
        Some(&state.store),
        Some(&state.resolver),
        resolved_detail.as_ref(),
        &clean_title,
        Some(&effective_codec),
        Some(&target_anime_folder),
        &already_in_engine,
        &active_lang,
    )
    .await?;

    let batch_res = state
        .torrent
        .enqueue_full_anime_batch_into_folder(
            &clean_title,
            final_cover,
            target_anime_folder,
            report.plans,
            report.already_on_disk.len(),
        )
        .await?;

    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }

    Ok(batch_res)
}

#[tauri::command]
pub async fn p2p_get_snapshot(state: State<'_, AppState>) -> AppResult<P2pSessionSnapshot> {
    state.torrent.snapshot().await
}

#[tauri::command]
pub async fn p2p_pause(app: AppHandle, state: State<'_, AppState>, id: usize) -> AppResult<()> {
    state.torrent.pause(id).await?;
    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }
    Ok(())
}

#[tauri::command]
pub async fn p2p_resume(app: AppHandle, state: State<'_, AppState>, id: usize) -> AppResult<()> {
    state.torrent.resume(id).await?;
    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_unified_catalog(
    state: State<'_, AppState>,
    feed: Option<String>,
    search: Option<String>,
    genre: Option<String>,
    custom_season: Option<String>,
    custom_year: Option<i32>,
    page: Option<u32>,
    lang: Option<String>,
) -> AppResult<UnifiedCatalogResponse> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    catalog_api::fetch_unified_catalog(
        &state.http,
        &state.store,
        feed.as_deref().unwrap_or("trending"),
        search.as_deref(),
        genre.as_deref(),
        custom_season.as_deref(),
        custom_year,
        page.unwrap_or(1),
        &active_lang,
    )
    .await
}

#[tauri::command]
pub async fn get_unified_anime_hub(
    app: AppHandle,
    state: State<'_, AppState>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: String,
    lang: Option<String>,
) -> AppResult<UnifiedAnimeHub> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    // Cache completo → responde na hora.
    if let Some(hub) = catalog_api::cached_unified_anime_hub(
        &state.store,
        &state.torrent,
        anilist_id,
        mal_id,
        &title_query,
        &active_lang,
    ) {
        return Ok(hub);
    }
    // Núcleo (AniList + pasta local) volta já; Jikan/DarkMahou/Nyaa/sinopse PT
    // chegam depois pelo evento `anime-hub-sources`.
    let (core, ctx) = catalog_api::fetch_unified_anime_hub_core(
        &state.http,
        &state.store,
        &state.torrent,
        anilist_id,
        mal_id,
        &title_query,
        &active_lang,
    )
    .await?;
    let request_key = format!("{}:{}", core.media.anilist_id, active_lang);
    if let Some(inflight) = catalog_api::HubSourcesGuard::try_begin(&request_key) {
        let (http, store, resolver, torrent) = (
            state.http.clone(),
            Arc::clone(&state.store),
            Arc::clone(&state.resolver),
            Arc::clone(&state.torrent),
        );
        let core_for_sources = core.clone();
        tauri::async_runtime::spawn(async move {
            let full = catalog_api::complete_unified_anime_hub(
                &app,
                &http,
                &store,
                &resolver,
                &torrent,
                core_for_sources,
                ctx,
                &active_lang,
            )
            .await;
            drop(inflight);
            let _ = app.emit(
                "anime-hub-sources",
                serde_json::json!({ "requestKey": request_key, "hub": full }),
            );
        });
    }
    Ok(core)
}

#[tauri::command]
pub async fn get_app_language(state: State<'_, AppState>) -> AppResult<String> {
    let guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    Ok(guard.app_language())
}

#[tauri::command]
pub async fn set_app_language(state: State<'_, AppState>, lang: String) -> AppResult<String> {
    let mut guard = state
        .store
        .lock()
        .map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    guard.set_app_language(lang)
}

#[tauri::command]
pub async fn scan_anime_library(state: State<'_, AppState>) -> AppResult<Vec<LocalLibraryFolderItem>> {
    library_scanner::scan_local_anime_library(&state.http, &state.store, &state.torrent).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_anime_auto_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    anime_title: String,
    cover_url: Option<String>,
    darkmahou_slug: Option<String>,
    custom_root_dir: Option<String>,
    enabled: bool,
) -> AppResult<AutoSyncRule> {
    let root = custom_root_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let rule = library_scanner::set_auto_sync_for_anime(
        &state.store,
        &state.torrent,
        anilist_id,
        mal_id,
        &anime_title,
        cover_url,
        darkmahou_slug,
        root,
        enabled,
    )?;

    // When user enables Auto-Sync, immediately run a pass for this anime to queue any missing episodes!
    if enabled {
        let app_clone = app.clone();
        let http = state.http.clone();
        let store = Arc::clone(&state.store);
        let resolver = Arc::clone(&state.resolver);
        let torrent = Arc::clone(&state.torrent);
        let key = rule.key.clone();
        tauri::async_runtime::spawn(async move {
            let _ = library_scanner::run_auto_sync_pass(
                &app_clone,
                &http,
                &store,
                &resolver,
                &torrent,
                Some(&key),
            )
            .await;
        });
    }

    Ok(rule)
}

#[tauri::command]
pub async fn run_library_auto_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    only_rule_key: Option<String>,
) -> AppResult<AutoSyncRunSummary> {
    library_scanner::run_auto_sync_pass(
        &app,
        &state.http,
        &state.store,
        &state.resolver,
        &state.torrent,
        only_rule_key.as_deref(),
    )
    .await
}

/// Tira da lista os downloads concluídos (os arquivos continuam no disco).
#[tauri::command]
pub async fn p2p_clear_completed(app: AppHandle, state: State<'_, AppState>) -> AppResult<usize> {
    let removed = state.torrent.clear_completed().await?;
    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }
    Ok(removed)
}

#[tauri::command]
pub async fn p2p_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: usize,
    delete_files: Option<bool>,
) -> AppResult<()> {
    state
        .torrent
        .remove(id, delete_files.unwrap_or(false))
        .await?;
    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaDownloadResult {
    pub download: P2pDownloadItem,
    pub subtitle: Option<DownloadedSubtitleResult>,
}

#[tauri::command]
pub async fn get_cinema_catalog(
    state: State<'_, AppState>,
    feed: Option<String>,
    search: Option<String>,
    genre: Option<String>,
    page: Option<u32>,
    lang: Option<String>,
) -> AppResult<CinemaCatalogResponse> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_catalog(
        &state.http,
        feed.as_deref().unwrap_or("movies_popular"),
        search.as_deref(),
        genre.as_deref(),
        page.unwrap_or(1),
        &active_lang,
    )
    .await
}

#[tauri::command]
pub async fn get_cinema_wallpapers(
    state: State<'_, AppState>,
    lang: Option<String>,
) -> AppResult<Vec<WallpaperItem>> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_wallpapers(&state.http, &active_lang).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_cinema_meta(
    state: State<'_, AppState>,
    imdb_id: String,
    media_type: String,
    lang: Option<String>,
    fallback_title: Option<String>,
    fallback_year: Option<String>,
    fallback_poster: Option<String>,
    source_site: Option<String>,
    source_page_url: Option<String>,
    upload_season: Option<u32>,
) -> AppResult<CinemaMetaDetail> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_meta_resolved(
        &state.http,
        &state.store,
        &imdb_id,
        &media_type,
        &active_lang,
        fallback_title.as_deref(),
        fallback_year.as_deref(),
        fallback_poster.as_deref(),
        source_site.as_deref(),
        source_page_url.as_deref(),
        upload_season,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_cinema_torrents(
    state: State<'_, AppState>,
    imdb_id: String,
    media_type: String,
    title_pt: String,
    title_original: String,
    year: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    source_site: Option<String>,
    source_page_url: Option<String>,
    lang: Option<String>,
) -> AppResult<CinemaTorrentsSummary> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_torrents_summary(
        &state.http,
        &imdb_id,
        &media_type,
        &title_pt,
        &title_original,
        year.as_deref(),
        season,
        episode,
        source_site.as_deref(),
        source_page_url.as_deref(),
        &active_lang,
    )
    .await
}

#[tauri::command]
pub async fn get_cinema_hub(
    state: State<'_, AppState>,
    imdb_id: String,
    media_type: String,
    season: Option<u32>,
    episode: Option<u32>,
    lang: Option<String>,
) -> AppResult<CinemaHubDetail> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_hub(
        &state.http,
        &state.store,
        &imdb_id,
        &media_type,
        season,
        episode,
        &active_lang,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cinema_download_torrent(
    app: AppHandle,
    state: State<'_, AppState>,
    magnet_uri: String,
    imdb_id: String,
    media_type: String,
    title: String,
    release_title: String,
    quality_label: String,
    season: Option<u32>,
    episode: Option<u32>,
    cover_url: Option<String>,
    auto_subtitle_ptbr: bool,
    custom_root_dir: Option<String>,
    lang: Option<String>,
) -> AppResult<CinemaDownloadResult> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let is_en = active_lang.to_ascii_lowercase().starts_with("en");
    let root_dir = resolve_cinema_root_dir(&state, custom_root_dir);

    let mut target_folder = resolve_anime_subfolder(&root_dir, &title)?;
    if media_type == "series"
        && let Some(s) = season
    {
        let pt_sub = target_folder.join(format!("Temporada {s:02}"));
        let en_sub = target_folder.join(format!("Season {s:02}"));
        target_folder = if pt_sub.exists() {
            pt_sub
        } else if en_sub.exists() || is_en {
            en_sub
        } else {
            pt_sub
        };
        std::fs::create_dir_all(&target_folder)?;
    }

    let ep_label = match (season, episode) {
        (Some(s), Some(e)) => Some(if is_en {
            format!("Season {s} · Ep {e:02} · {quality_label}")
        } else {
            format!("{s}ª Temporada · Ep {e:02} · {quality_label}")
        }),
        (Some(s), None) if media_type == "series" => Some(if is_en {
            format!("Season {s} Complete · {quality_label}")
        } else {
            format!("{s}ª Temporada Completa · {quality_label}")
        }),
        _ => Some(quality_label),
    };

    let download = state
        .torrent
        .add_download_into_folder(
            &magnet_uri,
            &title,
            ep_label,
            episode,
            cover_url,
            target_folder.clone(),
        )
        .await?;

    let subtitle = if auto_subtitle_ptbr {
        subtitles::download_best_subtitle_for_lang(
            &state.http,
            &imdb_id,
            &media_type,
            &title,
            season,
            episode,
            Some(&release_title),
            &target_folder,
            &active_lang,
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    if let Ok(snap) = state.torrent.snapshot().await {
        let _ = app.emit("p2p-downloads-tick", &snap);
    }

    Ok(CinemaDownloadResult { download, subtitle })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cinema_download_subtitle_only(
    state: State<'_, AppState>,
    imdb_id: String,
    media_type: String,
    title: String,
    release_title: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    custom_root_dir: Option<String>,
    lang: Option<String>,
) -> AppResult<Option<DownloadedSubtitleResult>> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let is_en = active_lang.to_ascii_lowercase().starts_with("en");
    let root_dir = resolve_cinema_root_dir(&state, custom_root_dir);

    let mut target_folder = resolve_anime_subfolder(&root_dir, &title)?;
    if media_type == "series"
        && let Some(s) = season
    {
        let pt_sub = target_folder.join(format!("Temporada {s:02}"));
        let en_sub = target_folder.join(format!("Season {s:02}"));
        target_folder = if pt_sub.exists() {
            pt_sub
        } else if en_sub.exists() || is_en {
            en_sub
        } else {
            pt_sub
        };
        std::fs::create_dir_all(&target_folder)?;
    }

    subtitles::download_best_subtitle_for_lang(
        &state.http,
        &imdb_id,
        &media_type,
        &title,
        season,
        episode,
        release_title.as_deref(),
        &target_folder,
        &active_lang,
    )
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefetchAnimeReq {
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub title_query: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefetchCinemaReq {
    pub imdb_id: String,
    pub media_type: String,
    pub title_pt: String,
    pub title_original: String,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub source_site: Option<String>,
    pub source_page_url: Option<String>,
    pub upload_season: Option<u32>,
}

/// Silently pre-warms Anime hubs (AniList + DarkMahou + Nyaa/NekoBT) in the background
/// with bounded concurrency so clicking a cover opens instantaneously!
#[tauri::command]
pub async fn prefetch_anime_hubs(
    app: AppHandle,
    state: State<'_, AppState>,
    items: Vec<PrefetchAnimeReq>,
    lang: Option<String>,
) -> AppResult<()> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let http = state.http.clone();
    let store = Arc::clone(&state.store);
    let resolver = Arc::clone(&state.resolver);
    let torrent = Arc::clone(&state.torrent);

    let todo: Vec<PrefetchAnimeReq> = items
        .into_iter()
        .filter(|it| {
            !catalog_api::is_anime_hub_cached(
                it.anilist_id,
                it.mal_id,
                &it.title_query,
                &active_lang,
            )
        })
        .take(5)
        .collect();

    if todo.is_empty() || !catalog_api::anilist_quota_comfortable() {
        return Ok(());
    }

    tauri::async_runtime::spawn(async move {
        for req in todo {
            if !catalog_api::anilist_quota_comfortable() {
                break;
            }
            let _ = catalog_api::fetch_unified_anime_hub(
                &app,
                &http,
                &store,
                &resolver,
                &torrent,
                req.anilist_id,
                req.mal_id,
                &req.title_query,
                &active_lang,
            )
            .await;
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        }
    });

    Ok(())
}

/// Silently pre-warms Cinema metadata (IMDb PT-BR, cast, sequels, reviews, episodes) AND
/// verified torrents in the background so clicking any movie/series cover opens with zero wait!
#[tauri::command]
pub async fn prefetch_cinema_items(
    state: State<'_, AppState>,
    items: Vec<PrefetchCinemaReq>,
    lang: Option<String>,
) -> AppResult<()> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let http = state.http.clone();
    let store = Arc::clone(&state.store);

    let todo: Vec<PrefetchCinemaReq> = items.into_iter().take(12).collect();
    if todo.is_empty() {
        return Ok(());
    }

    tauri::async_runtime::spawn(async move {
        stream::iter(todo)
            .for_each_concurrent(3, |req| {
                let http_c = http.clone();
                let store_c = Arc::clone(&store);
                let lang_c = active_lang.clone();
                async move {
                    let season = if req.media_type == "series" {
                        Some(req.upload_season.unwrap_or(1))
                    } else {
                        None
                    };
                    let meta_ready = cinema_api::is_cinema_meta_cached(
                        &req.imdb_id,
                        &req.media_type,
                        &lang_c,
                    );
                    let meta_res = if meta_ready {
                        None
                    } else {
                        cinema_api::fetch_cinema_meta_resolved(
                            &http_c,
                            &store_c,
                            &req.imdb_id,
                            &req.media_type,
                            &lang_c,
                            Some(&req.title_pt),
                            req.year.as_deref(),
                            req.poster_url.as_deref(),
                            req.source_site.as_deref(),
                            req.source_page_url.as_deref(),
                            req.upload_season,
                        )
                        .await
                        .ok()
                    };

                    let eff_id = meta_res
                        .as_ref()
                        .map(|m| m.media.imdb_id.as_str())
                        .unwrap_or(&req.imdb_id);
                    let eff_pt = meta_res
                        .as_ref()
                        .map(|m| m.media.title_pt.as_str())
                        .unwrap_or(&req.title_pt);
                    let eff_orig = meta_res
                        .as_ref()
                        .map(|m| m.media.title_original.as_str())
                        .unwrap_or(&req.title_original);
                    let eff_year = meta_res
                        .as_ref()
                        .and_then(|m| m.media.year.as_deref())
                        .or(req.year.as_deref());

                    if !cinema_torrents::is_cinema_torrents_cached(
                        eff_id,
                        &req.media_type,
                        season,
                        None,
                        &lang_c,
                    ) {
                        let _ = cinema_api::fetch_cinema_torrents_summary(
                            &http_c,
                            eff_id,
                            &req.media_type,
                            eff_pt,
                            eff_orig,
                            eff_year,
                            season,
                            None,
                            req.source_site.as_deref(),
                            req.source_page_url.as_deref(),
                            &lang_c,
                        )
                        .await;
                    }
                }
            })
            .await;
    });

    Ok(())
}

#[tauri::command]
pub async fn get_cinema_schedule(
    state: State<'_, AppState>,
    lang: Option<String>,
) -> AppResult<CinemaScheduleResponse> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    cinema_api::fetch_cinema_schedule(&state.http, &state.store, &active_lang).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_series_folder_status(
    state: State<'_, AppState>,
    imdb_id: String,
    title_pt: String,
    title_original: String,
    poster_url: Option<String>,
    season: u32,
    aired_episodes: Vec<u32>,
    next_episode_label_pt: Option<String>,
    next_episode_label_en: Option<String>,
) -> AppResult<SeriesFolderStatus> {
    Ok(series_tracker::inspect_series_folder_status(
        &state.store,
        &state.torrent,
        &imdb_id,
        &title_pt,
        &title_original,
        poster_url,
        season.max(1),
        aired_episodes,
        next_episode_label_pt,
        next_episode_label_en,
    ))
}

#[tauri::command]
pub async fn list_tracked_series_folders(
    state: State<'_, AppState>,
) -> AppResult<Vec<SeriesFolderStatus>> {
    series_tracker::list_tracked_series_folders(&state.http, &state.store, &state.torrent).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn set_series_auto_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    imdb_id: String,
    title: String,
    title_original: String,
    poster_url: Option<String>,
    season: u32,
    auto_subtitle_ptbr: bool,
    custom_root_dir: Option<String>,
    enabled: bool,
) -> AppResult<SeriesAutoSyncRule> {
    let root = custom_root_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let rule = series_tracker::set_series_auto_sync(
        &state.store,
        &state.torrent,
        &imdb_id,
        &title,
        &title_original,
        poster_url,
        season.max(1),
        auto_subtitle_ptbr,
        root,
        enabled,
    )?;

    if enabled {
        let app_clone = app.clone();
        let http = state.http.clone();
        let store = Arc::clone(&state.store);
        let torrent = Arc::clone(&state.torrent);
        let id = rule.imdb_id.clone();
        tauri::async_runtime::spawn(async move {
            let _ = series_tracker::run_series_auto_sync_pass(
                &app_clone,
                &http,
                &store,
                &torrent,
                Some(&id),
            )
            .await;
        });
    }

    Ok(rule)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn download_missing_series_episodes(
    app: AppHandle,
    state: State<'_, AppState>,
    imdb_id: String,
    title_pt: String,
    title_original: String,
    year: Option<String>,
    poster_url: Option<String>,
    season: u32,
    aired_episodes: Option<Vec<u32>>,
    auto_subtitle_ptbr: bool,
    custom_root_dir: Option<String>,
    lang: Option<String>,
) -> AppResult<SeriesBatchResult> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let root = custom_root_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    series_tracker::download_missing_series_episodes(
        &app,
        &state.http,
        &state.store,
        &state.torrent,
        &imdb_id,
        &title_pt,
        &title_original,
        year.as_deref(),
        poster_url,
        season.max(1),
        aired_episodes,
        auto_subtitle_ptbr,
        root,
        &active_lang,
    )
    .await
}

#[tauri::command]
pub async fn run_series_auto_sync(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SeriesAutoSyncSummary> {
    series_tracker::run_series_auto_sync_pass(&app, &state.http, &state.store, &state.torrent, None)
        .await
}

// =============================================================================
// MANGA / MANHWA / MANHUA + READER + CBZ + AI SPEECH-BUBBLE OCR TRANSLATOR
// =============================================================================

#[tauri::command]
pub async fn get_manga_catalog(
    state: State<'_, AppState>,
    feed: String,
    search: Option<String>,
    genre: Option<String>,
    status: Option<String>,
    page: Option<u32>,
    lang: Option<String>,
) -> AppResult<MangaCatalogResponse> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    manga_api::fetch_manga_catalog(
        &state.http,
        &state.store,
        &feed,
        search.as_deref(),
        genre.as_deref(),
        status.as_deref(),
        page.unwrap_or(1),
        &active_lang,
    )
    .await
}

#[tauri::command]
pub async fn get_manga_schedule_updates(
    state: State<'_, AppState>,
) -> AppResult<Vec<MangaScheduleUpdateItem>> {
    let entries: Vec<LibraryEntry> = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        let mut list: Vec<LibraryEntry> = guard
            .data()
            .entries
            .values()
            .filter(|e| e.media_kind == "manga" && (e.is_favorite || e.watch_status == "watching"))
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            b.is_favorite
                .cmp(&a.is_favorite)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        list
    };
    Ok(manga_api::fetch_manga_schedule_updates(&state.http, entries).await)
}

#[tauri::command]
pub async fn get_manga_schedule_page(
    state: State<'_, AppState>,
    page: Option<u32>,
    per_page: Option<usize>,
    search: Option<String>,
    status_filter: Option<String>,
    check_live: Option<bool>,
) -> AppResult<MangaSchedulePageResponse> {
    Ok(manga_api::fetch_manga_schedule_page(
        &state.http,
        &state.library,
        page.unwrap_or(1),
        per_page.unwrap_or(24),
        search.as_deref(),
        status_filter.as_deref(),
        check_live.unwrap_or(false),
    )
    .await)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_manga_hub(
    state: State<'_, AppState>,
    anilist_id: Option<u64>,
    title_query: String,
    source_hint: Option<String>,
    source_url: Option<String>,
    fallback_cover: Option<String>,
    lang: Option<String>,
) -> AppResult<MangaHubDetail> {
    let active_lang = lang.unwrap_or_else(|| {
        state
            .store
            .lock()
            .ok()
            .map(|g| g.app_language())
            .unwrap_or_else(|| "pt-BR".to_string())
    });
    let hub = manga_api::fetch_manga_hub(
        &state.http,
        &state.store,
        anilist_id,
        &title_query,
        source_hint.as_deref(),
        source_url.as_deref(),
        fallback_cover.as_deref(),
        &active_lang,
    )
    .await?;

    // Silently backfill official HD cover, discovered aliases & latest total chapters into user's Library!
    let mut lookup_aliases: Vec<String> = hub.synonyms.clone();
    if let Some(ref en) = hub.media.title_english {
        lookup_aliases.push(en.clone());
    }
    lookup_aliases.push(hub.media.title.clone());
    let matched_source_url = hub
        .sources
        .first()
        .map(|s| s.manga_url.as_str())
        .or(source_url.as_deref());

    if let Ok(mut guard) = state.library.lock() {
        let mut target_keys: Vec<String> = Vec::new();
        for k in [
            format!("manga:{}", normalize_search_text(&title_query)),
            format!("manga:{}", normalize_search_text(&hub.media.title)),
        ] {
            if guard.data().entries.contains_key(&k) && !target_keys.contains(&k) {
                target_keys.push(k);
            }
        }
        if let Some(found_k) = guard.find_matching_manga_key(
            &title_query,
            hub.media.title_english.as_deref(),
            hub.media.anilist_id,
            hub.media.mal_id,
            matched_source_url,
            &lookup_aliases,
        ) && !target_keys.contains(&found_k)
        {
            target_keys.push(found_k);
        }

        let mut changed = false;
        for k in target_keys {
            if let Some(entry) = guard.data_mut().entries.get_mut(&k) {
                if !manga_api::is_reliable_official_cover_url(&entry.cover_url)
                    && manga_api::is_reliable_official_cover_url(&hub.media.cover_url)
                {
                    entry.cover_url = hub.media.cover_url.clone();
                    changed = true;
                }
                if entry.anilist_id.is_none() && hub.media.anilist_id.is_some() {
                    entry.anilist_id = hub.media.anilist_id;
                    changed = true;
                }
                if entry.mal_id.is_none() && hub.media.mal_id.is_some() {
                    entry.mal_id = hub.media.mal_id;
                    changed = true;
                }
                if let Some(first_src) = hub.sources.first()
                    && first_src.chapter_count as u32 > entry.total_units.unwrap_or(0)
                {
                    entry.total_units = Some(first_src.chapter_count as u32);
                    changed = true;
                }
                for al in hub
                    .synonyms
                    .iter()
                    .chain(hub.media.title_english.iter())
                    .chain(std::iter::once(&hub.media.title))
                    .chain(std::iter::once(&title_query))
                {
                    let t = al.trim();
                    if t.len() >= 2 && !entry.aliases.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                        entry.aliases.push(t.to_string());
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let _ = guard.persist();
        }
    }

    Ok(hub)
}

#[tauri::command]
pub async fn get_manga_chapter_pages(
    state: State<'_, AppState>,
    source_id: String,
    chapter_url: String,
) -> AppResult<MangaChapterPagesResponse> {
    if source_id == "local_cbz" {
        return manga_cbz::list_cbz_chapter_pages(&chapter_url);
    }
    manga_api::fetch_manga_chapter_pages(&state.http, &source_id, &chapter_url).await
}

#[tauri::command]
pub async fn get_manga_page_data_url(
    state: State<'_, AppState>,
    image_url: String,
    referer: String,
) -> AppResult<String> {
    manga_api::fetch_manga_page_data_url(&state.http, &image_url, &referer).await
}

#[tauri::command]
pub async fn download_manga_chapter_cbz(
    state: State<'_, AppState>,
    manga_title: String,
    chapter_title: String,
    source_id: String,
    chapter_url: String,
    custom_root_dir: Option<String>,
) -> AppResult<CbzDownloadResult> {
    let root = resolve_manga_root_dir(&state, custom_root_dir);
    let parent_for_legacy = root.parent().unwrap_or(&root);
    let target = if root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("mangas"))
    {
        parent_for_legacy.to_path_buf()
    } else {
        root
    };
    manga_api::download_manga_chapter_cbz(
        &state.http,
        &manga_title,
        &chapter_title,
        &source_id,
        &chapter_url,
        &target,
    )
    .await
}

#[tauri::command]
pub async fn manga_cbz_start_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    manga_title: String,
    cover_url: Option<String>,
    chapters: Vec<BatchCbzChapterReq>,
    custom_root_dir: Option<String>,
) -> AppResult<CbzDownloadJob> {
    let manga_root = resolve_manga_root_dir(&state, custom_root_dir);
    state.manga_cbz.start_batch_download(
        app,
        state.http.clone(),
        manga_title,
        cover_url,
        chapters,
        manga_root,
    )
}

#[tauri::command]
pub async fn manga_cbz_get_jobs(state: State<'_, AppState>) -> AppResult<Vec<CbzDownloadJob>> {
    Ok(state.manga_cbz.snapshot())
}

#[tauri::command]
pub async fn manga_cbz_cancel_job(state: State<'_, AppState>, job_id: String) -> AppResult<bool> {
    Ok(state.manga_cbz.cancel_job(&job_id))
}

#[tauri::command]
pub async fn manga_cbz_clear_finished(
    state: State<'_, AppState>,
) -> AppResult<Vec<CbzDownloadJob>> {
    Ok(state.manga_cbz.clear_finished())
}

#[tauri::command]
pub async fn manga_scan_offline_library(
    state: State<'_, AppState>,
    custom_root_dir: Option<String>,
) -> AppResult<Vec<OfflineMangaFolder>> {
    let manga_root = resolve_manga_root_dir(&state, custom_root_dir);
    let lib = Arc::clone(&state.library);
    tokio::task::spawn_blocking(move || manga_cbz::scan_offline_manga_library(&manga_root, &lib))
        .await
        .map_err(|e| AppError::Parse(e.to_string()))
}

#[tauri::command]
pub async fn manga_find_offline_chapters(
    state: State<'_, AppState>,
    manga_title: String,
    aliases: Option<Vec<String>>,
) -> AppResult<Vec<OfflineCbzChapter>> {
    let manga_root = resolve_manga_root_dir(&state, None);
    let als = aliases.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        manga_cbz::find_offline_chapters_for_manga(&manga_root, &manga_title, &als)
    })
    .await
    .map_err(|e| AppError::Parse(e.to_string()))
}

#[tauri::command]
pub async fn manga_get_cbz_pages(cbz_path: String) -> AppResult<MangaChapterPagesResponse> {
    tokio::task::spawn_blocking(move || manga_cbz::list_cbz_chapter_pages(&cbz_path))
        .await
        .map_err(|e| AppError::Parse(e.to_string()))?
}

#[tauri::command]
pub async fn mobile_sync_get_status(state: State<'_, AppState>) -> AppResult<MobileSyncStatus> {
    Ok(state.mobile_sync.status())
}

#[tauri::command]
pub async fn mobile_sync_start(
    app: AppHandle,
    state: State<'_, AppState>,
    port: Option<u16>,
) -> AppResult<MobileSyncStatus> {
    state
        .mobile_sync
        .start(app, Arc::clone(&state.library), port)
        .await
}

#[tauri::command]
pub async fn mobile_sync_stop(state: State<'_, AppState>) -> AppResult<MobileSyncStatus> {
    Ok(state.mobile_sync.stop())
}

#[tauri::command]
pub async fn mobile_sync_regenerate_pin(
    state: State<'_, AppState>,
) -> AppResult<MobileSyncStatus> {
    Ok(state.mobile_sync.regenerate_pin())
}

#[tauri::command]
pub async fn get_ocr_status(state: State<'_, AppState>) -> AppResult<OcrEngineStatus> {
    Ok(manga_ocr::ocr_models_status(&state.data_dir))
}

#[tauri::command]
pub async fn translate_manga_page_bubbles(
    state: State<'_, AppState>,
    manga_title: String,
    image_url: String,
    referer: String,
    target_lang: Option<String>,
    prev_image_url: Option<String>,
    next_image_url: Option<String>,
) -> AppResult<MangaPageTranslationResult> {
    let settings = state
        .library
        .lock()
        .map(|g| g.data().settings.clone())
        .unwrap_or_default();
    let lang = target_lang.unwrap_or_else(|| "pt-BR".to_string());
    manga_ocr::set_ocr_engine(&settings.ocr_engine);
    manga_ocr::translate_manga_page(
        &state.http,
        &state.store,
        &state.data_dir,
        &manga_title,
        &image_url,
        &referer,
        &lang,
        &settings.translator_provider,
        settings.translator_api_key.as_deref(),
        settings.translator_endpoint.as_deref(),
        settings.translator_model.as_deref(),
        prev_image_url.as_deref(),
        next_image_url.as_deref(),
    )
    .await
}

// =============================================================================
// UNIFIED FAVORITES, CUSTOM LISTS, WATCH/READ TRACKER, MIHON & CLOUD SYNC
// =============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStateSnapshot {
    pub custom_lists: Vec<CustomList>,
    pub settings: LibrarySettings,
    pub stats: LibraryStatsSummary,
    pub cloud_accounts: Vec<CloudAccountConfig>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRestoreResult {
    pub added: usize,
    pub updated: usize,
    pub stats: LibraryStatsSummary,
}

fn sanitize_cloud_accounts_for_ui(accounts: &[CloudAccountConfig]) -> Vec<CloudAccountConfig> {
    accounts
        .iter()
        .cloned()
        .map(|mut a| {
            if a.client_secret.as_ref().is_some_and(|s| !s.is_empty()) {
                a.client_secret = Some("••••".to_string());
            }
            if a.access_token.as_ref().is_some_and(|t| !t.is_empty()) {
                a.access_token = Some("••••".to_string());
            }
            if a.refresh_token.as_ref().is_some_and(|t| !t.is_empty()) {
                a.refresh_token = Some("••••".to_string());
            }
            if a.password.as_ref().is_some_and(|p| !p.is_empty()) {
                a.password = Some("••••".to_string());
            }
            a
        })
        .collect()
}

fn sanitize_settings_for_ui(mut s: LibrarySettings) -> LibrarySettings {
    if s.translator_api_key.as_ref().is_some_and(|k| !k.is_empty()) {
        s.translator_api_key = Some("••••".to_string());
    }
    s
}

#[tauri::command]
pub async fn library_get_state(state: State<'_, AppState>) -> AppResult<LibraryStateSnapshot> {
    let guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    let data = guard.data();
    Ok(LibraryStateSnapshot {
        custom_lists: data.custom_lists.clone(),
        settings: sanitize_settings_for_ui(data.settings.clone()),
        stats: guard.stats(),
        cloud_accounts: sanitize_cloud_accounts_for_ui(&data.cloud_accounts),
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn library_query_entries(
    state: State<'_, AppState>,
    media_kind: Option<String>,
    list_id: Option<String>,
    favorites_only: Option<bool>,
    watch_status: Option<String>,
    search: Option<String>,
    sort_by: Option<String>,
    sort_dir: Option<String>,
    page: Option<u32>,
    per_page: Option<usize>,
) -> AppResult<LibraryPageResponse> {
    let first = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        guard.query_entries(
            media_kind.as_deref(),
            list_id.as_deref(),
            favorites_only.unwrap_or(false),
            watch_status.as_deref(),
            search.as_deref(),
            sort_by.as_deref(),
            sort_dir.as_deref(),
            page.unwrap_or(1),
            per_page.unwrap_or(36),
        )
    };

    // Universal Cross-Alias Fallback: if searching saved titles yields few results, resolve
    // official synonyms (AniList + MangaUpdates + MangaDex) so alternate names STILL match!
    if first.total_matched < 3
        && let Some(q) = search.as_deref().map(str::trim).filter(|s| s.len() >= 3)
    {
        let resolved_aliases = manga_api::resolve_title_aliases(&state.http, q).await;
        if !resolved_aliases.is_empty() {
            let guard = state
                .library
                .lock()
                .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
            return Ok(guard.query_entries_with_aliases(
                media_kind.as_deref(),
                list_id.as_deref(),
                favorites_only.unwrap_or(false),
                watch_status.as_deref(),
                search.as_deref(),
                &resolved_aliases,
                sort_by.as_deref(),
                sort_dir.as_deref(),
                page.unwrap_or(1),
                per_page.unwrap_or(36),
            ));
        }
    }

    Ok(first)
}

#[tauri::command]
pub async fn library_list_all_manga(
    state: State<'_, AppState>,
) -> AppResult<Vec<LibraryEntry>> {
    let guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    Ok(guard.list_all_manga_entries())
}

#[tauri::command]
pub async fn library_find_manga_entry(
    state: State<'_, AppState>,
    title: String,
    title_alt: Option<String>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    source_url: Option<String>,
    aliases: Option<Vec<String>>,
) -> AppResult<Option<LibraryEntry>> {
    let guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    Ok(guard.find_matching_manga_entry(
        &title,
        title_alt.as_deref(),
        anilist_id,
        mal_id,
        source_url.as_deref(),
        aliases.as_deref().unwrap_or(&[]),
    ))
}

#[tauri::command]
pub async fn library_get_entry(
    state: State<'_, AppState>,
    entry_key: String,
) -> AppResult<Option<LibraryEntry>> {
    let guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    Ok(guard.get_entry(&entry_key))
}

#[tauri::command]
pub async fn library_upsert_entry(
    state: State<'_, AppState>,
    input: UpsertEntryInput,
) -> AppResult<LibraryEntry> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.upsert_entry(input)
}

#[tauri::command]
pub async fn library_remove_entry(
    state: State<'_, AppState>,
    entry_key: String,
) -> AppResult<()> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.remove_entry(&entry_key)
}

#[tauri::command]
pub async fn library_toggle_unit(
    state: State<'_, AppState>,
    input: UpsertEntryInput,
    unit_id: String,
    unit_number: Option<f32>,
    unit_label: Option<String>,
    completed: bool,
) -> AppResult<LibraryEntry> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.toggle_unit_completed(input, &unit_id, unit_number, unit_label.as_deref(), completed)
}

#[tauri::command]
pub async fn library_mark_units_batch(
    state: State<'_, AppState>,
    input: UpsertEntryInput,
    unit_ids: Vec<String>,
    mark_completed: bool,
    mark_status_completed: Option<bool>,
) -> AppResult<LibraryEntry> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.mark_units_batch(
        input,
        unit_ids,
        mark_completed,
        mark_status_completed.unwrap_or(false),
    )
}

#[tauri::command]
pub async fn library_create_list(
    state: State<'_, AppState>,
    name: String,
    color: Option<String>,
) -> AppResult<CustomList> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.create_custom_list(&name, color.as_deref())
}

#[tauri::command]
pub async fn library_delete_list(state: State<'_, AppState>, list_id: String) -> AppResult<()> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    guard.delete_custom_list(&list_id)
}

#[tauri::command]
pub async fn library_update_settings(
    state: State<'_, AppState>,
    mut settings: LibrarySettings,
) -> AppResult<LibrarySettings> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    if settings.translator_api_key.as_deref() == Some("••••") {
        settings.translator_api_key = guard.data().settings.translator_api_key.clone();
    }
    let saved = guard.update_settings(settings)?;
    Ok(sanitize_settings_for_ui(saved))
}

#[tauri::command]
pub async fn library_import_mihon_backup(
    state: State<'_, AppState>,
    file_path: String,
    only_favorites: Option<bool>,
) -> AppResult<MihonImportReport> {
    let path = PathBuf::from(file_path.trim());
    let fav_only = only_favorites.unwrap_or(true);
    // Decode 33MB+ `.tachibk` off the async executor thread so UI stays 60fps
    let parsed = tokio::task::spawn_blocking(move || {
        crate::mihon_backup::parse_mihon_tachibk_file(&path)
    })
    .await
    .map_err(|e| AppError::Parse(e.to_string()))??;

    let report = {
        let mut guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        guard.import_mihon_summary(parsed, fav_only)?
    };

    // Automatically kick off official HD cover repair in background for ALL newly imported Mihon titles
    // whose scanlator covers are dead, migrated, or Cloudflare-blocked!
    let bg_http = state.http.clone();
    let bg_lib = Arc::clone(&state.library);
    tauri::async_runtime::spawn(async move {
        let _ = manga_api::repair_library_manga_covers(&bg_http, &bg_lib, 1500).await;
    });

    Ok(report)
}

#[tauri::command]
pub async fn library_repair_covers(
    state: State<'_, AppState>,
    max_entries: Option<usize>,
) -> AppResult<manga_api::CoverRepairReport> {
    let limit = max_entries.unwrap_or(1000).clamp(1, 2500);
    manga_api::repair_library_manga_covers(&state.http, &state.library, limit).await
}

#[tauri::command]
pub async fn library_export_backup_file(
    state: State<'_, AppState>,
    file_path: String,
) -> AppResult<u64> {
    let target = PathBuf::from(file_path.trim());
    if target.as_os_str().is_empty() {
        return Err(AppError::Validation("Caminho de destino inválido".into()));
    }
    let bytes = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        if target
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            guard.export_pretty_json_bytes()?
        } else {
            guard.export_gz_bytes()?
        }
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target, &bytes)?;
    Ok(bytes.len() as u64)
}

#[tauri::command]
pub async fn library_import_backup_file(
    state: State<'_, AppState>,
    file_path: String,
) -> AppResult<BackupRestoreResult> {
    let target = PathBuf::from(file_path.trim());
    let raw = fs::read(&target)?;
    // Auto-detect `.tachibk` Mihon backup if user picks one here too!
    if target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tachibk") || e.eq_ignore_ascii_case("proto"))
    {
        let report = {
            let parsed = crate::mihon_backup::parse_mihon_tachibk_bytes(&raw)?;
            let mut guard = state
                .library
                .lock()
                .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
            guard.import_mihon_summary(parsed, true)?
        };
        let stats = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?
            .stats();
        return Ok(BackupRestoreResult {
            added: report.imported_count,
            updated: report.updated_count,
            stats,
        });
    }

    let incoming = decode_library_bytes(&raw)?;
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    let (added, updated) = guard.merge_restored_backup(incoming)?;
    Ok(BackupRestoreResult {
        added,
        updated,
        stats: guard.stats(),
    })
}

#[tauri::command]
pub async fn cloud_list_providers() -> AppResult<Vec<CloudProviderCatalogItem>> {
    Ok(cloud_sync::list_supported_cloud_providers())
}

#[tauri::command]
pub async fn cloud_detect_local_folders() -> AppResult<Vec<DetectedLocalCloudFolder>> {
    Ok(cloud_sync::detect_local_cloud_folders())
}

#[tauri::command]
pub async fn cloud_connect_oauth_pkce(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
    client_id: String,
    client_secret: Option<String>,
    display_name: Option<String>,
) -> AppResult<CloudAccountConfig> {
    let opener_app = app.clone();
    let acc = cloud_sync::run_oauth_pkce_connect(
        &state.http,
        &provider,
        &client_id,
        client_secret.as_deref(),
        display_name.as_deref(),
        move |url| {
            opener_app
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| AppError::Opener(e.to_string()))
        },
    )
    .await?;

    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    let _ = guard.upsert_cloud_account(acc.clone())?;
    Ok(sanitize_cloud_accounts_for_ui(&[acc])
        .into_iter()
        .next()
        .unwrap())
}

#[tauri::command]
pub async fn cloud_save_account(
    state: State<'_, AppState>,
    mut account: CloudAccountConfig,
) -> AppResult<Vec<CloudAccountConfig>> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    if let Some(prev) = guard
        .data()
        .cloud_accounts
        .iter()
        .find(|a| a.id == account.id)
        .cloned()
    {
        if account.client_secret.as_deref() == Some("••••") {
            account.client_secret = prev.client_secret;
        }
        if account.access_token.as_deref() == Some("••••") {
            account.access_token = prev.access_token;
        }
        if account.refresh_token.as_deref() == Some("••••") {
            account.refresh_token = prev.refresh_token;
        }
        if account.password.as_deref() == Some("••••") {
            account.password = prev.password;
        }
    }
    if account.id.trim().is_empty() {
        account.id = format!(
            "{}_{}",
            account.provider,
            chrono::Utc::now().timestamp_millis()
        );
    }
    // Validate local sync folder exists or can be created
    if let Some(ref p) = account.local_sync_path
        && !p.trim().is_empty()
    {
        let _ = fs::create_dir_all(Path::new(p.trim()));
    }
    let updated = guard.upsert_cloud_account(account)?;
    Ok(sanitize_cloud_accounts_for_ui(&updated))
}

#[tauri::command]
pub async fn cloud_remove_account(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<Vec<CloudAccountConfig>> {
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    let updated = guard.remove_cloud_account(&account_id)?;
    Ok(sanitize_cloud_accounts_for_ui(&updated))
}

#[tauri::command]
pub async fn cloud_check_quota(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<CloudQuotaStatus> {
    let (mut account, est_bytes) = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        let acc = guard
            .data()
            .cloud_accounts
            .iter()
            .find(|a| a.id == account_id)
            .cloned()
            .ok_or_else(|| AppError::Validation("Conta na nuvem não encontrada".into()))?;
        let gz = guard.export_gz_bytes()?;
        (acc, gz.len() as u64)
    };

    let status = match cloud_sync::check_cloud_account_quota(&state.http, &account, est_bytes).await {
        Ok(s) => s,
        Err(first_err) => {
            if cloud_sync::refresh_google_access_token_if_possible(&state.http, &mut account)
                .await
                .is_some()
            {
                cloud_sync::check_cloud_account_quota(&state.http, &account, est_bytes).await?
            } else {
                return Err(first_err);
            }
        }
    };

    if let Ok(mut guard) = state.library.lock() {
        if let Some(acc) = guard
            .data_mut()
            .cloud_accounts
            .iter_mut()
            .find(|a| a.id == account_id)
        {
            if account.access_token.is_some() {
                acc.access_token = account.access_token.clone();
            }
            acc.last_used_bytes = Some(status.used_bytes);
            acc.last_total_bytes = Some(status.total_bytes);
            acc.last_free_bytes = Some(status.free_bytes);
            if status.account_email.is_some() {
                acc.account_email = status.account_email.clone();
            }
        }
        let _ = guard.persist();
    }

    Ok(status)
}

#[tauri::command]
pub async fn cloud_sync_upload(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<CloudSyncResult> {
    let (mut account, payload_gz) = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        let acc = guard
            .data()
            .cloud_accounts
            .iter()
            .find(|a| a.id == account_id)
            .cloned()
            .ok_or_else(|| AppError::Validation("Conta na nuvem não encontrada".into()))?;
        let gz = guard.export_gz_bytes()?;
        (acc, gz)
    };

    let res = match cloud_sync::upload_backup_to_cloud(&state.http, &account, &payload_gz).await {
        Ok(r) => r,
        Err(first_err) => {
            if cloud_sync::refresh_google_access_token_if_possible(&state.http, &mut account)
                .await
                .is_some()
            {
                cloud_sync::upload_backup_to_cloud(&state.http, &account, &payload_gz).await?
            } else {
                return Err(first_err);
            }
        }
    };

    if let Ok(mut guard) = state.library.lock() {
        if let Some(acc) = guard
            .data_mut()
            .cloud_accounts
            .iter_mut()
            .find(|a| a.id == account_id)
        {
            if account.access_token.is_some() {
                acc.access_token = account.access_token.clone();
            }
            acc.last_synced_at = Some(res.synced_at.clone());
            if let Some(free_after) = res.free_bytes_after {
                acc.last_free_bytes = Some(free_after);
            }
        }
        let _ = guard.persist();
    }

    Ok(res)
}

#[tauri::command]
pub async fn cloud_sync_all_accounts(
    state: State<'_, AppState>,
) -> AppResult<Vec<CloudSyncResult>> {
    let (accounts, payload_gz) = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        if guard.data().cloud_accounts.is_empty() {
            return Ok(Vec::new());
        }
        let gz = guard.export_gz_bytes()?;
        (guard.data().cloud_accounts.clone(), gz)
    };

    let mut synced = Vec::new();
    for mut acc in accounts {
        let upload_res = match cloud_sync::upload_backup_to_cloud(&state.http, &acc, &payload_gz).await {
            Ok(r) => Ok(r),
            Err(e) => {
                if cloud_sync::refresh_google_access_token_if_possible(&state.http, &mut acc)
                    .await
                    .is_some()
                {
                    cloud_sync::upload_backup_to_cloud(&state.http, &acc, &payload_gz).await
                } else {
                    Err(e)
                }
            }
        };
        if let Ok(res) = upload_res {
            if let Ok(mut guard) = state.library.lock() {
                if let Some(a) = guard
                    .data_mut()
                    .cloud_accounts
                    .iter_mut()
                    .find(|x| x.id == acc.id)
                {
                    if acc.access_token.is_some() {
                        a.access_token = acc.access_token.clone();
                    }
                    a.last_synced_at = Some(res.synced_at.clone());
                    if let Some(free_after) = res.free_bytes_after {
                        a.last_free_bytes = Some(free_after);
                    }
                }
                let _ = guard.persist();
            }
            synced.push(res);
        }
    }
    Ok(synced)
}

#[tauri::command]
pub async fn cloud_sync_restore(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<BackupRestoreResult> {
    let mut account = {
        let guard = state
            .library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        guard
            .data()
            .cloud_accounts
            .iter()
            .find(|a| a.id == account_id)
            .cloned()
            .ok_or_else(|| AppError::Validation("Conta na nuvem não encontrada".into()))?
    };

    let incoming = match cloud_sync::download_backup_from_cloud(&state.http, &account).await {
        Ok(d) => d,
        Err(first_err) => {
            if cloud_sync::refresh_google_access_token_if_possible(&state.http, &mut account)
                .await
                .is_some()
            {
                cloud_sync::download_backup_from_cloud(&state.http, &account).await?
            } else {
                return Err(first_err);
            }
        }
    };
    let mut guard = state
        .library
        .lock()
        .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
    if let Some(a) = guard
        .data_mut()
        .cloud_accounts
        .iter_mut()
        .find(|x| x.id == account_id)
        && account.access_token.is_some()
    {
        a.access_token = account.access_token.clone();
    }
    let (added, updated) = guard.merge_restored_backup(incoming)?;
    Ok(BackupRestoreResult {
        added,
        updated,
        stats: guard.stats(),
    })
}

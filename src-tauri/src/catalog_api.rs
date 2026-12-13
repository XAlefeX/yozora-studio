use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::AppHandle;

use crate::bypasser::ShortlinkResolver;
use crate::episode_matcher::{
    compute_missing_episodes, extract_expected_season, scan_downloaded_episodes_in_dir,
    score_video_quality_preference,
};
use crate::error::AppResult;
use crate::library_scanner::make_rule_key;
use crate::mal::normalize_search_text;
use crate::models::{AnimeDetail, EpisodeGroup};
use crate::nekobt;
use crate::nyaa::{self, ExternalTorrentItem};
use crate::scraper;
use crate::seasons::{
    current_season_and_year, next_season_and_year, season_to_pt, status_to_pt,
    unix_to_brt_weekday_and_time,
};
use crate::store::CatalogStore;
use crate::torrent_engine::TorrentEngine;
use crate::translator;

const ANIME_HUB_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const ANIME_CATALOG_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
type AnimeHubCacheMap = Mutex<HashMap<String, (Instant, UnifiedAnimeHub)>>;
type AnimeCatalogCacheMap = Mutex<HashMap<String, (Instant, UnifiedCatalogResponse)>>;

struct AniListRateState {
    remaining: u32,
    retry_until: Option<Instant>,
}

fn anilist_rate_state() -> &'static Mutex<AniListRateState> {
    static STATE: OnceLock<Mutex<AniListRateState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(AniListRateState {
            remaining: 30,
            retry_until: None,
        })
    })
}

/// Returns `true` when AniList has comfortable rate-limit headroom for background prefetching.
pub fn anilist_quota_comfortable() -> bool {
    let Ok(guard) = anilist_rate_state().lock() else {
        return false;
    };
    if let Some(until) = guard.retry_until
        && Instant::now() < until
    {
        return false;
    }
    guard.remaining > 10
}

/// Rate-limit-aware AniList GraphQL POST helper.
/// Tracks `X-RateLimit-Remaining` and `Retry-After`, retries once on short backoff,
/// and returns `None` immediately if AniList is in cooldown so Jikan/MyAnimeList fallback runs cleanly!
pub async fn anilist_graphql_post(
    client: &Client,
    payload: &serde_json::Value,
) -> Option<serde_json::Value> {
    for attempt in 0..2 {
        let wait_opt = anilist_rate_state().lock().ok().and_then(|g| {
            let until = g.retry_until?;
            let now = Instant::now();
            (until > now).then(|| until.duration_since(now))
        });

        if let Some(wait) = wait_opt {
            if wait <= Duration::from_millis(2200) && attempt == 0 {
                tokio::time::sleep(wait).await;
            } else {
                return None;
            }
        }

        let resp = match client
            .post("https://graphql.anilist.co")
            .json(payload)
            .timeout(Duration::from_secs(9))
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => {
                if attempt == 0 {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    continue;
                }
                return None;
            }
        };

        let status = resp.status();
        let rem_hdr = resp
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok());
        let retry_secs = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());

        if let Ok(mut guard) = anilist_rate_state().lock() {
            if let Some(rem) = rem_hdr {
                guard.remaining = rem;
            }
            if status.as_u16() == 429 {
                let cooldown = retry_secs.unwrap_or(15).clamp(2, 60);
                guard.remaining = 0;
                guard.retry_until = Some(Instant::now() + Duration::from_secs(cooldown));
            } else if status.is_success() {
                guard.retry_until = None;
            }
        }

        if status.as_u16() == 429 {
            if attempt == 0 && retry_secs.unwrap_or(15) <= 2 {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                continue;
            }
            return None;
        }

        if !status.is_success() {
            if attempt == 0 && status.is_server_error() {
                tokio::time::sleep(Duration::from_millis(450)).await;
                continue;
            }
            return None;
        }

        if let Ok(val) = resp.json::<serde_json::Value>().await
            && val.get("data").is_some_and(|d| !d.is_null())
        {
            return Some(val);
        }
        return None;
    }
    None
}

fn anime_catalog_cache() -> &'static AnimeCatalogCacheMap {
    static CACHE: OnceLock<AnimeCatalogCacheMap> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn anime_hub_cache() -> &'static AnimeHubCacheMap {
    static CACHE: OnceLock<AnimeHubCacheMap> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn anime_hub_cache_key(
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: &str,
    lang: &str,
) -> String {
    if let Some(id) = anilist_id.filter(|&v| v > 0) {
        format!("al:{id}:{lang}")
    } else if let Some(mid) = mal_id.filter(|&v| v > 0) {
        format!("mal:{mid}:{lang}")
    } else {
        format!("q:{}:{lang}", normalize_search_text(title_query))
    }
}

pub fn is_anime_hub_cached(
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: &str,
    lang: &str,
) -> bool {
    let key = anime_hub_cache_key(anilist_id, mal_id, title_query, lang);
    anime_hub_cache()
        .lock()
        .ok()
        .and_then(|g| g.get(&key).map(|(ts, _)| ts.elapsed() < ANIME_HUB_CACHE_TTL))
        .unwrap_or(false)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogMediaItem {
    pub anilist_id: u64,
    pub mal_id: Option<u64>,
    pub mal_url: Option<String>,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub display_title: String,
    pub cover_url: String,
    pub banner_url: Option<String>,
    pub synopsis: Option<String>,
    pub score: Option<String>,
    pub popularity: Option<u64>,
    pub status_pt: String,
    pub raw_status: String,
    pub format_pt: String,
    pub season_label_pt: Option<String>,
    pub season: Option<String>,
    pub season_year: Option<i32>,
    pub total_episodes: Option<u32>,
    pub next_episode: Option<u32>,
    pub next_airing_at: Option<i64>,
    pub weekday_pt: Option<String>,
    pub airing_time_brt: Option<String>,
    pub studio: Option<String>,
    pub genres_pt: Vec<String>,
    pub trailer_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedCatalogResponse {
    pub feed: String,
    pub title_pt: String,
    pub subtitle_pt: String,
    pub hero_items: Vec<CatalogMediaItem>,
    pub items: Vec<CatalogMediaItem>,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterCard {
    pub id: u64,
    pub name: String,
    pub role_pt: String,
    pub image_url: String,
    pub voice_actor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedAnimeCard {
    pub relation_pt: String,
    pub media: CatalogMediaItem,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedAnimeHub {
    pub media: CatalogMediaItem,
    pub mal_score: Option<String>,
    pub mal_rank: Option<u32>,
    pub source_pt: Option<String>,
    pub duration_minutes: Option<u32>,
    pub synonyms: Vec<String>,
    pub synopsis_pt_or_en: String,
    pub synopsis_pt: String,
    pub synopsis_en: String,
    pub synopsis_is_pt: bool,
    pub characters: Vec<CharacterCard>,
    pub relations: Vec<RelatedAnimeCard>,
    pub recommendations: Vec<CatalogMediaItem>,
    pub darkmahou_slug: Option<String>,
    pub darkmahou_url: Option<String>,
    pub darkmahou_episodes: Vec<EpisodeGroup>,
    pub nyaa_torrents: Vec<ExternalTorrentItem>,
    pub pt_br_torrent_count: usize,
    pub local_folder_path: String,
    pub downloaded_episodes: Vec<u32>,
    pub missing_episodes: Vec<u32>,
    pub auto_sync_enabled: bool,
    /// true = só o núcleo (AniList + pasta); torrents, nota MAL, DarkMahou e
    /// sinopse PT chegam depois pelo evento `anime-hub-sources`.
    #[serde(default)]
    pub sources_pending: bool,
}

pub fn genre_to_pt(genre: &str) -> String {
    match genre {
        "Action" => "Ação".to_string(),
        "Adventure" => "Aventura".to_string(),
        "Comedy" => "Comédia".to_string(),
        "Drama" => "Drama".to_string(),
        "Ecchi" => "Ecchi".to_string(),
        "Fantasy" => "Fantasia".to_string(),
        "Horror" => "Terror".to_string(),
        "Mahou Shoujo" => "Garotas Mágicas".to_string(),
        "Mecha" => "Mecha".to_string(),
        "Music" => "Música".to_string(),
        "Mystery" => "Mistério".to_string(),
        "Psychological" => "Psicológico".to_string(),
        "Romance" => "Romance".to_string(),
        "Sci-Fi" => "Ficção Científica".to_string(),
        "Slice of Life" => "Cotidiano".to_string(),
        "Sports" => "Esportes".to_string(),
        "Supernatural" => "Sobrenatural".to_string(),
        "Thriller" => "Suspense".to_string(),
        other => other.to_string(),
    }
}

pub fn format_to_pt(raw: Option<&str>) -> String {
    match raw.unwrap_or("TV") {
        "TV" => "Série TV".to_string(),
        "TV_SHORT" => "TV Curta".to_string(),
        "MOVIE" => "Filme".to_string(),
        "SPECIAL" => "Especial".to_string(),
        "OVA" => "OVA".to_string(),
        "ONA" => "ONA".to_string(),
        "MUSIC" => "Clipe".to_string(),
        other => other.to_string(),
    }
}

pub fn source_to_pt(raw: Option<&str>) -> Option<String> {
    let s = raw?;
    let label = match s {
        "ORIGINAL" => "Obra Original",
        "MANGA" => "Mangá",
        "LIGHT_NOVEL" => "Light Novel",
        "VISUAL_NOVEL" => "Visual Novel",
        "VIDEO_GAME" => "Jogo",
        "WEB_NOVEL" => "Web Novel",
        "NOVEL" => "Novel",
        "MANHWA" | "COMIC" => "Manhwa / HQ",
        _ => return None,
    };
    Some(label.to_string())
}

pub fn relation_to_pt(raw: &str) -> Option<&'static str> {
    match raw {
        "PREQUEL" => Some("Temporada Anterior"),
        "SEQUEL" => Some("Continuação"),
        "PARENT" => Some("Série Principal"),
        "SIDE_STORY" => Some("História Paralela"),
        "SPIN_OFF" => Some("Spin-off"),
        "ALTERNATIVE" => Some("Versão Alternativa"),
        "SUMMARY" => Some("Resumo"),
        _ => None,
    }
}

pub fn clean_description(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let cleaned = out
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–");

    // Strip trailing "(Source: ...)" boilerplate from AniList/MAL descriptions
    let without_source = match cleaned.rfind("(Source:") {
        Some(idx) if idx > 5 => &cleaned[..idx],
        _ => &cleaned,
    };
    let without_written = match without_source.rfind("[Written by MAL") {
        Some(idx) if idx > 5 => &without_source[..idx],
        _ => without_source,
    };

    without_written
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Maps well-known Portuguese anime search queries to canonical Romaji/English so AniList/MAL finds them instantly.
pub fn expand_pt_query_alias(raw: &str) -> String {
    let norm = normalize_search_text(raw);
    match norm.as_str() {
        "sete pecados capitais" | "os sete pecados capitais" => "Nanatsu no Taizai".to_string(),
        "ataque dos titas" => "Shingeki no Kyojin".to_string(),
        "cavaleiros do zodiaco" | "os cavaleiros do zodiaco" => "Saint Seiya".to_string(),
        "meu heroi" | "minha academia de herois" => "Boku no Hero Academia".to_string(),
        "cacador x cacador" => "Hunter x Hunter".to_string(),
        "demonio motosserra" | "homem serra" => "Chainsaw Man".to_string(),
        "guardioes da noite" => "Kimetsu no Yaiba".to_string(),
        "diario de uma apotecaria" => "Kusuriya no Hitorigoto".to_string(),
        _ => raw.trim().to_string(),
    }
}

#[derive(Debug, Deserialize)]
struct GqlCatalogRoot {
    data: Option<GqlCatalogData>,
}

#[derive(Debug, Deserialize)]
struct GqlCatalogData {
    #[serde(rename = "Page")]
    page: Option<GqlCatalogPage>,
}

#[derive(Debug, Deserialize)]
struct GqlCatalogPage {
    #[serde(rename = "pageInfo")]
    page_info: Option<GqlPageInfo>,
    #[serde(default)]
    media: Vec<GqlMediaNode>,
}

#[derive(Debug, Deserialize)]
struct GqlPageInfo {
    #[serde(rename = "hasNextPage")]
    has_next_page: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct GqlHubRoot {
    data: Option<GqlHubData>,
}

#[derive(Debug, Deserialize)]
struct GqlHubData {
    #[serde(rename = "Media")]
    media: Option<GqlHubMedia>,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlMediaNode {
    id: u64,
    #[serde(rename = "idMal")]
    id_mal: Option<u64>,
    status: Option<String>,
    format: Option<String>,
    season: Option<String>,
    #[serde(rename = "seasonYear")]
    season_year: Option<i32>,
    episodes: Option<u32>,
    #[serde(rename = "averageScore")]
    average_score: Option<u32>,
    popularity: Option<u64>,
    #[serde(rename = "bannerImage")]
    banner_image: Option<String>,
    description: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    title: GqlTitle,
    #[serde(rename = "coverImage")]
    cover_image: Option<GqlCover>,
    #[serde(rename = "nextAiringEpisode")]
    next_airing_episode: Option<GqlNextAiring>,
    studios: Option<GqlStudios>,
    trailer: Option<GqlTrailer>,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlCover {
    #[serde(rename = "extraLarge")]
    extra_large: Option<String>,
    large: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlNextAiring {
    #[serde(rename = "airingAt")]
    airing_at: i64,
    episode: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlStudios {
    #[serde(default)]
    nodes: Vec<GqlStudioNode>,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlStudioNode {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GqlTrailer {
    id: Option<String>,
    site: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlHubMedia {
    #[serde(flatten)]
    base: GqlMediaNode,
    source: Option<String>,
    duration: Option<u32>,
    #[serde(default)]
    synonyms: Vec<String>,
    characters: Option<GqlCharacterConn>,
    relations: Option<GqlRelationConn>,
    recommendations: Option<GqlRecConn>,
}

#[derive(Debug, Deserialize)]
struct GqlCharacterConn {
    #[serde(default)]
    edges: Vec<GqlCharacterEdge>,
}

#[derive(Debug, Deserialize)]
struct GqlCharacterEdge {
    role: Option<String>,
    node: Option<GqlCharacterNode>,
    #[serde(rename = "voiceActors", default)]
    voice_actors: Vec<GqlVoiceActor>,
}

#[derive(Debug, Deserialize)]
struct GqlCharacterNode {
    id: u64,
    name: Option<GqlPersonName>,
    image: Option<GqlPersonImage>,
}

#[derive(Debug, Deserialize)]
struct GqlVoiceActor {
    name: Option<GqlPersonName>,
}

#[derive(Debug, Deserialize)]
struct GqlPersonName {
    full: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlPersonImage {
    large: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlRelationConn {
    #[serde(default)]
    edges: Vec<GqlRelationEdge>,
}

#[derive(Debug, Deserialize)]
struct GqlRelationEdge {
    #[serde(rename = "relationType")]
    relation_type: Option<String>,
    node: Option<GqlRelationNode>,
}

#[derive(Debug, Deserialize)]
struct GqlRelationNode {
    #[serde(rename = "type")]
    media_type: Option<String>,
    #[serde(flatten)]
    media: GqlMediaNode,
}

#[derive(Debug, Deserialize)]
struct GqlRecConn {
    #[serde(default)]
    nodes: Vec<GqlRecNode>,
}

#[derive(Debug, Deserialize)]
struct GqlRecNode {
    #[serde(rename = "mediaRecommendation")]
    media_recommendation: Option<GqlMediaNode>,
}

fn map_media_node(m: GqlMediaNode) -> Option<CatalogMediaItem> {
    let romaji = m
        .title
        .romaji
        .clone()
        .or_else(|| m.title.english.clone())
        .or_else(|| m.title.native.clone())?;

    let cover_url = m
        .cover_image
        .as_ref()
        .and_then(|c| c.extra_large.clone().or_else(|| c.large.clone()))
        .unwrap_or_default();
    if cover_url.is_empty() {
        return None;
    }

    let raw_status = m.status.unwrap_or_else(|| "UNKNOWN".to_string());
    let status_pt = status_to_pt(&raw_status).to_string();
    let format_pt = format_to_pt(m.format.as_deref());

    let season_label_pt = match (&m.season, m.season_year) {
        (Some(s), Some(y)) => Some(format!("{} {y}", season_to_pt(s))),
        (None, Some(y)) => Some(y.to_string()),
        _ => None,
    };

    let score = m
        .average_score
        .filter(|&s| s > 0)
        .map(|s| format!("{:.1}", f64::from(s) / 10.0));

    let (next_episode, next_airing_at, weekday_pt, airing_time_brt) = match m.next_airing_episode {
        Some(na) => {
            let (wd, tm) = unix_to_brt_weekday_and_time(na.airing_at)
                .map(|(w, t, _)| (Some(w), Some(t)))
                .unwrap_or((None, None));
            (Some(na.episode), Some(na.airing_at), wd, tm)
        }
        None => (None, None, None, None),
    };

    let studio = m
        .studios
        .and_then(|s| s.nodes.into_iter().next().map(|n| n.name));

    let synopsis = m
        .description
        .map(|d| clean_description(&d))
        .filter(|s| !s.is_empty());

    let trailer_url = m.trailer.and_then(|t| {
        let site = t.site?.to_ascii_lowercase();
        let id = t.id?;
        if site == "youtube" && !id.trim().is_empty() {
            Some(format!("https://www.youtube.com/watch?v={}", id.trim()))
        } else {
            None
        }
    });

    let genres_pt = m.genres.iter().map(|g| genre_to_pt(g)).collect();

    let display_title = romaji.clone();

    Some(CatalogMediaItem {
        anilist_id: m.id,
        mal_id: m.id_mal,
        mal_url: m
            .id_mal
            .map(|id| format!("https://myanimelist.net/anime/{id}")),
        title_romaji: romaji,
        title_english: m.title.english,
        title_native: m.title.native,
        display_title,
        cover_url,
        banner_url: m.banner_image.filter(|b| !b.trim().is_empty()),
        synopsis,
        score,
        popularity: m.popularity,
        status_pt,
        raw_status,
        format_pt,
        season_label_pt,
        season: m.season,
        season_year: m.season_year,
        total_episodes: m.episodes,
        next_episode,
        next_airing_at,
        weekday_pt,
        airing_time_brt,
        studio,
        genres_pt,
        trailer_url,
    })
}

const UNIFIED_CATALOG_GQL: &str = r#"
query (
  $page: Int,
  $perPage: Int,
  $search: String,
  $season: MediaSeason,
  $seasonYear: Int,
  $status: MediaStatus,
  $genre: String,
  $sort: [MediaSort]
) {
  Page(page: $page, perPage: $perPage) {
    pageInfo {
      hasNextPage
    }
    media(
      type: ANIME,
      isAdult: false,
      search: $search,
      season: $season,
      seasonYear: $seasonYear,
      status: $status,
      genre: $genre,
      sort: $sort
    ) {
      id
      idMal
      status
      format
      season
      seasonYear
      episodes
      averageScore
      popularity
      bannerImage
      description(asHtml: false)
      genres
      title { romaji english native }
      coverImage { extraLarge large }
      nextAiringEpisode { airingAt episode }
      studios(isMain: true) { nodes { name } }
      trailer { id site }
    }
  }
}
"#;

const RECENT_AIRED_EPS_QUERY: &str = r#"
query ($page: Int, $perPage: Int) {
  Page(page: $page, perPage: $perPage) {
    pageInfo {
      hasNextPage
    }
    airingSchedules(notYetAired: false, sort: TIME_DESC) {
      episode
      airingAt
      media {
        id
        idMal
        status
        format
        season
        seasonYear
        episodes
        averageScore
        popularity
        bannerImage
        description(asHtml: false)
        genres
        isAdult
        title { romaji english native }
        coverImage { extraLarge large }
        nextAiringEpisode { airingAt episode }
        studios(isMain: true) { nodes { name } }
        trailer { id site }
      }
    }
  }
}
"#;

async fn fetch_recent_aired_anime_episodes(
    client: &Client,
    page: u32,
    genre_filter: Option<&str>,
    is_en: bool,
) -> Option<UnifiedCatalogResponse> {
    let payload = serde_json::json!({
        "query": RECENT_AIRED_EPS_QUERY,
        "variables": {
            "page": page.max(1),
            "perPage": 40
        }
    });
    let val = anilist_graphql_post(client, &payload).await?;
    let page_obj = val.get("data")?.get("Page")?;
    let has_next_page = page_obj
        .pointer("/pageInfo/hasNextPage")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let schedules = page_obj.get("airingSchedules")?.as_array()?;

    let now_brt = chrono::Utc::now() - chrono::Duration::hours(3);
    let today_date = now_brt.date_naive();

    let mut seen_ids = HashSet::new();
    let mut items = Vec::new();
    for sched in schedules {
        let Some(media_val) = sched.get("media") else {
            continue;
        };
        if media_val
            .get("isAdult")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let Ok(raw_node) = serde_json::from_value::<GqlMediaNode>(media_val.clone()) else {
            continue;
        };
        if let Some(g) = genre_filter
            && !raw_node.genres.iter().any(|x| x.eq_ignore_ascii_case(g))
        {
            continue;
        }
        let Some(mut item) = map_media_node(raw_node) else {
            continue;
        };
        if !seen_ids.insert(item.anilist_id) {
            continue;
        }
        let aired_ep = sched
            .get("episode")
            .and_then(|v| v.as_u64())
            .map(|e| e as u32);
        let airing_at = sched.get("airingAt").and_then(|v| v.as_i64());
        if let Some(ep) = aired_ep {
            item.next_episode = Some(ep);
        }
        if let Some(ts) = airing_at
            && let Some(dt_utc) = chrono::DateTime::from_timestamp(ts, 0)
        {
            let dt_brt = dt_utc - chrono::Duration::hours(3);
            let diff_days = (today_date - dt_brt.date_naive()).num_days();
            let day_tag = if diff_days == 0 {
                if is_en { "Today".to_string() } else { "Hoje".to_string() }
            } else if diff_days == 1 {
                if is_en { "Yesterday".to_string() } else { "Ontem".to_string() }
            } else {
                dt_brt.format("%d/%m").to_string()
            };
            item.weekday_pt = Some(day_tag);
            item.airing_time_brt = Some(dt_brt.format("%H:%M BRT").to_string());
        }
        items.push(item);
    }

    let hero_items = if page <= 1 {
        items
            .iter()
            .filter(|i| i.banner_url.is_some())
            .take(6)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    Some(UnifiedCatalogResponse {
        feed: "recent_episodes".to_string(),
        title_pt: if is_en {
            format!("Recently Aired Episodes · Page {}", page.max(1))
        } else {
            format!("Episódios Lançados Recentemente · Página {}", page.max(1))
        },
        subtitle_pt: if is_en {
            "Chronological episodes aired today & previous days — browse pages for earlier days"
                .to_string()
        } else {
            "Episódios que acabaram de sair hoje em ordem para trás — navegue pelas páginas para dias anteriores"
                .to_string()
        },
        hero_items,
        items,
        has_next_page,
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_unified_catalog(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    feed: &str,
    search: Option<&str>,
    genre: Option<&str>,
    custom_season: Option<&str>,
    custom_year: Option<i32>,
    page: u32,
    lang: &str,
) -> AppResult<UnifiedCatalogResponse> {
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let (cur_s, cur_y) = current_season_and_year();
    let trimmed_search = search
        .map(str::trim)
        .filter(|s| s.len() >= 2)
        .map(expand_pt_query_alias);
    let trimmed_genre = genre
        .map(str::trim)
        .filter(|g| !g.is_empty() && *g != "Todos");

    let catalog_cache_key = format!(
        "{}|{}|{}|{}|{}|{}|{}",
        feed,
        trimmed_search.as_deref().unwrap_or(""),
        trimmed_genre.unwrap_or(""),
        custom_season.unwrap_or(""),
        custom_year.unwrap_or(0),
        page.max(1),
        lang
    );
    if let Ok(guard) = anime_catalog_cache().lock()
        && let Some((ts, cached)) = guard.get(&catalog_cache_key)
        && ts.elapsed() < ANIME_CATALOG_CACHE_TTL
        && !cached.items.is_empty()
    {
        return Ok(cached.clone());
    }

    if trimmed_search.is_none()
        && feed == "recent_episodes"
        && let Some(resp) =
            fetch_recent_aired_anime_episodes(client, page.max(1), trimmed_genre, is_en).await
    {
        if !resp.items.is_empty()
            && let Ok(mut guard) = anime_catalog_cache().lock()
        {
            if guard.len() > 64 {
                guard.clear();
            }
            guard.insert(catalog_cache_key, (Instant::now(), resp.clone()));
        }
        return Ok(resp);
    }

    let mut vars = serde_json::json!({
        "page": page.max(1),
        "perPage": 36,
    });

    let (title_pt, subtitle_pt) = if let Some(ref q) = trimmed_search {
        vars["search"] = serde_json::Value::String(q.clone());
        vars["sort"] = serde_json::json!(["SEARCH_MATCH", "POPULARITY_DESC"]);
        if is_en {
            (
                format!("Results for “{q}”"),
                "Live synced with AniList & MyAnimeList".to_string(),
            )
        } else {
            (
                format!("Resultados para “{q}”"),
                "Sincronizado em tempo real com AniList & MyAnimeList".to_string(),
            )
        }
    } else {
        match feed {
            "season_current" => {
                vars["season"] = serde_json::Value::String(cur_s.to_string());
                vars["seasonYear"] = serde_json::json!(cur_y);
                vars["sort"] = serde_json::json!(["POPULARITY_DESC", "SCORE_DESC"]);
                if is_en {
                    (
                        format!("{cur_s} {cur_y} Season"),
                        "Current seasonal lineup from MyAnimeList & AniList".to_string(),
                    )
                } else {
                    (
                        format!("Temporada de {} {cur_y}", season_to_pt(cur_s)),
                        "Animes da estação atual sincronizados com MyAnimeList & AniList".to_string(),
                    )
                }
            }
            "season_upcoming" => {
                let (ns, ny) = next_season_and_year(cur_s, cur_y);
                vars["season"] = serde_json::Value::String(ns.to_string());
                vars["seasonYear"] = serde_json::json!(ny);
                vars["status"] = serde_json::Value::String("NOT_YET_RELEASED".to_string());
                vars["sort"] = serde_json::json!(["POPULARITY_DESC"]);
                if is_en {
                    (
                        format!("Upcoming · {ns} {ny}"),
                        "Confirmed upcoming premieres and sequels".to_string(),
                    )
                } else {
                    (
                        format!("Próximas Estreias · {} {ny}", season_to_pt(ns)),
                        "Novas temporadas e estreias confirmadas".to_string(),
                    )
                }
            }
            "top_rated" => {
                vars["sort"] = serde_json::json!(["SCORE_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Top Rated Anime".to_string(),
                        "Highest-scored series on MyAnimeList & AniList".to_string(),
                    )
                } else {
                    (
                        "Melhores Avaliados".to_string(),
                        "As obras mais aclamadas do ranking mundial".to_string(),
                    )
                }
            }
            "popular" => {
                vars["sort"] = serde_json::json!(["POPULARITY_DESC"]);
                if is_en {
                    (
                        "Classics & Most Popular".to_string(),
                        "Most watched anime across all generations".to_string(),
                    )
                } else {
                    (
                        "Clássicos & Favoritos".to_string(),
                        "Os animes mais assistidos de todas as gerações".to_string(),
                    )
                }
            }
            "custom_season" => {
                let s = custom_season.unwrap_or(cur_s).to_uppercase();
                let y = custom_year.unwrap_or(cur_y);
                vars["season"] = serde_json::Value::String(s.clone());
                vars["seasonYear"] = serde_json::json!(y);
                vars["sort"] = serde_json::json!(["POPULARITY_DESC", "SCORE_DESC"]);
                if is_en {
                    (
                        format!("Archive · {s} {y}"),
                        "Historical catalog by season and year".to_string(),
                    )
                } else {
                    (
                        format!("Arquivo · {} {y}", season_to_pt(&s)),
                        "Catálogo histórico por temporada e ano".to_string(),
                    )
                }
            }
            _ => {
                vars["sort"] = serde_json::json!(["TRENDING_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Trending Now".to_string(),
                        "Featured anime synced live with AniList & MyAnimeList".to_string(),
                    )
                } else {
                    (
                        "Em Alta Agora".to_string(),
                        "Destaques do momento sincronizados com AniList & MyAnimeList".to_string(),
                    )
                }
            }
        }
    };

    if let Some(g) = trimmed_genre {
        vars["genre"] = serde_json::Value::String(g.to_string());
    }

    let gql_payload = serde_json::json!({
        "query": UNIFIED_CATALOG_GQL,
        "variables": vars,
    });

    let (mut has_next_page, mut items) = match anilist_graphql_post(client, &gql_payload).await {
        Some(val) => {
            let parsed: Option<GqlCatalogRoot> = serde_json::from_value(val).ok();
            match parsed.and_then(|r| r.data).and_then(|d| d.page) {
                Some(p) => (
                    p.page_info.and_then(|pi| pi.has_next_page).unwrap_or(false),
                    p.media
                        .into_iter()
                        .filter_map(map_media_node)
                        .collect::<Vec<_>>(),
                ),
                None => (false, Vec::new()),
            }
        }
        None => (false, Vec::new()),
    };

    // Automatic Kitsu API fallback whenever AniList is rate-limited (429) or hiccups!
    if items.is_empty() {
        let (fb_next, fb_items) = fetch_kitsu_catalog_fallback(
            client,
            feed,
            trimmed_search.as_deref(),
            trimmed_genre,
            custom_season,
            custom_year,
            page.max(1),
        )
        .await;
        if !fb_items.is_empty() {
            has_next_page = fb_next;
            items = fb_items;
        }
    }

    let mut hero_items: Vec<CatalogMediaItem> = items
        .iter()
        .filter(|item| item.banner_url.is_some())
        .take(8)
        .cloned()
        .collect();
    if hero_items.is_empty() && !items.is_empty() {
        hero_items = items.iter().take(6).cloned().collect();
    }

    // Contextual PT-BR translation for Hero Stage synopses when language is PT-BR!
    if !is_en && !hero_items.is_empty() {
        let raw_syns: Vec<String> = hero_items
            .iter()
            .map(|h| h.synopsis.clone().unwrap_or_default())
            .collect();
        let translated = translator::translate_many_cached(client, store, raw_syns, "pt-BR").await;
        for (h, tr) in hero_items.iter_mut().zip(translated) {
            if !tr.is_empty() {
                h.synopsis = Some(tr);
            }
        }
    }

    let response = UnifiedCatalogResponse {
        feed: feed.to_string(),
        title_pt,
        subtitle_pt,
        hero_items,
        items,
        has_next_page,
    };

    // Never cache empty responses!
    if !response.items.is_empty()
        && let Ok(mut guard) = anime_catalog_cache().lock()
    {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(catalog_cache_key, (Instant::now(), response.clone()));
    }

    Ok(response)
}

#[derive(Debug, Deserialize)]
struct KitsuListRoot {
    #[serde(default)]
    data: Vec<KitsuItem>,
    links: Option<KitsuLinks>,
}

#[derive(Debug, Deserialize)]
struct KitsuLinks {
    next: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KitsuItem {
    id: String,
    attributes: KitsuAttrs,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KitsuAttrs {
    canonical_title: Option<String>,
    titles: Option<KitsuTitles>,
    synopsis: Option<String>,
    average_rating: Option<String>,
    popularity_rank: Option<u64>,
    status: Option<String>,
    subtype: Option<String>,
    episode_count: Option<u32>,
    start_date: Option<String>,
    poster_image: Option<KitsuImage>,
    cover_image: Option<KitsuImage>,
    youtube_video_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KitsuTitles {
    en: Option<String>,
    en_jp: Option<String>,
    ja_jp: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KitsuImage {
    medium: Option<String>,
    large: Option<String>,
    small: Option<String>,
    original: Option<String>,
}

fn map_kitsu_status(raw: Option<&str>) -> (&'static str, &'static str) {
    match raw.unwrap_or_default().to_ascii_lowercase().as_str() {
        "current" => ("RELEASING", "Em lançamento"),
        "upcoming" | "tba" | "unreleased" => ("NOT_YET_RELEASED", "Em breve"),
        "finished" => ("FINISHED", "Completo"),
        _ => ("UNKNOWN", "Catálogo"),
    }
}

async fn fetch_kitsu_catalog_fallback(
    client: &Client,
    feed: &str,
    search: Option<&str>,
    genre: Option<&str>,
    custom_season: Option<&str>,
    custom_year: Option<i32>,
    page: u32,
) -> (bool, Vec<CatalogMediaItem>) {
    let (cur_s, cur_y) = current_season_and_year();
    let limit = 20usize;
    let offset = (page.saturating_sub(1) as usize) * limit;
    let cat_filter = genre
        .map(|g| {
            let enc = url::form_urlencoded::byte_serialize(g.to_ascii_lowercase().as_bytes())
                .collect::<String>();
            format!("&filter[categories]={enc}")
        })
        .unwrap_or_default();

    let url = if let Some(q) = search {
        let enc = url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>();
        format!(
            "https://kitsu.io/api/edge/anime?filter[text]={enc}&page[limit]={limit}&page[offset]={offset}{cat_filter}"
        )
    } else if !cat_filter.is_empty() {
        let sort = if feed == "top_rated" {
            "-averageRating"
        } else {
            "popularityRank"
        };
        format!(
            "https://kitsu.io/api/edge/anime?sort={sort}&page[limit]={limit}&page[offset]={offset}{cat_filter}"
        )
    } else {
        match feed {
            "trending" if page == 1 => {
                format!("https://kitsu.io/api/edge/trending/anime?limit={limit}")
            }
            "season_current" => format!(
                "https://kitsu.io/api/edge/anime?filter[season]={}&filter[seasonYear]={cur_y}&sort=popularityRank&page[limit]={limit}&page[offset]={offset}",
                cur_s.to_ascii_lowercase()
            ),
            "season_upcoming" => format!(
                "https://kitsu.io/api/edge/anime?filter[status]=upcoming&sort=popularityRank&page[limit]={limit}&page[offset]={offset}"
            ),
            "top_rated" => format!(
                "https://kitsu.io/api/edge/anime?sort=-averageRating&page[limit]={limit}&page[offset]={offset}"
            ),
            "custom_season" => {
                let s = custom_season.unwrap_or(cur_s).to_ascii_lowercase();
                let y = custom_year.unwrap_or(cur_y);
                format!(
                    "https://kitsu.io/api/edge/anime?filter[season]={s}&filter[seasonYear]={y}&sort=popularityRank&page[limit]={limit}&page[offset]={offset}"
                )
            }
            _ => format!(
                "https://kitsu.io/api/edge/anime?sort=popularityRank&page[limit]={limit}&page[offset]={offset}"
            ),
        }
    };

    let Ok(resp) = client
        .get(&url)
        .header("Accept", "application/vnd.api+json")
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return (false, Vec::new());
    };
    if !resp.status().is_success() {
        return (false, Vec::new());
    }
    let Ok(parsed) = resp.json::<KitsuListRoot>().await else {
        return (false, Vec::new());
    };

    let has_next = parsed.links.and_then(|l| l.next).is_some();
    let items: Vec<CatalogMediaItem> = parsed
        .data
        .into_iter()
        .filter_map(|it| {
            let a = it.attributes;
            let romaji = a
                .titles
                .as_ref()
                .and_then(|t| t.en_jp.clone())
                .or_else(|| a.canonical_title.clone())?;
            let cover = a
                .poster_image
                .as_ref()
                .and_then(|p| {
                    p.medium
                        .clone()
                        .or_else(|| p.large.clone())
                        .or_else(|| p.small.clone())
                        .or_else(|| p.original.clone())
                })
                .unwrap_or_default();
            if cover.is_empty() {
                return None;
            }
            let banner = a.cover_image.as_ref().and_then(|c| {
                c.small
                    .clone()
                    .or_else(|| c.large.clone())
                    .or_else(|| c.original.clone())
            });
            let (raw_status, status_pt) = map_kitsu_status(a.status.as_deref());
            let score = a
                .average_rating
                .as_deref()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|&v| v > 0.0)
                .map(|v| format!("{:.1}", v / 10.0));
            let year = a
                .start_date
                .as_deref()
                .and_then(|d| d.get(..4))
                .and_then(|y| y.parse::<i32>().ok());
            let format_pt = match a.subtype.as_deref().unwrap_or("TV").to_ascii_uppercase().as_str() {
                "MOVIE" => "Filme",
                "OVA" => "OVA",
                "ONA" => "ONA",
                "SPECIAL" => "Especial",
                _ => "Série TV",
            };
            let kid = it.id.parse::<u64>().unwrap_or(1);
            Some(CatalogMediaItem {
                anilist_id: kid.saturating_add(10_000_000),
                mal_id: None,
                mal_url: None,
                title_romaji: romaji.clone(),
                title_english: a.titles.as_ref().and_then(|t| t.en.clone()),
                title_native: a.titles.as_ref().and_then(|t| t.ja_jp.clone()),
                display_title: romaji,
                cover_url: cover,
                banner_url: banner,
                synopsis: a
                    .synopsis
                    .map(|s| clean_description(&s))
                    .filter(|s| !s.is_empty()),
                score,
                popularity: a.popularity_rank,
                status_pt: status_pt.to_string(),
                raw_status: raw_status.to_string(),
                format_pt: format_pt.to_string(),
                season_label_pt: year.map(|y| y.to_string()),
                season: None,
                season_year: year,
                total_episodes: a.episode_count,
                next_episode: None,
                next_airing_at: None,
                weekday_pt: None,
                airing_time_brt: None,
                studio: None,
                genres_pt: genre.map(|g| vec![genre_to_pt(g)]).unwrap_or_default(),
                trailer_url: a
                    .youtube_video_id
                    .filter(|y| !y.trim().is_empty())
                    .map(|y| format!("https://www.youtube.com/watch?v={y}")),
            })
        })
        .collect();

    (has_next, items)
}

#[derive(Debug, Deserialize)]
struct JikanAnimeRoot {
    data: Option<JikanAnimeData>,
}

#[derive(Debug, Deserialize)]
struct JikanAnimeData {
    score: Option<f64>,
    rank: Option<u32>,
}

fn jikan_circuit_open() -> &'static Mutex<Option<Instant>> {
    static OPEN_UNTIL: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    OPEN_UNTIL.get_or_init(|| Mutex::new(None))
}

async fn fetch_jikan_mal_score(client: &Client, mal_id: Option<u64>) -> (Option<String>, Option<u32>) {
    let Some(id) = mal_id else {
        return (None, None);
    };
    if let Ok(g) = jikan_circuit_open().lock()
        && g.is_some_and(|until| Instant::now() < until)
    {
        return (None, None);
    }
    let url = format!("https://api.jikan.moe/v4/anime/{id}");
    let Ok(resp) = client
        .get(&url)
        .timeout(Duration::from_millis(1200))
        .send()
        .await
    else {
        if let Ok(mut g) = jikan_circuit_open().lock() {
            *g = Some(Instant::now() + Duration::from_secs(5 * 60));
        }
        return (None, None);
    };
    let Ok(parsed) = resp.json::<JikanAnimeRoot>().await else {
        return (None, None);
    };
    match parsed.data {
        Some(d) => (d.score.map(|s| format!("{s:.2}")), d.rank),
        None => (None, None),
    }
}

const UNIFIED_HUB_BY_ID_GQL: &str = r#"
query ($id: Int, $idMal: Int, $search: String) {
  Media(id: $id, idMal: $idMal, search: $search, type: ANIME, isAdult: false) {
    id
    idMal
    status
    format
    source(version: 3)
    duration
    season
    seasonYear
    episodes
    averageScore
    popularity
    bannerImage
    description(asHtml: false)
    genres
    synonyms
    title { romaji english native }
    coverImage { extraLarge large }
    nextAiringEpisode { airingAt episode }
    studios(isMain: true) { nodes { name } }
    trailer { id site }
    characters(sort: [ROLE, RELEVANCE], perPage: 8) {
      edges {
        role
        node {
          id
          name { full }
          image { large }
        }
        voiceActors(language: JAPANESE, sort: [RELEVANCE]) {
          name { full }
        }
      }
    }
    relations {
      edges {
        relationType(version: 2)
        node {
          id
          idMal
          type
          status
          format
          season
          seasonYear
          episodes
          averageScore
          popularity
          bannerImage
          description(asHtml: false)
          genres
          title { romaji english native }
          coverImage { extraLarge large }
          nextAiringEpisode { airingAt episode }
          studios(isMain: true) { nodes { name } }
          trailer { id site }
        }
      }
    }
    recommendations(sort: [RATING_DESC], perPage: 8) {
      nodes {
        mediaRecommendation {
          id
          idMal
          status
          format
          season
          seasonYear
          episodes
          averageScore
          popularity
          bannerImage
          description(asHtml: false)
          genres
          title { romaji english native }
          coverImage { extraLarge large }
          nextAiringEpisode { airingAt episode }
          studios(isMain: true) { nodes { name } }
          trailer { id site }
        }
      }
    }
  }
}
"#;

fn token_overlap_score(a: &str, b: &str) -> i32 {
    let na = normalize_search_text(a);
    let nb = normalize_search_text(b);
    if na.is_empty() || nb.is_empty() {
        return 0;
    }
    if na == nb {
        return 1000;
    }
    if na.starts_with(&nb) || nb.starts_with(&na) {
        return 760;
    }
    let set_a: HashSet<&str> = na.split_whitespace().filter(|w| w.len() >= 2).collect();
    let set_b: HashSet<&str> = nb.split_whitespace().filter(|w| w.len() >= 2).collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0;
    }
    let inter = set_a.intersection(&set_b).count() as i32;
    let min_len = set_a.len().min(set_b.len()) as i32;
    if inter == 0 {
        return 0;
    }
    (inter * 500) / min_len.max(1)
}

fn strip_season_suffix_for_darkmahou(title: &str) -> (String, Option<String>) {
    let season_num = extract_expected_season(title);
    let mut base = title.to_string();
    for pat in [
        "1st Season",
        "2nd Season",
        "3rd Season",
        "4th Season",
        "5th Season",
        "Season 1",
        "Season 2",
        "Season 3",
        "Season 4",
        "Season 5",
    ] {
        if let Some(idx) = base.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
            base = base[..idx].trim_end_matches([' ', '-', ':']).to_string();
        }
    }
    let pt_variant = season_num.filter(|&s| s >= 2).map(|s| format!("{base} {s}ª Temporada"));
    (base, pt_variant)
}

pub async fn resolve_darkmahou_for_title(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    resolver: &Arc<ShortlinkResolver>,
    mal_id: Option<u64>,
    primary_title: &str,
    known_slug_or_url: Option<&str>,
) -> Option<AnimeDetail> {
    if let Some(slug_raw) = known_slug_or_url.map(str::trim).filter(|s| !s.is_empty()) {
        let slug = scraper::extract_slug(slug_raw);
        let cached = store.lock().ok().and_then(|g| g.get_detail(&slug));
        let detail = match cached {
            Some(d) => Some(d),
            None => scraper::fetch_anime_detail(client, slug_raw).await.ok(),
        };
        if let Some(mut d) = detail {
            let instant = nekobt::populate_instant_magnets(client, &mut d).await;
            if let Ok(mut guard) = store.lock() {
                if !instant.is_empty() {
                    nekobt::persist_instant_matches(&mut guard, &instant);
                }
                guard.apply_saved_magnets(&mut d);
                guard.upsert_detail(&d);
                let _ = guard.persist();
            }
            return Some(d);
        }
    }
    let titles = vec![primary_title.to_string()];
    resolve_darkmahou_detail_behind_scenes(app, client, store, resolver, mal_id, &titles).await
}

async fn resolve_darkmahou_detail_behind_scenes(
    _app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    _resolver: &Arc<ShortlinkResolver>,
    mal_id: Option<u64>,
    titles: &[String],
) -> Option<AnimeDetail> {
    let expected_season = titles.first().and_then(|t| extract_expected_season(t));
    let mut query_terms: Vec<String> = Vec::new();
    let mut push_unique = |s: String| {
        let trimmed = s.trim();
        if trimmed.len() >= 2 && !query_terms.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            query_terms.push(trimmed.to_string());
        }
    };

    for t in titles {
        let (base, pt_season) = strip_season_suffix_for_darkmahou(t);
        if let Some(pts) = pt_season {
            push_unique(pts);
        }
        push_unique(t.clone());
        push_unique(base);
    }
    if query_terms.is_empty() {
        return None;
    }

    let mal_ids: Vec<u64> = mal_id.into_iter().collect();

    let mut candidates = store
        .lock()
        .ok()
        .map(|g| g.search_local(&query_terms, &mal_ids, 10))
        .unwrap_or_default();

    let search_futs = query_terms.iter().take(3).map(|q| {
        let http = client.clone();
        let term = q.clone();
        async move {
            scraper::fetch_site_search(&http, &term)
                .await
                .unwrap_or_default()
        }
    });
    for batch in futures::future::join_all(search_futs).await {
        for item in batch {
            if !candidates.iter().any(|c| c.slug == item.slug) {
                candidates.push(item);
            }
        }
    }

    if candidates.is_empty() {
        return None;
    }

    if let Ok(mut guard) = store.lock() {
        guard.upsert_summaries(&candidates, false);
        let _ = guard.persist();
    }

    let mut scored: Vec<(i32, String)> = candidates
        .into_iter()
        .filter_map(|cand| {
            if mal_id.is_some() && cand.mal_id == mal_id {
                return Some((2500, cand.url));
            }
            let cand_season = extract_expected_season(&cand.title);
            // Reject season mismatch (e.g., Season 1 or Season 2 when user asked for Season 3)
            match (expected_season, cand_season) {
                (Some(exp), Some(cs)) if exp != cs => return None,
                (Some(exp), None) if exp >= 2 => return None,
                (None, Some(cs)) if cs >= 2 => return None,
                _ => {}
            }

            let mut best_overlap = query_terms
                .iter()
                .map(|t| token_overlap_score(&cand.title, t))
                .max()
                .unwrap_or(0);
            if expected_season.is_some() && expected_season == cand_season {
                best_overlap += 350;
            }
            if best_overlap >= 360 {
                Some((best_overlap, cand.url))
            } else {
                None
            }
        })
        .collect();

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, cand_url) in scored.into_iter().take(2) {
        let slug = scraper::extract_slug(&cand_url);
        let cached = store.lock().ok().and_then(|g| g.get_detail(&slug));
        let mut detail = match cached {
            Some(d) => d,
            None => match scraper::fetch_anime_detail(client, &cand_url).await {
                Ok(d) => d,
                Err(_) => continue,
            },
        };

        if let (Some(expected_mal), Some(found_mal)) = (mal_id, detail.mal_id)
            && expected_mal != found_mal
        {
            continue;
        }

        if let Ok(guard) = store.lock() {
            guard.apply_saved_magnets(&mut detail);
        }

        let instant = nekobt::populate_instant_magnets(client, &mut detail).await;
        if let Ok(mut guard) = store.lock() {
            if !instant.is_empty() {
                nekobt::persist_instant_matches(&mut guard, &instant);
            }
            guard.apply_saved_magnets(&mut detail);
            guard.upsert_detail(&detail);
            let _ = guard.persist();
        }

        return Some(detail);
    }

    None
}

/// O que o estágio 2 (fontes) precisa saber do estágio 1 (núcleo).
pub struct HubCoreContext {
    cache_key: String,
    search_titles: Vec<String>,
    nyaa_query: String,
    is_en: bool,
    raw_en_synopsis: String,
    has_synopsis: bool,
}

static HUB_SOURCES_INFLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// Busca de fontes de um hub em andamento. A chave é liberada quando a guarda
/// sai de escopo, inclusive se a tarefa entrar em pânico.
pub struct HubSourcesGuard(String);

impl HubSourcesGuard {
    /// `None` = já existe uma busca em andamento para essa chave.
    pub fn try_begin(key: &str) -> Option<HubSourcesGuard> {
        let inserted = HUB_SOURCES_INFLIGHT
            .get_or_init(Default::default)
            .lock()
            .map(|mut g| g.insert(key.to_string()))
            .unwrap_or(false);
        inserted.then(|| HubSourcesGuard(key.to_string()))
    }
}

impl Drop for HubSourcesGuard {
    fn drop(&mut self) {
        // Um pânico com o lock seguro envenena o Mutex; a chave sai do mesmo jeito.
        let mut g = match HUB_SOURCES_INFLIGHT.get_or_init(Default::default).lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        g.remove(&self.0);
    }
}

fn refresh_cached_hub_local_status(
    mut hub: UnifiedAnimeHub,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
) -> UnifiedAnimeHub {
        let mut titles = vec![hub.media.title_romaji.clone()];
        if let Some(ref en) = hub.media.title_english {
            titles.push(en.clone());
        }
        let expected_season = extract_expected_season(&hub.media.title_romaji);
        let root_dl = torrent.default_download_dir();
        let anime_dir =
            crate::torrent_engine::find_existing_matching_subfolder(&root_dl, &titles)
                .unwrap_or_else(|| {
                    root_dl.join(crate::torrent_engine::sanitize_windows_folder_name(
                        &hub.media.title_romaji,
                    ))
                });
        let on_disk_set = scan_downloaded_episodes_in_dir(&anime_dir, expected_season);
        let aired_ceiling = hub
            .media
            .next_episode
            .and_then(|ne| ne.checked_sub(1).filter(|&n| n > 0))
            .or(hub.media.total_episodes)
            .or_else(|| {
                hub.nyaa_torrents
                    .iter()
                    .filter_map(|t| t.episode_number)
                    .max()
            })
            .unwrap_or(0);
        hub.local_folder_path = anime_dir.to_string_lossy().to_string();
        hub.missing_episodes = if aired_ceiling > 0 && aired_ceiling <= 2000 {
            compute_missing_episodes(aired_ceiling, &on_disk_set)
        } else {
            Vec::new()
        };
        hub.downloaded_episodes = on_disk_set.into_iter().collect();
        let rule_key = make_rule_key(&hub.media.title_romaji);
        if let Ok(sg) = store.lock() {
            hub.auto_sync_enabled = sg
                .get_auto_sync_rule(&rule_key)
                .is_some_and(|r| r.enabled);
            if let Some(ref slug) = hub.darkmahou_slug
                && let Some(fresh_dm) = sg.get_detail(slug)
            {
                let mut eps = fresh_dm.episodes;
                for ep in &mut eps {
                    ep.links.sort_by_key(|l| {
                        std::cmp::Reverse(score_video_quality_preference(&l.label, &l.codec_tag))
                    });
                }
                hub.darkmahou_episodes = eps;
            }
        }
        hub
}

/// Hub completo do cache (com o status da pasta local atualizado), se houver.
pub fn cached_unified_anime_hub(
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: &str,
    lang: &str,
) -> Option<UnifiedAnimeHub> {
    let cache_key = anime_hub_cache_key(anilist_id, mal_id, title_query, lang);
    let hub = anime_hub_cache()
        .lock()
        .ok()?
        .get(&cache_key)
        .filter(|(ts, _)| ts.elapsed() < ANIME_HUB_CACHE_TTL)
        .map(|(_, h)| h.clone())?;
    Some(refresh_cached_hub_local_status(hub, store, torrent))
}

/// Estágio 1 (rápido): AniList + pasta local + regra de auto-sync.
pub async fn fetch_unified_anime_hub_core(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    torrent: &Arc<TorrentEngine>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: &str,
    lang: &str,
) -> AppResult<(UnifiedAnimeHub, HubCoreContext)> {
    let cache_key = anime_hub_cache_key(anilist_id, mal_id, title_query, lang);
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let mut vars = serde_json::Map::new();
    // Jikan-fallback items carry synthetic anilist_id >= 10_000_000; route those via mal_id (`idMal`)!
    if let Some(id) = anilist_id.filter(|&v| v > 0 && v < 10_000_000) {
        vars.insert("id".to_string(), serde_json::json!(id));
    } else if let Some(mid) = mal_id.filter(|&v| v > 0) {
        vars.insert("idMal".to_string(), serde_json::json!(mid));
    } else {
        vars.insert(
            "search".to_string(),
            serde_json::Value::String(expand_pt_query_alias(title_query)),
        );
    }

    let hub_payload = serde_json::json!({
        "query": UNIFIED_HUB_BY_ID_GQL,
        "variables": vars,
    });
    let val = anilist_graphql_post(client, &hub_payload)
        .await
        .ok_or_else(|| {
            crate::error::AppError::Validation(
                "AniList temporariamente limitado — tente novamente em alguns segundos".into(),
            )
        })?;
    let parsed: GqlHubRoot = serde_json::from_value(val)?;
    let hub_raw = parsed.data.and_then(|d| d.media).ok_or_else(|| {
        crate::error::AppError::Validation("anime não encontrado no AniList/MAL".into())
    })?;

    let source_pt = if is_en {
        hub_raw.source.as_deref().map(|s| {
            match s {
                "MANGA" => "Manga",
                "LIGHT_NOVEL" => "Light Novel",
                "ORIGINAL" => "Original",
                "VISUAL_NOVEL" => "Visual Novel",
                "VIDEO_GAME" => "Video Game",
                "WEB_NOVEL" => "Web Novel",
                "NOVEL" => "Novel",
                _ => "Adaptation",
            }
            .to_string()
        })
    } else {
        source_to_pt(hub_raw.source.as_deref())
    };
    let duration_minutes = hub_raw.duration;
    let synonyms = hub_raw.synonyms.clone();

    let characters: Vec<CharacterCard> = hub_raw
        .characters
        .map(|c| {
            c.edges
                .into_iter()
                .filter_map(|edge| {
                    let node = edge.node?;
                    let name = node.name.and_then(|n| n.full)?;
                    let image_url = node.image.and_then(|i| i.large).unwrap_or_default();
                    if image_url.is_empty() {
                        return None;
                    }
                    let role_pt = match edge.role.as_deref() {
                        Some("MAIN") => {
                            if is_en {
                                "Main".to_string()
                            } else {
                                "Protagonista".to_string()
                            }
                        }
                        Some("SUPPORTING") => {
                            if is_en {
                                "Supporting".to_string()
                            } else {
                                "Secundário".to_string()
                            }
                        }
                        _ => {
                            if is_en {
                                "Character".to_string()
                            } else {
                                "Personagem".to_string()
                            }
                        }
                    };
                    let voice_actor = edge
                        .voice_actors
                        .into_iter()
                        .next()
                        .and_then(|va| va.name)
                        .and_then(|n| n.full);
                    Some(CharacterCard {
                        id: node.id,
                        name,
                        role_pt,
                        image_url,
                        voice_actor,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let relations: Vec<RelatedAnimeCard> = hub_raw
        .relations
        .map(|r| {
            r.edges
                .into_iter()
                .filter_map(|edge| {
                    let raw_rel = edge.relation_type.as_deref()?;
                    let rel_label = if is_en {
                        match raw_rel {
                            "PREQUEL" => Some("Prequel"),
                            "SEQUEL" => Some("Sequel"),
                            "PARENT" => Some("Parent Story"),
                            "SIDE_STORY" => Some("Side Story"),
                            "SPIN_OFF" => Some("Spin-off"),
                            "ALTERNATIVE" => Some("Alternative"),
                            _ => None,
                        }?
                    } else {
                        relation_to_pt(raw_rel)?
                    };
                    let node = edge.node?;
                    if node.media_type.as_deref() != Some("ANIME") {
                        return None;
                    }
                    let mapped = map_media_node(node.media)?;
                    Some(RelatedAnimeCard {
                        relation_pt: rel_label.to_string(),
                        media: mapped,
                    })
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default();

    let recommendations: Vec<CatalogMediaItem> = hub_raw
        .recommendations
        .map(|rec| {
            rec.nodes
                .into_iter()
                .filter_map(|n| map_media_node(n.media_recommendation?))
                .collect()
        })
        .unwrap_or_default();

    let media = map_media_node(hub_raw.base).ok_or_else(|| {
        crate::error::AppError::Parse("metadados incompletos retornados pelo AniList".into())
    })?;

    let mut search_titles = vec![media.title_romaji.clone()];
    if let Some(ref en) = media.title_english {
        search_titles.push(en.clone());
    }
    for syn in synonyms.iter().take(2) {
        search_titles.push(syn.clone());
    }

    let nyaa_query = if is_en {
        media
            .title_english
            .clone()
            .filter(|s| s.len() >= 3)
            .unwrap_or_else(|| media.title_romaji.clone())
    } else {
        media.title_romaji.clone()
    };
    let raw_en_synopsis = media
        .synopsis
        .clone()
        .unwrap_or_else(|| "Synopsis not yet available.".to_string());
    let has_synopsis = media.synopsis.is_some();
    // PT só se já estiver no cache; senão mostra o inglês até as fontes chegarem.
    let cached_pt = if is_en { None } else { translator::cached_translation(store, &raw_en_synopsis, "pt-BR") };
    let synopsis_is_pt = cached_pt.is_some();
    let synopsis_pt = cached_pt.unwrap_or_else(|| raw_en_synopsis.clone());

    let expected_season = extract_expected_season(&media.title_romaji);
    let root_dl = torrent.default_download_dir();
    let anime_dir = crate::torrent_engine::find_existing_matching_subfolder(&root_dl, &search_titles)
        .unwrap_or_else(|| root_dl.join(crate::torrent_engine::sanitize_windows_folder_name(&media.title_romaji)));
    let on_disk_set = scan_downloaded_episodes_in_dir(&anime_dir, expected_season);
    let aired_ceiling = media
        .next_episode
        .and_then(|ne| ne.checked_sub(1).filter(|&n| n > 0))
        .or(media.total_episodes)
        .unwrap_or(0);
    let missing_episodes = if aired_ceiling > 0 && aired_ceiling <= 2000 {
        compute_missing_episodes(aired_ceiling, &on_disk_set)
    } else {
        Vec::new()
    };
    let rule_key = make_rule_key(&media.title_romaji);
    let auto_sync_enabled = store
        .lock()
        .ok()
        .and_then(|g| g.get_auto_sync_rule(&rule_key))
        .is_some_and(|r| r.enabled);

    let hub = UnifiedAnimeHub {
        media,
        mal_score: None,
        mal_rank: None,
        source_pt,
        duration_minutes,
        synonyms,
        synopsis_pt_or_en: if is_en { raw_en_synopsis.clone() } else { synopsis_pt.clone() },
        synopsis_pt,
        synopsis_en: raw_en_synopsis.clone(),
        synopsis_is_pt: !is_en && synopsis_is_pt,
        characters,
        relations,
        recommendations,
        darkmahou_slug: None,
        darkmahou_url: None,
        darkmahou_episodes: Vec::new(),
        nyaa_torrents: Vec::new(),
        pt_br_torrent_count: 0,
        local_folder_path: anime_dir.to_string_lossy().to_string(),
        downloaded_episodes: on_disk_set.into_iter().collect(),
        missing_episodes,
        auto_sync_enabled,
        sources_pending: true,
    };
    let ctx = HubCoreContext { cache_key, search_titles, nyaa_query, is_en, raw_en_synopsis, has_synopsis };
    Ok((hub, ctx))
}

/// Estágio 2 (lento): nota MAL, DarkMahou, Nyaa e sinopse PT. Guarda no cache.
#[allow(clippy::too_many_arguments)]
pub async fn complete_unified_anime_hub(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    resolver: &Arc<ShortlinkResolver>,
    torrent: &Arc<TorrentEngine>,
    mut hub: UnifiedAnimeHub,
    ctx: HubCoreContext,
    lang: &str,
) -> UnifiedAnimeHub {
    let _ = torrent;
    let (jikan_pair, dm_detail, nyaa_res) = tokio::join!(
        fetch_jikan_mal_score(client, hub.media.mal_id),
        async {
            if ctx.is_en {
                None
            } else {
                resolve_darkmahou_detail_behind_scenes(app, client, store, resolver, hub.media.mal_id, &ctx.search_titles).await
            }
        },
        nyaa::search_nyaa_for_lang(client, &ctx.nyaa_query, true, lang)
    );
    let (mal_score, mal_rank) = jikan_pair;
    let (dm_pt_syn, darkmahou_slug, darkmahou_url, mut darkmahou_episodes) = match dm_detail {
        Some(dm) => {
            let s = dm.synopsis.trim().to_string();
            ((s.len() >= 35).then_some(s), Some(dm.slug), Some(dm.url), dm.episodes)
        }
        None => (None, None, None, Vec::new()),
    };
    // Botões de formato por episódio: 1080p HEVC primeiro, depois 1080p normal.
    for ep in &mut darkmahou_episodes {
        ep.links.sort_by_key(|l| std::cmp::Reverse(score_video_quality_preference(&l.label, &l.codec_tag)));
    }
    if !ctx.is_en {
        let synopsis_pt = match dm_pt_syn {
            Some(pt) => pt,
            None if ctx.has_synopsis => translator::translate_text_cached(client, store, &ctx.raw_en_synopsis, "pt-BR").await,
            None => "Sinopse ainda não disponível.".to_string(),
        };
        hub.synopsis_pt_or_en = synopsis_pt.clone();
        hub.synopsis_pt = synopsis_pt;
        hub.synopsis_is_pt = true;
    }
    let (nyaa_torrents, pt_br_torrent_count) = match nyaa_res {
        Ok(nr) => (nr.items, nr.pt_br_count),
        Err(_) => (Vec::new(), 0),
    };
    // Sem total/próximo episódio no AniList, o maior episódio nos torrents vira o teto.
    if hub.media.next_episode.is_none() && hub.media.total_episodes.is_none()
        && let Some(ceiling) = nyaa_torrents.iter().filter_map(|t| t.episode_number).max()
        && ceiling > 0 && ceiling <= 2000
    {
        let on_disk: std::collections::BTreeSet<u32> = hub.downloaded_episodes.iter().copied().collect();
        hub.missing_episodes = compute_missing_episodes(ceiling, &on_disk);
    }
    hub.mal_score = mal_score;
    hub.mal_rank = mal_rank;
    hub.darkmahou_slug = darkmahou_slug;
    hub.darkmahou_url = darkmahou_url;
    hub.darkmahou_episodes = darkmahou_episodes;
    hub.nyaa_torrents = nyaa_torrents;
    hub.pt_br_torrent_count = pt_br_torrent_count;
    hub.sources_pending = false;

    if let Ok(mut guard) = anime_hub_cache().lock() {
        if guard.len() > 80 {
            guard.clear();
        }
        let al_key = format!("al:{}:{lang}", hub.media.anilist_id);
        guard.insert(ctx.cache_key, (Instant::now(), hub.clone()));
        guard.insert(al_key, (Instant::now(), hub.clone()));
    }
    hub
}

/// Hub completo de uma vez (prefetch e chamadas internas).
#[allow(clippy::too_many_arguments)]
pub async fn fetch_unified_anime_hub(
    app: &AppHandle,
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    resolver: &Arc<ShortlinkResolver>,
    torrent: &Arc<TorrentEngine>,
    anilist_id: Option<u64>,
    mal_id: Option<u64>,
    title_query: &str,
    lang: &str,
) -> AppResult<UnifiedAnimeHub> {
    if let Some(hub) = cached_unified_anime_hub(store, torrent, anilist_id, mal_id, title_query, lang) {
        return Ok(hub);
    }
    let (core, ctx) = fetch_unified_anime_hub_core(client, store, torrent, anilist_id, mal_id, title_query, lang).await?;
    Ok(complete_unified_anime_hub(app, client, store, resolver, torrent, core, ctx, lang).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_sources_guard_releases_key_on_drop_and_on_panic() {
        let key = "test:guard:drop";
        let guard = HubSourcesGuard::try_begin(key).expect("primeira busca deve entrar");
        assert!(
            HubSourcesGuard::try_begin(key).is_none(),
            "segunda busca da mesma chave deve ser recusada"
        );
        drop(guard);
        assert!(
            HubSourcesGuard::try_begin(key).is_some(),
            "a chave deve ser liberada quando a guarda sai de escopo"
        );

        let panicked = std::panic::catch_unwind(|| {
            let _guard = HubSourcesGuard::try_begin("test:guard:panic").expect("entra");
            panic!("falha simulada na busca de fontes");
        });
        assert!(panicked.is_err());
        assert!(
            HubSourcesGuard::try_begin("test:guard:panic").is_some(),
            "pânico na tarefa não pode deixar a chave presa"
        );
    }

    #[test]
    fn portuguese_aliases_should_expand_to_canonical_titles() {
        assert_eq!(
            expand_pt_query_alias("Os Sete Pecados Capitais"),
            "Nanatsu no Taizai"
        );
        assert_eq!(expand_pt_query_alias("Ataque dos Titãs"), "Shingeki no Kyojin");
    }

    #[test]
    fn genre_and_description_helpers_should_clean_and_translate() {
        assert_eq!(genre_to_pt("Action"), "Ação");
        assert_eq!(genre_to_pt("Sci-Fi"), "Ficção Científica");
        let dirty = "<b>Frieren</b> journeys north.<br><br>(Source: Crunchyroll)";
        assert_eq!(clean_description(dirty), "Frieren journeys north.");
    }

    #[tokio::test]
    #[ignore = "live verification of all 5 Anime tabs + Jikan/MyAnimeList automatic fallback"]
    async fn live_verify_all_anime_tabs_and_jikan_fallback() {
        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        for feed in [
            "trending",
            "season_current",
            "season_upcoming",
            "top_rated",
            "popular",
        ] {
            let res = fetch_unified_catalog(&client, &store, feed, None, None, None, None, 1, "pt-BR")
                .await
                .expect("catalog feed");
            println!("ANIME TAB [{feed}]: count={} | title={}", res.items.len(), res.title_pt);
            assert!(!res.items.is_empty(), "Anime tab `{feed}` must never return empty");
        }

        // Verify Kitsu fast automatic fallback independently
        let (_next, kitsu_items) =
            fetch_kitsu_catalog_fallback(&client, "trending", None, None, None, None, 1).await;
        println!("KITSU FALLBACK [trending]: count={}", kitsu_items.len());
        assert!(
            kitsu_items.len() >= 15,
            "Kitsu fallback must return populated catalog when AniList is rate-limited"
        );
    }
}

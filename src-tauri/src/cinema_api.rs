use chrono::{Datelike, NaiveDate, Utc, Weekday};
use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::cinema_torrents::{
    CinemaTorrentItem, fetch_direct_page_details, fetch_recent_torrent_uploads,
    search_cinema_torrents,
};
use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::seasons::WallpaperItem;
use crate::store::CatalogStore;
use crate::translator::{translate_many_cached, translate_text_cached};

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const IMDB_GQL_URL: &str = "https://caching.graphql.imdb.com/";
const IMDB_SUGGEST_BASE: &str = "https://v3.sg.media-imdb.com/suggestion/x";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const CATALOG_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const WALLPAPER_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const META_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const SCHEDULE_CACHE_TTL: Duration = Duration::from_secs(15 * 60);

type TimedCacheMap<T> = Mutex<HashMap<String, (Instant, T)>>;

fn catalog_cache() -> &'static TimedCacheMap<CinemaCatalogResponse> {
    static CACHE: OnceLock<TimedCacheMap<CinemaCatalogResponse>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn wallpaper_cache() -> &'static TimedCacheMap<Vec<WallpaperItem>> {
    static CACHE: OnceLock<TimedCacheMap<Vec<WallpaperItem>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn meta_cache() -> &'static TimedCacheMap<CinemaMetaDetail> {
    static CACHE: OnceLock<TimedCacheMap<CinemaMetaDetail>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn schedule_cache() -> &'static TimedCacheMap<CinemaScheduleResponse> {
    static CACHE: OnceLock<TimedCacheMap<CinemaScheduleResponse>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_cinema_meta_cached(imdb_id: &str, media_type: &str, lang: &str) -> bool {
    let norm_type = if media_type.eq_ignore_ascii_case("series") {
        "series"
    } else {
        "movie"
    };
    let key = format!("{}:{norm_type}:{lang}", imdb_id.trim());
    meta_cache()
        .lock()
        .ok()
        .and_then(|g| g.get(&key).map(|(ts, _)| ts.elapsed() < META_CACHE_TTL))
        .unwrap_or(false)
}

pub fn today_brt_date() -> NaiveDate {
    (Utc::now() - chrono::Duration::hours(3)).date_naive()
}

fn weekday_pt_short(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "Seg",
        Weekday::Tue => "Ter",
        Weekday::Wed => "Qua",
        Weekday::Thu => "Qui",
        Weekday::Fri => "Sex",
        Weekday::Sat => "Sáb",
        Weekday::Sun => "Dom",
    }
}

fn weekday_en_short(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    }
}

fn month_en_short(m: u32) -> &'static str {
    match m {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

pub fn format_date_and_countdown(iso: &str) -> Option<(String, String, String, String, i64)> {
    let date = NaiveDate::parse_from_str(iso.get(..10)?, "%Y-%m-%d").ok()?;
    let today = today_brt_date();
    let diff = (date - today).num_days();

    let label_pt = format!(
        "{}, {:02}/{:02}/{}",
        weekday_pt_short(date.weekday()),
        date.day(),
        date.month(),
        date.year()
    );
    let label_en = format!(
        "{}, {} {:02}, {}",
        weekday_en_short(date.weekday()),
        month_en_short(date.month()),
        date.day(),
        date.year()
    );

    let (cd_pt, cd_en) = if diff == 0 {
        ("Hoje".to_string(), "Today".to_string())
    } else if diff == 1 {
        ("Amanhã".to_string(), "Tomorrow".to_string())
    } else if diff > 1 {
        (format!("Em {diff} dias"), format!("In {diff} days"))
    } else if diff == -1 {
        ("Ontem".to_string(), "Yesterday".to_string())
    } else {
        (
            format!("Há {} dias", diff.abs()),
            format!("{}d ago", diff.abs()),
        )
    };

    Some((label_pt, label_en, cd_pt, cd_en, diff))
}

fn month_pt_short(m: u32) -> &'static str {
    match m {
        1 => "Jan",
        2 => "Fev",
        3 => "Mar",
        4 => "Abr",
        5 => "Mai",
        6 => "Jun",
        7 => "Jul",
        8 => "Ago",
        9 => "Set",
        10 => "Out",
        11 => "Nov",
        _ => "Dez",
    }
}

/// Parses full `(y, m, d)` OR partial `(y, m, None)` / `(y, None, None)` IMDb `releaseDate` objects!
/// Returns `(sort_iso, badge_pt, badge_en, is_future)`.
fn extract_gql_release_info(node: &serde_json::Value) -> Option<(String, String, String, bool)> {
    let rd = node.get("releaseDate")?;
    let y = rd.get("year")?.as_u64()? as i32;
    if !(1900..=2040).contains(&y) {
        return None;
    }
    let today = today_brt_date();

    if let (Some(m), Some(d)) = (
        rd.get("month").and_then(|v| v.as_u64()).map(|v| v as u32),
        rd.get("day").and_then(|v| v.as_u64()).map(|v| v as u32),
    ) && let Some(date) = NaiveDate::from_ymd_opt(y, m, d)
    {
        let iso = date.format("%Y-%m-%d").to_string();
        let diff = (date - today).num_days();
        let (pt, en) = build_movie_release_badges(&iso);
        return Some((
            iso,
            pt.unwrap_or_else(|| format!("{d:02}/{m:02}/{y}")),
            en.unwrap_or_else(|| format!("{} {d:02}, {y}", month_en_short(m))),
            diff > 0,
        ));
    }

    if let Some(m) = rd.get("month").and_then(|v| v.as_u64()).map(|v| v as u32)
        && (1..=12).contains(&m)
    {
        let iso = format!("{y:04}-{m:02}-28");
        let is_future = y > today.year() || (y == today.year() && m >= today.month());
        let pt = if is_future {
            format!("Estreia prevista: {}/{y}", month_pt_short(m))
        } else {
            format!("Lançado em {}/{y}", month_pt_short(m))
        };
        let en = if is_future {
            format!("Expected: {} {y}", month_en_short(m))
        } else {
            format!("Released {} {y}", month_en_short(m))
        };
        return Some((iso, pt, en, is_future));
    }

    let is_future = y > today.year();
    let iso = format!("{y:04}-12-31");
    let pt = if is_future {
        format!("Estreia prevista em {y}")
    } else {
        format!("Lançado em {y}")
    };
    let en = if is_future {
        format!("Expected in {y}")
    } else {
        format!("Released in {y}")
    };
    Some((iso, pt, en, is_future))
}

fn build_movie_release_badges(iso: &str) -> (Option<String>, Option<String>) {
    let Some((label_pt, label_en, cd_pt, cd_en, diff)) = format_date_and_countdown(iso) else {
        return (None, None);
    };
    if diff >= 0 {
        (
            Some(format!("Estreia: {label_pt} ({cd_pt})")),
            Some(format!("Release: {label_en} ({cd_en})")),
        )
    } else {
        let short_pt = label_pt.split(", ").nth(1).unwrap_or(&label_pt);
        let short_en = label_en.split(", ").nth(1).unwrap_or(&label_en);
        (
            Some(format!("Lançado em {short_pt}")),
            Some(format!("Released {short_en}")),
        )
    }
}

/// Resizes raw 2-4 MB IMDb/Amazon `._V1_.jpg` images down to crisp unified HD posters
/// (`_QL85_UX600_` for posters on BOTH Screen 1 & Screen 2 so clicking NEVER swaps/reloads covers,
/// `UX160` for actor portraits, `UX1280` for HD stills). Cached permanently on disk via `cover_cache`.
pub fn resize_imdb_image(raw_url: &str, max_width: u32) -> String {
    let trimmed = raw_url.trim();
    if trimmed.contains("m.media-amazon.com/images/")
        && trimmed.contains("._V1_")
        && let Some(prefix) = trimmed.split("._V1_").next()
    {
        return format!("{prefix}._V1_QL85_UX{max_width}_.jpg");
    }
    trimmed.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaMediaItem {
    pub imdb_id: String,
    pub imdb_url: String,
    /// "movie" | "series"
    pub media_type: String,
    pub title_pt: String,
    pub title_original: String,
    pub year: Option<String>,
    pub runtime: Option<String>,
    pub imdb_rating: Option<String>,
    pub vote_count: Option<u64>,
    pub metascore: Option<u32>,
    pub poster_url: String,
    pub backdrop_url: Option<String>,
    pub logo_url: Option<String>,
    pub synopsis: Option<String>,
    pub genres: Vec<String>,
    pub director: Option<String>,
    pub trailer_url: Option<String>,
    #[serde(default)]
    pub source_site: Option<String>,
    #[serde(default)]
    pub source_page_url: Option<String>,
    #[serde(default)]
    pub upload_badge: Option<String>,
    #[serde(default)]
    pub upload_season: Option<u32>,
    #[serde(default)]
    pub release_date_iso: Option<String>,
    #[serde(default)]
    pub release_date_pt: Option<String>,
    #[serde(default)]
    pub release_date_en: Option<String>,
    #[serde(default)]
    pub is_unreleased: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaCatalogResponse {
    pub feed: String,
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub has_next_page: bool,
    pub hero_items: Vec<CinemaMediaItem>,
    pub items: Vec<CinemaMediaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaCastMember {
    pub id: String,
    pub name: String,
    pub role: String,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaReviewItem {
    pub author: String,
    pub rating: Option<u32>,
    pub summary: String,
    pub text: String,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaSeriesEpisode {
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub overview: Option<String>,
    pub released: Option<String>,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaRelatedTitle {
    pub relation_pt: String,
    pub relation_en: String,
    pub media: CinemaMediaItem,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaMetaDetail {
    pub media: CinemaMediaItem,
    pub synopsis_pt: String,
    pub synopsis_en: String,
    pub awards: Option<String>,
    pub country: Option<String>,
    pub cast: Vec<CinemaCastMember>,
    pub reviews: Vec<CinemaReviewItem>,
    pub sequels: Vec<CinemaRelatedTitle>,
    pub stills: Vec<String>,
    pub episodes: Vec<CinemaSeriesEpisode>,
    pub seasons: Vec<u32>,
    #[serde(default)]
    pub next_episode_label_pt: Option<String>,
    #[serde(default)]
    pub next_episode_label_en: Option<String>,
    #[serde(default)]
    pub next_episode_date_iso: Option<String>,
    #[serde(default)]
    pub release_date_pt: Option<String>,
    #[serde(default)]
    pub release_date_en: Option<String>,
    #[serde(default)]
    pub is_unreleased: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaScheduleItem {
    pub media: CinemaMediaItem,
    pub date_iso: String,
    pub date_label_pt: String,
    pub date_label_en: String,
    pub countdown_pt: String,
    pub countdown_en: String,
    pub episode_badge_pt: Option<String>,
    pub episode_badge_en: Option<String>,
    pub episode_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaScheduleResponse {
    pub upcoming_series: Vec<CinemaScheduleItem>,
    pub upcoming_movies: Vec<CinemaScheduleItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaTorrentsSummary {
    pub torrents: Vec<CinemaTorrentItem>,
    pub has_good_quality: bool,
    pub has_only_cam: bool,
    pub has_ptbr_audio: bool,
    pub quality_summary_pt: String,
    pub quality_summary_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaHubDetail {
    pub media: CinemaMediaItem,
    pub synopsis_pt: String,
    pub synopsis_en: String,
    pub awards: Option<String>,
    pub country: Option<String>,
    pub cast: Vec<CinemaCastMember>,
    pub reviews: Vec<CinemaReviewItem>,
    pub sequels: Vec<CinemaRelatedTitle>,
    pub stills: Vec<String>,
    pub episodes: Vec<CinemaSeriesEpisode>,
    pub seasons: Vec<u32>,
    pub torrents: Vec<CinemaTorrentItem>,
    pub has_good_quality: bool,
    pub has_only_cam: bool,
    pub has_ptbr_audio: bool,
    pub quality_summary_pt: String,
    pub quality_summary_en: String,
}

#[derive(Debug, Deserialize)]
struct CinemetaCatalogResp {
    #[serde(default)]
    metas: Vec<CinemetaMeta>,
}

#[derive(Debug, Deserialize)]
struct CinemetaMetaResp {
    meta: Option<CinemetaMeta>,
}

#[derive(Debug, Deserialize, Default)]
struct CinemetaMeta {
    #[serde(default)]
    id: String,
    #[serde(default)]
    imdb_id: Option<String>,
    #[serde(rename = "type", default)]
    media_type: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    poster: Option<String>,
    #[serde(default)]
    logo: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(rename = "imdbRating", default)]
    imdb_rating: Option<String>,
    #[serde(default)]
    year: Option<serde_json::Value>,
    #[serde(rename = "releaseInfo", default)]
    release_info: Option<String>,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    awards: Option<String>,
    #[serde(default)]
    country: Option<String>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    genre: Option<Vec<String>>,
    #[serde(default)]
    director: Option<Vec<String>>,
    #[serde(default)]
    cast: Option<Vec<String>>,
    #[serde(rename = "trailerStreams", default)]
    trailer_streams: Option<Vec<CinemetaTrailer>>,
    #[serde(default)]
    videos: Option<Vec<CinemetaVideo>>,
}

#[derive(Debug, Deserialize)]
struct CinemetaTrailer {
    #[serde(rename = "ytId", default)]
    yt_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CinemetaVideo {
    #[serde(default)]
    season: Option<u32>,
    #[serde(default)]
    episode: Option<u32>,
    #[serde(default)]
    number: Option<u32>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    released: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ImdbSuggestResp {
    #[serde(default)]
    d: Vec<ImdbSuggestItem>,
}

#[derive(Debug, Deserialize)]
struct ImdbSuggestItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    l: String,
    #[serde(default)]
    qid: Option<String>,
    #[serde(default)]
    y: Option<u32>,
    #[serde(default)]
    i: Option<ImdbSuggestImg>,
}

#[derive(Debug, Deserialize)]
struct ImdbSuggestImg {
    #[serde(rename = "imageUrl", default)]
    image_url: String,
}

#[derive(Debug, Clone)]
struct ImdbEnrichRow {
    title_pt: Option<String>,
    title_original: Option<String>,
    rating: Option<String>,
    vote_count: Option<u64>,
    metascore: Option<u32>,
    plot_pt: Option<String>,
    genres_pt: Vec<String>,
    primary_poster: Option<String>,
    release_date_iso: Option<String>,
    release_date_pt: Option<String>,
    release_date_en: Option<String>,
    is_unreleased: bool,
}

fn imdb_gql_headers(req: reqwest::RequestBuilder, lang: &str) -> reqwest::RequestBuilder {
    let is_en = lang.eq_ignore_ascii_case("en");
    req.header("Content-Type", "application/json")
        .header("User-Agent", BROWSER_UA)
        .header("Origin", "https://www.imdb.com")
        .header("Referer", "https://www.imdb.com/")
        .header("x-imdb-client-name", "imdb-web-next-localized")
        .header("x-imdb-user-country", if is_en { "US" } else { "BR" })
        .header("x-imdb-user-language", if is_en { "en-US" } else { "pt-BR" })
}

fn metahub_poster(tt: &str) -> String {
    format!("https://images.metahub.space/poster/small/{tt}/img")
}

/// Uses lightweight HD `/medium/` backdrops (~90 KB, same weight as AniList banners)
/// instead of heavy 4K `/large/` (~2-3 MB) so scrolling stays 60fps smooth with zero GPU flicker.
fn metahub_backdrop_hd(tt: &str) -> String {
    format!("https://images.metahub.space/background/medium/{tt}/img")
}

fn metahub_logo(tt: &str) -> String {
    format!("https://images.metahub.space/logo/medium/{tt}/img")
}

fn extract_year_str(
    year: &Option<serde_json::Value>,
    release_info: &Option<String>,
) -> Option<String> {
    if let Some(v) = year {
        if let Some(s) = v.as_str()
            && !s.trim().is_empty()
        {
            return Some(s.trim().to_string());
        }
        if let Some(n) = v.as_u64() {
            return Some(n.to_string());
        }
    }
    release_info
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn map_cinemeta_item(meta: CinemetaMeta) -> Option<CinemaMediaItem> {
    let tt = meta
        .imdb_id
        .filter(|s| s.starts_with("tt"))
        .unwrap_or(meta.id);
    if !tt.starts_with("tt") || meta.name.trim().is_empty() {
        return None;
    }

    let media_type = if meta.media_type.eq_ignore_ascii_case("series") {
        "series".to_string()
    } else {
        "movie".to_string()
    };

    let genres = meta
        .genres
        .or(meta.genre)
        .unwrap_or_default()
        .into_iter()
        .filter(|g| !g.trim().is_empty())
        .collect::<Vec<_>>();

    let poster_url = meta
        .poster
        .filter(|p| !p.trim().is_empty())
        .map(|p| resize_imdb_image(&p, 600))
        .unwrap_or_else(|| metahub_poster(&tt));

    let backdrop_url = Some(metahub_backdrop_hd(&tt));
    let logo_url = meta
        .logo
        .filter(|l| !l.trim().is_empty())
        .or_else(|| Some(metahub_logo(&tt)));

    let rating = meta
        .imdb_rating
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty() && r != "0" && r != "0.0");

    let trailer_url = meta
        .trailer_streams
        .and_then(|mut list| list.drain(..).find_map(|t| t.yt_id))
        .map(|yt| format!("https://www.youtube.com/watch?v={yt}"));

    let year = extract_year_str(&meta.year, &meta.release_info);
    let director = meta
        .director
        .and_then(|d| d.into_iter().next())
        .filter(|s| !s.trim().is_empty());

    Some(CinemaMediaItem {
        imdb_url: format!("https://www.imdb.com/pt/title/{tt}/"),
        imdb_id: tt,
        media_type,
        title_pt: meta.name.trim().to_string(),
        title_original: meta.name.trim().to_string(),
        year,
        runtime: meta.runtime.filter(|r| !r.trim().is_empty()),
        imdb_rating: rating,
        vote_count: None,
        metascore: None,
        poster_url,
        backdrop_url,
        logo_url,
        synopsis: meta.description.filter(|d| !d.trim().is_empty()),
        genres,
        director,
        trailer_url,
        source_site: None,
        source_page_url: None,
        upload_badge: None,
        upload_season: None,
        release_date_iso: None,
        release_date_pt: None,
        release_date_en: None,
        is_unreleased: false,
    })
}

async fn batch_enrich_imdb_localized(
    client: &Client,
    ids: &[String],
    lang: &str,
) -> HashMap<String, ImdbEnrichRow> {
    let mut map = HashMap::new();
    if ids.is_empty() {
        return map;
    }

    let query = r#"query($ids: [ID!]!) {
      titles(ids: $ids) {
        id
        titleText { text }
        originalTitleText { text }
        ratingsSummary { aggregateRating voteCount }
        metacritic { metascore { score } }
        genres { genres { text } }
        plot { plotText { plainText } }
        releaseDate { day month year }
        primaryImage { url }
      }
    }"#;

    let payload = json!({
        "query": query,
        "variables": { "ids": ids }
    });

    let Ok(resp) = imdb_gql_headers(client.post(IMDB_GQL_URL), lang)
        .json(&payload)
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return map;
    };

    if !resp.status().is_success() {
        return map;
    }

    let Ok(body) = resp.json::<serde_json::Value>().await else {
        return map;
    };

    let Some(arr) = body
        .get("data")
        .and_then(|d| d.get("titles"))
        .and_then(|t| t.as_array())
    else {
        return map;
    };

    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let title_pt = item
            .pointer("/titleText/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let title_original = item
            .pointer("/originalTitleText/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let rating = item
            .pointer("/ratingsSummary/aggregateRating")
            .and_then(|v| v.as_f64())
            .filter(|&r| r > 0.0)
            .map(|r| format!("{r:.1}"));
        let vote_count = item
            .pointer("/ratingsSummary/voteCount")
            .and_then(|v| v.as_u64());
        let metascore = item
            .pointer("/metacritic/metascore/score")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let plot_pt = item
            .pointer("/plot/plotText/plainText")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let genres_pt = item
            .pointer("/genres/genres")
            .and_then(|v| v.as_array())
            .map(|gs| {
                gs.iter()
                    .filter_map(|g| g.get("text").and_then(|t| t.as_str()))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let primary_poster = item
            .pointer("/primaryImage/url")
            .and_then(|v| v.as_str())
            .map(|u| resize_imdb_image(u, 600));
        let (release_date_iso, release_date_pt, release_date_en, is_unreleased) =
            match extract_gql_release_info(item) {
                Some((iso, pt, en, fut)) => (Some(iso), Some(pt), Some(en), fut),
                None => (None, None, None, false),
            };

        map.insert(
            id.to_string(),
            ImdbEnrichRow {
                title_pt,
                title_original,
                rating,
                vote_count,
                metascore,
                plot_pt,
                genres_pt,
                primary_poster,
                release_date_iso,
                release_date_pt,
                release_date_en,
                is_unreleased,
            },
        );
    }

    map
}

fn apply_imdb_enrichment(items: &mut [CinemaMediaItem], map: &HashMap<String, ImdbEnrichRow>) {
    for item in items.iter_mut() {
        if let Some(row) = map.get(&item.imdb_id) {
            if let Some(t) = &row.title_pt {
                item.title_pt = t.clone();
            }
            if let Some(orig) = &row.title_original {
                item.title_original = orig.clone();
            }
            if row.rating.is_some() {
                item.imdb_rating = row.rating.clone();
            }
            if row.vote_count.is_some() {
                item.vote_count = row.vote_count;
            }
            if row.metascore.is_some() {
                item.metascore = row.metascore;
            }
            if let Some(plot) = &row.plot_pt {
                item.synopsis = Some(plot.clone());
            }
            if !row.genres_pt.is_empty() {
                item.genres = row.genres_pt.clone();
            }
            if let Some(poster) = &row.primary_poster {
                item.poster_url = poster.clone();
            }
            if let Some(iso) = &row.release_date_iso {
                item.release_date_iso = Some(iso.clone());
                if item.media_type == "movie" || row.is_unreleased {
                    item.release_date_pt = row.release_date_pt.clone();
                    item.release_date_en = row.release_date_en.clone();
                }
            }
            if row.is_unreleased {
                item.is_unreleased = true;
            }
        }
    }
}

async fn fetch_cinemeta_list(client: &Client, url: &str) -> Vec<CinemaMediaItem> {
    let Ok(resp) = client
        .get(url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<CinemetaCatalogResp>().await else {
        return Vec::new();
    };
    parsed.metas.into_iter().filter_map(map_cinemeta_item).collect()
}

async fn search_imdb_suggest(client: &Client, query: &str) -> Vec<CinemaMediaItem> {
    let encoded = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect::<String>();
    let url = format!("{IMDB_SUGGEST_BASE}/{encoded}.json");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(6))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<ImdbSuggestResp>().await else {
        return Vec::new();
    };

    parsed
        .d
        .into_iter()
        .filter(|item| item.id.starts_with("tt"))
        .filter_map(|item| {
            let qid = item.qid.as_deref().unwrap_or("movie");
            let media_type = if qid.eq_ignore_ascii_case("tvSeries")
                || qid.eq_ignore_ascii_case("tvMiniSeries")
            {
                "series"
            } else if qid.eq_ignore_ascii_case("movie") || qid.eq_ignore_ascii_case("tvMovie") {
                "movie"
            } else {
                return None;
            };
            let poster = item
                .i
                .map(|im| resize_imdb_image(&im.image_url, 600))
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| metahub_poster(&item.id));
            Some(CinemaMediaItem {
                imdb_url: format!("https://www.imdb.com/pt/title/{}/", item.id),
                backdrop_url: Some(metahub_backdrop_hd(&item.id)),
                logo_url: Some(metahub_logo(&item.id)),
                imdb_id: item.id,
                media_type: media_type.to_string(),
                title_pt: item.l.clone(),
                title_original: item.l,
                year: item.y.map(|y| y.to_string()),
                runtime: None,
                imdb_rating: None,
                vote_count: None,
                metascore: None,
                poster_url: poster,
                synopsis: None,
                genres: Vec::new(),
                director: None,
                trailer_url: None,
                source_site: None,
                source_page_url: None,
                upload_badge: None,
                upload_season: None,
                release_date_iso: None,
                release_date_pt: None,
                release_date_en: None,
                is_unreleased: false,
            })
        })
        .collect()
}

pub async fn fetch_cinema_catalog(
    client: &Client,
    feed: &str,
    search: Option<&str>,
    genre: Option<&str>,
    page: u32,
    lang: &str,
) -> AppResult<CinemaCatalogResponse> {
    let is_en = lang.eq_ignore_ascii_case("en");
    let active_page = page.clamp(1, 50);
    let clean_search = search.map(str::trim).filter(|s| s.len() >= 2);
    let clean_genre = genre
        .map(str::trim)
        .filter(|g| !g.is_empty() && *g != "Todos");

    let cache_key = format!(
        "{}:{}:{}:{}:{}",
        feed,
        clean_search.unwrap_or(""),
        clean_genre.unwrap_or(""),
        active_page,
        lang
    );
    if let Ok(guard) = catalog_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < CATALOG_CACHE_TTL
    {
        return Ok(cached.clone());
    }

    // Chronological Daily Aired TV Episodes going backwards from Today (2 days per page, up to 50 pages!)
    if clean_search.is_none() && feed == "recent_aired" {
        let today = (Utc::now() - chrono::Duration::hours(3)).date_naive();
        let day_offset_a = ((active_page - 1) * 2) as i64;
        let day_offset_b = day_offset_a + 1;
        let date_a = today - chrono::Duration::days(day_offset_a);
        let date_b = today - chrono::Duration::days(day_offset_b);

        let fetch_day = |d: chrono::NaiveDate| {
            let http = client.clone();
            let iso = d.format("%Y-%m-%d").to_string();
            async move {
                let url = format!("https://api.tvmaze.com/schedule?country=US&date={iso}");
                let resp = http
                    .get(&url)
                    .header("User-Agent", BROWSER_UA)
                    .timeout(Duration::from_secs(8))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let arr = resp.json::<Vec<serde_json::Value>>().await.ok()?;
                Some((d, arr))
            }
        };

        let (res_a, res_b) = tokio::join!(fetch_day(date_a), fetch_day(date_b));
        let mut items: Vec<CinemaMediaItem> = Vec::new();
        let mut seen_tt = HashSet::new();

        for (d, arr) in [res_a, res_b].into_iter().flatten() {
            let diff = (today - d).num_days();
            let day_label = if diff == 0 {
                if is_en { "Today".to_string() } else { "Hoje".to_string() }
            } else if diff == 1 {
                if is_en { "Yesterday".to_string() } else { "Ontem".to_string() }
            } else {
                d.format("%d/%m").to_string()
            };

            for ep in arr {
                let Some(show) = ep.get("show") else {
                    continue;
                };
                let show_type = show.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if matches!(show_type, "News" | "Talk Show" | "Game Show" | "Sports") {
                    continue;
                }
                let Some(imdb_id) = show
                    .pointer("/externals/imdb")
                    .and_then(|v| v.as_str())
                    .filter(|id| id.starts_with("tt"))
                else {
                    continue;
                };
                if !seen_tt.insert(imdb_id.to_string()) {
                    continue;
                }
                let name = show
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let genres: Vec<String> = show
                    .get("genres")
                    .and_then(|v| v.as_array())
                    .map(|g| {
                        g.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(fg) = clean_genre
                    && !genres.iter().any(|g| g.eq_ignore_ascii_case(fg))
                {
                    continue;
                }
                let season = ep.get("season").and_then(|v| v.as_u64()).map(|n| n as u32);
                let ep_num = ep.get("number").and_then(|v| v.as_u64()).map(|n| n as u32);
                let badge = match (season, ep_num) {
                    (Some(s), Some(e)) => format!("S{s:02}E{e:02} · {day_label}"),
                    (Some(s), None) => format!("T{s} · {day_label}"),
                    _ => day_label.clone(),
                };
                let poster = show
                    .pointer("/image/medium")
                    .or_else(|| show.pointer("/image/original"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let rating = show
                    .pointer("/rating/average")
                    .and_then(|v| v.as_f64())
                    .map(|r| format!("{r:.1}"));
                let year = show
                    .get("premiered")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.get(0..4))
                    .map(str::to_string);

                items.push(CinemaMediaItem {
                    imdb_id: imdb_id.to_string(),
                    imdb_url: if is_en {
                        format!("https://www.imdb.com/title/{imdb_id}/")
                    } else {
                        format!("https://www.imdb.com/pt/title/{imdb_id}/")
                    },
                    media_type: "series".to_string(),
                    title_pt: name.clone(),
                    title_original: name,
                    year,
                    runtime: None,
                    imdb_rating: rating,
                    vote_count: None,
                    metascore: None,
                    poster_url: poster,
                    backdrop_url: None,
                    logo_url: None,
                    synopsis: None,
                    genres,
                    director: None,
                    trailer_url: None,
                    source_site: None,
                    source_page_url: None,
                    upload_badge: Some(badge),
                    upload_season: season,
                    release_date_iso: Some(d.format("%Y-%m-%d").to_string()),
                    release_date_pt: Some(format!("Lançado: {day_label}")),
                    release_date_en: Some(format!("Aired: {day_label}")),
                    is_unreleased: false,
                });
            }
        }

        items.truncate(30);
        let ids: Vec<String> = items.iter().map(|i| i.imdb_id.clone()).collect();
        let enriched = batch_enrich_imdb_localized(client, &ids, lang).await;
        apply_imdb_enrichment(&mut items, &enriched);
        items.retain(|i| !i.title_pt.is_empty());

        let response = CinemaCatalogResponse {
            feed: feed.to_string(),
            title: if is_en {
                format!(
                    "Episodes Aired ({} – {}) · Page {active_page}",
                    date_b.format("%b %d"),
                    date_a.format("%b %d")
                )
            } else {
                format!(
                    "Episódios Lançados ({} a {}) · Página {active_page}",
                    date_b.format("%d/%m"),
                    date_a.format("%d/%m")
                )
            },
            subtitle: if is_en {
                "Daily TV episodes going backwards from today — browse pages for previous days"
                    .to_string()
            } else {
                "Episódios lançados hoje em ordem para trás — navegue pelas páginas para dias anteriores"
                    .to_string()
            },
            page: active_page,
            has_next_page: active_page < 50,
            hero_items: Vec::new(),
            items,
        };

        if !response.items.is_empty()
            && let Ok(mut guard) = catalog_cache().lock()
        {
            if guard.len() > 48 {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), response.clone()));
        }
        return Ok(response);
    }

    if clean_search.is_none() && feed == "recent_uploads" {
        let (uploads, has_next_page) =
            fetch_recent_torrent_uploads(client, active_page, lang).await;

        struct UploadResolveTarget {
            norm: String,
            title: String,
            year: Option<String>,
            mtype: String,
            apache_url: Option<String>,
        }
        let mut tt_by_norm: HashMap<String, String> = HashMap::new();
        let mut unique_targets: Vec<UploadResolveTarget> = Vec::new();
        let mut seen_norm = HashSet::new();
        for u in &uploads {
            let norm = normalize_search_text(&u.clean_title);
            if let Some(ref pre_tt) = u.pre_imdb_id
                && pre_tt.starts_with("tt")
            {
                tt_by_norm.insert(norm.clone(), pre_tt.clone());
                seen_norm.insert(norm);
                continue;
            }
            if norm.len() >= 2 && seen_norm.insert(norm.clone()) {
                let apache_url = (u.source_site == "ApacheTorrents").then(|| u.page_url.clone());
                unique_targets.push(UploadResolveTarget {
                    norm,
                    title: u.clean_title.clone(),
                    year: u.year.clone(),
                    mtype: u.media_type.clone(),
                    apache_url,
                });
            }
        }

        let resolved_pairs: Vec<(String, Option<String>)> = stream::iter(unique_targets)
            .map(|target| async move {
                let UploadResolveTarget {
                    norm,
                    title,
                    year,
                    mtype,
                    apache_url,
                } = target;
                let mut tt: Option<String> = None;

                if let Some(ref url) = apache_url {
                    let info = fetch_direct_page_details(client, "ApacheTorrents", url).await;
                    if info.imdb_id.as_deref().is_some_and(|id| id.starts_with("tt")) {
                        tt = info.imdb_id;
                    }
                }

                if tt.is_none() {
                    let hits = tokio::time::timeout(
                        Duration::from_millis(2200),
                        search_imdb_suggest(client, &title),
                    )
                    .await
                    .unwrap_or_default();
                    let want_year = year.as_deref().and_then(|y| y.parse::<i32>().ok());
                    let best = hits
                        .into_iter()
                        .filter(|h| h.imdb_id.starts_with("tt"))
                        .map(|h| {
                            let mut score: i32 = 0;
                            let nh = normalize_search_text(&h.title_pt);
                            if nh == norm {
                                score += 90;
                            } else if nh.contains(&norm) || norm.contains(&nh) {
                                score += 45;
                            }
                            if h.media_type.eq_ignore_ascii_case(&mtype) {
                                score += 25;
                            }
                            if let (Some(wy), Some(hy)) = (
                                want_year,
                                h.year.as_deref().and_then(|y| y.parse::<i32>().ok()),
                            ) {
                                let diff = (wy - hy).abs();
                                if diff == 0 {
                                    score += 40;
                                } else if diff == 1 {
                                    score += 20;
                                } else if diff > 4 {
                                    score -= 40;
                                }
                            }
                            (score, h.imdb_id)
                        })
                        .filter(|(s, _)| *s >= 55)
                        .max_by_key(|(s, _)| *s);
                    if let Some((_, best_tt)) = best {
                        tt = Some(best_tt);
                    }
                }

                (norm, tt)
            })
            .buffer_unordered(14)
            .collect()
            .await;

        for (norm, tt) in resolved_pairs {
            if let Some(id) = tt {
                tt_by_norm.insert(norm, id);
            }
        }

        let unique_tts: Vec<String> = tt_by_norm
            .values()
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let enriched_map = batch_enrich_imdb_localized(client, &unique_tts, lang).await;

        let mut items: Vec<CinemaMediaItem> = uploads
            .into_iter()
            .map(|u| {
                let norm = normalize_search_text(&u.clean_title);
                let resolved_tt = u
                    .pre_imdb_id
                    .clone()
                    .or_else(|| tt_by_norm.get(&norm).cloned());
                let mut item = CinemaMediaItem {
                    imdb_id: resolved_tt.clone().unwrap_or_else(|| u.id.clone()),
                    imdb_url: resolved_tt
                        .as_deref()
                        .map(|tt| {
                            if is_en {
                                format!("https://www.imdb.com/title/{tt}/")
                            } else {
                                format!("https://www.imdb.com/pt/title/{tt}/")
                            }
                        })
                        .unwrap_or_else(|| u.page_url.clone()),
                    media_type: u.media_type,
                    title_pt: u.clean_title.clone(),
                    title_original: u.clean_title,
                    year: u.year,
                    runtime: None,
                    imdb_rating: u.imdb_rating,
                    vote_count: None,
                    metascore: None,
                    poster_url: u.poster_url.clone(),
                    backdrop_url: resolved_tt
                        .as_deref()
                        .map(metahub_backdrop_hd)
                        .or(Some(u.poster_url)),
                    logo_url: resolved_tt.as_deref().map(metahub_logo),
                    synopsis: None,
                    genres: Vec::new(),
                    director: None,
                    trailer_url: None,
                    source_site: Some(u.source_site),
                    source_page_url: Some(u.page_url),
                    upload_badge: u.upload_badge,
                    upload_season: u.season,
                    release_date_iso: None,
                    release_date_pt: None,
                    release_date_en: None,
                    is_unreleased: false,
                };
                if let Some(ref tt) = resolved_tt
                    && let Some(row) = enriched_map.get(tt)
                {
                    if let Some(ref t) = row.title_pt {
                        item.title_pt = t.clone();
                    }
                    if let Some(ref orig) = row.title_original {
                        item.title_original = orig.clone();
                    }
                    if row.rating.is_some() {
                        item.imdb_rating = row.rating.clone();
                    }
                    if row.vote_count.is_some() {
                        item.vote_count = row.vote_count;
                    }
                    if row.metascore.is_some() {
                        item.metascore = row.metascore;
                    }
                    if let Some(ref plot) = row.plot_pt {
                        item.synopsis = Some(plot.clone());
                    }
                    if !row.genres_pt.is_empty() {
                        item.genres = row.genres_pt.clone();
                    }
                    if let Some(ref poster) = row.primary_poster {
                        item.poster_url = poster.clone();
                    }
                    if let Some(ref iso) = row.release_date_iso {
                        item.release_date_iso = Some(iso.clone());
                        if item.media_type == "movie" || row.is_unreleased {
                            item.release_date_pt = row.release_date_pt.clone();
                            item.release_date_en = row.release_date_en.clone();
                        }
                    }
                    if row.is_unreleased {
                        item.is_unreleased = true;
                    }
                }
                item
            })
            .collect();

        items.retain(|i| !i.title_pt.is_empty());

        let response = CinemaCatalogResponse {
            feed: feed.to_string(),
            title: if is_en {
                format!("Recent Uploads Synced with IMDb · Page {active_page}")
            } else {
                format!("Uploads Recentes Sincronizados com IMDb · Página {active_page}")
            },
            subtitle: if is_en {
                "English-first recent releases synced with IMDb (YTS, EZTV & StarckFilmes)".to_string()
            } else {
                "Já sincronizados com IMDb PT-BR · ApacheTorrents, StarckFilmes, BaixeTorrentHD, TorrentFilmesHD e UniversoTorrent".to_string()
            },
            page: active_page,
            has_next_page,
            hero_items: Vec::new(),
            items,
        };

        if !response.items.is_empty()
            && let Ok(mut guard) = catalog_cache().lock()
        {
            if guard.len() > 48 {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), response.clone()));
        }

        return Ok(response);
    }

    let skip = active_page.saturating_sub(1) * 24;
    let has_next_page;

    let mut items: Vec<CinemaMediaItem> = if let Some(q) = clean_search {
        let enc_q = url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>();
        let m_url = format!("{CINEMETA_BASE}/catalog/movie/top/search={enc_q}.json");
        let s_url = format!("{CINEMETA_BASE}/catalog/series/top/search={enc_q}.json");
        let (imdb_hits, m_hits, s_hits) = tokio::join!(
            search_imdb_suggest(client, q),
            fetch_cinemeta_list(client, &m_url),
            fetch_cinemeta_list(client, &s_url),
        );

        let mut seen = HashSet::new();
        let mut merged = Vec::new();
        for item in imdb_hits.into_iter().chain(m_hits).chain(s_hits) {
            if seen.insert(item.imdb_id.clone()) {
                merged.push(item);
            }
        }
        let total_found = merged.len();
        let start = (skip as usize).min(total_found);
        has_next_page = start + 24 < total_found;
        merged.into_iter().skip(start).take(24).collect()
    } else if let Some(g) = clean_genre {
        let enc_g = url::form_urlencoded::byte_serialize(g.as_bytes()).collect::<String>();
        let is_series_feed = feed == "series_popular" || feed == "series_top";
        let mtype = if is_series_feed { "series" } else { "movie" };
        let url = if skip > 0 {
            format!("{CINEMETA_BASE}/catalog/{mtype}/top/genre={enc_g}&skip={skip}.json")
        } else {
            format!("{CINEMETA_BASE}/catalog/{mtype}/top/genre={enc_g}.json")
        };
        let mut list = fetch_cinemeta_list(client, &url).await;
        has_next_page = list.len() > 24 && active_page < 40;
        list.truncate(24);
        list
    } else {
        match feed {
            "releases" => {
                let year_url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/movie/year/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/movie/year.json")
                };
                let top_url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/movie/top/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/movie/top.json")
                };
                let (m_year, m_top) = tokio::join!(
                    fetch_cinemeta_list(client, &year_url),
                    fetch_cinemeta_list(client, &top_url),
                );
                let mut seen = HashSet::new();
                let mut merged = Vec::new();
                for item in m_top.into_iter().take(12).chain(m_year) {
                    if seen.insert(item.imdb_id.clone()) {
                        merged.push(item);
                    }
                }
                has_next_page = merged.len() > 24 && active_page < 40;
                merged.truncate(24);
                merged
            }
            "series_popular" => {
                let url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/series/top/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/series/top.json")
                };
                let mut list = fetch_cinemeta_list(client, &url).await;
                has_next_page = list.len() > 24 && active_page < 40;
                list.truncate(24);
                list
            }
            "movies_top" => {
                let url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/movie/imdbRating/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/movie/imdbRating.json")
                };
                let mut list = fetch_cinemeta_list(client, &url).await;
                has_next_page = list.len() > 24 && active_page < 40;
                list.truncate(24);
                list
            }
            "series_top" => {
                let url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/series/imdbRating/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/series/imdbRating.json")
                };
                let mut list = fetch_cinemeta_list(client, &url).await;
                has_next_page = list.len() > 24 && active_page < 40;
                list.truncate(24);
                list
            }
            _ => {
                let url = if skip > 0 {
                    format!("{CINEMETA_BASE}/catalog/movie/top/skip={skip}.json")
                } else {
                    format!("{CINEMETA_BASE}/catalog/movie/top.json")
                };
                let mut list = fetch_cinemeta_list(client, &url).await;
                has_next_page = list.len() > 24 && active_page < 40;
                list.truncate(24);
                list
            }
        }
    };

    let ids: Vec<String> = items.iter().map(|i| i.imdb_id.clone()).collect();
    let enriched = batch_enrich_imdb_localized(client, &ids, lang).await;
    apply_imdb_enrichment(&mut items, &enriched);
    items.retain(|i| !i.title_pt.is_empty());

    let hero_items: Vec<CinemaMediaItem> = items
        .iter()
        .filter(|i| i.backdrop_url.is_some() && i.synopsis.is_some())
        .take(6)
        .cloned()
        .collect();

    let (title, subtitle) = if let Some(q) = clean_search {
        (
            if is_en {
                format!("IMDb results for \"{q}\"")
            } else {
                format!("Resultados IMDb para \"{q}\"")
            },
            if is_en {
                "Movies & Series synced live with IMDb + multi-source torrents".to_string()
            } else {
                "Filmes e Séries sincronizados com IMDb PT-BR + múltiplas fontes torrent"
                    .to_string()
            },
        )
    } else {
        match feed {
            "releases" => (
                if is_en {
                    "Latest Releases & Cinema"
                } else {
                    "Lançamentos e Estreias no Cinema"
                }
                .to_string(),
                if is_en {
                    "New releases with live IMDb scores and CAM vs Official quality verification"
                } else {
                    "Novidades sincronizadas com IMDb PT-BR e verificação de qualidade Oficial vs CAM"
                }
                .to_string(),
            ),
            "series_popular" => (
                if is_en {
                    "Trending TV Series"
                } else {
                    "Séries em Alta no IMDb"
                }
                .to_string(),
                if is_en {
                    "Popular series with seasons, episodes, IMDb ratings, and auto English subtitles"
                } else {
                    "Séries populares com temporadas, episódios, notas do IMDb e legendas PT-BR automáticas"
                }
                .to_string(),
            ),
            "movies_top" => (
                if is_en {
                    "Top Rated Movies on IMDb"
                } else {
                    "Filmes Mais Bem Avaliados no IMDb"
                }
                .to_string(),
                if is_en {
                    "Acclaimed cinema ranked by IMDb audience score"
                } else {
                    "Obras aclamadas pela nota oficial do IMDb"
                }
                .to_string(),
            ),
            "series_top" => (
                if is_en {
                    "Top Rated Series on IMDb"
                } else {
                    "Séries Mais Bem Avaliadas no IMDb"
                }
                .to_string(),
                if is_en {
                    "Highest-rated television series on IMDb"
                } else {
                    "As séries mais bem avaliadas no IMDb"
                }
                .to_string(),
            ),
            _ => (
                if is_en {
                    "Trending Movies Now"
                } else {
                    "Filmes em Alta Agora"
                }
                .to_string(),
                if is_en {
                    "Synced live with IMDb — scores, reviews, sequels & verified torrents"
                } else {
                    "Sincronizado com IMDb PT-BR — notas, comentários, sequências e torrents verificados"
                }
                .to_string(),
            ),
        }
    };

    let response = CinemaCatalogResponse {
        feed: feed.to_string(),
        title,
        subtitle,
        page: active_page,
        has_next_page,
        hero_items: if active_page == 1 { hero_items } else { Vec::new() },
        items,
    };

    if !response.items.is_empty()
        && let Ok(mut guard) = catalog_cache().lock()
    {
        if guard.len() > 32 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), response.clone()));
    }

    Ok(response)
}

/// Fetches lightweight HD cinema backdrops (~90 KB each, matching anime sky banners) for smooth scrolling.
pub async fn fetch_cinema_wallpapers(client: &Client, lang: &str) -> AppResult<Vec<WallpaperItem>> {
    if let Ok(guard) = wallpaper_cache().lock()
        && let Some((ts, cached)) = guard.get(lang)
        && ts.elapsed() < WALLPAPER_CACHE_TTL
    {
        return Ok(cached.clone());
    }

    let mut items =
        fetch_cinemeta_list(client, &format!("{CINEMETA_BASE}/catalog/movie/top.json")).await;
    items.truncate(12);
    let ids: Vec<String> = items.iter().map(|i| i.imdb_id.clone()).collect();
    let enriched = batch_enrich_imdb_localized(client, &ids, lang).await;
    apply_imdb_enrichment(&mut items, &enriched);

    let wallpapers: Vec<WallpaperItem> = items
        .into_iter()
        .map(|m| WallpaperItem {
            id: m.imdb_id.clone(),
            title: m.title_pt.clone(),
            subtitle: if m.title_original != m.title_pt {
                Some(m.title_original)
            } else {
                m.year
            },
            image_url: metahub_backdrop_hd(&m.imdb_id),
            cover_url: m.poster_url,
            mal_id: None,
            matched_slug: Some(m.media_type),
            score: m.imdb_rating,
        })
        .collect();

    if !wallpapers.is_empty()
        && let Ok(mut guard) = wallpaper_cache().lock()
    {
        guard.insert(lang.to_string(), (Instant::now(), wallpapers.clone()));
    }

    Ok(wallpapers)
}

fn map_relation_label(cat_id: &str) -> (&'static str, &'static str) {
    match cat_id {
        "follows" => ("Filme Anterior", "Prequel / Previous"),
        "followed_by" => ("Continuação", "Sequel"),
        "spin_off" => ("Spin-off / Derivado", "Spin-off"),
        "remake_of" => ("Remake de", "Remake of"),
        "remade_as" => ("Nova Versão", "Remade as"),
        _ => ("Relacionado", "Related"),
    }
}

fn parse_related_node(node: &serde_json::Value) -> Option<CinemaMediaItem> {
    let tt = node.get("id")?.as_str()?;
    if !tt.starts_with("tt") {
        return None;
    }
    let title_pt = node
        .pointer("/titleText/text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let title_original = node
        .pointer("/originalTitleText/text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| title_pt.clone());
    let is_series = node
        .pointer("/titleType/isSeries")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let year = node
        .pointer("/releaseYear/year")
        .and_then(|v| v.as_u64())
        .map(|y| y.to_string());
    let imdb_rating = node
        .pointer("/ratingsSummary/aggregateRating")
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0)
        .map(|r| format!("{r:.1}"));
    let poster_url = node
        .pointer("/primaryImage/url")
        .and_then(|v| v.as_str())
        .map(|u| resize_imdb_image(u, 600))
        .unwrap_or_else(|| metahub_poster(tt));
    let (release_date_iso, release_date_pt, release_date_en, is_unreleased) =
        match extract_gql_release_info(node) {
            Some((iso, pt, en, fut)) => (Some(iso), Some(pt), Some(en), fut),
            None => (None, None, None, false),
        };

    Some(CinemaMediaItem {
        imdb_id: tt.to_string(),
        imdb_url: format!("https://www.imdb.com/pt/title/{tt}/"),
        media_type: if is_series { "series" } else { "movie" }.to_string(),
        title_pt,
        title_original,
        year,
        runtime: None,
        imdb_rating,
        vote_count: None,
        metascore: None,
        poster_url,
        backdrop_url: Some(metahub_backdrop_hd(tt)),
        logo_url: Some(metahub_logo(tt)),
        synopsis: None,
        genres: Vec::new(),
        director: None,
        trailer_url: None,
        source_site: None,
        source_page_url: None,
        upload_badge: None,
        upload_season: None,
        release_date_iso,
        release_date_pt,
        release_date_en,
        is_unreleased,
    })
}

/// Fast ~0.5s IMDb PT-BR metadata fetch (title, rating, votes, Metascore, synopsis, cast,
/// translated IMDb reviews, movie sequels/franchise connections, and TV series episodes).
/// Decoupled from torrent search so the Cinema modal opens instantaneously!
pub async fn fetch_cinema_meta(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    imdb_id: &str,
    media_type: &str,
    lang: &str,
) -> AppResult<CinemaMetaDetail> {
    let clean_id = imdb_id.trim();
    if !clean_id.starts_with("tt") {
        return Err(AppError::Validation("IMDb ID inválido".into()));
    }
    let norm_type = if media_type.eq_ignore_ascii_case("series") {
        "series"
    } else {
        "movie"
    };

    let cache_key = format!("{clean_id}:{norm_type}:{lang}");
    if let Ok(guard) = meta_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < META_CACHE_TTL
    {
        return Ok(cached.clone());
    }

    let gql_query = r#"query($id: ID!) {
      title(id: $id) {
        id
        titleText { text }
        originalTitleText { text }
        titleType { id isSeries }
        releaseYear { year endYear }
        releaseDate { day month year }
        runtime { seconds }
        ratingsSummary { aggregateRating voteCount }
        metacritic { metascore { score } }
        genres { genres { text } }
        plot { plotText { plainText } }
        primaryImage { url }
        images(first: 6) {
          edges {
            node { url width height }
          }
        }
        principalCredits(filter: { categories: ["cast", "director"] }) {
          category { id }
          credits {
            name {
              id
              nameText { text }
              primaryImage { url }
            }
          }
        }
        connections(first: 10, filter: { categories: ["follows", "followed_by", "spin_off", "remake_of", "remade_as"] }) {
          edges {
            node {
              category { id }
              associatedTitle {
                id
                titleText { text }
                originalTitleText { text }
                titleType { isSeries }
                releaseYear { year }
                releaseDate { day month year }
                ratingsSummary { aggregateRating }
                primaryImage { url }
              }
            }
          }
        }
        moreLikeThisTitles(first: 6) {
          edges {
            node {
              id
              titleText { text }
              originalTitleText { text }
              titleType { isSeries }
              releaseYear { year }
              ratingsSummary { aggregateRating }
              primaryImage { url }
            }
          }
        }
        reviews(first: 5) {
          edges {
            node {
              author { nickName }
              authorRating
              summary { originalText }
              text { originalText { plainText } }
              submissionDate
            }
          }
        }
      }
    }"#;

    let cinemeta_url = format!("{CINEMETA_BASE}/meta/{norm_type}/{clean_id}.json");
    let gql_payload = json!({
        "query": gql_query,
        "variables": { "id": clean_id }
    });

    let (cm_res, gql_pt_res, gql_en_res) = tokio::join!(
        async {
            client
                .get(&cinemeta_url)
                .header("User-Agent", BROWSER_UA)
                .timeout(Duration::from_secs(6))
                .send()
                .await
                .ok()
                .and_then(|r| r.status().is_success().then_some(r))
        },
        async {
            imdb_gql_headers(client.post(IMDB_GQL_URL), "pt-BR")
                .json(&gql_payload)
                .timeout(Duration::from_secs(7))
                .send()
                .await
                .ok()
                .and_then(|r| r.status().is_success().then_some(r))
        },
        async {
            let en_payload = json!({
                "query": "query($id: ID!) { title(id: $id) { plot { plotText { plainText } } } }",
                "variables": { "id": clean_id }
            });
            imdb_gql_headers(client.post(IMDB_GQL_URL), "en")
                .json(&en_payload)
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .ok()
                .and_then(|r| r.status().is_success().then_some(r))
        }
    );

    let cm_meta: Option<CinemetaMeta> = match cm_res {
        Some(r) => r.json::<CinemetaMetaResp>().await.ok().and_then(|v| v.meta),
        None => None,
    };
    let gql_pt_json: Option<serde_json::Value> = match gql_pt_res {
        Some(r) => r.json::<serde_json::Value>().await.ok(),
        None => None,
    };
    let gql_en_json: Option<serde_json::Value> = match gql_en_res {
        Some(r) => r.json::<serde_json::Value>().await.ok(),
        None => None,
    };

    let gql_t = gql_pt_json.as_ref().and_then(|v| v.pointer("/data/title"));

    let title_pt = gql_t
        .and_then(|t| t.pointer("/titleText/text"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| cm_meta.as_ref().map(|m| m.name.clone()))
        .unwrap_or_else(|| clean_id.to_string());

    let title_original = gql_t
        .and_then(|t| t.pointer("/originalTitleText/text"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| cm_meta.as_ref().map(|m| m.name.clone()))
        .unwrap_or_else(|| title_pt.clone());

    let resolved_type = if gql_t
        .and_then(|t| t.pointer("/titleType/isSeries"))
        .and_then(|v| v.as_bool())
        .unwrap_or(norm_type == "series")
    {
        "series"
    } else {
        "movie"
    };

    let year = gql_t
        .and_then(|t| t.pointer("/releaseYear/year"))
        .and_then(|v| v.as_u64())
        .map(|y| y.to_string())
        .or_else(|| {
            cm_meta
                .as_ref()
                .and_then(|m| extract_year_str(&m.year, &m.release_info))
        });

    let runtime = gql_t
        .and_then(|t| t.pointer("/runtime/seconds"))
        .and_then(|v| v.as_u64())
        .filter(|&s| s >= 60)
        .map(|s| format!("{} min", s / 60))
        .or_else(|| cm_meta.as_ref().and_then(|m| m.runtime.clone()));

    let imdb_rating = gql_t
        .and_then(|t| t.pointer("/ratingsSummary/aggregateRating"))
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0)
        .map(|r| format!("{r:.1}"))
        .or_else(|| {
            cm_meta
                .as_ref()
                .and_then(|m| m.imdb_rating.clone())
                .filter(|r| !r.is_empty())
        });

    let vote_count = gql_t
        .and_then(|t| t.pointer("/ratingsSummary/voteCount"))
        .and_then(|v| v.as_u64());

    let metascore = gql_t
        .and_then(|t| t.pointer("/metacritic/metascore/score"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);

    let synopsis_en = gql_en_json
        .as_ref()
        .and_then(|v| v.pointer("/data/title/plot/plotText/plainText"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| cm_meta.as_ref().and_then(|m| m.description.clone()))
        .unwrap_or_default();

    let mut synopsis_pt = gql_t
        .and_then(|t| t.pointer("/plot/plotText/plainText"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_default();

    if (synopsis_pt.is_empty() || (!synopsis_en.is_empty() && synopsis_pt == synopsis_en))
        && !synopsis_en.is_empty()
    {
        synopsis_pt = translate_text_cached(client, store, &synopsis_en, "pt-BR").await;
    }

    let genres = gql_t
        .and_then(|t| t.pointer("/genres/genres"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("text").and_then(|t| t.as_str()))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .or_else(|| {
            cm_meta
                .as_ref()
                .and_then(|m| m.genres.clone().or_else(|| m.genre.clone()))
        })
        .unwrap_or_default();

    let poster_url = gql_t
        .and_then(|t| t.pointer("/primaryImage/url"))
        .and_then(|v| v.as_str())
        .map(|u| resize_imdb_image(u, 600))
        .or_else(|| {
            cm_meta
                .as_ref()
                .and_then(|m| m.poster.as_deref())
                .map(|p| resize_imdb_image(p, 600))
        })
        .unwrap_or_else(|| metahub_poster(clean_id));

    let stills: Vec<String> = gql_t
        .and_then(|t| t.pointer("/images/edges"))
        .and_then(|v| v.as_array())
        .map(|edges| {
            edges
                .iter()
                .filter_map(|e| {
                    let n = e.get("node")?;
                    let w = n.get("width")?.as_u64()?;
                    let h = n.get("height")?.as_u64()?;
                    if w > h {
                        n.get("url")?.as_str().map(|u| resize_imdb_image(u, 1280))
                    } else {
                        None
                    }
                })
                .take(4)
                .collect()
        })
        .unwrap_or_default();

    let backdrop_url = Some(metahub_backdrop_hd(clean_id));

    let mut director: Option<String> = cm_meta
        .as_ref()
        .and_then(|m| m.director.as_ref())
        .and_then(|d| d.first().cloned());

    let mut cast: Vec<CinemaCastMember> = Vec::new();
    if let Some(groups) = gql_t
        .and_then(|t| t.pointer("/principalCredits"))
        .and_then(|v| v.as_array())
    {
        for group in groups {
            let cat = group
                .pointer("/category/id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if let Some(credits) = group.get("credits").and_then(|v| v.as_array()) {
                for cred in credits {
                    let name = cred
                        .pointer("/name/nameText/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .trim();
                    if name.is_empty() {
                        continue;
                    }
                    if cat == "director" && director.is_none() {
                        director = Some(name.to_string());
                    }
                    if cat == "cast" && cast.len() < 8 {
                        let id = cred
                            .pointer("/name/id")
                            .and_then(|v| v.as_str())
                            .unwrap_or(name)
                            .to_string();
                        let img = cred
                            .pointer("/name/primaryImage/url")
                            .and_then(|v| v.as_str())
                            .map(|u| resize_imdb_image(u, 160));
                        cast.push(CinemaCastMember {
                            id,
                            name: name.to_string(),
                            role: if lang.eq_ignore_ascii_case("en") {
                                "Cast".to_string()
                            } else {
                                "Elenco".to_string()
                            },
                            image_url: img,
                        });
                    }
                }
            }
        }
    }

    if cast.is_empty()
        && let Some(cm_cast) = cm_meta.as_ref().and_then(|m| m.cast.as_ref())
    {
        for name in cm_cast.iter().take(6) {
            cast.push(CinemaCastMember {
                id: name.clone(),
                name: name.clone(),
                role: if lang.eq_ignore_ascii_case("en") {
                    "Cast".to_string()
                } else {
                    "Elenco".to_string()
                },
                image_url: None,
            });
        }
    }

    // Parse Official IMDb Sequels / Prequels / Spin-offs + fallback Related Titles
    let mut sequels: Vec<CinemaRelatedTitle> = Vec::new();
    let mut seen_rel = HashSet::from([clean_id.to_string()]);

    if let Some(edges) = gql_t
        .and_then(|t| t.pointer("/connections/edges"))
        .and_then(|v| v.as_array())
    {
        for e in edges {
            let cat_id = e
                .pointer("/node/category/id")
                .and_then(|v| v.as_str())
                .unwrap_or("related");
            if let Some(assoc) = e.pointer("/node/associatedTitle")
                && let Some(media) = parse_related_node(assoc)
                && seen_rel.insert(media.imdb_id.clone())
            {
                let (rel_pt, rel_en) = map_relation_label(cat_id);
                sequels.push(CinemaRelatedTitle {
                    relation_pt: rel_pt.to_string(),
                    relation_en: rel_en.to_string(),
                    media,
                });
            }
        }
    }

    if sequels.len() < 4
        && let Some(edges) = gql_t
            .and_then(|t| t.pointer("/moreLikeThisTitles/edges"))
            .and_then(|v| v.as_array())
    {
        for e in edges {
            if sequels.len() >= 6 {
                break;
            }
            if let Some(node) = e.get("node")
                && let Some(media) = parse_related_node(node)
                && seen_rel.insert(media.imdb_id.clone())
            {
                sequels.push(CinemaRelatedTitle {
                    relation_pt: "Semelhante".to_string(),
                    relation_en: "Similar".to_string(),
                    media,
                });
            }
        }
    }

    // Parse real IMDb User Reviews and batch-translate them concurrently in 1 pass!
    let mut reviews: Vec<CinemaReviewItem> = gql_t
        .and_then(|t| t.pointer("/reviews/edges"))
        .and_then(|v| v.as_array())
        .map(|edges| {
            edges
                .iter()
                .filter_map(|e| {
                    let n = e.get("node")?;
                    let author = n
                        .pointer("/author/nickName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("IMDb User")
                        .to_string();
                    let rating = n
                        .get("authorRating")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u32);
                    let summary = n
                        .pointer("/summary/originalText")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let full_text = n
                        .pointer("/text/originalText/plainText")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if summary.is_empty() && full_text.is_empty() {
                        return None;
                    }
                    let clipped: String = full_text.chars().take(360).collect();
                    let text = if full_text.chars().count() > 360 {
                        format!("{clipped}...")
                    } else {
                        clipped
                    };
                    let date = n
                        .get("submissionDate")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    Some(CinemaReviewItem {
                        author,
                        rating,
                        summary,
                        text,
                        date,
                    })
                })
                .take(4)
                .collect()
        })
        .unwrap_or_default();

    if !lang.eq_ignore_ascii_case("en") && !reviews.is_empty() {
        let mut flat_texts = Vec::with_capacity(reviews.len() * 2);
        for r in &reviews {
            flat_texts.push(r.summary.clone());
            flat_texts.push(r.text.clone());
        }
        let translated = translate_many_cached(client, store, flat_texts, "pt-BR").await;
        for (i, r) in reviews.iter_mut().enumerate() {
            if let Some(s) = translated.get(i * 2)
                && !s.is_empty()
            {
                r.summary = s.clone();
            }
            if let Some(t) = translated.get(i * 2 + 1)
                && !t.is_empty()
            {
                r.text = t.clone();
            }
        }
    }

    let mut episodes: Vec<CinemaSeriesEpisode> = cm_meta
        .as_ref()
        .and_then(|m| m.videos.as_ref())
        .map(|vids| {
            vids.iter()
                .filter_map(|v| {
                    let s = v.season.unwrap_or(0);
                    let e = v.episode.or(v.number).unwrap_or(0);
                    if s == 0 || e == 0 {
                        return None;
                    }
                    Some(CinemaSeriesEpisode {
                        season: s,
                        episode: e,
                        title: v
                            .name
                            .clone()
                            .or_else(|| v.title.clone())
                            .unwrap_or_else(|| format!("Episódio {e:02}")),
                        overview: v.overview.clone().filter(|o| !o.trim().is_empty()),
                        released: v
                            .released
                            .as_deref()
                            .and_then(|d| d.get(..10))
                            .map(str::to_string),
                        thumbnail: v.thumbnail.clone(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    episodes.sort_by_key(|ep| (ep.season, ep.episode));

    let mut seasons: Vec<u32> = episodes
        .iter()
        .map(|e| e.season)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    seasons.sort_unstable();

    let trailer_url = cm_meta
        .as_ref()
        .and_then(|m| m.trailer_streams.as_ref())
        .and_then(|list| list.iter().find_map(|t| t.yt_id.clone()))
        .map(|yt| format!("https://www.youtube.com/watch?v={yt}"));

    let (release_date_iso, movie_rel_pt, movie_rel_en, date_is_future) =
        match gql_t.and_then(extract_gql_release_info) {
            Some((iso, pt, en, fut)) => (Some(iso), Some(pt), Some(en), fut),
            None => (None, None, None, false),
        };

    // Compute upcoming episode release date for TV series (from Cinemeta episode air dates)
    let today_iso = today_brt_date().format("%Y-%m-%d").to_string();
    let has_any_aired_ep = episodes
        .iter()
        .any(|ep| ep.released.as_deref().is_some_and(|d| d <= today_iso.as_str()));
    let next_ep = episodes
        .iter()
        .find(|ep| ep.released.as_deref().is_some_and(|d| d >= today_iso.as_str()));
    let (next_episode_date_iso, next_episode_label_pt, next_episode_label_en) =
        if let Some(ep) = next_ep
            && let Some(ref rel_iso) = ep.released
            && let Some((d_pt, d_en, cd_pt, cd_en, _)) = format_date_and_countdown(rel_iso)
        {
            (
                Some(rel_iso.clone()),
                Some(format!(
                    "Próximo episódio: {}ª Temp · Ep {:02} — {} ({})",
                    ep.season, ep.episode, d_pt, cd_pt
                )),
                Some(format!(
                    "Next episode: S{:02}E{:02} — {} ({})",
                    ep.season, ep.episode, d_en, cd_en
                )),
            )
        } else {
            (None, None, None)
        };

    let year_is_future = year
        .as_deref()
        .and_then(|y| y.get(..4))
        .and_then(|y| y.parse::<i32>().ok())
        .is_some_and(|y| y > today_brt_date().year());
    let is_unreleased = if resolved_type == "series" {
        (date_is_future && !has_any_aired_ep)
            || (!episodes.is_empty() && !has_any_aired_ep)
            || (year_is_future && !has_any_aired_ep)
    } else {
        date_is_future || year_is_future
    };

    let imdb_url = if lang.eq_ignore_ascii_case("en") {
        format!("https://www.imdb.com/title/{clean_id}/")
    } else {
        format!("https://www.imdb.com/pt/title/{clean_id}/")
    };

    let media = CinemaMediaItem {
        imdb_id: clean_id.to_string(),
        imdb_url,
        media_type: resolved_type.to_string(),
        title_pt: title_pt.clone(),
        title_original,
        year,
        runtime,
        imdb_rating,
        vote_count,
        metascore,
        poster_url,
        backdrop_url,
        logo_url: Some(metahub_logo(clean_id)),
        synopsis: Some(if lang.eq_ignore_ascii_case("en") {
            synopsis_en.clone()
        } else {
            synopsis_pt.clone()
        }),
        genres,
        director,
        trailer_url,
        source_site: None,
        source_page_url: None,
        upload_badge: None,
        upload_season: None,
        release_date_iso: next_episode_date_iso.clone().or(release_date_iso),
        release_date_pt: next_episode_label_pt.clone().or_else(|| movie_rel_pt.clone()),
        release_date_en: next_episode_label_en.clone().or_else(|| movie_rel_en.clone()),
        is_unreleased,
    };

    let detail = CinemaMetaDetail {
        media,
        synopsis_pt,
        synopsis_en,
        awards: cm_meta.as_ref().and_then(|m| m.awards.clone()),
        country: cm_meta.as_ref().and_then(|m| m.country.clone()),
        cast,
        reviews,
        sequels,
        stills,
        episodes,
        seasons,
        next_episode_label_pt,
        next_episode_label_en,
        next_episode_date_iso,
        release_date_pt: movie_rel_pt,
        release_date_en: movie_rel_en,
        is_unreleased,
    };

    if let Ok(mut guard) = meta_cache().lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), detail.clone()));
    }

    Ok(detail)
}

/// Resolves metadata for BOTH native IMDb `tt...` items AND recent torrent upload cards
/// (`upload:...`). For recent uploads, it first inspects the upload page for an embedded IMDb ID
/// (and caches direct magnets), then falls back to IMDb suggestion search, or builds a clean
/// direct-download card if the upload is not indexed on IMDb yet.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_cinema_meta_resolved(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    imdb_id: &str,
    media_type: &str,
    lang: &str,
    fallback_title: Option<&str>,
    fallback_year: Option<&str>,
    fallback_poster: Option<&str>,
    source_site: Option<&str>,
    source_page_url: Option<&str>,
    upload_season: Option<u32>,
) -> AppResult<CinemaMetaDetail> {
    if imdb_id.trim().starts_with("tt") {
        let mut detail = fetch_cinema_meta(client, store, imdb_id, media_type, lang).await?;
        if source_site.is_some() {
            detail.media.source_site = source_site.map(str::to_string);
        }
        if source_page_url.is_some() {
            detail.media.source_page_url = source_page_url.map(str::to_string);
        }
        if upload_season.is_some() {
            detail.media.upload_season = upload_season;
        }
        if detail.seasons.is_empty() && media_type.eq_ignore_ascii_case("series") {
            let max_s = upload_season.unwrap_or(1).max(1);
            detail.seasons = (1..=max_s).collect();
        }
        return Ok(detail);
    }

    let page_info = if let Some(url) = source_page_url.filter(|u| !u.trim().is_empty()) {
        fetch_direct_page_details(client, source_site.unwrap_or("Torrent"), url).await
    } else {
        Default::default()
    };

    let mut resolved_tt = page_info.imdb_id.clone();

    if resolved_tt.is_none()
        && let Some(title) = fallback_title.map(str::trim).filter(|t| t.len() >= 2)
    {
        let hits = search_imdb_suggest(client, title).await;
        let norm_want = normalize_search_text(title);
        let want_year = fallback_year.and_then(|y| y.parse::<i32>().ok());
        let best = hits
            .into_iter()
            .filter(|h| h.imdb_id.starts_with("tt"))
            .max_by_key(|h| {
                let mut score: i32 = 0;
                let norm_h = normalize_search_text(&h.title_pt);
                if norm_h == norm_want {
                    score += 80;
                } else if norm_h.contains(&norm_want) || norm_want.contains(&norm_h) {
                    score += 40;
                }
                if h.media_type.eq_ignore_ascii_case(media_type) {
                    score += 25;
                }
                if let (Some(wy), Some(hy)) = (want_year, h.year.as_deref().and_then(|y| y.parse::<i32>().ok())) {
                    let diff = (wy - hy).abs();
                    if diff == 0 {
                        score += 35;
                    } else if diff == 1 {
                        score += 18;
                    } else if diff > 4 {
                        score -= 30;
                    }
                }
                score
            });
        if let Some(hit) = best {
            resolved_tt = Some(hit.imdb_id);
        }
    }

    if let Some(tt) = resolved_tt
        && let Ok(mut detail) = fetch_cinema_meta(client, store, &tt, media_type, lang).await
    {
        detail.media.source_site = source_site.map(str::to_string);
        detail.media.source_page_url = source_page_url.map(str::to_string);
        detail.media.upload_season = upload_season;
        if let Some(p) = fallback_poster.filter(|u| u.contains("m.media-amazon.com/images/")) {
            detail.media.poster_url = resize_imdb_image(p, 600);
        } else if detail.media.poster_url.is_empty()
            && let Some(p) = fallback_poster
        {
            detail.media.poster_url = p.to_string();
        }
        if detail.seasons.is_empty() && media_type.eq_ignore_ascii_case("series") {
            let max_s = upload_season.unwrap_or(1).max(1);
            detail.seasons = (1..=max_s).collect();
        }
        return Ok(detail);
    }

    // Graceful direct fallback when a brand-new upload is not on IMDb yet
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let title = fallback_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if is_en { "Recent Upload" } else { "Upload Recente" })
        .to_string();
    let poster = fallback_poster.unwrap_or_default().to_string();
    let site_label = source_site
        .unwrap_or(if is_en { "Torrent Site" } else { "Site Torrent" })
        .to_string();
    let fallback_syn = page_info.synopsis.unwrap_or_else(|| {
        if is_en {
            format!("Recent upload found on {site_label}. Direct torrent links for this release are available below.")
        } else {
            format!("Upload recente localizado em {site_label}. Os links torrent diretos desta postagem estão disponíveis abaixo.")
        }
    });
    let norm_type = if media_type.eq_ignore_ascii_case("series") {
        "series"
    } else {
        "movie"
    };
    let seasons = if norm_type == "series" {
        (1..=upload_season.unwrap_or(1).max(1)).collect()
    } else {
        Vec::new()
    };

    Ok(CinemaMetaDetail {
        media: CinemaMediaItem {
            imdb_id: imdb_id.to_string(),
            imdb_url: source_page_url
                .map(str::to_string)
                .unwrap_or_else(|| "https://www.imdb.com/pt/".to_string()),
            media_type: norm_type.to_string(),
            title_pt: title.clone(),
            title_original: title,
            year: fallback_year.map(str::to_string),
            runtime: None,
            imdb_rating: None,
            vote_count: None,
            metascore: None,
            poster_url: poster.clone(),
            backdrop_url: (!poster.is_empty()).then_some(poster),
            logo_url: None,
            synopsis: Some(fallback_syn.clone()),
            genres: Vec::new(),
            director: None,
            trailer_url: None,
            source_site: Some(site_label),
            source_page_url: source_page_url.map(str::to_string),
            upload_badge: None,
            upload_season,
            release_date_iso: None,
            release_date_pt: None,
            release_date_en: None,
            is_unreleased: false,
        },
        synopsis_pt: fallback_syn.clone(),
        synopsis_en: fallback_syn,
        awards: None,
        country: None,
        cast: Vec::new(),
        reviews: Vec::new(),
        sequels: Vec::new(),
        stills: Vec::new(),
        episodes: Vec::new(),
        seasons,
        next_episode_label_pt: None,
        next_episode_label_en: None,
        next_episode_date_iso: None,
        release_date_pt: None,
        release_date_en: None,
        is_unreleased: false,
    })
}

#[derive(Debug, Clone)]
struct TvMazeEpisodeHit {
    imdb_id: String,
    show_name: String,
    poster_url: Option<String>,
    season: u32,
    episode: u32,
    airdate: String,
    ep_title: String,
}

async fn fetch_tvmaze_schedule_window(client: &Client, days: i64) -> Vec<TvMazeEpisodeHit> {
    let today = today_brt_date();
    let mut urls: Vec<String> = Vec::new();
    for offset in 0..days {
        let iso = (today + chrono::Duration::days(offset))
            .format("%Y-%m-%d")
            .to_string();
        urls.push(format!("https://api.tvmaze.com/schedule/web?date={iso}"));
        if offset < 7 {
            urls.push(format!(
                "https://api.tvmaze.com/schedule?country=US&date={iso}"
            ));
        }
    }

    let batches: Vec<Vec<TvMazeEpisodeHit>> = stream::iter(urls)
        .map(|url| async move {
            let Ok(resp) = client
                .get(&url)
                .header("User-Agent", BROWSER_UA)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            else {
                return Vec::new();
            };
            if !resp.status().is_success() {
                return Vec::new();
            }
            let Ok(arr) = resp.json::<Vec<serde_json::Value>>().await else {
                return Vec::new();
            };

            let mut out = Vec::new();
            for row in arr {
                let show = row
                    .pointer("/_embedded/show")
                    .or_else(|| row.get("show"));
                let Some(show) = show else {
                    continue;
                };
                // Keep real scripted & animated TV series; skip news/talk/sports/game shows!
                let stype = show
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                if !matches!(stype, "Scripted" | "Animation") {
                    continue;
                }
                let Some(imdb_id) = show
                    .pointer("/externals/imdb")
                    .and_then(|v| v.as_str())
                    .filter(|id| id.starts_with("tt"))
                else {
                    continue;
                };
                let Some(airdate) = row
                    .get("airdate")
                    .and_then(|v| v.as_str())
                    .and_then(|d| d.get(..10))
                else {
                    continue;
                };
                let season = row.get("season").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                let episode = row.get("number").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                if season == 0 || episode == 0 {
                    continue;
                }
                let show_name = show
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(imdb_id)
                    .to_string();
                let ep_title = row
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let poster_url = show
                    .pointer("/image/medium")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);

                out.push(TvMazeEpisodeHit {
                    imdb_id: imdb_id.to_string(),
                    show_name,
                    poster_url,
                    season,
                    episode,
                    airdate: airdate.to_string(),
                    ep_title,
                });
            }
            out
        })
        .buffer_unordered(8)
        .collect()
        .await;

    batches.into_iter().flatten().collect()
}

async fn fetch_imdb_advanced_titles(
    client: &Client,
    title_types: &[&str],
    start_iso: &str,
    end_iso: &str,
    first: u32,
    sort_by: &str,
    lang: &str,
) -> Vec<CinemaScheduleItem> {
    let query = r#"query(
      $first: Int!,
      $types: [String!]!,
      $start: Date!,
      $end: Date!,
      $sortBy: AdvancedTitleSearchSortBy!
    ) {
      advancedTitleSearch(
        first: $first,
        constraints: {
          titleTypeConstraint: { anyTitleTypeIds: $types },
          releaseDateConstraint: { releaseDateRange: { start: $start, end: $end } }
        },
        sort: { sortBy: $sortBy, sortOrder: ASC }
      ) {
        edges {
          node {
            title {
              id
              titleText { text }
              originalTitleText { text }
              titleType { isSeries }
              releaseYear { year }
              releaseDate { day month year }
              ratingsSummary { aggregateRating voteCount }
              genres { genres { text } }
              plot { plotText { plainText } }
              primaryImage { url }
            }
          }
        }
      }
    }"#;

    let payload = json!({
        "query": query,
        "variables": {
            "first": first,
            "types": title_types,
            "start": start_iso,
            "end": end_iso,
            "sortBy": sort_by,
        }
    });

    let Ok(resp) = imdb_gql_headers(client.post(IMDB_GQL_URL), lang)
        .json(&payload)
        .timeout(Duration::from_secs(9))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };

    let Some(edges) = body
        .pointer("/data/advancedTitleSearch/edges")
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let is_en = lang.eq_ignore_ascii_case("en");
    let mut out = Vec::with_capacity(edges.len());

    for edge in edges {
        let Some(t) = edge.pointer("/node/title") else {
            continue;
        };
        let Some(tt) = t.get("id").and_then(|v| v.as_str()).filter(|id| id.starts_with("tt")) else {
            continue;
        };
        let Some(title_pt) = t
            .pointer("/titleText/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        let title_original = t
            .pointer("/originalTitleText/text")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| title_pt.clone());

        let is_series = t
            .pointer("/titleType/isSeries")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let poster_url = t
            .pointer("/primaryImage/url")
            .and_then(|v| v.as_str())
            .map(|u| resize_imdb_image(u, 600))
            .unwrap_or_else(|| metahub_poster(tt));

        let Some((iso, rel_pt, rel_en, is_future)) = extract_gql_release_info(t) else {
            continue;
        };

        let (d_pt, d_en, cd_pt, cd_en) =
            if let Some((dp, de, cp, ce, _)) = format_date_and_countdown(&iso) {
                if t.pointer("/releaseDate/day").and_then(|v| v.as_u64()).is_some() {
                    (dp, de, cp, ce)
                } else {
                    let cd_p = if is_future { "Em breve".to_string() } else { "Recente".to_string() };
                    let cd_e = if is_future { "Coming Soon".to_string() } else { "Recent".to_string() };
                    (rel_pt.clone(), rel_en.clone(), cd_p, cd_e)
                }
            } else {
                (rel_pt.clone(), rel_en.clone(), "Em breve".to_string(), "Coming Soon".to_string())
            };

        let year = t
            .pointer("/releaseYear/year")
            .and_then(|v| v.as_u64())
            .map(|y| y.to_string())
            .or_else(|| iso.get(..4).map(str::to_string));

        let imdb_rating = t
            .pointer("/ratingsSummary/aggregateRating")
            .and_then(|v| v.as_f64())
            .filter(|&r| r > 0.0)
            .map(|r| format!("{r:.1}"));
        let vote_count = t
            .pointer("/ratingsSummary/voteCount")
            .and_then(|v| v.as_u64());
        let synopsis = t
            .pointer("/plot/plotText/plainText")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let genres = t
            .pointer("/genres/genres")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|g| g.get("text").and_then(|s| s.as_str()))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        out.push(CinemaScheduleItem {
            media: CinemaMediaItem {
                imdb_id: tt.to_string(),
                imdb_url: if is_en {
                    format!("https://www.imdb.com/title/{tt}/")
                } else {
                    format!("https://www.imdb.com/pt/title/{tt}/")
                },
                media_type: if is_series { "series" } else { "movie" }.to_string(),
                title_pt,
                title_original,
                year,
                runtime: None,
                imdb_rating,
                vote_count,
                metascore: None,
                poster_url,
                backdrop_url: Some(metahub_backdrop_hd(tt)),
                logo_url: Some(metahub_logo(tt)),
                synopsis,
                genres,
                director: None,
                trailer_url: None,
                source_site: None,
                source_page_url: None,
                upload_badge: None,
                upload_season: is_series.then_some(1),
                release_date_iso: Some(iso.clone()),
                release_date_pt: Some(rel_pt),
                release_date_en: Some(rel_en),
                is_unreleased: is_future,
            },
            date_iso: iso,
            date_label_pt: d_pt,
            date_label_en: d_en,
            countdown_pt: cd_pt,
            countdown_en: cd_en,
            episode_badge_pt: is_series.then(|| {
                if is_future {
                    "Nova Série · Estreia".to_string()
                } else {
                    "Em Lançamento".to_string()
                }
            }),
            episode_badge_en: is_series.then(|| {
                if is_future {
                    "New Series · Premiere".to_string()
                } else {
                    "Now Airing".to_string()
                }
            }),
            episode_title: None,
        });
    }

    out
}

/// Fetches a comprehensive global TV series airing schedule (TVMaze 10-day global schedule +
/// IMDb GraphQL airing/upcoming series + Cinemeta top & tracked series) AND all upcoming
/// movies registered on IMDb (2026–2029) with a 15-minute TTL cache!
pub async fn fetch_cinema_schedule(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    lang: &str,
) -> AppResult<CinemaScheduleResponse> {
    if let Ok(guard) = schedule_cache().lock()
        && let Some((ts, cached)) = guard.get(lang)
        && ts.elapsed() < SCHEDULE_CACHE_TTL
    {
        return Ok(cached.clone());
    }

    let is_en = lang.eq_ignore_ascii_case("en");
    let today = today_brt_date();
    let today_iso = today.format("%Y-%m-%d").to_string();
    let tomorrow_iso = (today + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let series_start_iso = (today - chrono::Duration::days(14))
        .format("%Y-%m-%d")
        .to_string();
    let series_end_iso = (today + chrono::Duration::days(180))
        .format("%Y-%m-%d")
        .to_string();
    let recent_cutoff_iso = (today - chrono::Duration::days(3))
        .format("%Y-%m-%d")
        .to_string();
    let future_horizon_iso = (today + chrono::Duration::days(90))
        .format("%Y-%m-%d")
        .to_string();

    let tracked_series_ids: Vec<String> = store
        .lock()
        .ok()
        .map(|g| {
            g.list_series_auto_sync_rules()
                .into_iter()
                .filter(|r| r.imdb_id.starts_with("tt"))
                .map(|r| r.imdb_id)
                .collect()
        })
        .unwrap_or_default();

    let series_top_url = format!("{CINEMETA_BASE}/catalog/series/top.json");
    let near_movie_end_iso = (today + chrono::Duration::days(120))
        .format("%Y-%m-%d")
        .to_string();
    let far_movie_start_iso = (today + chrono::Duration::days(121))
        .format("%Y-%m-%d")
        .to_string();

    let (tvmaze_hits, imdb_series_adv, top_series, imdb_movies_near, imdb_movies_far) = tokio::join!(
        fetch_tvmaze_schedule_window(client, 10),
        fetch_imdb_advanced_titles(
            client,
            &["tvSeries", "tvMiniSeries"],
            &series_start_iso,
            &series_end_iso,
            50,
            "POPULARITY",
            lang,
        ),
        fetch_cinemeta_list(client, &series_top_url),
        fetch_imdb_advanced_titles(
            client,
            &["movie"],
            &tomorrow_iso,
            &near_movie_end_iso,
            80,
            "POPULARITY",
            lang,
        ),
        fetch_imdb_advanced_titles(
            client,
            &["movie"],
            &far_movie_start_iso,
            "2029-12-31",
            80,
            "POPULARITY",
            lang,
        ),
    );

    // 1. Check Cinemeta upcoming episodes for tracked & top series
    let mut cinemeta_series_ids: Vec<String> = Vec::new();
    let mut seen_cm = HashSet::new();
    for id in tracked_series_ids
        .into_iter()
        .chain(top_series.into_iter().take(24).map(|s| s.imdb_id))
    {
        if id.starts_with("tt") && seen_cm.insert(id.clone()) {
            cinemeta_series_ids.push(id);
        }
    }

    let cm_series_hits: Vec<TvMazeEpisodeHit> = stream::iter(cinemeta_series_ids)
        .map(|tt| {
            let today_s = today_iso.clone();
            let cutoff_s = recent_cutoff_iso.clone();
            let horizon_s = future_horizon_iso.clone();
            async move {
                let url = format!("{CINEMETA_BASE}/meta/series/{tt}.json");
                let resp = client
                    .get(&url)
                    .header("User-Agent", BROWSER_UA)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let parsed = resp.json::<CinemetaMetaResp>().await.ok()?;
                let meta = parsed.meta?;
                let show_name = meta.name.clone();
                let vids = meta.videos?;
                let mut candidates: Vec<(String, u32, u32, String)> = vids
                    .into_iter()
                    .filter_map(|v| {
                        let s = v.season?;
                        let e = v.episode.or(v.number)?;
                        if s == 0 || e == 0 {
                            return None;
                        }
                        let iso = v.released.as_deref()?.get(..10)?.to_string();
                        if iso.as_str() >= cutoff_s.as_str() && iso.as_str() <= horizon_s.as_str() {
                            let ep_title = v.name.or(v.title).unwrap_or_default();
                            Some((iso, s, e, ep_title))
                        } else {
                            None
                        }
                    })
                    .collect();
                candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
                let chosen = candidates
                    .iter()
                    .find(|c| c.0.as_str() >= today_s.as_str())
                    .or_else(|| candidates.last())?;
                Some(TvMazeEpisodeHit {
                    imdb_id: tt,
                    show_name,
                    poster_url: meta.poster,
                    season: chosen.1,
                    episode: chosen.2,
                    airdate: chosen.0.clone(),
                    ep_title: chosen.3.clone(),
                })
            }
        })
        .buffer_unordered(12)
        .filter_map(|x| async move { x })
        .collect()
        .await;

    // Deduplicate episode hits by imdb_id (keep earliest upcoming episode per series!)
    let mut best_ep_by_tt: HashMap<String, TvMazeEpisodeHit> = HashMap::new();
    for hit in cm_series_hits.into_iter().chain(tvmaze_hits) {
        best_ep_by_tt
            .entry(hit.imdb_id.clone())
            .and_modify(|existing| {
                if hit.airdate < existing.airdate {
                    *existing = hit.clone();
                }
            })
            .or_insert(hit);
    }

    // Batch-enrich all TVMaze/Cinemeta series IDs with localized IMDb titles, posters & ratings (chunks of 45)
    let ep_ids: Vec<String> = best_ep_by_tt.keys().cloned().collect();
    let mut enriched_series: HashMap<String, ImdbEnrichRow> = HashMap::new();
    for chunk in ep_ids.chunks(45) {
        let part = batch_enrich_imdb_localized(client, chunk, lang).await;
        enriched_series.extend(part);
    }

    let mut upcoming_series: Vec<CinemaScheduleItem> = Vec::new();
    let mut seen_series_tt = HashSet::new();

    for (tt, hit) in best_ep_by_tt {
        let Some((d_pt, d_en, cd_pt, cd_en, diff)) = format_date_and_countdown(&hit.airdate) else {
            continue;
        };
        seen_series_tt.insert(tt.clone());
        let row = enriched_series.get(&tt);
        let title_pt = row
            .and_then(|r| r.title_pt.clone())
            .unwrap_or_else(|| hit.show_name.clone());
        let title_original = row
            .and_then(|r| r.title_original.clone())
            .unwrap_or_else(|| hit.show_name.clone());
        let poster = row
            .and_then(|r| r.primary_poster.clone())
            .or(hit.poster_url)
            .unwrap_or_else(|| metahub_poster(&tt));
        let badge_pt = format!("{}ª Temp · Ep {:02}", hit.season, hit.episode);
        let badge_en = format!("S{:02}E{:02}", hit.season, hit.episode);
        let is_unreleased = hit.season == 1 && hit.episode == 1 && diff > 0;

        upcoming_series.push(CinemaScheduleItem {
            media: CinemaMediaItem {
                imdb_id: tt.clone(),
                imdb_url: if is_en {
                    format!("https://www.imdb.com/title/{tt}/")
                } else {
                    format!("https://www.imdb.com/pt/title/{tt}/")
                },
                media_type: "series".to_string(),
                title_pt,
                title_original,
                year: hit.airdate.get(..4).map(str::to_string),
                runtime: None,
                imdb_rating: row.and_then(|r| r.rating.clone()),
                vote_count: row.and_then(|r| r.vote_count),
                metascore: row.and_then(|r| r.metascore),
                poster_url: poster,
                backdrop_url: Some(metahub_backdrop_hd(&tt)),
                logo_url: Some(metahub_logo(&tt)),
                synopsis: row.and_then(|r| r.plot_pt.clone()),
                genres: row.map(|r| r.genres_pt.clone()).unwrap_or_default(),
                director: None,
                trailer_url: None,
                source_site: None,
                source_page_url: None,
                upload_badge: Some(if is_en { badge_en.clone() } else { badge_pt.clone() }),
                upload_season: Some(hit.season),
                release_date_iso: Some(hit.airdate.clone()),
                release_date_pt: Some(format!("{badge_pt} · {d_pt}")),
                release_date_en: Some(format!("{badge_en} · {d_en}")),
                is_unreleased,
            },
            date_iso: hit.airdate,
            date_label_pt: d_pt,
            date_label_en: d_en,
            countdown_pt: cd_pt,
            countdown_en: cd_en,
            episode_badge_pt: Some(badge_pt),
            episode_badge_en: Some(badge_en),
            episode_title: (!hit.ep_title.is_empty()).then_some(hit.ep_title),
        });
    }

    // Append IMDb newly airing & upcoming series premieres not already covered by TVMaze/Cinemeta
    for item in imdb_series_adv {
        if seen_series_tt.insert(item.media.imdb_id.clone()) {
            upcoming_series.push(item);
        }
    }
    upcoming_series.sort_by(|a, b| {
        let a_fut = a.date_iso.as_str() >= today_iso.as_str();
        let b_fut = b.date_iso.as_str() >= today_iso.as_str();
        b_fut
            .cmp(&a_fut)
            .then_with(|| a.date_iso.cmp(&b.date_iso))
            .then_with(|| b.media.vote_count.cmp(&a.media.vote_count))
    });
    upcoming_series.truncate(100);

    // 2. Deduplicate ALL registered upcoming IMDb movies (near-term popular + major 2026–2029 blockbusters)
    let mut upcoming_movies: Vec<CinemaScheduleItem> = Vec::new();
    let mut seen_mov = HashSet::new();
    for mut m in imdb_movies_near.into_iter().chain(imdb_movies_far) {
        if seen_mov.insert(m.media.imdb_id.clone()) {
            m.media.is_unreleased = true;
            upcoming_movies.push(m);
        }
    }
    upcoming_movies.sort_by(|a, b| {
        a.date_iso
            .cmp(&b.date_iso)
            .then_with(|| b.media.vote_count.cmp(&a.media.vote_count))
    });
    upcoming_movies.truncate(140);

    let resp = CinemaScheduleResponse {
        upcoming_series,
        upcoming_movies,
    };

    if (!resp.upcoming_series.is_empty() || !resp.upcoming_movies.is_empty())
        && let Ok(mut guard) = schedule_cache().lock()
    {
        guard.insert(lang.to_string(), (Instant::now(), resp.clone()));
    }

    Ok(resp)
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_cinema_torrents_summary(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    title_pt: &str,
    title_original: &str,
    year: Option<&str>,
    season: Option<u32>,
    episode: Option<u32>,
    source_site: Option<&str>,
    source_page_url: Option<&str>,
    lang: &str,
) -> AppResult<CinemaTorrentsSummary> {
    let (direct_info, search_list) = tokio::join!(
        async {
            if let Some(url) = source_page_url.filter(|u| !u.trim().is_empty()) {
                fetch_direct_page_details(client, source_site.unwrap_or("Torrent"), url).await
            } else {
                Default::default()
            }
        },
        search_cinema_torrents(
            client,
            imdb_id,
            media_type,
            title_pt,
            title_original,
            year,
            season,
            episode,
            lang,
        ),
    );

    let mut seen_hashes = HashSet::new();
    let mut torrents = Vec::with_capacity(direct_info.magnets.len() + search_list.len());
    for mut item in direct_info.magnets {
        if media_type == "series"
            && item.detected_season.is_none()
            && let Some(s) = season
        {
            item.detected_season = Some(s);
            item.is_season_pack = episode.is_none();
            item.season_badge_pt = Some(match episode {
                Some(ep) => format!("{s}ª Temporada · Ep {ep:02}"),
                None => format!("{s}ª Temporada Completa"),
            });
            item.season_badge_en = Some(match episode {
                Some(ep) => format!("Season {s} · Ep {ep:02}"),
                None => format!("Season {s} Complete"),
            });
        }
        if seen_hashes.insert(item.info_hash.clone()) {
            torrents.push(item);
        }
    }
    for item in search_list {
        if seen_hashes.insert(item.info_hash.clone()) {
            torrents.push(item);
        }
    }
    torrents.truncate(60);

    let has_good_quality = torrents.iter().any(|t| !t.is_cam_or_low_quality);
    let has_only_cam = !torrents.is_empty() && !has_good_quality;
    let has_ptbr_audio = torrents.iter().any(|t| t.is_dubbed_or_dual);

    let best_good_label = torrents
        .iter()
        .find(|t| !t.is_cam_or_low_quality)
        .map(|t| t.quality_label.clone());

    let (quality_summary_pt, quality_summary_en) = if let Some(best) = best_good_label {
        (
            format!("Qualidade Boa Confirmada ({best})"),
            format!("Verified Official Quality ({best})"),
        )
    } else if has_only_cam {
        (
            "Aviso: apenas versão CAM / gravada no cinema encontrada no momento".to_string(),
            "Warning: only CAM / theater-recorded quality available right now".to_string(),
        )
    } else {
        (
            "Nenhum torrent ativo localizado agora — tente outro episódio ou fonte".to_string(),
            "No active torrents found right now — try another episode or source".to_string(),
        )
    };

    Ok(CinemaTorrentsSummary {
        torrents,
        has_good_quality,
        has_only_cam,
        has_ptbr_audio,
        quality_summary_pt,
        quality_summary_en,
    })
}

/// Combined hub helper (used for single-call callers and live integration tests).
pub async fn fetch_cinema_hub(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    imdb_id: &str,
    media_type: &str,
    season: Option<u32>,
    episode: Option<u32>,
    lang: &str,
) -> AppResult<CinemaHubDetail> {
    let meta = fetch_cinema_meta(client, store, imdb_id, media_type, lang).await?;
    let effective_season = if meta.media.media_type == "series" {
        season.or_else(|| meta.seasons.first().copied()).or(Some(1))
    } else {
        None
    };

    let summary = fetch_cinema_torrents_summary(
        client,
        &meta.media.imdb_id,
        &meta.media.media_type,
        &meta.media.title_pt,
        &meta.media.title_original,
        meta.media.year.as_deref(),
        effective_season,
        episode,
        None,
        None,
        lang,
    )
    .await?;

    Ok(CinemaHubDetail {
        media: meta.media,
        synopsis_pt: meta.synopsis_pt,
        synopsis_en: meta.synopsis_en,
        awards: meta.awards,
        country: meta.country,
        cast: meta.cast,
        reviews: meta.reviews,
        sequels: meta.sequels,
        stills: meta.stills,
        episodes: meta.episodes,
        seasons: meta.seasons,
        torrents: summary.torrents,
        has_good_quality: summary.has_good_quality,
        has_only_cam: summary.has_only_cam,
        has_ptbr_audio: summary.has_ptbr_audio,
        quality_summary_pt: summary.quality_summary_pt,
        quality_summary_en: summary.quality_summary_en,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizes_raw_imdb_amazon_posters_to_lightweight_thumbnails() {
        let raw = "https://m.media-amazon.com/images/M/MV5BYzdjMDAxZGItMjI2My00ODA1LTlkNzItOWFjMDU5ZDJlYWY3XkEyXkFqcGc@._V1_.jpg";
        let resized = resize_imdb_image(raw, 600);
        assert!(resized.ends_with("._V1_QL85_UX600_.jpg"));
        assert!(!resized.ends_with("._V1_.jpg"));
    }
}

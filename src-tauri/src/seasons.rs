use chrono::{Datelike, FixedOffset, TimeZone, Timelike, Utc, Weekday};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::catalog_api::anilist_graphql_post;
use crate::error::AppResult;
use crate::mal::normalize_search_text;
use crate::store::CatalogStore;

const SEASONS_CACHE_TTL: Duration = Duration::from_secs(15 * 60);
type AiringCache = Mutex<Option<(Instant, Vec<AiringDayGroup>)>>;
type WallpaperCache = Mutex<Option<(Instant, Vec<WallpaperItem>)>>;

fn airing_calendar_cache() -> &'static AiringCache {
    static CACHE: OnceLock<AiringCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn anime_wallpaper_cache() -> &'static WallpaperCache {
    static CACHE: OnceLock<WallpaperCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonalAnime {
    pub anilist_id: u64,
    pub mal_id: Option<u64>,
    pub mal_url: Option<String>,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub cover_url: String,
    pub banner_url: Option<String>,
    pub status_pt: String,
    pub raw_status: String,
    pub total_episodes: Option<u32>,
    pub next_episode: Option<u32>,
    pub next_airing_at: Option<i64>,
    pub weekday_pt: Option<String>,
    pub airing_time_brt: Option<String>,
    pub score: Option<String>,
    pub studio: Option<String>,
    pub genres: Vec<String>,
    pub format: Option<String>,
    pub season: Option<String>,
    pub season_year: Option<i32>,
    pub synopsis: Option<String>,
    pub matched_slug: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonalFeedResponse {
    pub season: String,
    pub season_pt: String,
    pub year: i32,
    pub items: Vec<SeasonalAnime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiringDayGroup {
    pub weekday: String,
    pub items: Vec<SeasonalAnime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub image_url: String,
    pub cover_url: String,
    pub mal_id: Option<u64>,
    pub matched_slug: Option<String>,
    pub score: Option<String>,
}

pub fn current_season_and_year() -> (&'static str, i32) {
    let now = Utc::now();
    let season = match now.month() {
        1..=3 => "WINTER",
        4..=6 => "SPRING",
        7..=9 => "SUMMER",
        _ => "FALL",
    };
    (season, now.year())
}

pub fn next_season_and_year(season: &str, year: i32) -> (&'static str, i32) {
    match season.to_uppercase().as_str() {
        "WINTER" => ("SPRING", year),
        "SPRING" => ("SUMMER", year),
        "SUMMER" => ("FALL", year),
        _ => ("WINTER", year + 1),
    }
}

pub fn previous_season_and_year(season: &str, year: i32) -> (&'static str, i32) {
    match season.to_uppercase().as_str() {
        "WINTER" => ("FALL", year - 1),
        "SPRING" => ("WINTER", year),
        "SUMMER" => ("SPRING", year),
        _ => ("SUMMER", year),
    }
}

pub fn season_to_pt(season: &str) -> &'static str {
    match season.to_uppercase().as_str() {
        "WINTER" => "Inverno",
        "SPRING" => "Primavera",
        "SUMMER" => "Verão",
        "FALL" => "Outono",
        _ => "Temporada",
    }
}

pub fn status_to_pt(raw: &str) -> &'static str {
    match raw {
        "FINISHED" => "Completo",
        "RELEASING" => "Em lançamento",
        "NOT_YET_RELEASED" => "Em breve",
        "CANCELLED" => "Cancelado",
        "HIATUS" => "Hiato",
        _ => "Desconhecido",
    }
}

pub fn unix_to_brt_weekday_and_time(ts: i64) -> Option<(String, String, u8)> {
    let brt = FixedOffset::west_opt(3 * 3600)?;
    let dt = brt.timestamp_opt(ts, 0).single()?;
    let (day_name, order) = match dt.weekday() {
        Weekday::Mon => ("Segunda-feira", 0u8),
        Weekday::Tue => ("Terça-feira", 1u8),
        Weekday::Wed => ("Quarta-feira", 2u8),
        Weekday::Thu => ("Quinta-feira", 3u8),
        Weekday::Fri => ("Sexta-feira", 4u8),
        Weekday::Sat => ("Sábado", 5u8),
        Weekday::Sun => ("Domingo", 6u8),
    };
    let hhmm = format!("{:02}:{:02} BRT", dt.hour(), dt.minute());
    Some((day_name.to_string(), hhmm, order))
}

#[derive(Debug, Deserialize)]
struct GqlRoot {
    data: Option<GqlData>,
}

#[derive(Debug, Deserialize)]
struct GqlData {
    #[serde(rename = "Page")]
    page: Option<GqlPage>,
}

#[derive(Debug, Deserialize)]
struct GqlPage {
    media: Vec<GqlMedia>,
}

#[derive(Debug, Deserialize)]
struct GqlMedia {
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
}

#[derive(Debug, Deserialize)]
struct GqlTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlCover {
    #[serde(rename = "extraLarge")]
    extra_large: Option<String>,
    large: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlNextAiring {
    #[serde(rename = "airingAt")]
    airing_at: i64,
    episode: u32,
}

#[derive(Debug, Deserialize)]
struct GqlStudios {
    nodes: Vec<GqlStudioNode>,
}

#[derive(Debug, Deserialize)]
struct GqlStudioNode {
    name: String,
}

fn strip_html_tags(raw: &str) -> String {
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
    out.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn map_gql_media(m: GqlMedia, store: Option<&CatalogStore>) -> Option<SeasonalAnime> {
    let romaji = m.title.romaji.clone().or_else(|| m.title.english.clone())?;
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
        .map(|d| strip_html_tags(&d))
        .filter(|s| !s.is_empty());

    let matched_slug = store.and_then(|st| {
        let mut terms = vec![romaji.clone()];
        if let Some(en) = &m.title.english {
            terms.push(en.clone());
        }
        let mal_ids: Vec<u64> = m.id_mal.into_iter().collect();
        st.search_local(&terms, &mal_ids, 1)
            .into_iter()
            .next()
            .filter(|hit| {
                if hit.mal_id.is_some() && hit.mal_id == m.id_mal {
                    return true;
                }
                let hn = normalize_search_text(&hit.title);
                let rn = normalize_search_text(&romaji);
                hn == rn || hn.starts_with(&rn) || rn.starts_with(&hn)
            })
            .map(|hit| hit.slug)
    });

    Some(SeasonalAnime {
        anilist_id: m.id,
        mal_id: m.id_mal,
        mal_url: m
            .id_mal
            .map(|id| format!("https://myanimelist.net/anime/{id}")),
        title_romaji: romaji,
        title_english: m.title.english,
        title_native: m.title.native,
        cover_url,
        banner_url: m.banner_image,
        status_pt,
        raw_status,
        total_episodes: m.episodes,
        next_episode,
        next_airing_at,
        weekday_pt,
        airing_time_brt,
        score,
        studio,
        genres: m.genres,
        format: m.format,
        season: m.season,
        season_year: m.season_year,
        synopsis,
        matched_slug,
    })
}

const SEASON_QUERY: &str = r#"
query ($season: MediaSeason, $seasonYear: Int, $status: MediaStatus, $perPage: Int) {
  Page(perPage: $perPage) {
    media(season: $season, seasonYear: $seasonYear, status: $status, type: ANIME, sort: [POPULARITY_DESC], isAdult: false) {
      id
      idMal
      status
      format
      season
      seasonYear
      episodes
      averageScore
      bannerImage
      description(asHtml: false)
      genres
      title { romaji english native }
      coverImage { extraLarge large }
      nextAiringEpisode { airingAt episode }
      studios(isMain: true) { nodes { name } }
    }
  }
}
"#;

pub async fn fetch_seasonal_animes(
    client: &Client,
    mode: &str,
    custom_season: Option<&str>,
    custom_year: Option<i32>,
    store: Option<&CatalogStore>,
) -> AppResult<SeasonalFeedResponse> {
    let (cur_s, cur_y) = current_season_and_year();
    let (season, year, status_filter) = match mode {
        "previous" => {
            let (ps, py) = previous_season_and_year(cur_s, cur_y);
            (ps.to_string(), py, None)
        }
        "upcoming" => {
            let (ns, ny) = next_season_and_year(cur_s, cur_y);
            (ns.to_string(), ny, Some("NOT_YET_RELEASED"))
        }
        "custom" => {
            let s = custom_season.unwrap_or(cur_s).to_uppercase();
            let y = custom_year.unwrap_or(cur_y);
            (s, y, None)
        }
        _ => (cur_s.to_string(), cur_y, None),
    };

    let mut vars = serde_json::json!({
        "season": season,
        "seasonYear": year,
        "perPage": 42
    });
    if let Some(st) = status_filter {
        vars["status"] = serde_json::Value::String(st.to_string());
    }

    let payload = serde_json::json!({
        "query": SEASON_QUERY,
        "variables": vars
    });
    let parsed: Option<GqlRoot> = anilist_graphql_post(client, &payload)
        .await
        .and_then(|v| serde_json::from_value(v).ok());
    let media = parsed
        .and_then(|r| r.data)
        .and_then(|d| d.page)
        .map(|p| p.media)
        .unwrap_or_default();

    let items: Vec<SeasonalAnime> = media
        .into_iter()
        .filter_map(|m| map_gql_media(m, store))
        .collect();

    Ok(SeasonalFeedResponse {
        season_pt: season_to_pt(&season).to_string(),
        season,
        year,
        items,
    })
}

pub async fn fetch_live_airing_calendar(
    client: &Client,
    store: Option<&CatalogStore>,
) -> AppResult<Vec<AiringDayGroup>> {
    if let Ok(guard) = airing_calendar_cache().lock()
        && let Some((ts, cached)) = guard.as_ref()
        && ts.elapsed() < SEASONS_CACHE_TTL
        && !cached.is_empty()
    {
        return Ok(cached.clone());
    }

    const AIRING_GQL: &str = r#"
    query {
      Page(perPage: 50) {
        media(status: RELEASING, type: ANIME, sort: [POPULARITY_DESC], isAdult: false) {
          id
          idMal
          status
          format
          season
          seasonYear
          episodes
          averageScore
          bannerImage
          description(asHtml: false)
          genres
          title { romaji english native }
          coverImage { extraLarge large }
          nextAiringEpisode { airingAt episode }
          studios(isMain: true) { nodes { name } }
        }
      }
    }
    "#;

    let payload = serde_json::json!({ "query": AIRING_GQL });
    let parsed: Option<GqlRoot> = anilist_graphql_post(client, &payload)
        .await
        .and_then(|v| serde_json::from_value(v).ok());
    let media = parsed
        .and_then(|r| r.data)
        .and_then(|d| d.page)
        .map(|p| p.media)
        .unwrap_or_default();

    let mut by_day: HashMap<u8, (String, Vec<SeasonalAnime>)> = HashMap::new();
    for m in media {
        let Some(item) = map_gql_media(m, store) else {
            continue;
        };
        let Some(ts) = item.next_airing_at else {
            continue;
        };
        let Some((day_name, _, day_order)) = unix_to_brt_weekday_and_time(ts) else {
            continue;
        };
        by_day
            .entry(day_order)
            .or_insert_with(|| (day_name, Vec::new()))
            .1
            .push(item);
    }

    let mut ordered_keys: Vec<u8> = by_day.keys().copied().collect();
    ordered_keys.sort_unstable();

    let mut groups = Vec::with_capacity(ordered_keys.len());
    for key in ordered_keys {
        if let Some((weekday, mut list)) = by_day.remove(&key) {
            list.sort_by_key(|a| a.next_airing_at.unwrap_or(i64::MAX));
            groups.push(AiringDayGroup {
                weekday,
                items: list,
            });
        }
    }
    if !groups.is_empty()
        && let Ok(mut guard) = airing_calendar_cache().lock()
    {
        *guard = Some((Instant::now(), groups.clone()));
    }
    Ok(groups)
}

pub async fn fetch_panoramic_wallpapers(
    client: &Client,
    store: Option<&CatalogStore>,
) -> AppResult<Vec<WallpaperItem>> {
    if let Ok(guard) = anime_wallpaper_cache().lock()
        && let Some((ts, cached)) = guard.as_ref()
        && ts.elapsed() < SEASONS_CACHE_TTL
        && !cached.is_empty()
    {
        return Ok(cached.clone());
    }

    const WALLPAPER_GQL: &str = r#"
    query {
      Page(perPage: 28) {
        media(type: ANIME, sort: [TRENDING_DESC, POPULARITY_DESC], isAdult: false) {
          id
          idMal
          status
          format
          season
          seasonYear
          episodes
          averageScore
          bannerImage
          genres
          title { romaji english native }
          coverImage { extraLarge large }
          studios(isMain: true) { nodes { name } }
        }
      }
    }
    "#;

    let payload = serde_json::json!({ "query": WALLPAPER_GQL });
    let parsed: Option<GqlRoot> = anilist_graphql_post(client, &payload)
        .await
        .and_then(|v| serde_json::from_value(v).ok());
    let media = parsed
        .and_then(|r| r.data)
        .and_then(|d| d.page)
        .map(|p| p.media)
        .unwrap_or_default();

    let mut wallpapers = Vec::new();
    for m in media {
        let Some(mapped) = map_gql_media(m, store) else {
            continue;
        };
        let Some(banner) = mapped.banner_url.clone().filter(|b| !b.is_empty()) else {
            continue;
        };
        wallpapers.push(WallpaperItem {
            id: mapped.anilist_id.to_string(),
            title: mapped.title_romaji,
            subtitle: mapped.title_english.or(mapped.season),
            image_url: banner,
            cover_url: mapped.cover_url,
            mal_id: mapped.mal_id,
            matched_slug: mapped.matched_slug,
            score: mapped.score,
        });
    }
    if !wallpapers.is_empty()
        && let Ok(mut guard) = anime_wallpaper_cache().lock()
    {
        *guard = Some((Instant::now(), wallpapers.clone()));
    }
    Ok(wallpapers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_navigation_should_wrap_years_cleanly() {
        assert_eq!(next_season_and_year("FALL", 2026), ("WINTER", 2027));
        assert_eq!(previous_season_and_year("WINTER", 2026), ("FALL", 2025));
    }

    #[test]
    fn unix_timestamp_should_format_brt_weekday_and_clock() {
        // 2026-12-02 15:00:00 UTC -> 12:00 BRT (Wednesday / Quarta-feira)
        let (day, clock, order) = unix_to_brt_weekday_and_time(1_796_223_600).expect("valid ts");
        assert_eq!(day, "Quarta-feira");
        assert_eq!(clock, "12:00 BRT");
        assert_eq!(order, 2);
    }
}

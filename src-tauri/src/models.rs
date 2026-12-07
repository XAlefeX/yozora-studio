use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnimeSummary {
    pub slug: String,
    pub url: String,
    pub title: String,
    pub cover_url: String,
    pub score: Option<String>,
    pub episode_badge: Option<String>,
    pub format: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub is_new: bool,
    #[serde(default)]
    pub mal_id: Option<u64>,
    #[serde(default)]
    pub alt_titles: Vec<String>,
    #[serde(default)]
    pub last_mod: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeroSlide {
    pub slug: String,
    pub url: String,
    pub title: String,
    pub status: Option<String>,
    pub score: Option<String>,
    pub blurb: String,
    pub cover_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeFeed {
    pub slides: Vec<HeroSlide>,
    pub latest_releases: Vec<AnimeSummary>,
    pub new_animes: Vec<AnimeSummary>,
    pub new_movies: Vec<AnimeSummary>,
    pub recommendations: Vec<AnimeSummary>,
    pub fetched_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleDay {
    pub day: String,
    pub items: Vec<AnimeSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadFormatLink {
    pub link_id: String,
    pub label: String,
    pub codec_tag: String,
    pub url: String,
    pub is_magnet: bool,
    #[serde(default)]
    pub is_shortlink: bool,
    #[serde(default)]
    pub saved_magnet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeGroup {
    pub title: String,
    pub episode_number: Option<u32>,
    pub links: Vec<DownloadFormatLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeDetail {
    pub slug: String,
    pub url: String,
    pub title: String,
    pub alt_titles: Vec<String>,
    pub english_title: Option<String>,
    pub native_title: Option<String>,
    pub mal_id: Option<u64>,
    pub mal_url: Option<String>,
    pub cover_url: String,
    pub synopsis: String,
    pub score: Option<String>,
    pub status: Option<String>,
    pub format: Option<String>,
    pub studio: Option<String>,
    pub season: Option<String>,
    pub total_episodes: Option<String>,
    pub duration: Option<String>,
    pub premiered: Option<String>,
    pub subtitles: Option<String>,
    pub genres: Vec<String>,
    pub episodes: Vec<EpisodeGroup>,
    pub recommendations: Vec<AnimeSummary>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MalCandidate {
    pub mal_id: u64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub synonyms: Vec<String>,
    pub cover_url: Option<String>,
    pub mal_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub query: String,
    pub mal_matches: Vec<MalCandidate>,
    pub results: Vec<AnimeSummary>,
    pub searched_terms: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeUpdate {
    pub slug: String,
    pub title: String,
    pub cover_url: String,
    pub previous_badge: Option<String>,
    pub new_badge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewReleasesReport {
    pub new_animes: Vec<AnimeSummary>,
    pub updated_episodes: Vec<EpisodeUpdate>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogStats {
    pub total_indexed: usize,
    pub detailed_count: usize,
    pub saved_magnets_count: usize,
    pub new_releases_count: usize,
    pub last_sync_at: Option<String>,
    pub last_check_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoSyncRule {
    pub key: String,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub anime_title: String,
    pub cover_url: Option<String>,
    pub folder_path: String,
    pub darkmahou_slug: Option<String>,
    pub enabled: bool,
    pub last_checked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesAutoSyncRule {
    pub imdb_id: String,
    pub title: String,
    pub title_original: String,
    pub poster_url: Option<String>,
    pub folder_path: String,
    pub season: u32,
    pub auto_subtitle_ptbr: bool,
    pub enabled: bool,
    pub last_checked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedAnimeFolderMeta {
    pub key: String,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub display_title: String,
    pub cover_url: Option<String>,
    pub raw_status: String,
    pub total_episodes: Option<u32>,
    pub expected_aired: Option<u32>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedCatalog {
    pub summaries: HashMap<String, AnimeSummary>,
    pub details: HashMap<String, AnimeDetail>,
    pub saved_magnets: HashMap<String, String>,
    #[serde(default)]
    pub resolved_shortlinks: HashMap<String, String>,
    #[serde(default)]
    pub default_download_dir: Option<String>,
    #[serde(default)]
    pub cinema_download_dir: Option<String>,
    #[serde(default)]
    pub manga_download_dir: Option<String>,
    #[serde(default)]
    pub app_language: Option<String>,
    #[serde(default)]
    pub translations: HashMap<String, String>,
    #[serde(default)]
    pub auto_sync_rules: HashMap<String, AutoSyncRule>,
    #[serde(default)]
    pub series_auto_sync_rules: HashMap<String, SeriesAutoSyncRule>,
    #[serde(default)]
    pub folder_meta_cache: HashMap<String, CachedAnimeFolderMeta>,
    pub last_sync_at: Option<String>,
    pub last_check_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BypassResult {
    pub input_url: String,
    pub magnet_uri: String,
    pub display_name: Option<String>,
    pub from_cache: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortlinkProgressEvent {
    pub short_url: String,
    pub canonical_key: String,
    pub link_id: Option<String>,
    pub step: u8,
    pub total_steps: u8,
    pub remaining_seconds: u32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortlinkResolvedEvent {
    pub short_url: String,
    pub canonical_key: String,
    pub link_id: Option<String>,
    pub magnet_uri: String,
    pub display_name: Option<String>,
}

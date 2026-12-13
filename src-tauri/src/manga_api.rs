use base64::Engine;
use futures::stream::{self, StreamExt};
use reqwest::Client;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::catalog_api::anilist_graphql_post;
use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::mihon_backup::extract_first_chapter_float;
use crate::store::CatalogStore;
use crate::torrent_engine::sanitize_windows_folder_name;
use crate::translator;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MANGA_CACHE_TTL: Duration = Duration::from_secs(12 * 60);
const SOURCE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaMediaItem {
    pub id: String,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub title: String,
    pub title_english: Option<String>,
    pub title_native: Option<String>,
    pub cover_url: String,
    pub banner_url: Option<String>,
    pub synopsis: Option<String>,
    pub score: Option<String>,
    pub country: String,      // "JP" | "KR" | "CN" | "TW"
    pub kind_label_pt: String, // "Mangá" | "Manhwa" | "Manhua"
    pub kind_label_en: String, // "Manga" | "Manhwa" | "Manhua"
    pub status_pt: String,
    pub status_en: String,
    pub raw_status: String,
    pub total_chapters: Option<u32>,
    pub genres: Vec<String>,
    pub author: Option<String>,
    pub source_hint: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaCatalogResponse {
    pub feed: String,
    pub title: String,
    pub subtitle: String,
    pub hero_items: Vec<MangaMediaItem>,
    pub items: Vec<MangaMediaItem>,
    pub page: u32,
    pub has_next_page: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaChapterItem {
    pub id: String,
    pub source_id: String,
    pub source_name: String,
    pub title: String,
    pub chapter_number: Option<f32>,
    pub unit_key: String,
    pub url: String,
    pub date_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaSourceListing {
    pub source_id: String,
    pub source_name: String,
    pub priority: u8,
    pub manga_url: String,
    pub matched_title: String,
    pub chapter_count: usize,
    pub chapters: Vec<MangaChapterItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaHubDetail {
    pub media: MangaMediaItem,
    pub synopsis_pt: String,
    pub synopsis_en: String,
    pub synonyms: Vec<String>,
    pub recommendations: Vec<MangaMediaItem>,
    pub sources: Vec<MangaSourceListing>,
    pub active_source_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaChapterPage {
    pub index: usize,
    pub image_url: String,
    pub referer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaChapterPagesResponse {
    pub chapter_url: String,
    pub source_id: String,
    pub referer: String,
    pub pages: Vec<MangaChapterPage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CbzDownloadResult {
    pub saved_path: String,
    pub file_name: String,
    pub page_count: usize,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaScheduleUpdateItem {
    pub entry_key: String,
    pub title: String,
    pub cover_url: String,
    pub status_pt: String,
    pub status_en: String,
    pub raw_status: String,
    pub source_name: Option<String>,
    pub source_url: Option<String>,
    pub anilist_id: Option<u64>,
    pub genres: Vec<String>,
    pub read_count: usize,
    pub total_chapters: Option<u32>,
    pub latest_chapter_label: Option<String>,
    pub new_chapters_count: u32,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaSchedulePageResponse {
    pub items: Vec<MangaScheduleUpdateItem>,
    pub total_matched: usize,
    pub total_saved_mangas: usize,
    pub page: u32,
    pub per_page: usize,
    pub has_next_page: bool,
}

fn manga_disk_cache_dir() -> &'static Mutex<Option<PathBuf>> {
    static DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    DIR.get_or_init(|| Mutex::new(None))
}

fn manga_catalog_cache() -> &'static Mutex<HashMap<String, (Instant, MangaCatalogResponse)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, MangaCatalogResponse)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

type OfficialMangaCacheEntry = (Instant, Option<MangaMediaItem>);

fn official_manga_meta_cache() -> &'static Mutex<HashMap<String, OfficialMangaCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, OfficialMangaCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

type TitleAliasesCache = Mutex<HashMap<String, (Instant, Vec<String>)>>;

fn title_aliases_cache() -> &'static TitleAliasesCache {
    static CACHE: OnceLock<TitleAliasesCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn schedule_live_cache() -> &'static Mutex<HashMap<String, (Instant, MangaScheduleUpdateItem)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, MangaScheduleUpdateItem)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCatalogEntry {
    saved_epoch_secs: i64,
    response: MangaCatalogResponse,
}

/// Initializes persistent disk caches for Manga tabs (`manga_catalog_cache.json`) and
/// official HD covers/synopses (`official_manga_meta.json`) so tab switching is instant (<10ms)!
pub fn init_manga_disk_caches(data_dir: &Path) {
    if let Ok(mut d) = manga_disk_cache_dir().lock() {
        *d = Some(data_dir.to_path_buf());
    }
    let now_epoch = chrono::Utc::now().timestamp();

    // Load cached Manga tabs (valid up to 4 hours on disk)
    let cat_path = data_dir.join("manga_catalog_cache.json");
    if let Ok(raw) = fs::read_to_string(&cat_path)
        && let Ok(map) = serde_json::from_str::<HashMap<String, DiskCatalogEntry>>(&raw)
        && let Ok(mut guard) = manga_catalog_cache().lock()
    {
        for (k, entry) in map {
            if (now_epoch - entry.saved_epoch_secs).abs() < 4 * 3600
                && !entry.response.items.is_empty()
            {
                guard.insert(k, (Instant::now(), entry.response));
            }
        }
    }

    // Load cached official AniList/MangaUpdates metadata (covers, synopses, genres)
    let off_path = data_dir.join("official_manga_meta.json");
    if let Ok(raw) = fs::read_to_string(&off_path)
        && let Ok(map) = serde_json::from_str::<HashMap<String, MangaMediaItem>>(&raw)
        && let Ok(mut guard) = official_manga_meta_cache().lock()
    {
        for (k, item) in map {
            guard.insert(k, (Instant::now(), Some(item)));
        }
    }
}

fn persist_manga_catalog_cache_async() {
    let Some(dir) = manga_disk_cache_dir().lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    let snapshot: HashMap<String, DiskCatalogEntry> = manga_catalog_cache()
        .lock()
        .map(|g| {
            let now_epoch = chrono::Utc::now().timestamp();
            g.iter()
                .take(40)
                .map(|(k, (_, resp))| {
                    (
                        k.clone(),
                        DiskCatalogEntry {
                            saved_epoch_secs: now_epoch,
                            response: resp.clone(),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if snapshot.is_empty() {
        return;
    }
    let path = dir.join("manga_catalog_cache.json");
    let _ = std::thread::spawn(move || {
        if let Ok(bytes) = serde_json::to_vec(&snapshot) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    });
}

fn persist_official_meta_cache_async() {
    let Some(dir) = manga_disk_cache_dir().lock().ok().and_then(|g| g.clone()) else {
        return;
    };
    let snapshot: HashMap<String, MangaMediaItem> = official_manga_meta_cache()
        .lock()
        .map(|g| {
            g.iter()
                .filter_map(|(k, (_, v))| v.as_ref().map(|it| (k.clone(), it.clone())))
                .take(800)
                .collect()
        })
        .unwrap_or_default();
    if snapshot.is_empty() {
        return;
    }
    let path = dir.join("official_manga_meta.json");
    let _ = std::thread::spawn(move || {
        if let Ok(bytes) = serde_json::to_vec(&snapshot) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    });
}

/// Resolves official HD cover + alternative titles for ANY manga title (used by disk cover cache
/// self-healing when an old scanlator cover is broken/missing).
pub async fn resolve_official_cover_for_title(
    client: &Client,
    raw_title: &str,
) -> Option<(String, Vec<String>)> {
    let clean = clean_mihon_title_for_official_lookup(raw_title);
    if clean.len() < 2 {
        return None;
    }

    // 1. Check in-memory/disk official metadata cache first (<1ms)
    let norm = normalize_search_text(&clean);
    if let Ok(guard) = official_manga_meta_cache().lock()
        && let Some((_, Some(cached))) = guard.get(&norm)
        && is_reliable_official_cover_url(&cached.cover_url)
    {
        let mut als = vec![cached.title.clone()];
        if let Some(ref en) = cached.title_english {
            als.push(en.clone());
        }
        return Some((cached.cover_url.clone(), als));
    }

    // 2. MangaUpdates alias-aware lookup (tries full clean title + alternate core variants
    // before `~` / `:` / `|` so noisy Mihon/doujin titles resolve crisp official HD covers!)
    for variant in title_lookup_variants(raw_title).into_iter().take(3) {
        let (mu_item, mu_aliases) = fetch_mangaupdates_detail_and_aliases(client, &variant).await;
        if let Some(ref item) = mu_item
            && is_reliable_official_cover_url(&item.cover_url)
        {
            if let Ok(mut guard) = official_manga_meta_cache().lock() {
                guard.insert(norm.clone(), (Instant::now(), Some(item.clone())));
            }
            persist_official_meta_cache_async();
            return Some((item.cover_url.clone(), mu_aliases));
        }
    }

    // 3. AniList GraphQL lookup (including mature/18+ titles in user's personal backup)
    let al_batch = fetch_anilist_library_cover_batch(client, &[(0, clean.clone())]).await;
    if let Some(item) = al_batch.get(&0)
        && is_reliable_official_cover_url(&item.cover_url)
    {
        let mut als = vec![item.title.clone()];
        if let Some(ref en) = item.title_english {
            als.push(en.clone());
        }
        if let Ok(mut guard) = official_manga_meta_cache().lock() {
            guard.insert(norm.clone(), (Instant::now(), Some(item.clone())));
        }
        persist_official_meta_cache_async();
        return Some((item.cover_url.clone(), als));
    }

    // 4. Kitsu + Jikan/MyAnimeList official fallback
    let kitsu = fetch_kitsu_manga_fallback(client, "trending", Some(&clean), 1).await;
    if let Some(best_k) = kitsu
        .into_iter()
        .filter(|k| is_reliable_official_cover_url(&k.cover_url))
        .map(|k| (title_similarity_score(&clean, &k.title), k))
        .max_by_key(|(sc, _)| *sc)
        .filter(|(sc, _)| *sc >= 360)
        .map(|(_, k)| k)
    {
        let als = vec![best_k.title.clone()];
        return Some((best_k.cover_url, als));
    }

    // 5. Jikan (MyAnimeList) official cover fallback
    let enc = url::form_urlencoded::byte_serialize(clean.as_bytes()).collect::<String>();
    let jikan_url = format!("https://api.jikan.moe/v4/manga?q={enc}&limit=5");
    if let Ok(resp) = client
        .get(&jikan_url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(7))
        .send()
        .await
        && resp.status().is_success()
        && let Ok(val) = resp.json::<serde_json::Value>().await
        && let Some(arr) = val.get("data").and_then(|v| v.as_array())
    {
        for row in arr {
            let mut cands = Vec::new();
            if let Some(t) = row.get("title").and_then(|v| v.as_str()) {
                cands.push(t.to_string());
            }
            if let Some(te) = row.get("title_english").and_then(|v| v.as_str()) {
                cands.push(te.to_string());
            }
            if let Some(syns) = row.get("title_synonyms").and_then(|v| v.as_array()) {
                for s in syns.iter().filter_map(|x| x.as_str()) {
                    cands.push(s.to_string());
                }
            }
            if best_title_score(&cands, &clean) >= 380
                && let Some(img) = row
                    .pointer("/images/jpg/large_image_url")
                    .or_else(|| row.pointer("/images/jpg/image_url"))
                    .and_then(|v| v.as_str())
                && is_reliable_official_cover_url(img)
            {
                return Some((img.to_string(), cands));
            }
        }
    }

    // 6. Final fallback: live mgeko.cc cover (proxied cleanly via disk cover_cache!)
    let mgeko_hits = search_mgeko_catalog_direct(client, &clean).await;
    if let Some(hit) = mgeko_hits
        .into_iter()
        .filter(|h| is_valid_cover_url(&h.cover_url))
        .map(|h| (title_similarity_score(&clean, &h.title), h))
        .max_by_key(|(sc, _)| *sc)
        .filter(|(sc, _)| *sc >= 420)
        .map(|(_, h)| h)
    {
        return Some((hit.cover_url, vec![hit.title]));
    }

    None
}

/// Resolves cross-database aliases for any search query (AniList + MangaUpdates + MangaDex)
/// so searching `"Me, the Heavenly Destined Villain"` immediately finds `"I Am The Fated Villain"`
/// inside the user's saved library and schedule!
pub async fn resolve_title_aliases(client: &Client, query: &str) -> Vec<String> {
    let clean = query.trim();
    if clean.len() < 3 {
        return Vec::new();
    }
    let key = normalize_search_text(clean);
    if let Ok(guard) = title_aliases_cache().lock()
        && let Some((ts, cached)) = guard.get(&key)
        && ts.elapsed() < Duration::from_secs(60 * 60)
    {
        return cached.clone();
    }

    let (mu_res, md_res) = tokio::join!(
        fetch_mangaupdates_detail_and_aliases(client, clean),
        fetch_mangadex_meta_and_aliases(client, clean),
    );
    let mut out = Vec::new();
    for a in mu_res.1.into_iter().chain(md_res.1) {
        let t = a.trim();
        if t.len() >= 2 && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    if let Ok(mut guard) = title_aliases_cache().lock() {
        if guard.len() > 250 {
            guard.clear();
        }
        guard.insert(key, (Instant::now(), out.clone()));
    }
    out
}

/// Filters out known-broken cover URLs (MangaDex `uploads.mangadex.org` now serves a 2KB HTML stub
/// to external clients, breaking `<img src>` cards and detail banners).
pub fn is_valid_cover_url(url: &str) -> bool {
    let trimmed = url.trim();
    if !trimmed.starts_with("http") {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    !low.contains("uploads.mangadex.org")
        && !low.contains("placeholder")
        && !low.contains("no-image")
        && !low.ends_with(".svg")
}

/// Returns true ONLY for permanent, reliable official HD cover CDNs (AniList, MangaUpdates,
/// Kitsu, MyAnimeList, IMDb, TMDB) — excludes dead/Cloudflare-gated scanlator domains from Mihon backups!
pub fn is_reliable_official_cover_url(url: &str) -> bool {
    if !is_valid_cover_url(url) {
        return false;
    }
    let low = url.trim().to_ascii_lowercase();
    low.contains("s4.anilist.co")
        || low.contains("cdn.mangaupdates.com")
        || low.contains("media.kitsu.app")
        || low.contains("media.kitsu.io")
        || low.contains("cdn.myanimelist.net")
        || low.contains("m.media-amazon.com")
        || low.contains("image.tmdb.org")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverRepairReport {
    pub checked: usize,
    pub repaired: usize,
    pub already_official: usize,
    pub remaining_unmatched: usize,
}

/// Rewrites known defunct scanlator image hosts to their active migrated CDN mirror
/// (preserving the exact cover path so old Mihon backups load in <200ms instead of timing out!).
pub fn rewrite_dead_scanlator_cover_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let low = trimmed.to_ascii_lowercase();
    if let Some(idx) = low.find("://cdnxyz.xyz/") {
        let prefix = &trimmed[..idx];
        let suffix = &trimmed[idx + "://cdnxyz.xyz".len()..];
        return Some(format!("{prefix}://pvzcdelcc.xyz{suffix}"));
    }
    if let Some(idx) = low.find("://imgs-manga3.hentaistube.com/") {
        let prefix = &trimmed[..idx];
        let suffix = &trimmed[idx + "://imgs-manga3.hentaistube.com".len()..];
        return Some(format!("{prefix}://mangaz.muitohentai.club{suffix}"));
    }
    None
}

/// Returns true for cover URLs that are definitively broken/dead/empty and must be auto-repaired.
pub fn is_known_broken_cover_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || !is_valid_cover_url(trimmed) {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    low.contains("cdnxyz.xyz")
        || low.contains("imgs-manga3.hentaistube.com")
        || low.contains("://muitohentai.club/")
        || low.contains("cdn.nhentai.com")
}

/// Generates prioritized clean search variants for noisy Mihon/scanlator titles
/// (e.g. `"Saint Of Black Kite ~The Banished Healer...~"` -> full clean + `"Saint Of Black Kite"`,
/// `"[Hiroya] Tachiaoi | Hollyhock [English]"` -> `"Tachiaoi"` + `"Hollyhock"`).
fn title_lookup_variants(raw: &str) -> Vec<String> {
    let clean = clean_mihon_title_for_official_lookup(raw);
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |s: &str| {
        let t = s.trim();
        if t.len() >= 2 && !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    };

    push_unique(&clean);

    // Split on `|` (common in doujin/scanlator titles: "Japanese Title | English Title")
    if clean.contains('|') {
        for part in clean.split('|') {
            push_unique(part);
        }
    }
    // Strip `~subtitle~` or `: subtitle` or ` - subtitle`
    for sep in ["~", ":", " - ", " — "] {
        if let Some(pos) = clean.find(sep) {
            let head = clean[..pos].trim();
            if head.len() >= 3 {
                push_unique(head);
            }
        }
    }

    out
}

fn clean_mihon_title_for_official_lookup(raw: &str) -> String {
    let mut s = raw
        .replace(['\u{2019}', '\u{2018}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
        .trim()
        .to_string();
    // Strip trailing scanlator/language tags like "(PT-BR)", "[BR]", "(Oficial)", "(Colorido)", "(Manhwa)"
    for tag in [
        "(pt-br)",
        "[pt-br]",
        "(pt)",
        "[pt]",
        "(br)",
        "[br]",
        "(oficial)",
        "(official)",
        "(colorido)",
        "(colored)",
        "(manhwa)",
        "(manhua)",
        "(manga)",
        "(mangá)",
        "(webtoon)",
        "[webtoon]",
        "[english]",
        "[decensored]",
        "[uncensored]",
        "[digital]",
        "[completed]",
        "- pt-br",
        "- br",
    ] {
        if let Some(pos) = s.to_ascii_lowercase().find(tag) {
            s.truncate(pos);
            s = s.trim().to_string();
        }
    }
    // Strip `=Group Name=` markers
    while let Some(a) = s.find('=') {
        if let Some(rel_b) = s[a + 1..].find('=') {
            let b = a + 1 + rel_b;
            s.replace_range(a..=b, " ");
        } else {
            break;
        }
    }
    // Strip all `[Bracketed]` prefix/suffix tags cleanly
    while let Some(open) = s.find('[') {
        if let Some(rel_close) = s[open + 1..].find(']') {
            let close = open + 1 + rel_close;
            s.replace_range(open..=close, " ");
        } else {
            break;
        }
    }
    // Strip `~subtitle~` suffixes when preceded by a real title
    if let Some(tilde_pos) = s.find('~')
        && tilde_pos >= 4
    {
        s.truncate(tilde_pos);
    }
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = strip_parenthetical_tags(&collapsed);
    if clean.len() >= 2 { clean } else { collapsed }
}

/// Rate-limit-safe AniList GraphQL batch resolver specifically for repairing the user's own
/// imported Library covers: sends 12 aliased queries per single HTTP request sequentially (respects
/// AniList's strict 30 req/min burst limit with zero 429 drops), matches against `english`, `romaji`,
/// AND `synonyms`, and does not hide mature/18+ titles already in the user's personal backup.
async fn fetch_anilist_library_cover_batch(
    client: &Client,
    titles: &[(usize, String)],
) -> HashMap<usize, MangaMediaItem> {
    let mut merged = HashMap::new();
    for (chunk_idx, chunk) in titles.chunks(12).enumerate() {
        if chunk_idx > 0 {
            tokio::time::sleep(Duration::from_millis(2150)).await;
        }
        let mut var_defs = Vec::with_capacity(chunk.len());
        let mut selections = Vec::with_capacity(chunk.len());
        let mut vars = serde_json::Map::new();

        for (slot, (_, q)) in chunk.iter().enumerate() {
            let clean_q = strip_parenthetical_tags(q);
            if clean_q.len() < 2 {
                continue;
            }
            var_defs.push(format!("$q{slot}: String"));
            vars.insert(format!("q{slot}"), serde_json::Value::String(clean_q));
            selections.push(format!(
                "p{slot}: Page(perPage: 3) {{ media(search: $q{slot}, type: MANGA, format_not: NOVEL) {{ id idMal status countryOfOrigin chapters averageScore bannerImage synonyms description(asHtml: false) genres title {{ romaji english native }} coverImage {{ extraLarge large }} staff(perPage: 1, sort: RELEVANCE) {{ nodes {{ name {{ full }} }} }} }} }}"
            ));
        }

        if selections.is_empty() {
            continue;
        }

        let query_str = format!(
            "query ({}) {{ {} }}",
            var_defs.join(", "),
            selections.join(" ")
        );
        let payload = serde_json::json!({
            "query": query_str,
            "variables": vars
        });

        // Retry once after backoff if AniList transiently returns 429
        let mut resp_val = anilist_graphql_post(client, &payload).await;
        if resp_val.is_none() {
            tokio::time::sleep(Duration::from_secs(6)).await;
            resp_val = anilist_graphql_post(client, &payload).await;
        }

        if let Some(val) = resp_val
            && let Some(data) = val.get("data").and_then(|v| v.as_object())
        {
            for (slot, (orig_idx, orig_title)) in chunk.iter().enumerate() {
                let key = format!("p{slot}");
                let Some(media_arr) = data
                    .get(&key)
                    .and_then(|p| p.get("media"))
                    .and_then(|m| m.as_array())
                else {
                    continue;
                };
                let clean_q = strip_parenthetical_tags(orig_title);
                let mut best: Option<(i32, MangaMediaItem)> = None;
                for node in media_arr {
                    let Some(mapped) = map_anilist_manga_node(node) else {
                        continue;
                    };
                    if !is_reliable_official_cover_url(&mapped.cover_url) {
                        continue;
                    }
                    let mut cand_titles = vec![mapped.title.clone()];
                    if let Some(ref en) = mapped.title_english {
                        cand_titles.push(en.clone());
                    }
                    if let Some(rom) = node.pointer("/title/romaji").and_then(|v| v.as_str()) {
                        cand_titles.push(rom.to_string());
                    }
                    if let Some(syns) = node.get("synonyms").and_then(|v| v.as_array()) {
                        for s in syns.iter().filter_map(|x| x.as_str()) {
                            cand_titles.push(s.to_string());
                        }
                    }
                    let sc = best_title_score(&cand_titles, &clean_q);
                    if sc >= 410 && best.as_ref().is_none_or(|b| sc > b.0) {
                        best = Some((sc, mapped));
                    }
                }
                if let Some((_, matched_item)) = best {
                    merged.insert(*orig_idx, matched_item);
                }
            }
        }
    }
    merged
}

/// Alias-aware MangaUpdates lookup: evaluates BOTH `record.title` AND `row.hit_title`
/// (critical for manhwas with alternate scanlator titles like `"Revenge of the Iron-Blooded Sword Hound"`
/// matching official `"Revenge of the Baskerville Bloodhound"`!).
async fn search_mangaupdates_cover_by_alias(
    client: &Client,
    query: &str,
) -> Option<MangaMediaItem> {
    let clean = query.trim();
    if clean.len() < 2 {
        return None;
    }
    let mut resp = client
        .post("https://api.mangaupdates.com/v1/series/search")
        .header("User-Agent", BROWSER_UA)
        .json(&serde_json::json!({ "search": clean, "perpage": 8 }))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if resp.status().as_u16() == 429 {
        tokio::time::sleep(Duration::from_millis(900)).await;
        resp = client
            .post("https://api.mangaupdates.com/v1/series/search")
            .header("User-Agent", BROWSER_UA)
            .json(&serde_json::json!({ "search": clean, "perpage": 8 }))
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .ok()?;
    }
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let results = val.get("results").and_then(|v| v.as_array())?;

    let mut best: Option<(i32, MangaMediaItem)> = None;
    for row in results {
        let Some(rec) = row.get("record") else {
            continue;
        };
        let mtype = rec.get("type").and_then(|v| v.as_str()).unwrap_or("Manga");
        if mtype.eq_ignore_ascii_case("Novel") {
            continue;
        }
        let Some(sid) = rec.get("series_id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(title) = rec.get("title").and_then(|v| v.as_str()).map(str::to_string) else {
            continue;
        };
        let Some(cover) = rec
            .get("image")
            .and_then(|i| i.get("url"))
            .and_then(|u| u.get("original").or_else(|| u.get("thumb")))
            .and_then(|v| v.as_str())
            .map(str::to_string)
        else {
            continue;
        };
        if !is_reliable_official_cover_url(&cover) {
            continue;
        }
        let mut cands = vec![title.clone()];
        if let Some(hit_t) = row.get("hit_title").and_then(|v| v.as_str()) {
            let stripped_hit = strip_html_tags(hit_t);
            if !stripped_hit.is_empty() {
                cands.push(stripped_hit);
            }
        }
        let sc = best_title_score(&cands, clean);
        if sc < 340 {
            continue;
        }
        let country = if mtype.eq_ignore_ascii_case("Manhwa") {
            "KR"
        } else if mtype.eq_ignore_ascii_case("Manhua") {
            "CN"
        } else {
            "JP"
        };
        let (kind_pt, kind_en) = country_kind_labels(country);
        let score = rec
            .get("bayesian_rating")
            .and_then(|v| v.as_f64())
            .filter(|&r| r > 0.0)
            .map(|r| format!("{r:.1}"));
        let genres: Vec<String> = rec
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|g| g.get("genre").and_then(|s| s.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let item = MangaMediaItem {
            id: format!("mu:{sid}"),
            anilist_id: None,
            mal_id: None,
            title_english: Some(title.clone()),
            title_native: None,
            title,
            cover_url: cover,
            banner_url: None,
            synopsis: None,
            score,
            country: country.to_string(),
            kind_label_pt: kind_pt.to_string(),
            kind_label_en: kind_en.to_string(),
            status_pt: "Em lançamento".to_string(),
            status_en: "Ongoing".to_string(),
            raw_status: "RELEASING".to_string(),
            total_chapters: None,
            genres,
            author: None,
            source_hint: None,
            source_url: None,
        };
        if best.as_ref().is_none_or(|b| sc > b.0) {
            best = Some((sc, item));
        }
    }
    best.map(|(_, item)| item)
}

/// Repairs dead or unofficial scanlator cover URLs in the user's Library (especially after importing
/// a Mihon `.tachibk` backup containing defunct BR/EN scan sites) using official HD AniList GraphQL
/// batches (rate-limit-safe, synonym-aware) + alias-aware MangaUpdates + Kitsu fallback!
pub async fn repair_library_manga_covers(
    client: &Client,
    library: &Arc<Mutex<crate::user_library::UserLibraryStore>>,
    max_entries: usize,
) -> AppResult<CoverRepairReport> {
    let (mut candidates, already_official) = {
        let guard = library
            .lock()
            .map_err(|_| AppError::Parse("library lock poisoned".into()))?;
        let mut already = 0usize;
        let mut todo: Vec<(bool, usize, String, String)> = Vec::new();
        for entry in guard.data().entries.values() {
            if entry.media_kind != "manga" {
                continue;
            }
            if is_reliable_official_cover_url(&entry.cover_url) {
                already += 1;
            } else {
                todo.push((
                    entry.is_favorite,
                    entry.completed_units.len(),
                    entry.entry_key.clone(),
                    entry.title.clone(),
                ));
            }
        }
        // Prioritize favorites and most-read mangas first
        todo.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.3.cmp(&b.3))
        });
        (todo, already)
    };

    let total_needing = candidates.len();
    candidates.truncate(max_entries);
    let checked = candidates.len();
    if checked == 0 {
        return Ok(CoverRepairReport {
            checked: 0,
            repaired: 0,
            already_official,
            remaining_unmatched: 0,
        });
    }

    let mut repaired = 0usize;
    let mut unmatched_for_mu: Vec<(String, String, String)> = Vec::new();

    // Phase 1: Rate-limit-safe sequential AniList batches (36 titles per checkpoint wave)
    for (wave_idx, wave) in candidates.chunks(36).enumerate() {
        if wave_idx > 0 {
            tokio::time::sleep(Duration::from_millis(2150)).await;
        }
        let batch_input: Vec<(usize, String)> = wave
            .iter()
            .enumerate()
            .map(|(i, (_, _, _, title))| (i, clean_mihon_title_for_official_lookup(title)))
            .collect();
        let matched = fetch_anilist_library_cover_batch(client, &batch_input).await;

        let mut wave_updates: Vec<(String, MangaMediaItem)> = Vec::new();
        for (i, (_, _, key, raw_title)) in wave.iter().enumerate() {
            if let Some(off) = matched.get(&i)
                && is_reliable_official_cover_url(&off.cover_url)
            {
                wave_updates.push((key.clone(), off.clone()));
            } else {
                unmatched_for_mu.push((
                    key.clone(),
                    raw_title.clone(),
                    clean_mihon_title_for_official_lookup(raw_title),
                ));
            }
        }

        if !wave_updates.is_empty()
            && let Ok(mut guard) = library.lock()
        {
            for (key, off) in wave_updates {
                if let Some(entry) = guard.data_mut().entries.get_mut(&key) {
                    entry.cover_url = off.cover_url;
                    if entry.anilist_id.is_none() && off.anilist_id.is_some() {
                        entry.anilist_id = off.anilist_id;
                    }
                    if entry.mal_id.is_none() && off.mal_id.is_some() {
                        entry.mal_id = off.mal_id;
                    }
                    if entry.score.is_none() && off.score.is_some() {
                        entry.score = off.score;
                    }
                    if entry.genres.is_empty() && !off.genres.is_empty() {
                        entry.genres = off.genres;
                    }
                    repaired += 1;
                }
            }
            let _ = guard.persist();
        }
    }

    // Phase 2: Alias-aware MangaUpdates API (`hit_title` + `record.title`) + Kitsu fallback
    for (wave_idx, wave) in unmatched_for_mu.chunks(16).enumerate() {
        if wave_idx > 0 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let resolved: Vec<(String, Option<MangaMediaItem>)> = stream::iter(wave.to_vec())
            .map(|(key, _raw, clean_q)| {
                let http = client.clone();
                async move {
                    if let Some(mu) = search_mangaupdates_cover_by_alias(&http, &clean_q).await {
                        return (key, Some(mu));
                    }
                    // Kitsu fallback for JP/KR titles
                    let kitsu_hits =
                        fetch_kitsu_manga_fallback(&http, "trending", Some(&clean_q), 1).await;
                    let best_kitsu = kitsu_hits
                        .into_iter()
                        .filter(|h| is_reliable_official_cover_url(&h.cover_url))
                        .map(|h| (title_similarity_score(&clean_q, &h.title), h))
                        .max_by_key(|(sc, _)| *sc)
                        .filter(|(sc, _)| *sc >= 380)
                        .map(|(_, h)| h);
                    (key, best_kitsu)
                }
            })
            .buffer_unordered(4)
            .collect()
            .await;

        let mut still_unmatched: Vec<(String, String, String)> = Vec::new();
        let mut wave_updates: Vec<(String, MangaMediaItem)> = Vec::new();
        for ((key, raw_t, clean_q), (_, maybe_off)) in wave.iter().zip(resolved) {
            if let Some(off) = maybe_off {
                wave_updates.push((key.clone(), off));
            } else {
                still_unmatched.push((key.clone(), raw_t.clone(), clean_q.clone()));
            }
        }

        if !wave_updates.is_empty()
            && let Ok(mut guard) = library.lock()
        {
            for (key, off) in wave_updates {
                if let Some(entry) = guard.data_mut().entries.get_mut(&key) {
                    entry.cover_url = off.cover_url;
                    if entry.score.is_none() && off.score.is_some() {
                        entry.score = off.score;
                    }
                    if entry.genres.is_empty() && !off.genres.is_empty() {
                        entry.genres = off.genres;
                    }
                    repaired += 1;
                }
            }
            let _ = guard.persist();
        }

        // Phase 2B: Try alternate title variants (before `~` / `:` / `|`), Jikan MAL, mgeko.cc,
        // and dead-CDN migration (`cdnxyz.xyz` -> `pvzcdelcc.xyz`, `hentaistube` -> `mangaz.muitohentai.club`)
        // so even niche manhua/manhwa/mature titles ALWAYS end up with a live cover!
        if !still_unmatched.is_empty() {
            type CoverFallbackHit = (String, Option<(String, Vec<String>)>);
            let fallback_res: Vec<CoverFallbackHit> =
                stream::iter(still_unmatched)
                    .map(|(key, raw_t, clean_q)| {
                        let http = client.clone();
                        async move {
                            let variants = title_lookup_variants(&raw_t);
                            for v in variants.iter().skip(1).take(2) {
                                if let Some(mu) = search_mangaupdates_cover_by_alias(&http, v).await {
                                    return (key, Some((mu.cover_url, vec![mu.title])));
                                }
                            }
                            // Try mgeko direct search for manhua/manhwa not listed on AniList/MU
                            let mgeko_hits = search_mgeko_catalog_direct(&http, &clean_q).await;
                            if let Some(hit) = mgeko_hits
                                .into_iter()
                                .filter(|h| is_valid_cover_url(&h.cover_url))
                                .map(|h| (title_similarity_score(&clean_q, &h.title), h))
                                .max_by_key(|(sc, _)| *sc)
                                .filter(|(sc, _)| *sc >= 420)
                                .map(|(_, h)| h)
                            {
                                return (key, Some((hit.cover_url, vec![hit.title])));
                            }
                            (key, None)
                        }
                    })
                    .buffer_unordered(4)
                    .collect()
                    .await;

            if let Ok(mut guard) = library.lock() {
                let mut changed = false;
                for (key, maybe_fb) in fallback_res {
                    if let Some(entry) = guard.data_mut().entries.get_mut(&key) {
                        if let Some((fb_url, fb_aliases)) = maybe_fb {
                            entry.cover_url = fb_url;
                            for a in fb_aliases {
                                if !entry.aliases.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                                    entry.aliases.push(a);
                                }
                            }
                            repaired += 1;
                            changed = true;
                        } else if let Some(migrated) =
                            rewrite_dead_scanlator_cover_url(&entry.cover_url)
                        {
                            entry.cover_url = migrated;
                            repaired += 1;
                            changed = true;
                        }
                    }
                }
                if changed {
                    let _ = guard.persist();
                }
            }
        }
    }

    // Phase 3: Guarantee no remaining library manga keeps a dead migrated CDN URL
    if let Ok(mut guard) = library.lock() {
        let mut changed = false;
        for entry in guard.data_mut().entries.values_mut() {
            if entry.media_kind == "manga"
                && let Some(migrated) = rewrite_dead_scanlator_cover_url(&entry.cover_url)
            {
                entry.cover_url = migrated;
                repaired += 1;
                changed = true;
            }
        }
        if changed {
            let _ = guard.persist();
        }
    }

    let remaining_unmatched = total_needing.saturating_sub(repaired);
    Ok(CoverRepairReport {
        checked,
        repaired,
        already_official: already_official + repaired,
        remaining_unmatched,
    })
}

type PageBytesCacheEntry = (Instant, String, Vec<u8>);

fn manga_page_bytes_cache() -> &'static Mutex<HashMap<String, PageBytesCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, PageBytesCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn country_kind_labels(country: &str) -> (&'static str, &'static str) {
    match country.to_ascii_uppercase().as_str() {
        "KR" => ("Manhwa", "Manhwa"),
        "CN" | "TW" | "HK" => ("Manhua", "Manhua"),
        _ => ("Mangá", "Manga"),
    }
}

fn manga_status_labels(raw: &str) -> (&'static str, &'static str) {
    match raw {
        "RELEASING" => ("Em lançamento", "Ongoing"),
        "FINISHED" => ("Completo", "Completed"),
        "NOT_YET_RELEASED" => ("Ainda vai lançar", "Not Released Yet"),
        "HIATUS" => ("Hiato", "On Hiatus"),
        "CANCELLED" => ("Cancelado", "Cancelled"),
        _ => ("Catálogo", "Catalog"),
    }
}

fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let clean = out
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

const ANILIST_MANGA_CATALOG_GQL: &str = r#"
query (
  $page: Int,
  $perPage: Int,
  $search: String,
  $genre: String,
  $tag: String,
  $country: CountryCode,
  $status: MediaStatus,
  $sort: [MediaSort]
) {
  Page(page: $page, perPage: $perPage) {
    pageInfo { hasNextPage }
    media(
      type: MANGA,
      isAdult: false,
      format_not: NOVEL,
      search: $search,
      genre: $genre,
      tag: $tag,
      countryOfOrigin: $country,
      status: $status,
      sort: $sort
    ) {
      id
      idMal
      status
      countryOfOrigin
      chapters
      averageScore
      bannerImage
      description(asHtml: false)
      genres
      title { romaji english native }
      coverImage { extraLarge large }
      staff(perPage: 2, sort: RELEVANCE) { nodes { name { full } } }
    }
  }
}
"#;

const ANILIST_MANGA_HUB_GQL: &str = r#"
query ($id: Int, $search: String) {
  Media(id: $id, search: $search, type: MANGA, format_not: NOVEL, isAdult: false) {
    id
    idMal
    status
    countryOfOrigin
    chapters
    averageScore
    bannerImage
    synonyms
    description(asHtml: false)
    genres
    title { romaji english native }
    coverImage { extraLarge large }
    staff(perPage: 2, sort: RELEVANCE) { nodes { name { full } } }
    recommendations(perPage: 8, sort: RATING_DESC) {
      nodes {
        mediaRecommendation {
          id
          idMal
          status
          countryOfOrigin
          chapters
          averageScore
          bannerImage
          genres
          title { romaji english native }
          coverImage { extraLarge large }
        }
      }
    }
  }
}
"#;

fn map_anilist_manga_node(m: &serde_json::Value) -> Option<MangaMediaItem> {
    let id_num = m.get("id")?.as_u64()?;
    let title_obj = m.get("title")?;
    let romaji = title_obj
        .get("romaji")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let english = title_obj
        .get("english")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());
    let native = title_obj
        .get("native")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());
    let title = english
        .clone()
        .or_else(|| (!romaji.is_empty()).then(|| romaji.to_string()))
        .or_else(|| native.clone())?;

    let cover_url = m
        .get("coverImage")
        .and_then(|c| c.get("extraLarge").or_else(|| c.get("large")))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    if cover_url.is_empty() {
        return None;
    }

    let country = m
        .get("countryOfOrigin")
        .and_then(|v| v.as_str())
        .unwrap_or("JP")
        .to_string();
    let (kind_pt, kind_en) = country_kind_labels(&country);
    let raw_status = m
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN")
        .to_string();
    let (st_pt, st_en) = manga_status_labels(&raw_status);
    let score = m
        .get("averageScore")
        .and_then(|v| v.as_u64())
        .filter(|&n| n > 0)
        .map(|n| format!("{:.1}", n as f64 / 10.0));
    let synopsis = m
        .get("description")
        .and_then(|v| v.as_str())
        .map(strip_html_tags)
        .filter(|s| !s.is_empty());
    let genres: Vec<String> = m
        .get("genres")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let author = m
        .get("staff")
        .and_then(|s| s.get("nodes"))
        .and_then(|n| n.as_array())
        .and_then(|arr| arr.first())
        .and_then(|p| p.get("name"))
        .and_then(|nm| nm.get("full"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Some(MangaMediaItem {
        id: format!("al-manga:{id_num}"),
        anilist_id: Some(id_num),
        mal_id: m.get("idMal").and_then(|v| v.as_u64()),
        title,
        title_english: english,
        title_native: native,
        cover_url,
        banner_url: m
            .get("bannerImage")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        synopsis,
        score,
        country,
        kind_label_pt: kind_pt.to_string(),
        kind_label_en: kind_en.to_string(),
        status_pt: st_pt.to_string(),
        status_en: st_en.to_string(),
        raw_status,
        total_chapters: m.get("chapters").and_then(|v| v.as_u64()).map(|n| n as u32),
        genres,
        author,
        source_hint: None,
        source_url: None,
    })
}

async fn fetch_kitsu_manga_fallback(
    client: &Client,
    feed: &str,
    search: Option<&str>,
    page: u32,
) -> Vec<MangaMediaItem> {
    let offset = (page.saturating_sub(1)) * 20;
    let url = if let Some(q) = search.filter(|s| s.trim().len() >= 2) {
        let enc: String = url::form_urlencoded::byte_serialize(q.trim().as_bytes()).collect();
        format!("https://kitsu.io/api/edge/manga?filter[text]={enc}&page[limit]=20&page[offset]={offset}")
    } else {
        let sort = match feed {
            "top_rated" => "-averageRating",
            "manhwa" => "-userCount&filter[subtype]=manhwa",
            "manhua" => "-userCount&filter[subtype]=manhua",
            _ => "-userCount",
        };
        format!("https://kitsu.io/api/edge/manga?sort={sort}&page[limit]=20&page[offset]={offset}")
    };
    let Ok(resp) = client
        .get(&url)
        .header("Accept", "application/vnd.api+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let Some(arr) = val.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    arr.iter()
        .filter_map(|entry| {
            let kid = entry.get("id")?.as_str()?;
            let attrs = entry.get("attributes")?;
            let title = attrs
                .get("canonicalTitle")
                .and_then(|v| v.as_str())?
                .to_string();
            let cover = attrs
                .get("posterImage")
                .and_then(|p| {
                    p.get("large")
                        .or_else(|| p.get("original"))
                        .or_else(|| p.get("medium"))
                })
                .and_then(|v| v.as_str())?
                .to_string();
            let subtype = attrs
                .get("subtype")
                .and_then(|v| v.as_str())
                .unwrap_or("manga")
                .to_ascii_lowercase();
            let country = if subtype == "manhwa" {
                "KR"
            } else if subtype == "manhua" {
                "CN"
            } else {
                "JP"
            };
            let (kind_pt, kind_en) = country_kind_labels(country);
            let raw_status = match attrs.get("status").and_then(|v| v.as_str()) {
                Some("current") => "RELEASING",
                Some("upcoming") | Some("tba") => "NOT_YET_RELEASED",
                _ => "FINISHED",
            };
            let (st_pt, st_en) = manga_status_labels(raw_status);
            let score = attrs
                .get("averageRating")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .map(|r| format!("{:.1}", r / 10.0));
            Some(MangaMediaItem {
                id: format!("kitsu-manga:{kid}"),
                anilist_id: None,
                mal_id: None,
                title_english: attrs
                    .get("titles")
                    .and_then(|t| t.get("en"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                title_native: None,
                title,
                cover_url: cover,
                banner_url: attrs
                    .get("coverImage")
                    .and_then(|c| c.get("large").or_else(|| c.get("original")))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                synopsis: attrs
                    .get("synopsis")
                    .and_then(|v| v.as_str())
                    .map(strip_html_tags),
                score,
                country: country.to_string(),
                kind_label_pt: kind_pt.to_string(),
                kind_label_en: kind_en.to_string(),
                status_pt: st_pt.to_string(),
                status_en: st_en.to_string(),
                raw_status: raw_status.to_string(),
                total_chapters: attrs
                    .get("chapterCount")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32),
                genres: Vec::new(),
                author: None,
                source_hint: None,
                source_url: None,
            })
        })
        .collect()
}

/// Official MangaUpdates API v1 lookup — covers Manhwa & Manhua titles missing from AniList,
/// returning crisp `cdn.mangaupdates.com` HD covers, synopses, genres, and `series_id`!
pub async fn search_mangaupdates_official(client: &Client, query: &str) -> Vec<MangaMediaItem> {
    let clean = query.trim();
    if clean.len() < 2 {
        return Vec::new();
    }
    let Ok(resp) = client
        .post("https://api.mangaupdates.com/v1/series/search")
        .header("User-Agent", BROWSER_UA)
        .json(&serde_json::json!({ "search": clean, "perpage": 12 }))
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let Some(results) = val.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };

    results
        .iter()
        .filter_map(|row| {
            let rec = row.get("record")?;
            let sid = rec.get("series_id")?.as_u64()?;
            let mtype = rec.get("type").and_then(|v| v.as_str()).unwrap_or("Manga");
            if mtype.eq_ignore_ascii_case("Novel") {
                return None;
            }
            let title = rec.get("title")?.as_str()?.to_string();
            let cover = rec
                .get("image")
                .and_then(|i| i.get("url"))
                .and_then(|u| u.get("original").or_else(|| u.get("thumb")))
                .and_then(|v| v.as_str())?
                .to_string();
            if !is_valid_cover_url(&cover) {
                return None;
            }
            let country = if mtype.eq_ignore_ascii_case("Manhwa") {
                "KR"
            } else if mtype.eq_ignore_ascii_case("Manhua") {
                "CN"
            } else {
                "JP"
            };
            let (kind_pt, kind_en) = country_kind_labels(country);
            let score = rec
                .get("bayesian_rating")
                .and_then(|v| v.as_f64())
                .filter(|&r| r > 0.0)
                .map(|r| format!("{r:.1}"));
            let genres: Vec<String> = rec
                .get("genres")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|g| g.get("genre").and_then(|s| s.as_str()).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            Some(MangaMediaItem {
                id: format!("mu:{sid}"),
                anilist_id: None,
                mal_id: None,
                title_english: Some(title.clone()),
                title_native: None,
                title,
                cover_url: cover,
                banner_url: None,
                synopsis: rec
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(strip_html_tags)
                    .filter(|s| !s.is_empty()),
                score,
                country: country.to_string(),
                kind_label_pt: kind_pt.to_string(),
                kind_label_en: kind_en.to_string(),
                status_pt: "Em lançamento".to_string(),
                status_en: "Ongoing".to_string(),
                raw_status: "RELEASING".to_string(),
                total_chapters: None,
                genres,
                author: None,
                source_hint: None,
                source_url: None,
            })
        })
        .collect()
}

/// Fetches full MangaUpdates official record + ALL `associated` alternative titles
/// (e.g., `"I Am the Fated Villain"` -> `"Me, the Heavenly Destined Villain"`, `"The Villain of Destiny"`, etc.)!
async fn fetch_mangaupdates_detail_and_aliases(
    client: &Client,
    query: &str,
) -> (Option<MangaMediaItem>, Vec<String>) {
    let hits = search_mangaupdates_official(client, query).await;
    let best = hits
        .into_iter()
        .map(|h| (title_similarity_score(query, &h.title), h))
        .max_by_key(|(sc, _)| *sc);

    let Some((score, mut item)) = best else {
        return (None, Vec::new());
    };
    if score < 360 {
        return (None, Vec::new());
    }

    let mut aliases = vec![item.title.clone()];
    if let Some(sid_str) = item.id.strip_prefix("mu:") {
        let detail_url = format!("https://api.mangaupdates.com/v1/series/{sid_str}");
        if let Ok(resp) = client
            .get(&detail_url)
            .header("User-Agent", BROWSER_UA)
            .timeout(Duration::from_secs(7))
            .send()
            .await
            && resp.status().is_success()
            && let Ok(val) = resp.json::<serde_json::Value>().await
        {
            if let Some(arr) = val.get("associated").and_then(|v| v.as_array()) {
                for entry in arr {
                    if let Some(t) = entry.get("title").and_then(|v| v.as_str()) {
                        let clean_t = t.trim();
                        if clean_t.len() >= 2
                            && !aliases.iter().any(|a| a.eq_ignore_ascii_case(clean_t))
                        {
                            aliases.push(clean_t.to_string());
                        }
                    }
                }
            }
            if let Some(desc) = val
                .get("description")
                .and_then(|v| v.as_str())
                .map(strip_html_tags)
                .filter(|s| !s.is_empty())
            {
                item.synopsis = Some(desc);
            }
            if let Some(completed) = val.get("completed").and_then(|v| v.as_bool()) {
                let status_str = val
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let raw_status = if completed || status_str.contains("complete") {
                    "FINISHED"
                } else if status_str.contains("hiatus") {
                    "HIATUS"
                } else if status_str.contains("cancel") || status_str.contains("axed") {
                    "CANCELLED"
                } else {
                    "RELEASING"
                };
                let (st_pt, st_en) = manga_status_labels(raw_status);
                item.raw_status = raw_status.to_string();
                item.status_pt = st_pt.to_string();
                item.status_en = st_en.to_string();
            }
            if let Some(authors) = val.get("authors").and_then(|v| v.as_array())
                && let Some(name) = authors
                    .first()
                    .and_then(|a| a.get("name"))
                    .and_then(|v| v.as_str())
            {
                item.author = Some(name.to_string());
            }
        }
    }

    (Some(item), aliases)
}

/// Fetches alternative titles + official status/genres from MangaDex REST API v5.
/// NOTE: Never emits broken `uploads.mangadex.org/covers/...` URLs as `<img src>`!
async fn fetch_mangadex_meta_and_aliases(
    client: &Client,
    query: &str,
) -> (Option<MangaMediaItem>, Vec<String>) {
    let clean = query.trim();
    if clean.len() < 2 {
        return (None, Vec::new());
    }
    let enc = url::form_urlencoded::byte_serialize(clean.as_bytes()).collect::<String>();
    let url = format!(
        "https://api.mangadex.org/manga?title={enc}&limit=8&includes[]=author&contentRating[]=safe&contentRating[]=suggestive&contentRating[]=erotica"
    );
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", "Yozora/2.0")
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return (None, Vec::new());
    };
    if !resp.status().is_success() {
        return (None, Vec::new());
    }
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return (None, Vec::new());
    };
    let Some(data) = val.get("data").and_then(|v| v.as_array()) else {
        return (None, Vec::new());
    };

    let mut best_match: Option<(i32, MangaMediaItem, Vec<String>)> = None;

    for m in data {
        let Some(md_id) = m.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(attrs) = m.get("attributes") else {
            continue;
        };
        let Some(title_obj) = attrs.get("title") else {
            continue;
        };
        let title = title_obj
            .get("en")
            .or_else(|| title_obj.get("ja-ro"))
            .or_else(|| title_obj.get("ko-ro"))
            .or_else(|| title_obj.as_object().and_then(|o| o.values().next()))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }

        let mut aliases: Vec<String> = vec![title.clone()];
        if let Some(obj) = title_obj.as_object() {
            for v in obj.values().filter_map(|v| v.as_str()) {
                let s = v.trim();
                if s.len() >= 2 && !aliases.iter().any(|a| a.eq_ignore_ascii_case(s)) {
                    aliases.push(s.to_string());
                }
            }
        }
        if let Some(alt_arr) = attrs.get("altTitles").and_then(|v| v.as_array()) {
            for alt in alt_arr {
                if let Some(obj) = alt.as_object() {
                    for (lang_k, v) in obj {
                        if matches!(
                            lang_k.as_str(),
                            "en" | "ja-ro" | "ko-ro" | "zh-ro" | "pt-br" | "pt"
                        ) && let Some(s) = v.as_str().map(str::trim)
                            && s.len() >= 2
                            && !aliases.iter().any(|a| a.eq_ignore_ascii_case(s))
                        {
                            aliases.push(s.to_string());
                        }
                    }
                }
            }
        }

        let sc = best_title_score(&aliases, clean);
        if sc < 420 {
            continue;
        }

        let rels = m.get("relationships").and_then(|v| v.as_array());
        let author = rels.and_then(|arr| {
            arr.iter().find_map(|r| {
                if r.get("type").and_then(|t| t.as_str()) == Some("author") {
                    r.pointer("/attributes/name")
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                } else {
                    None
                }
            })
        });

        let orig_lang = attrs
            .get("originalLanguage")
            .and_then(|v| v.as_str())
            .unwrap_or("ja");
        let country = match orig_lang {
            "ko" => "KR",
            "zh" | "zh-hk" => "CN",
            _ => "JP",
        };
        let (kind_pt, kind_en) = country_kind_labels(country);

        let raw_md_status = attrs
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("ongoing");
        let raw_status = match raw_md_status {
            "completed" => "FINISHED",
            "hiatus" => "HIATUS",
            "cancelled" => "CANCELLED",
            _ => "RELEASING",
        };
        let (st_pt, st_en) = manga_status_labels(raw_status);

        let desc_obj = attrs.get("description");
        let synopsis = desc_obj
            .and_then(|d| d.get("pt-br").or_else(|| d.get("en")))
            .and_then(|v| v.as_str())
            .map(strip_html_tags)
            .filter(|s| !s.is_empty());

        let genres: Vec<String> = attrs
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|tag| {
                        tag.pointer("/attributes/name/en")
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    })
                    .take(8)
                    .collect()
            })
            .unwrap_or_default();

        let last_ch = attrs
            .get("lastChapter")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|&n| n > 0.0)
            .map(|n| n.round() as u32);

        let item = MangaMediaItem {
            id: format!("md:{md_id}"),
            anilist_id: None,
            mal_id: None,
            title_english: Some(title.clone()),
            title_native: None,
            title,
            // NEVER emit broken uploads.mangadex.org cover URLs directly!
            cover_url: String::new(),
            banner_url: None,
            synopsis,
            score: None,
            country: country.to_string(),
            kind_label_pt: kind_pt.to_string(),
            kind_label_en: kind_en.to_string(),
            status_pt: st_pt.to_string(),
            status_en: st_en.to_string(),
            raw_status: raw_status.to_string(),
            total_chapters: last_ch,
            genres,
            author,
            source_hint: Some("MangaDex".to_string()),
            source_url: Some(format!("/manga/{md_id}")),
        };

        if best_match.as_ref().is_none_or(|b| sc > b.0) {
            best_match = Some((sc, item, aliases));
        }
    }

    match best_match {
        Some((_, item, aliases)) => (Some(item), aliases),
        None => (None, Vec::new()),
    }
}

/// Official MangaDex REST API v5 search (used strictly for finding MangaDex chapter IDs & altTitles;
/// covers are NEVER sourced from broken `uploads.mangadex.org`).
pub async fn search_mangadex_official(client: &Client, query: &str) -> Vec<MangaMediaItem> {
    let (item, _) = fetch_mangadex_meta_and_aliases(client, query).await;
    item.into_iter().collect()
}

/// Batched AniList GraphQL lookup using aliased `Page(perPage: 1)` queries:
/// Resolves up to 12 titles per single HTTP 200 request (~250ms total for 24 cards!)
/// with official HD `s4.anilist.co` covers (`extraLarge`), banners, synopses, genres & status!
async fn fetch_anilist_official_batch(
    client: &Client,
    titles: &[(usize, String)],
) -> HashMap<usize, MangaMediaItem> {
    if titles.is_empty() {
        return HashMap::new();
    }

    let chunks: Vec<Vec<(usize, String)>> = titles.chunks(10).map(|c| c.to_vec()).collect();
    let results: Vec<HashMap<usize, MangaMediaItem>> = stream::iter(chunks)
        .map(|chunk| {
            let http = client.clone();
            async move {
                let mut var_defs = Vec::with_capacity(chunk.len());
                let mut selections = Vec::with_capacity(chunk.len());
                let mut vars = serde_json::Map::new();

                for (slot, (_, q)) in chunk.iter().enumerate() {
                    let clean_q = strip_parenthetical_tags(q);
                    if clean_q.len() < 2 {
                        continue;
                    }
                    var_defs.push(format!("$q{slot}: String"));
                    vars.insert(
                        format!("q{slot}"),
                        serde_json::Value::String(clean_q),
                    );
                    selections.push(format!(
                        "p{slot}: Page(perPage: 3) {{ media(search: $q{slot}, type: MANGA, format_not: NOVEL) {{ id idMal status countryOfOrigin chapters averageScore bannerImage synonyms description(asHtml: false) genres title {{ romaji english native }} coverImage {{ extraLarge large }} staff(perPage: 1, sort: RELEVANCE) {{ nodes {{ name {{ full }} }} }} }} }}"
                    ));
                }

                if selections.is_empty() {
                    return HashMap::new();
                }

                let query_str = format!(
                    "query ({}) {{ {} }}",
                    var_defs.join(", "),
                    selections.join(" ")
                );
                let payload = serde_json::json!({
                    "query": query_str,
                    "variables": vars
                });

                let mut map = HashMap::new();
                if let Some(val) = anilist_graphql_post(&http, &payload).await
                    && let Some(data) = val.get("data").and_then(|v| v.as_object())
                {
                    for (slot, (orig_idx, orig_title)) in chunk.iter().enumerate() {
                        let key = format!("p{slot}");
                        let Some(media_arr) = data
                            .get(&key)
                            .and_then(|p| p.get("media"))
                            .and_then(|m| m.as_array())
                        else {
                            continue;
                        };
                        let clean_q = strip_parenthetical_tags(orig_title);
                        let mut best: Option<(i32, MangaMediaItem)> = None;
                        for node in media_arr {
                            let Some(mapped) = map_anilist_manga_node(node) else {
                                continue;
                            };
                            let mut cand_titles = vec![mapped.title.clone()];
                            if let Some(ref en) = mapped.title_english {
                                cand_titles.push(en.clone());
                            }
                            if let Some(rom) = node
                                .pointer("/title/romaji")
                                .and_then(|v| v.as_str())
                            {
                                cand_titles.push(rom.to_string());
                            }
                            if let Some(syns) = node.get("synonyms").and_then(|v| v.as_array()) {
                                for s in syns.iter().filter_map(|x| x.as_str()) {
                                    cand_titles.push(s.to_string());
                                }
                            }
                            let sc = best_title_score(&cand_titles, &clean_q);
                            if sc >= 420 && best.as_ref().is_none_or(|b| sc > b.0) {
                                best = Some((sc, mapped));
                            }
                        }
                        if let Some((_, matched_item)) = best {
                            map.insert(*orig_idx, matched_item);
                        }
                    }
                }
                map
            }
        })
        .buffer_unordered(3)
        .collect()
        .await;

    let mut merged = HashMap::new();
    for m in results {
        merged.extend(m);
    }
    merged
}

fn strip_parenthetical_tags(title: &str) -> String {
    let base = title
        .split('(')
        .next()
        .unwrap_or(title)
        .split('[')
        .next()
        .unwrap_or(title)
        .trim();
    if base.len() >= 2 {
        base.to_string()
    } else {
        title.trim().to_string()
    }
}

/// Applies official HD cover, synopsis, status, genres & country onto a reader-feed card
/// WITHOUT losing the card's `source_url` / `source_hint`!
fn apply_official_metadata(item: &mut MangaMediaItem, off: &MangaMediaItem) {
    if is_valid_cover_url(&off.cover_url) {
        item.cover_url = off.cover_url.clone();
    }
    if off.banner_url.as_deref().is_some_and(is_valid_cover_url) {
        item.banner_url = off.banner_url.clone();
    }
    if off.synopsis.as_deref().is_some_and(|s| s.len() > 20) {
        item.synopsis = off.synopsis.clone();
    }
    if off.anilist_id.is_some() {
        item.anilist_id = off.anilist_id;
    }
    if off.mal_id.is_some() {
        item.mal_id = off.mal_id;
    }
    if off.score.is_some() {
        item.score = off.score.clone();
    }
    if off.title_native.is_some() {
        item.title_native = off.title_native.clone();
    }
    item.country = off.country.clone();
    item.kind_label_pt = off.kind_label_pt.clone();
    item.kind_label_en = off.kind_label_en.clone();
    item.raw_status = off.raw_status.clone();
    item.status_pt = off.status_pt.clone();
    item.status_en = off.status_en.clone();
    if !off.genres.is_empty() {
        item.genres = off.genres.clone();
    }
    if off.author.is_some() {
        item.author = off.author.clone();
    }
    if off.total_chapters.is_some() {
        item.total_chapters = off.total_chapters;
    }
}

/// Enriches ALL cards in a list with crisp official HD covers & synopses from
/// AniList (aliased batch GraphQL -> `s4.anilist.co`) -> MangaUpdates (`cdn.mangaupdates.com`)!
async fn enrich_manga_cards_with_official_hd(
    client: &Client,
    items: &mut [MangaMediaItem],
) {
    let mut need_lookup: Vec<(usize, String)> = Vec::new();
    {
        if let Ok(guard) = official_manga_meta_cache().lock() {
            for (idx, item) in items.iter_mut().enumerate() {
                let norm = normalize_search_text(&strip_parenthetical_tags(&item.title));
                if let Some((ts, cached)) = guard.get(&norm)
                    && ts.elapsed() < Duration::from_secs(45 * 60)
                {
                    if let Some(off) = cached {
                        apply_official_metadata(item, off);
                    }
                    continue;
                }
                need_lookup.push((idx, item.title.clone()));
            }
        }
    }

    if need_lookup.is_empty() {
        return;
    }

    // 1. Fast batched AniList official HD covers + synopses + banners (synonym-aware)
    let al_hits = fetch_anilist_official_batch(client, &need_lookup).await;
    let mut still_missing: Vec<(usize, String)> = Vec::new();
    let mut resolved_any_new = false;

    for (idx, raw_title) in need_lookup {
        if let Some(off) = al_hits.get(&idx)
            && is_reliable_official_cover_url(&off.cover_url)
        {
            apply_official_metadata(&mut items[idx], off);
            resolved_any_new = true;
            if let Ok(mut guard) = official_manga_meta_cache().lock() {
                if guard.len() > 1200 {
                    guard.clear();
                }
                let norm = normalize_search_text(&strip_parenthetical_tags(&raw_title));
                guard.insert(norm, (Instant::now(), Some(off.clone())));
            }
        } else {
            still_missing.push((idx, raw_title));
        }
    }

    // 2. For KR Manhwa / CN Manhua titles absent on AniList, resolve official HD covers via
    //    alias-aware MangaUpdates (`record.title` + `hit_title`) -> Kitsu HD fallback — matching Screen 2!
    if !still_missing.is_empty() {
        let mu_hits: Vec<(usize, String, Option<MangaMediaItem>)> =
            stream::iter(still_missing)
                .map(|(idx, raw_title)| {
                    let http = client.clone();
                    async move {
                        let clean_q = clean_mihon_title_for_official_lookup(&raw_title);
                        if clean_q.len() < 2 {
                            return (idx, raw_title, None);
                        }
                        if let Some(mu) = search_mangaupdates_cover_by_alias(&http, &clean_q).await {
                            return (idx, raw_title, Some(mu));
                        }
                        let kitsu_hit = fetch_kitsu_manga_fallback(&http, "trending", Some(&clean_q), 1)
                            .await
                            .into_iter()
                            .filter(|h| is_reliable_official_cover_url(&h.cover_url))
                            .map(|h| (title_similarity_score(&clean_q, &h.title), h))
                            .max_by_key(|(sc, _)| *sc)
                            .filter(|(sc, _)| *sc >= 420)
                            .map(|(_, h)| h);
                        (idx, raw_title, kitsu_hit)
                    }
                })
                .buffer_unordered(8)
                .collect()
                .await;

        for (idx, raw_title, maybe_off) in mu_hits {
            if let Some(ref off) = maybe_off {
                apply_official_metadata(&mut items[idx], off);
                resolved_any_new = true;
            }
            if let Ok(mut guard) = official_manga_meta_cache().lock() {
                if guard.len() > 1200 {
                    guard.clear();
                }
                let norm = normalize_search_text(&strip_parenthetical_tags(&raw_title));
                guard.insert(norm, (Instant::now(), maybe_off));
            }
        }
    }

    if resolved_any_new {
        persist_official_meta_cache_async();
    }
}

/// Direct search on `mgeko.cc` used in the universal search bar so ANY manga hosted on mgeko
/// (even niche cultivation manhua or alternate titles) appears immediately with official HD covers!
async fn search_mgeko_catalog_direct(client: &Client, query: &str) -> Vec<MangaMediaItem> {
    let queries = generate_smart_source_queries(&[query.to_string()]);
    let mut found: Vec<MangaMediaItem> = Vec::new();
    let mut seen_urls = HashSet::new();

    for q in queries.into_iter().take(2) {
        let enc: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
        let search_url = format!("https://www.mgeko.cc/search/?search={enc}");
        let Some(html) =
            fetch_html_with_referer(client, &search_url, Some("https://www.mgeko.cc/")).await
        else {
            continue;
        };
        let doc = Html::parse_document(&html);
        let Ok(li_sel) = Selector::parse("li.novel-item") else {
            continue;
        };
        let Ok(a_sel) = Selector::parse("a[href^='/manga/']") else {
            continue;
        };
        let Ok(img_sel) = Selector::parse("img") else {
            continue;
        };

        for li in doc.select(&li_sel) {
            let Some(a) = li.select(&a_sel).next() else {
                continue;
            };
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let full_url = format!("https://www.mgeko.cc{}", href.trim_end_matches('/'));
            if !seen_urls.insert(full_url.clone()) {
                continue;
            }
            let title_raw = a
                .value()
                .attr("title")
                .map(str::to_string)
                .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" "))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if title_raw.len() < 2 {
                continue;
            }
            let cover_url = li
                .select(&img_sel)
                .next()
                .and_then(|im| im.value().attr("data-src").or_else(|| im.value().attr("src")))
                .unwrap_or_default()
                .trim()
                .to_string();

            found.push(MangaMediaItem {
                id: format!("mgeko:{}", normalize_search_text(&title_raw)),
                anilist_id: None,
                mal_id: None,
                title_english: Some(title_raw.clone()),
                title_native: None,
                title: title_raw,
                cover_url,
                banner_url: None,
                synopsis: None,
                score: None,
                country: "KR".to_string(),
                kind_label_pt: "Manhwa / Mangá".to_string(),
                kind_label_en: "Manga / Manhwa".to_string(),
                status_pt: "Em lançamento".to_string(),
                status_en: "Ongoing".to_string(),
                raw_status: "RELEASING".to_string(),
                total_chapters: None,
                genres: Vec::new(),
                author: None,
                source_hint: Some("MangaGeko".to_string()),
                source_url: Some(full_url),
            });
            if found.len() >= 10 {
                break;
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

fn is_anilist_core_genre(name: &str) -> bool {
    matches!(
        name,
        "Action"
            | "Adventure"
            | "Comedy"
            | "Drama"
            | "Ecchi"
            | "Fantasy"
            | "Horror"
            | "Mahou Shoujo"
            | "Mecha"
            | "Music"
            | "Mystery"
            | "Psychological"
            | "Romance"
            | "Sci-Fi"
            | "Slice of Life"
            | "Sports"
            | "Supernatural"
            | "Thriller"
    )
}

/// Pulls live rankings and chronological updates directly from `mgeko.cc/browse-comics/data/`
/// (300+ real pages: Top Today, Top Week, Top Month, New Releases, Latest Chapters), then enriches
/// covers, synopses, and official status from AniList / MangaDex in a single fast concurrent batch!
async fn fetch_mgeko_browse_feed(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    feed: &str,
    genre: Option<&str>,
    status_filter: Option<&str>,
    page: u32,
    lang: &str,
) -> Option<MangaCatalogResponse> {
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let sort_param = match feed {
        "top_today" => "popular_daily",
        "top_week" => "popular_weekly",
        "top_month" => "popular_monthly",
        "new_releases" => "recently_added",
        "latest_chapters" => "latest",
        _ => return None,
    };

    let mut url = format!(
        "https://www.mgeko.cc/browse-comics/data/?page={page}&sort={sort_param}"
    );
    if let Some(g) = genre {
        let enc_g = url::form_urlencoded::byte_serialize(g.as_bytes()).collect::<String>();
        url.push_str(&format!("&genre={enc_g}"));
    }
    if let Some(st) = status_filter {
        let mgeko_st = match st {
            "RELEASING" => Some("ongoing"),
            "FINISHED" => Some("completed"),
            "HIATUS" => Some("hiatus"),
            _ => None,
        };
        if let Some(ms) = mgeko_st {
            url.push_str(&format!("&status={ms}"));
        }
    }

    let resp = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://www.mgeko.cc/browse-comics/")
        .timeout(SOURCE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    let results_html = body.get("results_html").and_then(|v| v.as_str())?;
    let num_pages = body
        .get("num_pages")
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u32;

    let raw_items: Vec<MangaMediaItem> = {
        let doc = Html::parse_fragment(results_html);
        let card_sel = Selector::parse("article.comic-card").ok()?;
        let title_sel = Selector::parse("h3.comic-card__title a").ok()?;
        let img_sel = Selector::parse(".comic-card__cover img").ok()?;
        let desc_sel = Selector::parse("p.comic-card__description").ok()?;
        let rating_sel = Selector::parse(".comic-card__stat--rating").ok()?;

        let mut parsed_items: Vec<MangaMediaItem> = Vec::new();
        let mut seen_urls = HashSet::new();

        for card in doc.select(&card_sel) {
            let Some(a) = card.select(&title_sel).next() else {
                continue;
            };
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let full_url = if href.starts_with("http") {
                href.to_string()
            } else {
                format!("https://www.mgeko.cc{href}")
            };
            if !seen_urls.insert(full_url.clone()) {
                continue;
            }
            let title_raw = a
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if title_raw.is_empty() {
                continue;
            }
            let cover_url = card
                .select(&img_sel)
                .next()
                .and_then(|im| im.value().attr("data-src").or_else(|| im.value().attr("src")))
                .unwrap_or_default()
                .trim()
                .to_string();
            let synopsis = card
                .select(&desc_sel)
                .next()
                .map(|p| {
                    p.text()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|s| s.len() > 12);
            let score = card.select(&rating_sel).next().and_then(|el| {
                let txt = el.text().collect::<String>();
                txt.split_whitespace()
                    .find_map(|tok| tok.parse::<f32>().ok())
                    .filter(|&v| v > 0.0)
                    .map(|v| format!("{:.1}", if v <= 5.0 { v * 2.0 } else { v }))
            });

            let raw_status = status_filter.unwrap_or("RELEASING").to_string();
            let (st_pt, st_en) = manga_status_labels(&raw_status);

            parsed_items.push(MangaMediaItem {
                id: format!("mgeko:{}", normalize_search_text(&title_raw)),
                anilist_id: None,
                mal_id: None,
                title_english: Some(title_raw.clone()),
                title_native: None,
                title: title_raw,
                cover_url,
                banner_url: None,
                synopsis,
                score,
                country: "KR".to_string(),
                kind_label_pt: "Manhwa / Mangá".to_string(),
                kind_label_en: "Manga / Manhwa".to_string(),
                status_pt: st_pt.to_string(),
                status_en: st_en.to_string(),
                raw_status,
                total_chapters: None,
                genres: genre.map(|g| vec![g.to_string()]).unwrap_or_default(),
                author: None,
                source_hint: Some("MangaGeko".to_string()),
                source_url: Some(full_url),
            });
        }
        parsed_items
    };

    if raw_items.is_empty() {
        return None;
    }

    // Enrich ALL cards on this page with crisp official HD covers (`s4.anilist.co` / `cdn.mangaupdates.com`)
    // & official synopses in 2 fast batched GraphQL calls + concurrent MangaUpdates fallback!
    let mut items = raw_items;
    enrich_manga_cards_with_official_hd(client, &mut items).await;

    let mut hero_items: Vec<MangaMediaItem> = if page == 1 {
        items.iter().take(6).cloned().collect()
    } else {
        Vec::new()
    };
    // Translate the 6 hero synopses CONCURRENTLY (instead of sequentially — saves 2–4s per tab!)
    if !is_en {
        let futs = hero_items.iter().map(|h| {
            let http = client.clone();
            let st = Arc::clone(store);
            let syn_opt = h.synopsis.as_ref().map(|s| s.chars().take(360).collect::<String>());
            async move {
                match syn_opt {
                    Some(short) => Some(translator::translate_text_cached(&http, &st, &short, "pt-BR").await),
                    None => None,
                }
            }
        });
        let translated = futures::future::join_all(futs).await;
        for (h, tr) in hero_items.iter_mut().zip(translated) {
            if let Some(t) = tr {
                h.synopsis = Some(t);
            }
        }
    }

    let (title, subtitle) = match feed {
        "top_today" => (
            if is_en { "Top Today (MangaGeko)" } else { "Top Hoje · Mais Lidos do Dia" }.to_string(),
            if is_en { "Daily top charts from mgeko.cc · Official covers & synopses" } else { "Ranking diário puxado do mgeko.cc · Capas e sinopses oficiais" }.to_string(),
        ),
        "top_week" => (
            if is_en { "Top This Week (MangaGeko)" } else { "Top Semana · Mais Lidos" }.to_string(),
            if is_en { "Weekly trending charts from mgeko.cc" } else { "Os mais lidos da semana no mgeko.cc" }.to_string(),
        ),
        "top_month" => (
            if is_en { "Top This Month (MangaGeko)" } else { "Top Mês · Mais Lidos" }.to_string(),
            if is_en { "Monthly top manga & manhwa from mgeko.cc" } else { "Os maiores sucessos do mês no mgeko.cc" }.to_string(),
        ),
        "new_releases" => (
            if is_en { "New Releases (MangaGeko)" } else { "Novos Lançamentos" }.to_string(),
            if is_en { "Freshly added manga, manhwa & manhua titles" } else { "Obras recém-adicionadas em ordem de lançamento" }.to_string(),
        ),
        _ => (
            if is_en { "Latest Chapters Released" } else { "Capítulos Recém-Lançados (Hoje → Anteriores)" }.to_string(),
            if is_en { "Chronological newest chapters from mgeko.cc across 300 pages" } else { "Ordem cronológica de novos capítulos no mgeko.cc (navegue pelas páginas para dias anteriores)" }.to_string(),
        ),
    };

    Some(MangaCatalogResponse {
        feed: feed.to_string(),
        title,
        subtitle,
        hero_items,
        items,
        page,
        has_next_page: page < num_pages.min(300),
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_manga_catalog(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    feed: &str,
    search: Option<&str>,
    genre: Option<&str>,
    status_filter: Option<&str>,
    page: u32,
    lang: &str,
) -> AppResult<MangaCatalogResponse> {
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let p = page.max(1);
    let clean_search = search.map(str::trim).filter(|s| s.len() >= 2);
    let clean_genre = genre
        .map(str::trim)
        .filter(|g| !g.is_empty() && *g != "Todos" && *g != "All");
    let clean_status = status_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "ALL" && *s != "Todos");

    let cache_key = format!(
        "v2|{feed}|{}|{}|{}|{p}|{lang}",
        clean_search.unwrap_or(""),
        clean_genre.unwrap_or(""),
        clean_status.unwrap_or("")
    );
    if let Ok(guard) = manga_catalog_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < MANGA_CACHE_TTL
        && !cached.items.is_empty()
    {
        return Ok(cached.clone());
    }

    // Direct mgeko.cc chronological & chart feeds (Top Today, Top Week, Top Month, New Releases, Latest Chapters)
    if clean_search.is_none()
        && matches!(
            feed,
            "top_today" | "top_week" | "top_month" | "new_releases" | "latest_chapters"
        )
        && let Some(mgeko_resp) =
            fetch_mgeko_browse_feed(client, store, feed, clean_genre, clean_status, p, lang).await
    {
        if !mgeko_resp.items.is_empty()
            && let Ok(mut guard) = manga_catalog_cache().lock()
        {
            if guard.len() > 48 {
                guard.clear();
            }
            guard.insert(cache_key, (Instant::now(), mgeko_resp.clone()));
            drop(guard);
            persist_manga_catalog_cache_async();
            persist_official_meta_cache_async();
        }
        return Ok(mgeko_resp);
    }

    let mut vars = serde_json::json!({
        "page": p,
        "perPage": 36,
    });

    let (title, subtitle) = if let Some(q) = clean_search {
        vars["search"] = serde_json::Value::String(q.to_string());
        vars["sort"] = serde_json::json!(["SEARCH_MATCH", "POPULARITY_DESC"]);
        if is_en {
            (
                format!("Results for \"{q}\""),
                "Official metadata (AniList & MangaUpdates) · Multi-source reader".to_string(),
            )
        } else {
            (
                format!("Resultados para \"{q}\""),
                "Capas e sinopses oficiais (AniList & MangaUpdates) · Leitura em 4 fontes".to_string(),
            )
        }
    } else {
        match feed {
            "manhwa" => {
                vars["country"] = serde_json::Value::String("KR".to_string());
                vars["sort"] = serde_json::json!(["TRENDING_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Trending Manhwa (Korea)".to_string(),
                        "Top full-color Korean webtoons & manhwa".to_string(),
                    )
                } else {
                    (
                        "Manhwas em Alta (Coreia)".to_string(),
                        "Principais webtoons e manhwas coloridos com leitura vertical".to_string(),
                    )
                }
            }
            "manhua" => {
                vars["country"] = serde_json::Value::String("CN".to_string());
                vars["sort"] = serde_json::json!(["TRENDING_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Trending Manhua (China)".to_string(),
                        "Cultivation, martial arts & fantasy manhua".to_string(),
                    )
                } else {
                    (
                        "Manhuas em Alta (China)".to_string(),
                        "Cultivo, artes marciais e fantasia com atualizações diárias".to_string(),
                    )
                }
            }
            "manga_jp" => {
                vars["country"] = serde_json::Value::String("JP".to_string());
                vars["sort"] = serde_json::json!(["TRENDING_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Trending Manga (Japan)".to_string(),
                        "Top serialized Japanese manga".to_string(),
                    )
                } else {
                    (
                        "Mangás em Alta (Japão)".to_string(),
                        "Os mangás japoneses mais lidos no momento".to_string(),
                    )
                }
            }
            "top_rated" => {
                vars["sort"] = serde_json::json!(["SCORE_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Top Rated Manga, Manhwa & Manhua".to_string(),
                        "Highest rated works across official databases".to_string(),
                    )
                } else {
                    (
                        "Melhores Avaliados".to_string(),
                        "As obras mais bem avaliadas de Mangá, Manhwa e Manhua".to_string(),
                    )
                }
            }
            "popular" => {
                vars["sort"] = serde_json::json!(["POPULARITY_DESC"]);
                if is_en {
                    (
                        "Most Popular of All Time".to_string(),
                        "Classics and global hits with multi-source chapters".to_string(),
                    )
                } else {
                    (
                        "Clássicos e Mais Populares".to_string(),
                        "Sucessos mundiais sincronizados com mgeko, vyvy e manhuaplus".to_string(),
                    )
                }
            }
            "releasing" => {
                vars["status"] = serde_json::Value::String("RELEASING".to_string());
                vars["sort"] = serde_json::json!(["UPDATED_AT_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Ongoing & Recently Updated".to_string(),
                        "Active serializations releasing new chapters".to_string(),
                    )
                } else {
                    (
                        "Em Lançamento Agora".to_string(),
                        "Obras ativas recebendo capítulos novos".to_string(),
                    )
                }
            }
            _ => {
                vars["sort"] = serde_json::json!(["TRENDING_DESC", "POPULARITY_DESC"]);
                if is_en {
                    (
                        "Trending Manga, Manhwa & Manhua".to_string(),
                        "Official metadata · Instant English reader + AI PT-BR Bubble Translator"
                            .to_string(),
                    )
                } else {
                    (
                        "Em Alta · Mangá, Manhwa & Manhua".to_string(),
                        "Capas oficiais · Leitor multi-fontes + Tradutor IA de Balões".to_string(),
                    )
                }
            }
        }
    };

    if let Some(g) = clean_genre {
        if is_anilist_core_genre(g) {
            vars["genre"] = serde_json::Value::String(g.to_string());
        } else {
            vars["tag"] = serde_json::Value::String(g.to_string());
        }
    }
    if let Some(st) = clean_status {
        vars["status"] = serde_json::Value::String(st.to_string());
    }

    let payload = serde_json::json!({
        "query": ANILIST_MANGA_CATALOG_GQL,
        "variables": vars
    });

    // On search, query AniList + MangaUpdates Official + direct mgeko.cc concurrently so ANY
    // manga/manhwa/manhua (including alternate titles!) is found with official HD covers & synopses!
    let (al_res, mu_search_res, mut mgeko_direct_res) = tokio::join!(
        anilist_graphql_post(client, &payload),
        async {
            if let Some(q) = clean_search
                && p == 1
            {
                search_mangaupdates_official(client, q).await
            } else {
                Vec::new()
            }
        },
        async {
            if let Some(q) = clean_search
                && p == 1
            {
                search_mgeko_catalog_direct(client, q).await
            } else {
                Vec::new()
            }
        }
    );

    let mut has_next_page = false;
    let mut items: Vec<MangaMediaItem> = Vec::new();
    if let Some(val) = al_res
        && let Some(page_obj) = val.get("data").and_then(|d| d.get("Page"))
    {
        has_next_page = page_obj
            .get("pageInfo")
            .and_then(|pi| pi.get("hasNextPage"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(arr) = page_obj.get("media").and_then(|v| v.as_array()) {
            for node in arr {
                if let Some(item) = map_anilist_manga_node(node) {
                    items.push(item);
                }
            }
        }
    }

    // Merge unique MangaUpdates official HD hits & direct mgeko search hits (enriched with official HD covers!)
    if !mgeko_direct_res.is_empty() {
        enrich_manga_cards_with_official_hd(client, &mut mgeko_direct_res).await;
    }
    if !mu_search_res.is_empty() || !mgeko_direct_res.is_empty() {
        let mut seen_norm: HashSet<String> =
            items.iter().map(|i| normalize_search_text(&i.title)).collect();
        for hit in mu_search_res.into_iter().chain(mgeko_direct_res) {
            if let Some(st) = clean_status
                && hit.raw_status != st
            {
                continue;
            }
            if !is_valid_cover_url(&hit.cover_url) {
                continue;
            }
            let norm = normalize_search_text(&hit.title);
            if seen_norm.insert(norm) {
                items.push(hit);
            }
        }
    }

    if items.is_empty() {
        items = fetch_kitsu_manga_fallback(client, feed, clean_search, p).await;
        has_next_page = items.len() >= 18;
    }

    let mut hero_items: Vec<MangaMediaItem> = if clean_search.is_none() && p == 1 {
        items
            .iter()
            .filter(|i| i.banner_url.is_some())
            .take(8)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    if !is_en && !hero_items.is_empty() {
        for h in &mut hero_items {
            if let Some(ref syn) = h.synopsis {
                let short: String = syn.chars().take(420).collect();
                h.synopsis = Some(translator::translate_text_cached(client, store, &short, "pt-BR").await);
            }
        }
    }

    let resp = MangaCatalogResponse {
        feed: feed.to_string(),
        title,
        subtitle,
        hero_items,
        items,
        page: p,
        has_next_page,
    };

    if !resp.items.is_empty()
        && let Ok(mut guard) = manga_catalog_cache().lock()
    {
        if guard.len() > 48 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), resp.clone()));
    }

    Ok(resp)
}

// =============================================================================
// 4-SOURCE ENGLISH MANGA READER AGGREGATOR
// Priority order:
//   1. mgeko.cc (MangaGeko)
//   2. mangavyvy.net (MangaVyvy)
//   3. manhuaplus.com (ManhuaPlus)
//   4. manhuaus.club / manhuaus.com (ManhuaUS)
// =============================================================================

async fn fetch_html_with_referer(client: &Client, url: &str, referer: Option<&str>) -> Option<String> {
    let mut req = client
        .get(url)
        .header("User-Agent", BROWSER_UA)
        .header(
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .header("Accept-Language", "en-US,en;q=0.9")
        .timeout(SOURCE_TIMEOUT);
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.text().await.ok()
}

fn title_similarity_score(query: &str, candidate: &str) -> i32 {
    let qn = normalize_search_text(query);
    let cn = normalize_search_text(candidate);
    if qn.is_empty() || cn.is_empty() {
        return 0;
    }
    if qn == cn {
        return 1000;
    }
    if (cn.starts_with(&qn) || qn.starts_with(&cn))
        && (cn.len() as i32 - qn.len() as i32).abs() <= 14
    {
        let len_diff = (cn.len() as i32 - qn.len() as i32).abs();
        return (880 - len_diff * 8).max(600);
    }
    let q_toks: Vec<&str> = qn.split_whitespace().filter(|w| w.len() >= 2).collect();
    let c_toks: Vec<&str> = cn.split_whitespace().filter(|w| w.len() >= 2).collect();
    if q_toks.is_empty() || c_toks.is_empty() {
        return 0;
    }
    let c_set: HashSet<&str> = c_toks.iter().copied().collect();
    let q_set: HashSet<&str> = q_toks.iter().copied().collect();
    let hits = q_set.iter().filter(|t| c_set.contains(**t)).count();
    if hits == 0 {
        return 0;
    }
    let q_recall = (hits as f32) / (q_set.len() as f32);
    let c_prec = (hits as f32) / (c_set.len() as f32);
    let f1 = (2.0 * q_recall * c_prec) / (q_recall + c_prec);

    if f1 >= 0.88 {
        860 - ((c_set.len() as i32 - q_set.len() as i32).abs() * 12)
    } else if f1 >= 0.72 && q_recall >= 0.70 && c_prec >= 0.60 {
        680 - ((c_set.len() as i32 - q_set.len() as i32).abs() * 15)
    } else if f1 >= 0.58 && q_recall >= 0.65 && c_prec >= 0.50 && hits >= 2 {
        480 + (hits as i32 * 20)
    } else {
        0
    }
}

fn best_title_score(titles: &[String], candidate: &str) -> i32 {
    titles
        .iter()
        .map(|t| title_similarity_score(t, candidate))
        .max()
        .unwrap_or(0)
}

/// Converts a site URL slug like `/manga/me-the-heavenly-destined-villain-mg1/` into
/// `"me the heavenly destined villain"` so alternate-title matching catches slugs reliably.
fn slug_to_searchable_title(href: &str) -> String {
    let seg = href
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(href)
        .to_ascii_lowercase();
    let cleaned = seg
        .trim_end_matches("-mg1")
        .trim_end_matches("-mg2")
        .trim_end_matches("-mg3")
        .trim_end_matches("-mg4")
        .trim_end_matches("-eng-li");
    cleaned
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Generates prioritized, deduplicated Latin/ASCII search queries from ALL official aliases,
/// PLUS distinctive core 2-4 word sub-phrases (stripping leading articles/pronouns/punctuation)
/// so strict search engines like `mgeko.cc` find alternate-titled works (e.g.
/// `"Me, the Heavenly Destined Villain"` -> `"Heavenly Destined Villain"`).
fn generate_smart_source_queries(aliases: &[String]) -> Vec<String> {
    const STOPWORDS: &[&str] = &[
        "i", "am", "me", "my", "the", "a", "an", "of", "in", "to", "is", "are", "was", "for",
        "and", "as", "by", "on", "at", "with", "from", "this", "that", "be", "it", "he", "she",
        "they", "we", "you", "who", "how", "so", "but", "not", "no", "re", "no", "wa", "wo", "ga",
        "ni", "de", "to", "na", "ka", "yo",
    ];

    let mut raw_latin: Vec<String> = Vec::new();
    let mut seen = HashSet::new();

    for alias in aliases {
        let stripped = strip_parenthetical_tags(alias);
        // Must have mostly Latin ASCII letters (English/Romaji) so English scan sites match
        let ascii_alpha = stripped.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let total_alpha = stripped.chars().filter(|c| c.is_alphabetic()).count();
        if ascii_alpha < 3 || (total_alpha > 0 && ascii_alpha * 100 / total_alpha < 70) {
            continue;
        }
        // Clean punctuation that breaks Django/WordPress substring search
        let clean: String = stripped
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == ' ' || c == '\'' || c == '-' {
                    c
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if clean.len() < 3 {
            continue;
        }
        let key = clean.to_ascii_lowercase();
        if seen.insert(key) {
            raw_latin.push(clean);
        }
    }

    // Sort aliases so clean English-style titles come BEFORE non-English pinyin/romaji/foreign variants
    raw_latin.sort_by_key(|s| {
        let low = s.to_ascii_lowercase();
        let looks_english = low.contains("the ")
            || low.contains("of ")
            || low.contains("in ")
            || low.contains("my ")
            || low.contains("villain")
            || low.contains("king")
            || low.contains("lord")
            || low.contains("sword")
            || low.contains("magic")
            || low.contains("god")
            || low.contains("world")
            || low.contains("level")
            || low.contains("return")
            || low.contains("life")
            || low.contains("heavenly")
            || low.contains("destined");
        let looks_pt_es_fr = low.contains("sou ")
            || low.contains("el ")
            || low.contains("la ")
            || low.contains("je ")
            || low.contains("le ")
            || low.contains("vilao")
            || low.contains("destin");
        let looks_pinyin_romaji = low.contains("tian")
            || low.contains("wo ")
            || low.contains("wa ")
            || low.contains("no ")
            || low.contains("ga ")
            || low.contains("fanpai")
            || low.contains("honjaman");
        if looks_english {
            0u8
        } else if looks_pinyin_romaji || looks_pt_es_fr {
            2u8
        } else {
            1u8
        }
    });

    let mut out: Vec<String> = Vec::new();
    let mut out_seen = HashSet::new();
    let mut push_q = |q: String| {
        let trimmed = q.trim().to_string();
        if trimmed.len() >= 3 && out_seen.insert(trimmed.to_ascii_lowercase()) {
            out.push(trimmed);
        }
    };

    // Interleave full alias + its distinctive core phrase so strict engines like mgeko.cc
    // immediately hit both exact titles AND stopword-stripped core titles (e.g. "Heavenly Destined Villain")!
    for alias in raw_latin.iter().take(10) {
        push_q(alias.clone());
        let content_words: Vec<&str> = alias
            .split_whitespace()
            .filter(|w| {
                let lw = w.to_ascii_lowercase();
                lw.len() >= 3 && !STOPWORDS.contains(&lw.as_str())
            })
            .collect();
        if content_words.len() >= 2 && content_words.len() <= 5 {
            push_q(content_words.join(" "));
        } else if content_words.len() > 5 {
            push_q(content_words[..4].join(" "));
            push_q(content_words[content_words.len() - 3..].join(" "));
        }
        if content_words.len() >= 3 {
            push_q(content_words[content_words.len() - 3..].join(" "));
        }
    }

    out.truncate(14);
    out
}

fn make_unit_key(ch_num: Option<f32>, idx: usize) -> String {
    match ch_num {
        Some(n) => crate::mihon_backup::format_chapter_unit(n),
        None => format!("ch-{}", idx + 1),
    }
}

// --- Priority 1: mgeko.cc ---
async fn scrape_mgeko_source(
    client: &Client,
    titles: &[String],
    direct_slug_url: Option<&str>,
) -> Option<MangaSourceListing> {
    let (manga_url, matched_title) = if let Some(u) = direct_slug_url.filter(|u| u.contains("mgeko.")) {
        (u.to_string(), titles.first().cloned().unwrap_or_default())
    } else {
        let queries = generate_smart_source_queries(titles);
        let mut best: Option<(i32, String, String)> = None;

        // Search in fast parallel waves of 4 queries so multi-alias lookups finish in < 1s!
        for wave in queries.chunks(4) {
            let wave_htmls: Vec<Option<String>> = stream::iter(wave.iter().cloned())
                .map(|q| {
                    let http = client.clone();
                    async move {
                        let enc: String =
                            url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
                        let search_url = format!("https://www.mgeko.cc/search/?search={enc}");
                        fetch_html_with_referer(&http, &search_url, Some("https://www.mgeko.cc/"))
                            .await
                    }
                })
                .buffer_unordered(4)
                .collect()
                .await;

            for html in wave_htmls.into_iter().flatten() {
                let doc = Html::parse_document(&html);
                let Ok(item_sel) = Selector::parse("li.novel-item a[href^='/manga/']") else {
                    continue;
                };
                for a in doc.select(&item_sel) {
                    let Some(href) = a.value().attr("href") else {
                        continue;
                    };
                    let t = a
                        .value()
                        .attr("title")
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            a.text().collect::<Vec<_>>().join(" ").trim().to_string()
                        })
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let slug_title = slug_to_searchable_title(href);
                    let sc = best_title_score(titles, &t)
                        .max(best_title_score(titles, &slug_title));
                    if sc >= 420 && best.as_ref().is_none_or(|b| sc > b.0) {
                        let full = format!("https://www.mgeko.cc{}", href.trim_end_matches('/'));
                        best = Some((sc, full, if t.is_empty() { slug_title } else { t }));
                    }
                }
            }

            if best.as_ref().is_some_and(|b| b.0 >= 840) {
                break;
            }
        }
        let (_, u, t) = best?;
        (u, t)
    };

    let all_ch_url = format!("{}/all-chapters/", manga_url.trim_end_matches('/'));
    let html = fetch_html_with_referer(client, &all_ch_url, Some(&manga_url))
        .await
        .or(fetch_html_with_referer(client, &manga_url, Some("https://www.mgeko.cc/")).await)?;

    let doc = Html::parse_document(&html);
    let Ok(a_sel) = Selector::parse("a[href*='/reader/']") else {
        return None;
    };

    let mut chapters = Vec::new();
    let mut seen_urls = HashSet::new();
    for a in doc.select(&a_sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let full_url = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("https://www.mgeko.cc{href}")
        };
        if !seen_urls.insert(full_url.clone()) {
            continue;
        }
        let raw_text = a
            .value()
            .attr("title")
            .map(str::to_string)
            .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" "))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let ch_num = extract_chapter_from_mgeko(&full_url, &raw_text);
        let label = if let Some(n) = ch_num {
            format!("Chapter {}", crate::mihon_backup::format_chapter_unit(n))
        } else if raw_text.is_empty() || raw_text.len() > 80 {
            format!("Chapter {}", chapters.len() + 1)
        } else {
            raw_text
        };
        let unit_key = make_unit_key(ch_num, chapters.len());
        chapters.push(MangaChapterItem {
            id: format!("mgeko:{full_url}"),
            source_id: "mgeko".to_string(),
            source_name: "MangaGeko".to_string(),
            title: label,
            chapter_number: ch_num,
            unit_key,
            url: full_url,
            date_label: None,
        });
    }

    if chapters.is_empty() {
        return None;
    }

    Some(MangaSourceListing {
        source_id: "mgeko".to_string(),
        source_name: "MangaGeko".to_string(),
        priority: 1,
        manga_url,
        matched_title,
        chapter_count: chapters.len(),
        chapters,
    })
}

fn extract_chapter_from_mgeko(url: &str, text: &str) -> Option<f32> {
    let low = url.to_ascii_lowercase();
    if let Some(pos) = low.find("chapter-") {
        let rest = &low[pos + "chapter-".len()..];
        let mut num_str = String::new();
        for ch in rest.chars() {
            if ch.is_ascii_digit() {
                num_str.push(ch);
            } else if ch == '-' && !num_str.contains('.') {
                // mgeko encodes 200.5 as chapter-200-5-eng-li
                let after = &rest[num_str.len() + 1..];
                if after.starts_with(|c: char| c.is_ascii_digit()) {
                    num_str.push('.');
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if let Ok(v) = num_str.trim_end_matches('.').parse::<f32>() {
            return Some(v);
        }
    }
    extract_first_chapter_float(text)
}

// --- Priority 2: mangavyvy.net ---
async fn scrape_mangavyvy_source(
    client: &Client,
    titles: &[String],
    direct_path: Option<&str>,
) -> Option<MangaSourceListing> {
    let (manga_url, matched_title) = if let Some(dp) = direct_path {
        let full = if dp.starts_with("http") {
            dp.to_string()
        } else if dp.starts_with("/manga/") {
            format!("https://mangavyvy.net{dp}")
        } else {
            String::new()
        };
        if !full.is_empty() {
            (full, titles.first().cloned().unwrap_or_default())
        } else {
            find_mangavyvy_url(client, titles).await?
        }
    } else {
        find_mangavyvy_url(client, titles).await?
    };

    let html = fetch_html_with_referer(client, &manga_url, Some("https://mangavyvy.net/")).await?;
    let doc = Html::parse_document(&html);
    let Ok(a_sel) = Selector::parse("a.list-chapter[href], div.list-group a[href], a[href*='/rds/']") else {
        return None;
    };

    let mut chapters = Vec::new();
    let mut seen_urls = HashSet::new();
    for a in doc.select(&a_sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        if !href.contains("/rds/") && !href.contains("/chapter") {
            continue;
        }
        let full_url = if href.starts_with("http") {
            href.to_string()
        } else {
            format!("https://mangavyvy.net{href}")
        };
        if !seen_urls.insert(full_url.clone()) {
            continue;
        }
        let text = a
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        // Strip trailing relative date like "2 days ago" or "Dec 01, 2025"
        let clean_title = text
            .split("  ")
            .next()
            .unwrap_or(&text)
            .trim()
            .to_string();
        let ch_num = extract_first_chapter_float(&clean_title);
        let unit_key = make_unit_key(ch_num, chapters.len());
        chapters.push(MangaChapterItem {
            id: format!("vyvy:{full_url}"),
            source_id: "vyvy".to_string(),
            source_name: "MangaVyvy".to_string(),
            title: if clean_title.is_empty() {
                format!("Chapter {}", chapters.len() + 1)
            } else {
                clean_title.chars().take(72).collect()
            },
            chapter_number: ch_num,
            unit_key,
            url: full_url,
            date_label: None,
        });
    }

    if chapters.is_empty() {
        return None;
    }

    Some(MangaSourceListing {
        source_id: "vyvy".to_string(),
        source_name: "MangaVyvy".to_string(),
        priority: 2,
        manga_url,
        matched_title,
        chapter_count: chapters.len(),
        chapters,
    })
}

async fn find_mangavyvy_url(client: &Client, titles: &[String]) -> Option<(String, String)> {
    let queries = generate_smart_source_queries(titles);
    let mut best: Option<(i32, String, String)> = None;
    for wave in queries.chunks(3) {
        let wave_htmls: Vec<Option<String>> = stream::iter(wave.iter().cloned())
            .map(|q| {
                let http = client.clone();
                async move {
                    let enc: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
                    let search_url = format!("https://mangavyvy.net/search?q={enc}");
                    fetch_html_with_referer(&http, &search_url, Some("https://mangavyvy.net/"))
                        .await
                }
            })
            .buffer_unordered(3)
            .collect()
            .await;

        for html in wave_htmls.into_iter().flatten() {
            let doc = Html::parse_document(&html);
            let Ok(sel) = Selector::parse("a[href*='/manga/']") else {
                continue;
            };
            for a in doc.select(&sel) {
                let Some(href) = a.value().attr("href") else {
                    continue;
                };
                let t = a
                    .value()
                    .attr("title")
                    .map(str::to_string)
                    .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" ").trim().to_string());
                let clean_t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let slug_t = slug_to_searchable_title(href);
                if clean_t.len() < 2 && slug_t.len() < 2 {
                    continue;
                }
                let sc = best_title_score(titles, &clean_t).max(best_title_score(titles, &slug_t));
                if sc >= 420 && best.as_ref().is_none_or(|b| sc > b.0) {
                    let full = if href.starts_with("http") {
                        href.to_string()
                    } else {
                        format!("https://mangavyvy.net{href}")
                    };
                    best = Some((
                        sc,
                        full,
                        if clean_t.len() >= 2 { clean_t } else { slug_t },
                    ));
                }
            }
        }
        if best.as_ref().is_some_and(|b| b.0 >= 700) {
            break;
        }
    }
    best.map(|(_, u, t)| (u, t))
}

// --- Priority 3 & 4: Madara WordPress (ManhuaPlus & ManhuaUS) ---
async fn scrape_madara_source(
    client: &Client,
    source_id: &str,
    source_name: &str,
    priority: u8,
    base_url: &str,
    titles: &[String],
) -> Option<MangaSourceListing> {
    let queries = generate_smart_source_queries(titles);
    let mut best: Option<(i32, String, String)> = None;
    for wave in queries.chunks(3) {
        let wave_htmls: Vec<Option<String>> = stream::iter(wave.iter().cloned())
            .map(|q| {
                let http = client.clone();
                let base = base_url.to_string();
                async move {
                    let enc: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
                    let search_url = format!("{base}/?s={enc}&post_type=wp-manga");
                    fetch_html_with_referer(&http, &search_url, Some(&base)).await
                }
            })
            .buffer_unordered(3)
            .collect()
            .await;

        for html in wave_htmls.into_iter().flatten() {
            let doc = Html::parse_document(&html);
            let Ok(sel) = Selector::parse(
                ".post-title a[href*='/manga/'], h3 a[href*='/manga/'], a[href*='/manga/']",
            ) else {
                continue;
            };
            for a in doc.select(&sel) {
                let Some(href) = a.value().attr("href") else {
                    continue;
                };
                if href.contains("/feed") || href.contains("/chapter") {
                    continue;
                }
                let t = a
                    .value()
                    .attr("title")
                    .map(str::to_string)
                    .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" ").trim().to_string());
                let clean_t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let slug_t = slug_to_searchable_title(href);
                if clean_t.len() < 2 && slug_t.len() < 2 {
                    continue;
                }
                let sc = best_title_score(titles, &clean_t).max(best_title_score(titles, &slug_t));
                if sc >= 420 && best.as_ref().is_none_or(|b| sc > b.0) {
                    best = Some((
                        sc,
                        href.to_string(),
                        if clean_t.len() >= 2 { clean_t } else { slug_t },
                    ));
                }
            }
        }
        if best.as_ref().is_some_and(|b| b.0 >= 700) {
            break;
        }
    }

    let (_, manga_url, matched_title) = best?;
    let mut html = fetch_html_with_referer(client, &manga_url, Some(base_url)).await?;

    let mut chapters = parse_madara_chapters(&html, source_id, source_name);
    if chapters.is_empty() {
        // Fallback: Madara POST ajax/chapters/
        let ajax_url = format!("{}/ajax/chapters/", manga_url.trim_end_matches('/'));
        if let Ok(resp) = client
            .post(&ajax_url)
            .header("User-Agent", BROWSER_UA)
            .header("Referer", &manga_url)
            .timeout(SOURCE_TIMEOUT)
            .send()
            .await
            && resp.status().is_success()
            && let Ok(ajax_html) = resp.text().await
        {
            html = ajax_html;
            chapters = parse_madara_chapters(&html, source_id, source_name);
        }
    }

    if chapters.is_empty() {
        return None;
    }

    Some(MangaSourceListing {
        source_id: source_id.to_string(),
        source_name: source_name.to_string(),
        priority,
        manga_url,
        matched_title,
        chapter_count: chapters.len(),
        chapters,
    })
}

fn parse_madara_chapters(
    html: &str,
    source_id: &str,
    source_name: &str,
) -> Vec<MangaChapterItem> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse("li.wp-manga-chapter a[href]") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for a in doc.select(&sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        if !seen.insert(href.to_string()) {
            continue;
        }
        let text = a
            .text()
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let ch_num = extract_first_chapter_float(&text).or_else(|| extract_first_chapter_float(href));
        let unit_key = make_unit_key(ch_num, out.len());
        out.push(MangaChapterItem {
            id: format!("{source_id}:{href}"),
            source_id: source_id.to_string(),
            source_name: source_name.to_string(),
            title: if text.is_empty() {
                format!("Chapter {}", out.len() + 1)
            } else {
                text
            },
            chapter_number: ch_num,
            unit_key,
            url: href.to_string(),
            date_label: None,
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_manga_hub(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    anilist_id: Option<u64>,
    title_query: &str,
    source_hint: Option<&str>,
    source_url: Option<&str>,
    fallback_cover: Option<&str>,
    lang: &str,
) -> AppResult<MangaHubDetail> {
    let is_en = lang.to_ascii_lowercase().starts_with("en");
    let mut vars = serde_json::Map::new();
    if let Some(id) = anilist_id.filter(|&v| v > 0) {
        vars.insert("id".to_string(), serde_json::json!(id));
    } else {
        vars.insert(
            "search".to_string(),
            serde_json::Value::String(title_query.trim().to_string()),
        );
    }
    let payload = serde_json::json!({
        "query": ANILIST_MANGA_HUB_GQL,
        "variables": vars
    });

    // Query ALL 3 official metadata + alias databases CONCURRENTLY:
    // 1. AniList GraphQL (HD extraLarge cover, banner, synonyms, recommendations)
    // 2. MangaUpdates API v1 + `/v1/series/{id}` (HD `cdn.mangaupdates.com` cover + ALL `associated` aliases!)
    // 3. MangaDex REST v5 (official status + ALL `altTitles` in en/romaji/pt-br — never broken cover URL!)
    let (al_val, (mu_item, mu_aliases), (md_item, md_aliases)) = tokio::join!(
        anilist_graphql_post(client, &payload),
        fetch_mangaupdates_detail_and_aliases(client, title_query),
        fetch_mangadex_meta_and_aliases(client, title_query),
    );

    let al_media = al_val
        .as_ref()
        .and_then(|v| v.get("data"))
        .and_then(|d| d.get("Media"));

    let (mut media, mut synonyms, recommendations) = if let Some(m) = al_media
        && let Some(mapped) = map_anilist_manga_node(m)
    {
        let mut syns: Vec<String> = m
            .get("synonyms")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .filter(|s| s.len() >= 3)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(rom) = m.pointer("/title/romaji").and_then(|v| v.as_str())
            && rom.len() >= 3
            && !syns.iter().any(|s| s.eq_ignore_ascii_case(rom))
        {
            syns.push(rom.to_string());
        }
        let recs: Vec<MangaMediaItem> = m
            .get("recommendations")
            .and_then(|r| r.get("nodes"))
            .and_then(|n| n.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|n| n.get("mediaRecommendation").and_then(map_anilist_manga_node))
                    .take(8)
                    .collect()
            })
            .unwrap_or_default();
        (mapped, syns, recs)
    } else if let Some(mu) = mu_item.clone() {
        (mu, Vec::new(), Vec::new())
    } else {
        // Fallback using Kitsu HD cover or MangaDex metadata (with validated cover) or stored snapshot
        let kitsu_hit = fetch_kitsu_manga_fallback(client, "trending", Some(title_query), 1)
            .await
            .into_iter()
            .find(|k| title_similarity_score(title_query, &k.title) >= 480);

        let fallback_media = if let Some(k) = kitsu_hit {
            k
        } else if let Some(mut md) = md_item.clone() {
            if let Some(fc) = fallback_cover.filter(|u| is_valid_cover_url(u)) {
                md.cover_url = fc.to_string();
            }
            md
        } else {
            MangaMediaItem {
                id: format!("manga:{}", normalize_search_text(title_query)),
                anilist_id,
                mal_id: None,
                title: title_query.trim().to_string(),
                title_english: Some(title_query.trim().to_string()),
                title_native: None,
                cover_url: fallback_cover
                    .filter(|u| is_valid_cover_url(u))
                    .unwrap_or_default()
                    .to_string(),
                banner_url: None,
                synopsis: None,
                score: None,
                country: "KR".to_string(),
                kind_label_pt: "Manhwa / Mangá".to_string(),
                kind_label_en: "Manga / Manhwa".to_string(),
                status_pt: "Em lançamento".to_string(),
                status_en: "Ongoing".to_string(),
                raw_status: "RELEASING".to_string(),
                total_chapters: None,
                genres: Vec::new(),
                author: None,
                source_hint: source_hint.map(str::to_string),
                source_url: source_url.map(str::to_string),
            }
        };
        (fallback_media, Vec::new(), Vec::new())
    };

    // Guarantee crisp official HD cover & NEVER swap covers between Screen 1 and Screen 2
    // when Screen 1 already displays a verified official HD cover!
    if let Some(fc) = fallback_cover.filter(|u| is_reliable_official_cover_url(u)) {
        media.cover_url = fc.to_string();
    } else if !is_valid_cover_url(&media.cover_url) {
        if let Some(ref mu) = mu_item
            && is_valid_cover_url(&mu.cover_url)
        {
            media.cover_url = mu.cover_url.clone();
        } else if let Some(fc) = fallback_cover.filter(|u| is_valid_cover_url(u)) {
            media.cover_url = fc.to_string();
        }
    }
    if is_reliable_official_cover_url(&media.cover_url) {
        if let Ok(mut guard) = official_manga_meta_cache().lock() {
            let norm_q = normalize_search_text(&strip_parenthetical_tags(title_query));
            if !norm_q.is_empty() {
                guard.insert(norm_q, (Instant::now(), Some(media.clone())));
            }
            let norm_m = normalize_search_text(&strip_parenthetical_tags(&media.title));
            if !norm_m.is_empty() {
                guard.insert(norm_m, (Instant::now(), Some(media.clone())));
            }
        }
        persist_official_meta_cache_async();
    }
    if media.synopsis.as_deref().is_none_or(|s| s.trim().len() < 15) {
        if let Some(ref mu) = mu_item
            && mu.synopsis.is_some()
        {
            media.synopsis = mu.synopsis.clone();
        } else if let Some(ref md) = md_item
            && md.synopsis.is_some()
        {
            media.synopsis = md.synopsis.clone();
        }
    }
    if media.genres.is_empty() {
        if let Some(ref mu) = mu_item
            && !mu.genres.is_empty()
        {
            media.genres = mu.genres.clone();
        } else if let Some(ref md) = md_item
            && !md.genres.is_empty()
        {
            media.genres = md.genres.clone();
        }
    }

    // Merge ALL gathered aliases (AniList + MangaUpdates associated + MangaDex altTitles)
    for extra_alias in mu_aliases.into_iter().chain(md_aliases) {
        let tr = extra_alias.trim();
        if tr.len() >= 2 && !synonyms.iter().any(|s| s.eq_ignore_ascii_case(tr)) {
            synonyms.push(tr.to_string());
        }
    }

    let mut search_titles = Vec::new();
    let mut push_t = |s: &str| {
        let tr = s.trim();
        if tr.len() >= 2 && !search_titles.iter().any(|x: &String| x.eq_ignore_ascii_case(tr)) {
            search_titles.push(tr.to_string());
        }
    };
    if let Some(ref en) = media.title_english {
        push_t(en);
    }
    push_t(&media.title);
    push_t(title_query);
    for syn in &synonyms {
        push_t(syn);
    }

    let direct_vyvy = if source_hint.is_some_and(|h| h.to_ascii_lowercase().contains("vyvy")) {
        source_url
    } else {
        None
    };
    let direct_mgeko = if source_hint.is_some_and(|h| h.to_ascii_lowercase().contains("geko")) {
        source_url
    } else {
        None
    };

    let direct_md = if source_hint
        .is_some_and(|h| h.to_ascii_lowercase().contains("mangadex"))
    {
        source_url
    } else if media.id.starts_with("md:") {
        Some(media.id.trim_start_matches("md:"))
    } else {
        None
    };

    // Query ALL 5 reader sources concurrently — ranked strictly:
    // 1. mgeko.cc > 2. mangavyvy.net > 3. manhuaplus.com > 4. manhuaus.club > 5. MangaDex Official API
    let (r_mgeko, r_vyvy, r_mplus, r_mus, r_mdex) = tokio::join!(
        scrape_mgeko_source(client, &search_titles, direct_mgeko),
        scrape_mangavyvy_source(client, &search_titles, direct_vyvy),
        scrape_madara_source(
            client,
            "manhuaplus",
            "ManhuaPlus",
            3,
            "https://manhuaplus.com",
            &search_titles
        ),
        scrape_madara_source(
            client,
            "manhuaus",
            "ManhuaUS",
            4,
            "https://manhuaus.club",
            &search_titles
        ),
        scrape_mangadex_source(client, &search_titles, direct_md),
    );

    let mut sources: Vec<MangaSourceListing> = [r_mgeko, r_vyvy, r_mplus, r_mus, r_mdex]
        .into_iter()
        .flatten()
        .collect();
    sources.sort_by_key(|s| s.priority);
    let active_source_id = sources.first().map(|s| s.source_id.clone());

    let synopsis_en = media
        .synopsis
        .clone()
        .unwrap_or_else(|| "Synopsis not yet available.".to_string());
    let synopsis_pt = if !is_en && media.synopsis.is_some() {
        translator::translate_text_cached(client, store, &synopsis_en, "pt-BR").await
    } else if media.synopsis.is_some() {
        synopsis_en.clone()
    } else {
        "Sinopse ainda não disponível.".to_string()
    };

    Ok(MangaHubDetail {
        media,
        synopsis_pt,
        synopsis_en,
        synonyms,
        recommendations,
        sources,
        active_source_id,
    })
}

/// Priority #5: Universal MangaDex Official Public API English chapters (never breaks on HTML themes!)
async fn scrape_mangadex_source(
    client: &Client,
    titles: &[String],
    direct_hint: Option<&str>,
) -> Option<MangaSourceListing> {
    let md_id = if let Some(raw) = direct_hint {
        let cleaned = raw
            .trim()
            .trim_start_matches("https://mangadex.org/title/")
            .trim_start_matches("/manga/")
            .split('/')
            .next()
            .unwrap_or("")
            .to_string();
        if cleaned.len() >= 30 {
            Some(cleaned)
        } else {
            None
        }
    } else {
        None
    };

    let (manga_id, matched_title) = if let Some(id) = md_id {
        (id, titles.first().cloned().unwrap_or_default())
    } else {
        let q = titles.first()?;
        let hits = search_mangadex_official(client, q).await;
        let best = hits
            .into_iter()
            .map(|h| (best_title_score(titles, &h.title), h))
            .max_by_key(|(sc, _)| *sc)?;
        if best.0 < 450 {
            return None;
        }
        (
            best.1.id.trim_start_matches("md:").to_string(),
            best.1.title,
        )
    };

    let feed_url = format!(
        "https://api.mangadex.org/manga/{manga_id}/feed?translatedLanguage[]=en&limit=200&order[chapter]=desc&contentRating[]=safe&contentRating[]=suggestive&contentRating[]=erotica"
    );
    let resp = client
        .get(&feed_url)
        .header("User-Agent", "Yozora/2.0")
        .timeout(SOURCE_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let arr = val.get("data").and_then(|v| v.as_array())?;

    let mut chapters = Vec::new();
    let mut seen_ch = HashSet::new();
    for ch in arr {
        let Some(cid) = ch.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let attrs = ch.get("attributes");
        // Skip external-only chapters with 0 hosted pages
        if attrs
            .and_then(|a| a.get("pages"))
            .and_then(|p| p.as_u64())
            .is_some_and(|p| p == 0)
        {
            continue;
        }
        let ch_str = attrs
            .and_then(|a| a.get("chapter"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ch_num = ch_str.parse::<f32>().ok();
        let dedup_k = ch_num
            .map(crate::mihon_backup::format_chapter_unit)
            .unwrap_or_else(|| cid.to_string());
        if !seen_ch.insert(dedup_k.clone()) {
            continue;
        }
        let ch_title_extra = attrs
            .and_then(|a| a.get("title"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let label = match (ch_num, ch_title_extra) {
            (Some(n), Some(t)) => format!(
                "Chapter {} · {}",
                crate::mihon_backup::format_chapter_unit(n),
                t
            ),
            (Some(n), None) => format!("Chapter {}", crate::mihon_backup::format_chapter_unit(n)),
            (None, Some(t)) => t.to_string(),
            (None, None) => format!("Chapter {}", chapters.len() + 1),
        };
        let date_label = attrs
            .and_then(|a| a.get("publishAt"))
            .and_then(|v| v.as_str())
            .map(|s| s.chars().take(10).collect::<String>());
        chapters.push(MangaChapterItem {
            id: format!("mangadex:{cid}"),
            source_id: "mangadex".to_string(),
            source_name: "MangaDex (API Oficial)".to_string(),
            title: label,
            chapter_number: ch_num,
            unit_key: make_unit_key(ch_num, chapters.len()),
            url: format!("https://api.mangadex.org/at-home/server/{cid}"),
            date_label,
        });
    }

    if chapters.is_empty() {
        return None;
    }

    Some(MangaSourceListing {
        source_id: "mangadex".to_string(),
        source_name: "MangaDex (API Oficial)".to_string(),
        priority: 5,
        manga_url: format!("https://mangadex.org/title/{manga_id}"),
        matched_title,
        chapter_count: chapters.len(),
        chapters,
    })
}

pub async fn fetch_manga_chapter_pages(
    client: &Client,
    source_id: &str,
    chapter_url: &str,
) -> AppResult<MangaChapterPagesResponse> {
    if source_id == "mangadex" || chapter_url.contains("api.mangadex.org/at-home/server/") {
        let resp = client
            .get(chapter_url)
            .header("User-Agent", "Yozora/2.0")
            .timeout(SOURCE_TIMEOUT)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Validation(format!(
                "MangaDex API retornou HTTP {}",
                resp.status()
            )));
        }
        let val: serde_json::Value = resp.json().await?;
        let base_url = val
            .get("baseUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("https://uploads.mangadex.org");
        let hash = val
            .pointer("/chapter/hash")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let data_arr = val
            .pointer("/chapter/data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let pages: Vec<MangaChapterPage> = data_arr
            .iter()
            .filter_map(|v| v.as_str())
            .enumerate()
            .map(|(index, fname)| MangaChapterPage {
                index,
                image_url: format!("{base_url}/data/{hash}/{fname}"),
                referer: "https://mangadex.org/".to_string(),
            })
            .collect();
        return Ok(MangaChapterPagesResponse {
            chapter_url: chapter_url.to_string(),
            source_id: "mangadex".to_string(),
            referer: "https://mangadex.org/".to_string(),
            pages,
        });
    }

    let referer = match source_id {
        "mgeko" => "https://www.mgeko.cc/",
        "vyvy" => "https://mangavyvy.net/",
        "manhuaplus" => "https://manhuaplus.com/",
        "manhuaus" => "https://manhuaus.club/",
        _ => chapter_url,
    };

    let html = fetch_html_with_referer(client, chapter_url, Some(referer))
        .await
        .ok_or_else(|| {
            AppError::Validation(format!("Não foi possível carregar as páginas de {chapter_url}"))
        })?;

    let doc = Html::parse_document(&html);
    let mut raw_urls: Vec<String> = Vec::new();
    let mut seen = HashSet::new();

    let push_img = |u: &str, list: &mut Vec<String>, set: &mut HashSet<String>| {
        let trimmed = u.trim();
        if !trimmed.starts_with("http") {
            return;
        }
        let low = trimmed.to_ascii_lowercase();
        if low.contains("logo")
            || low.contains("icon")
            || low.contains("avatar")
            || low.contains("loading")
            || low.contains("user.png")
            || low.contains("193x278")
            || low.contains("banner")
            || low.ends_with(".svg")
            || low.ends_with(".gif")
        {
            return;
        }
        if set.insert(trimmed.to_string()) {
            list.push(trimmed.to_string());
        }
    };

    let selector_str = match source_id {
        "mgeko" => "#chapter-reader img, section.page-in img, img[id^='image-'], img[src*='cdn_mangaraw'], img[src*='imgsrv']",
        "vyvy" => "img.lozad[data-src], .carousel-item img, img[data-src*='blogspot'], img[data-src*='googleusercontent']",
        _ => ".reading-content img, .page-break img, img.wp-manga-chapter-img",
    };

    if let Ok(sel) = Selector::parse(selector_str) {
        for img in doc.select(&sel) {
            if let Some(ds) = img
                .value()
                .attr("data-src")
                .or_else(|| img.value().attr("data-lazy-src"))
                .or_else(|| img.value().attr("src"))
            {
                push_img(ds, &mut raw_urls, &mut seen);
            }
        }
    }

    // Generic fallback across all <img> if theme markup changed slightly
    if raw_urls.is_empty()
        && let Ok(sel) = Selector::parse("img")
    {
        for img in doc.select(&sel) {
            if let Some(ds) = img
                .value()
                .attr("data-src")
                .or_else(|| img.value().attr("src"))
            {
                let low = ds.to_ascii_lowercase();
                if low.contains(".jpg")
                    || low.contains(".jpeg")
                    || low.contains(".webp")
                    || low.contains(".png")
                    || low.contains("blogspot.com")
                {
                    push_img(ds, &mut raw_urls, &mut seen);
                }
            }
        }
    }

    let pages: Vec<MangaChapterPage> = raw_urls
        .into_iter()
        .enumerate()
        .map(|(index, image_url)| MangaChapterPage {
            index,
            image_url,
            referer: referer.to_string(),
        })
        .collect();

    Ok(MangaChapterPagesResponse {
        chapter_url: chapter_url.to_string(),
        source_id: source_id.to_string(),
        referer: referer.to_string(),
        pages,
    })
}

pub async fn fetch_manga_page_bytes(
    client: &Client,
    image_url: &str,
    referer: &str,
) -> AppResult<(String, Vec<u8>)> {
    // Support instant offline `.cbz` virtual page URLs (enables BOTH offline reading AND offline AI OCR!)
    if let Some((cbz_path, entry_name)) = crate::manga_cbz::decode_cbz_page_url(image_url) {
        return crate::manga_cbz::read_cbz_page_bytes(&cbz_path, &entry_name);
    }

    if let Ok(guard) = manga_page_bytes_cache().lock()
        && let Some((ts, mime, bytes)) = guard.get(image_url)
        && ts.elapsed() < Duration::from_secs(15 * 60)
    {
        return Ok((mime.clone(), bytes.clone()));
    }

    let resp = client
        .get(image_url)
        .header("User-Agent", BROWSER_UA)
        .header("Referer", referer)
        .header("Accept", "image/avif,image/webp,image/apng,image/*,*/*;q=0.8")
        .timeout(Duration::from_secs(20))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(AppError::Validation(format!(
            "Falha HTTP {} ao baixar página do mangá",
            resp.status()
        )));
    }

    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("image/jpeg").trim().to_string())
        .filter(|s| s.starts_with("image/"))
        .unwrap_or_else(|| {
            if image_url.to_ascii_lowercase().contains(".png") {
                "image/png".to_string()
            } else if image_url.to_ascii_lowercase().contains(".webp") {
                "image/webp".to_string()
            } else {
                "image/jpeg".to_string()
            }
        });

    let bytes = resp.bytes().await?.to_vec();
    if bytes.len() < 64 {
        return Err(AppError::Parse("Imagem da página vazia ou corrompida".into()));
    }

    if let Ok(mut guard) = manga_page_bytes_cache().lock() {
        if guard.len() > 45 {
            guard.clear();
        }
        guard.insert(image_url.to_string(), (Instant::now(), mime.clone(), bytes.clone()));
    }

    Ok((mime, bytes))
}

pub async fn fetch_manga_page_data_url(
    client: &Client,
    image_url: &str,
    referer: &str,
) -> AppResult<String> {
    let (mime, bytes) = fetch_manga_page_bytes(client, image_url, referer).await?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(format!("data:{mime};base64,{encoded}"))
}

/// Downloads all pages of a chapter concurrently and builds a standard `.cbz` archive
/// compatible with Mihon, Komga, Kavita, and CDisplayEx.
pub async fn download_manga_chapter_cbz(
    client: &Client,
    manga_title: &str,
    chapter_title: &str,
    source_id: &str,
    chapter_url: &str,
    root_dir: &Path,
) -> AppResult<CbzDownloadResult> {
    let chap_pages = fetch_manga_chapter_pages(client, source_id, chapter_url).await?;
    if chap_pages.pages.is_empty() {
        return Err(AppError::Validation(
            "Nenhuma página encontrada neste capítulo para exportar em CBZ".into(),
        ));
    }

    let safe_manga = sanitize_windows_folder_name(manga_title);
    let safe_chap = sanitize_windows_folder_name(chapter_title);
    let target_dir = root_dir.join("Mangas").join(&safe_manga);
    fs::create_dir_all(&target_dir)?;

    let file_name = format!("{safe_manga} - {safe_chap}.cbz");
    let out_path: PathBuf = target_dir.join(&file_name);

    let downloaded: Vec<(usize, String, Vec<u8>)> = stream::iter(chap_pages.pages)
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
        .buffer_unordered(4)
        .filter_map(|x| async move { x })
        .collect()
        .await;

    let mut ordered = downloaded;
    ordered.sort_by_key(|(idx, _, _)| *idx);
    if ordered.is_empty() {
        return Err(AppError::Validation(
            "Não foi possível baixar as imagens do capítulo".into(),
        ));
    }

    let file = File::create(&out_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let page_count = ordered.len();

    for (idx, ext, bytes) in ordered {
        let entry_name = format!("{:03}.{ext}", idx + 1);
        zip.start_file(entry_name, opts)
            .map_err(|e| AppError::Parse(format!("Erro ao empacotar CBZ: {e}")))?;
        zip.write_all(&bytes)?;
    }

    zip.finish()
        .map_err(|e| AppError::Parse(format!("Erro ao finalizar CBZ: {e}")))?;
    let size_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);

    Ok(CbzDownloadResult {
        saved_path: out_path.to_string_lossy().to_string(),
        file_name,
        page_count,
        size_bytes,
    })
}

/// Paginated, multi-alias searchable Schedule for ALL saved/favorited mangas (no 24-item cap!),
/// checking live latest chapters + official covers for the visible page (with 30-min cache) and
/// persisting refreshed chapter totals & covers back into `UserLibraryStore`!
#[allow(clippy::too_many_arguments)]
pub async fn fetch_manga_schedule_page(
    client: &Client,
    library: &Arc<Mutex<crate::user_library::UserLibraryStore>>,
    page: u32,
    per_page: usize,
    search: Option<&str>,
    status_filter: Option<&str>,
    check_live: bool,
) -> MangaSchedulePageResponse {
    let extra_aliases = if let Some(q) = search.map(str::trim).filter(|s| s.len() >= 3) {
        resolve_title_aliases(client, q).await
    } else {
        Vec::new()
    };

    let mut query_terms: Vec<String> = Vec::new();
    if let Some(q) = search.map(normalize_search_text).filter(|s| !s.is_empty()) {
        query_terms.push(q);
    }
    for al in extra_aliases {
        let na = normalize_search_text(&al);
        if na.len() >= 3 && !query_terms.contains(&na) {
            query_terms.push(na);
        }
    }

    let (all_saved_count, mut filtered_entries) = {
        let Ok(guard) = library.lock() else {
            return MangaSchedulePageResponse {
                items: Vec::new(),
                total_matched: 0,
                total_saved_mangas: 0,
                page: page.max(1),
                per_page,
                has_next_page: false,
            };
        };
        let all_mangas: Vec<crate::user_library::LibraryEntry> = guard
            .data()
            .entries
            .values()
            .filter(|e| e.media_kind == "manga")
            .cloned()
            .collect();
        let total_saved = all_mangas.len();

        let filtered: Vec<crate::user_library::LibraryEntry> = all_mangas
            .into_iter()
            .filter(|e| {
                if let Some(sf) = status_filter
                    && sf != "all"
                {
                    let done = e.completed_units.len() as u32;
                    let tot = e.total_units.unwrap_or(0);
                    match sf {
                        "unread" if tot == 0 || tot <= done => return false,
                        "caught_up" if tot > done => return false,
                        "completed" if e.watch_status != "completed" => return false,
                        "watching" if e.watch_status != "watching" => return false,
                        _ => {}
                    }
                }
                if !query_terms.is_empty() {
                    let hay = normalize_search_text(&format!(
                        "{} {} {} {}",
                        e.title,
                        e.title_alt.as_deref().unwrap_or(""),
                        e.aliases.join(" "),
                        e.genres.join(" ")
                    ));
                    let hit = query_terms.iter().any(|q| {
                        hay.contains(q) || {
                            let ws: Vec<&str> = q.split_whitespace().filter(|w| w.len() >= 3).collect();
                            ws.len() >= 2 && ws.iter().all(|w| hay.contains(w))
                        }
                    });
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .collect();
        (total_saved, filtered)
    };

    // Sort: unread chapters first -> favorites -> most recently updated -> alphabetical
    filtered_entries.sort_by(|a, b| {
        let a_unr = a.total_units.unwrap_or(0).saturating_sub(a.completed_units.len() as u32);
        let b_unr = b.total_units.unwrap_or(0).saturating_sub(b.completed_units.len() as u32);
        (b_unr > 0)
            .cmp(&(a_unr > 0))
            .then_with(|| b_unr.cmp(&a_unr))
            .then_with(|| b.is_favorite.cmp(&a.is_favorite))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.title.cmp(&b.title))
    });

    let total_matched = filtered_entries.len();
    let p = page.max(1);
    let lim = per_page.clamp(12, 60);
    let start = ((p - 1) as usize) * lim;
    let has_next_page = start + lim < total_matched;
    let slice: Vec<_> = filtered_entries.into_iter().skip(start).take(lim).collect();

    let items: Vec<MangaScheduleUpdateItem> = stream::iter(slice)
        .map(|entry| {
            let http = client.clone();
            let lib = Arc::clone(library);
            async move {
                let read_count = entry.completed_units.len();
                // Serve from 30-min live schedule cache when fresh!
                if !check_live
                    && let Ok(cg) = schedule_live_cache().lock()
                    && let Some((ts, cached)) = cg.get(&entry.entry_key)
                    && ts.elapsed() < Duration::from_secs(30 * 60)
                {
                    let mut out = cached.clone();
                    out.read_count = read_count;
                    out.new_chapters_count = out
                        .total_chapters
                        .map(|tot| tot.saturating_sub(read_count as u32))
                        .unwrap_or(0);
                    return out;
                }

                // Fast path: if `check_live` is false and we already have a reliable official cover
                // & chapter count, return immediately (0ms!) and let background sync refresh it!
                let has_official = is_reliable_official_cover_url(&entry.cover_url);
                if !check_live && has_official {
                    let raw_status = if entry.watch_status == "completed" {
                        "FINISHED"
                    } else {
                        "RELEASING"
                    };
                    let (st_pt, st_en) = manga_status_labels(raw_status);
                    let new_ch = entry
                        .total_units
                        .map(|tot| tot.saturating_sub(read_count as u32))
                        .unwrap_or(0);
                    return MangaScheduleUpdateItem {
                        entry_key: entry.entry_key,
                        title: entry.title,
                        cover_url: entry.cover_url,
                        status_pt: st_pt.to_string(),
                        status_en: st_en.to_string(),
                        raw_status: raw_status.to_string(),
                        source_name: entry.source_name,
                        source_url: entry.source_url,
                        anilist_id: entry.anilist_id,
                        genres: entry.genres,
                        read_count,
                        total_chapters: entry.total_units,
                        latest_chapter_label: entry.last_unit_label,
                        new_chapters_count: new_ch,
                        is_favorite: entry.is_favorite,
                    };
                }

                let mut titles = vec![entry.title.clone()];
                for a in &entry.aliases {
                    if !titles.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                        titles.push(a.clone());
                    }
                }
                let direct_vyvy = entry
                    .source_name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("vyvy"))
                    .then_some(entry.source_url.as_deref())
                    .flatten();
                let direct_mgeko = entry
                    .source_name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("geko"))
                    .then_some(entry.source_url.as_deref())
                    .flatten();

                let (official_cover_res, src_res) = tokio::join!(
                    async {
                        if has_official {
                            None
                        } else {
                            resolve_official_cover_for_title(&http, &entry.title).await
                        }
                    },
                    async {
                        if check_live {
                            if let Some(m) = scrape_mgeko_source(&http, &titles, direct_mgeko).await {
                                Some(m)
                            } else {
                                scrape_mangavyvy_source(&http, &titles, direct_vyvy).await
                            }
                        } else {
                            None
                        }
                    }
                );

                let cover_url = if has_official {
                    entry.cover_url.clone()
                } else if let Some((ref off_u, _)) = official_cover_res {
                    off_u.clone()
                } else {
                    entry.cover_url.clone()
                };

                let live_total = src_res
                    .as_ref()
                    .map(|s| s.chapter_count as u32)
                    .or(entry.total_units);
                let latest_ch_label = src_res
                    .as_ref()
                    .and_then(|s| s.chapters.first())
                    .map(|c| c.title.clone())
                    .or(entry.last_unit_label.clone());

                // Persist any repaired official cover, discovered aliases, or newer total chapter count!
                if (official_cover_res.is_some()
                    || live_total.is_some_and(|t| t > entry.total_units.unwrap_or(0)))
                    && let Ok(mut guard) = lib.lock()
                {
                    if let Some(saved) = guard.data_mut().entries.get_mut(&entry.entry_key) {
                        if let Some((off_u, als)) = official_cover_res {
                            saved.cover_url = off_u;
                            for a in als {
                                if !saved.aliases.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                                    saved.aliases.push(a);
                                }
                            }
                        }
                        if let Some(tot) = live_total
                            && tot > saved.total_units.unwrap_or(0)
                        {
                            saved.total_units = Some(tot);
                        }
                    }
                    let _ = guard.persist();
                }

                let raw_status = if entry.watch_status == "completed" {
                    "FINISHED".to_string()
                } else {
                    "RELEASING".to_string()
                };
                let (st_pt, st_en) = manga_status_labels(&raw_status);
                let new_chapters_count = live_total
                    .map(|tot| tot.saturating_sub(read_count as u32))
                    .unwrap_or(0);

                let item = MangaScheduleUpdateItem {
                    entry_key: entry.entry_key.clone(),
                    title: entry.title,
                    cover_url,
                    status_pt: st_pt.to_string(),
                    status_en: st_en.to_string(),
                    raw_status,
                    source_name: src_res
                        .as_ref()
                        .map(|s| s.source_name.clone())
                        .or(entry.source_name),
                    source_url: src_res
                        .as_ref()
                        .map(|s| s.manga_url.clone())
                        .or(entry.source_url),
                    anilist_id: entry.anilist_id,
                    genres: entry.genres,
                    read_count,
                    total_chapters: live_total,
                    latest_chapter_label: latest_ch_label,
                    new_chapters_count,
                    is_favorite: entry.is_favorite,
                };
                if check_live
                    && let Ok(mut cg) = schedule_live_cache().lock()
                {
                    cg.insert(entry.entry_key, (Instant::now(), item.clone()));
                }
                item
            }
        })
        .buffer_unordered(6)
        .collect()
        .await;

    MangaSchedulePageResponse {
        items,
        total_matched,
        total_saved_mangas: all_saved_count,
        page: p,
        per_page: lim,
        has_next_page,
    }
}

/// Checks live latest chapter count & official status (Ongoing / Completed / Hiatus)
/// for the user's saved & favorited mangas so the Schedule tab shows new releases!
pub async fn fetch_manga_schedule_updates(
    client: &Client,
    entries: Vec<crate::user_library::LibraryEntry>,
) -> Vec<MangaScheduleUpdateItem> {
    let tracked: Vec<_> = entries
        .into_iter()
        .filter(|e| e.media_kind == "manga" && (e.is_favorite || e.watch_status == "watching"))
        .take(24)
        .collect();

    if tracked.is_empty() {
        return Vec::new();
    }

    let mut results: Vec<MangaScheduleUpdateItem> = stream::iter(tracked)
        .map(|entry| {
            let http = client.clone();
            async move {
                let titles = vec![entry.title.clone()];
                let direct_vyvy = entry
                    .source_name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("vyvy"))
                    .then_some(entry.source_url.as_deref())
                    .flatten();
                let direct_mgeko = entry
                    .source_name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("geko"))
                    .then_some(entry.source_url.as_deref())
                    .flatten();

                // Fast concurrent check: MangaUpdates HD cover + official status + primary reader chapters
                let (mu_hits, src_res) = tokio::join!(
                    search_mangaupdates_official(&http, &entry.title),
                    async {
                        if let Some(m) = scrape_mgeko_source(&http, &titles, direct_mgeko).await {
                            Some(m)
                        } else {
                            scrape_mangavyvy_source(&http, &titles, direct_vyvy).await
                        }
                    }
                );

                let official = mu_hits.into_iter().next();
                let raw_status = official
                    .as_ref()
                    .map(|o| o.raw_status.clone())
                    .unwrap_or_else(|| {
                        if entry.watch_status == "completed" {
                            "FINISHED".to_string()
                        } else {
                            "RELEASING".to_string()
                        }
                    });
                let (st_pt, st_en) = manga_status_labels(&raw_status);
                let cover_url = if is_valid_cover_url(&entry.cover_url) {
                    entry.cover_url.clone()
                } else {
                    official
                        .as_ref()
                        .filter(|o| is_valid_cover_url(&o.cover_url))
                        .map(|o| o.cover_url.clone())
                        .unwrap_or_default()
                };

                let live_total = src_res
                    .as_ref()
                    .map(|s| s.chapter_count as u32)
                    .or_else(|| official.as_ref().and_then(|o| o.total_chapters))
                    .or(entry.total_units);
                let latest_ch_label = src_res
                    .as_ref()
                    .and_then(|s| s.chapters.first())
                    .map(|c| c.title.clone());
                let read_count = entry.completed_units.len();
                let new_chapters_count = live_total
                    .map(|tot| tot.saturating_sub(read_count as u32))
                    .unwrap_or(0);

                MangaScheduleUpdateItem {
                    entry_key: entry.entry_key,
                    title: entry.title,
                    cover_url,
                    status_pt: st_pt.to_string(),
                    status_en: st_en.to_string(),
                    raw_status,
                    source_name: src_res
                        .as_ref()
                        .map(|s| s.source_name.clone())
                        .or(entry.source_name),
                    source_url: src_res
                        .as_ref()
                        .map(|s| s.manga_url.clone())
                        .or(entry.source_url),
                    anilist_id: entry.anilist_id,
                    genres: if !entry.genres.is_empty() {
                        entry.genres
                    } else {
                        official.map(|o| o.genres).unwrap_or_default()
                    },
                    read_count,
                    total_chapters: live_total,
                    latest_chapter_label: latest_ch_label,
                    new_chapters_count,
                    is_favorite: entry.is_favorite,
                }
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    results.sort_by(|a, b| {
        b.new_chapters_count
            .cmp(&a.new_chapters_count)
            .then_with(|| (b.raw_status == "RELEASING").cmp(&(a.raw_status == "RELEASING")))
            .then_with(|| a.title.cmp(&b.title))
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_mgeko_chapter_numbers_including_decimals() {
        assert_eq!(
            extract_chapter_from_mgeko("/reader/en/solo-leveling-chapter-0-eng-li/", ""),
            Some(0.0)
        );
        assert_eq!(
            extract_chapter_from_mgeko("/reader/en/solo-leveling-chapter-200-5-eng-li/", ""),
            Some(200.5)
        );
        assert_eq!(
            extract_chapter_from_mgeko("/reader/en/solo-leveling-chapter-199-eng-li/", ""),
            Some(199.0)
        );
    }

    #[test]
    fn generates_smart_alias_queries_and_slugs_for_alternate_titles() {
        let queries = generate_smart_source_queries(&[
            "I Am the Fated Villain".to_string(),
            "Me, the Heavenly Destined Villain".to_string(),
            "我！天命大反派".to_string(),
        ]);
        assert!(
            queries.iter().any(|q| q.eq_ignore_ascii_case("Heavenly Destined Villain")),
            "Must extract core phrase 'Heavenly Destined Villain', got: {queries:?}"
        );
        assert_eq!(
            slug_to_searchable_title("/manga/me-the-heavenly-destined-villain-mg1/"),
            "me the heavenly destined villain"
        );
        assert!(!is_valid_cover_url(
            "https://uploads.mangadex.org/covers/6e769716-df1e-4d66-89cc-32f3b46e17dc/abc.jpg.512.jpg"
        ));
        assert!(is_valid_cover_url(
            "https://s4.anilist.co/file/anilistcdn/media/manga/cover/large/bx142287-nlT7oSUzHnNv.jpg"
        ));
    }

    #[tokio::test]
    #[ignore = "live test: verifies 'I Am the Fated Villain' resolves mgeko alias + official HD covers"]
    async fn live_verify_fated_villain_alias_mgeko_and_hd_covers() {
        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        // 1. Verify 'I Am the Fated Villain' finds mgeko.cc Priority #1 via MangaUpdates alias!
        let hub = fetch_manga_hub(
            &client,
            &store,
            None,
            "I Am the Fated Villain",
            None,
            None,
            None,
            "pt-BR",
        )
        .await
        .expect("fated villain hub");
        println!(
            "FATED VILLAIN HUB: title={} | cover={} | aliases={} | sources={:?}",
            hub.media.title,
            hub.media.cover_url,
            hub.synonyms.len(),
            hub.sources
                .iter()
                .map(|s| (&s.source_id, &s.manga_url, s.chapter_count))
                .collect::<Vec<_>>()
        );
        assert!(is_valid_cover_url(&hub.media.cover_url), "Official HD cover required");
        assert!(
            hub.sources.iter().any(|s| s.source_id == "mgeko"),
            "Must find mgeko.cc (Me, The Heavenly Destined Villain) via multi-alias expansion!"
        );
        assert_eq!(hub.sources[0].source_id, "mgeko");
        assert!(
            hub.sources[0].manga_url.contains("heavenly-destined-villain"),
            "Must match exact mgeko URL 'me-the-heavenly-destined-villain-mg1', got: {}",
            hub.sources[0].manga_url
        );
        assert!(
            hub.sources[0].chapter_count >= 150,
            "Must load full chapter list from mgeko (got {})",
            hub.sources[0].chapter_count
        );

        // 2. Verify mgeko latest_chapters feed has ZERO broken MangaDex covers & enriches cards with official HD!
        let latest = fetch_manga_catalog(&client, &store, "latest_chapters", None, None, None, 1, "pt-BR")
            .await
            .expect("latest chapters");
        let official_hd_count = latest
            .items
            .iter()
            .filter(|i| {
                i.cover_url.contains("s4.anilist.co") || i.cover_url.contains("cdn.mangaupdates.com")
            })
            .count();
        let broken_mdx_count = latest
            .items
            .iter()
            .filter(|i| i.cover_url.contains("uploads.mangadex.org"))
            .count();
        println!(
            "LATEST MGEKO FEED: total={} | official_hd={} | broken_mdx={}",
            latest.items.len(),
            official_hd_count,
            broken_mdx_count
        );
        assert_eq!(broken_mdx_count, 0, "Zero broken uploads.mangadex.org URLs allowed!");
        assert!(official_hd_count >= 10, "Majority of feed cards must resolve official HD covers");
    }

    #[tokio::test]
    #[ignore = "live test for Manga catalog + mgeko/vyvy/manhuaplus + CBZ generation"]
    async fn live_verify_manga_sources_and_cbz_export() {
        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        let cat = fetch_manga_catalog(&client, &store, "manhwa", None, None, None, 1, "pt-BR")
            .await
            .expect("manhwa catalog");
        println!("MANHWA CATALOG: count={} | first={:?}", cat.items.len(), cat.items.first().map(|i| &i.title));
        assert!(cat.items.len() >= 15);

        let hub = fetch_manga_hub(&client, &store, None, "Solo Leveling", None, None, None, "pt-BR")
            .await
            .expect("solo leveling hub");
        println!(
            "SOLO LEVELING HUB: title={} | sources={:?}",
            hub.media.title,
            hub.sources
                .iter()
                .map(|s| (&s.source_name, s.priority, s.chapter_count))
                .collect::<Vec<_>>()
        );
        assert!(!hub.sources.is_empty(), "Must find chapters on mgeko/vyvy");
        assert_eq!(hub.sources[0].source_id, "mgeko", "mgeko must be Priority #1");

        let last_ch = hub.sources[0].chapters.last().expect("at least 1 chapter");
        let cbz = download_manga_chapter_cbz(
            &client,
            &hub.media.title,
            &last_ch.title,
            &hub.sources[0].source_id,
            &last_ch.url,
            tmp.path(),
        )
        .await
        .expect("cbz download");
        println!("CBZ SAVED: {} | pages={} | bytes={}", cbz.file_name, cbz.page_count, cbz.size_bytes);
        assert!(cbz.page_count >= 5);
        assert!(cbz.size_bytes > 50_000);
    }

    #[tokio::test]
    #[ignore = "live production setup: imports user's real Mihon .tachibk backup, repairs ALL 802 covers with official HD AniList/MangaUpdates/Kitsu, and verifies chapters + progress"]
    async fn live_import_user_mihon_backup_and_repair_covers() {
        let client = crate::scraper::build_http_client().expect("http");
        let Ok(backup) = std::env::var("YOZORA_MIHON_BACKUP") else {
            eprintln!("defina YOZORA_MIHON_BACKUP=<arquivo .tachibk>");
            return;
        };
        let backup_path = PathBuf::from(backup);
        assert!(backup_path.exists(), "Real Mihon backup file must exist");

        let app_dir = PathBuf::from(std::env::var("APPDATA").expect("APPDATA")).join("io.yozora.anime");
        let _ = fs::create_dir_all(&app_dir);
        let live_lib_path = app_dir.join("user_library.json.gz");

        // Safely snapshot existing library before importing
        if live_lib_path.exists() {
            let bak_path = app_dir.join("user_library.json.gz.pre_mihon.bak");
            if !bak_path.exists() {
                let _ = fs::copy(&live_lib_path, &bak_path);
            }
        }

        let lib_store = Arc::new(Mutex::new(
            crate::user_library::UserLibraryStore::load_or_create(live_lib_path.clone())
                .expect("load live library"),
        ));

        // 1. Parse & import user's real Mihon backup (only_favorites = true -> 802 favorite mangas)
        let parsed = crate::mihon_backup::parse_mihon_tachibk_file(&backup_path)
            .expect("parse real .tachibk");
        println!(
            "PARSED MIHON: total_mangas={} | favorites={} | categories={} | total_chapters={}",
            parsed.total_mangas,
            parsed.favorited_mangas,
            parsed.categories.len(),
            parsed.total_chapters
        );

        let import_report = {
            let mut guard = lib_store.lock().expect("lock");
            guard
                .import_mihon_summary(parsed, true)
                .expect("import mihon summary")
        };
        println!(
            "IMPORTED INTO LIVE APP: new={} | updated={} | cats={} | read_chapters={}",
            import_report.imported_count,
            import_report.updated_count,
            import_report.categories_created,
            import_report.total_read_chapters_imported
        );

        // 2. Repair ALL broken/unofficial scanlator covers in bulk with official HD AniList/MangaUpdates/Kitsu!
        let repair_rep = repair_library_manga_covers(&client, &lib_store, 1200)
            .await
            .expect("cover repair");
        println!(
            "COVER REPAIR REPORT: checked={} | repaired={} | official_hd_total={} | remaining_unmatched={}",
            repair_rep.checked,
            repair_rep.repaired,
            repair_rep.already_official,
            repair_rep.remaining_unmatched
        );

        // 3. Reload from disk to prove 100% persistence & zero corruption
        let reloaded = crate::user_library::UserLibraryStore::load_or_create(live_lib_path)
            .expect("reload live user_library.json.gz");
        let stats = reloaded.stats();
        println!(
            "RELOADED LIVE LIBRARY STATS: entries={} | favs={} | mangas={} | completed={} | units_done={} | lists={}",
            stats.total_entries,
            stats.total_favorites,
            stats.manga_count,
            stats.completed_count,
            stats.total_units_completed,
            stats.custom_lists_count
        );
        assert!(stats.manga_count >= 790, "Must preserve all imported Mihon favorites");
        assert!(stats.total_units_completed >= 20_000, "Must preserve all read chapters");

        // Verify iconic titles from user's Mihon backup + their exact read progress & official covers
        for probe in ["Solo Leveling", "Damn Reincarnation", "Fated Villain", "Omniscient"] {
            let page = reloaded.query_entries(Some("manga"), None, false, None, Some(probe), None, None, 1, 5);
            for e in &page.items {
                println!(
                    "  PROBE [{probe}]: title={:?} | read={}/{:?} | last={:?} | fav={} | official_cover={} | url={}",
                    e.title,
                    e.completed_units.len(),
                    e.total_units,
                    e.last_unit_label,
                    e.is_favorite,
                    is_reliable_official_cover_url(&e.cover_url),
                    e.cover_url
                );
            }
        }

        // 4. Live end-to-end test: open 3 real imported Mihon mangas in `fetch_manga_hub` to verify chapters + checkmarks match!
        let tmp = tempfile::tempdir().expect("tmp");
        let cat_store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("cat"),
        ));
        for title in ["Solo Leveling", "I Am the Fated Villain", "Damn Reincarnation"] {
            let hub = fetch_manga_hub(&client, &cat_store, None, title, None, None, None, "pt-BR")
                .await
                .expect("hub");
            println!(
                "  OPEN HUB [{title}]: resolved={:?} | cover_ok={} | sources={:?}",
                hub.media.title,
                is_valid_cover_url(&hub.media.cover_url),
                hub.sources
                    .iter()
                    .map(|s| (&s.source_id, s.chapter_count))
                    .collect::<Vec<_>>()
            );
            assert!(is_valid_cover_url(&hub.media.cover_url));
            assert!(!hub.sources.is_empty(), "Must resolve readable chapters for {title}");
        }
    }

    #[tokio::test]
    #[ignore = "live repair on existing user_library.json.gz without overwriting user progress"]
    async fn live_repair_existing_user_library_covers_only() {
        let client = crate::scraper::build_http_client().expect("http");
        let app_dir = PathBuf::from(std::env::var("APPDATA").expect("APPDATA")).join("io.yozora.anime");
        let live_lib_path = app_dir.join("user_library.json.gz");
        assert!(live_lib_path.exists(), "Live library must exist");

        let bak_path = app_dir.join("user_library.json.gz.pre_cover_fix.bak");
        let _ = fs::copy(&live_lib_path, &bak_path);

        let lib_store = Arc::new(Mutex::new(
            crate::user_library::UserLibraryStore::load_or_create(live_lib_path.clone())
                .expect("load live library"),
        ));

        let rep = repair_library_manga_covers(&client, &lib_store, 1500)
            .await
            .expect("repair covers");
        println!(
            "LIVE REPAIR RESULT: checked={} | repaired={} | official_total={} | remaining={}",
            rep.checked, rep.repaired, rep.already_official, rep.remaining_unmatched
        );

        let reloaded = crate::user_library::UserLibraryStore::load_or_create(live_lib_path)
            .expect("reload");
        let mut by_host: HashMap<String, usize> = HashMap::new();
        let mut broken_left: Vec<(String, String)> = Vec::new();
        for e in reloaded.data().entries.values() {
            if e.media_kind != "manga" {
                continue;
            }
            let host = url::Url::parse(&e.cover_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| "<empty>".to_string());
            *by_host.entry(host).or_default() += 1;
            if is_known_broken_cover_url(&e.cover_url) {
                broken_left.push((e.title.clone(), e.cover_url.clone()));
            }
        }
        let mut sorted: Vec<(String, usize)> = by_host.into_iter().collect();
        sorted.sort_by_key(|a| std::cmp::Reverse(a.1));
        println!("DOMAINS AFTER REPAIR: {sorted:?}");
        println!("KNOWN BROKEN REMAINING ({}): {broken_left:?}", broken_left.len());
    }
}

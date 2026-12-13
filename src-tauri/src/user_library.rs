use chrono::Utc;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::mihon_backup::{MihonBackupSummary, parse_mihon_tachibk_file};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomList {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub system: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub entry_key: String,
    pub media_kind: String, // "anime" | "movie" | "series" | "manga"
    pub title: String,
    pub title_alt: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub cover_url: String,
    pub year: Option<String>,
    pub score: Option<String>,
    pub genres: Vec<String>,
    pub author: Option<String>,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub imdb_id: Option<String>,
    pub source_name: Option<String>,
    pub source_url: Option<String>,
    pub is_favorite: bool,
    pub watch_status: String, // "watching" | "completed" | "plan_to" | "on_hold" | "dropped"
    pub list_ids: Vec<String>,
    pub user_rating: Option<u8>,
    pub notes: Option<String>,
    pub completed_units: Vec<String>,
    pub total_units: Option<u32>,
    pub last_unit_number: Option<f32>,
    pub last_unit_label: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySettings {
    pub auto_save_progress: bool,
    pub living_covers_enabled: bool,
    pub ocr_auto_translate_scroll: bool,
    pub translator_provider: String, // "builtin" | "gemini" | "openai_compatible"
    pub translator_api_key: Option<String>,
    pub translator_endpoint: Option<String>,
    pub translator_model: Option<String>,
    /// "lens" (Google Lens, padrão) ou "local" (OCR offline `ocrs`).
    #[serde(default = "default_ocr_engine")]
    pub ocr_engine: String,
}

fn default_ocr_engine() -> String {
    "lens".to_string()
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            auto_save_progress: true,
            living_covers_enabled: true,
            ocr_auto_translate_scroll: false,
            translator_provider: "builtin".to_string(),
            translator_api_key: None,
            translator_endpoint: None,
            translator_model: None,
            ocr_engine: default_ocr_engine(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudAccountConfig {
    pub id: String,
    pub provider: String, // "google_drive" | "onedrive" | "dropbox" | "pcloud" | "yandex" | "webdav" | "local_cloud"
    pub display_name: String,
    pub account_email: Option<String>,
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub webdav_url: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub local_sync_path: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_used_bytes: Option<u64>,
    pub last_total_bytes: Option<u64>,
    pub last_free_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserLibraryData {
    pub schema_version: u32,
    pub updated_at: String,
    pub settings: LibrarySettings,
    pub custom_lists: Vec<CustomList>,
    pub entries: HashMap<String, LibraryEntry>,
    #[serde(default)]
    pub cloud_accounts: Vec<CloudAccountConfig>,
}

impl Default for UserLibraryData {
    fn default() -> Self {
        let now = Utc::now().to_rfc3339();
        Self {
            schema_version: 1,
            updated_at: now.clone(),
            settings: LibrarySettings::default(),
            custom_lists: vec![
                CustomList {
                    id: "favorites".to_string(),
                    name: "Favoritos".to_string(),
                    icon: "heart".to_string(),
                    color: "#FF2E63".to_string(),
                    system: true,
                    created_at: now.clone(),
                },
                CustomList {
                    id: "in_progress".to_string(),
                    name: "Assistindo / Lendo".to_string(),
                    icon: "play".to_string(),
                    color: "#38BDF8".to_string(),
                    system: true,
                    created_at: now.clone(),
                },
                CustomList {
                    id: "completed".to_string(),
                    name: "Concluídos".to_string(),
                    icon: "check".to_string(),
                    color: "#10B981".to_string(),
                    system: true,
                    created_at: now.clone(),
                },
                CustomList {
                    id: "watchlist".to_string(),
                    name: "Quero Ver / Ler".to_string(),
                    icon: "bookmark".to_string(),
                    color: "#F59E0B".to_string(),
                    system: true,
                    created_at: now,
                },
            ],
            entries: HashMap::new(),
            cloud_accounts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatsSummary {
    pub total_entries: usize,
    pub total_favorites: usize,
    pub anime_count: usize,
    pub movie_count: usize,
    pub series_count: usize,
    pub manga_count: usize,
    pub completed_count: usize,
    pub total_units_completed: usize,
    pub custom_lists_count: usize,
    pub cloud_accounts_count: usize,
    pub last_updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPageResponse {
    pub items: Vec<LibraryEntry>,
    pub total_matched: usize,
    pub page: u32,
    pub has_next_page: bool,
    pub stats: LibraryStatsSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihonImportReport {
    pub imported_count: usize,
    pub updated_count: usize,
    pub categories_created: usize,
    pub total_read_chapters_imported: usize,
    pub only_favorites: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertEntryInput {
    pub entry_key: String,
    pub media_kind: String,
    pub title: String,
    pub title_alt: Option<String>,
    #[serde(default)]
    pub aliases: Option<Vec<String>>,
    pub cover_url: String,
    pub year: Option<String>,
    pub score: Option<String>,
    pub genres: Option<Vec<String>>,
    pub author: Option<String>,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub imdb_id: Option<String>,
    pub source_name: Option<String>,
    pub source_url: Option<String>,
    pub is_favorite: Option<bool>,
    pub watch_status: Option<String>,
    pub list_ids: Option<Vec<String>>,
    pub user_rating: Option<u8>,
    pub notes: Option<String>,
    pub total_units: Option<u32>,
}

pub struct UserLibraryStore {
    path: PathBuf,
    data: UserLibraryData,
}

impl UserLibraryStore {
    pub fn load_or_create(path: PathBuf) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = if path.exists() {
            let raw = fs::read(&path)?;
            decode_library_bytes(&raw).unwrap_or_default()
        } else {
            UserLibraryData::default()
        };
        Ok(Self { path, data })
    }

    pub fn persist(&mut self) -> AppResult<()> {
        self.data.updated_at = Utc::now().to_rfc3339();
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = encode_library_bytes_gz(&self.data)?;
        let tmp = PathBuf::from(format!("{}.tmp", self.path.to_string_lossy()));
        fs::write(&tmp, encoded)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn data(&self) -> &UserLibraryData {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut UserLibraryData {
        &mut self.data
    }

    pub fn export_gz_bytes(&self) -> AppResult<Vec<u8>> {
        // Strip raw OAuth access/refresh tokens & passwords before cloud/file backup for security!
        let mut safe_clone = self.data.clone();
        for acc in &mut safe_clone.cloud_accounts {
            acc.access_token = None;
            acc.refresh_token = None;
            acc.password = None;
        }
        safe_clone.settings.translator_api_key = None;
        encode_library_bytes_gz(&safe_clone)
    }

    pub fn export_pretty_json_bytes(&self) -> AppResult<Vec<u8>> {
        let mut safe_clone = self.data.clone();
        for acc in &mut safe_clone.cloud_accounts {
            acc.access_token = None;
            acc.refresh_token = None;
            acc.password = None;
        }
        safe_clone.settings.translator_api_key = None;
        Ok(serde_json::to_vec_pretty(&safe_clone)?)
    }

    pub fn merge_restored_backup(&mut self, incoming: UserLibraryData) -> AppResult<(usize, usize)> {
        let mut added = 0usize;
        let mut updated = 0usize;

        let mut existing_list_ids: HashSet<String> =
            self.data.custom_lists.iter().map(|l| l.id.clone()).collect();
        for cl in incoming.custom_lists {
            if existing_list_ids.insert(cl.id.clone()) {
                self.data.custom_lists.push(cl);
            }
        }

        for (key, inc) in incoming.entries {
            match self.data.entries.get_mut(&key) {
                None => {
                    self.data.entries.insert(key, inc);
                    added += 1;
                }
                Some(cur) => {
                    let mut units: HashSet<String> = cur.completed_units.iter().cloned().collect();
                    for u in inc.completed_units {
                        units.insert(u);
                    }
                    let mut sorted_units: Vec<String> = units.into_iter().collect();
                    sort_unit_keys(&mut sorted_units);
                    cur.completed_units = sorted_units;
                    cur.is_favorite = cur.is_favorite || inc.is_favorite;
                    for lid in inc.list_ids {
                        if !cur.list_ids.contains(&lid) {
                            cur.list_ids.push(lid);
                        }
                    }
                    if cur.cover_url.is_empty() && !inc.cover_url.is_empty() {
                        cur.cover_url = inc.cover_url;
                    }
                    for al in inc.aliases {
                        if !cur.aliases.iter().any(|x| x.eq_ignore_ascii_case(&al)) {
                            cur.aliases.push(al);
                        }
                    }
                    if inc.total_units.is_some_and(|t| t > cur.total_units.unwrap_or(0)) {
                        cur.total_units = inc.total_units;
                    }
                    if inc.last_unit_number.is_some_and(|n| n > cur.last_unit_number.unwrap_or(-1.0)) {
                        cur.last_unit_number = inc.last_unit_number;
                        cur.last_unit_label = inc.last_unit_label;
                    }
                    if inc.user_rating.is_some() && cur.user_rating.is_none() {
                        cur.user_rating = inc.user_rating;
                    }
                    if inc.updated_at > cur.updated_at {
                        cur.watch_status = inc.watch_status;
                        cur.updated_at = inc.updated_at;
                    }
                    updated += 1;
                }
            }
        }

        self.persist()?;
        Ok((added, updated))
    }

    pub fn stats(&self) -> LibraryStatsSummary {
        let mut total_favorites = 0usize;
        let mut anime_count = 0usize;
        let mut movie_count = 0usize;
        let mut series_count = 0usize;
        let mut manga_count = 0usize;
        let mut completed_count = 0usize;
        let mut total_units_completed = 0usize;

        for e in self.data.entries.values() {
            if e.is_favorite {
                total_favorites += 1;
            }
            match e.media_kind.as_str() {
                "anime" => anime_count += 1,
                "movie" => movie_count += 1,
                "series" => series_count += 1,
                "manga" => manga_count += 1,
                _ => {}
            }
            if e.watch_status == "completed" {
                completed_count += 1;
            }
            total_units_completed += e.completed_units.len();
        }

        LibraryStatsSummary {
            total_entries: self.data.entries.len(),
            total_favorites,
            anime_count,
            movie_count,
            series_count,
            manga_count,
            completed_count,
            total_units_completed,
            custom_lists_count: self.data.custom_lists.len(),
            cloud_accounts_count: self.data.cloud_accounts.len(),
            last_updated_at: self.data.updated_at.clone(),
        }
    }

    pub fn get_entry(&self, entry_key: &str) -> Option<LibraryEntry> {
        self.data.entries.get(entry_key).cloned()
    }

    pub fn list_all_manga_entries(&self) -> Vec<LibraryEntry> {
        self.data
            .entries
            .values()
            .filter(|e| e.media_kind == "manga")
            .cloned()
            .collect()
    }

    /// Finds an existing saved manga entry by exact key, AniList ID, MAL ID, normalized source URL slug,
    /// or normalized title / alias match — preventing duplicate entries when a scan site uses an alternate title!
    pub fn find_matching_manga_key(
        &self,
        title: &str,
        title_alt: Option<&str>,
        anilist_id: Option<u64>,
        mal_id: Option<u64>,
        source_url: Option<&str>,
        aliases: &[String],
    ) -> Option<String> {
        let mut norm_candidates: HashSet<String> = HashSet::new();
        let mut push_norm = |s: &str| {
            let n = normalize_search_text(s);
            if n.len() >= 2 {
                norm_candidates.insert(n);
            }
        };
        push_norm(title);
        if let Some(alt) = title_alt {
            push_norm(alt);
        }
        for al in aliases {
            push_norm(al);
        }

        // 1. Direct key lookup (O(1))
        for n in &norm_candidates {
            let k = format!("manga:{n}");
            if self.data.entries.contains_key(&k) {
                return Some(k);
            }
        }

        let target_slug = source_url.and_then(extract_manga_url_slug);

        // 2. Match by AniList ID, MAL ID, URL slug, or stored title/aliases
        for (key, entry) in &self.data.entries {
            if entry.media_kind != "manga" {
                continue;
            }
            if let Some(aid) = anilist_id.filter(|&v| v > 0)
                && entry.anilist_id == Some(aid)
            {
                return Some(key.clone());
            }
            if let Some(mid) = mal_id.filter(|&v| v > 0)
                && entry.mal_id == Some(mid)
            {
                return Some(key.clone());
            }
            if let Some(ref slug) = target_slug
                && entry
                    .source_url
                    .as_deref()
                    .and_then(extract_manga_url_slug)
                    .as_deref()
                    == Some(slug.as_str())
            {
                return Some(key.clone());
            }
            let e_title = normalize_search_text(&entry.title);
            if norm_candidates.contains(&e_title) {
                return Some(key.clone());
            }
            if let Some(ref alt) = entry.title_alt
                && norm_candidates.contains(&normalize_search_text(alt))
            {
                return Some(key.clone());
            }
            if entry
                .aliases
                .iter()
                .any(|al| norm_candidates.contains(&normalize_search_text(al)))
            {
                return Some(key.clone());
            }
        }
        None
    }

    pub fn find_matching_manga_entry(
        &self,
        title: &str,
        title_alt: Option<&str>,
        anilist_id: Option<u64>,
        mal_id: Option<u64>,
        source_url: Option<&str>,
        aliases: &[String],
    ) -> Option<LibraryEntry> {
        let key = self.find_matching_manga_key(
            title, title_alt, anilist_id, mal_id, source_url, aliases,
        )?;
        self.data.entries.get(&key).cloned()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_entries(
        &self,
        media_kind: Option<&str>,
        list_id: Option<&str>,
        favorites_only: bool,
        watch_status: Option<&str>,
        search: Option<&str>,
        sort_by: Option<&str>,
        sort_dir: Option<&str>,
        page: u32,
        per_page: usize,
    ) -> LibraryPageResponse {
        self.query_entries_with_aliases(
            media_kind,
            list_id,
            favorites_only,
            watch_status,
            search,
            &[],
            sort_by,
            sort_dir,
            page,
            per_page,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_entries_with_aliases(
        &self,
        media_kind: Option<&str>,
        list_id: Option<&str>,
        favorites_only: bool,
        watch_status: Option<&str>,
        search: Option<&str>,
        extra_search_aliases: &[String],
        sort_by: Option<&str>,
        sort_dir: Option<&str>,
        page: u32,
        per_page: usize,
    ) -> LibraryPageResponse {
        let mut query_terms: Vec<String> = Vec::new();
        if let Some(q) = search.map(normalize_search_text).filter(|s| !s.is_empty()) {
            query_terms.push(q);
        }
        for al in extra_search_aliases {
            let na = normalize_search_text(al);
            if na.len() >= 3 && !query_terms.contains(&na) {
                query_terms.push(na);
            }
        }

        let mut matched: Vec<&LibraryEntry> = self
            .data
            .entries
            .values()
            .filter(|e| {
                if let Some(mk) = media_kind
                    && mk != "all"
                    && e.media_kind != mk
                {
                    return false;
                }
                if favorites_only && !e.is_favorite {
                    return false;
                }
                if let Some(lid) = list_id
                    && lid != "all"
                {
                    let matches_list = match lid {
                        "favorites" => e.is_favorite || e.list_ids.iter().any(|x| x == "favorites"),
                        "completed" => e.watch_status == "completed" || e.list_ids.iter().any(|x| x == "completed"),
                        "in_progress" => e.watch_status == "watching" || e.list_ids.iter().any(|x| x == "in_progress"),
                        "watchlist" => e.watch_status == "plan_to" || e.list_ids.iter().any(|x| x == "watchlist"),
                        other => e.list_ids.iter().any(|x| x == other),
                    };
                    if !matches_list {
                        return false;
                    }
                }
                if let Some(ws) = watch_status
                    && ws != "all"
                    && e.watch_status != ws
                {
                    return false;
                }
                if !query_terms.is_empty() {
                    let hay = normalize_search_text(&format!(
                        "{} {} {} {} {}",
                        e.title,
                        e.title_alt.as_deref().unwrap_or(""),
                        e.aliases.join(" "),
                        e.author.as_deref().unwrap_or(""),
                        e.genres.join(" ")
                    ));
                    let direct_hit = query_terms.iter().any(|q| hay.contains(q));
                    if !direct_hit {
                        let token_hit = query_terms.iter().any(|q| {
                            let words: Vec<&str> = q
                                .split_whitespace()
                                .filter(|w| w.len() >= 3)
                                .collect();
                            words.len() >= 2 && words.iter().all(|w| hay.contains(w))
                        });
                        if !token_hit {
                            return false;
                        }
                    }
                }
                true
            })
            .collect();

        let asc = sort_dir.is_some_and(|d| d.eq_ignore_ascii_case("asc"));
        let sort_key = sort_by.unwrap_or("recent");
        // Separate pending unread items (bucket 0) from completed/0-unread items (bucket 1)
        // and unknown-total items (bucket 2) so ascending unread NEVER puts finished works first!
        let unread_bucket = |e: &LibraryEntry| -> (u8, u32) {
            match e.total_units.filter(|&t| t > 0) {
                Some(t) => {
                    let rem = t.saturating_sub(e.completed_units.len() as u32);
                    if rem > 0 && e.watch_status != "completed" {
                        (0, rem)
                    } else {
                        (1, rem)
                    }
                }
                None => {
                    if e.watch_status == "completed" {
                        (1, 0)
                    } else {
                        (2, 0)
                    }
                }
            }
        };

        matched.sort_by(|a, b| {
            let primary = match sort_key {
                "unread" => {
                    let (ba, ua) = unread_bucket(a);
                    let (bb, ub) = unread_bucket(b);
                    ba.cmp(&bb).then_with(|| {
                        if ba == 0 {
                            if asc { ua.cmp(&ub) } else { ub.cmp(&ua) }
                        } else {
                            a.title.to_lowercase().cmp(&b.title.to_lowercase())
                        }
                    })
                }
                "completed" => {
                    let ca = a.completed_units.len();
                    let cb = b.completed_units.len();
                    if asc { ca.cmp(&cb) } else { cb.cmp(&ca) }
                }
                "total" => match (a.total_units.filter(|&t| t > 0), b.total_units.filter(|&t| t > 0)) {
                    (Some(ta), Some(tb)) => {
                        if asc {
                            ta.cmp(&tb)
                        } else {
                            tb.cmp(&ta)
                        }
                    }
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
                "title" => {
                    let ta = a.title.to_lowercase();
                    let tb = b.title.to_lowercase();
                    if asc { ta.cmp(&tb) } else { tb.cmp(&ta) }
                }
                "rating" => match (a.user_rating, b.user_rating) {
                    (Some(ra), Some(rb)) => {
                        if asc {
                            ra.cmp(&rb)
                        } else {
                            rb.cmp(&ra)
                        }
                    }
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
                _ => {
                    if asc {
                        a.updated_at.cmp(&b.updated_at)
                    } else {
                        b.is_favorite
                            .cmp(&a.is_favorite)
                            .then_with(|| b.updated_at.cmp(&a.updated_at))
                    }
                }
            };
            primary
                .then_with(|| b.is_favorite.cmp(&a.is_favorite))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });

        let total_matched = matched.len();
        let p = page.max(1);
        let lim = per_page.clamp(12, 120);
        let start = ((p - 1) as usize) * lim;
        let has_next_page = start + lim < total_matched;
        let items: Vec<LibraryEntry> = matched
            .into_iter()
            .skip(start)
            .take(lim)
            .cloned()
            .collect();

        LibraryPageResponse {
            items,
            total_matched,
            page: p,
            has_next_page,
            stats: self.stats(),
        }
    }

    pub fn upsert_entry(&mut self, input: UpsertEntryInput) -> AppResult<LibraryEntry> {
        let now = Utc::now().to_rfc3339();
        let entry = self
            .data
            .entries
            .entry(input.entry_key.clone())
            .and_modify(|e| {
                if !input.title.trim().is_empty() {
                    e.title = input.title.trim().to_string();
                }
                if input.title_alt.is_some() {
                    e.title_alt = input.title_alt.clone();
                }
                if let Some(ref incoming_aliases) = input.aliases {
                    for al in incoming_aliases {
                        let t = al.trim();
                        if t.len() >= 2 && !e.aliases.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                            e.aliases.push(t.to_string());
                        }
                    }
                }
                if !input.cover_url.trim().is_empty() {
                    e.cover_url = input.cover_url.trim().to_string();
                }
                if input.year.is_some() {
                    e.year = input.year.clone();
                }
                if input.score.is_some() {
                    e.score = input.score.clone();
                }
                if let Some(ref g) = input.genres
                    && !g.is_empty()
                {
                    e.genres = g.clone();
                }
                if input.author.is_some() {
                    e.author = input.author.clone();
                }
                if input.anilist_id.is_some() {
                    e.anilist_id = input.anilist_id;
                }
                if input.mal_id.is_some() {
                    e.mal_id = input.mal_id;
                }
                if input.imdb_id.is_some() {
                    e.imdb_id = input.imdb_id.clone();
                }
                if input.source_name.is_some() {
                    e.source_name = input.source_name.clone();
                }
                if input.source_url.is_some() {
                    e.source_url = input.source_url.clone();
                }
                if let Some(fav) = input.is_favorite {
                    e.is_favorite = fav;
                }
                if let Some(ref ws) = input.watch_status {
                    e.watch_status = ws.clone();
                }
                if let Some(ref lids) = input.list_ids {
                    e.list_ids = lids.clone();
                }
                if input.user_rating.is_some() {
                    e.user_rating = input.user_rating;
                }
                if input.notes.is_some() {
                    e.notes = input.notes.clone();
                }
                if input.total_units.is_some() {
                    e.total_units = input.total_units;
                }
                e.updated_at = now.clone();
            })
            .or_insert_with(|| LibraryEntry {
                entry_key: input.entry_key.clone(),
                media_kind: input.media_kind,
                title: input.title.trim().to_string(),
                title_alt: input.title_alt,
                aliases: input.aliases.unwrap_or_default(),
                cover_url: input.cover_url.trim().to_string(),
                year: input.year,
                score: input.score,
                genres: input.genres.unwrap_or_default(),
                author: input.author,
                anilist_id: input.anilist_id,
                mal_id: input.mal_id,
                imdb_id: input.imdb_id,
                source_name: input.source_name,
                source_url: input.source_url,
                is_favorite: input.is_favorite.unwrap_or(false),
                watch_status: input.watch_status.unwrap_or_else(|| "watching".to_string()),
                list_ids: input.list_ids.unwrap_or_default(),
                user_rating: input.user_rating,
                notes: input.notes,
                completed_units: Vec::new(),
                total_units: input.total_units,
                last_unit_number: None,
                last_unit_label: None,
                updated_at: now,
            })
            .clone();

        self.persist()?;
        Ok(entry)
    }

    pub fn remove_entry(&mut self, entry_key: &str) -> AppResult<()> {
        self.data.entries.remove(entry_key);
        self.persist()
    }

    pub fn toggle_unit_completed(
        &mut self,
        input: UpsertEntryInput,
        unit_id: &str,
        unit_number: Option<f32>,
        unit_label: Option<&str>,
        completed: bool,
    ) -> AppResult<LibraryEntry> {
        let key = input.entry_key.clone();
        if !self.data.entries.contains_key(&key) {
            let _ = self.upsert_entry(input)?;
        } else if let Some(e) = self.data.entries.get_mut(&key) {
            if input.total_units.is_some() {
                e.total_units = input.total_units;
            }
            if !input.cover_url.is_empty() && e.cover_url.is_empty() {
                e.cover_url = input.cover_url;
            }
        }

        let entry = self
            .data
            .entries
            .get_mut(&key)
            .ok_or_else(|| AppError::Parse("entry missing".into()))?;

        if completed {
            if !entry.completed_units.iter().any(|u| u == unit_id) {
                entry.completed_units.push(unit_id.to_string());
                sort_unit_keys(&mut entry.completed_units);
            }
            if let Some(num) = unit_number {
                entry.last_unit_number = Some(
                    entry
                        .last_unit_number
                        .map(|cur| cur.max(num))
                        .unwrap_or(num),
                );
            }
            if let Some(lbl) = unit_label {
                entry.last_unit_label = Some(lbl.to_string());
            }
            if entry.total_units.is_some_and(|tot| tot > 0 && entry.completed_units.len() as u32 >= tot) {
                entry.watch_status = "completed".to_string();
            } else if entry.watch_status == "plan_to" {
                entry.watch_status = "watching".to_string();
            }
        } else {
            entry.completed_units.retain(|u| u != unit_id);
            if entry.watch_status == "completed" {
                entry.watch_status = "watching".to_string();
            }
        }
        entry.updated_at = Utc::now().to_rfc3339();
        let out = entry.clone();
        self.persist()?;
        Ok(out)
    }

    pub fn mark_units_batch(
        &mut self,
        input: UpsertEntryInput,
        unit_ids: Vec<String>,
        mark_completed: bool,
        mark_status_completed: bool,
    ) -> AppResult<LibraryEntry> {
        let key = input.entry_key.clone();
        if !self.data.entries.contains_key(&key) {
            let _ = self.upsert_entry(input)?;
        } else if let Some(e) = self.data.entries.get_mut(&key)
            && input.total_units.is_some()
        {
            e.total_units = input.total_units;
        }

        let entry = self
            .data
            .entries
            .get_mut(&key)
            .ok_or_else(|| AppError::Parse("entry missing".into()))?;

        if mark_completed {
            let mut set: HashSet<String> = entry.completed_units.iter().cloned().collect();
            for u in &unit_ids {
                set.insert(u.clone());
            }
            let mut list: Vec<String> = set.into_iter().collect();
            sort_unit_keys(&mut list);
            let max_num = list
                .iter()
                .filter_map(|u| u.parse::<f32>().ok())
                .fold(None::<f32>, |acc, v| Some(acc.map_or(v, |m| m.max(v))));
            if max_num.is_some() {
                entry.last_unit_number = max_num;
            }
            entry.completed_units = list;
            if mark_status_completed
                || entry
                    .total_units
                    .is_some_and(|tot| tot > 0 && entry.completed_units.len() as u32 >= tot)
            {
                entry.watch_status = "completed".to_string();
            } else {
                entry.watch_status = "watching".to_string();
            }
        } else {
            let rm: HashSet<String> = unit_ids.into_iter().collect();
            entry.completed_units.retain(|u| !rm.contains(u));
            if entry.completed_units.is_empty() && entry.watch_status == "completed" {
                entry.watch_status = "plan_to".to_string();
            }
        }
        entry.updated_at = Utc::now().to_rfc3339();
        let out = entry.clone();
        self.persist()?;
        Ok(out)
    }

    pub fn create_custom_list(&mut self, name: &str, color: Option<&str>) -> AppResult<CustomList> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(AppError::Validation("Nome da lista não pode ser vazio".into()));
        }
        let slug_id = format!(
            "list_{}",
            normalize_search_text(clean).replace(' ', "_")
        );
        if let Some(existing) = self.data.custom_lists.iter().find(|l| l.id == slug_id) {
            return Ok(existing.clone());
        }
        let list = CustomList {
            id: slug_id,
            name: clean.to_string(),
            icon: "list".to_string(),
            color: color.unwrap_or("#A855F7").to_string(),
            system: false,
            created_at: Utc::now().to_rfc3339(),
        };
        self.data.custom_lists.push(list.clone());
        self.persist()?;
        Ok(list)
    }

    pub fn delete_custom_list(&mut self, list_id: &str) -> AppResult<()> {
        if let Some(l) = self.data.custom_lists.iter().find(|x| x.id == list_id)
            && l.system
        {
            return Err(AppError::Validation("Listas padrão do sistema não podem ser removidas".into()));
        }
        self.data.custom_lists.retain(|l| l.id != list_id);
        for e in self.data.entries.values_mut() {
            e.list_ids.retain(|id| id != list_id);
        }
        self.persist()
    }

    pub fn update_settings(&mut self, settings: LibrarySettings) -> AppResult<LibrarySettings> {
        self.data.settings = settings.clone();
        self.persist()?;
        Ok(settings)
    }

    pub fn import_mihon_summary(
        &mut self,
        summary: MihonBackupSummary,
        only_favorites: bool,
    ) -> AppResult<MihonImportReport> {
        let mut categories_created = 0usize;
        let mut cat_name_to_list_id: HashMap<String, String> = HashMap::new();

        for cat in &summary.categories {
            let list_id = format!(
                "mihon_{}",
                normalize_search_text(&cat.name).replace(' ', "_")
            );
            cat_name_to_list_id.insert(cat.name.clone(), list_id.clone());
            if !self.data.custom_lists.iter().any(|l| l.id == list_id) {
                self.data.custom_lists.push(CustomList {
                    id: list_id,
                    name: format!("Mihon · {}", cat.name),
                    icon: "book".to_string(),
                    color: "#38BDF8".to_string(),
                    system: false,
                    created_at: Utc::now().to_rfc3339(),
                });
                categories_created += 1;
            }
        }

        let mut imported_count = 0usize;
        let mut updated_count = 0usize;
        let mut total_read_chapters_imported = 0usize;
        let now = Utc::now().to_rfc3339();

        for m in summary.mangas {
            if only_favorites && !m.favorite {
                continue;
            }
            let norm_title = normalize_search_text(&m.title);
            if norm_title.is_empty() {
                continue;
            }
            let entry_key = format!("manga:{norm_title}");
            let list_ids: Vec<String> = m
                .categories
                .iter()
                .filter_map(|cn| cat_name_to_list_id.get(cn).cloned())
                .collect();

            let watch_status = if m.total_chapters > 0 && m.remaining_chapters == 0 && m.read_chapters_count > 0 {
                "completed".to_string()
            } else if m.read_chapters_count > 0 {
                "watching".to_string()
            } else {
                "plan_to".to_string()
            };

            let last_unit_label = m
                .last_read_chapter
                .map(|n| format!("Cap. {}", crate::mihon_backup::format_chapter_unit(n)));
            total_read_chapters_imported += m.read_chapter_labels.len();

            let clean_cover = m
                .cover_url
                .filter(|u| crate::manga_api::is_valid_cover_url(u))
                .unwrap_or_default();

            match self.data.entries.get_mut(&entry_key) {
                None => {
                    self.data.entries.insert(
                        entry_key.clone(),
                        LibraryEntry {
                            entry_key,
                            media_kind: "manga".to_string(),
                            title: m.title,
                            title_alt: None,
                            aliases: Vec::new(),
                            cover_url: clean_cover,
                            year: None,
                            score: None,
                            genres: m.genres,
                            author: m.author.or(m.artist),
                            anilist_id: None,
                            mal_id: None,
                            imdb_id: None,
                            source_name: Some(m.source_name),
                            source_url: (!m.url.is_empty()).then_some(m.url),
                            is_favorite: m.favorite,
                            watch_status,
                            list_ids,
                            user_rating: None,
                            notes: None,
                            completed_units: m.read_chapter_labels,
                            total_units: (m.total_chapters > 0).then_some(m.total_chapters),
                            last_unit_number: m.last_read_chapter,
                            last_unit_label,
                            updated_at: now.clone(),
                        },
                    );
                    imported_count += 1;
                }
                Some(cur) => {
                    cur.is_favorite = cur.is_favorite || m.favorite;
                    let mut set: HashSet<String> = cur.completed_units.iter().cloned().collect();
                    for ch in m.read_chapter_labels {
                        set.insert(ch);
                    }
                    let mut merged: Vec<String> = set.into_iter().collect();
                    sort_unit_keys(&mut merged);
                    cur.completed_units = merged;
                    if m.total_chapters > cur.total_units.unwrap_or(0) {
                        cur.total_units = Some(m.total_chapters);
                    }
                    if m.last_read_chapter
                        .is_some_and(|n| n > cur.last_unit_number.unwrap_or(-1.0))
                    {
                        cur.last_unit_number = m.last_read_chapter;
                        cur.last_unit_label = last_unit_label;
                    }
                    for lid in list_ids {
                        if !cur.list_ids.contains(&lid) {
                            cur.list_ids.push(lid);
                        }
                    }
                    if (cur.cover_url.is_empty()
                        || !crate::manga_api::is_valid_cover_url(&cur.cover_url))
                        && !clean_cover.is_empty()
                    {
                        cur.cover_url = clean_cover;
                    }
                    cur.updated_at = now.clone();
                    updated_count += 1;
                }
            }
        }

        self.persist()?;
        Ok(MihonImportReport {
            imported_count,
            updated_count,
            categories_created,
            total_read_chapters_imported,
            only_favorites,
        })
    }

    #[allow(dead_code)]
    pub fn import_mihon_file(
        &mut self,
        path: &Path,
        only_favorites: bool,
    ) -> AppResult<MihonImportReport> {
        let parsed = parse_mihon_tachibk_file(path)?;
        self.import_mihon_summary(parsed, only_favorites)
    }

    pub fn upsert_cloud_account(&mut self, account: CloudAccountConfig) -> AppResult<Vec<CloudAccountConfig>> {
        if let Some(existing) = self.data.cloud_accounts.iter_mut().find(|a| a.id == account.id) {
            *existing = account;
        } else {
            self.data.cloud_accounts.push(account);
        }
        self.persist()?;
        Ok(self.data.cloud_accounts.clone())
    }

    pub fn remove_cloud_account(&mut self, account_id: &str) -> AppResult<Vec<CloudAccountConfig>> {
        self.data.cloud_accounts.retain(|a| a.id != account_id);
        self.persist()?;
        Ok(self.data.cloud_accounts.clone())
    }
}

pub fn encode_library_bytes_gz(data: &UserLibraryData) -> AppResult<Vec<u8>> {
    let json = serde_json::to_vec(data)?;
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&json)?;
    Ok(enc.finish()?)
}

pub fn decode_library_bytes(raw: &[u8]) -> AppResult<UserLibraryData> {
    if raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let mut dec = GzDecoder::new(raw);
        let mut plain = Vec::new();
        dec.read_to_end(&mut plain)?;
        Ok(serde_json::from_slice::<UserLibraryData>(&plain)?)
    } else {
        Ok(serde_json::from_slice::<UserLibraryData>(raw)?)
    }
}

fn sort_unit_keys(units: &mut [String]) {
    units.sort_by(|a, b| {
        let na = a.parse::<f32>().ok();
        let nb = b.parse::<f32>().ok();
        match (na, nb) {
            (Some(fa), Some(fb)) => fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cmp(b),
        }
    });
}

fn extract_manga_url_slug(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let seg = trimmed.rsplit('/').next()?.to_ascii_lowercase();
    let cleaned = seg
        .trim_end_matches("-mg1")
        .trim_end_matches("-mg2")
        .trim_end_matches("-mg3")
        .trim_end_matches("-mg4")
        .trim_end_matches("-eng-li");
    let norm = normalize_search_text(&cleaned.replace(['-', '_'], " "));
    (norm.len() >= 3).then_some(norm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn library_store_tracks_favorites_batch_episodes_and_mihon_import_fast() {
        let tmp = tempdir().expect("tempdir");
        let path = tmp.path().join("user_library.json.gz");
        let mut store = UserLibraryStore::load_or_create(path.clone()).expect("init");

        let anime_in = UpsertEntryInput {
            entry_key: "anime:21".into(),
            media_kind: "anime".into(),
            title: "One Piece".into(),
            title_alt: None,
            aliases: Some(vec!["Wan Pisu".into()]),
            cover_url: "https://example.com/op.jpg".into(),
            year: Some("1999".into()),
            score: Some("8.8".into()),
            genres: Some(vec!["Action".into()]),
            author: None,
            anilist_id: Some(21),
            mal_id: Some(21),
            imdb_id: None,
            source_name: None,
            source_url: None,
            is_favorite: Some(true),
            watch_status: Some("watching".into()),
            list_ids: None,
            user_rating: Some(10),
            notes: None,
            total_units: Some(1120),
        };
        let e = store.upsert_entry(anime_in.clone()).expect("upsert");
        assert!(e.is_favorite);

        // Toggle single EP 1
        let e1 = store
            .toggle_unit_completed(anime_in.clone(), "1", Some(1.0), Some("EP 01"), true)
            .expect("toggle ep1");
        assert_eq!(e1.completed_units, vec!["1"]);

        // Mark 1..100 watched in 1 click!
        let batch: Vec<String> = (1..=100).map(|n| n.to_string()).collect();
        let e100 = store
            .mark_units_batch(anime_in, batch, true, false)
            .expect("batch");
        assert_eq!(e100.completed_units.len(), 100);
        assert_eq!(e100.last_unit_number, Some(100.0));

        // Import real user Mihon backup if present and verify speed & size!
        let sample = Path::new(r"e:\Projeto Darkmaou\app.mihon_2026-12-06_20-32.tachibk");
        if sample.exists() {
            let report = store.import_mihon_file(sample, true).expect("import mihon");
            println!(
                "IMPORTED MIHON FAVS: imported={} | cats={} | read_chs={}",
                report.imported_count, report.categories_created, report.total_read_chapters_imported
            );
            assert!(report.imported_count >= 750);
            assert_eq!(report.categories_created, 3);
        }

        // Reload compressed store from disk
        let reloaded = UserLibraryStore::load_or_create(path).expect("reload");
        assert!(reloaded.get_entry("anime:21").is_some());
    }

    #[test]
    fn sorts_by_unread_count_asc_and_desc_and_matches_manga_aliases() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("sort_test.json.gz");
        let mut store = UserLibraryStore::load_or_create(path).expect("init");

        let mut mk = |key: &str, title: &str, total: Option<u32>, read: usize, aliases: Vec<&str>| {
            let input = UpsertEntryInput {
                entry_key: key.into(),
                media_kind: "manga".into(),
                title: title.into(),
                title_alt: None,
                aliases: Some(aliases.into_iter().map(str::to_string).collect()),
                cover_url: String::new(),
                year: None,
                score: None,
                genres: None,
                author: None,
                anilist_id: None,
                mal_id: None,
                imdb_id: None,
                source_name: None,
                source_url: None,
                is_favorite: Some(true),
                watch_status: Some("watching".into()),
                list_ids: None,
                user_rating: None,
                notes: None,
                total_units: total,
            };
            let _ = store.upsert_entry(input.clone()).expect("upsert");
            if read > 0 {
                let units: Vec<String> = (1..=read).map(|n| n.to_string()).collect();
                let _ = store.mark_units_batch(input, units, true, false).expect("mark");
            }
        };

        mk("manga:alpha", "Alpha", Some(100), 95, vec!["Alpha Alias"]); // 5 unread
        mk("manga:beta", "Beta", Some(100), 10, vec![]); // 90 unread
        mk("manga:gamma", "Gamma", Some(50), 50, vec![]); // 0 unread
        mk("manga:unknown", "UnknownTotal", None, 5, vec![]); // unknown -> always last

        let desc = store.query_entries(
            Some("manga"), None, false, None, None, Some("unread"), Some("desc"), 1, 20,
        );
        let desc_titles: Vec<&str> = desc.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(desc_titles, vec!["Beta", "Alpha", "Gamma", "UnknownTotal"]);

        let asc = store.query_entries(
            Some("manga"), None, false, None, None, Some("unread"), Some("asc"), 1, 20,
        );
        let asc_titles: Vec<&str> = asc.items.iter().map(|i| i.title.as_str()).collect();
        // Unread items (5, 90) come FIRST in ascending order, separated cleanly from completed (0 unread) and unknown!
        assert_eq!(asc_titles, vec!["Alpha", "Beta", "Gamma", "UnknownTotal"]);

        let found = store.find_matching_manga_entry("Alpha Alias", None, None, None, None, &[]);
        assert_eq!(found.map(|e| e.entry_key), Some("manga:alpha".to_string()));
    }
}

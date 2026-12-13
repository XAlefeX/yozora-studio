use chrono::Utc;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::models::{
    AnimeDetail, AnimeSummary, AutoSyncRule, CachedAnimeFolderMeta, CatalogStats, EpisodeUpdate,
    NewReleasesReport, PersistedCatalog, SeriesAutoSyncRule,
};

pub struct CatalogStore {
    path: PathBuf,
    data: PersistedCatalog,
}

impl CatalogStore {
    pub fn load_or_create(path: PathBuf) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = if path.exists() {
            let raw = fs::read_to_string(&path)?;
            serde_json::from_str::<PersistedCatalog>(&raw).unwrap_or_default()
        } else {
            PersistedCatalog::default()
        };
        Ok(Self { path, data })
    }

    pub fn persist(&self) -> AppResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = tmp_file_path(&self.path);
        let serialized = serde_json::to_vec(&self.data)?;
        fs::write(&tmp_path, serialized)?;
        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }

    pub fn upsert_summaries(&mut self, items: &[AnimeSummary], preserve_existing_rich: bool) {
        for incoming in items {
            if incoming.slug.is_empty() {
                continue;
            }
            if let Some(existing) = self.data.summaries.get_mut(&incoming.slug) {
                if !incoming.title.is_empty()
                    && (!preserve_existing_rich || existing.title.is_empty())
                {
                    existing.title = incoming.title.clone();
                }
                if !incoming.cover_url.is_empty()
                    && (!preserve_existing_rich || existing.cover_url.is_empty())
                {
                    existing.cover_url = incoming.cover_url.clone();
                }
                if incoming.score.is_some() {
                    existing.score = incoming.score.clone();
                }
                if incoming.episode_badge.is_some() {
                    existing.episode_badge = incoming.episode_badge.clone();
                }
                if incoming.format.is_some() {
                    existing.format = incoming.format.clone();
                }
                if incoming.status.is_some() {
                    existing.status = incoming.status.clone();
                }
                if incoming.mal_id.is_some() {
                    existing.mal_id = incoming.mal_id;
                }
                if !incoming.alt_titles.is_empty() {
                    existing.alt_titles = incoming.alt_titles.clone();
                }
                if incoming.last_mod.is_some() {
                    existing.last_mod = incoming.last_mod.clone();
                }
            } else {
                self.data
                    .summaries
                    .insert(incoming.slug.clone(), incoming.clone());
            }
        }
    }

    pub fn upsert_detail(&mut self, detail: &AnimeDetail) {
        let mut summary = self
            .data
            .summaries
            .get(&detail.slug)
            .cloned()
            .unwrap_or_else(|| AnimeSummary {
                slug: detail.slug.clone(),
                url: detail.url.clone(),
                title: detail.title.clone(),
                cover_url: detail.cover_url.clone(),
                score: detail.score.clone(),
                episode_badge: detail
                    .episodes
                    .last()
                    .and_then(|e| e.episode_number.map(|n| format!("EP {n}"))),
                format: detail.format.clone(),
                status: detail.status.clone(),
                is_new: false,
                mal_id: detail.mal_id,
                alt_titles: detail.alt_titles.clone(),
                last_mod: Some(detail.updated_at.clone()),
            });

        summary.title = detail.title.clone();
        if !detail.cover_url.is_empty() {
            summary.cover_url = detail.cover_url.clone();
        }
        if detail.score.is_some() {
            summary.score = detail.score.clone();
        }
        if detail.format.is_some() {
            summary.format = detail.format.clone();
        }
        if detail.status.is_some() {
            summary.status = detail.status.clone();
        }
        if detail.mal_id.is_some() {
            summary.mal_id = detail.mal_id;
        }
        if !detail.alt_titles.is_empty() {
            summary.alt_titles = detail.alt_titles.clone();
        }

        self.data.summaries.insert(detail.slug.clone(), summary);
        self.data
            .details
            .insert(detail.slug.clone(), detail.clone());
    }

    pub fn get_detail(&self, slug: &str) -> Option<AnimeDetail> {
        let mut detail = self.data.details.get(slug)?.clone();
        self.apply_saved_magnets(&mut detail);
        Some(detail)
    }

    pub fn apply_saved_magnets(&self, detail: &mut AnimeDetail) {
        for group in &mut detail.episodes {
            for link in &mut group.links {
                link.is_shortlink = crate::bypasser::is_supported_shortlink(&link.url);
                if link.is_magnet {
                    link.saved_magnet = Some(link.url.clone());
                } else {
                    let canonical = crate::bypasser::canonical_shortlink_key(&link.url);
                    link.saved_magnet = self
                        .data
                        .saved_magnets
                        .get(&link.link_id)
                        .cloned()
                        .or_else(|| self.data.resolved_shortlinks.get(&canonical).cloned())
                        .or_else(|| crate::bypasser::try_instant_extract(&link.url));
                }
            }
        }
    }

    pub fn get_resolved_shortlink(&self, canonical_key: &str) -> Option<String> {
        self.data.resolved_shortlinks.get(canonical_key).cloned()
    }

    pub fn get_saved_magnet_by_link_id(&self, link_id: &str) -> Option<String> {
        self.data.saved_magnets.get(link_id).cloned()
    }

    pub fn save_resolved_shortlink(
        &mut self,
        canonical_key: &str,
        link_id: Option<&str>,
        magnet_uri: &str,
    ) -> AppResult<()> {
        let trimmed = magnet_uri.trim();
        if !crate::bypasser::is_valid_magnet(trimmed) {
            return Err(AppError::Validation(
                "link magnet inválido: deve começar com magnet:?xt=urn:".to_string(),
            ));
        }
        self.data
            .resolved_shortlinks
            .insert(canonical_key.to_string(), trimmed.to_string());
        if let Some(lid) = link_id
            && !lid.is_empty()
        {
            self.data
                .saved_magnets
                .insert(lid.to_string(), trimmed.to_string());
        }
        self.persist()
    }

    pub fn save_magnet(&mut self, link_id: &str, magnet_uri: Option<String>) -> AppResult<()> {
        match magnet_uri {
            Some(uri) => {
                let trimmed = uri.trim();
                if !trimmed.to_lowercase().starts_with("magnet:?xt=urn:") {
                    return Err(AppError::Validation(
                        "link magnet inválido: deve começar com magnet:?xt=urn:".to_string(),
                    ));
                }
                self.data
                    .saved_magnets
                    .insert(link_id.to_string(), trimmed.to_string());
            }
            None => {
                self.data.saved_magnets.remove(link_id);
            }
        }
        self.persist()
    }

    /// Compares fresh homepage/ongoing items against the stored catalog,
    /// marking brand-new animes and updated episode badges.
    pub fn detect_new_releases(&mut self, fresh_items: &[AnimeSummary]) -> NewReleasesReport {
        let had_baseline = !self.data.summaries.is_empty();
        let mut new_animes = Vec::new();
        let mut updated_episodes = Vec::new();
        let mut seen = HashSet::new();

        for item in fresh_items {
            if !seen.insert(item.slug.clone()) {
                continue;
            }
            match self.data.summaries.get_mut(&item.slug) {
                None => {
                    let mut entry = item.clone();
                    if had_baseline {
                        entry.is_new = true;
                        new_animes.push(entry.clone());
                    }
                    self.data.summaries.insert(entry.slug.clone(), entry);
                }
                Some(existing) => {
                    let ep_changed = had_baseline
                        && item.episode_badge.is_some()
                        && existing.episode_badge.is_some()
                        && item.episode_badge != existing.episode_badge;

                    if ep_changed {
                        existing.is_new = true;
                        updated_episodes.push(EpisodeUpdate {
                            slug: existing.slug.clone(),
                            title: item.title.clone(),
                            cover_url: if item.cover_url.is_empty() {
                                existing.cover_url.clone()
                            } else {
                                item.cover_url.clone()
                            },
                            previous_badge: existing.episode_badge.clone(),
                            new_badge: item.episode_badge.clone(),
                        });
                    }
                    if !item.title.is_empty() {
                        existing.title = item.title.clone();
                    }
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
                }
            }
        }

        let now = Utc::now().to_rfc3339();
        self.data.last_check_at = Some(now.clone());

        NewReleasesReport {
            new_animes,
            updated_episodes,
            checked_at: now,
        }
    }

    pub fn mark_sync_completed(&mut self) {
        self.data.last_sync_at = Some(Utc::now().to_rfc3339());
    }

    pub fn clear_new_flag(&mut self, slug: &str) {
        if let Some(item) = self.data.summaries.get_mut(slug) {
            item.is_new = false;
        }
    }

    pub fn default_download_dir(&self) -> Option<String> {
        self.data.default_download_dir.clone()
    }

    pub fn cinema_download_dir(&self) -> Option<String> {
        self.data.cinema_download_dir.clone()
    }

    pub fn set_cinema_download_dir(&mut self, dir: String) -> AppResult<()> {
        self.data.cinema_download_dir = Some(dir);
        self.persist()
    }

    pub fn manga_download_dir(&self) -> Option<String> {
        self.data.manga_download_dir.clone()
    }

    pub fn set_manga_download_dir(&mut self, dir: String) -> AppResult<()> {
        self.data.manga_download_dir = Some(dir);
        self.persist()
    }

    pub fn app_language(&self) -> String {
        self.data
            .app_language
            .clone()
            .unwrap_or_else(|| "pt-BR".to_string())
    }

    pub fn set_app_language(&mut self, lang: String) -> AppResult<String> {
        let normalized = if lang.to_ascii_lowercase().starts_with("en") {
            "en".to_string()
        } else {
            "pt-BR".to_string()
        };
        self.data.app_language = Some(normalized.clone());
        self.persist()?;
        Ok(normalized)
    }

    pub fn get_translation(&self, key: &str) -> Option<String> {
        self.data.translations.get(key).cloned()
    }

    pub fn save_translations(&mut self, pairs: Vec<(String, String)>) {
        if pairs.is_empty() {
            return;
        }
        for (k, v) in pairs {
            self.data.translations.insert(k, v);
        }
        let _ = self.persist();
    }

    /// Esvazia o cache de traduções. Devolve quantos itens havia.
    pub fn clear_translations(&mut self) -> usize {
        let n = self.data.translations.len();
        self.data.translations.clear();
        let _ = self.persist();
        n
    }

    /// Remove as regras de auto-sync que apontam para `folder_path`.
    pub fn remove_auto_sync_rules_for_folder(&mut self, folder_path: &str) -> usize {
        let before = self.data.auto_sync_rules.len();
        self.data
            .auto_sync_rules
            .retain(|_, r| !r.folder_path.eq_ignore_ascii_case(folder_path));
        let removed = before - self.data.auto_sync_rules.len();
        if removed > 0 {
            let _ = self.persist();
        }
        removed
    }

    pub fn remove_series_auto_sync_rule(&mut self, imdb_id: &str) -> bool {
        let removed = self.data.series_auto_sync_rules.remove(imdb_id).is_some();
        if removed {
            let _ = self.persist();
        }
        removed
    }

    pub fn list_auto_sync_rules(&self) -> Vec<AutoSyncRule> {
        let mut out: Vec<AutoSyncRule> = self.data.auto_sync_rules.values().cloned().collect();
        out.sort_by(|a, b| a.anime_title.cmp(&b.anime_title));
        out
    }

    pub fn get_auto_sync_rule(&self, key: &str) -> Option<AutoSyncRule> {
        self.data.auto_sync_rules.get(key).cloned()
    }

    pub fn upsert_auto_sync_rule(&mut self, rule: AutoSyncRule) -> AppResult<()> {
        self.data.auto_sync_rules.insert(rule.key.clone(), rule);
        self.persist()
    }

    pub fn list_series_auto_sync_rules(&self) -> Vec<SeriesAutoSyncRule> {
        let mut out: Vec<SeriesAutoSyncRule> =
            self.data.series_auto_sync_rules.values().cloned().collect();
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out
    }

    pub fn get_series_auto_sync_rule(&self, imdb_id: &str) -> Option<SeriesAutoSyncRule> {
        self.data.series_auto_sync_rules.get(imdb_id).cloned()
    }

    pub fn upsert_series_auto_sync_rule(&mut self, rule: SeriesAutoSyncRule) -> AppResult<()> {
        self.data
            .series_auto_sync_rules
            .insert(rule.imdb_id.clone(), rule);
        self.persist()
    }

    pub fn get_folder_meta(&self, key: &str) -> Option<CachedAnimeFolderMeta> {
        self.data.folder_meta_cache.get(key).cloned()
    }

    pub fn remove_folder_metas(&mut self, keys: &[String]) -> AppResult<()> {
        let mut changed = false;
        for k in keys {
            if self.data.folder_meta_cache.remove(k).is_some() {
                changed = true;
            }
        }
        if changed {
            self.persist()?;
        }
        Ok(())
    }

    pub fn upsert_folder_metas(&mut self, metas: Vec<CachedAnimeFolderMeta>) -> AppResult<()> {
        if metas.is_empty() {
            return Ok(());
        }
        for meta in metas {
            // Also backfill any existing AutoSyncRule that lacked cover_url / IDs!
            if let Some(rule) = self.data.auto_sync_rules.get_mut(&meta.key) {
                if rule.cover_url.is_none() && meta.cover_url.is_some() {
                    rule.cover_url = meta.cover_url.clone();
                }
                if rule.anilist_id.is_none() && meta.anilist_id.is_some() {
                    rule.anilist_id = meta.anilist_id;
                }
                if rule.mal_id.is_none() && meta.mal_id.is_some() {
                    rule.mal_id = meta.mal_id;
                }
            }
            self.data.folder_meta_cache.insert(meta.key.clone(), meta);
        }
        self.persist()
    }

    pub fn set_default_download_dir(&mut self, dir: String) -> AppResult<()> {
        self.data.default_download_dir = Some(dir);
        self.persist()
    }

    pub fn stats(&self) -> CatalogStats {
        let total_magnets = self
            .data
            .saved_magnets
            .values()
            .chain(self.data.resolved_shortlinks.values())
            .collect::<HashSet<_>>()
            .len();

        CatalogStats {
            total_indexed: self.data.summaries.len(),
            detailed_count: self.data.details.len(),
            saved_magnets_count: total_magnets,
            new_releases_count: self.data.summaries.values().filter(|a| a.is_new).count(),
            last_sync_at: self.data.last_sync_at.clone(),
            last_check_at: self.data.last_check_at.clone(),
        }
    }

    pub fn list_catalog(
        &self,
        filter: Option<&str>,
        only_new: bool,
        offset: usize,
        limit: usize,
    ) -> Vec<AnimeSummary> {
        let norm_filter = filter.map(normalize_search_text).unwrap_or_default();
        let mut items: Vec<&AnimeSummary> = self
            .data
            .summaries
            .values()
            .filter(|a| !only_new || a.is_new)
            .filter(|a| {
                if norm_filter.is_empty() {
                    return true;
                }
                score_anime_match(a, std::slice::from_ref(&norm_filter), &[]) > 0
            })
            .collect();

        items.sort_by(|a, b| {
            b.is_new
                .cmp(&a.is_new)
                .then_with(|| b.last_mod.cmp(&a.last_mod))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });

        items
            .into_iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn search_local(
        &self,
        terms: &[String],
        mal_ids: &[u64],
        limit: usize,
    ) -> Vec<AnimeSummary> {
        let norm_terms: Vec<String> = terms
            .iter()
            .map(|t| normalize_search_text(t))
            .filter(|t| !t.is_empty())
            .collect();
        if norm_terms.is_empty() && mal_ids.is_empty() {
            return Vec::new();
        }

        let mut scored: Vec<(i32, &AnimeSummary)> = self
            .data
            .summaries
            .values()
            .filter_map(|anime| {
                let s = score_anime_match(anime, &norm_terms, mal_ids);
                (s > 0).then_some((s, anime))
            })
            .collect();

        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.score.cmp(&a.1.score))
                .then_with(|| a.1.title.cmp(&b.1.title))
        });

        scored
            .into_iter()
            .take(limit)
            .map(|(_, a)| a.clone())
            .collect()
    }
}

pub fn score_anime_match(anime: &AnimeSummary, norm_terms: &[String], mal_ids: &[u64]) -> i32 {
    let mut best = 0i32;

    if let Some(id) = anime.mal_id
        && mal_ids.contains(&id)
    {
        best += 1000;
    }

    let mut haystacks = Vec::with_capacity(anime.alt_titles.len() + 2);
    haystacks.push(normalize_search_text(&anime.title));
    haystacks.push(normalize_search_text(&anime.slug.replace('-', " ")));
    for alt in &anime.alt_titles {
        haystacks.push(normalize_search_text(alt));
    }

    for (term_idx, term) in norm_terms.iter().enumerate() {
        let weight_bonus = if term_idx == 0 { 40 } else { 0 };
        let tokens: Vec<&str> = term.split_whitespace().collect();

        for hay in &haystacks {
            if hay.is_empty() {
                continue;
            }
            if hay == term {
                best = best.max(600 + weight_bonus);
            } else if hay.starts_with(term.as_str()) {
                best = best.max(420 + weight_bonus);
            } else if hay.contains(term.as_str()) {
                best = best.max(300 + weight_bonus);
            } else if tokens.len() >= 2 {
                let matched = tokens
                    .iter()
                    .filter(|tok| tok.len() >= 2 && hay.contains(**tok))
                    .count();
                if matched == tokens.len() {
                    best = best.max(240 + weight_bonus);
                } else if matched >= 2 {
                    best = best.max((matched as i32) * 55);
                }
            }
        }
    }

    best
}

fn tmp_file_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample_summary(
        slug: &str,
        title: &str,
        ep: Option<&str>,
        mal_id: Option<u64>,
    ) -> AnimeSummary {
        AnimeSummary {
            slug: slug.into(),
            url: format!("https://darkmahou.io/{slug}/"),
            title: title.into(),
            cover_url: "https://darkmahou.io/poster.webp".into(),
            score: Some("8.50".into()),
            episode_badge: ep.map(str::to_string),
            format: Some("TV".into()),
            status: Some("Em lançamento".into()),
            is_new: false,
            mal_id,
            alt_titles: vec!["Red River".into(), "天は赤い河のほとり".into()],
            last_mod: None,
        }
    }

    #[test]
    fn store_should_detect_new_animes_and_episode_updates() {
        let dir = tempdir().expect("tempdir");
        let mut store =
            CatalogStore::load_or_create(dir.path().join("catalog.json")).expect("init");

        let baseline = vec![sample_summary(
            "sora",
            "Sora wa Akai Kawa",
            Some("EP 21"),
            Some(63489),
        )];
        let r1 = store.detect_new_releases(&baseline);
        assert!(r1.new_animes.is_empty());

        let next = vec![
            sample_summary("sora", "Sora wa Akai Kawa", Some("EP 22"), Some(63489)),
            sample_summary(
                "frieren-s2",
                "Sousou no Frieren 2",
                Some("EP 01"),
                Some(59978),
            ),
        ];
        let r2 = store.detect_new_releases(&next);
        assert_eq!(r2.new_animes.len(), 1);
        assert_eq!(r2.new_animes[0].slug, "frieren-s2");
        assert_eq!(r2.updated_episodes.len(), 1);
        assert_eq!(
            r2.updated_episodes[0].previous_badge.as_deref(),
            Some("EP 21")
        );
        assert_eq!(r2.updated_episodes[0].new_badge.as_deref(), Some("EP 22"));
    }

    #[test]
    fn store_should_match_bilingual_and_mal_id_and_persist_magnets() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("catalog.json");
        let mut store = CatalogStore::load_or_create(path.clone()).expect("init");

        store.upsert_summaries(
            &[sample_summary(
                "sora",
                "Sora wa Akai Kawa no Hotori",
                Some("EP 22"),
                Some(63489),
            )],
            false,
        );
        let found_en = store.search_local(&["Red River".into()], &[], 10);
        assert_eq!(found_en.len(), 1);
        assert_eq!(found_en[0].slug, "sora");

        let found_mal = store.search_local(&["unmatched".into()], &[63489], 10);
        assert_eq!(found_mal.len(), 1);

        assert!(
            store
                .save_magnet("sora::0::1080p", Some("not-a-magnet".into()))
                .is_err()
        );
        store
            .save_magnet(
                "sora::0::1080p",
                Some("magnet:?xt=urn:btih:abcdef123456".into()),
            )
            .expect("valid magnet should persist");

        let reloaded = CatalogStore::load_or_create(path).expect("reload");
        assert_eq!(reloaded.stats().saved_magnets_count, 1);
    }
}

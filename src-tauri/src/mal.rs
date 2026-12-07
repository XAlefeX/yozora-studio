use reqwest::Client;
use serde::Deserialize;
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

use crate::models::MalCandidate;

pub fn normalize_search_text(input: &str) -> String {
    input
        .nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .map(|c| {
            if c.is_alphanumeric() || ('\u{3040}'..='\u{9FFF}').contains(&c) {
                c.to_lowercase().to_string()
            } else {
                " ".to_string()
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Deserialize)]
struct AniListResponse {
    data: Option<AniListData>,
}

#[derive(Debug, Deserialize)]
struct AniListData {
    #[serde(rename = "Page")]
    page: Option<AniListPage>,
}

#[derive(Debug, Deserialize)]
struct AniListPage {
    media: Vec<AniListMedia>,
}

#[derive(Debug, Deserialize)]
struct AniListMedia {
    #[serde(rename = "idMal")]
    id_mal: Option<u64>,
    title: AniListTitle,
    #[serde(default)]
    synonyms: Vec<String>,
    #[serde(rename = "coverImage")]
    cover_image: Option<AniListCover>,
}

#[derive(Debug, Deserialize)]
struct AniListTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AniListCover {
    large: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MalPrefixResponse {
    #[serde(default)]
    categories: Vec<MalPrefixCategory>,
}

#[derive(Debug, Deserialize)]
struct MalPrefixCategory {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    items: Vec<MalPrefixItem>,
}

#[derive(Debug, Deserialize)]
struct MalPrefixItem {
    id: u64,
    name: String,
    url: String,
    image_url: Option<String>,
}

async fn query_anilist(client: &Client, query: &str) -> Vec<MalCandidate> {
    const GQL: &str = r#"query ($search: String) {
        Page(perPage: 6) {
            media(search: $search, type: ANIME, sort: [SEARCH_MATCH, POPULARITY_DESC]) {
                idMal
                title { romaji english native }
                synonyms
                coverImage { large }
            }
        }
    }"#;

    let body = serde_json::json!({
        "query": GQL,
        "variables": { "search": query }
    });

    let Ok(resp) = client
        .post("https://graphql.anilist.co")
        .json(&body)
        .send()
        .await
    else {
        return Vec::new();
    };

    let Ok(parsed) = resp.json::<AniListResponse>().await else {
        return Vec::new();
    };

    parsed
        .data
        .and_then(|d| d.page)
        .map(|p| {
            p.media
                .into_iter()
                .filter_map(|m| {
                    let mal_id = m.id_mal?;
                    let romaji = m
                        .title
                        .romaji
                        .or_else(|| m.title.english.clone())
                        .unwrap_or_default();
                    if romaji.is_empty() {
                        return None;
                    }
                    Some(MalCandidate {
                        mal_id,
                        title_romaji: romaji,
                        title_english: m.title.english,
                        title_native: m.title.native,
                        synonyms: m.synonyms,
                        cover_url: m.cover_image.and_then(|c| c.large),
                        mal_url: format!("https://myanimelist.net/anime/{mal_id}"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn query_mal_prefix(client: &Client, query: &str) -> Vec<MalCandidate> {
    let Ok(resp) = client
        .get("https://myanimelist.net/search/prefix.json")
        .query(&[("type", "anime"), ("keyword", query), ("v", "1")])
        .send()
        .await
    else {
        return Vec::new();
    };

    let Ok(parsed) = resp.json::<MalPrefixResponse>().await else {
        return Vec::new();
    };

    parsed
        .categories
        .into_iter()
        .filter(|cat| cat.kind == "anime")
        .flat_map(|cat| cat.items)
        .take(6)
        .map(|item| MalCandidate {
            mal_id: item.id,
            title_romaji: item.name,
            title_english: None,
            title_native: None,
            synonyms: Vec::new(),
            cover_url: item.image_url,
            mal_url: item.url,
        })
        .collect()
}

/// Resolves an English, Romaji, or Japanese anime query against MyAnimeList + AniList concurrently.
pub async fn resolve_bilingual_titles(client: &Client, query: &str) -> Vec<MalCandidate> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return Vec::new();
    }

    let (anilist_res, mal_res) = tokio::join!(
        query_anilist(client, trimmed),
        query_mal_prefix(client, trimmed)
    );

    let mut seen_ids = HashSet::new();
    let mut merged = Vec::new();

    for candidate in anilist_res.into_iter().chain(mal_res) {
        if seen_ids.insert(candidate.mal_id) {
            merged.push(candidate);
        }
    }
    merged.truncate(6);
    merged
}

/// Builds deduplicated search terms (original query + resolved Romaji + English variants)
/// to maximize cross-language matching on DarkMahou.
pub fn expand_search_terms(original_query: &str, mal_matches: &[MalCandidate]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut terms = Vec::new();

    let push_term = |raw: &str, seen: &mut HashSet<String>, terms: &mut Vec<String>| {
        let clean = raw.trim();
        let norm = normalize_search_text(clean);
        if norm.len() >= 2 && seen.insert(norm) {
            terms.push(clean.to_string());
        }
    };

    push_term(original_query, &mut seen, &mut terms);

    for candidate in mal_matches.iter().take(3) {
        push_term(&candidate.title_romaji, &mut seen, &mut terms);
        if let Some(en) = &candidate.title_english {
            push_term(en, &mut seen, &mut terms);
        }
        // Also add a short prefix before ":" if the title has a subtitle
        if let Some((prefix, _)) = candidate.title_romaji.split_once(':')
            && prefix.trim().len() >= 4
        {
            push_term(prefix, &mut seen, &mut terms);
        }
    }

    terms.truncate(5);
    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_should_strip_accents_and_punctuation() {
        assert_eq!(
            normalize_search_text("Ação: Shingeki-no-Kyojin!"),
            "acao shingeki no kyojin"
        );
        assert_eq!(
            normalize_search_text("天は赤い河のほとり"),
            "天は赤い河のほとり"
        );
    }

    #[test]
    fn expand_terms_should_include_romaji_and_english_variants() {
        let matches = vec![MalCandidate {
            mal_id: 63489,
            title_romaji: "Sora wa Akai Kawa no Hotori".into(),
            title_english: Some("Red River".into()),
            title_native: Some("天は赤い河のほとり".into()),
            synonyms: vec!["Anatolia Story".into()],
            cover_url: None,
            mal_url: "https://myanimelist.net/anime/63489".into(),
        }];
        let terms = expand_search_terms("Red River", &matches);
        assert!(terms.iter().any(|t| t == "Red River"));
        assert!(terms.iter().any(|t| t == "Sora wa Akai Kawa no Hotori"));
    }
}

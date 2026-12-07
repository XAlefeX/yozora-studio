use reqwest::Client;
use std::collections::HashSet;

use crate::bypasser::{canonical_shortlink_key, is_valid_magnet};
use crate::mal::normalize_search_text;
use crate::models::AnimeDetail;
use crate::store::CatalogStore;

const NEKOBT_SEARCH_URL: &str = "https://nekobt.to/api/v1/torrents/search";

#[derive(Debug, Clone)]
struct NekoBtTorrent {
    title: Option<String>,
    infohash: Option<String>,
    magnet: Option<String>,
    audio_lang: Option<String>,
    sub_lang: Option<String>,
    fsub_lang: Option<String>,
    video_codec: Option<u8>,
    seeders: Option<u32>,
    completed: Option<u32>,
    batch: Option<bool>,
}

fn val_to_u32(v: &serde_json::Value) -> Option<u32> {
    v.as_u64()
        .map(|n| n as u32)
        .or_else(|| v.as_str().and_then(|s| s.parse::<u32>().ok()))
}

/// Resolves episode magnets in ~0.4s (zero countdown wait) by matching verified PT-BR
/// MultiSub/Fansub releases directly on NekoBT (DarkMahou's upstream torrent source).
pub async fn populate_instant_magnets(
    client: &Client,
    detail: &mut AnimeDetail,
) -> Vec<(String, String, String)> {
    let has_unresolved = detail
        .episodes
        .iter()
        .flat_map(|g| &g.links)
        .any(|l| l.saved_magnet.is_none() && !l.is_magnet);

    if !has_unresolved {
        return Vec::new();
    }

    let mut candidates = fetch_nekobt_candidates_for_anime(client, detail).await;
    if candidates.is_empty() {
        return Vec::new();
    }

    let title_tokens = collect_anime_title_sets(detail);
    let target_season = infer_anime_season(&detail.title, &detail.slug);

    // Filter strictly to PT-BR / PT verified tracks and matching anime title
    candidates.retain(|item| {
        let Some(mag) = item.magnet.as_deref() else {
            return false;
        };
        let Some(title) = item.title.as_deref() else {
            return false;
        };
        is_valid_magnet(mag)
            && has_portuguese_tracks(item)
            && matches_anime_title(title, &title_tokens)
    });

    if candidates.is_empty() {
        return Vec::new();
    }

    let mut newly_resolved: Vec<(String, String, String)> = Vec::new();

    for group in &mut detail.episodes {
        let ep_lower = group.title.to_lowercase();
        let is_batch_group = group.episode_number.is_none()
            && (ep_lower.contains("completa")
                || ep_lower.contains("batch")
                || ep_lower.contains("temporada"));

        let mut used_hashes_in_group: HashSet<String> = HashSet::new();

        for link in &mut group.links {
            if link.saved_magnet.is_some() || link.is_magnet {
                continue;
            }

            let wanted_codec = map_wanted_codec(&link.codec_tag, &link.label);
            let wants_720p = link.codec_tag == "720p" || link.label.contains("720");

            let mut scored: Vec<(i32, &NekoBtTorrent)> = candidates
                .iter()
                .filter(|tor| {
                    let tor_hash = tor.infohash.as_deref().unwrap_or_default();
                    let tor_title = tor.title.as_deref().unwrap_or_default();
                    let tor_batch = tor.batch.unwrap_or(false);

                    if !tor_hash.is_empty() && used_hashes_in_group.contains(tor_hash) {
                        return false;
                    }
                    if is_batch_group != tor_batch {
                        return false;
                    }
                    if let Some(code) = wanted_codec
                        && tor.video_codec != Some(code)
                    {
                        return false;
                    }
                    let t_low = tor_title.to_ascii_lowercase();
                    if wants_720p {
                        if !t_low.contains("720p") {
                            return false;
                        }
                    } else if t_low.contains("480p") || t_low.contains("720p") {
                        return false;
                    }

                    if is_batch_group {
                        return true;
                    }

                    let Some(target_ep) = group.episode_number else {
                        return false;
                    };
                    let (tor_season, tor_ep) = parse_season_and_episode(tor_title);
                    if tor_ep != Some(target_ep) {
                        return false;
                    }
                    if let Some(ts) = tor_season
                        && ts != target_season
                    {
                        return false;
                    }
                    true
                })
                .map(|tor| (score_torrent_quality(tor, &link.label), tor))
                .collect();

            scored.sort_by_key(|a| std::cmp::Reverse(a.0));

            if let Some((_, best)) = scored.first() {
                let magnet = best
                    .magnet
                    .as_deref()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let hash = best.infohash.as_deref().unwrap_or_default();
                if !hash.is_empty() {
                    used_hashes_in_group.insert(hash.to_string());
                }
                link.saved_magnet = Some(magnet.clone());
                newly_resolved.push((
                    canonical_shortlink_key(&link.url),
                    link.link_id.clone(),
                    magnet,
                ));
            }
        }
    }

    newly_resolved
}

pub fn persist_instant_matches(store: &mut CatalogStore, matches: &[(String, String, String)]) {
    for (canonical_key, link_id, magnet_uri) in matches {
        let _ = store.save_resolved_shortlink(canonical_key, Some(link_id), magnet_uri);
    }
}

async fn fetch_nekobt_candidates_for_anime(
    client: &Client,
    detail: &AnimeDetail,
) -> Vec<NekoBtTorrent> {
    let primary_q = sanitize_nekobt_query(&detail.title);
    if primary_q.is_empty() {
        return Vec::new();
    }

    let mut all = Vec::new();
    let mut seen_hashes = HashSet::new();

    let (first_batch, has_more) = query_nekobt_page(client, &format!("{primary_q} 1080p"), 0).await;
    for item in first_batch {
        let key = item.infohash.clone().unwrap_or_default();
        if !key.is_empty() && seen_hashes.insert(key) {
            all.push(item);
        }
    }

    if has_more && detail.episodes.len() > 8 {
        let (second_batch, _) = query_nekobt_page(client, &format!("{primary_q} 1080p"), 100).await;
        for item in second_batch {
            let key = item.infohash.clone().unwrap_or_default();
            if !key.is_empty() && seen_hashes.insert(key) {
                all.push(item);
            }
        }
    }

    // Fallback to English title if Romaji title returned few PT-BR hits
    let pt_count = all.iter().filter(|t| has_portuguese_tracks(t)).count();
    if pt_count < detail.episodes.len()
        && let Some(en) = &detail.english_title
    {
        let en_q = sanitize_nekobt_query(en);
        if !en_q.is_empty() && !en_q.eq_ignore_ascii_case(&primary_q) {
            let (en_batch, _) = query_nekobt_page(client, &format!("{en_q} 1080p"), 0).await;
            for item in en_batch {
                let key = item.infohash.clone().unwrap_or_default();
                if !key.is_empty() && seen_hashes.insert(key) {
                    all.push(item);
                }
            }
        }
    }

    all
}

async fn query_nekobt_page(
    client: &Client,
    query: &str,
    offset: usize,
) -> (Vec<NekoBtTorrent>, bool) {
    let offset_str = offset.to_string();
    let Ok(resp) = client
        .get(NEKOBT_SEARCH_URL)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .query(&[("query", query), ("limit", "100"), ("offset", &offset_str)])
        .send()
        .await
    else {
        return (Vec::new(), false);
    };

    if !resp.status().is_success() {
        return (Vec::new(), false);
    }

    let Ok(root) = resp.json::<serde_json::Value>().await else {
        return (Vec::new(), false);
    };

    if root.get("error").and_then(|v| v.as_bool()).unwrap_or(false) {
        return (Vec::new(), false);
    }

    let Some(data) = root.get("data") else {
        return (Vec::new(), false);
    };

    let more = data.get("more").and_then(|v| v.as_bool()).unwrap_or(false);
    let Some(arr) = data.get("results").and_then(|v| v.as_array()) else {
        return (Vec::new(), false);
    };

    let items = arr
        .iter()
        .map(|it| NekoBtTorrent {
            title: it.get("title").and_then(|v| v.as_str()).map(str::to_string),
            infohash: it
                .get("infohash")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            magnet: it
                .get("magnet")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            audio_lang: it
                .get("audio_lang")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            sub_lang: it
                .get("sub_lang")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            fsub_lang: it
                .get("fsub_lang")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            video_codec: it.get("video_codec").and_then(val_to_u32).map(|n| n as u8),
            seeders: it.get("seeders").and_then(val_to_u32),
            completed: it.get("completed").and_then(val_to_u32),
            batch: it.get("batch").and_then(|v| v.as_bool()),
        })
        .collect();

    (items, more)
}

pub fn sanitize_nekobt_query(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has_portuguese_tracks(item: &NekoBtTorrent) -> bool {
    for field in [&item.sub_lang, &item.fsub_lang, &item.audio_lang]
        .into_iter()
        .flatten()
    {
        for tag in field.split(',') {
            let clean = tag.trim().to_ascii_lowercase();
            if clean == "pt-br" || clean == "pt" || clean == "por" {
                return true;
            }
        }
    }
    false
}

fn collect_anime_title_sets(detail: &AnimeDetail) -> Vec<Vec<String>> {
    let mut raw_titles = vec![detail.title.clone()];
    if let Some(en) = &detail.english_title {
        raw_titles.push(en.clone());
    }
    for alt in &detail.alt_titles {
        raw_titles.push(alt.clone());
    }

    raw_titles
        .into_iter()
        .map(|t| {
            normalize_search_text(&t)
                .split_whitespace()
                .filter(|w| w.len() >= 3 && !matches!(*w, "the" | "animation" | "season"))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|tokens| !tokens.is_empty())
        .collect()
}

fn matches_anime_title(torrent_title: &str, candidate_sets: &[Vec<String>]) -> bool {
    let norm_tor = normalize_search_text(torrent_title);
    candidate_sets.iter().any(|tokens| {
        let required = if tokens.len() <= 2 {
            tokens.len()
        } else {
            tokens.len().saturating_sub(1)
        };
        let matched = tokens
            .iter()
            .filter(|tok| norm_tor.contains(tok.as_str()))
            .count();
        matched >= required
    })
}

fn map_wanted_codec(codec_tag: &str, label: &str) -> Option<u8> {
    let upper = label.to_ascii_uppercase();
    if codec_tag == "AV1" || upper.contains("AV1") {
        Some(3)
    } else if codec_tag == "HEVC" || upper.contains("HEVC") || upper.contains("265") {
        Some(2)
    } else if codec_tag == "1080p" || codec_tag == "720p" || codec_tag == "Torrent" {
        Some(1)
    } else {
        None
    }
}

fn score_torrent_quality(tor: &NekoBtTorrent, button_label: &str) -> i32 {
    let mut score = 0i32;
    let low = tor
        .title
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    // Prioritize exact upstream MultiSub / PT-BR groups used by DarkMahou
    if low.starts_with("[erai-raws]") {
        score += 500;
    } else if low.starts_with("[ironclad]") || low.starts_with("[toonshub]") {
        score += 460;
    } else if low.starts_with("[anozu]") || low.starts_with("[judas]") || low.starts_with("[varyg]")
    {
        score += 420;
    } else if tor
        .fsub_lang
        .as_deref()
        .is_some_and(|s| s.to_ascii_lowercase().contains("pt-br"))
    {
        score += 440;
    }

    // Prefer pt-br explicitly over generic pt-pt when both exist
    if tor
        .sub_lang
        .as_deref()
        .is_some_and(|s| s.to_ascii_lowercase().contains("pt-br"))
    {
        score += 120;
    }

    if low.contains("v2") || low.contains("repack") {
        if button_label.contains("-2") || button_label.to_ascii_lowercase().contains("v2") {
            score += 200;
        } else {
            score += 30;
        }
    }

    score += (tor.seeders.unwrap_or(0).min(200) as i32) * 2;
    score += (tor.completed.unwrap_or(0).min(500) as i32) / 5;
    score
}

pub fn infer_anime_season(title: &str, slug: &str) -> u32 {
    let combined = format!("{} {}", title.to_ascii_lowercase(), slug.replace('-', " "));
    for n in (2..=9u32).rev() {
        if combined.contains(&format!("season {n}"))
            || combined.contains(&format!("{n}nd season"))
            || combined.contains(&format!("{n}rd season"))
            || combined.contains(&format!("{n}th season"))
            || combined.contains(&format!("{n} temporada"))
            || combined.contains(&format!("{n}ª temporada"))
            || combined.ends_with(&format!(" {n}"))
        {
            return n;
        }
    }
    1
}

/// Extracts `(Option<season>, Option<episode>)` from anime torrent release titles.
pub fn parse_season_and_episode(raw_title: &str) -> (Option<u32>, Option<u32>) {
    let stripped = strip_crc_and_tech_tokens(raw_title);

    // 1. Explicit S01E08 / S2E05 token
    for token in stripped.split(|c: char| !c.is_ascii_alphanumeric()) {
        let up = token.to_ascii_uppercase();
        if let Some(rest) = up.strip_prefix('S')
            && let Some((s_part, e_part)) = rest.split_once('E')
        {
            let e_digits: String = e_part.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !s_part.is_empty()
                && s_part.chars().all(|c| c.is_ascii_digit())
                && !e_digits.is_empty()
                && let (Ok(s), Ok(e)) = (s_part.parse::<u32>(), e_digits.parse::<u32>())
            {
                return (Some(s), Some(e));
            }
        }
    }

    // 2. Standard fansub / Erai-raws " - 08 " or " - 08v2 " separator
    if let Some((prefix, after_dash)) = stripped.rsplit_once(" - ") {
        let first_tok = after_dash.split_whitespace().next().unwrap_or_default();
        let clean_tok = first_tok.trim_matches(['[', ']', '(', ')']);
        let ep_digits: String = clean_tok
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !ep_digits.is_empty()
            && let Ok(ep) = ep_digits.parse::<u32>()
            && ep < 2500
        {
            let p_low = prefix.to_ascii_lowercase();
            let season = (2..=9u32).rev().find(|&n| {
                p_low.contains(&format!("season {n}"))
                    || p_low.contains(&format!("{n}nd season"))
                    || p_low.contains(&format!("{n}rd season"))
                    || p_low.contains(&format!("{n}th season"))
                    || p_low.ends_with(&format!(" s{n}"))
                    || p_low.ends_with(&format!(" {n}"))
            });
            return (season, Some(ep));
        }
    }

    (None, None)
}

fn strip_crc_and_tech_tokens(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let bytes = title.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Strip 8-char hex CRC32 like [2DB192D9]
        if bytes[i] == b'['
            && i + 9 < bytes.len()
            && bytes[i + 9] == b']'
            && bytes[i + 1..i + 9].iter().all(|b| b.is_ascii_hexdigit())
        {
            i += 10;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }

    for noise in [
        "2160p", "1080p", "720p", "480p", "x264", "x265", "H.264", "H.265", "H264", "H265", "HEVC",
        "AV1", "AAC2.0", "AAC", "10bit", "8bit",
    ] {
        out = out.replace(noise, " ");
        out = out.replace(&noise.to_ascii_lowercase(), " ");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_erai_and_sxxexx_episode_numbers_accurately() {
        assert_eq!(
            parse_season_and_episode(
                "[Erai-raws] Dark Machine the Animation - 01v2 [1080p CR WEBRip HEVC AAC][MultiSub][E28B8413]"
            ),
            (None, Some(1))
        );
        assert_eq!(
            parse_season_and_episode(
                "[Ironclad] Red River (2026) - S01E22 (WEB 1080p AV1) | Sora wa Akai Kawa no Hotori"
            ),
            (Some(1), Some(22))
        );
        assert_eq!(
            parse_season_and_episode("[Erai-raws] Sousou no Frieren 2nd Season - 04 [1080p]"),
            (Some(2), Some(4))
        );
    }

    #[test]
    fn filters_strictly_portuguese_sub_or_fsub_tracks() {
        let pt_tor = NekoBtTorrent {
            title: Some("[Erai-raws] Test - 01".into()),
            infohash: Some("abc".into()),
            magnet: Some("magnet:?xt=urn:btih:abc".into()),
            audio_lang: Some("ja".into()),
            sub_lang: Some("en,pt-br,es-419".into()),
            fsub_lang: None,
            video_codec: Some(1),
            seeders: Some(10),
            completed: Some(50),
            batch: Some(false),
        };
        let en_only = NekoBtTorrent {
            sub_lang: Some("en,fr-fr".into()),
            ..pt_tor.clone()
        };
        assert!(has_portuguese_tracks(&pt_tor));
        assert!(!has_portuguese_tracks(&en_only));
    }

    #[tokio::test]
    #[ignore = "live 0-second NekoBT PT-BR resolution benchmark against DarkMahou"]
    async fn live_zero_second_resolve_darkmahou_anime() {
        let client = crate::scraper::build_http_client().expect("http");
        let mut detail = crate::scraper::fetch_anime_detail(&client, "dark-machine-the-animation")
            .await
            .expect("detail");
        let t0 = std::time::Instant::now();
        let resolved = populate_instant_magnets(&client, &mut detail).await;
        let elapsed = t0.elapsed();
        println!("Resolved {} buttons in {:?}!", resolved.len(), elapsed);
        assert!(
            elapsed.as_secs() < 4,
            "must resolve in ~0.4-2s, zero 30s wait"
        );
        assert!(
            resolved.len() >= 14,
            "expected all/nearly all Dark Machine buttons resolved"
        );
        // Verify EP01 1080p exact hash match with OtakuFilmes 1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043!
        let ep1_1080p = detail.episodes[0]
            .links
            .iter()
            .find(|l| l.label == "1080p")
            .and_then(|l| l.saved_magnet.as_deref())
            .expect("EP01 1080p magnet");
        assert!(ep1_1080p.contains("ea68068d55d78185f06b66c8f0b4e234d0a6c525"));
    }
}

use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use url::Url;

use crate::bypasser::ShortlinkResolver;
use crate::episode_matcher::{
    EpisodeKind, extract_expected_season, is_unrelated_spinoff, parse_torrent_release,
    scan_downloaded_episodes_in_dir, score_video_quality_preference, season_is_compatible,
};
use crate::error::AppResult;
use crate::mal::{expand_search_terms, normalize_search_text, resolve_bilingual_titles};
use crate::models::AnimeDetail;
use crate::scraper::infer_codec_tag;
use crate::store::CatalogStore;

pub const FAST_PUBLIC_TRACKERS: &[&str] = &[
    "http://nyaa.tracker.wf:7777/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.moeking.me:6969/announce",
    "udp://explodie.org:6969/announce",
    "udp://tracker1.bt.moack.co.kr:80/announce",
    "udp://tracker.tiny-vps.com:6969/announce",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MalCompletenessInfo {
    pub mal_id: u64,
    pub title_romaji: String,
    pub title_english: Option<String>,
    #[serde(default)]
    pub synonyms: Vec<String>,
    pub status_pt: String,
    pub total_episodes: Option<u32>,
    pub next_episode: Option<u32>,
    pub cover_url: Option<String>,
    pub mal_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTorrentItem {
    pub id: String,
    pub source: String,
    pub title: String,
    pub magnet_uri: String,
    pub torrent_url: Option<String>,
    pub view_url: Option<String>,
    pub info_hash: String,
    pub size_label: String,
    pub seeders: u32,
    pub leechers: u32,
    pub downloads: u32,
    pub pt_status: String,
    pub is_pt_br: bool,
    pub is_dubbed: bool,
    pub is_batch: bool,
    pub episode_number: Option<u32>,
    pub range_start: Option<u32>,
    pub range_end: Option<u32>,
    pub detected_season: Option<u32>,
    pub codec_tag: String,
    pub pub_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NyaaSearchResponse {
    pub query: String,
    pub mal_comparison: Option<MalCompletenessInfo>,
    pub items: Vec<ExternalTorrentItem>,
    pub pt_br_count: usize,
    pub max_seeders: u32,
    pub fallback_all_languages: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedEpisodePlan {
    pub sort_order: u32,
    pub episode_number: Option<u32>,
    pub label: String,
    pub magnet_uri: String,
    pub seeders: u32,
    pub pt_status: String,
}

#[derive(Debug, Clone)]
pub struct SmartPlanReport {
    pub plans: Vec<QueuedEpisodePlan>,
    pub already_on_disk: Vec<u32>,
}

pub fn build_boosted_magnet(info_hash: &str, display_name: &str) -> String {
    let clean_hash = info_hash.trim().to_ascii_lowercase();
    let mut magnet = format!("magnet:?xt=urn:btih:{clean_hash}");
    if !display_name.trim().is_empty() {
        let encoded_dn: String =
            url::form_urlencoded::byte_serialize(display_name.trim().as_bytes()).collect();
        magnet.push_str("&dn=");
        magnet.push_str(&encoded_dn);
    }
    for tr in FAST_PUBLIC_TRACKERS {
        let encoded_tr: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
        magnet.push_str("&tr=");
        magnet.push_str(&encoded_tr);
    }
    magnet
}

/// Decodes an RFC-4648 Base32 32-character BitTorrent info_hash into canonical 40-char lowercase hex.
fn decode_base32_btih_to_hex(b32: &str) -> Option<String> {
    if b32.len() != 32 {
        return None;
    }
    let mut bits: u32 = 0;
    let mut bit_count: u8 = 0;
    let mut out = Vec::with_capacity(20);
    for ch in b32.bytes() {
        let val: u32 = match ch {
            b'A'..=b'Z' => (ch - b'A') as u32,
            b'a'..=b'z' => (ch - b'a') as u32,
            b'2'..=b'7' => (ch - b'2' + 26) as u32,
            _ => return None,
        };
        bits = (bits << 5) | val;
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push(((bits >> bit_count) & 0xFF) as u8);
        }
    }
    if out.len() != 20 {
        return None;
    }
    let mut hex = String::with_capacity(40);
    for b in out {
        hex.push_str(&format!("{b:02x}"));
    }
    Some(hex)
}

/// Validates and rebuilds ANY dirty/scraped magnet URI into a 100% RFC-3986 clean `magnet:?xt=urn:btih:...`
/// guaranteed to parse cleanly in `librqbit` (handles wrapper URLs, `&amp;`, literal spaces, accented `dn=`,
/// unescaped `%`, and 32-char Base32 info_hashes).
pub fn normalize_valid_magnet_uri(raw: &str) -> Option<String> {
    let unescaped = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>'))
        .replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#38;", "&")
        .replace(['\r', '\n', '\t'], "");
    let low = unescaped.to_ascii_lowercase();
    let mag_start = low.find("magnet:?")?;
    let query = &unescaped[mag_start + 8..];

    let mut btih_hex: Option<String> = None;
    let mut display_name: Option<String> = None;
    let mut trackers: Vec<String> = Vec::new();

    for part in query.split('&') {
        let Some((k_raw, v_raw)) = part.split_once('=') else {
            continue;
        };
        let k = k_raw.trim().to_ascii_lowercase();
        let v_clean = v_raw.trim();
        if k == "xt" {
            let v_low = v_clean.to_ascii_lowercase();
            if let Some(pos) = v_low.find("urn:btih:") {
                let raw_hash: String = v_clean[pos + 9..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if raw_hash.len() == 40 && raw_hash.chars().all(|c| c.is_ascii_hexdigit()) {
                    btih_hex = Some(raw_hash.to_ascii_lowercase());
                } else if raw_hash.len() == 32
                    && let Some(hex) = decode_base32_btih_to_hex(&raw_hash)
                {
                    btih_hex = Some(hex);
                }
            }
        } else if k == "dn" && display_name.is_none() && !v_clean.is_empty() {
            let decoded: String = url::form_urlencoded::parse(format!("dn={v_clean}").as_bytes())
                .next()
                .map(|(_, val)| val.into_owned())
                .unwrap_or_else(|| v_clean.to_string());
            let trimmed_dn = decoded.trim().to_string();
            if !trimmed_dn.is_empty() {
                display_name = Some(trimmed_dn);
            }
        } else if k == "tr" && !v_clean.is_empty() {
            let decoded: String = url::form_urlencoded::parse(format!("tr={v_clean}").as_bytes())
                .next()
                .map(|(_, val)| val.into_owned())
                .unwrap_or_else(|| v_clean.to_string());
            let tr_trim = decoded.trim();
            if (tr_trim.starts_with("udp://")
                || tr_trim.starts_with("http://")
                || tr_trim.starts_with("https://")
                || tr_trim.starts_with("wss://"))
                && !tr_trim.contains(char::is_whitespace)
                && !trackers.iter().any(|t| t.eq_ignore_ascii_case(tr_trim))
            {
                trackers.push(tr_trim.to_string());
            }
        }
    }

    let hash = btih_hex?;
    let mut out = format!("magnet:?xt=urn:btih:{hash}");
    if let Some(dn) = display_name {
        let enc_dn: String = url::form_urlencoded::byte_serialize(dn.as_bytes()).collect();
        out.push_str("&dn=");
        out.push_str(&enc_dn);
    }
    for tr in FAST_PUBLIC_TRACKERS {
        if !trackers.iter().any(|t| t.eq_ignore_ascii_case(tr)) {
            trackers.push((*tr).to_string());
        }
    }
    for tr in trackers.into_iter().take(18) {
        let enc_tr: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
        out.push_str("&tr=");
        out.push_str(&enc_tr);
    }
    Some(out)
}

pub fn enrich_existing_magnet_with_trackers(raw_magnet: &str) -> String {
    if let Some(clean) = normalize_valid_magnet_uri(raw_magnet) {
        return clean;
    }
    raw_magnet.trim().to_string()
}

/// Formats codec display badge clearly distinguishing `1080p HEVC` vs `1080p`.
pub fn format_detailed_codec_label(title_or_label: &str, base_codec: &str) -> String {
    let low = format!("{} {}", title_or_label, base_codec).to_ascii_lowercase();
    let is_hevc = low.contains("hevc")
        || low.contains("x265")
        || low.contains("h.265")
        || low.contains("h265")
        || low.contains("hvenc");
    let is_1080 = low.contains("1080");
    let is_720 = low.contains("720");

    if is_hevc && (is_1080 || !is_720) {
        "1080p HEVC".to_string()
    } else if is_1080 {
        "1080p".to_string()
    } else if is_720 && is_hevc {
        "720p HEVC".to_string()
    } else if is_720 {
        "720p".to_string()
    } else {
        base_codec.to_string()
    }
}

pub fn classify_ptbr_release(
    title: &str,
    audio_lang: Option<&str>,
    sub_lang: Option<&str>,
) -> (String, bool, bool) {
    let low = title.to_ascii_lowercase();
    let has_explicit_lang_meta = audio_lang.is_some_and(|s| !s.trim().is_empty())
        || sub_lang.is_some_and(|s| !s.trim().is_empty());

    let audio_pt = audio_lang
        .map(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("pt") || l.contains("por") || l.contains("bra")
        })
        .unwrap_or(false);
    let sub_pt = sub_lang
        .map(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("pt") || l.contains("por") || l.contains("bra")
        })
        .unwrap_or(false);

    let title_dub = low.contains("dublado")
        || (low.contains("dual")
            && (low.contains("pt") || low.contains("por") || sub_pt || audio_pt));
    if audio_pt || title_dub {
        return ("Dublado / Dual PT-BR".to_string(), true, true);
    }

    let explicit_pt_sub = sub_pt
        || low.contains("pt-br")
        || low.contains("ptbr")
        || low.contains("por-br")
        || low.contains("[pt]")
        || low.contains("portugues")
        || low.contains("português")
        || low.contains("leg pt");
    if explicit_pt_sub {
        return ("Legendado PT-BR".to_string(), true, false);
    }

    if has_explicit_lang_meta {
        return ("Original / EN".to_string(), false, false);
    }

    let foreign_only = low.contains("vostfr")
        || low.contains("subfrench")
        || low.contains("napisy pl")
        || low.contains("rus sub");
    if foreign_only {
        return ("Original / EN".to_string(), false, false);
    }

    let multi_sub = low.contains("multi-sub")
        || low.contains("multisub")
        || low.contains("multi-subs")
        || low.contains("multiple subtitle")
        || low.contains("[erai-raws]")
        || low.contains("[toonshub]")
        || low.contains("[ironclad]")
        || low.contains("[varyg]")
        || low.contains("-varyg")
        || low.contains("[judas]");
    if multi_sub {
        return ("Multi-Subs (PT-BR)".to_string(), true, false);
    }

    ("Original / EN".to_string(), false, false)
}

/// Classifies an anime torrent for English mode:
/// - English Dub / Dual Audio -> `("EN Dub / Dual Audio", true, true)`
/// - English Sub / Multi-Sub -> `("English Sub", true, false)`
/// - Non-English-only foreign subs -> `("Other Lang", false, false)`
pub fn classify_english_release(
    title: &str,
    audio_lang: Option<&str>,
    sub_lang: Option<&str>,
) -> (String, bool, bool) {
    let low = title.to_ascii_lowercase();
    let has_explicit_lang_meta = audio_lang.is_some_and(|s| !s.trim().is_empty())
        || sub_lang.is_some_and(|s| !s.trim().is_empty());

    let audio_en = audio_lang
        .map(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("en") || l.contains("eng")
        })
        .unwrap_or(false);
    let sub_en = sub_lang
        .map(|s| {
            let l = s.to_ascii_lowercase();
            l.contains("en") || l.contains("eng")
        })
        .unwrap_or(false);

    let is_pt_dub_only = (low.contains("dublado") || low.contains("pt-br"))
        && !low.contains("eng")
        && !low.contains("english")
        && !audio_en;

    let title_en_dub = !is_pt_dub_only
        && (low.contains("dual audio")
            || low.contains("dual-audio")
            || low.contains("dual.audio")
            || low.contains("[dual]")
            || low.contains("(dual)")
            || low.contains("english dub")
            || low.contains("eng dub")
            || low.contains("en dub")
            || low.contains("[dub]")
            || low.contains("(dub)")
            || low.contains("dubbed"));

    if audio_en || title_en_dub {
        return ("EN Dub / Dual Audio".to_string(), true, true);
    }

    let foreign_only = low.contains("vostfr")
        || low.contains("subfrench")
        || low.contains("french")
        || low.contains("napisy pl")
        || low.contains("rus sub")
        || low.contains("sub esp")
        || low.contains("castellano")
        || low.contains("dublado")
        || low.contains("leg pt")
        || low.contains("[pt-br]")
        || (low.contains("ita ") || low.contains("[ita]"));
    let has_multi_or_en = sub_en
        || low.contains("multi-sub")
        || low.contains("multisub")
        || low.contains("multi-subs")
        || low.contains("multiple subtitle")
        || low.contains("english")
        || low.contains("eng sub")
        || low.contains("[eng]")
        || low.contains("[en]")
        || low.contains("[subsplease]")
        || low.contains("[erai-raws]")
        || low.contains("[ember]")
        || low.contains("[judas]")
        || low.contains("[asw]")
        || low.contains("[toonshub]")
        || low.contains("[varyg]")
        || low.contains("-varyg")
        || low.contains("[dkb]")
        || low.contains("[ironclad]");

    if has_multi_or_en && !foreign_only {
        return ("English Sub".to_string(), true, false);
    }

    if has_explicit_lang_meta {
        if sub_en {
            return ("English Sub".to_string(), true, false);
        }
        return ("Other Lang".to_string(), false, false);
    }

    if foreign_only {
        return ("Other Lang".to_string(), false, false);
    }

    // Nyaa category 1_2 (English-translated) / standard fansubs default to English Sub
    ("English Sub".to_string(), true, false)
}

pub fn parse_nyaa_rss_xml_for_lang(xml: &str, prefer_en: bool) -> Vec<ExternalTorrentItem> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut items = Vec::new();
    let mut in_item = false;
    let mut cur_tag = String::new();

    let mut title = String::new();
    let mut link = String::new();
    let mut guid = String::new();
    let mut pub_date = String::new();
    let mut seeders = 0u32;
    let mut leechers = 0u32;
    let mut downloads = 0u32;
    let mut info_hash = String::new();
    let mut size_label = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "item" {
                    in_item = true;
                    title.clear();
                    link.clear();
                    guid.clear();
                    pub_date.clear();
                    seeders = 0;
                    leechers = 0;
                    downloads = 0;
                    info_hash.clear();
                    size_label.clear();
                } else if in_item {
                    cur_tag = name;
                }
            }
            Ok(Event::Text(t)) if in_item => {
                if let Ok(txt) = t.unescape() {
                    let val = txt.trim();
                    match cur_tag.as_str() {
                        "title" => title = val.to_string(),
                        "link" => link = val.to_string(),
                        "guid" => guid = val.to_string(),
                        "pubDate" => pub_date = val.to_string(),
                        "nyaa:seeders" => seeders = val.parse::<u32>().unwrap_or(0),
                        "nyaa:leechers" => leechers = val.parse::<u32>().unwrap_or(0),
                        "nyaa:downloads" => downloads = val.parse::<u32>().unwrap_or(0),
                        "nyaa:infoHash" => info_hash = val.to_ascii_lowercase(),
                        "nyaa:size" => size_label = val.to_string(),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "item" && in_item {
                    in_item = false;
                    if !title.is_empty() && !info_hash.is_empty() {
                        let (pt_status, is_pt_br, is_dubbed) = if prefer_en {
                            classify_english_release(&title, None, None)
                        } else {
                            classify_ptbr_release(&title, None, None)
                        };
                        let parsed_rel = parse_torrent_release(&title);
                        let (is_batch, episode_number, range_start, range_end) =
                            match parsed_rel.kind {
                                EpisodeKind::Single(ep) => (false, Some(ep), None, None),
                                EpisodeKind::Range(a, b) => (true, None, Some(a), Some(b)),
                                EpisodeKind::FullBatch => (true, None, None, None),
                                _ => (false, None, None, None),
                            };
                        let raw_codec = infer_codec_tag(&title);
                        let codec_tag = format_detailed_codec_label(&title, &raw_codec);
                        let magnet_uri = build_boosted_magnet(&info_hash, &title);
                        items.push(ExternalTorrentItem {
                            id: format!("nyaa:{info_hash}"),
                            source: "Nyaa.si".to_string(),
                            title: title.clone(),
                            magnet_uri,
                            torrent_url: (!link.is_empty()).then(|| link.clone()),
                            view_url: (!guid.is_empty()).then(|| guid.clone()),
                            info_hash: info_hash.clone(),
                            size_label: if size_label.is_empty() {
                                "—".to_string()
                            } else {
                                size_label.clone()
                            },
                            seeders,
                            leechers,
                            downloads,
                            pt_status,
                            is_pt_br,
                            is_dubbed,
                            is_batch,
                            episode_number,
                            range_start,
                            range_end,
                            detected_season: parsed_rel.detected_season,
                            codec_tag,
                            pub_date: (!pub_date.is_empty()).then(|| pub_date.clone()),
                        });
                    }
                } else if cur_tag == name {
                    cur_tag.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    items
}

async fn fetch_nyaa_query(client: &Client, q: &str, prefer_en: bool) -> Vec<ExternalTorrentItem> {
    let Ok(mut url) = Url::parse("https://nyaa.si/") else {
        return Vec::new();
    };
    url.query_pairs_mut()
        .append_pair("page", "rss")
        .append_pair("c", if prefer_en { "1_2" } else { "1_0" })
        .append_pair("f", "0")
        .append_pair("s", "seeders")
        .append_pair("o", "desc")
        .append_pair("q", q);

    let Ok(resp) = client.get(url).send().await else {
        return Vec::new();
    };
    let Ok(xml) = resp.text().await else {
        return Vec::new();
    };
    parse_nyaa_rss_xml_for_lang(&xml, prefer_en)
}

async fn fetch_nekobt_query(
    client: &Client,
    q: &str,
    offset: u32,
    prefer_en: bool,
) -> Vec<ExternalTorrentItem> {
    let offset_str = offset.to_string();
    let Ok(resp) = client
        .get("https://nekobt.to/api/v1/torrents/search")
        .query(&[("query", q), ("limit", "100"), ("offset", &offset_str)])
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(json) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let Some(arr) = json
        .get("data")
        .and_then(|d| d.get("results"))
        .and_then(|r| r.as_array())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for row in arr {
        let Some(title) = row.get("title").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(info_hash) = row
            .get("infohash")
            .and_then(|v| v.as_str())
            .map(str::to_ascii_lowercase)
        else {
            continue;
        };
        let audio = row.get("audio_lang").and_then(|v| v.as_str());
        let sub = row.get("sub_lang").and_then(|v| v.as_str());
        let fsub = row.get("fsub_lang").and_then(|v| v.as_str());
        let merged_sub = match (sub, fsub) {
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => Some(format!("{a},{b}")),
            (Some(a), _) if !a.is_empty() => Some(a.to_string()),
            (_, Some(b)) if !b.is_empty() => Some(b.to_string()),
            _ => None,
        };

        let (pt_status, is_pt_br, is_dubbed) = if prefer_en {
            classify_english_release(title, audio, merged_sub.as_deref())
        } else {
            classify_ptbr_release(title, audio, merged_sub.as_deref())
        };
        let seeders = row
            .get("seeders")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0) as u32;
        let leechers = row
            .get("leechers")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0) as u32;
        let downloads = row
            .get("completed")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0) as u32;
        let size_bytes = row
            .get("filesize")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        let size_label = if size_bytes > 0 {
            format_bytes_binary(size_bytes)
        } else {
            "—".to_string()
        };

        let parsed_rel = parse_torrent_release(title);
        let neko_batch_flag = row.get("batch").and_then(|v| v.as_bool()).unwrap_or(false);
        let (is_batch, episode_number, range_start, range_end) = match parsed_rel.kind {
            EpisodeKind::Single(ep) if !neko_batch_flag => (false, Some(ep), None, None),
            EpisodeKind::Range(a, b) => (true, None, Some(a), Some(b)),
            EpisodeKind::FullBatch => (true, None, None, None),
            _ if neko_batch_flag => (true, None, None, None),
            _ => (false, None, None, None),
        };

        let magnet_uri = row
            .get("magnet")
            .and_then(|v| v.as_str())
            .map(enrich_existing_magnet_with_trackers)
            .unwrap_or_else(|| build_boosted_magnet(&info_hash, title));

        let raw_codec = infer_codec_tag(title);
        let codec_tag = format_detailed_codec_label(title, &raw_codec);

        out.push(ExternalTorrentItem {
            id: format!("nekobt:{info_hash}"),
            source: "NekoBT".to_string(),
            title: title.to_string(),
            magnet_uri,
            torrent_url: None,
            view_url: None,
            info_hash,
            size_label,
            seeders,
            leechers,
            downloads,
            pt_status,
            is_pt_br,
            is_dubbed,
            is_batch,
            episode_number,
            range_start,
            range_end,
            detected_season: parsed_rel.detected_season,
            codec_tag,
            pub_date: None,
        });
    }
    out
}

async fn fetch_mal_completeness(client: &Client, query: &str) -> Option<MalCompletenessInfo> {
    const GQL: &str = r#"
    query ($s: String) {
      Page(perPage: 1) {
        media(search: $s, type: ANIME, sort: [SEARCH_MATCH, POPULARITY_DESC], isAdult: false) {
          idMal
          status
          episodes
          synonyms
          nextAiringEpisode { episode }
          title { romaji english }
          coverImage { large }
        }
      }
    }
    "#;
    let resp = client
        .post("https://graphql.anilist.co")
        .json(&serde_json::json!({
            "query": GQL,
            "variables": { "s": query }
        }))
        .send()
        .await
        .ok()?;
    let val: serde_json::Value = resp.json().await.ok()?;
    let m = val
        .get("data")?
        .get("Page")?
        .get("media")?
        .as_array()?
        .first()?;
    let mal_id = m.get("idMal").and_then(|v| v.as_u64()).unwrap_or(0);
    let raw_status = m
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    let status_pt = crate::seasons::status_to_pt(raw_status).to_string();
    let total_episodes = m.get("episodes").and_then(|v| v.as_u64()).map(|n| n as u32);
    let next_episode = m
        .get("nextAiringEpisode")
        .and_then(|na| na.get("episode"))
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    let synonyms: Vec<String> = m
        .get("synonyms")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let romaji = m
        .get("title")?
        .get("romaji")
        .and_then(|v| v.as_str())
        .unwrap_or(query)
        .to_string();
    let english = m
        .get("title")?
        .get("english")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let cover_url = m
        .get("coverImage")
        .and_then(|c| c.get("large"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Some(MalCompletenessInfo {
        mal_id,
        title_romaji: romaji,
        title_english: english,
        synonyms,
        status_pt,
        total_episodes,
        next_episode,
        cover_url,
        mal_url: if mal_id > 0 {
            format!("https://myanimelist.net/anime/{mal_id}")
        } else {
            String::new()
        },
    })
}

pub fn format_bytes_binary(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn merge_torrent_item(
    dedup: &mut HashMap<String, ExternalTorrentItem>,
    item: ExternalTorrentItem,
) {
    dedup
        .entry(item.info_hash.clone())
        .and_modify(|existing| {
            if item.seeders > existing.seeders {
                existing.seeders = item.seeders;
            }
            if item.leechers > existing.leechers {
                existing.leechers = item.leechers;
            }
            if item.is_pt_br && !existing.is_pt_br {
                existing.is_pt_br = true;
                existing.pt_status = item.pt_status.clone();
            }
            if item.is_dubbed && !existing.is_dubbed {
                existing.is_dubbed = true;
                existing.pt_status = item.pt_status.clone();
            }
        })
        .or_insert(item);
}

fn is_title_relevant_and_compatible(
    target_query: &str,
    expected_season: Option<u32>,
    norm_targets: &[String],
    item: &ExternalTorrentItem,
) -> bool {
    if is_unrelated_spinoff(target_query, &item.title) {
        return false;
    }
    let parsed = parse_torrent_release(&item.title);
    if !season_is_compatible(expected_season, &parsed) {
        return false;
    }

    let norm_title = normalize_search_text(&item.title);
    norm_targets.iter().any(|nt| {
        let sig_tokens: Vec<&str> = nt
            .split_whitespace()
            .filter(|w| {
                w.len() >= 3
                    && *w != "season"
                    && *w != "temporada"
                    && *w != "the"
                    && *w != "2nd"
                    && *w != "3rd"
                    && *w != "4th"
            })
            .collect();
        if sig_tokens.is_empty() {
            norm_title.contains(nt)
        } else {
            let hits = sig_tokens
                .iter()
                .filter(|w| norm_title.contains(**w))
                .count();
            hits * 2 >= sig_tokens.len().max(1)
        }
    })
}

pub async fn search_nyaa_for_lang(
    client: &Client,
    query: &str,
    preferred_only: bool,
    lang: &str,
) -> AppResult<NyaaSearchResponse> {
    let prefer_en = lang.to_ascii_lowercase().starts_with("en");
    let clean = query.trim().to_string();
    if clean.len() < 2 {
        return Ok(NyaaSearchResponse {
            query: clean,
            mal_comparison: None,
            items: Vec::new(),
            pt_br_count: 0,
            max_seeders: 0,
            fallback_all_languages: false,
        });
    }

    let expected_season = extract_expected_season(&clean);
    let short_query = clean
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");

    let (mal_candidates, mal_comp) = tokio::join!(
        resolve_bilingual_titles(client, &short_query),
        fetch_mal_completeness(client, &short_query)
    );
    let mut base_terms = expand_search_terms(&clean, &mal_candidates);
    if let Some(ref mc) = mal_comp {
        if !base_terms
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&mc.title_romaji))
        {
            base_terms.insert(0, mc.title_romaji.clone());
        }
        if let Some(ref en) = mc.title_english
            && !base_terms.iter().any(|t| t.eq_ignore_ascii_case(en))
        {
            base_terms.insert(1.min(base_terms.len()), en.clone());
        }
        for syn in &mc.synonyms {
            if syn.len() >= 3 && !base_terms.iter().any(|t| t.eq_ignore_ascii_case(syn)) {
                base_terms.push(syn.clone());
            }
        }
    }

    let primary = if prefer_en {
        mal_comp
            .as_ref()
            .and_then(|mc| mc.title_english.clone())
            .filter(|s| s.len() >= 3)
            .or_else(|| base_terms.first().cloned())
            .unwrap_or_else(|| clean.clone())
    } else {
        base_terms.first().cloned().unwrap_or_else(|| clean.clone())
    };
    let secondary = base_terms
        .iter()
        .find(|t| !t.eq_ignore_ascii_case(&primary))
        .cloned();
    let short_synonym = mal_comp.as_ref().and_then(|mc| {
        mc.synonyms
            .iter()
            .find(|s| s.split_whitespace().count() <= 2 && s.len() >= 4)
            .cloned()
    });

    let q_hevc = format!("{primary} 1080p HEVC");
    let q_batch = format!("{primary} batch");
    let q_third = if prefer_en {
        format!("{primary} Dual Audio")
    } else {
        format!("{primary} multi-subs")
    };

    let (nyaa_hevc, nyaa_batch, nyaa_third, nyaa_raw, neko_p1, neko_p2, extra_alias) = tokio::join!(
        fetch_nyaa_query(client, &q_hevc, prefer_en),
        fetch_nyaa_query(client, &q_batch, prefer_en),
        fetch_nyaa_query(client, &q_third, prefer_en),
        fetch_nyaa_query(client, &primary, prefer_en),
        fetch_nekobt_query(client, &primary, 0, prefer_en),
        fetch_nekobt_query(client, &primary, 100, prefer_en),
        async {
            let mut v = Vec::new();
            if let Some(sec) = &secondary {
                let (a, b) = tokio::join!(
                    fetch_nyaa_query(client, sec, prefer_en),
                    fetch_nekobt_query(client, sec, 0, prefer_en)
                );
                v.extend(a);
                v.extend(b);
            }
            if let Some(syn) = &short_synonym {
                let (c, d) = tokio::join!(
                    fetch_nyaa_query(client, syn, prefer_en),
                    fetch_nekobt_query(client, syn, 0, prefer_en)
                );
                v.extend(c);
                v.extend(d);
            }
            v
        }
    );

    let norm_targets: Vec<String> = base_terms
        .iter()
        .map(|t| normalize_search_text(t))
        .filter(|t| t.len() >= 2)
        .collect();

    let mut dedup: HashMap<String, ExternalTorrentItem> = HashMap::new();
    for item in nyaa_hevc
        .into_iter()
        .chain(nyaa_batch)
        .chain(nyaa_third)
        .chain(neko_p1)
        .chain(neko_p2)
        .chain(nyaa_raw)
        .chain(extra_alias)
    {
        if !is_title_relevant_and_compatible(&clean, expected_season, &norm_targets, &item) {
            continue;
        }
        merge_torrent_item(&mut dedup, item);
    }

    let mut all_items: Vec<ExternalTorrentItem> = dedup.into_values().collect();
    let pt_br_count = all_items.iter().filter(|i| i.is_pt_br).count();

    let mut fallback_all_languages = false;
    if preferred_only {
        if pt_br_count > 0 {
            all_items.retain(|i| i.is_pt_br);
        } else {
            fallback_all_languages = !all_items.is_empty();
        }
    }

    // Sort strictly by: target language verified -> active seeders -> EN Dub/Dual bonus (in EN mode) + Quality Preference (1080p HEVC > 1080p > 720p) -> Seeders!
    all_items.sort_by(|a, b| {
        let mut qa = score_video_quality_preference(&a.title, &a.codec_tag);
        let mut qb = score_video_quality_preference(&b.title, &b.codec_tag);
        if prefer_en {
            if a.is_dubbed {
                qa += 180;
            }
            if b.is_dubbed {
                qb += 180;
            }
        }
        let alive_a = a.seeders > 0;
        let alive_b = b.seeders > 0;
        b.is_pt_br
            .cmp(&a.is_pt_br)
            .then_with(|| alive_b.cmp(&alive_a))
            .then_with(|| qb.cmp(&qa))
            .then_with(|| b.seeders.cmp(&a.seeders))
            .then_with(|| b.leechers.cmp(&a.leechers))
    });

    all_items.truncate(160);
    let max_seeders = all_items.iter().map(|i| i.seeders).max().unwrap_or(0);

    Ok(NyaaSearchResponse {
        query: clean,
        mal_comparison: mal_comp,
        items: all_items,
        pt_br_count,
        max_seeders,
        fallback_all_languages,
    })
}

/// Candidate ranking key for picking the single best release of an episode:
/// 1. Target language verified (`is_pt_br` = PT-BR in PT mode, EN Dub/Sub in EN mode)
/// 2. Has active seeders (`seeders >= 1`)
/// 3. Codec/resolution tier (`1080p HEVC` [450] > `1080p` normal [320] > `720p` [110]) + EN Dub/Dual boost (+180 in EN mode)
/// 4. Higher seeders count
fn episode_candidate_rank_for_lang(
    item: &ExternalTorrentItem,
    preferred_codec: Option<&str>,
    prefer_en: bool,
) -> (bool, bool, i32, u32) {
    let mut q_score = score_video_quality_preference(&item.title, &item.codec_tag);
    if prefer_en && item.is_dubbed {
        q_score += 180;
    }
    if let Some(pref) = preferred_codec
        && pref != "Todos"
        && pref != "All"
        && item.codec_tag.to_ascii_lowercase().contains(&pref.to_ascii_lowercase())
    {
        q_score += 200;
    }
    (item.is_pt_br, item.seeders >= 1, q_score, item.seeders)
}

#[cfg(test)]
fn episode_candidate_rank(item: &ExternalTorrentItem, preferred_codec: Option<&str>) -> (bool, bool, i32, u32) {
    episode_candidate_rank_for_lang(item, preferred_codec, false)
}

#[allow(clippy::too_many_arguments)]
pub async fn build_smart_anime_download_plan_for_lang(
    app: Option<&tauri::AppHandle>,
    client: &Client,
    store: Option<&Arc<Mutex<CatalogStore>>>,
    resolver: Option<&Arc<ShortlinkResolver>>,
    detail: Option<&AnimeDetail>,
    fallback_title: &str,
    preferred_codec: Option<&str>,
    target_anime_folder: Option<&Path>,
    already_queued_eps: &BTreeSet<u32>,
    lang: &str,
) -> AppResult<SmartPlanReport> {
    let prefer_en = lang.to_ascii_lowercase().starts_with("en");
    let anime_title = fallback_title.trim();
    let expected_season = extract_expected_season(anime_title);

    // 1. Detect episodes already on disk + already queued in TorrentEngine
    let mut on_disk = target_anime_folder
        .map(|dir| scan_downloaded_episodes_in_dir(dir, expected_season))
        .unwrap_or_default();
    let already_on_disk_vec: Vec<u32> = on_disk.iter().copied().collect();
    for &q_ep in already_queued_eps {
        on_disk.insert(q_ep);
    }

    // 2. Search Nyaa + NekoBT (multi-alias) + MAL completeness
    let nyaa_res = search_nyaa_for_lang(client, anime_title, true, lang).await?;
    let mut pool = nyaa_res.items;

    // Build full multi-language target set (Romaji + English + Synonyms + DarkMahou altTitles) so NO valid episode is ever filtered out!
    let mut all_aliases: Vec<String> = vec![anime_title.to_string()];
    if let Some(ref mc) = nyaa_res.mal_comparison {
        all_aliases.push(mc.title_romaji.clone());
        if let Some(ref en) = mc.title_english {
            all_aliases.push(en.clone());
        }
        for syn in &mc.synonyms {
            all_aliases.push(syn.clone());
        }
    }
    if let Some(d) = detail {
        all_aliases.push(d.title.clone());
        if let Some(ref en) = d.english_title {
            all_aliases.push(en.clone());
        }
        for alt in &d.alt_titles {
            all_aliases.push(alt.clone());
        }
    }
    let norm_targets: Vec<String> = all_aliases
        .iter()
        .map(|s| normalize_search_text(s))
        .filter(|s| s.len() >= 2)
        .collect();

    let english_alias = nyaa_res
        .mal_comparison
        .as_ref()
        .and_then(|mc| mc.title_english.clone())
        .or_else(|| detail.and_then(|d| d.english_title.clone()));

    // 3. Determine aired episode ceiling so far
    let mal_aired = nyaa_res.mal_comparison.as_ref().and_then(|mc| {
        if let Some(next_ep) = mc.next_episode {
            next_ep.checked_sub(1).filter(|&n| n > 0)
        } else {
            mc.total_episodes
        }
    });
    let dm_max_ep = detail
        .and_then(|d| d.episodes.iter().filter_map(|e| e.episode_number).max())
        .unwrap_or(0);
    let torrent_max_single_ep = pool
        .iter()
        .filter_map(|i| i.episode_number)
        .filter(|&ep| ep <= 2000)
        .max()
        .unwrap_or(0);
    let torrent_max_range_ep = pool
        .iter()
        .filter_map(|i| i.range_end)
        .filter(|&ep| ep <= 2000)
        .max()
        .unwrap_or(0);

    let max_expected_ep = mal_aired
        .unwrap_or(0)
        .max(dm_max_ep)
        .max(torrent_max_single_ep)
        .max(torrent_max_range_ep);

    if max_expected_ep > 0 && (1..=max_expected_ep).all(|ep| on_disk.contains(&ep)) {
        return Ok(SmartPlanReport {
            plans: Vec::new(),
            already_on_disk: already_on_disk_vec,
        });
    }

    let mut covered = on_disk.clone();
    let mut plans: Vec<QueuedEpisodePlan> = Vec::new();

    // 4. True Full-Season Batch (when folder is empty and anime is finished, preferring 1080p HEVC -> 1080p!)
    let is_finished = nyaa_res
        .mal_comparison
        .as_ref()
        .is_some_and(|m| m.status_pt == "Completo");

    if covered.is_empty() && is_finished {
        let best_full_batch = pool
            .iter()
            .filter(|i| {
                i.is_batch
                    && i.episode_number.is_none()
                    && i.seeders >= 1
                    && match (i.range_start, i.range_end, max_expected_ep) {
                        (Some(a), Some(b), exp) if exp > 0 => {
                            a == 1 && (b + 2 >= exp || (b - a + 1) * 10 >= exp * 8)
                        }
                        (None, None, _) => true,
                        _ => false,
                    }
            })
            .max_by_key(|i| episode_candidate_rank_for_lang(i, preferred_codec, prefer_en));

        if let Some(batch) = best_full_batch {
            plans.push(QueuedEpisodePlan {
                sort_order: 1,
                episode_number: None,
                label: if prefer_en {
                    format!("Full Season · {}", batch.codec_tag)
                } else {
                    format!("Temporada Completa · {}", batch.codec_tag)
                },
                magnet_uri: batch.magnet_uri.clone(),
                seeders: batch.seeders,
                pt_status: batch.pt_status.clone(),
            });
            return Ok(SmartPlanReport {
                plans,
                already_on_disk: already_on_disk_vec,
            });
        }
    }

    // 5. Long-running Range(a, b) packs (preferring 1080p HEVC -> 1080p!)
    let mut range_candidates: Vec<ExternalTorrentItem> = pool
        .iter()
        .filter(|i| i.range_start.is_some() && i.range_end.is_some() && i.seeders >= 1)
        .cloned()
        .collect();
    range_candidates.sort_by(|a, b| {
        let span_a = a.range_end.unwrap_or(0).saturating_sub(a.range_start.unwrap_or(0));
        let span_b = b.range_end.unwrap_or(0).saturating_sub(b.range_start.unwrap_or(0));
        let mut qa = score_video_quality_preference(&a.title, &a.codec_tag);
        let mut qb = score_video_quality_preference(&b.title, &b.codec_tag);
        if prefer_en {
            if a.is_dubbed {
                qa += 180;
            }
            if b.is_dubbed {
                qb += 180;
            }
        }
        b.is_pt_br
            .cmp(&a.is_pt_br)
            .then_with(|| span_b.cmp(&span_a))
            .then_with(|| qb.cmp(&qa))
            .then_with(|| b.seeders.cmp(&a.seeders))
    });

    for rc in range_candidates {
        let (Some(a), Some(b)) = (rc.range_start, rc.range_end) else {
            continue;
        };
        let total_span = (b - a + 1) as usize;
        let missing_in_span = (a..=b).filter(|ep| !covered.contains(ep)).count();
        if total_span >= 4 && missing_in_span * 4 >= total_span * 3 {
            for ep in a..=b {
                covered.insert(ep);
            }
            plans.push(QueuedEpisodePlan {
                sort_order: a,
                episode_number: Some(a),
                label: if prefer_en {
                    format!("Episodes {a:02}–{b:02} · {}", rc.codec_tag)
                } else {
                    format!("Episódios {a:02} a {b:02} · {}", rc.codec_tag)
                },
                magnet_uri: rc.magnet_uri,
                seeders: rc.seeders,
                pt_status: rc.pt_status,
            });
        }
    }

    // 6. Multi-Alias Targeted Gap-Filler Search across ALL missing episodes!
    //    Checks both Romaji and English titles so episodes uploaded as e.g. "The Apothecary Diaries S03E02"
    //    or "Overgeared S01E03" are never skipped!
    if max_expected_ep > 0 && max_expected_ep <= 120 {
        let have_pt_hevc_or_1080: BTreeSet<u32> = pool
            .iter()
            .filter(|i| i.is_pt_br && i.seeders >= 1 && score_video_quality_preference(&i.title, &i.codec_tag) >= 300)
            .filter_map(|i| i.episode_number)
            .collect();

        let gap_eps: Vec<u32> = (1..=max_expected_ep)
            .filter(|ep| !covered.contains(ep) && !have_pt_hevc_or_1080.contains(ep))
            .collect();

        let base_romaji = anime_title
            .replace("3rd Season", "")
            .replace("2nd Season", "")
            .replace("4th Season", "")
            .trim()
            .to_string();
        let short_romaji: String = base_romaji
            .split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ");

        for chunk in gap_eps.chunks(8) {
            let chunk_futs = chunk.iter().map(|&ep| {
                let http = client.clone();
                let q_neko_rom = format!("{short_romaji} {ep:02}");
                let q_nyaa_rom = match expected_season {
                    Some(s) => format!("{short_romaji} S{s:02}E{ep:02}"),
                    None => format!("{short_romaji} - {ep:02}"),
                };
                let q_en = english_alias.as_ref().map(|en| {
                    let clean_en = en
                        .replace("Season 3", "")
                        .replace("Season 2", "")
                        .trim()
                        .to_string();
                    match expected_season {
                        Some(s) => format!("{clean_en} S{s:02}E{ep:02}"),
                        None => format!("{clean_en} S01E{ep:02}"),
                    }
                });

                async move {
                    let (r1, r2, r3) = tokio::join!(
                        fetch_nekobt_query(&http, &q_neko_rom, 0, prefer_en),
                        fetch_nyaa_query(&http, &q_nyaa_rom, prefer_en),
                        async {
                            if let Some(qe) = q_en {
                                let (a, b) = tokio::join!(
                                    fetch_nekobt_query(&http, &qe, 0, prefer_en),
                                    fetch_nyaa_query(&http, &qe, prefer_en)
                                );
                                let mut m = a;
                                m.extend(b);
                                m
                            } else {
                                Vec::new()
                            }
                        }
                    );
                    let mut v = r1;
                    v.extend(r2);
                    v.extend(r3);
                    v
                }
            });

            for batch in futures::future::join_all(chunk_futs).await {
                for item in batch {
                    if is_title_relevant_and_compatible(
                        anime_title,
                        expected_season,
                        &norm_targets,
                        &item,
                    ) {
                        pool.push(item);
                    }
                }
            }
        }
    }

    // 7. Pick single best release per missing episode: strictly `1080p HEVC` -> `1080p` normal -> fallback!
    let mut best_by_ep: HashMap<u32, (ExternalTorrentItem, QueuedEpisodePlan)> = HashMap::new();

    for item in &pool {
        let Some(ep_num) = item.episode_number else {
            continue;
        };
        if covered.contains(&ep_num) {
            continue;
        }
        let cand_rank = episode_candidate_rank_for_lang(item, preferred_codec, prefer_en);
        let should_take = match best_by_ep.get(&ep_num) {
            None => true,
            Some((cur_item, _)) => {
                cand_rank > episode_candidate_rank_for_lang(cur_item, preferred_codec, prefer_en)
            }
        };

        if should_take {
            best_by_ep.insert(
                ep_num,
                (
                    item.clone(),
                    QueuedEpisodePlan {
                        sort_order: ep_num,
                        episode_number: Some(ep_num),
                        label: if prefer_en {
                            format!("Episode {ep_num:02} · {}", item.codec_tag)
                        } else {
                            format!("Episódio {ep_num:02} · {}", item.codec_tag)
                        },
                        magnet_uri: item.magnet_uri.clone(),
                        seeders: item.seeders,
                        pt_status: item.pt_status.clone(),
                    },
                ),
            );
        }
    }

    // 8. In PT-BR mode, also check DarkMahou episodes (prioritizing 1080p HEVC -> 1080p).
    //    In English mode, skip PT-BR-only DarkMahou encodes so downloads stay English Dub/Sub!
    if !prefer_en && let Some(d) = detail {
        for group in &d.episodes {
            let Some(ep_num) = group.episode_number else {
                continue;
            };
            if covered.contains(&ep_num) {
                continue;
            }

            let has_pt_hevc_already = best_by_ep.get(&ep_num).is_some_and(|(it, _)| {
                it.is_pt_br
                    && it.seeders >= 2
                    && score_video_quality_preference(&it.title, &it.codec_tag) >= 410
            });
            let has_pt_1080_already = best_by_ep.get(&ep_num).is_some_and(|(it, _)| {
                it.is_pt_br
                    && it.seeders >= 2
                    && score_video_quality_preference(&it.title, &it.codec_tag) >= 300
            });

            // Sort DarkMahou links strictly: 1080p HEVC first -> 1080p normal second!
            let mut sorted_links: Vec<_> = group.links.iter().collect();
            sorted_links.sort_by_key(|l| {
                std::cmp::Reverse(score_video_quality_preference(&l.label, &l.codec_tag))
            });

            // If we already have PT-BR 1080p HEVC from Nyaa/NekoBT, no need to touch DarkMahou
            if has_pt_hevc_already {
                continue;
            }
            // If we already have PT-BR 1080p normal from Nyaa/NekoBT, only upgrade if DarkMahou has cached 1080p HEVC
            if has_pt_1080_already
                && !sorted_links.iter().any(|l| {
                    (l.saved_magnet.is_some() || l.is_magnet)
                        && score_video_quality_preference(&l.label, &l.codec_tag) >= 410
                })
            {
                continue;
            }

            if let Some(ready_link) = sorted_links
                .iter()
                .copied()
                .find(|l| l.saved_magnet.is_some() || l.is_magnet)
            {
                let raw_mag = ready_link
                    .saved_magnet
                    .as_deref()
                    .unwrap_or(&ready_link.url);
                let codec_lbl = format_detailed_codec_label(&ready_link.label, &ready_link.codec_tag);
                let fake_ext = ExternalTorrentItem {
                    id: ready_link.link_id.clone(),
                    source: "DarkMahou".to_string(),
                    title: ready_link.label.clone(),
                    magnet_uri: raw_mag.to_string(),
                    torrent_url: None,
                    view_url: None,
                    info_hash: String::new(),
                    size_label: String::new(),
                    seeders: 5,
                    leechers: 0,
                    downloads: 0,
                    pt_status: "Legendado PT-BR".to_string(),
                    is_pt_br: true,
                    is_dubbed: false,
                    is_batch: false,
                    episode_number: Some(ep_num),
                    range_start: None,
                    range_end: None,
                    detected_season: expected_season,
                    codec_tag: codec_lbl.clone(),
                    pub_date: None,
                };
                best_by_ep.insert(
                    ep_num,
                    (
                        fake_ext,
                        QueuedEpisodePlan {
                            sort_order: ep_num,
                            episode_number: Some(ep_num),
                            label: format!("Episódio {ep_num:02} · {codec_lbl}"),
                            magnet_uri: enrich_existing_magnet_with_trackers(raw_mag),
                            seeders: 5,
                            pt_status: "Legendado PT-BR".to_string(),
                        },
                    ),
                );
            } else if !best_by_ep.contains_key(&ep_num)
                && let (Some(st), Some(res_engine)) = (store, resolver)
                && let Some(best_short) = sorted_links.first().copied()
                && let Ok(bypassed) = res_engine
                    .resolve(app, st, &best_short.url, Some(&best_short.link_id))
                    .await
            {
                let codec_lbl =
                    format_detailed_codec_label(&best_short.label, &best_short.codec_tag);
                let fake_ext = ExternalTorrentItem {
                    id: best_short.link_id.clone(),
                    source: "DarkMahou".to_string(),
                    title: best_short.label.clone(),
                    magnet_uri: bypassed.magnet_uri.clone(),
                    torrent_url: None,
                    view_url: None,
                    info_hash: String::new(),
                    size_label: String::new(),
                    seeders: 5,
                    leechers: 0,
                    downloads: 0,
                    pt_status: "Legendado PT-BR".to_string(),
                    is_pt_br: true,
                    is_dubbed: false,
                    is_batch: false,
                    episode_number: Some(ep_num),
                    range_start: None,
                    range_end: None,
                    detected_season: expected_season,
                    codec_tag: codec_lbl.clone(),
                    pub_date: None,
                };
                best_by_ep.insert(
                    ep_num,
                    (
                        fake_ext,
                        QueuedEpisodePlan {
                            sort_order: ep_num,
                            episode_number: Some(ep_num),
                            label: format!("Episódio {ep_num:02} · {codec_lbl}"),
                            magnet_uri: enrich_existing_magnet_with_trackers(&bypassed.magnet_uri),
                            seeders: 5,
                            pt_status: "Legendado PT-BR".to_string(),
                        },
                    ),
                );
            }
        }
    }

    plans.extend(best_by_ep.into_values().map(|(_, p)| p));

    if plans.is_empty()
        && covered.is_empty()
        && let Some(top) = pool.first()
    {
        plans.push(QueuedEpisodePlan {
            sort_order: 1,
            episode_number: None,
            label: top.title.clone(),
            magnet_uri: top.magnet_uri.clone(),
            seeders: top.seeders,
            pt_status: top.pt_status.clone(),
        });
    }

    plans.sort_by_key(|p| p.sort_order);

    Ok(SmartPlanReport {
        plans,
        already_on_disk: already_on_disk_vec,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_ptbr_should_detect_dub_sub_and_reject_french_only() {
        let (_, is_pt, is_dub) = classify_ptbr_release(
            "[IceBlue] Naruto [DUAL][PT-BR] (Dublado) (Batch)",
            None,
            None,
        );
        assert!(is_pt);
        assert!(is_dub);

        let (_, is_pt_fr, _) = classify_ptbr_release(
            "The Apothecary Diaries S03E06 MULTi AD 1080p Tsundere-Raws (VOSTFR)",
            None,
            Some("fr-fr"),
        );
        assert!(!is_pt_fr);
    }

    #[test]
    fn hevc_1080p_must_always_rank_higher_than_normal_1080p() {
        let hevc = ExternalTorrentItem {
            id: "1".into(),
            source: "NekoBT".into(),
            title: "[Erai-raws] Kusuriya 3rd Season - 09 [1080p CR WEBRip HEVC AAC][MultiSub]".into(),
            magnet_uri: "magnet:?xt=urn:btih:1111111111111111111111111111111111111111".into(),
            torrent_url: None,
            view_url: None,
            info_hash: "1111111111111111111111111111111111111111".into(),
            size_label: "350 MiB".into(),
            seeders: 45,
            leechers: 2,
            downloads: 100,
            pt_status: "Legendado PT-BR".into(),
            is_pt_br: true,
            is_dubbed: false,
            is_batch: false,
            episode_number: Some(9),
            range_start: None,
            range_end: None,
            detected_season: Some(3),
            codec_tag: "1080p HEVC".into(),
            pub_date: None,
        };
        let avc = ExternalTorrentItem {
            seeders: 180, // even with more seeders, 1080p HEVC wins when HEVC has active seeders!
            title: "[Erai-raws] Kusuriya 3rd Season - 09 [1080p CR WEB-DL AVC AAC][MultiSub]".into(),
            codec_tag: "1080p".into(),
            ..hevc.clone()
        };
        assert!(episode_candidate_rank(&hevc, None) > episode_candidate_rank(&avc, None));
    }

    #[test]
    fn english_mode_classifies_and_prioritizes_en_dub_and_en_sub() {
        let (lbl_dub, is_en_dub, is_dubbed) = classify_english_release(
            "[Judas] Frieren - 01 [1080p HEVC Dual Audio]",
            None,
            None,
        );
        assert_eq!(lbl_dub, "EN Dub / Dual Audio");
        assert!(is_en_dub);
        assert!(is_dubbed);

        let (lbl_sub, is_en_sub, is_sub_dub) = classify_english_release(
            "[SubsPlease] Dandadan - 05 (1080p) [ABC123].mkv",
            None,
            None,
        );
        assert_eq!(lbl_sub, "English Sub");
        assert!(is_en_sub);
        assert!(!is_sub_dub);

        let (_, is_fr_en, _) = classify_english_release(
            "Dandadan S01E05 VOSTFR 1080p",
            None,
            Some("fr-fr"),
        );
        assert!(!is_fr_en);

        let dual_item = ExternalTorrentItem {
            id: "d".into(),
            source: "Nyaa.si".into(),
            title: "[Judas] Frieren - 01 [1080p Dual Audio]".into(),
            magnet_uri: "magnet:?xt=urn:btih:2222222222222222222222222222222222222222".into(),
            torrent_url: None,
            view_url: None,
            info_hash: "2222222222222222222222222222222222222222".into(),
            size_label: "420 MiB".into(),
            seeders: 40,
            leechers: 1,
            downloads: 200,
            pt_status: "EN Dub / Dual Audio".into(),
            is_pt_br: true,
            is_dubbed: true,
            is_batch: false,
            episode_number: Some(1),
            range_start: None,
            range_end: None,
            detected_season: Some(1),
            codec_tag: "1080p".into(),
            pub_date: None,
        };
        let sub_hevc = ExternalTorrentItem {
            id: "s".into(),
            title: "[SubsPlease] Frieren - 01 [1080p HEVC]".into(),
            pt_status: "English Sub".into(),
            is_dubbed: false,
            seeders: 200,
            codec_tag: "1080p HEVC".into(),
            ..dual_item.clone()
        };
        assert!(
            episode_candidate_rank_for_lang(&dual_item, None, true)
                > episode_candidate_rank_for_lang(&sub_hevc, None, true)
        );
    }

    #[test]
    fn normalizes_dirty_scraped_magnets_and_base32_hashes_cleanly() {
        // Redirect wrapper + &amp; + spaces + accented characters + unescaped %
        let dirty = "https://tracker.site/go?m=magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&amp;dn=Orgulho e Preconceito 1ª Temporada 100% Dublado&amp;tr=udp://tracker.opentrackr.org:1337/announce";
        let clean = normalize_valid_magnet_uri(dirty).expect("must normalize dirty magnet");
        assert!(clean.starts_with("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn="));
        assert!(!clean.contains(' '));
        assert!(!clean.contains("&amp;"));

        // 32-char Base32 info_hash -> canonical 40-char hex
        let base32_mag = "magnet:?xt=urn:btih:MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U&dn=Movie";
        let clean_b32 = normalize_valid_magnet_uri(base32_mag).expect("must decode base32");
        assert!(clean_b32.starts_with("magnet:?xt=urn:btih:"));
        let hash = clean_b32
            .strip_prefix("magnet:?xt=urn:btih:")
            .unwrap()
            .split('&')
            .next()
            .unwrap();
        assert_eq!(hash.len(), 40);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));

        // Non-magnet or truncated hash must cleanly return None
        assert!(normalize_valid_magnet_uri("https://example.com/movie-page").is_none());
        assert!(normalize_valid_magnet_uri("magnet:?xt=urn:btih:12345").is_none());
    }
}

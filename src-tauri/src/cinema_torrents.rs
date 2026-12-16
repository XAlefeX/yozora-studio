use reqwest::Client;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

use crate::episode_matcher::{EpisodeKind, extract_expected_season, parse_torrent_release};
use crate::mal::normalize_search_text;
use crate::nyaa::build_boosted_magnet;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SOURCE_DEADLINE: Duration = Duration::from_millis(4200);
/// Sites brasileiros (fonte principal de dublado/dual áudio): busca + página do post são
/// dois pedidos e passam fácil de 4 s em séries longas.
const BR_SOURCE_DEADLINE: Duration = Duration::from_millis(8000);
const TORRENT_CACHE_TTL: Duration = Duration::from_secs(5 * 60);

type TorrentCacheMap = Mutex<HashMap<String, (Instant, Vec<CinemaTorrentItem>)>>;

fn torrent_cache() -> &'static TorrentCacheMap {
    static CACHE: OnceLock<TorrentCacheMap> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_cinema_torrents_cached(
    imdb_id: &str,
    media_type: &str,
    season: Option<u32>,
    episode: Option<u32>,
    lang: &str,
) -> bool {
    let norm_lang = if lang.eq_ignore_ascii_case("en") { "en" } else { "pt-BR" };
    let key = format!("{imdb_id}:{media_type}:{season:?}:{episode:?}:{norm_lang}");
    torrent_cache()
        .lock()
        .ok()
        .and_then(|g| g.get(&key).map(|(ts, _)| ts.elapsed() < TORRENT_CACHE_TTL))
        .unwrap_or(false)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CinemaTorrentItem {
    pub id: String,
    pub source: String,
    pub title: String,
    pub magnet_uri: String,
    pub info_hash: String,
    pub size_label: String,
    pub seeders: u32,
    /// "excellent" | "good" | "cam"
    pub quality_tier: String,
    pub quality_label: String,
    pub quality_badge_pt: String,
    pub quality_badge_en: String,
    pub is_cam_or_low_quality: bool,
    /// "dual" | "dubbed" | "subbed" | "original"
    pub audio_kind: String,
    pub audio_label_pt: String,
    pub audio_label_en: String,
    pub is_dubbed_or_dual: bool,
    pub needs_external_subtitle: bool,
    pub codec_tag: String,
    pub detected_season: Option<u32>,
    pub detected_episode: Option<u32>,
    pub is_season_pack: bool,
    pub season_badge_pt: Option<String>,
    pub season_badge_en: Option<String>,
    pub page_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct QualityClassification {
    pub tier: String,
    pub label: String,
    pub badge_pt: String,
    pub badge_en: String,
    pub is_cam: bool,
    pub codec_tag: String,
    pub rank_score: i32,
}

#[derive(Debug, Clone)]
pub struct AudioClassification {
    pub kind: String,
    pub label_pt: String,
    pub label_en: String,
    pub is_dubbed_or_dual: bool,
    pub needs_external_subtitle: bool,
    pub rank_score: i32,
}

fn has_word_token(low: &str, token: &str) -> bool {
    low.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == token)
}

/// Rigorously verifies whether a movie/series release is Official HD/4K quality or CAM/TS/Cinema rip.
pub fn classify_cinema_quality(title: &str, extra_hint: &str) -> QualityClassification {
    let combined = format!("{title} {extra_hint}");
    let low = combined.to_ascii_lowercase();

    let is_cam = low.contains("hdcam")
        || low.contains("camrip")
        || low.contains("hd-ts")
        || low.contains("hdts")
        || low.contains("telesync")
        || low.contains("telecine")
        || low.contains("hdtc")
        || low.contains("dvdscr")
        || low.contains("screener")
        || low.contains("gravado no cinema")
        || low.contains("cam / cinema")
        || low.contains("hcsub")
        || low.contains("hc-sub")
        || has_word_token(&low, "cam")
        || has_word_token(&low, "ts")
        || has_word_token(&low, "tc")
        || has_word_token(&low, "r5")
        || has_word_token(&low, "r6")
        || has_word_token(&low, "scr");

    let is_hevc = low.contains("hevc")
        || low.contains("x265")
        || low.contains("h.265")
        || low.contains("h265")
        || low.contains("hvenc");
    let is_4k = low.contains("2160p") || low.contains("4k") || low.contains("uhd");
    let is_1080 = low.contains("1080p") || low.contains("1080i") || low.contains("full hd");
    let is_720 = low.contains("720p");
    let is_bluray = low.contains("bluray")
        || low.contains("blu-ray")
        || low.contains("bdrip")
        || low.contains("brrip")
        || low.contains("remux");
    let is_webdl = low.contains("web-dl") || low.contains("webdl");
    let is_webrip = low.contains("webrip") || low.contains("web-rip");

    let source_tag = if is_bluray {
        "BluRay"
    } else if is_webdl {
        "WEB-DL"
    } else if is_webrip {
        "WEBRip"
    } else {
        ""
    };

    if is_cam {
        let cam_kind = if low.contains("hdts") || low.contains("telesync") || has_word_token(&low, "ts") {
            "HDTS / Telesync"
        } else if low.contains("dvdscr") || low.contains("screener") {
            "Screener"
        } else {
            "CAM / HDCAM"
        };
        return QualityClassification {
            tier: "cam".to_string(),
            label: cam_kind.to_string(),
            badge_pt: format!("CAM / Cinema ({cam_kind})"),
            badge_en: format!("CAM / Low Quality ({cam_kind})"),
            is_cam: true,
            codec_tag: "CAM".to_string(),
            rank_score: -500,
        };
    }

    if is_4k {
        let label = match (source_tag.is_empty(), is_hevc) {
            (false, true) => format!("4K UHD {source_tag} HEVC"),
            (false, false) => format!("4K UHD {source_tag}"),
            (true, true) => "4K UHD HEVC".to_string(),
            (true, false) => "4K UHD".to_string(),
        };
        return QualityClassification {
            tier: "excellent".to_string(),
            label,
            badge_pt: "Qualidade Excelente · 4K Oficial".to_string(),
            badge_en: "Official 4K UHD".to_string(),
            is_cam: false,
            codec_tag: "4K".to_string(),
            rank_score: if is_hevc { 520 } else { 490 },
        };
    }

    if is_1080 && is_hevc {
        let label = if source_tag.is_empty() {
            "1080p HEVC".to_string()
        } else {
            format!("1080p {source_tag} HEVC")
        };
        return QualityClassification {
            tier: "excellent".to_string(),
            label,
            badge_pt: "Qualidade Boa · 1080p HEVC".to_string(),
            badge_en: "Verified 1080p HEVC".to_string(),
            is_cam: false,
            codec_tag: "1080p HEVC".to_string(),
            rank_score: if is_bluray { 470 } else { 450 },
        };
    }

    if is_1080 {
        let label = if source_tag.is_empty() {
            "1080p Full HD".to_string()
        } else {
            format!("1080p {source_tag}")
        };
        return QualityClassification {
            tier: "good".to_string(),
            label,
            badge_pt: "Qualidade Boa · Full HD".to_string(),
            badge_en: "Verified 1080p HD".to_string(),
            is_cam: false,
            codec_tag: "1080p".to_string(),
            rank_score: if is_bluray { 390 } else { 360 },
        };
    }

    if is_720 {
        let label = if source_tag.is_empty() {
            "720p HD".to_string()
        } else {
            format!("720p {source_tag}")
        };
        return QualityClassification {
            tier: "good".to_string(),
            label,
            badge_pt: "Qualidade HD · 720p".to_string(),
            badge_en: "Verified 720p HD".to_string(),
            is_cam: false,
            codec_tag: "720p".to_string(),
            rank_score: 210,
        };
    }

    if is_bluray || is_webdl || is_webrip {
        return QualityClassification {
            tier: "good".to_string(),
            label: source_tag.to_string(),
            badge_pt: format!("Qualidade Boa · {source_tag}"),
            badge_en: format!("Official {source_tag}"),
            is_cam: false,
            codec_tag: source_tag.to_string(),
            rank_score: 260,
        };
    }

    QualityClassification {
        tier: "good".to_string(),
        label: "HD".to_string(),
        badge_pt: "Qualidade Padrão".to_string(),
        badge_en: "Standard HD".to_string(),
        is_cam: false,
        codec_tag: "HD".to_string(),
        rank_score: 120,
    }
}

/// Detects whether a movie/series torrent has PT-BR audio (Dual/Dublado/Nacional) or foreign audio needing automatic PT-BR `.srt`.
pub fn classify_cinema_audio(
    title: &str,
    extra_hint: &str,
    source_is_br_site: bool,
) -> AudioClassification {
    let combined = format!("{title} {extra_hint}");
    let low = combined.to_ascii_lowercase();

    let is_hindi_only_dual = (low.contains("hindi") || low.contains("tamil") || low.contains("telugu"))
        && !low.contains("pt")
        && !low.contains("por")
        && !low.contains("dublado")
        && !combined.contains("🇧🇷");

    // 🇵🇹 = áudio em português no Torrentio (ele usa essa bandeira também para o PT-BR)
    let has_br_flag = combined.contains("🇧🇷")
        || combined.contains("🇵🇹")
        || low.contains("pt-br")
        || low.contains("ptbr")
        || low.contains("portugues")
        || low.contains("português")
        || low.contains("dublado")
        || low.contains("dublada")
        || low.contains("nacional")
        || low.contains("bludv")
        || low.contains("comando")
        || low.contains("lapumia")
        || low.contains("starckfilmes")
        || low.contains("vacatorrent")
        || low.contains("redecanais")
        || low.contains("baixetorrent")
        || low.contains("apachetorrents");

    let has_dual_word = (low.contains("dual áudio")
        || low.contains("dual audio")
        || low.contains("dual-audio")
        || low.contains("dual.audio")
        || has_word_token(&low, "dual"))
        && !is_hindi_only_dual;

    let explicit_legendado = low.contains("legendado")
        || low.contains("legendada")
        || low.contains("leg pt")
        || low.contains("leg.pt");

    if has_dual_word && (has_br_flag || source_is_br_site) {
        return AudioClassification {
            kind: "dual".to_string(),
            label_pt: "Dual Áudio (PT-BR + Original)".to_string(),
            label_en: "Dual Audio (PT-BR + EN)".to_string(),
            is_dubbed_or_dual: true,
            needs_external_subtitle: false,
            rank_score: 360,
        };
    }

    if (low.contains("dublado") || low.contains("dublada") || low.contains("nacional"))
        || (has_br_flag && !explicit_legendado)
    {
        return AudioClassification {
            kind: "dubbed".to_string(),
            label_pt: "Dublado PT-BR".to_string(),
            label_en: "PT-BR Dubbed".to_string(),
            is_dubbed_or_dual: true,
            needs_external_subtitle: false,
            rank_score: 330,
        };
    }

    if explicit_legendado {
        return AudioClassification {
            kind: "subbed".to_string(),
            label_pt: "Legendado PT-BR (+ .srt Auto)".to_string(),
            label_en: "PT-BR Subbed (+ Auto .srt)".to_string(),
            is_dubbed_or_dual: false,
            needs_external_subtitle: true,
            rank_score: 200,
        };
    }

    AudioClassification {
        kind: "original".to_string(),
        label_pt: "Áudio Original · Baixa Legenda PT-BR Auto".to_string(),
        label_en: "Original Audio · Auto PT-BR Subtitles".to_string(),
        is_dubbed_or_dual: false,
        needs_external_subtitle: true,
        rank_score: 120,
    }
}

fn extract_btih(magnet: &str) -> Option<String> {
    let low = magnet.to_ascii_lowercase();
    let idx = low.find("xt=urn:btih:")?;
    let rest = &low[idx + 12..];
    let hash: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if hash.len() >= 32 { Some(hash) } else { None }
}

fn extract_magnet_dn(magnet: &str) -> Option<String> {
    let parsed = Url::parse(magnet).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("dn") {
            let clean = v.replace('+', " ").trim().to_string();
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

fn format_bytes_label(bytes: u64) -> String {
    if bytes == 0 {
        return "—".to_string();
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if (bytes as f64) >= GB {
        format!("{:.2} GB", bytes as f64 / GB)
    } else {
        format!("{:.0} MB", bytes as f64 / MB)
    }
}

fn extract_size_from_text(text: &str) -> Option<String> {
    let tokens: Vec<&str> = text
        .split(|c: char| {
            c.is_whitespace()
                || matches!(c, '"' | '\'' | ',' | ';' | ':' | '(' | ')' | '[' | ']' | '{' | '}')
        })
        .filter(|s| !s.is_empty())
        .collect();
    for pair in tokens.windows(2) {
        let num_str = pair[0].trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != ',');
        let unit = pair[1]
            .trim_matches(|c: char| !c.is_ascii_alphabetic())
            .to_ascii_uppercase();
        if (unit == "GB" || unit == "MB" || unit == "GIB" || unit == "MIB")
            && !num_str.is_empty()
            && num_str.replace(',', ".").parse::<f64>().is_ok()
        {
            return Some(format!("{} {}", num_str.replace(',', "."), &unit[..2]));
        }
    }
    None
}

fn unescape_html_basic(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#38;", "&")
        .replace("&quot;", "\"")
}

/// Detects explicit season/episode or full season pack info so Series downloads clearly show
/// `1ª Temporada Completa`, `2ª Temporada · Ep 04`, etc.
pub fn detect_season_episode_info(
    title: &str,
    extra_hint: &str,
) -> (Option<u32>, Option<u32>, bool, Option<String>, Option<String>) {
    let parsed_title = parse_torrent_release(title);
    let combined = format!("{title} {extra_hint}");
    let low = combined.to_ascii_lowercase();

    let season = parsed_title
        .detected_season
        .or_else(|| extract_expected_season(title))
        .or_else(|| extract_expected_season(extra_hint));

    let has_complete_word = low.contains("completa")
        || low.contains("completo")
        || low.contains("complete")
        || low.contains("batch")
        || low.contains("pack");

    match parsed_title.kind {
        EpisodeKind::Single(ep) => {
            let (pt, en) = match season {
                Some(s) => (
                    Some(format!("{s}ª Temporada · Ep {ep:02}")),
                    Some(format!("Season {s} · Ep {ep:02}")),
                ),
                None => (Some(format!("Ep {ep:02}")), Some(format!("Ep {ep:02}"))),
            };
            (season, Some(ep), false, pt, en)
        }
        EpisodeKind::Range(a, b) => {
            let (pt, en) = match season {
                Some(s) => (
                    Some(format!("{s}ª Temporada · Ep {a:02}–{b:02}")),
                    Some(format!("Season {s} · Ep {a:02}–{b:02}")),
                ),
                None => (
                    Some(format!("Ep {a:02}–{b:02}")),
                    Some(format!("Ep {a:02}–{b:02}")),
                ),
            };
            (season, None, true, pt, en)
        }
        EpisodeKind::FullBatch => {
            let (pt, en) = match season {
                Some(s) => (
                    Some(format!("{s}ª Temporada Completa")),
                    Some(format!("Season {s} Complete")),
                ),
                None => (
                    Some("Temporada Completa".to_string()),
                    Some("Complete Pack".to_string()),
                ),
            };
            (season, None, true, pt, en)
        }
        _ => {
            if let Some(s) = season {
                let (pt, en) = if has_complete_word {
                    (
                        Some(format!("{s}ª Temporada Completa")),
                        Some(format!("Season {s} Complete")),
                    )
                } else {
                    (Some(format!("{s}ª Temporada")), Some(format!("Season {s}")))
                };
                (Some(s), None, has_complete_word, pt, en)
            } else {
                (None, None, false, None, None)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_torrent_item(
    source: &str,
    title: String,
    raw_magnet: &str,
    size_label: String,
    seeders: u32,
    extra_hint: &str,
    source_is_br_site: bool,
    page_url: Option<String>,
) -> Option<CinemaTorrentItem> {
    let clean_magnet = unescape_html_basic(raw_magnet.trim());
    let magnet_uri = crate::nyaa::normalize_valid_magnet_uri(&clean_magnet)?;
    let info_hash = extract_btih(&magnet_uri)?;

    let qual = classify_cinema_quality(&title, extra_hint);
    let audio = classify_cinema_audio(&title, extra_hint, source_is_br_site);
    let (detected_season, detected_episode, is_season_pack, season_badge_pt, season_badge_en) =
        detect_season_episode_info(&title, extra_hint);

    Some(CinemaTorrentItem {
        id: format!("{source}:{info_hash}"),
        source: source.to_string(),
        title,
        magnet_uri,
        info_hash,
        size_label: if size_label.trim().is_empty() {
            "—".to_string()
        } else {
            size_label
        },
        seeders,
        quality_tier: qual.tier,
        quality_label: qual.label,
        quality_badge_pt: qual.badge_pt,
        quality_badge_en: qual.badge_en,
        is_cam_or_low_quality: qual.is_cam,
        audio_kind: audio.kind,
        audio_label_pt: audio.label_pt,
        audio_label_en: audio.label_en,
        is_dubbed_or_dual: audio.is_dubbed_or_dual,
        needs_external_subtitle: audio.needs_external_subtitle,
        codec_tag: qual.codec_tag,
        detected_season,
        detected_episode,
        is_season_pack,
        season_badge_pt,
        season_badge_en,
        page_url,
    })
}

fn title_matches_query(candidate: &str, targets: &[String], year: Option<&str>) -> bool {
    let norm_cand = normalize_search_text(candidate);
    if norm_cand.is_empty() {
        return false;
    }
    for target in targets {
        let nt = normalize_search_text(target);
        if nt.len() < 3 {
            continue;
        }
        if norm_cand.contains(&nt) {
            return true;
        }
        let words: Vec<&str> = nt.split_whitespace().filter(|w| w.len() >= 3).collect();
        if !words.is_empty() {
            let hits = words.iter().filter(|w| norm_cand.contains(**w)).count();
            if hits == words.len() || (words.len() >= 3 && hits * 100 / words.len() >= 70) {
                if let Some(y) = year
                    && norm_cand.contains(y)
                {
                    return true;
                }
                if words.len() >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// 1. Torrentio (Brazilian Comando/BluDV/MicoLeao + Global YTS/EZTV/1337x/TorrentGalaxy/TPB/RARBG)
#[derive(Debug, Deserialize)]
struct TorrentioResp {
    #[serde(default)]
    streams: Vec<TorrentioStream>,
}

#[derive(Debug, Deserialize)]
struct TorrentioStream {
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "infoHash", default)]
    info_hash: String,
}

/// Lê um resultado do Torrentio. Formato atual do texto: nome do torrent, (nome do arquivo,
/// em pacotes), "👤 seeders 💾 tamanho ⚙️ provedor" e a linha de idiomas ("Dual Audio / 🇬🇧 / 🇵🇹").
pub fn parse_torrentio_stream(name: &str, title: &str, info_hash: &str) -> Option<CinemaTorrentItem> {
    if info_hash.len() < 32 {
        return None;
    }
    let lines: Vec<&str> = title.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let release_title = lines.first().copied().unwrap_or("Torrent").to_string();
    // A linha "👤 … 💾 … ⚙️ …" pode vir depois do nome do arquivo (pacotes); a de idiomas vem logo após.
    let meta_idx = lines.iter().position(|l| l.contains('👤') || l.contains('💾'));
    let meta_line = meta_idx.map(|i| lines[i]).unwrap_or_default();
    let langs_line = meta_idx.and_then(|i| lines.get(i + 1).copied()).unwrap_or_default();

    let seeders = meta_line
        .split('👤')
        .nth(1)
        .and_then(|part| part.split_whitespace().next())
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0);
    let size_label = meta_line
        .split('💾')
        .nth(1)
        .and_then(|part| part.split("⚙️").next())
        .map(str::trim)
        .unwrap_or("—")
        .to_string();
    let provider = meta_line
        .split("⚙️")
        .nth(1)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or("Torrentio");

    let source_is_br = ["bludv", "comando", "micoleaodublado"].iter().any(|p| provider.eq_ignore_ascii_case(p))
        || langs_line.contains("🇧🇷");
    let magnet = build_boosted_magnet(info_hash, &release_title);
    let hint = format!("{} {} {}", name.replace('\n', " "), langs_line, provider);
    build_torrent_item(provider, release_title, &magnet, size_label, seeders, &hint, source_is_br, None)
}

/// Faixa de temporadas de um pacote ("1ª até 8ª", "1ª a 8ª", "S01-S06", "Temporadas 1-8");
/// "Temporadas Completas" / "Todas as Temporadas" / "Complete Series" = todas.
pub fn season_range_in_title(title: &str) -> Option<(u32, u32)> {
    // "1ª" vira "1a", "até" vira "ate", "S01-S06" vira "s01 s06"
    let low = normalize_search_text(title);
    if ["temporadas completas", "todas as temporadas", "complete series", "serie completa"]
        .iter()
        .any(|p| low.contains(p))
    {
        return Some((1, 99));
    }
    let toks: Vec<&str> = low.split(' ').collect();
    let ordinal = |t: &str| -> Option<u32> {
        t.strip_suffix('a').filter(|n| !n.is_empty() && n.len() <= 2).and_then(|n| n.parse().ok())
    };
    let s_num = |t: &str| -> Option<u32> {
        t.strip_prefix('s')
            .filter(|n| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
            .and_then(|n| n.parse().ok())
    };
    for i in 0..toks.len() {
        // "1a ate 8a" / "1a a 8a"
        if i + 2 < toks.len()
            && let (Some(a), Some(b)) = (ordinal(toks[i]), ordinal(toks[i + 2]))
            && matches!(toks[i + 1], "ate" | "a")
            && b > a
        {
            return Some((a, b));
        }
        // "s01 s06"
        if i + 1 < toks.len()
            && let (Some(a), Some(b)) = (s_num(toks[i]), s_num(toks[i + 1]))
            && b > a
        {
            return Some((a, b));
        }
        // "temporadas 1 5" / "seasons 1 8"
        if i + 2 < toks.len()
            && matches!(toks[i], "temporadas" | "temporada" | "seasons" | "season")
            && let (Ok(a), Ok(b)) = (toks[i + 1].parse::<u32>(), toks[i + 2].parse::<u32>())
            && b > a
        {
            return Some((a, b));
        }
    }
    None
}

/// O texto fala da temporada pedida (2), de pacote com várias temporadas (1) ou de outra (0).
fn season_link_score(text: &str, season: u32) -> i32 {
    let low = format!(" {} ", normalize_search_text(text));
    let has = |p: &str| low.contains(&format!(" {p} "));
    let s = season;
    if has(&format!("{s}a temporada"))
        || has(&format!("temporada {s}"))
        || has(&format!("s{s:02}"))
        || has(&format!("season {s}"))
        || has(&format!("{s} temporada"))
    {
        2
    } else if low.contains("temporadas") || low.contains("completa") || low.contains("complete") {
        1
    } else {
        0
    }
}

/// Links de posts na página de busca de um site WordPress: aceita o endereço configurado e o
/// endereço para onde o site redirecionou; com temporada pedida, a página dela vem primeiro.
pub fn pick_post_links(
    html: &str,
    bases: &[&str],
    targets: &[String],
    year: Option<&str>,
    season: Option<u32>,
) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let mut found: Vec<(i32, usize, String)> = Vec::new();
    for (pos, a) in doc.select(&sel).enumerate() {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let Some(base) = bases.iter().find(|b| !b.is_empty() && href.starts_with(**b)) else {
            continue;
        };
        let low = href.to_ascii_lowercase();
        if low.contains("/?s=")
            || low.contains("/feed")
            || low.contains("/category/")
            || low.contains("/tag/")
            || low.contains("/genero/")
            || low.contains("/page/")
            || low.ends_with(".jpg")
            || low.ends_with(".webp")
            || low.trim_end_matches('/') == base.trim_end_matches('/')
        {
            continue;
        }
        let text = a.text().collect::<Vec<_>>().join(" ");
        let combined = format!("{text} {href}");
        if !title_matches_query(&combined, targets, year) || found.iter().any(|(_, _, u)| u == href) {
            continue;
        }
        let score = season.map_or(0, |s| season_link_score(&combined, s));
        found.push((score, pos, href.to_string()));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, u)| u).collect()
}

async fn query_torrentio(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    season: Option<u32>,
    episode: Option<u32>,
    prefer_en: bool,
) -> Vec<CinemaTorrentItem> {
    let id_path = if media_type == "series"
        && let (Some(s), Some(e)) = (season, episode)
    {
        format!("series/{imdb_id}:{s}:{e}")
    } else {
        format!("movie/{imdb_id}")
    };

    const GLOBAL: &str = "yts,eztv,rarbg,1337x,thepiratebay,torrentgalaxy";
    if prefer_en {
        return torrentio_streams(client, GLOBAL, &id_path).await;
    }
    // Os provedores brasileiros (dublado/dual) têm poucos seeders e ficam fora do topo quando
    // vêm misturados aos internacionais: pedido separado, em paralelo, e os dois juntos.
    let (br, global) = tokio::join!(
        torrentio_streams(client, "comando,bludv,micoleaodublado", &id_path),
        torrentio_streams(client, GLOBAL, &id_path),
    );
    let mut out = br;
    for item in global {
        if !out.iter().any(|x| x.info_hash == item.info_hash) {
            out.push(item);
        }
    }
    out
}

async fn torrentio_streams(client: &Client, providers: &str, id_path: &str) -> Vec<CinemaTorrentItem> {
    let url = format!("https://torrentio.strem.fun/providers={providers}/stream/{id_path}.json");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(10))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<TorrentioResp>().await else {
        return Vec::new();
    };
    parsed
        .streams
        .into_iter()
        .take(60)
        .filter_map(|s| parse_torrentio_stream(&s.name, &s.title, &s.info_hash))
        .collect()
}

/// 2. StarckFilmes inline catalog extractor (`starckfilmes-v34.com`)
pub fn parse_starckfilmes_inline_magnets(
    html: &str,
    targets: &[String],
    year: Option<&str>,
) -> Vec<CinemaTorrentItem> {
    let mut out = Vec::new();
    let mut cursor = 0;

    while let Some(pos) = html[cursor..].find("magnet:?xt=urn:btih:") {
        let start = cursor + pos;
        let rest = &html[start..];
        let end_rel = rest
            .find(['"', '\'', '<', ' ', '}'])
            .unwrap_or_else(|| rest.len().min(600));
        let raw_magnet = &rest[..end_rel];
        cursor = start + end_rel;

        // Look back up to 260 chars for `{audioType:"Dual Áudio",resolution:"1080p",size:"2.94 GB"...}`
        let lookback_start = start.saturating_sub(260);
        let ctx = &html[lookback_start..start];

        let dn_title = extract_magnet_dn(raw_magnet).unwrap_or_default();
        if !dn_title.is_empty() && !title_matches_query(&dn_title, targets, year) {
            continue;
        }
        if dn_title.is_empty() {
            continue;
        }

        let size = extract_size_from_text(ctx).unwrap_or_else(|| "—".to_string());
        if let Some(item) = build_torrent_item(
            "StarckFilmes",
            dn_title,
            raw_magnet,
            size,
            15,
            ctx,
            true,
            Some("https://starckfilmes-v34.com/".to_string()),
        ) {
            out.push(item);
        }
    }
    out
}

async fn query_starckfilmes(
    client: &Client,
    query: &str,
    targets: &[String],
    year: Option<&str>,
) -> Vec<CinemaTorrentItem> {
    let enc = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    let url = format!("https://starckfilmes-v34.com/?s={enc}");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept-Language", "pt-BR,pt;q=0.9")
        .timeout(Duration::from_secs(9))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(html) = resp.text().await else {
        return Vec::new();
    };
    parse_starckfilmes_inline_magnets(&html, targets, year)
}

/// 3. Generic WordPress Brazilian Torrent Scraper (`apachetorrents.com`, `baixetorrenthd.org`, `torrentfilmeshd3.net`, `universotorrent1.com`)
async fn query_br_wordpress_site(
    client: &Client,
    source_name: &str,
    base_url: &str,
    queries: &[String],
    targets: &[String],
    year: Option<&str>,
    season: Option<u32>,
) -> Vec<CinemaTorrentItem> {
    let mut post_urls: Vec<String> = Vec::new();

    for q in queries.iter().take(2) {
        let enc = url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>();
        let search_url = format!("{base_url}/?s={enc}");
        let Ok(resp) = client
            .get(&search_url)
            .header("User-Agent", BROWSER_UA)
            .header("Accept-Language", "pt-BR,pt;q=0.9")
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        // Esses sites trocam de domínio e redirecionam: vale o endereço configurado e o final.
        let final_base = resp.url().origin().ascii_serialization();
        let Ok(html) = resp.text().await else {
            continue;
        };
        post_urls = pick_post_links(&html, &[base_url, final_base.as_str()], targets, year, season);
        if !post_urls.is_empty() {
            break;
        }
    }

    let mut out: Vec<CinemaTorrentItem> = Vec::new();
    for post_url in post_urls.iter().take(2) {
        let Ok(resp) = client
            .get(post_url)
            .header("User-Agent", BROWSER_UA)
            .header("Accept-Language", "pt-BR,pt;q=0.9")
            .timeout(Duration::from_secs(9))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(detail_html) = resp.text().await else {
            continue;
        };
        for item in extract_magnets_from_br_detail_html(source_name, post_url, &detail_html) {
            if !out.iter().any(|x| x.info_hash == item.info_hash) {
                out.push(item);
            }
        }
    }
    out
}

pub fn extract_magnets_from_br_detail_html(
    source_name: &str,
    post_url: &str,
    html: &str,
) -> Vec<CinemaTorrentItem> {
    let doc = Html::parse_document(html);
    let page_title = Selector::parse("h1, title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|el| el.text().collect::<Vec<_>>().join(" ").trim().to_string())
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut seen_hashes = HashSet::new();

    if let Ok(sel_a) = Selector::parse("a[href^='magnet:']") {
        for a in doc.select(&sel_a) {
            let Some(href) = a.value().attr("href") else {
                continue;
            };
            let clean_mag = unescape_html_basic(href);
            let Some(hash) = extract_btih(&clean_mag) else {
                continue;
            };
            if !seen_hashes.insert(hash) {
                continue;
            }

            let anchor_txt = a
                .text()
                .collect::<Vec<_>>()
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let parent_txt = a
                .parent()
                .and_then(scraper::ElementRef::wrap)
                .map(|p| {
                    p.text()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();

            let dn = extract_magnet_dn(&clean_mag);
            let title = dn.unwrap_or_else(|| {
                if !anchor_txt.is_empty() && anchor_txt.len() > 6 {
                    format!("{page_title} · {anchor_txt}")
                } else {
                    page_title.clone()
                }
            });

            let ctx = format!("{page_title} {anchor_txt} {parent_txt}");
            let size = extract_size_from_text(&ctx).unwrap_or_else(|| "—".to_string());

            if let Some(item) = build_torrent_item(
                source_name,
                title,
                &clean_mag,
                size,
                18,
                &ctx,
                true,
                Some(post_url.to_string()),
            ) {
                out.push(item);
            }
        }
    }

    out
}

/// 4. BTDig DHT Search (`https://btdig.com/search?q=...`)
async fn query_btdig(
    client: &Client,
    query: &str,
    targets: &[String],
    year: Option<&str>,
) -> Vec<CinemaTorrentItem> {
    let enc = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    let url = format!("https://btdig.com/search?q={enc}");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(9))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(html) = resp.text().await else {
        return Vec::new();
    };

    let doc = Html::parse_document(&html);
    let mut out = Vec::new();
    let Ok(sel_a) = Selector::parse("a[href^='magnet:']") else {
        return out;
    };

    for a in doc.select(&sel_a).take(16) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let clean_mag = unescape_html_basic(href);
        let Some(dn) = extract_magnet_dn(&clean_mag) else {
            continue;
        };
        if !title_matches_query(&dn, targets, year) {
            continue;
        }
        let parent_txt = a
            .parent()
            .and_then(|p| p.parent())
            .and_then(scraper::ElementRef::wrap)
            .map(|el| el.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let size = extract_size_from_text(&parent_txt).unwrap_or_else(|| "—".to_string());

        if let Some(item) = build_torrent_item(
            "BTDig DHT",
            dn,
            &clean_mag,
            size,
            8,
            &parent_txt,
            false,
            Some(url.clone()),
        ) {
            out.push(item);
        }
    }
    out
}

/// 5. YTS Movie API (`movies-api.accel.li` / `yts.pw`) keyed by IMDb ID
#[derive(Debug, Deserialize)]
struct YtsResp {
    data: Option<YtsData>,
}
#[derive(Debug, Deserialize)]
struct YtsData {
    #[serde(default)]
    movies: Vec<YtsMovie>,
}
#[derive(Debug, Deserialize)]
struct YtsMovie {
    #[serde(default)]
    title_long: String,
    #[serde(default)]
    torrents: Vec<YtsTorrent>,
}
#[derive(Debug, Deserialize)]
struct YtsTorrent {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    quality: String,
    #[serde(rename = "type", default)]
    rip_type: String,
    #[serde(default)]
    video_codec: String,
    #[serde(default)]
    seeds: u32,
    #[serde(default)]
    size: String,
}

async fn query_yts(client: &Client, imdb_id: &str) -> Vec<CinemaTorrentItem> {
    let urls = [
        format!("https://movies-api.accel.li/api/v2/list_movies.json?query_term={imdb_id}"),
        format!("https://yts.pw/api/v2/list_movies.json?query_term={imdb_id}"),
    ];

    for url in urls {
        let Ok(resp) = client
            .get(&url)
            .header("User-Agent", BROWSER_UA)
            .timeout(Duration::from_secs(7))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(parsed) = resp.json::<YtsResp>().await else {
            continue;
        };
        let Some(data) = parsed.data else {
            continue;
        };
        let mut out = Vec::new();
        for movie in data.movies {
            for t in movie.torrents {
                if t.hash.len() < 32 {
                    continue;
                }
                let rip = if t.rip_type.eq_ignore_ascii_case("bluray") {
                    "BluRay"
                } else {
                    "WEB-DL"
                };
                let full_title = format!(
                    "{} [{}] [{}] [{}] [YTS]",
                    movie.title_long, t.quality, rip, t.video_codec
                );
                let mag = build_boosted_magnet(&t.hash, &full_title);
                if let Some(item) = build_torrent_item(
                    "YTS",
                    full_title,
                    &mag,
                    t.size,
                    t.seeds,
                    &format!("{} {} {}", t.quality, rip, t.video_codec),
                    false,
                    None,
                ) {
                    out.push(item);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// 6. EZTV Series API (`eztvx.to`) keyed by numeric IMDb ID + exact Season/Episode
#[derive(Debug, Deserialize)]
struct EztvResp {
    #[serde(default)]
    torrents: Vec<EztvTorrent>,
}
#[derive(Debug, Deserialize)]
struct EztvTorrent {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    magnet_url: String,
    #[serde(default)]
    season: String,
    #[serde(default)]
    episode: String,
    #[serde(default)]
    seeds: u32,
    #[serde(default)]
    size_bytes: String,
}

async fn query_eztv(
    client: &Client,
    imdb_id: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> Vec<CinemaTorrentItem> {
    let numeric = imdb_id.trim_start_matches("tt");
    if numeric.is_empty() || !numeric.chars().all(|c| c.is_ascii_digit()) {
        return Vec::new();
    }
    let url = format!("https://eztvx.to/api/get-torrents?imdb_id={numeric}&limit=80");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<EztvResp>().await else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for t in parsed.torrents {
        if let Some(want_s) = season
            && t.season.parse::<u32>().ok() != Some(want_s)
        {
            continue;
        }
        if let Some(want_e) = episode
            && t.episode.parse::<u32>().ok() != Some(want_e)
        {
            continue;
        }
        let name = if !t.filename.is_empty() {
            t.filename
        } else {
            t.title
        };
        let bytes = t.size_bytes.parse::<u64>().unwrap_or(0);
        if let Some(item) = build_torrent_item(
            "EZTV",
            name,
            &t.magnet_url,
            format_bytes_label(bytes),
            t.seeds,
            "",
            false,
            None,
        ) {
            out.push(item);
        }
    }
    out
}

/// 7. ApiBay JSON API (`apibay.org`) keyed by IMDb ID
#[derive(Debug, Deserialize)]
struct ApiBayRow {
    #[serde(default)]
    name: String,
    #[serde(default)]
    info_hash: String,
    #[serde(default)]
    seeders: String,
    #[serde(default)]
    size: String,
}

async fn query_apibay(
    client: &Client,
    imdb_id: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> Vec<CinemaTorrentItem> {
    let url = format!("https://apibay.org/q.php?q={imdb_id}");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(rows) = resp.json::<Vec<ApiBayRow>>().await else {
        return Vec::new();
    };

    let ep_tag = match (season, episode) {
        (Some(s), Some(e)) => Some(format!("s{s:02}e{e:02}")),
        _ => None,
    };

    let mut out = Vec::new();
    for r in rows.into_iter().take(25) {
        if r.info_hash.len() < 32 || r.info_hash == "0000000000000000000000000000000000000000" {
            continue;
        }
        if let Some(ref tag) = ep_tag {
            let low = r.name.to_ascii_lowercase();
            let s_tag = format!("s{:02}", season.unwrap_or(1));
            if !low.contains(tag) && !low.contains(&s_tag) {
                continue;
            }
        }
        let seeds = r.seeders.parse::<u32>().unwrap_or(0);
        let bytes = r.size.parse::<u64>().unwrap_or(0);
        let mag = build_boosted_magnet(&r.info_hash, &r.name);
        if let Some(item) = build_torrent_item(
            "ApiBay",
            r.name,
            &mag,
            format_bytes_label(bytes),
            seeds,
            "",
            false,
            None,
        ) {
            out.push(item);
        }
    }
    out
}

/// Aggregates torrents in parallel across ALL requested Brazilian sites + DHT + global IMDb-keyed engines,
/// deduplicates by `info_hash` (preserving the highest seeder count & PT-BR tags), and ranks:
/// 1. Official Quality (non-CAM) ALWAYS ahead of CAM/TS
/// 2. Dual Áudio / Dublado PT-BR ahead of foreign-only audio
/// 3. `4K` / `1080p HEVC` > `1080p` > `720p`
/// 4. Highest seeders
#[allow(clippy::too_many_arguments)]
pub async fn search_cinema_torrents(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    title_pt: &str,
    title_original: &str,
    year: Option<&str>,
    season: Option<u32>,
    episode: Option<u32>,
    lang: &str,
) -> Vec<CinemaTorrentItem> {
    let prefer_en = lang.eq_ignore_ascii_case("en");
    let norm_lang = if prefer_en { "en" } else { "pt-BR" };
    let cache_key = format!(
        "{}:{}:{:?}:{:?}:{}",
        imdb_id, media_type, season, episode, norm_lang
    );
    if let Ok(guard) = torrent_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < TORRENT_CACHE_TTL
    {
        return cached.clone();
    }

    let mut queries = Vec::new();
    if media_type == "series"
        && let Some(s) = season
        && !title_pt.trim().is_empty()
    {
        queries.push(format!("{} {}ª Temporada", title_pt.trim(), s));
    }
    if !title_pt.trim().is_empty() {
        queries.push(title_pt.trim().to_string());
    }
    if !title_original.trim().is_empty() && !title_original.eq_ignore_ascii_case(title_pt) {
        queries.push(title_original.trim().to_string());
    }

    let mut match_targets = Vec::new();
    if !title_pt.trim().is_empty() {
        match_targets.push(title_pt.trim().to_string());
    }
    if !title_original.trim().is_empty() && !title_original.eq_ignore_ascii_case(title_pt) {
        match_targets.push(title_original.trim().to_string());
    }

    let primary_q = match_targets
        .first()
        .cloned()
        .unwrap_or_else(|| imdb_id.to_string());
    let btdig_q = match (season, episode) {
        (Some(s), Some(e)) => format!("{title_original} S{s:02}E{e:02} 1080p"),
        (Some(s), None) => format!("{title_original} S{s:02} 1080p"),
        _ => format!("{title_original} {} 1080p", year.unwrap_or_default())
            .trim()
            .to_string(),
    };

    let torrentio_ep = if media_type == "series" {
        episode.or(Some(1))
    } else {
        None
    };

    // Wrap every external source in a tight 4.2s deadline so one sluggish website NEVER delays the UI!
    let has_imdb = imdb_id.starts_with("tt");
    let (
        torrentio_res,
        apache_res,
        baixetorrent_res,
        starck_res,
        torrentfilmes_res,
        universo_res,
        btdig_res,
        yts_res,
        eztv_res,
        apibay_res,
    ) = tokio::join!(
        async {
            if has_imdb {
                tokio::time::timeout(
                    SOURCE_DEADLINE,
                    query_torrentio(client, imdb_id, media_type, season, torrentio_ep, prefer_en),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if !prefer_en {
                tokio::time::timeout(
                    BR_SOURCE_DEADLINE,
                    query_br_wordpress_site(
                        client,
                        "ApacheTorrents",
                        "https://apachetorrents.com",
                        &queries,
                        &match_targets,
                        year,
                        season,
                    ),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if !prefer_en {
                tokio::time::timeout(
                    BR_SOURCE_DEADLINE,
                    query_br_wordpress_site(
                        client,
                        "BaixeTorrentHD",
                        "https://www.baixetorrenthd.org",
                        &queries,
                        &match_targets,
                        year,
                        season,
                    ),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if !prefer_en {
                tokio::time::timeout(
                    BR_SOURCE_DEADLINE,
                    query_starckfilmes(client, &primary_q, &match_targets, year),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if !prefer_en {
                tokio::time::timeout(
                    BR_SOURCE_DEADLINE,
                    query_br_wordpress_site(
                        client,
                        "TorrentFilmesHD",
                        "https://www.torrentfilmeshd3.net",
                        &queries,
                        &match_targets,
                        year,
                        season,
                    ),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if !prefer_en {
                tokio::time::timeout(
                    BR_SOURCE_DEADLINE,
                    query_br_wordpress_site(
                        client,
                        "UniversoTorrent",
                        "https://universotorrent1.com",
                        &queries,
                        &match_targets,
                        year,
                        season,
                    ),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            tokio::time::timeout(
                SOURCE_DEADLINE,
                query_btdig(client, &btdig_q, &match_targets, year),
            )
            .await
            .unwrap_or_default()
        },
        async {
            if has_imdb && media_type == "movie" {
                tokio::time::timeout(SOURCE_DEADLINE, query_yts(client, imdb_id))
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if has_imdb && media_type == "series" {
                tokio::time::timeout(
                    SOURCE_DEADLINE,
                    query_eztv(client, imdb_id, season, episode),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
        async {
            if has_imdb {
                tokio::time::timeout(
                    SOURCE_DEADLINE,
                    query_apibay(client, imdb_id, season, episode),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        },
    );

    let all_batches = [
        apache_res,
        baixetorrent_res,
        starck_res,
        torrentfilmes_res,
        universo_res,
        torrentio_res,
        yts_res,
        eztv_res,
        apibay_res,
        btdig_res,
    ];

    let mut dedup: HashMap<String, CinemaTorrentItem> = HashMap::new();
    for batch in all_batches {
        for mut item in batch {
            // For series, populate default season badge if source queried a specific season/ep
            if media_type == "series" && item.detected_season.is_none()
                && let Some(s) = season
            {
                item.detected_season = Some(s);
                if let Some(ep) = item.detected_episode.or(episode) {
                    item.season_badge_pt = Some(format!("{s}ª Temporada · Ep {ep:02}"));
                    item.season_badge_en = Some(format!("Season {s} · Ep {ep:02}"));
                } else {
                    item.is_season_pack = true;
                    item.season_badge_pt = Some(format!("{s}ª Temporada Completa"));
                    item.season_badge_en = Some(format!("Season {s} Complete"));
                }
            }

            // Pacote com várias temporadas ("1ª até 8ª", "S01-S06", "Temporadas Completas") que
            // cobre a temporada pedida: fica na lista, marcado como pacote.
            if media_type == "series"
                && let Some(want_s) = season
                && let Some((a, b)) = season_range_in_title(&item.title)
                && (a..=b).contains(&want_s)
            {
                item.detected_season = Some(want_s);
                item.detected_episode = None;
                item.is_season_pack = true;
                let (pt, en) = if b >= 99 {
                    ("Todas as temporadas".to_string(), "All seasons".to_string())
                } else {
                    (format!("Temporadas {a}–{b}"), format!("Seasons {a}–{b}"))
                };
                item.season_badge_pt = Some(pt);
                item.season_badge_en = Some(en);
            }

            // Skip clearly wrong seasons when user explicitly selected Season N on a series
            if media_type == "series"
                && let (Some(want_s), Some(det_s)) = (season, item.detected_season)
                && want_s != det_s
            {
                continue;
            }

            // When user switched the app to English mode, adapt audio priority & subtitle flags to English!
            if prefer_en {
                let low_t = item.title.to_ascii_lowercase();
                let is_en_explicit = low_t.contains("english")
                    || low_t.contains("eng")
                    || low_t.contains("dual audio")
                    || low_t.contains("dual.audio")
                    || low_t.contains("multi")
                    || matches!(item.source.as_str(), "YTS" | "EZTV" | "RARBG" | "1337x" | "TorrentGalaxy");
                let is_non_en_only = !is_en_explicit
                    && (low_t.contains("dublado")
                        || low_t.contains("nacional")
                        || low_t.contains("korean")
                        || low_t.contains("japanese")
                        || low_t.contains("spanish")
                        || low_t.contains("latino")
                        || low_t.contains("french")
                        || low_t.contains("russian")
                        || low_t.contains("hindi")
                        || low_t.contains("ita"));
                if is_non_en_only {
                    item.audio_kind = "foreign".to_string();
                    item.is_dubbed_or_dual = false;
                    item.needs_external_subtitle = true;
                    item.audio_label_en = "Foreign Audio (+ EN .srt)".to_string();
                    item.audio_label_pt = "Áudio Estrangeiro (+ Legenda EN)".to_string();
                } else if low_t.contains("dual") || low_t.contains("multi") {
                    item.audio_kind = "dual".to_string();
                    item.is_dubbed_or_dual = true;
                    item.needs_external_subtitle = false;
                    item.audio_label_en = "English / Dual Audio".to_string();
                    item.audio_label_pt = "Inglês / Dual Áudio".to_string();
                } else {
                    item.audio_kind = "english".to_string();
                    item.is_dubbed_or_dual = true;
                    item.needs_external_subtitle = false;
                    item.audio_label_en = "English Audio".to_string();
                    item.audio_label_pt = "Áudio em Inglês".to_string();
                }
            }

            dedup
                .entry(item.info_hash.clone())
                .and_modify(|existing| {
                    if item.seeders > existing.seeders {
                        existing.seeders = item.seeders;
                    }
                    if item.is_dubbed_or_dual && !existing.is_dubbed_or_dual {
                        existing.audio_kind = item.audio_kind.clone();
                        existing.audio_label_pt = item.audio_label_pt.clone();
                        existing.audio_label_en = item.audio_label_en.clone();
                        existing.is_dubbed_or_dual = true;
                        existing.needs_external_subtitle = false;
                    }
                    if existing.size_label == "—" && item.size_label != "—" {
                        existing.size_label = item.size_label.clone();
                    }
                    if existing.season_badge_pt.is_none() && item.season_badge_pt.is_some() {
                        existing.detected_season = item.detected_season;
                        existing.detected_episode = item.detected_episode;
                        existing.is_season_pack = item.is_season_pack;
                        existing.season_badge_pt = item.season_badge_pt.clone();
                        existing.season_badge_en = item.season_badge_en.clone();
                    }
                })
                .or_insert(item);
        }
    }

    let mut items: Vec<CinemaTorrentItem> = dedup.into_values().collect();
    let wants_full_season_pack = media_type == "series" && episode.is_none();

    sort_cinema_torrents(&mut items, wants_full_season_pack);

    items.truncate(60);

    if !items.is_empty()
        && let Ok(mut guard) = torrent_cache().lock()
    {
        if guard.len() > 80 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), items.clone()));
    }

    items
}

/// Ordem da lista de torrents de filmes e séries (pedido do dono): dublado/dual áudio
/// sempre primeiro e, dentro de cada grupo, quem tem mais seeders primeiro. CAM vai para o
/// fim do seu grupo; a qualidade só desempata.
pub fn sort_cinema_torrents(items: &mut [CinemaTorrentItem], wants_full_season_pack: bool) {
    items.sort_by(|a, b| {
        // 1. Pediu "Temporada completa": pacotes primeiro
        let pack = if wants_full_season_pack {
            b.is_season_pack.cmp(&a.is_season_pack)
        } else {
            std::cmp::Ordering::Equal
        };
        pack
            // 2. Dublado / dual áudio PT-BR antes do resto
            .then_with(|| b.is_dubbed_or_dual.cmp(&a.is_dubbed_or_dual))
            // 3. CAM no fim do grupo
            .then_with(|| a.is_cam_or_low_quality.cmp(&b.is_cam_or_low_quality))
            // 4. Mais seeders primeiro
            .then_with(|| b.seeders.cmp(&a.seeders))
            // 5. Desempate: qualidade + áudio
            .then_with(|| {
                let qa = classify_cinema_quality(&a.title, &a.quality_label);
                let qb = classify_cinema_quality(&b.title, &b.quality_label);
                let aa = classify_cinema_audio(&a.title, &a.audio_label_pt, a.is_dubbed_or_dual);
                let ab = classify_cinema_audio(&b.title, &b.audio_label_pt, b.is_dubbed_or_dual);
                (qb.rank_score + ab.rank_score).cmp(&(qa.rank_score + aa.rank_score))
            })
    });
}

// =============================================================================
// Recent Uploads Aggregator (ApacheTorrents, StarckFilmes, BaixeTorrentHD,
// TorrentFilmesHD, UniversoTorrent) + Direct Page Magnet & IMDb Extractor
// =============================================================================

#[derive(Debug, Clone)]
pub struct RecentTorrentUpload {
    pub id: String,
    pub pre_imdb_id: Option<String>,
    pub source_site: String,
    pub page_url: String,
    pub clean_title: String,
    pub media_type: String,
    pub year: Option<String>,
    pub season: Option<u32>,
    pub imdb_rating: Option<String>,
    pub poster_url: String,
    pub upload_badge: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DirectUploadPageInfo {
    pub imdb_id: Option<String>,
    pub synopsis: Option<String>,
    pub magnets: Vec<CinemaTorrentItem>,
}

type RecentUploadsCache = Mutex<HashMap<String, (Instant, Vec<RecentTorrentUpload>, bool)>>;
type DirectPageCacheMap = Mutex<HashMap<String, (Instant, DirectUploadPageInfo)>>;

fn recent_uploads_cache() -> &'static RecentUploadsCache {
    static CACHE: OnceLock<RecentUploadsCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn direct_page_cache() -> &'static DirectPageCacheMap {
    static CACHE: OnceLock<DirectPageCacheMap> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn stable_upload_id(source: &str, url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in source.bytes().chain(std::iter::once(b'|')).chain(url.bytes()) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("upload:{hash:016x}")
}

fn resolve_abs_url(base_url: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    let base = Url::parse(base_url).ok()?;
    base.join(trimmed).ok().map(|u| u.to_string())
}

fn extract_year_from_br_text(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found: Option<String> = None;
    let mut i = 0;
    while i + 4 <= chars.len() {
        if chars[i].is_ascii_digit()
            && chars[i + 1].is_ascii_digit()
            && chars[i + 2].is_ascii_digit()
            && chars[i + 3].is_ascii_digit()
        {
            let before_ok = i == 0 || !chars[i - 1].is_ascii_digit();
            let after_ok = i + 4 == chars.len() || !chars[i + 4].is_ascii_digit();
            if before_ok && after_ok {
                let candidate: String = chars[i..i + 4].iter().collect();
                if let Ok(y) = candidate.parse::<u32>()
                    && (1950..=2035).contains(&y)
                {
                    found = Some(candidate);
                }
            }
            i += 4;
            continue;
        }
        i += 1;
    }
    found
}

/// Cleans Brazilian torrent site card labels like:
/// "Cidade de Deus: A Luta Não Para - 2ª Temporada Torrent Nacional (Série de 2026)"
/// into `(clean_title, media_type, year, season, upload_badge)`.
pub fn parse_br_upload_title(
    raw_title: &str,
    extra_hint: &str,
) -> (String, String, Option<String>, Option<u32>, Option<String>) {
    let collapsed = raw_title.split_whitespace().collect::<Vec<_>>().join(" ");
    let combined = format!("{collapsed} {extra_hint}");
    let low = combined.to_lowercase();

    let year = extract_year_from_br_text(&collapsed)
        .or_else(|| extract_year_from_br_text(extra_hint));

    let season = extract_expected_season(&collapsed).or_else(|| extract_expected_season(extra_hint));
    let is_series = season.is_some()
        || low.contains("temporada")
        || low.contains("série de")
        || low.contains("serie de")
        || low.contains("minissérie")
        || low.contains("minisserie")
        || low.contains("series-capa");

    let media_type = if is_series {
        "series".to_string()
    } else {
        "movie".to_string()
    };

    let audio_tag: Option<&'static str> = if low.contains("dual áudio") || low.contains("dual audio") {
        Some("Dual Áudio")
    } else if low.contains("dublado e legendado") || low.contains("dublada e legendada") {
        Some("Dual / Dublado")
    } else if low.contains("nacional") {
        Some("Nacional")
    } else if low.contains("dublado") || low.contains("dublada") {
        Some("Dublado")
    } else if low.contains("legendado") || low.contains("legendada") {
        Some("Legendado")
    } else {
        None
    };

    // Strip noisy suffixes cleanly from the display title
    let mut title = collapsed;

    // Remove parenthesized "(Filme de 2023)", "(Série de 2026)", "(2026)"
    for paren_marker in ["(Filme de ", "(filme de ", "(Série de ", "(série de ", "(Serie de ", "(serie de "] {
        if let Some(idx) = title.find(paren_marker) {
            title = title[..idx].trim().to_string();
        }
    }
    if let Some(ref y) = year {
        title = title.replace(&format!("({y})"), " ");
    }

    // Cut off from first torrent/download/audio boilerplate marker
    let low_t = title.to_lowercase();
    let mut cut_at = title.len();
    for marker in [
        " torrent",
        " dublado e legendado",
        " dublada e legendada",
        " dublado / dual",
        " dublada / dual",
        " dual áudio",
        " dual audio",
        " dublado",
        " dublada",
        " legendado",
        " legendada",
        " baixar torrent",
        " download",
        " web-dl",
        " bluray",
        " 1080p",
        " 2160p",
        " 4k",
    ] {
        if let Some(idx) = low_t.find(marker)
            && idx >= 2
            && idx < cut_at
        {
            cut_at = idx;
        }
    }
    title = title[..cut_at].trim().to_string();

    // Strip trailing season phrase ("- 2ª Temporada", "1ª Temporada Completa", "2a Temporada")
    if let Some(s) = season {
        for pat in [
            format!(" - {s}ª Temporada Completa"),
            format!(" - {s}ª Temporada"),
            format!(" – {s}ª Temporada"),
            format!(" {s}ª Temporada Completa"),
            format!(" {s}ª Temporada"),
            format!(" - {s}a Temporada"),
            format!(" {s}a Temporada"),
            format!(" - {s}° Temporada"),
            format!(" {s}° Temporada"),
            format!(" {s} Temporada"),
            format!(" - Temporada {s}"),
            format!(" Temporada {s}"),
        ] {
            let l_title = title.to_lowercase();
            let l_pat = pat.to_lowercase();
            if let Some(pos) = l_title.find(&l_pat)
                && pos >= 2
            {
                title = title[..pos].trim().to_string();
                break;
            }
        }
    }

    // Trim dangling separators and trailing bare year if repeated
    title = title
        .trim_end_matches(|c: char| matches!(c, '-' | '–' | '—' | ':' | '/' | '|' | '(' | ')') || c.is_whitespace())
        .trim()
        .to_string();

    let upload_badge = match (season, audio_tag) {
        (Some(s), Some(a)) => Some(format!("{s}ª Temp · {a}")),
        (Some(s), None) => Some(format!("{s}ª Temporada")),
        (None, Some(a)) => Some(a.to_string()),
        (None, None) => None,
    };

    (title, media_type, year, season, upload_badge)
}

pub fn parse_apache_recent_html(html: &str) -> Vec<RecentTorrentUpload> {
    let doc = Html::parse_document(html);
    let Ok(sel_card) = Selector::parse(".capa-item") else {
        return Vec::new();
    };
    let Ok(sel_a) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let Ok(sel_img) = Selector::parse("img") else {
        return Vec::new();
    };
    let Ok(sel_h2) = Selector::parse("h2.capa-titulo, h2, h3") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for card in doc.select(&sel_card) {
        let Some(a) = card.select(&sel_a).next() else {
            continue;
        };
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let Some(page_url) = resolve_abs_url("https://apachetorrents.com/", href) else {
            continue;
        };
        if !seen.insert(page_url.clone()) {
            continue;
        }

        let poster_raw = card
            .select(&sel_img)
            .next()
            .and_then(|im| {
                im.value()
                    .attr("data-src")
                    .or_else(|| im.value().attr("data-lazy-src"))
                    .or_else(|| im.value().attr("src"))
            })
            .unwrap_or_default();
        let Some(poster_url) = resolve_abs_url("https://apachetorrents.com/", poster_raw) else {
            continue;
        };

        let raw_title = card
            .select(&sel_h2)
            .next()
            .map(|h| h.text().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.trim().is_empty())
            .or_else(|| a.value().attr("title").map(str::to_string))
            .unwrap_or_default();
        let extra = format!(
            "{} {}",
            a.value().attr("aria-label").unwrap_or_default(),
            poster_url
        );

        let (clean_title, media_type, year, season, upload_badge) =
            parse_br_upload_title(&raw_title, &extra);
        if clean_title.len() < 2 {
            continue;
        }

        out.push(RecentTorrentUpload {
            id: stable_upload_id("ApacheTorrents", &page_url),
            pre_imdb_id: None,
            source_site: "ApacheTorrents".to_string(),
            page_url,
            clean_title,
            media_type,
            year,
            season,
            imdb_rating: None,
            poster_url,
            upload_badge,
        });
    }

    out
}

pub fn parse_starck_recent_html(html: &str) -> Vec<RecentTorrentUpload> {
    let doc = Html::parse_document(html);
    let Ok(sel_item) = Selector::parse(".item .sub-item, .item") else {
        return Vec::new();
    };
    let Ok(sel_a) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let Ok(sel_title) = Selector::parse("a.title, h3 a") else {
        return Vec::new();
    };
    let Ok(sel_img) = Selector::parse(".post-image-sub[data-bk], img") else {
        return Vec::new();
    };
    let Ok(sel_imdb) = Selector::parse(".sl-p-imdb") else {
        return Vec::new();
    };
    let Ok(sel_year) = Selector::parse(".footer-year") else {
        return Vec::new();
    };
    let Ok(sel_audio) = Selector::parse(".footer-audio-type") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for card in doc.select(&sel_item) {
        let Some(a) = card.select(&sel_a).next() else {
            continue;
        };
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        if !href.contains("/catalog/") {
            continue;
        }
        let Some(page_url) = resolve_abs_url("https://starckfilmes-v34.com/", href) else {
            continue;
        };
        if !seen.insert(page_url.clone()) {
            continue;
        }

        let poster_raw = card
            .select(&sel_img)
            .next()
            .and_then(|el| {
                el.value()
                    .attr("data-bk")
                    .or_else(|| el.value().attr("data-src"))
                    .or_else(|| el.value().attr("src"))
            })
            .unwrap_or_default();
        let Some(poster_url) = resolve_abs_url("https://starckfilmes-v34.com/", poster_raw) else {
            continue;
        };

        let raw_title = card
            .select(&sel_title)
            .next()
            .map(|t| t.text().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.trim().is_empty())
            .or_else(|| a.value().attr("title").map(str::to_string))
            .unwrap_or_default();

        let year_hint = card
            .select(&sel_year)
            .next()
            .map(|y| y.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let audio_hint = card
            .select(&sel_audio)
            .next()
            .map(|x| x.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let imdb_rating = card
            .select(&sel_imdb)
            .next()
            .map(|x| x.text().collect::<Vec<_>>().join(" ").trim().to_string())
            .filter(|r| !r.is_empty() && r != "0" && r != "0.0" && r.chars().any(|c| c.is_ascii_digit()));

        let extra = format!("{year_hint} {audio_hint}");
        let (clean_title, media_type, year, season, upload_badge) =
            parse_br_upload_title(&raw_title, &extra);
        if clean_title.len() < 2 {
            continue;
        }

        out.push(RecentTorrentUpload {
            id: stable_upload_id("StarckFilmes", &page_url),
            pre_imdb_id: None,
            source_site: "StarckFilmes".to_string(),
            page_url,
            clean_title,
            media_type,
            year,
            season,
            imdb_rating,
            poster_url,
            upload_badge,
        });
    }

    out
}

pub fn parse_wordpress_recent_html(
    source_name: &str,
    base_url: &str,
    html: &str,
) -> Vec<RecentTorrentUpload> {
    let doc = Html::parse_document(html);
    let Ok(sel_a) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let Ok(sel_img) = Selector::parse("img") else {
        return Vec::new();
    };

    let base_trimmed = base_url.trim_end_matches('/');
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for a in doc.select(&sel_a) {
        let Some(img) = a.select(&sel_img).next() else {
            continue;
        };
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let Some(page_url) = resolve_abs_url(base_url, href) else {
            continue;
        };
        let low_u = page_url.to_ascii_lowercase();
        if !low_u.starts_with(&base_trimmed.to_ascii_lowercase())
            || low_u.trim_end_matches('/') == base_trimmed.to_ascii_lowercase()
            || low_u.contains("/?s=")
            || low_u.contains("/category/")
            || low_u.contains("/tag/")
            || low_u.contains("/genero/")
            || low_u.contains("/page/")
            || low_u.contains("/feed")
            || low_u.contains("/contato")
            || low_u.contains("/dmca")
        {
            continue;
        }

        let poster_raw = img
            .value()
            .attr("data-src")
            .or_else(|| img.value().attr("data-lazy-src"))
            .or_else(|| img.value().attr("src"))
            .unwrap_or_default();
        let low_p = poster_raw.to_ascii_lowercase();
        if low_p.is_empty()
            || low_p.contains("logo")
            || low_p.contains("cropped-")
            || low_p.contains("histats")
            || low_p.contains("banner")
            || low_p.ends_with(".gif")
        {
            continue;
        }
        let Some(poster_url) = resolve_abs_url(base_url, poster_raw) else {
            continue;
        };
        if !seen.insert(page_url.clone()) {
            continue;
        }

        let raw_title = img
            .value()
            .attr("alt")
            .filter(|s| s.trim().len() >= 2)
            .or_else(|| a.value().attr("title").filter(|s| s.trim().len() >= 2))
            .or_else(|| a.value().attr("aria-label").filter(|s| s.trim().len() >= 2))
            .map(str::to_string)
            .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" "));
        let stripped_ver = raw_title
            .trim()
            .strip_prefix("Ver ")
            .unwrap_or(raw_title.trim());

        let (clean_title, media_type, year, season, upload_badge) =
            parse_br_upload_title(stripped_ver, &page_url);
        if clean_title.len() < 2
            || clean_title.eq_ignore_ascii_case("filmes torrent")
            || clean_title.eq_ignore_ascii_case("free hit counter code")
        {
            continue;
        }

        out.push(RecentTorrentUpload {
            id: stable_upload_id(source_name, &page_url),
            pre_imdb_id: None,
            source_site: source_name.to_string(),
            page_url,
            clean_title,
            media_type,
            year,
            season,
            imdb_rating: None,
            poster_url,
            upload_badge,
        });
    }

    out
}

async fn fetch_site_html(client: &Client, url: &str) -> Option<String> {
    let resp = client
        .get(url)
        .header("User-Agent", BROWSER_UA)
        .header("Accept-Language", "pt-BR,pt;q=0.9")
        .timeout(SOURCE_DEADLINE)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.text().await.ok()
}

#[derive(Debug, Deserialize)]
struct YtsRecentResp {
    data: Option<YtsRecentData>,
}
#[derive(Debug, Deserialize)]
struct YtsRecentData {
    #[serde(default)]
    movies: Vec<YtsRecentMovie>,
}
#[derive(Debug, Deserialize)]
struct YtsRecentMovie {
    #[serde(default)]
    imdb_code: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: Option<u32>,
    #[serde(default)]
    rating: Option<f64>,
    #[serde(default)]
    medium_cover_image: String,
    #[serde(default)]
    url: String,
}

async fn fetch_yts_recent_uploads(client: &Client, page: u32) -> Vec<RecentTorrentUpload> {
    let url = format!(
        "https://movies-api.accel.li/api/v2/list_movies.json?sort_by=date_added&limit=30&page={page}"
    );
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(SOURCE_DEADLINE)
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<YtsRecentResp>().await else {
        return Vec::new();
    };
    let Some(data) = parsed.data else {
        return Vec::new();
    };
    data.movies
        .into_iter()
        .filter(|m| m.imdb_code.starts_with("tt") && !m.title.is_empty())
        .map(|m| RecentTorrentUpload {
            id: m.imdb_code.clone(),
            pre_imdb_id: Some(m.imdb_code.clone()),
            source_site: "YTS".to_string(),
            page_url: if m.url.is_empty() {
                format!("https://www.imdb.com/title/{}/", m.imdb_code)
            } else {
                m.url
            },
            clean_title: m.title,
            media_type: "movie".to_string(),
            year: m.year.map(|y| y.to_string()),
            season: None,
            imdb_rating: m.rating.filter(|&r| r > 0.0).map(|r| format!("{r:.1}")),
            poster_url: m.medium_cover_image,
            upload_badge: Some("English · 1080p/4K".to_string()),
        })
        .collect()
}

async fn fetch_eztv_recent_uploads(client: &Client, page: u32) -> Vec<RecentTorrentUpload> {
    let url = format!("https://eztvx.to/api/get-torrents?limit=50&page={page}");
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(SOURCE_DEADLINE)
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
    let Some(arr) = val.get("torrents").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for t in arr {
        let raw_imdb = t.get("imdb_id").and_then(|v| v.as_str()).unwrap_or_default();
        if raw_imdb.len() < 6 || !raw_imdb.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let tt = format!("tt{raw_imdb}");
        let season = t
            .get("season")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&s| s > 0);
        if !seen.insert((tt.clone(), season)) {
            continue;
        }
        let raw_title = t.get("title").and_then(|v| v.as_str()).unwrap_or_default();
        let clean = raw_title
            .split(" S0")
            .next()
            .or_else(|| raw_title.split(" S1").next())
            .unwrap_or(raw_title)
            .replace('.', " ")
            .trim()
            .to_string();
        if clean.len() < 2 {
            continue;
        }
        let badge = season
            .map(|s| format!("S{s:02} · English"))
            .or_else(|| Some("English".to_string()));
        out.push(RecentTorrentUpload {
            id: tt.clone(),
            pre_imdb_id: Some(tt.clone()),
            source_site: "EZTV".to_string(),
            page_url: format!("https://www.imdb.com/title/{tt}/"),
            clean_title: clean,
            media_type: "series".to_string(),
            year: None,
            season,
            imdb_rating: None,
            poster_url: format!("https://images.metahub.space/poster/medium/{tt}/img"),
            upload_badge: badge,
        });
        if out.len() >= 24 {
            break;
        }
    }
    out
}

/// Scrapes paginated latest uploads ("Recentes", page 1..N) concurrently across sites:
/// - PT-BR mode: ApacheTorrents (`/pagina/{p}/`), StarckFilmes (`/page/{p}/`), BaixeTorrentHD, TorrentFilmesHD, UniversoTorrent
/// - EN mode: YTS Latest Movies + EZTV Latest TV Series (100% English sources!)
pub async fn fetch_recent_torrent_uploads(
    client: &Client,
    page: u32,
    lang: &str,
) -> (Vec<RecentTorrentUpload>, bool) {
    let p = page.clamp(1, 50);
    let is_en = lang.eq_ignore_ascii_case("en");
    let cache_key = format!("{p}:{}", if is_en { "en" } else { "pt-BR" });

    if let Ok(guard) = recent_uploads_cache().lock()
        && let Some((ts, cached, has_next)) = guard.get(&cache_key)
        && ts.elapsed() < TORRENT_CACHE_TTL
    {
        return (cached.clone(), *has_next);
    }

    let apache_url = if p == 1 {
        "https://apachetorrents.com/".to_string()
    } else {
        format!("https://apachetorrents.com/pagina/{p}/")
    };
    let starck_url = if p == 1 {
        "https://starckfilmes-v34.com/".to_string()
    } else {
        format!("https://starckfilmes-v34.com/page/{p}/")
    };
    let baixe_url = if p == 1 {
        "https://www.baixetorrenthd.org/".to_string()
    } else {
        format!("https://www.baixetorrenthd.org/page/{p}/")
    };
    let tfhd_url = if p == 1 {
        "https://www.torrentfilmeshd3.net/".to_string()
    } else {
        format!("https://www.torrentfilmeshd3.net/page/{p}/")
    };
    let univ_url = if p == 1 {
        "https://universotorrent1.com/".to_string()
    } else {
        format!("https://universotorrent1.com/page/{p}/")
    };

    let mut combined: Vec<RecentTorrentUpload> = Vec::new();
    let has_next: bool;

    if is_en {
        let (yts_res, eztv_res) = tokio::join!(
            tokio::time::timeout(SOURCE_DEADLINE, fetch_yts_recent_uploads(client, p)),
            tokio::time::timeout(SOURCE_DEADLINE, fetch_eztv_recent_uploads(client, p)),
        );
        let yts = yts_res.unwrap_or_default();
        let eztv = eztv_res.unwrap_or_default();
        has_next = p < 50 && (yts.len() >= 10 || eztv.len() >= 8);
        combined.extend(yts);
        combined.extend(eztv);
    } else {
        let (apache_h, starck_h, baixe_h, tfhd_h, univ_h) = tokio::join!(
            tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, &apache_url)),
            tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, &starck_url)),
            tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, &baixe_url)),
            tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, &tfhd_url)),
            tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, &univ_url)),
        );

        let mut apache = apache_h
            .ok()
            .flatten()
            .map(|h| parse_apache_recent_html(&h))
            .unwrap_or_default();
        apache.truncate(20);

        let mut starck = starck_h
            .ok()
            .flatten()
            .map(|h| parse_starck_recent_html(&h))
            .unwrap_or_default();
        starck.truncate(20);

        let mut baixe = baixe_h
            .ok()
            .flatten()
            .map(|h| parse_wordpress_recent_html("BaixeTorrentHD", "https://www.baixetorrenthd.org/", &h))
            .unwrap_or_default();
        baixe.truncate(20);

        let mut tfhd = tfhd_h
            .ok()
            .flatten()
            .map(|h| parse_wordpress_recent_html("TorrentFilmesHD", "https://www.torrentfilmeshd3.net/", &h))
            .unwrap_or_default();
        tfhd.truncate(18);

        let mut univ = univ_h
            .ok()
            .flatten()
            .map(|h| parse_wordpress_recent_html("UniversoTorrent", "https://universotorrent1.com/", &h))
            .unwrap_or_default();
        univ.truncate(18);

        has_next = p < 50
            && (apache.len() >= 10
                || starck.len() >= 10
                || baixe.len() >= 10
                || tfhd.len() >= 10
                || univ.len() >= 10);

        // Borrow IMDb ratings from StarckFilmes when another site uploaded the same title
        let mut ratings_by_title: HashMap<String, String> = HashMap::new();
        for item in &starck {
            if let Some(ref r) = item.imdb_rating {
                ratings_by_title.insert(normalize_search_text(&item.clean_title), r.clone());
            }
        }

        combined.reserve(apache.len() + starck.len() + baixe.len() + tfhd.len() + univ.len());
        for mut item in apache
            .into_iter()
            .chain(starck)
            .chain(baixe)
            .chain(tfhd)
            .chain(univ)
        {
            if item.imdb_rating.is_none()
                && let Some(r) = ratings_by_title.get(&normalize_search_text(&item.clean_title))
            {
                item.imdb_rating = Some(r.clone());
            }
            combined.push(item);
        }
    }

    if !combined.is_empty()
        && let Ok(mut guard) = recent_uploads_cache().lock()
    {
        if guard.len() > 24 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), combined.clone(), has_next));
    }

    (combined, has_next)
}

fn extract_imdb_id_from_html(html: &str) -> Option<String> {
    // 1. Prefer explicit `imdb.com/title/tt...` links
    if let Some(pos) = html.find("imdb.com/title/tt") {
        let rest = &html[pos + "imdb.com/title/".len()..];
        let digits: String = rest
            .strip_prefix("tt")
            .unwrap_or_default()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if (7..=9).contains(&digits.len()) {
            return Some(format!("tt{digits}"));
        }
    }

    // 2. Fallback: scan standalone `tt\d{7,9}` tokens
    let bytes = html.as_bytes();
    let mut i = 0;
    while i + 9 <= bytes.len() {
        if bytes[i] == b't' && bytes[i + 1] == b't' && bytes[i + 2].is_ascii_digit() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if prev_ok {
                let mut end = i + 2;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                let digit_len = end - (i + 2);
                let next_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
                if (7..=9).contains(&digit_len) && next_ok {
                    return Some(html[i..end].to_string());
                }
            }
        }
        i += 1;
    }
    None
}

/// Fetches a specific torrent upload page directly (cached 5m) to grab:
/// 1. Embedded IMDb `tt...` ID (when present on the post, e.g. ApacheTorrents)
/// 2. Page synopsis fallback (`meta[name="description"]` / `og:description`)
/// 3. Direct magnets right off the post so even brand-new uploads work with 1 click!
pub async fn fetch_direct_page_details(
    client: &Client,
    source_name: &str,
    page_url: &str,
) -> DirectUploadPageInfo {
    if page_url.trim().is_empty() {
        return DirectUploadPageInfo::default();
    }

    if let Ok(guard) = direct_page_cache().lock()
        && let Some((ts, cached)) = guard.get(page_url)
        && ts.elapsed() < TORRENT_CACHE_TTL
    {
        return cached.clone();
    }

    let Some(html) = tokio::time::timeout(SOURCE_DEADLINE, fetch_site_html(client, page_url))
        .await
        .ok()
        .flatten()
    else {
        return DirectUploadPageInfo::default();
    };

    let imdb_id = extract_imdb_id_from_html(&html);
    let doc = Html::parse_document(&html);
    let synopsis = Selector::parse("meta[name='description'], meta[property='og:description']")
        .ok()
        .and_then(|sel| {
            doc.select(&sel).find_map(|el| {
                let content = el.value().attr("content")?.trim();
                let cleaned = content.split('|').next().unwrap_or(content).trim();
                if cleaned.len() >= 20 {
                    Some(cleaned.to_string())
                } else {
                    None
                }
            })
        });

    let magnets = extract_magnets_from_br_detail_html(source_name, page_url, &html);

    let info = DirectUploadPageInfo {
        imdb_id,
        synopsis,
        magnets,
    };

    if let Ok(mut guard) = direct_page_cache().lock() {
        if guard.len() > 80 {
            guard.clear();
        }
        guard.insert(page_url.to_string(), (Instant::now(), info.clone()));
    }

    info
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent(id: &str, quality: &str, dubbed: bool, cam: bool, pack: bool, seeders: u32) -> CinemaTorrentItem {
        CinemaTorrentItem {
            id: id.into(),
            source: "teste".into(),
            title: format!("Filme {id} {quality}"),
            magnet_uri: String::new(),
            info_hash: id.into(),
            size_label: "—".into(),
            seeders,
            quality_tier: if cam { "cam".into() } else { "excellent".into() },
            quality_label: quality.into(),
            quality_badge_pt: quality.into(),
            quality_badge_en: quality.into(),
            is_cam_or_low_quality: cam,
            audio_kind: if dubbed { "dual".into() } else { "subbed".into() },
            audio_label_pt: if dubbed { "Dual Áudio".into() } else { "Legendado".into() },
            audio_label_en: String::new(),
            is_dubbed_or_dual: dubbed,
            needs_external_subtitle: !dubbed,
            codec_tag: String::new(),
            detected_season: None,
            detected_episode: None,
            is_season_pack: pack,
            season_badge_pt: None,
            season_badge_en: None,
            page_url: None,
        }
    }

    fn ids(items: &[CinemaTorrentItem]) -> Vec<&str> {
        items.iter().map(|t| t.id.as_str()).collect()
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn torrentio_pack_stream_reads_seeders_provider_and_dual_audio() {
        let title = "Game of Thrones 1ª a 8ª Temporada Completa [720p-1080p] [BluRay] [DUAL]\n[COMANDOTORRENTS.COM] Game of Thrones 1ª Temporada Completa 2011 [720p] [DUAL]/Game.Of.Thrones.S01E01.BluRay.720p.DUAL.WWW.COMANDOTORRENTS.COM.mkv\n👤 19 💾 836.41 MB ⚙️ Comando\nDual Audio / 🇬🇧 / 🇵🇹";
        let it = parse_torrentio_stream("Torrentio\n720p", title, HASH).expect("item");
        assert_eq!(it.seeders, 19);
        assert_eq!(it.source, "Comando");
        assert_eq!(it.size_label, "836.41 MB");
        assert!(it.is_dubbed_or_dual);
        assert_eq!(it.audio_kind, "dual");
    }

    #[test]
    fn torrentio_portuguese_flag_counts_as_dubbed_and_english_only_does_not() {
        let pt = parse_torrentio_stream(
            "Torrentio\n1080p",
            "Game.of.Thrones.Completo.1080p.HBO.WEB-DL-PiA\nGame.of.Thrones.S01E01.1080p.mkv\n👤 8 💾 1.62 GB ⚙️ Comando\n🇬🇧 / 🇵🇹",
            HASH,
        )
        .expect("item");
        assert!(pt.is_dubbed_or_dual);
        assert_eq!(pt.seeders, 8);
        let antigo = parse_torrentio_stream(
            "Torrentio\n720p",
            "Game Of Thrones: 1ª Temporada (2011) 720p Dual Audio\n👤 14 💾 505.38 MB ⚙️ BluDV\nDual Audio / 🇵🇹",
            HASH,
        )
        .expect("item");
        assert!(antigo.is_dubbed_or_dual);
        assert_eq!((antigo.seeders, antigo.source.as_str()), (14, "BluDV"));
        let en = parse_torrentio_stream("Torrentio\n1080p", "Game.of.Thrones.S01E01.1080p.WEB\n👤 300 💾 2 GB ⚙️ EZTV\n🇬🇧", HASH)
            .expect("item");
        assert!(!en.is_dubbed_or_dual);
        assert_eq!(en.seeders, 300);
    }

    #[test]
    fn multi_season_packs_cover_the_requested_season() {
        assert_eq!(season_range_in_title("Game of Thrones 1ª até 8ª Temporada (2011) - Dublado"), Some((1, 8)));
        assert_eq!(season_range_in_title("Game.Of.Thrones.S01-S06.1080p.Bluray.x265.DUAL"), Some((1, 6)));
        assert_eq!(season_range_in_title("Game of Thrones 1ª a 8ª Temporada Completa [720p-1080p]"), Some((1, 8)));
        assert_eq!(season_range_in_title("Game of Thrones - Temporadas Completas (1080p)"), Some((1, 99)));
        assert_eq!(season_range_in_title("Breaking Bad Temporadas 1-5 Dual"), Some((1, 5)));
        assert_eq!(season_range_in_title("Game of Thrones 1ª Temporada Completa"), None);
        assert_eq!(season_range_in_title("Game of Thrones S03E04 1080p"), None);
    }

    #[test]
    fn br_search_accepts_links_on_the_redirected_domain_and_prefers_the_season() {
        let html = r#"<a href="https://www.baixetorrent2.org/game-of-thrones-8a-temporada/">Game of Thrones 8ª Temporada Torrent</a>
            <a href="https://www.baixetorrent2.org/game-of-thrones-1a-temporada/">Game of Thrones 1ª Temporada Torrent (2011) Dual Áudio</a>
            <a href="https://www.baixetorrent2.org/category/series/">Game of Thrones séries</a>
            <a href="https://outro.site/game-of-thrones/">Game of Thrones</a>"#;
        let bases = ["https://www.baixetorrenthd.org", "https://www.baixetorrent2.org"];
        let links = pick_post_links(html, &bases, &["Game of Thrones".to_string()], Some("2011"), Some(1));
        assert_eq!(
            links.first().map(String::as_str),
            Some("https://www.baixetorrent2.org/game-of-thrones-1a-temporada/")
        );
        assert!(!links.iter().any(|l| l.contains("outro.site") || l.contains("/category/")), "{links:?}");
    }

    /// Diagnóstico ao vivo: o que cada fonte devolve para Game of Thrones T1 (sem prazo).
    #[tokio::test]
    #[ignore = "diagnóstico ao vivo das fontes de torrent"]
    async fn live_diag_game_of_thrones_sources() {
        let client = crate::scraper::build_http_client().expect("http");
        let (imdb, title, year) = ("tt0944947", "Game of Thrones", Some("2011"));
        let queries = vec![format!("{title} 1ª Temporada"), title.to_string()];
        let targets = vec![title.to_string()];
        let show = |nome: &str, t: std::time::Instant, v: &[CinemaTorrentItem]| {
            let dub = v.iter().filter(|x| x.is_dubbed_or_dual).count();
            eprintln!("{nome:16} {:>5} ms  itens={:<3} dublados={dub}", t.elapsed().as_millis(), v.len());
            for x in v.iter().filter(|x| x.is_dubbed_or_dual).take(2) {
                eprintln!("    dub: {} | seeds {}", x.title.chars().take(90).collect::<String>(), x.seeders);
            }
        };
        for ep in [None, Some(1)] {
            eprintln!("--- episódio {ep:?}");
            let t = std::time::Instant::now();
            let v = query_torrentio(&client, imdb, "series", Some(1), ep.or(Some(1)), false).await;
            show("Torrentio", t, &v);
        }
        for (nome, base) in [
            ("ApacheTorrents", "https://apachetorrents.com"),
            ("BaixeTorrentHD", "https://www.baixetorrenthd.org"),
            ("TorrentFilmesHD", "https://www.torrentfilmeshd3.net"),
            ("UniversoTorrent", "https://universotorrent1.com"),
        ] {
            let t = std::time::Instant::now();
            let v = query_br_wordpress_site(&client, nome, base, &queries, &targets, year, Some(1)).await;
            show(nome, t, &v);
        }
        let t = std::time::Instant::now();
        let v = query_starckfilmes(&client, title, &targets, year).await;
        show("StarckFilmes", t, &v);
        let t = std::time::Instant::now();
        let v = query_apibay(&client, imdb, Some(1), None).await;
        show("apibay", t, &v);
        let t = std::time::Instant::now();
        let v = query_eztv(&client, imdb, Some(1), None).await;
        show("EZTV", t, &v);
        let t = std::time::Instant::now();
        let v = search_cinema_torrents(&client, imdb, "series", title, title, year, Some(1), None, "pt-BR").await;
        show("BUSCA COMPLETA", t, &v);
    }

    #[test]
    fn torrents_show_dubbed_first_then_most_seeders() {
        let mut items = vec![
            torrent("dub-4k-2", "2160p", true, false, false, 2),
            torrent("leg-1080-900", "1080p", false, false, false, 900),
            torrent("dub-1080-500", "1080p", true, false, false, 500),
            torrent("leg-cam-5", "CAM", false, true, false, 5),
            torrent("dual-720-50", "720p", true, false, false, 50),
            torrent("dub-cam-1000", "CAM", true, true, false, 1000),
        ];
        sort_cinema_torrents(&mut items, false);
        assert_eq!(
            ids(&items),
            vec!["dub-1080-500", "dual-720-50", "dub-4k-2", "dub-cam-1000", "leg-1080-900", "leg-cam-5"]
        );
    }

    #[test]
    fn full_season_request_puts_packs_first_then_dubbed_and_seeders() {
        let mut items = vec![
            torrent("ep-dub-300", "1080p", true, false, false, 300),
            torrent("pack-leg-80", "1080p", false, false, true, 80),
            torrent("pack-dub-10", "1080p", true, false, true, 10),
            torrent("pack-dub-40", "720p", true, false, true, 40),
        ];
        sort_cinema_torrents(&mut items, true);
        assert_eq!(ids(&items), vec!["pack-dub-40", "pack-dub-10", "pack-leg-80", "ep-dub-300"]);
    }

    #[test]
    fn quality_verifier_strictly_flags_cam_hdts_and_verifies_official_4k_hevc() {
        let cam = classify_cinema_quality("Dune.Part.Two.2024.HDCAM.1080p.Dublado", "");
        assert!(cam.is_cam);
        assert_eq!(cam.tier, "cam");

        let hdts = classify_cinema_quality("Street.Fighter.2026.HDTS.720p.Dual.Audio", "");
        assert!(hdts.is_cam);
        assert_eq!(hdts.tier, "cam");

        let uhd = classify_cinema_quality(
            "Interstellar.2014.2160p.UHD.BluRay.x265.HDR.Dual.Audio",
            "",
        );
        assert!(!uhd.is_cam);
        assert_eq!(uhd.tier, "excellent");
        assert!(uhd.rank_score > 480);

        let hevc = classify_cinema_quality(
            "Cara-de-Barro.2026.1080p.WEB-DL.HEVC.x265.DUAL.5.1",
            "",
        );
        assert!(!hevc.is_cam);
        assert_eq!(hevc.tier, "excellent");
        assert_eq!(hevc.codec_tag, "1080p HEVC");

        let avc = classify_cinema_quality("Cara-de-Barro.2026.1080p.WEB-DL.x264.DUAL", "");
        assert!(!avc.is_cam);
        assert!(hevc.rank_score > avc.rank_score);
    }

    #[test]
    fn audio_classifier_separates_ptbr_dual_dubbed_from_foreign_audio_needing_srt() {
        let dual = classify_cinema_audio(
            "Interstelar 2014 4K Dual Áudio 5.1 WWW.BLUDV.COM",
            "",
            true,
        );
        assert!(dual.is_dubbed_or_dual);
        assert!(!dual.needs_external_subtitle);
        assert_eq!(dual.kind, "dual");

        let eng = classify_cinema_audio(
            "Interstellar.2014.1080p.BluRay.x265-GalaxyRG",
            "",
            false,
        );
        assert!(!eng.is_dubbed_or_dual);
        assert!(eng.needs_external_subtitle);
        assert_eq!(eng.kind, "original");

        // Hindi+English Dual Audio must NOT be misclassified as PT-BR Dual Audio!
        let hindi_dual = classify_cinema_audio(
            "Interstellar (2014) 2160p REMUX Dual Audio [Hindi English]",
            "",
            false,
        );
        assert!(!hindi_dual.is_dubbed_or_dual);
        assert!(hindi_dual.needs_external_subtitle);
    }

    #[test]
    fn parses_starckfilmes_inline_json_magnets() {
        let sample = r#"
        [{fileType:"movie",titleOpt:"Download",audioType:"Dual Áudio",resolution:"1080p",size:"2.94 GB",dynamicRange:"MKV",url:"magnet:?xt=urn:btih:194c46abee4b3a2b06c9c2a7b938c965303b7dde&dn=Street.Fighter.2026.WEB-DL.1080p.x264.DUAL.5.1-STARCKFILMES"}]
        "#;
        let items = parse_starckfilmes_inline_magnets(
            sample,
            &["Street Fighter".to_string()],
            Some("2026"),
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source, "StarckFilmes");
        assert!(!items[0].is_cam_or_low_quality);
        assert!(items[0].is_dubbed_or_dual);
        assert_eq!(items[0].size_label, "2.94 GB");
    }

    #[test]
    fn detects_series_season_packs_and_individual_episodes() {
        let (s, ep_n, is_pack, badge_pt, _) = detect_season_episode_info(
            "Cidade de Deus: A Luta Não Para 2ª Temporada Completa (2026) WEB-DL 1080p Dual Áudio",
            "",
        );
        assert_eq!(s, Some(2));
        assert_eq!(ep_n, None);
        assert!(is_pack);
        assert_eq!(badge_pt.as_deref(), Some("2ª Temporada Completa"));

        let (s2, ep2, pack2, badge2_pt, _) = detect_season_episode_info(
            "Breaking.Bad.S02E04.1080p.BluRay.x265-RARBG",
            "",
        );
        assert_eq!(s2, Some(2));
        assert_eq!(ep2, Some(4));
        assert!(!pack2);
        assert_eq!(badge2_pt.as_deref(), Some("2ª Temporada · Ep 04"));

        let (s3, ep3, pack3, badge3_pt, _) = detect_season_episode_info(
            "Breaking.Bad.S01.COMPLETE.1080p.BluRay.x265",
            "",
        );
        assert_eq!(s3, Some(1));
        assert_eq!(ep3, None);
        assert!(pack3);
        assert_eq!(badge3_pt.as_deref(), Some("1ª Temporada Completa"));
    }

    #[tokio::test]
    #[ignore = "live multi-source cinema torrent & IMDb PT-BR hub integration test"]
    async fn live_verify_imdb_ptbr_and_multi_source_movie_torrents() {
        use std::time::Instant;

        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = std::sync::Arc::new(std::sync::Mutex::new(
            crate::store::CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        // 1. Verify IMDb PT-BR Catalog + lightweight UX380 posters + HD /medium/ wallpapers + TTL Cache speed
        let t0 = Instant::now();
        let cat = crate::cinema_api::fetch_cinema_catalog(&client, "movies_popular", None, None, 1, "pt-BR")
            .await
            .expect("cinema catalog");
        let cold_cat_ms = t0.elapsed().as_millis();
        let t1 = Instant::now();
        let _cat_cached = crate::cinema_api::fetch_cinema_catalog(&client, "movies_popular", None, None, 1, "pt-BR")
            .await
            .expect("cached cinema catalog");
        let warm_cat_ms = t1.elapsed().as_millis();
        println!("CATALOG: cold={cold_cat_ms}ms | cached={warm_cat_ms}ms | count={}", cat.items.len());
        assert!(!cat.items.is_empty(), "catalog should have movies");
        assert!(!cat.hero_items.is_empty(), "hero should have backdrop movies");
        assert!(warm_cat_ms < 50, "cached catalog must return instantly");

        // Verify resized UX600 Amazon posters (unified HD across grid & detail modal)
        for item in &cat.items {
            if item.poster_url.contains("media-amazon.com") {
                assert!(
                    item.poster_url.contains("_UX600_"),
                    "Amazon poster must be resized to UX600: {}",
                    item.poster_url
                );
            }
        }

        let wps = crate::cinema_api::fetch_cinema_wallpapers(&client, "pt-BR")
            .await
            .expect("cinema wallpapers");
        assert!(!wps.is_empty(), "HD cinema wallpapers should not be empty");
        assert!(
            wps.iter().all(|w| !w.image_url.contains("/background/large/")),
            "cinema wallpapers must use lightweight HD /medium/ instead of heavy 4K /large/"
        );

        // 2. Verify decoupled fast IMDb Meta + Sequels on Duna (tt1160419)
        let t_meta = Instant::now();
        let dune_meta = crate::cinema_api::fetch_cinema_meta(&client, &store, "tt1160419", "movie", "pt-BR")
            .await
            .expect("dune meta");
        let meta_ms = t_meta.elapsed().as_millis();
        println!(
            "DUNA META ({meta_ms}ms): {} | sequels={} -> {:?}",
            dune_meta.media.title_pt,
            dune_meta.sequels.len(),
            dune_meta
                .sequels
                .iter()
                .map(|s| format!("{} ({})", s.media.title_pt, s.relation_pt))
                .collect::<Vec<_>>()
        );
        assert!(!dune_meta.sequels.is_empty(), "Dune must return franchise sequels");
        assert!(
            dune_meta.sequels.iter().any(|s| s.media.imdb_id == "tt15239678"),
            "Dune sequels must include Dune: Part Two (tt15239678)"
        );

        // 3. Verify full IMDb PT-BR Hub on Interestelar (tt0816692) + torrent speed deadline
        let t_hub = Instant::now();
        let hub = crate::cinema_api::fetch_cinema_hub(
            &client,
            &store,
            "tt0816692",
            "movie",
            None,
            None,
            "pt-BR",
        )
        .await
        .expect("interstellar hub");
        let hub_ms = t_hub.elapsed().as_millis();

        println!(
            "HUB ({hub_ms}ms): {} ({}) | IMDb {:?} ({:?} votes) | Reviews={} | Torrents={} | Good={} | PT-BR Audio={}",
            hub.media.title_pt,
            hub.media.title_original,
            hub.media.imdb_rating,
            hub.media.vote_count,
            hub.reviews.len(),
            hub.torrents.len(),
            hub.has_good_quality,
            hub.has_ptbr_audio
        );
        assert_eq!(hub.media.title_pt, "Interestelar");
        assert!(hub.media.imdb_rating.is_some());
        assert!(!hub.reviews.is_empty(), "IMDb reviews should be populated");
        assert!(!hub.torrents.is_empty(), "Multi-source torrents should not be empty");
        assert!(hub.has_good_quality, "Interstellar must detect verified Official quality");
        assert!(hub.has_ptbr_audio, "Interstellar must detect PT-BR Dual/Dublado audio");

        // 4. Verify TV Series Season Pack & Season Badge labeling on Breaking Bad Season 2
        let t_ser = Instant::now();
        let bb_s2 = crate::cinema_api::fetch_cinema_torrents_summary(
            &client,
            "tt0903747",
            "series",
            "Breaking Bad",
            "Breaking Bad",
            Some("2008"),
            Some(2),
            None,
            None,
            None,
            "pt-BR",
        )
        .await
        .expect("breaking bad s2");
        println!(
            "SERIES S2 ({}ms): torrents={} | sample badges={:?}",
            t_ser.elapsed().as_millis(),
            bb_s2.torrents.len(),
            bb_s2
                .torrents
                .iter()
                .take(4)
                .map(|t| (&t.source, &t.season_badge_pt, &t.title))
                .collect::<Vec<_>>()
        );
        assert!(!bb_s2.torrents.is_empty(), "Breaking Bad S2 should find torrents");
        assert!(
            bb_s2.torrents.iter().any(|t| t.detected_season == Some(2)),
            "Breaking Bad S2 torrents must carry detected_season == Some(2)"
        );
    }

    #[test]
    fn parses_br_upload_titles_and_apache_starck_cards() {
        let (title, mtype, year, season, badge) = parse_br_upload_title(
            "Cidade de Deus: A Luta Não Para - 2ª Temporada Torrent Nacional (Série de 2026)",
            "",
        );
        assert_eq!(title, "Cidade de Deus: A Luta Não Para");
        assert_eq!(mtype, "series");
        assert_eq!(year.as_deref(), Some("2026"));
        assert_eq!(season, Some(2));
        assert_eq!(badge.as_deref(), Some("2ª Temp · Nacional"));

        let (m_title, m_type, m_year, m_season, m_badge) = parse_br_upload_title(
            "Espiral de Loucura Torrent Dublado (Filme de 2023)",
            "",
        );
        assert_eq!(m_title, "Espiral de Loucura");
        assert_eq!(m_type, "movie");
        assert_eq!(m_year.as_deref(), Some("2023"));
        assert_eq!(m_season, None);
        assert_eq!(m_badge.as_deref(), Some("Dublado"));

        let apache_sample = r#"
        <div class="capa-item">
          <a href="https://apachetorrents.com/espiral-de-loucura-baixar-torrent/" title="Espiral de Loucura Torrent Dublado Download">
            <img src="https://cdn.apachetorrents.com/poster/2026/12/espiral-de-loucura-2023-filmes-capa.webp" />
          </a>
          <h2 class="capa-titulo"><a href="https://apachetorrents.com/espiral-de-loucura-baixar-torrent/">Espiral de Loucura Torrent Dublado<br>(Filme de 2023)</a></h2>
        </div>
        "#;
        let parsed_ap = parse_apache_recent_html(apache_sample);
        assert_eq!(parsed_ap.len(), 1);
        assert_eq!(parsed_ap[0].clean_title, "Espiral de Loucura");
        assert_eq!(parsed_ap[0].source_site, "ApacheTorrents");
        assert_eq!(parsed_ap[0].year.as_deref(), Some("2023"));

        let starck_sample = r#"
        <div class="item"><div class="sub-item">
          <a href="https://starckfilmes-v34.com/catalog/cara-de-barro-2026-05-12-2026/">
            <div class="sl-p-imdb">7.4</div>
            <div class="post-image-sub" data-bk="https://starckfilmes-v34.com/img/cara.webp"></div>
          </a>
          <h3><a class="title" href="https://starckfilmes-v34.com/catalog/cara-de-barro-2026-05-12-2026/">Cara-de-Barro</a></h3>
          <div><span class="footer-year">2026</span><span class="footer-audio-type">Dual Áudio</span></div>
        </div></div>
        "#;
        let parsed_st = parse_starck_recent_html(starck_sample);
        assert_eq!(parsed_st.len(), 1);
        assert_eq!(parsed_st[0].clean_title, "Cara-de-Barro");
        assert_eq!(parsed_st[0].imdb_rating.as_deref(), Some("7.4"));
        assert_eq!(parsed_st[0].upload_badge.as_deref(), Some("Dual Áudio"));
    }

    #[tokio::test]
    #[ignore = "live test for recent torrent uploads tab & direct ApacheTorrents resolution"]
    async fn live_verify_recent_torrent_uploads_and_direct_resolution() {
        use std::time::Instant;

        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = std::sync::Arc::new(std::sync::Mutex::new(
            crate::store::CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        let t0 = Instant::now();
        let cat = crate::cinema_api::fetch_cinema_catalog(&client, "recent_uploads", None, None, 1, "pt-BR")
            .await
            .expect("recent uploads catalog p1");
        let ms = t0.elapsed().as_millis();

        let apache_count = cat
            .items
            .iter()
            .filter(|i| i.source_site.as_deref() == Some("ApacheTorrents"))
            .count();
        let sites: HashSet<_> = cat
            .items
            .iter()
            .filter_map(|i| i.source_site.as_deref())
            .collect();
        let synced_imdb_count = cat
            .items
            .iter()
            .filter(|i| i.imdb_id.starts_with("tt"))
            .count();
        println!(
            "RECENT UPLOADS P1 ({ms}ms): total={} | apache={} | upfront_imdb_synced={} | has_next={} | sites={:?}",
            cat.items.len(),
            apache_count,
            synced_imdb_count,
            cat.has_next_page,
            sites
        );
        assert!(cat.items.len() >= 20, "should aggregate at least 20 recent uploads on p1");
        assert!(apache_count >= 10, "ApacheTorrents should return recent uploads on p1");
        assert!(cat.has_next_page, "recent uploads must have next page");
        assert!(
            synced_imdb_count >= 15,
            "recent uploads must be synced upfront with real IMDb tt... IDs before clicking"
        );

        // Verify Page 2 pagination returns older distinct uploads!
        let cat_p2 = crate::cinema_api::fetch_cinema_catalog(&client, "recent_uploads", None, None, 2, "pt-BR")
            .await
            .expect("recent uploads catalog p2");
        let p1_ids: HashSet<_> = cat.items.iter().map(|i| i.title_pt.as_str()).collect();
        let p2_new = cat_p2
            .items
            .iter()
            .filter(|i| !p1_ids.contains(i.title_pt.as_str()))
            .count();
        println!(
            "RECENT UPLOADS P2: total={} | distinct_from_p1={} | has_next={}",
            cat_p2.items.len(),
            p2_new,
            cat_p2.has_next_page
        );
        assert!(cat_p2.items.len() >= 20, "page 2 should also return 20+ older uploads");
        assert!(p2_new >= 15, "page 2 must show older distinct uploads from page 1");

        // Verify English mode recent uploads (YTS + EZTV with IMDb IDs) & English cinema torrent priority!
        let cat_en = crate::cinema_api::fetch_cinema_catalog(&client, "recent_uploads", None, None, 1, "en")
            .await
            .expect("recent uploads EN");
        let en_sites: HashSet<_> = cat_en
            .items
            .iter()
            .filter_map(|i| i.source_site.as_deref())
            .collect();
        println!(
            "RECENT UPLOADS EN: total={} | sites={:?}",
            cat_en.items.len(),
            en_sites
        );
        assert!(cat_en.items.len() >= 15, "English recent uploads should populate via YTS/EZTV");
        assert!(
            !en_sites.contains("StarckFilmes"),
            "English recent uploads must only show English sources (YTS/EZTV)"
        );

        // Also verify expanded Cinema upcoming schedule (all airing series + all IMDb upcoming movies!)
        let sched = crate::cinema_api::fetch_cinema_schedule(&client, &store, "pt-BR")
            .await
            .expect("cinema schedule");
        println!(
            "CINEMA SCHEDULE: upcoming_series={} | upcoming_movies={}",
            sched.upcoming_series.len(),
            sched.upcoming_movies.len()
        );
        for s in sched.upcoming_series.iter().take(5) {
            println!(
                "  SERIES: {} | {:?} | {} ({})",
                s.media.title_pt, s.episode_badge_pt, s.date_label_pt, s.countdown_pt
            );
        }
        for m in sched.upcoming_movies.iter().take(5) {
            println!(
                "  MOVIE: {} | {} ({}) | unreleased={}",
                m.media.title_pt, m.date_label_pt, m.countdown_pt, m.media.is_unreleased
            );
        }
        assert!(
            sched.upcoming_series.len() >= 15,
            "cinema schedule should sync comprehensive airing/upcoming series (got {})",
            sched.upcoming_series.len()
        );
        assert!(
            sched.upcoming_movies.len() >= 30,
            "cinema schedule should sync comprehensive upcoming IMDb movies (got {})",
            sched.upcoming_movies.len()
        );
        assert!(
            sched.upcoming_movies.iter().all(|m| m.media.is_unreleased),
            "upcoming schedule movies must be marked is_unreleased=true"
        );

        // Resolve first ApacheTorrents upload end-to-end (meta + direct magnets)
        let first_ap = cat
            .items
            .iter()
            .find(|i| i.source_site.as_deref() == Some("ApacheTorrents"))
            .expect("at least one ApacheTorrents item");

        let meta = crate::cinema_api::fetch_cinema_meta_resolved(
            &client,
            &store,
            &first_ap.imdb_id,
            &first_ap.media_type,
            "pt-BR",
            Some(&first_ap.title_pt),
            first_ap.year.as_deref(),
            Some(&first_ap.poster_url),
            first_ap.source_site.as_deref(),
            first_ap.source_page_url.as_deref(),
            first_ap.upload_season,
        )
        .await
        .expect("resolved upload meta");

        let torrents = crate::cinema_api::fetch_cinema_torrents_summary(
            &client,
            &meta.media.imdb_id,
            &meta.media.media_type,
            &meta.media.title_pt,
            &meta.media.title_original,
            meta.media.year.as_deref(),
            first_ap.upload_season,
            None,
            first_ap.source_site.as_deref(),
            first_ap.source_page_url.as_deref(),
            "pt-BR",
        )
        .await
        .expect("resolved upload torrents");

        println!(
            "RESOLVED UPLOAD: {} -> imdb={} | torrents={} | first_source={:?}",
            meta.media.title_pt,
            meta.media.imdb_id,
            torrents.torrents.len(),
            torrents.torrents.first().map(|t| (&t.source, &t.quality_badge_pt))
        );
        assert!(
            !torrents.torrents.is_empty(),
            "clicking a recent ApacheTorrents upload must yield direct downloadable magnets"
        );
    }
}

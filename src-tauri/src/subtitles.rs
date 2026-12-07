use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::torrent_engine::sanitize_windows_folder_name;

const OPENSUBTITLES_V3_BASE: &str = "https://opensubtitles-v3.strem.io/subtitles";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCandidate {
    pub id: String,
    pub url: String,
    pub lang: String,
    pub file_name: String,
    pub release_name: String,
    pub release_format: String,
    pub score: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedSubtitleResult {
    pub saved_path: String,
    pub file_name: String,
    pub lang: String,
    pub source_release: String,
}

#[derive(Debug, Deserialize)]
struct OpenSubsResponse {
    #[serde(default)]
    subtitles: Vec<RawOpenSub>,
}

#[derive(Debug, Deserialize)]
struct RawOpenSub {
    #[serde(default)]
    id: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    lang: String,
    #[serde(rename = "subtitleFileName", default)]
    subtitle_file_name: String,
    #[serde(rename = "movieReleaseName", default)]
    movie_release_name: String,
    #[serde(rename = "releaseFormat", default)]
    release_format: String,
    #[serde(rename = "SubEncoding", default)]
    sub_encoding: String,
}

/// Scores a subtitle candidate for `target_lang` (`"pt-BR"` or `"en"`) against the
/// downloaded torrent release name so BluRay/WEB-DL rips get properly synced `.srt` files.
pub fn score_subtitle_match_for_lang(
    lang: &str,
    sub_name: &str,
    sub_release: &str,
    sub_format: &str,
    sub_encoding: &str,
    torrent_release_hint: Option<&str>,
    target_lang: &str,
) -> i32 {
    let mut score = 0i32;
    let lang_low = lang.to_ascii_lowercase();
    let want_en = target_lang.to_ascii_lowercase().starts_with("en");

    if want_en {
        if lang_low == "eng" || lang_low == "en" || lang_low == "en-us" || lang_low == "en-gb" {
            score += 500;
        } else {
            return -1000;
        }
    } else if lang_low == "pob" || lang_low == "pt-br" || lang_low == "pb" {
        score += 500;
    } else if lang_low == "por" || lang_low == "pt" {
        score += 320;
    } else {
        return -1000;
    }

    let combined = format!("{sub_name} {sub_release} {sub_format}").to_ascii_lowercase();
    let hint = torrent_release_hint.unwrap_or_default().to_ascii_lowercase();

    let hint_is_cam = hint.contains("cam") || hint.contains("hdts") || hint.contains("telesync");
    let sub_is_cam = combined.contains("cam")
        || combined.contains("hdts")
        || combined.contains("telesync")
        || combined.contains("telecine")
        || combined.contains("dvdscr")
        || combined.contains("r6");

    if hint_is_cam == sub_is_cam {
        score += 180;
    } else if !hint_is_cam && sub_is_cam {
        // Strongly avoid CAM subtitles when downloading a proper BluRay / WEB-DL movie!
        score -= 260;
    }

    let hint_bluray = hint.contains("bluray") || hint.contains("bdrip") || hint.contains("brrip");
    let sub_bluray =
        combined.contains("bluray") || combined.contains("bdrip") || combined.contains("brrip");
    let hint_web = hint.contains("web-dl") || hint.contains("webrip") || hint.contains("web");
    let sub_web =
        combined.contains("web-dl") || combined.contains("webrip") || combined.contains("web");

    if (hint_bluray && sub_bluray) || (hint_web && sub_web) {
        score += 140;
    } else if sub_bluray || sub_web {
        score += 65;
    }

    // Bonus for matching release group tokens (e.g., YIFY, GalaxyRG, RARBG, Sparks, PSA, FGT)
    if !hint.is_empty() {
        for token in hint
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| t.len() >= 4)
        {
            if !matches!(
                token,
                "1080p" | "720p" | "2160p" | "x264" | "x265" | "hevc" | "bluray" | "webrip"
            ) && combined.contains(token)
            {
                score += 45;
            }
        }
    }

    if sub_encoding.eq_ignore_ascii_case("utf-8") {
        score += 20;
    }

    score
}

#[cfg(test)]
pub fn score_subtitle_match(
    lang: &str,
    sub_name: &str,
    sub_release: &str,
    sub_format: &str,
    sub_encoding: &str,
    torrent_release_hint: Option<&str>,
) -> i32 {
    score_subtitle_match_for_lang(
        lang,
        sub_name,
        sub_release,
        sub_format,
        sub_encoding,
        torrent_release_hint,
        "pt-BR",
    )
}

pub async fn fetch_subtitles_for_lang(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    season: Option<u32>,
    episode: Option<u32>,
    torrent_release_hint: Option<&str>,
    target_lang: &str,
) -> AppResult<Vec<SubtitleCandidate>> {
    let clean_id = imdb_id.trim();
    if !clean_id.starts_with("tt") {
        return Err(AppError::Validation("IMDb ID inválido para legenda".into()));
    }

    let want_en = target_lang.to_ascii_lowercase().starts_with("en");
    let url = if media_type == "series"
        && let (Some(s), Some(e)) = (season, episode)
    {
        format!("{OPENSUBTITLES_V3_BASE}/series/{clean_id}:{s}:{e}.json")
    } else {
        format!("{OPENSUBTITLES_V3_BASE}/movie/{clean_id}.json")
    };

    let resp = client
        .get(&url)
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(12))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Ok(Vec::new());
    }

    let parsed = resp.json::<OpenSubsResponse>().await.unwrap_or(OpenSubsResponse {
        subtitles: Vec::new(),
    });

    let mut out: Vec<SubtitleCandidate> = parsed
        .subtitles
        .into_iter()
        .filter(|s| !s.url.trim().is_empty())
        .filter_map(|s| {
            let sc = score_subtitle_match_for_lang(
                &s.lang,
                &s.subtitle_file_name,
                &s.movie_release_name,
                &s.release_format,
                &s.sub_encoding,
                torrent_release_hint,
                target_lang,
            );
            if sc < 0 {
                return None;
            }
            let lang_tag = if want_en {
                "EN".to_string()
            } else if s.lang.eq_ignore_ascii_case("pob") {
                "PT-BR".to_string()
            } else {
                "PT".to_string()
            };
            let ext_suffix = if want_en { "en" } else { "pt-BR" };
            Some(SubtitleCandidate {
                id: s.id,
                url: s.url,
                lang: lang_tag,
                file_name: if s.subtitle_file_name.trim().is_empty() {
                    format!("{clean_id}.{ext_suffix}.srt")
                } else {
                    s.subtitle_file_name
                },
                release_name: s.movie_release_name,
                release_format: s.release_format,
                score: sc,
            })
        })
        .collect();

    out.sort_by_key(|a| std::cmp::Reverse(a.score));
    Ok(out)
}

/// Automatically downloads the highest-scoring `.srt` subtitle for `target_lang` (`"pt-BR"` or `"en"`) into `target_folder`.
#[allow(clippy::too_many_arguments)]
pub async fn download_best_subtitle_for_lang(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    title: &str,
    season: Option<u32>,
    episode: Option<u32>,
    torrent_release_hint: Option<&str>,
    target_folder: &Path,
    target_lang: &str,
) -> AppResult<Option<DownloadedSubtitleResult>> {
    let candidates = fetch_subtitles_for_lang(
        client,
        imdb_id,
        media_type,
        season,
        episode,
        torrent_release_hint,
        target_lang,
    )
    .await?;

    if candidates.is_empty() {
        return Ok(None);
    }

    fs::create_dir_all(target_folder)?;

    let want_en = target_lang.to_ascii_lowercase().starts_with("en");
    let lang_suffix = if want_en { "en" } else { "pt-BR" };
    let safe_title = sanitize_windows_folder_name(title);
    let target_filename = match (season, episode) {
        (Some(s), Some(e)) => format!("{safe_title} - S{s:02}E{e:02}.{lang_suffix}.srt"),
        _ => format!("{safe_title}.{lang_suffix}.srt"),
    };

    for cand in candidates.into_iter().take(4) {
        let Ok(resp) = client
            .get(&cand.url)
            .header("User-Agent", BROWSER_UA)
            .timeout(Duration::from_secs(14))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(raw_bytes) = resp.bytes().await else {
            continue;
        };
        if raw_bytes.len() < 40 {
            continue;
        }

        let text = String::from_utf8_lossy(&raw_bytes);
        if !text.contains("-->") {
            continue;
        }

        let out_path: PathBuf = target_folder.join(&target_filename);
        fs::write(&out_path, text.as_bytes())?;

        return Ok(Some(DownloadedSubtitleResult {
            saved_path: out_path.to_string_lossy().to_string(),
            file_name: target_filename,
            lang: cand.lang,
            source_release: if cand.release_name.is_empty() {
                cand.file_name
            } else {
                cand.release_name
            },
        }));
    }

    Ok(None)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub async fn download_best_ptbr_subtitle(
    client: &Client,
    imdb_id: &str,
    media_type: &str,
    title: &str,
    season: Option<u32>,
    episode: Option<u32>,
    torrent_release_hint: Option<&str>,
    target_folder: &Path,
) -> AppResult<Option<DownloadedSubtitleResult>> {
    download_best_subtitle_for_lang(
        client,
        imdb_id,
        media_type,
        title,
        season,
        episode,
        torrent_release_hint,
        target_folder,
        "pt-BR",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_scorer_prefers_pob_and_avoids_cam_subs_for_bluray_downloads() {
        let cam_sub = score_subtitle_match(
            "pob",
            "Interstellar.2014.HDCAM.x264-SUMO.srt",
            "Interstellar.2014.HDCAM",
            "Cam",
            "UTF-8",
            Some("Interstellar.2014.1080p.BluRay.x265-GalaxyRG"),
        );
        let bluray_sub = score_subtitle_match(
            "pob",
            "Interstellar.2014.1080p.BluRay.x265-GalaxyRG.srt",
            "Interstellar.2014.1080p.BluRay.x265-GalaxyRG",
            "BluRay",
            "UTF-8",
            Some("Interstellar.2014.1080p.BluRay.x265-GalaxyRG"),
        );
        let eng_sub = score_subtitle_match(
            "eng",
            "Interstellar.2014.1080p.BluRay.srt",
            "Interstellar.2014.1080p.BluRay",
            "BluRay",
            "UTF-8",
            Some("Interstellar.2014.1080p.BluRay"),
        );

        assert!(bluray_sub > cam_sub + 300);
        assert!(eng_sub < 0);

        // Verify English target language mode prioritizes `eng` and ignores `pob`
        let en_for_en = score_subtitle_match_for_lang(
            "eng",
            "Interstellar.2014.1080p.BluRay.srt",
            "Interstellar.2014.1080p.BluRay",
            "BluRay",
            "UTF-8",
            Some("Interstellar.2014.1080p.BluRay"),
            "en",
        );
        let pt_for_en = score_subtitle_match_for_lang(
            "pob",
            "Interstellar.2014.1080p.BluRay.srt",
            "Interstellar.2014.1080p.BluRay",
            "BluRay",
            "UTF-8",
            Some("Interstellar.2014.1080p.BluRay"),
            "en",
        );
        assert!(en_for_en > 600);
        assert!(pt_for_en < 0);
    }

    #[tokio::test]
    #[ignore = "live network test against opensubtitles-v3.strem.io"]
    async fn live_download_ptbr_subtitle_for_interstellar() {
        let client = crate::scraper::build_http_client().expect("http");
        let dir = tempfile::tempdir().expect("tempdir");
        let res = download_best_ptbr_subtitle(
            &client,
            "tt0816692",
            "movie",
            "Interestelar",
            None,
            None,
            Some("Interstellar.2014.1080p.BluRay.x265"),
            dir.path(),
        )
        .await
        .expect("subtitle request")
        .expect("expected PT-BR subtitle");

        let content = fs::read_to_string(&res.saved_path).expect("read saved srt");
        assert!(content.contains("-->"));
        assert!(content.len() > 2000);
    }
}

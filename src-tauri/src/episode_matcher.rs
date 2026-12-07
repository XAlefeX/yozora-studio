use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::mal::normalize_search_text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpisodeKind {
    Single(u32),
    Range(u32, u32),
    FullBatch,
    SpecialOrMovie,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTorrentRelease {
    pub kind: EpisodeKind,
    pub detected_season: Option<u32>,
}

/// Scores release quality strictly prioritizing:
/// 1st: 1080p HEVC / x265 / H.265 (+450)
/// 2nd: 1080p normal AVC / x264 / H.264 (+320)
/// 3rd: HEVC without explicit res or 1080p AV1/BD (+260)
/// 4th: 720p (+110)
/// 5th: 480p / SD (+20)
pub fn score_video_quality_preference(title_or_label: &str, codec_tag: &str) -> i32 {
    let low = format!("{} {}", title_or_label, codec_tag).to_ascii_lowercase();
    let is_hevc = low.contains("hevc")
        || low.contains("x265")
        || low.contains("h.265")
        || low.contains("h265")
        || low.contains("hvenc");
    let is_av1 = low.contains("av1");
    let is_1080 = low.contains("1080");
    let is_720 = low.contains("720");
    let is_480 = low.contains("480") || low.contains("360");

    if is_1080 && is_hevc {
        450
    } else if is_hevc && !is_720 && !is_480 {
        410
    } else if is_1080 && !is_av1 {
        320
    } else if is_1080 && is_av1 {
        270
    } else if is_720 && is_hevc {
        140
    } else if is_720 {
        110
    } else if is_480 {
        20
    } else {
        180
    }
}

/// Cleans messy downloaded folder names such as:
/// `"Shinja Zero no Megami-sama ... - AniLiberty [WEBRip 1080p HEVC]"`
/// -> `"Shinja Zero no Megami-sama ..."`
pub fn clean_folder_anime_name(raw_folder: &str) -> String {
    // 1. Remove [...] and (...) groups containing release/tech metadata
    let mut out = String::with_capacity(raw_folder.len());
    let mut bracket_depth = 0usize;
    let mut paren_buf = String::new();
    let mut in_paren = false;

    for ch in raw_folder.chars() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            '(' if bracket_depth == 0 => {
                in_paren = true;
                paren_buf.clear();
            }
            ')' if bracket_depth == 0 && in_paren => {
                in_paren = false;
                let pl = paren_buf.to_ascii_lowercase();
                let is_tech = pl.contains("1080")
                    || pl.contains("720")
                    || pl.contains("hevc")
                    || pl.contains("web")
                    || pl.contains("bd")
                    || pl.contains("bluray")
                    || pl.contains("dual")
                    || pl.contains("dub")
                    || pl.contains("pt-br")
                    || pl.chars().all(|c| c.is_ascii_digit() || c == '-');
                if !is_tech {
                    out.push('(');
                    out.push_str(&paren_buf);
                    out.push(')');
                }
            }
            _ if bracket_depth > 0 => {}
            _ if in_paren => paren_buf.push(ch),
            '_' => out.push(' '),
            _ => out.push(ch),
        }
    }

    // 2. Strip trailing release group suffixes like " - AniLiberty", " - Erai-raws", " - SubsPlease"
    let release_groups = [
        "aniliberty",
        "anilibria",
        "erai-raws",
        "subsplease",
        "toonshub",
        "varyg",
        "darkmahou",
        "judas",
        "ember",
        "dual audio",
        "dublado",
        "legendado",
        "webrip",
        "web-dl",
        "bluray",
        "1080p",
        "720p",
        "hevc",
        "x265",
        "x264",
    ];

    let mut trimmed = out.trim().to_string();
    if let Some(dash_pos) = trimmed.rfind(" - ") {
        let suffix_low = trimmed[dash_pos + 3..].trim().to_ascii_lowercase();
        if release_groups.iter().any(|rg| suffix_low.contains(rg)) {
            trimmed.truncate(dash_pos);
        }
    }

    trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(['-', ' ', '.'])
        .to_string()
}

/// Extracts a clean candidate anime title from a video filename inside a folder, e.g.:
/// `"[Erai-raws] Saikyosoubi - 01 [1080p...].mkv"` -> `Some("Saikyosoubi")`
/// `"The.Apothecary.Diaries.S03E06.The.Paper.Village.1080p.mkv"` -> `Some("The Apothecary Diaries")`
pub fn extract_title_hint_from_video_filename(filename: &str) -> Option<String> {
    let base = strip_video_ext(filename.trim());
    // Strip leading "[Group]" tags
    let mut s = base.trim();
    while s.starts_with('[') {
        if let Some(end) = s.find(']') {
            s = s[end + 1..].trim();
        } else {
            break;
        }
    }
    // Replace underscores and dots with spaces
    let spaced: String = s
        .chars()
        .map(|c| if c == '_' || c == '.' { ' ' } else { c })
        .collect();

    // Cut before SxxExx, S01 - xx, - 01, [01], 1080p, etc.
    let low = spaced.to_ascii_lowercase();
    let mut cut = spaced.len();

    // Cut at " - <digits>"
    let bytes = low.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b' '
            && bytes[i + 1] == b'-'
            && bytes[i + 2] == b' '
            && bytes.get(i + 3).is_some_and(|b| b.is_ascii_digit())
        {
            cut = cut.min(i);
            break;
        }
    }

    // Cut at `[01]` or `[hevc]`
    if let Some(b_idx) = spaced.find('[') {
        cut = cut.min(b_idx);
    }

    // Cut at ` s01` / ` s02` / ` s03` / ` ep01` / ` 1080p` / ` 720p`
    let words: Vec<&str> = spaced[..cut].split_whitespace().collect();
    let mut kept = Vec::new();
    for w in words {
        let wl = w.to_ascii_lowercase();
        let is_sxx = wl.starts_with('s')
            && wl.len() >= 2
            && wl[1..]
                .chars()
                .all(|c| c.is_ascii_digit() || c == 'e');
        let is_ep = wl.starts_with("ep")
            && wl.len() > 2
            && wl[2..].chars().all(|c| c.is_ascii_digit());
        if is_sxx || is_ep || wl == "1080p" || wl == "720p" || wl == "web" || wl == "webrip" {
            break;
        }
        kept.push(w);
    }

    let result = kept.join(" ").trim_matches(['-', ' ']).to_string();
    if result.len() >= 3 {
        Some(result)
    } else {
        None
    }
}

fn is_video_filename(name_lower: &str) -> bool {
    let incomplete = [".part", ".aria2", ".!qb", ".tmp", ".crdownload", ".download"];
    if incomplete.iter().any(|ext| name_lower.ends_with(ext)) {
        return false;
    }
    let valid = [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts"];
    valid.iter().any(|ext| name_lower.ends_with(ext))
}

fn strip_video_ext(raw: &str) -> &str {
    let lower = raw.to_ascii_lowercase();
    for ext in [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts"] {
        if lower.ends_with(ext) && raw.len() > ext.len() {
            return &raw[..raw.len() - ext.len()];
        }
    }
    raw
}

/// Extracts expected season number from an anime title such as:
/// "Kusuriya no Hitorigoto 3rd Season", "Hyouken no Majutsushi ga Sekai wo Suberu II",
/// "Season 2", "3ª Temporada", or "S03".
pub fn extract_expected_season(anime_title: &str) -> Option<u32> {
    let low = anime_title.to_lowercase();
    let tokens: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();

    for i in 0..tokens.len() {
        let tok = tokens[i];
        for suffix in ["st", "nd", "rd", "th"] {
            if let Some(num_str) = tok.strip_suffix(suffix)
                && let Ok(n) = num_str.parse::<u32>()
                && (1..=25).contains(&n)
                && tokens
                    .get(i + 1)
                    .is_some_and(|next| *next == "season" || *next == "temporada")
            {
                return Some(n);
            }
        }

        let stripped_ord = tok.trim_end_matches(['a', 'ª', 'o', 'º', '°']);
        if !stripped_ord.is_empty()
            && stripped_ord.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = stripped_ord.parse::<u32>()
            && (1..=25).contains(&n)
            && tokens.get(i + 1).is_some_and(|next| *next == "temporada")
        {
            return Some(n);
        }

        if (tok == "season" || tok == "temporada")
            && let Some(next) = tokens.get(i + 1)
            && let Ok(n) = next.parse::<u32>()
            && (1..=25).contains(&n)
        {
            return Some(n);
        }

        if let Some(rest) = tok.strip_prefix('s')
            && !rest.is_empty()
            && rest.len() <= 2
            && rest.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = rest.parse::<u32>()
            && (1..=25).contains(&n)
        {
            return Some(n);
        }
    }

    // Trailing Roman numeral season ("Hyouken ... II", "Overlord III", "Overlord IV")
    if let Some(&last_tok) = tokens.last()
        && tokens.len() >= 2
    {
        match last_tok {
            "ii" => return Some(2),
            "iii" => return Some(3),
            "iv" => return Some(4),
            "v" if tokens.len() >= 3 => return Some(5),
            _ => {}
        }
    }

    None
}

fn find_sxx_exx(low: &str) -> Option<(u32, EpisodeKind)> {
    let bytes = low.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b's' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j - (i + 1) <= 2 && j < bytes.len() && bytes[j] == b'e' {
                let s_num = low[i + 1..j].parse::<u32>().ok()?;
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 && k - (j + 1) <= 4 {
                    let ep1 = low[j + 1..k].parse::<u32>().ok()?;
                    let mut r = k;
                    while r < bytes.len() && bytes[r] == b' ' {
                        r += 1;
                    }
                    if r < bytes.len() && (bytes[r] == b'-' || bytes[r] == b'~') {
                        r += 1;
                        while r < bytes.len() && bytes[r] == b' ' {
                            r += 1;
                        }
                        if r < bytes.len() && bytes[r] == b'e' {
                            r += 1;
                        }
                        let start_ep2 = r;
                        while r < bytes.len() && bytes[r].is_ascii_digit() {
                            r += 1;
                        }
                        if r > start_ep2
                            && r - start_ep2 <= 4
                            && (r == bytes.len() || !bytes[r].is_ascii_alphanumeric())
                            && let Ok(ep2) = low[start_ep2..r].parse::<u32>()
                            && ep2 > ep1
                            && ep2 <= 3000
                        {
                            return Some((s_num, EpisodeKind::Range(ep1, ep2)));
                        }
                    }

                    if k == bytes.len()
                        || !bytes[k].is_ascii_alphanumeric()
                        || (bytes[k] == b'v'
                            && k + 1 < bytes.len()
                            && bytes[k + 1].is_ascii_digit())
                    {
                        if s_num == 0 {
                            return Some((0, EpisodeKind::SpecialOrMovie));
                        }
                        if (1..=3000).contains(&ep1) {
                            return Some((s_num, EpisodeKind::Single(ep1)));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn find_episode_range(low: &str) -> Option<(u32, u32)> {
    let bytes = low.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let mut num1_start = i;
        if bytes[i] == b'e'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'p'
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut p = i + 2;
            while p < bytes.len() && (bytes[p] == b':' || bytes[p] == b'.' || bytes[p] == b' ') {
                p += 1;
            }
            num1_start = p;
        } else if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }

        if num1_start < bytes.len() && bytes[num1_start].is_ascii_digit() {
            let mut j = num1_start;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let len1 = j - num1_start;
            if (1..=4).contains(&len1) {
                let mut sep = j;
                while sep < bytes.len() && bytes[sep] == b' ' {
                    sep += 1;
                }
                if sep < bytes.len() && (bytes[sep] == b'-' || bytes[sep] == b'~') {
                    let mut k = sep + 1;
                    while k < bytes.len() && bytes[k] == b' ' {
                        k += 1;
                    }
                    if k + 1 < bytes.len() && bytes[k] == b'e' && bytes[k + 1] == b'p' {
                        k += 2;
                        while k < bytes.len() && bytes[k] == b' ' {
                            k += 1;
                        }
                    }
                    let num2_start = k;
                    while k < bytes.len() && bytes[k].is_ascii_digit() {
                        k += 1;
                    }
                    let len2 = k - num2_start;
                    if (1..=4).contains(&len2)
                        && (k == bytes.len() || !bytes[k].is_ascii_alphanumeric())
                        && let (Ok(a), Ok(b)) = (
                            low[num1_start..j].parse::<u32>(),
                            low[num2_start..k].parse::<u32>(),
                        )
                    {
                        let is_year_span = len1 == 4
                            && len2 == 4
                            && (1970..=2035).contains(&a)
                            && (1970..=2035).contains(&b);
                        let preceded_by_season = i >= 7 && low[..i].trim_end().ends_with("season");
                        if !is_year_span
                            && !preceded_by_season
                            && a >= 1
                            && b > a
                            && b <= 3000
                            && (b - a) <= 2000
                        {
                            return Some((a, b));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn find_explicit_ep_prefix(low: &str) -> Option<u32> {
    for prefix in ["episódio", "episodio", "ep.", "ep"] {
        let mut search_from = 0;
        while let Some(rel) = low[search_from..].find(prefix) {
            let pos = search_from + rel;
            let before_ok = pos == 0
                || !low[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric());
            let after_idx = pos + prefix.len();
            if before_ok && after_idx < low.len() {
                let rest = &low[after_idx..];
                let trimmed = rest.trim_start_matches([' ', '#', '.']);
                let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !digits.is_empty() && digits.len() <= 4 {
                    let after_digits = &trimmed[digits.len()..];
                    let boundary_ok = after_digits.is_empty()
                        || !after_digits
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphabetic() && c != 'v');
                    let is_range = after_digits.trim_start().starts_with('-')
                        || after_digits.trim_start().starts_with('~');
                    if boundary_ok
                        && !is_range
                        && let Ok(n) = digits.parse::<u32>()
                        && (1..=3000).contains(&n)
                    {
                        return Some(n);
                    }
                }
            }
            search_from = pos + prefix.len();
        }
    }
    None
}

fn find_dash_episode(low: &str) -> Option<u32> {
    let bytes = low.as_bytes();
    let mut candidate: Option<u32> = None;
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == b' ' && bytes[i + 1] == b'-' && bytes[i + 2] == b' ' {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            let start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let len = j - start;
            if (1..=4).contains(&len) {
                let rest = &low[j..];
                let valid_end = rest.is_empty()
                    || rest.starts_with(' ')
                    || rest.starts_with('[')
                    || rest.starts_with('(')
                    || (rest.starts_with('v')
                        && rest[1..].chars().next().is_some_and(|c| c.is_ascii_digit()));
                let trimmed_rest = rest.trim_start();
                let is_range = trimmed_rest.starts_with('~') || trimmed_rest.starts_with('-');
                if valid_end
                    && !is_range
                    && let Ok(n) = low[start..j].parse::<u32>()
                    && (1..=3000).contains(&n)
                {
                    candidate = Some(n);
                }
            }
        }
        i += 1;
    }
    candidate
}

/// Scans bracketed episode numbers like `Shinja_Zero_[01]_[HEVC].mkv` or `[Anime] Title [09] [1080p].mkv`,
/// safely ignoring resolutions (`[1080]`, `[720]`, `[480]`), codecs (`[264]`, `[265]`), years (`[2024]`), and CRC32.
fn find_bracketed_episode(low: &str) -> Option<u32> {
    let mut rest = low;
    while let Some(open) = rest.find('[') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(']') else {
            break;
        };
        let inside = after_open[..close].trim();
        // Strip optional v2/v3 suffix like [06v2]
        let clean_digits = match inside.find('v') {
            Some(v_idx)
                if v_idx > 0
                    && inside[v_idx + 1..].chars().all(|c| c.is_ascii_digit())
                    && !inside[v_idx + 1..].is_empty() =>
            {
                &inside[..v_idx]
            }
            _ => inside,
        };

        if !clean_digits.is_empty()
            && clean_digits.len() <= 4
            && clean_digits.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = clean_digits.parse::<u32>()
        {
            let is_tech_or_year = matches!(n, 264 | 265 | 360 | 480 | 540 | 576 | 720 | 1080 | 1440 | 2160)
                || (1970..=2035).contains(&n);
            if !is_tech_or_year && (1..=1900).contains(&n) {
                return Some(n);
            }
        }

        rest = &after_open[close + 1..];
    }
    None
}

pub fn parse_torrent_release(title: &str) -> ParsedTorrentRelease {
    let no_ext = strip_video_ext(title.trim());
    // Normalize underscores to spaces so `Title_[01]_[HEVC]` and `Title_-_05` parse cleanly
    let normalized_spaces: String = no_ext
        .chars()
        .map(|c| if c == '_' { ' ' } else { c })
        .collect();
    let low = normalized_spaces.to_lowercase();

    let multi_season = low.contains("1+2") || low.contains("s1-s") || low.contains("seasons 1");
    let mut detected_season = if multi_season {
        None
    } else {
        extract_expected_season(&low).or_else(|| {
            extract_title_hint_from_video_filename(&normalized_spaces)
                .and_then(|hint| extract_expected_season(&hint))
        })
    };

    // 1. SxxExx / SxxExx-yy
    if let Some((s_num, kind)) = find_sxx_exx(&low) {
        if s_num > 0 {
            detected_season = Some(s_num);
        }
        return ParsedTorrentRelease {
            kind,
            detected_season,
        };
    }

    // 2. Explicit episode ranges (001 ~ 170, EP1144-EP1155, 01-24)
    if let Some((start, end)) = find_episode_range(&low) {
        return ParsedTorrentRelease {
            kind: EpisodeKind::Range(start, end),
            detected_season,
        };
    }

    // 3. Explicit EP1162 / Episódio 06
    if let Some(ep) = find_explicit_ep_prefix(&low) {
        return ParsedTorrentRelease {
            kind: EpisodeKind::Single(ep),
            detected_season,
        };
    }

    // 4. Fansub dash episode (` - 09 [1080p]`, `S01 - 04 [1080p]`)
    if let Some(ep) = find_dash_episode(&low) {
        return ParsedTorrentRelease {
            kind: EpisodeKind::Single(ep),
            detected_season,
        };
    }

    // 5. Bracketed episode (`Title [01] [HEVC]`)
    if let Some(ep) = find_bracketed_episode(&low) {
        return ParsedTorrentRelease {
            kind: EpisodeKind::Single(ep),
            detected_season,
        };
    }

    // 6. True batch / complete season packs
    let has_batch_word = low.contains("batch")
        || low.contains("complete")
        || low.contains("completa")
        || low.contains("completo")
        || low.contains("temporada completa");
    if has_batch_word || detected_season.is_some() {
        if low.contains("s00") || low.contains("specials") || low.contains("ova") {
            return ParsedTorrentRelease {
                kind: EpisodeKind::SpecialOrMovie,
                detected_season: Some(0),
            };
        }
        return ParsedTorrentRelease {
            kind: EpisodeKind::FullBatch,
            detected_season,
        };
    }

    // 7. Bare filename fallback ("06.mkv")
    if let Ok(bare_num) = low.trim().parse::<u32>()
        && (1..=3000).contains(&bare_num)
    {
        return ParsedTorrentRelease {
            kind: EpisodeKind::Single(bare_num),
            detected_season,
        };
    }

    ParsedTorrentRelease {
        kind: EpisodeKind::Unknown,
        detected_season,
    }
}

pub fn season_is_compatible(expected_season: Option<u32>, parsed: &ParsedTorrentRelease) -> bool {
    if parsed.kind == EpisodeKind::SpecialOrMovie {
        return false;
    }
    match (expected_season, parsed.detected_season) {
        (Some(exp), Some(det)) => exp == det,
        (Some(exp), None) if exp >= 2 && parsed.kind == EpisodeKind::FullBatch => false,
        (None, Some(det)) if det >= 2 => false,
        _ => true,
    }
}

pub fn is_unrelated_spinoff(target_title: &str, candidate_title: &str) -> bool {
    let norm_target = normalize_search_text(target_title);
    let norm_cand = normalize_search_text(candidate_title);

    let spinoff_markers = [
        "mugyutto",
        "heroines",
        "chibi",
        "petit",
        "specials",
        "recap",
        "live action",
        "a serie",
        "ost",
        "soundtrack",
    ];
    for marker in spinoff_markers {
        if norm_cand.contains(marker) && !norm_target.contains(marker) {
            return true;
        }
    }

    let movie_markers = [
        "movie",
        "filme",
        "film",
        "sword of the wizard king",
        "mahou tei no ken",
        "strong world",
        "stamped",
    ];
    let target_wants_movie = movie_markers.iter().any(|m| norm_target.contains(m));
    !target_wants_movie && movie_markers.iter().any(|m| norm_cand.contains(m))
}

fn scan_dir_recursive(
    dir: &Path,
    expected_season: Option<u32>,
    depth: u8,
    out: &mut BTreeSet<u32>,
    title_hints: &mut Vec<String>,
) {
    if depth > 2 || !dir.exists() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir_recursive(&path, expected_season, depth + 1, out, title_hints);
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let low = fname.to_lowercase();
        if !is_video_filename(&low) {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && meta.len() == 0
        {
            continue;
        }

        if title_hints.len() < 3
            && let Some(hint) = extract_title_hint_from_video_filename(fname)
            && !title_hints.iter().any(|h| h.eq_ignore_ascii_case(&hint))
        {
            title_hints.push(hint);
        }

        let parsed = parse_torrent_release(fname);
        if !season_is_compatible(expected_season, &parsed) {
            continue;
        }
        match parsed.kind {
            EpisodeKind::Single(ep) => {
                out.insert(ep);
            }
            EpisodeKind::Range(a, b) => {
                for ep in a..=b {
                    out.insert(ep);
                }
            }
            _ => {}
        }
    }
}

pub fn scan_downloaded_episodes_and_hints(
    folder: &Path,
    expected_season: Option<u32>,
) -> (BTreeSet<u32>, Vec<String>) {
    let mut set = BTreeSet::new();
    let mut hints = Vec::new();
    scan_dir_recursive(folder, expected_season, 0, &mut set, &mut hints);
    (set, hints)
}

pub fn scan_downloaded_episodes_in_dir(
    folder: &Path,
    expected_season: Option<u32>,
) -> BTreeSet<u32> {
    scan_downloaded_episodes_and_hints(folder, expected_season).0
}

pub fn compute_missing_episodes(aired_or_total: u32, downloaded: &BTreeSet<u32>) -> Vec<u32> {
    if aired_or_total == 0 || aired_or_total > 3000 {
        return Vec::new();
    }
    (1..=aired_or_total)
        .filter(|ep| !downloaded.contains(ep))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn real_anime_filenames_and_folders_must_parse_100_percent() {
        // Fansub bracketed + underscore filenames
        let shinja = parse_torrent_release(
            "Shinja_Zero_no_Megami_sama_to_Hajimeru_Isekai_Kouryaku_[07]_[HEVC].mkv",
        );
        assert_eq!(shinja.kind, EpisodeKind::Single(7));

        let tempal = parse_torrent_release("Tempal_Item_no_Chikara_[09]_[HEVC].mkv");
        assert_eq!(tempal.kind, EpisodeKind::Single(9));

        // DarkMahou S01 - 04 format
        let dm_s01 = parse_torrent_release(
            "[Darkmahou] I'm Dating a Dark Summoner S01 - 04 [1080p][PT-BR].mkv",
        );
        assert_eq!(dm_s01.kind, EpisodeKind::Single(4));
        assert_eq!(dm_s01.detected_season, Some(1));

        // Roman numeral season II
        assert_eq!(
            extract_expected_season("Hyouken no Majutsushi ga Sekai wo Suberu II"),
            Some(2)
        );
        let hyouken_ep = parse_torrent_release(
            "[Erai-raws] Hyouken no Majutsushi ga Sekai o Suberu II - 08 [1080p CR WEB-DL AVC AAC][MultiSub][FC4A0A65].mkv",
        );
        assert_eq!(hyouken_ep.kind, EpisodeKind::Single(8));
        assert_eq!(hyouken_ep.detected_season, Some(2));

        // Folder name cleaner
        assert_eq!(
            clean_folder_anime_name(
                "Shinja Zero no Megami-sama to Hajimeru Isekai Kouryaku - AniLiberty [WEBRip 1080p HEVC]"
            ),
            "Shinja Zero no Megami-sama to Hajimeru Isekai Kouryaku"
        );
        assert_eq!(
            clean_folder_anime_name("Tempal Item no Chikara - AniLiberty [WEB-DL 1080p HEVC]"),
            "Tempal Item no Chikara"
        );

        // Video filename title hint extractor
        assert_eq!(
            extract_title_hint_from_video_filename(
                "[Erai-raws] Saikyosoubi - 01 [1080p CR WEBRip HEVC AAC][MultiSub][1BAB33A0].mkv"
            )
            .as_deref(),
            Some("Saikyosoubi")
        );

        // Quality preference: 1080p HEVC > 1080p normal > 720p
        let q_hevc = score_video_quality_preference(
            "[Erai-raws] Tempal - 10 [1080p CR WEBRip HEVC AAC]",
            "HEVC",
        );
        let q_avc = score_video_quality_preference(
            "[Erai-raws] Tempal - 10 [1080p CR WEB-DL AVC AAC]",
            "1080p",
        );
        let q_720 = score_video_quality_preference(
            "[Erai-raws] Tempal - 10 [720p CR WEB-DL AVC AAC]",
            "720p",
        );
        assert!(q_hevc > q_avc && q_avc > q_720);
    }

    #[test]
    fn kusuriya_s3_and_long_running_ranges_remain_rock_solid() {
        let varyg = parse_torrent_release(
            "The.Apothecary.Diaries.S03E06.The.Paper.Village.1080p.NF.WEB-DL.AAC2.0.H.264-VARYG.mkv",
        );
        assert_eq!(varyg.kind, EpisodeKind::Single(6));
        assert_eq!(varyg.detected_season, Some(3));

        let bc = parse_torrent_release(
            "[Erai-raws] Black Clover (TV) - 001 ~ 170 [1080p][BATCH][Multiple Subtitle] [POR-BR]",
        );
        assert_eq!(bc.kind, EpisodeKind::Range(1, 170));

        let dir = tempdir().expect("tempdir");
        fs::write(
            dir.path()
                .join("The.Apothecary.Diaries.S03E06.The.Paper.Village.1080p.mkv"),
            vec![1u8; 2048],
        )
        .expect("write ep6");
        let downloaded = scan_downloaded_episodes_in_dir(dir.path(), Some(3));
        assert_eq!(downloaded, BTreeSet::from([6]));
    }
}

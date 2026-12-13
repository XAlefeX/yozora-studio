//! Pacotes de episódios (temporada inteira, série completa): em que ordem tocar
//! os vídeos de um torrent. Temporada pela pasta ou pelo nome, episódio pelo nome,
//! ordem natural quando não há número, extras (NCOP/NCED/OVA/especiais) no fim.

use serde::Serialize;

use crate::episode_matcher::{EpisodeKind, extract_expected_season, parse_torrent_release};

pub const VIDEO_EXT: [&str; 6] = [".mkv", ".mp4", ".avi", ".webm", ".m4v", ".ts"];

/// Um arquivo do torrent: índice no librqbit, caminho (pastas + nome) e tamanho.
#[derive(Debug, Clone)]
pub struct PackFile {
    pub file_id: usize,
    pub path: Vec<String>,
    pub size: u64,
}

/// Um vídeo do pacote, na ordem de assistir.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PackEpisode {
    pub file_id: usize,
    pub name: String,
    pub folder: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Abertura/encerramento sem crédito, OVA, especial, bônus: vai para o fim.
    pub extra: bool,
    pub size: u64,
}

pub fn is_video_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    VIDEO_EXT.iter().any(|e| low.ends_with(e))
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// `op2`, `ed10`, `sp1`: prefixo + só dígitos.
fn prefixed_number(tok: &str, prefix: &str) -> bool {
    tok.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

fn is_extra(folders: &[String], name: &str, kind: &EpisodeKind, has_number: bool) -> bool {
    if matches!(kind, EpisodeKind::SpecialOrMovie) && !has_number {
        return true;
    }
    let name_hit = tokens(name).iter().any(|t| {
        t.starts_with("ncop")
            || t.starts_with("nced")
            || matches!(t.as_str(), "creditless" | "ova" | "oad" | "omake" | "pv" | "cm" | "menu" | "trailer" | "teaser" | "preview")
            || prefixed_number(t, "op")
            || prefixed_number(t, "ed")
            || prefixed_number(t, "sp")
            || (!has_number && matches!(t.as_str(), "special" | "specials" | "op" | "ed" | "opening" | "ending"))
    });
    let folder_hit = folders.iter().flat_map(|f| tokens(f)).any(|t| {
        matches!(t.as_str(), "extra" | "extras" | "bonus" | "special" | "specials" | "sps" | "nc" | "ova" | "ovas" | "s00")
    });
    name_hit || folder_hit
}

fn is_sample(path: &[String]) -> bool {
    path.iter().any(|p| tokens(p).iter().any(|t| t == "sample" || t == "samples"))
}

/// Pedaço do nome para ordem natural ("Show 9" antes de "Show 10").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum NatPart {
    Num(u64),
    Text(String),
}

fn natural_key(s: &str) -> Vec<NatPart> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut in_digits = false;
    let flush = |buf: &mut String, digits: bool, out: &mut Vec<NatPart>| {
        if buf.is_empty() {
            return;
        }
        out.push(if digits {
            NatPart::Num(buf.trim_start_matches('0').parse().unwrap_or(0))
        } else {
            NatPart::Text(buf.to_lowercase())
        });
        buf.clear();
    };
    for c in s.chars() {
        let d = c.is_ascii_digit();
        if d != in_digits {
            flush(&mut buf, in_digits, &mut out);
            in_digits = d;
        }
        buf.push(c);
    }
    flush(&mut buf, in_digits, &mut out);
    out
}

/// Vídeos do pacote na ordem de assistir: episódios por (temporada, episódio),
/// os sem número em ordem natural depois dos numerados da mesma temporada, extras
/// no fim. Amostras e arquivos que não são vídeo ficam de fora.
pub fn order_pack(files: &[PackFile]) -> Vec<PackEpisode> {
    // (extra, temporada, sem número, episódio, ordem natural do caminho)
    type SortKey = (u8, u32, u8, u32, Vec<NatPart>);
    let mut items: Vec<(SortKey, PackEpisode)> = files
        .iter()
        .filter(|f| f.path.last().is_some_and(|n| is_video_name(n)) && !is_sample(&f.path))
        .map(|f| {
            let name = f.path.last().cloned().unwrap_or_default();
            let folders = &f.path[..f.path.len() - 1];
            let parsed = parse_torrent_release(&name);
            let episode = match parsed.kind {
                EpisodeKind::Single(e) => Some(e),
                EpisodeKind::Range(a, _) => Some(a),
                _ => None,
            };
            // Temporada: a do nome (SxxEyy) ou a da pasta mais próxima que disser.
            let season = parsed
                .detected_season
                .filter(|s| *s > 0)
                .or_else(|| folders.iter().rev().find_map(|d| extract_expected_season(d)));
            let extra = is_extra(folders, &name, &parsed.kind, episode.is_some());
            let folder = (!folders.is_empty()).then(|| folders.join("/"));
            let key = (
                extra as u8,
                season.unwrap_or(0),
                episode.is_none() as u8,
                episode.unwrap_or(0),
                natural_key(&f.path.join("/")),
            );
            let ep = PackEpisode { file_id: f.file_id, name, folder, season, episode, extra, size: f.size };
            (key, ep)
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items.into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: usize, path: &str) -> PackFile {
        PackFile { file_id: id, path: path.split('/').map(str::to_string).collect(), size: 300_000_000 }
    }

    fn names(eps: &[PackEpisode]) -> Vec<String> {
        eps.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn order_pack_naruto_220_in_order() {
        // Embaralhado de propósito, com extras no meio.
        let mut files: Vec<PackFile> = (1..=220u32)
            .rev()
            .map(|n| file(n as usize, &format!("Naruto/Naruto - {n:03} - Episodio {n}.mkv")))
            .collect();
        files.insert(100, file(900, "Naruto/Naruto - NCOP 01.mkv"));
        files.insert(50, file(901, "Naruto/Naruto - NCED 05.mkv"));
        let eps = order_pack(&files);
        assert_eq!(eps.len(), 222);
        let numbers: Vec<Option<u32>> = eps[..220].iter().map(|e| e.episode).collect();
        assert_eq!(numbers, (1..=220).map(Some).collect::<Vec<_>>());
        assert!(eps[..220].iter().all(|e| !e.extra));
        assert!(eps[220..].iter().all(|e| e.extra), "abertura/encerramento sem crédito no fim");
    }

    #[test]
    fn order_pack_seasons_from_folders() {
        let files = vec![
            file(0, "Show/Season 2/Show - 01.mkv"),
            file(1, "Show/Season 1/Show - 10.mkv"),
            file(2, "Show/Season 1/Show - 02.mkv"),
            file(3, "Show/Show S03E01 1080p.mkv"),
        ];
        let eps = order_pack(&files);
        let got: Vec<(Option<u32>, Option<u32>)> = eps.iter().map(|e| (e.season, e.episode)).collect();
        assert_eq!(got, vec![(Some(1), Some(2)), (Some(1), Some(10)), (Some(2), Some(1)), (Some(3), Some(1))]);
        assert_eq!(eps[0].folder.as_deref(), Some("Show/Season 1"));
    }

    #[test]
    fn order_pack_natural_fallback() {
        let files = vec![file(0, "Show 10.mkv"), file(1, "Show 9.mkv"), file(2, "Show 100.mkv")];
        assert_eq!(names(&order_pack(&files)), vec!["Show 9.mkv", "Show 10.mkv", "Show 100.mkv"]);
    }

    #[test]
    fn order_pack_extras_last() {
        let files = vec![
            file(0, "Show/Show - 03.mkv"),
            file(1, "Show/Show - OVA.mkv"),
            file(2, "Show/NCED1.mkv"),
            file(3, "Show/Show - 01.mkv"),
            file(4, "Show/Extras/Making of.mkv"),
            file(5, "Show/Show - 02.mkv"),
        ];
        let eps = order_pack(&files);
        assert_eq!(eps.iter().take(3).map(|e| e.episode).collect::<Vec<_>>(), vec![Some(1), Some(2), Some(3)]);
        assert!(eps[3..].iter().all(|e| e.extra));
        assert_eq!(eps.len(), 6);
    }

    #[test]
    fn order_pack_skips_samples_and_non_video() {
        let files = vec![
            file(0, "Show/Show - 01.mkv"),
            file(1, "Show/Sample/show-sample.mkv"),
            file(2, "Show/Show - 01.srt"),
            file(3, "Show/readme.txt"),
            file(4, "Show/cover.jpg"),
        ];
        assert_eq!(names(&order_pack(&files)), vec!["Show - 01.mkv"]);
    }

    #[test]
    fn order_pack_ignores_resolution_and_hash_numbers() {
        let files = vec![
            file(0, "[SubsPlease] Frieren - 12 (1080p) [ABCD1234].mkv"),
            file(1, "[SubsPlease] Frieren - 2 (1080p) [9F00AA11].mkv"),
            file(2, "[Group] Frieren [07][1080p][HEVC].mkv"),
        ];
        let eps: Vec<Option<u32>> = order_pack(&files).iter().map(|e| e.episode).collect();
        assert_eq!(eps, vec![Some(2), Some(7), Some(12)]);
    }

    #[test]
    fn order_pack_serializes_for_the_front() {
        let v = serde_json::to_value(&order_pack(&[file(7, "Show/Show - 05.mkv")])[0]).unwrap();
        assert_eq!(v["fileId"], 7);
        assert_eq!(v["episode"], 5);
        assert_eq!(v["extra"], false);
    }
}

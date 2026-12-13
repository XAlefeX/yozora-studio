use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihonCategory {
    pub name: String,
    pub order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihonParsedManga {
    pub source_id: i64,
    pub source_name: String,
    pub url: String,
    pub title: String,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub status_code: i32,
    pub cover_url: Option<String>,
    pub favorite: bool,
    pub categories: Vec<String>,
    pub total_chapters: u32,
    pub read_chapters_count: u32,
    pub remaining_chapters: u32,
    pub last_read_chapter: Option<f32>,
    pub read_chapter_labels: Vec<String>,
    pub date_added_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihonBackupSummary {
    pub total_mangas: usize,
    pub favorited_mangas: usize,
    pub total_chapters: usize,
    pub total_read_chapters: usize,
    pub categories: Vec<MihonCategory>,
    pub sources_count: usize,
    pub mangas: Vec<MihonParsedManga>,
}

fn read_varint(buf: &[u8], idx: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *idx < buf.len() {
        let b = buf[*idx];
        *idx += 1;
        val |= u64::from(b & 0x7f).checked_shl(shift)?;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
    None
}

enum WireVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed32([u8; 4]),
    #[allow(dead_code)]
    Fixed64([u8; 8]),
}

fn iter_proto_fields<'a>(buf: &'a [u8], mut f: impl FnMut(u32, WireVal<'a>)) {
    let mut i = 0usize;
    while i < buf.len() {
        let Some(tag) = read_varint(buf, &mut i) else {
            break;
        };
        let field_num = (tag >> 3) as u32;
        let wire_type = (tag & 0x7) as u8;
        match wire_type {
            0 => {
                let Some(v) = read_varint(buf, &mut i) else {
                    break;
                };
                f(field_num, WireVal::Varint(v));
            }
            1 => {
                if i + 8 > buf.len() {
                    break;
                }
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&buf[i..i + 8]);
                i += 8;
                f(field_num, WireVal::Fixed64(arr));
            }
            2 => {
                let Some(len) = read_varint(buf, &mut i) else {
                    break;
                };
                let len = len as usize;
                if i + len > buf.len() {
                    break;
                }
                let slice = &buf[i..i + len];
                i += len;
                f(field_num, WireVal::Bytes(slice));
            }
            5 => {
                if i + 4 > buf.len() {
                    break;
                }
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&buf[i..i + 4]);
                i += 4;
                f(field_num, WireVal::Fixed32(arr));
            }
            _ => break,
        }
    }
}

fn bytes_to_str(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim().to_string()
}

fn parse_category(buf: &[u8]) -> MihonCategory {
    let mut name = String::new();
    let mut order = 0i64;
    iter_proto_fields(buf, |fn_num, val| match (fn_num, val) {
        (1, WireVal::Bytes(b)) => name = bytes_to_str(b),
        (2, WireVal::Varint(v)) => order = v as i64,
        _ => {}
    });
    MihonCategory { name, order }
}

fn parse_source(buf: &[u8]) -> (i64, String) {
    let mut name = String::new();
    let mut id = 0i64;
    iter_proto_fields(buf, |fn_num, val| match (fn_num, val) {
        (1, WireVal::Bytes(b)) => name = bytes_to_str(b),
        (2, WireVal::Varint(v)) => id = v as i64,
        _ => {}
    });
    (id, name)
}

struct ParsedChapterMini {
    read: bool,
    chapter_number: f32,
    name: String,
}

fn parse_chapter(buf: &[u8]) -> ParsedChapterMini {
    let mut read = false;
    let mut chapter_number = -1.0f32;
    let mut name = String::new();
    iter_proto_fields(buf, |fn_num, val| match (fn_num, val) {
        (2, WireVal::Bytes(b)) => name = bytes_to_str(b),
        (4, WireVal::Varint(v)) => read = v != 0,
        (9, WireVal::Fixed32(arr)) => chapter_number = f32::from_le_bytes(arr),
        _ => {}
    });
    ParsedChapterMini {
        read,
        chapter_number,
        name,
    }
}

pub fn format_chapter_unit(num: f32) -> String {
    if (num - num.round()).abs() < 0.001 {
        format!("{}", num.round() as i64)
    } else {
        let s = format!("{num:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn parse_manga(
    buf: &[u8],
    source_map: &HashMap<i64, String>,
    cat_by_order: &HashMap<i64, String>,
) -> Option<MihonParsedManga> {
    let mut source_id = 0i64;
    let mut url = String::new();
    let mut title = String::new();
    let mut artist: Option<String> = None;
    let mut author: Option<String> = None;
    let mut description: Option<String> = None;
    let mut genres: Vec<String> = Vec::new();
    let mut status_code = 0i32;
    let mut cover_url: Option<String> = None;
    let mut date_added_ms: Option<i64> = None;
    // In Mihon's BackupManga proto, field 100 (`favorite`) defaults to `true` when omitted!
    let mut favorite = true;
    let mut cat_orders: Vec<i64> = Vec::new();

    let mut total_chapters = 0u32;
    let mut read_chapters_count = 0u32;
    let mut last_read_chapter: Option<f32> = None;
    let mut read_nums: Vec<f32> = Vec::new();

    iter_proto_fields(buf, |fn_num, val| match (fn_num, val) {
        (1, WireVal::Varint(v)) => source_id = v as i64,
        (2, WireVal::Bytes(b)) => url = bytes_to_str(b),
        (3, WireVal::Bytes(b)) => title = bytes_to_str(b),
        (4, WireVal::Bytes(b)) => {
            let s = bytes_to_str(b);
            if !s.is_empty() {
                artist = Some(s);
            }
        }
        (5, WireVal::Bytes(b)) => {
            let s = bytes_to_str(b);
            if !s.is_empty() {
                author = Some(s);
            }
        }
        (6, WireVal::Bytes(b)) => {
            let s = bytes_to_str(b);
            if !s.is_empty() {
                // Keep description compact (<600 chars) so 2,400+ entries serialize in milliseconds
                let clipped: String = s.chars().take(600).collect();
                description = Some(clipped);
            }
        }
        (7, WireVal::Bytes(b)) => {
            let g = bytes_to_str(b);
            if !g.is_empty() && genres.len() < 10 {
                genres.push(g);
            }
        }
        (8, WireVal::Varint(v)) => status_code = v as i32,
        (9, WireVal::Bytes(b)) => {
            let s = bytes_to_str(b);
            if s.starts_with("http") {
                cover_url = Some(s);
            }
        }
        (13, WireVal::Varint(v)) => {
            if v > 0 {
                date_added_ms = Some(v as i64);
            }
        }
        (16, WireVal::Bytes(b)) => {
            total_chapters += 1;
            let ch = parse_chapter(b);
            if ch.read {
                read_chapters_count += 1;
                if ch.chapter_number >= 0.0 {
                    last_read_chapter = Some(match last_read_chapter {
                        Some(cur) => cur.max(ch.chapter_number),
                        None => ch.chapter_number,
                    });
                    read_nums.push(ch.chapter_number);
                } else if !ch.name.is_empty() {
                    // Try extracting number from chapter title fallback
                    if let Some(n) = extract_first_chapter_float(&ch.name) {
                        last_read_chapter = Some(match last_read_chapter {
                            Some(cur) => cur.max(n),
                            None => n,
                        });
                        read_nums.push(n);
                    }
                }
            }
        }
        (17, WireVal::Varint(v)) => cat_orders.push(v as i64),
        (17, WireVal::Bytes(packed)) => {
            let mut pi = 0usize;
            while pi < packed.len() {
                if let Some(v) = read_varint(packed, &mut pi) {
                    cat_orders.push(v as i64);
                } else {
                    break;
                }
            }
        }
        (100, WireVal::Varint(v)) => favorite = v != 0,
        _ => {}
    });

    if title.is_empty() {
        return None;
    }

    read_nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    read_nums.dedup_by(|a, b| (*a - *b).abs() < 0.001);
    let read_chapter_labels: Vec<String> = read_nums.into_iter().map(format_chapter_unit).collect();

    let categories: Vec<String> = cat_orders
        .into_iter()
        .filter_map(|o| cat_by_order.get(&o).cloned())
        .collect();

    let source_name = source_map
        .get(&source_id)
        .cloned()
        .unwrap_or_else(|| format!("Mihon #{source_id}"));
    let remaining_chapters = total_chapters.saturating_sub(read_chapters_count);

    Some(MihonParsedManga {
        source_id,
        source_name,
        url,
        title,
        author,
        artist,
        description,
        genres,
        status_code,
        cover_url,
        favorite,
        categories,
        total_chapters,
        read_chapters_count,
        remaining_chapters,
        last_read_chapter,
        read_chapter_labels,
        date_added_ms,
    })
}

pub fn extract_first_chapter_float(text: &str) -> Option<f32> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit() || (!has_dot && bytes[i] == b'.'))
            {
                if bytes[i] == b'.' {
                    has_dot = true;
                }
                i += 1;
            }
            let slice = text[start..i].trim_end_matches('.');
            if let Ok(val) = slice.parse::<f32>() {
                return Some(val);
            }
        }
        i += 1;
    }
    None
}

/// Decodes a Mihon / Tachiyomi `.tachibk` (GZIP-compressed Protobuf) backup file in pure Rust.
pub fn parse_mihon_tachibk_bytes(raw_bytes: &[u8]) -> AppResult<MihonBackupSummary> {
    // Support both GZIP-compressed `.tachibk` and raw uncompressed protobuf
    let decompressed = if raw_bytes.len() >= 2 && raw_bytes[0] == 0x1f && raw_bytes[1] == 0x8b {
        let mut dec = GzDecoder::new(raw_bytes);
        let mut out = Vec::with_capacity(raw_bytes.len() * 2);
        dec.read_to_end(&mut out)
            .map_err(|e| AppError::Parse(format!("Falha ao descompactar .tachibk: {e}")))?;
        out
    } else {
        raw_bytes.to_vec()
    };

    let mut categories: Vec<MihonCategory> = Vec::new();
    let mut source_map: HashMap<i64, String> = HashMap::new();
    let mut raw_mangas: Vec<&[u8]> = Vec::new();

    // First pass: collect categories & sources so we can map every manga cleanly
    iter_proto_fields(&decompressed, |fn_num, val| match (fn_num, val) {
        (1, WireVal::Bytes(b)) => raw_mangas.push(b),
        (2, WireVal::Bytes(b)) => {
            let c = parse_category(b);
            if !c.name.is_empty() {
                categories.push(c);
            }
        }
        (101, WireVal::Bytes(b)) => {
            let (id, name) = parse_source(b);
            if !name.is_empty() {
                source_map.insert(id, name);
            }
        }
        _ => {}
    });

    categories.sort_by_key(|c| c.order);
    let mut cat_by_order: HashMap<i64, String> = HashMap::new();
    for (idx, c) in categories.iter().enumerate() {
        cat_by_order.insert(c.order, c.name.clone());
        cat_by_order.entry(idx as i64).or_insert_with(|| c.name.clone());
    }

    let mut mangas: Vec<MihonParsedManga> = Vec::with_capacity(raw_mangas.len());
    let mut total_chapters = 0usize;
    let mut total_read_chapters = 0usize;
    let mut favorited_mangas = 0usize;

    for m_bytes in raw_mangas {
        if let Some(m) = parse_manga(m_bytes, &source_map, &cat_by_order) {
            total_chapters += m.total_chapters as usize;
            total_read_chapters += m.read_chapters_count as usize;
            if m.favorite {
                favorited_mangas += 1;
            }
            mangas.push(m);
        }
    }

    Ok(MihonBackupSummary {
        total_mangas: mangas.len(),
        favorited_mangas,
        total_chapters,
        total_read_chapters,
        categories,
        sources_count: source_map.len(),
        mangas,
    })
}

pub fn parse_mihon_tachibk_file(path: &Path) -> AppResult<MihonBackupSummary> {
    let mut f = File::open(path)?;
    let mut raw = Vec::new();
    f.read_to_end(&mut raw)?;
    parse_mihon_tachibk_bytes(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_user_mihon_tachibk_backup_if_present() {
        let sample = Path::new(r"e:\Projeto Darkmaou\app.mihon_2026-12-06_20-32.tachibk");
        if !sample.exists() {
            return;
        }
        let t0 = std::time::Instant::now();
        let parsed = parse_mihon_tachibk_file(sample).expect("parse real .tachibk");
        let ms = t0.elapsed().as_millis();
        println!(
            "MIHON BACKUP DECODED in {ms}ms: total={} | favs={} | cats={} | chs={} | read={}",
            parsed.total_mangas,
            parsed.favorited_mangas,
            parsed.categories.len(),
            parsed.total_chapters,
            parsed.total_read_chapters
        );
        assert_eq!(parsed.total_mangas, 2442);
        assert_eq!(parsed.favorited_mangas, 802);
        assert_eq!(parsed.categories.len(), 3);
        let solo = parsed
            .mangas
            .iter()
            .find(|m| m.title == "Solo Leveling")
            .expect("Solo Leveling in backup");
        assert!(solo.favorite);
        assert_eq!(solo.read_chapters_count, 206);
        assert_eq!(solo.remaining_chapters, 0);
        let damn = parsed
            .mangas
            .iter()
            .find(|m| m.title == "Damn Reincarnation")
            .expect("Damn Reincarnation in backup");
        assert_eq!(damn.read_chapters_count, 51);
        assert_eq!(damn.remaining_chapters, 30);
        assert!(damn.categories.contains(&"English".to_string()));
    }
}

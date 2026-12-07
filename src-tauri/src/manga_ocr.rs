use base64::Engine;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage, Rgba, RgbaImage};
use ocrs::{ImageSource, OcrEngine, OcrEngineParams, TextItem};
use rayon::prelude::*;
use reqwest::Client;
use rten::Model;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};
use crate::manga_api::fetch_manga_page_bytes;
use crate::store::CatalogStore;
use crate::translator;

const DETECTION_MODEL_URL: &str =
    "https://ocrs-models.s3-accelerate.amazonaws.com/text-detection.onnx";
const RECOGNITION_MODEL_URL: &str =
    "https://ocrs-models.s3-accelerate.amazonaws.com/text-recognition.onnx";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslatedSpeechBubble {
    pub id: usize,
    /// Normalized coordinates (0.0..=1.0) relative to original image dimensions
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub original_text: String,
    pub translated_text: String,
    /// Sampled interior background color of the speech bubble (`#FFFFFF` / `#12141B` / etc.)
    pub bg_hex: String,
    /// High-contrast text color (`#111318` for light bubbles, `#F8FAFC` for dark boxes)
    pub text_hex: String,
    pub is_dark_box: bool,
    /// Google Lens / Samsung style pixel-level RGBA PNG patch that erases ONLY the original text ink
    /// strokes using local background interpolation while staying 100% transparent everywhere else!
    pub patch_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaPageTranslationResult {
    pub image_url: String,
    pub image_width: u32,
    pub image_height: u32,
    pub engine_label: String,
    pub elapsed_ms: u64,
    pub bubbles: Vec<TranslatedSpeechBubble>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrEngineStatus {
    pub models_ready: bool,
    pub models_dir: String,
    pub detection_bytes: u64,
    pub recognition_bytes: u64,
}

fn ocr_engine_cell() -> &'static Mutex<Option<Arc<OcrEngine>>> {
    static CELL: OnceLock<Mutex<Option<Arc<OcrEngine>>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(None))
}

fn translated_page_cache() -> &'static Mutex<HashMap<String, (Instant, MangaPageTranslationResult)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, MangaPageTranslationResult)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn ocr_models_status(app_data_dir: &Path) -> OcrEngineStatus {
    let dir = app_data_dir.join("ocr_models");
    let det = dir.join("text-detection.onnx");
    let rec = dir.join("text-recognition.onnx");
    let det_bytes = fs::metadata(&det).map(|m| m.len()).unwrap_or(0);
    let rec_bytes = fs::metadata(&rec).map(|m| m.len()).unwrap_or(0);
    OcrEngineStatus {
        models_ready: det_bytes > 500_000 && rec_bytes > 1_000_000,
        models_dir: dir.to_string_lossy().to_string(),
        detection_bytes: det_bytes,
        recognition_bytes: rec_bytes,
    }
}

async fn ensure_model_file(client: &Client, url: &str, dest: &Path) -> AppResult<PathBuf> {
    if dest.exists() && fs::metadata(dest).map(|m| m.len()).unwrap_or(0) > 500_000 {
        return Ok(dest.to_path_buf());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(90))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(AppError::Validation(format!(
            "Falha ao baixar modelo neural OCR ({})",
            resp.status()
        )));
    }
    let bytes = resp.bytes().await?;
    let tmp = dest.with_extension("onnx.tmp");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, dest)?;
    Ok(dest.to_path_buf())
}

pub async fn get_or_init_ocr_engine(
    client: &Client,
    app_data_dir: &Path,
) -> AppResult<Arc<OcrEngine>> {
    if let Ok(guard) = ocr_engine_cell().lock()
        && let Some(ref eng) = *guard
    {
        return Ok(Arc::clone(eng));
    }

    let dir = app_data_dir.join("ocr_models");
    let det_path = dir.join("text-detection.onnx");
    let rec_path = dir.join("text-recognition.onnx");

    let (det_ok, rec_ok) = tokio::join!(
        ensure_model_file(client, DETECTION_MODEL_URL, &det_path),
        ensure_model_file(client, RECOGNITION_MODEL_URL, &rec_path),
    );
    let det_file = det_ok?;
    let rec_file = rec_ok?;

    let engine = tokio::task::spawn_blocking(move || -> AppResult<OcrEngine> {
        let det_model = Model::load_file(&det_file)
            .map_err(|e| AppError::Parse(format!("Erro ao carregar detection.onnx: {e}")))?;
        let rec_model = Model::load_file(&rec_file)
            .map_err(|e| AppError::Parse(format!("Erro ao carregar recognition.onnx: {e}")))?;
        let params = OcrEngineParams {
            detection_model: Some(det_model),
            recognition_model: Some(rec_model),
            ..Default::default()
        };
        OcrEngine::new(params)
            .map_err(|e| AppError::Parse(format!("Erro ao iniciar motor OCR neural: {e}")))
    })
    .await
    .map_err(|e| AppError::Parse(e.to_string()))??;

    let arc = Arc::new(engine);
    if let Ok(mut guard) = ocr_engine_cell().lock() {
        *guard = Some(Arc::clone(&arc));
    }
    Ok(arc)
}

/// Adaptive scan enhancement for OCR (operates ONLY on OCR working copy — never alters displayed art!):
/// - Upscales low/medium-resolution scans (< 740px wide, common on older manga/manhua) to ~900px
///   using sharp CatmullRom + gentle unsharp mask so small/blurry text reads accurately
/// - Caps ultra-wide raw scans (> 1350px) to 1150px for blazing inference speed
/// - Applies gentle auto-levels contrast stretch when scans are faded/gray-washed
fn preprocess_manga_image_for_ocr(img: &DynamicImage) -> (RgbImage, f32, f32) {
    let (orig_w, orig_h) = img.dimensions();
    let scale = if orig_w < 740 {
        (900.0 / orig_w as f32).clamp(1.15, 1.85)
    } else if orig_w > 1350 {
        1150.0 / orig_w as f32
    } else {
        1.0
    };

    let target_w = ((orig_w as f32) * scale).round().max(1.0) as u32;
    let target_h = ((orig_h as f32) * scale).round().max(1.0) as u32;

    let mut rgb = if (scale - 1.0).abs() > 0.05 {
        let resized = img.resize_exact(target_w, target_h, FilterType::CatmullRom);
        let final_img = if orig_w < 680 {
            resized.unsharpen(0.65, 3)
        } else {
            resized
        };
        final_img.to_rgb8()
    } else {
        img.to_rgb8()
    };

    // Boost saturated colored text sitting on bright white/cream backgrounds (e.g. crimson red
    // comic lettering like "WORLD'S WEAKEST HUNTER") into crisp high-contrast dark ink on the OCR
    // working copy ONLY (never modifies displayed `orig_rgb`!).
    let (rw, rh) = rgb.dimensions();
    let orig_copy = rgb.clone();
    for y in 0..rh {
        for x in 0..rw {
            let p = orig_copy.get_pixel(x, y).0;
            let max_c = p[0].max(p[1]).max(p[2]);
            let min_c = p[0].min(p[1]).min(p[2]);
            let sat = max_c - min_c;
            if sat >= 60 && min_c <= 155 && max_c <= 245 {
                let mut near_white = false;
                'probe: for rad in [7i32, 16i32] {
                    for (dx, dy) in [(-rad, 0), (rad, 0), (0, -rad), (0, rad)] {
                        let nx = (x as i32 + dx).clamp(0, rw as i32 - 1) as u32;
                        let ny = (y as i32 + dy).clamp(0, rh as i32 - 1) as u32;
                        let np = orig_copy.get_pixel(nx, ny).0;
                        if rgb_luma(np) >= 225 && rgb_sat(np) <= 28 {
                            near_white = true;
                            break 'probe;
                        }
                    }
                }
                if near_white {
                    let dark = min_c.saturating_sub(65).min(28);
                    rgb.put_pixel(x, y, image::Rgb([dark, dark, dark]));
                }
            }
        }
    }

    // Gentle auto-levels boost for faded/low-contrast scans so dark ink pops crisply for DBNet/CRNN
    let mut lums = Vec::with_capacity(256);
    let sx = (rw / 16).max(1);
    let sy = (rh / 16).max(1);
    let mut y = sy / 2;
    while y < rh {
        let mut x = sx / 2;
        while x < rw {
            let p = rgb.get_pixel(x, y).0;
            lums.push((u16::from(p[0]) * 3 + u16::from(p[1]) * 6 + u16::from(p[2])) / 10);
            x += sx;
        }
        y += sy;
    }
    if lums.len() >= 20 {
        lums.sort_unstable();
        let p05 = lums[lums.len() * 5 / 100];
        let p95 = lums[lums.len() * 95 / 100];
        if (p95 < 230 || p05 > 34) && p95 > p05 + 45 {
            let lo = f32::from(p05);
            let span = f32::from(p95 - p05).max(1.0);
            for px in rgb.pixels_mut() {
                for ch in &mut px.0 {
                    let v = ((f32::from(*ch) - lo) * 255.0 / span).clamp(0.0, 255.0);
                    *ch = v as u8;
                }
            }
        }
    }

    (rgb, target_w as f32, target_h as f32)
}

/// High-recall fast (~0.4ms) pre-filter that skips pure-blank / solid-black / artwork-only tiles
/// while catching even tiny compact speech bubbles & tinted manhwa/system boxes!
fn tile_has_candidate_speech_region(tile: &RgbImage) -> bool {
    let (w, h) = tile.dimensions();
    if w < 24 || h < 20 {
        return false;
    }
    let mut flat_light_transitions = 0u32;
    let mut flat_dark_transitions = 0u32;

    let mut y = 4u32;
    while y + 4 < h {
        let mut x = 4u32;
        while x + 6 < w {
            let p1 = tile.get_pixel(x, y).0;
            let p2 = tile.get_pixel(x + 4, y).0;
            let lum1 = (u16::from(p1[0]) * 3 + u16::from(p1[1]) * 6 + u16::from(p1[2])) / 10;
            let lum2 = (u16::from(p2[0]) * 3 + u16::from(p2[1]) * 6 + u16::from(p2[2])) / 10;
            let sat1 = p1[0].max(p1[1]).max(p1[2]) - p1[0].min(p1[1]).min(p1[2]);
            let sat2 = p2[0].max(p2[1]).max(p2[2]) - p2[0].min(p2[1]).min(p2[2]);

            // Light / cream / pastel speech bubble interior transitioning sharply to dark ink
            if (lum1 >= 180 && sat1 <= 68 && lum2 <= 125)
                || (lum2 >= 180 && sat2 <= 68 && lum1 <= 125)
            {
                flat_light_transitions += 1;
                if flat_light_transitions >= 4 {
                    return true;
                }
            }
            // Dark narration / system box transitioning sharply to bright lettering
            if (lum1 <= 68 && sat1 <= 58 && lum2 >= 165)
                || (lum2 <= 68 && sat2 <= 58 && lum1 >= 165)
            {
                flat_dark_transitions += 1;
                if flat_dark_transitions >= 4 {
                    return true;
                }
            }
            x += 4;
        }
        y += 4;
    }
    false
}

#[derive(Debug, Clone)]
struct RawOcrLineBox {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    text: String,
}

#[derive(Debug, Clone)]
struct BubbleCluster {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    lines: Vec<RawOcrLineBox>,
}

fn is_meaningful_manga_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Keep standalone single-letter English pronouns/articles ("I", "A") so DBNet never drops
    // the "I" from "I CAN'T QUIT..." before line clustering!
    let clean_alpha: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    if clean_alpha.len() == 1 {
        return clean_alpha.eq_ignore_ascii_case("i") || clean_alpha.eq_ignore_ascii_case("a");
    }
    clean_alpha.len() >= 2
}

/// Rejects scanlator website watermarks (e.g. "MANGABAZ.NET", "Mangabaznet", "AsuraScans.com")
/// so watermarks over artwork are NEVER translated or patched.
fn is_scanlator_watermark(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let compact: String = low.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    const DOMAINS: &[&str] = &[
        ".net", ".com", ".org", ".xyz", ".top", ".cc", ".io", ".gg", ".to", ".me", "http", "www",
    ];
    if DOMAINS.iter().any(|d| low.contains(d)) {
        return true;
    }
    const SCANLATORS: &[&str] = &[
        "mangabaz",
        "asurascans",
        "reaperscans",
        "flamescans",
        "luminousscans",
        "zeroscans",
        "voidscans",
        "manhuaplus",
        "manhuaus",
        "mgeko",
        "mangavyvy",
        "toonily",
        "mangadex",
        "mangakakalot",
        "manganelo",
        "bato",
        "webtoons",
        "kakaopage",
        "readmanganato",
        "comick",
    ];
    if SCANLATORS.iter().any(|s| compact.contains(s)) {
        return true;
    }
    // Single-word glued domain missing its dot (e.g., "mangabaznet", "asuragg", "scancom")
    !low.contains(' ')
        && compact.len() >= 9
        && (compact.ends_with("net")
            || compact.ends_with("com")
            || compact.ends_with("scans")
            || compact.ends_with("scan"))
}

/// Checks whether a raw OCR line is actually a hallucination on a spiky/hairy thought-bubble border
/// (like "Aavn", "APUa", "ta" sitting on radiating black hair strokes).
fn is_spiky_border_hallucination(line: &RawOcrLineBox, proc_rgb: &RgbImage) -> bool {
    let trimmed = line.text.trim();
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    // Genuine multi-word lines with >= 2 plausible English words are real dialogue, not border noise
    let good_words = tokens
        .iter()
        .filter(|t| is_plausible_english_word(t))
        .count();
    if tokens.len() >= 2 && good_words >= 2 {
        return false;
    }

    // Check pixel density inside & immediately around the line: spiky hair borders have
    // extremely dense dark vertical strokes extending continuously into top/bottom margins!
    let (pw, ph) = proc_rgb.dimensions();
    let x1 = (line.x1.floor() as u32).min(pw.saturating_sub(1));
    let y1 = (line.y1.floor() as u32).min(ph.saturating_sub(1));
    let x2 = (line.x2.ceil() as u32).clamp(x1 + 1, pw);
    let y2 = (line.y2.ceil() as u32).clamp(y1 + 1, ph);

    let mut total = 0u32;
    let mut dark = 0u32;
    let step_x = ((x2 - x1) / 14).max(1);
    let step_y = ((y2 - y1) / 6).max(1);
    let mut y = y1;
    while y < y2 {
        let mut x = x1;
        while x < x2 {
            total += 1;
            if rgb_luma(proc_rgb.get_pixel(x, y).0) <= 105 {
                dark += 1;
            }
            x += step_x;
        }
        y += step_y;
    }
    if total == 0 {
        return false;
    }
    // Check if top OR bottom 3px edge outside the line is ALSO heavily dark (spiky hair border!)
    let mut edge_total = 0u32;
    let mut edge_dark = 0u32;
    for ey in [y1.saturating_sub(3), (y2 + 2).min(ph.saturating_sub(1))] {
        let mut x = x1;
        while x < x2 {
            edge_total += 1;
            if rgb_luma(proc_rgb.get_pixel(x, ey).0) <= 110 {
                edge_dark += 1;
            }
            x += step_x;
        }
    }
    let interior_dark_pct = dark * 100 / total;
    let edge_dark_pct = (edge_dark * 100).checked_div(edge_total).unwrap_or(0);
    // Spiky hair borders have >42% dark pixels right along the top/bottom edge + short questionable text
    edge_dark_pct >= 38 && interior_dark_pct >= 32 && tokens.len() <= 2 && good_words <= 1
}

/// Expands each OCR line horizontally inside a clean speech bubble to catch narrow orphan glyphs
/// (like standalone `"I"`, `"A"`, `"W"`, opening quotes `"` or trailing `?`/`!`) that DBNet's
/// contour-area filter occasionally leaves just outside the word box!
fn sweep_orphan_glyphs_in_line(
    orig: &RgbImage,
    line: &RawOcrLineBox,
    proc_w: f32,
    proc_h: f32,
    bg_rgb: [u8; 3],
    is_dark: bool,
) -> (f32, f32, bool) {
    let ow = orig.width().max(1);
    let oh = orig.height().max(1);
    let sx = ow as f32 / proc_w.max(1.0);
    let sy = oh as f32 / proc_h.max(1.0);
    let bg_lum = rgb_luma(bg_rgb);

    let ly1 = ((line.y1 * sy).floor() as u32).min(oh - 1);
    let ly2 = ((line.y2 * sy).ceil() as u32).clamp(ly1 + 2, oh);
    let lh = (ly2 - ly1).max(6);
    let lx1 = ((line.x1 * sx).floor() as u32).min(ow - 1);
    let lx2 = ((line.x2 * sx).ceil() as u32).clamp(lx1 + 2, ow);

    let is_ink_px = |x: u32, y: u32| -> bool {
        let p = orig.get_pixel(x, y).0;
        let lum = rgb_luma(p);
        let dist = rgb_manhattan(p, bg_rgb);
        if is_dark {
            lum > bg_lum.saturating_add(28) || dist > 62
        } else {
            lum < bg_lum.saturating_sub(28) || dist > 62
        }
    };

    // Helper: check if a column `x` has ink inside `[ly1..ly2]` WITHOUT touching solid border above/below
    let col_ink_height = |x: u32| -> (u32, bool) {
        let mut cnt = 0u32;
        for y in ly1..ly2 {
            if is_ink_px(x, y) {
                cnt += 1;
            }
        }
        // Check 3px above and 3px below — a bubble outline continues outside the line vertically!
        let mut leaks_vertical = false;
        let top_y = ly1.saturating_sub(4);
        let bot_y = (ly2 + 3).min(oh - 1);
        if (ly1 > 4 && is_ink_px(x, top_y)) || (ly2 + 3 < oh && is_ink_px(x, bot_y)) {
            leaks_vertical = true;
        }
        (cnt, leaks_vertical)
    };

    let mut new_lx1 = lx1;
    let mut new_lx2 = lx2;
    let mut expanded_left = false;

    // Scan LEFT up to 1.65 * line_height (catches orphan "I ", "A ", "\"W" left of word!)
    let max_left = ((lh as f32) * 1.65).round() as u32;
    let scan_l_start = lx1.saturating_sub(max_left);
    let mut gap = 0u32;
    let mut found_glyph_start: Option<u32> = None;
    let mut found_glyph_end: Option<u32> = None;
    let mut hit_border = false;

    for dist in 1..=lx1.saturating_sub(scan_l_start) {
        let x = lx1 - dist;
        let (cnt, leaks) = col_ink_height(x);
        if leaks && cnt > 0 {
            hit_border = true;
            break;
        }
        if cnt >= 2 {
            if found_glyph_end.is_none() {
                found_glyph_end = Some(x);
            }
            found_glyph_start = Some(x);
            gap = 0;
        } else {
            gap += 1;
            if found_glyph_start.is_some() && gap >= (lh / 3).max(4) {
                break;
            }
            if found_glyph_start.is_none() && gap > ((lh as f32) * 1.05) as u32 {
                break;
            }
        }
    }
    if !hit_border
        && let (Some(gs), Some(ge)) = (found_glyph_start, found_glyph_end)
    {
        let glyph_w = ge.saturating_sub(gs) + 1;
        // Must look like 1-2 narrow letters (e.g. "I", "A", "\"W") and have clean bg just left of it
        let clean_outer_left = gs == 0 || col_ink_height(gs.saturating_sub(2)).0 == 0;
        if glyph_w <= ((lh as f32) * 1.35) as u32 && clean_outer_left {
            new_lx1 = gs.saturating_sub(2);
            expanded_left = true;
        }
    }

    // Scan RIGHT up to 0.9 * line_height (catches orphan trailing "!", "?", "\"", ".")
    let max_right = ((lh as f32) * 0.9).round() as u32;
    let scan_r_end = (lx2 + max_right).min(ow.saturating_sub(1));
    let mut r_gap = 0u32;
    let mut r_end: Option<u32> = None;
    let mut r_border = false;
    for x in lx2..=scan_r_end {
        let (cnt, leaks) = col_ink_height(x);
        if leaks && cnt > 0 {
            r_border = true;
            break;
        }
        if cnt >= 2 {
            r_end = Some(x);
            r_gap = 0;
        } else {
            r_gap += 1;
            if r_end.is_some() && r_gap >= (lh / 3).max(4) {
                break;
            }
            if r_end.is_none() && r_gap > ((lh as f32) * 0.55) as u32 {
                break;
            }
        }
    }
    if !r_border
        && let Some(re) = r_end
        && (re + 2 >= ow || col_ink_height((re + 2).min(ow - 1)).0 == 0)
    {
        new_lx2 = (re + 2).min(ow);
    }

    (new_lx1 as f32 / sx, new_lx2 as f32 / sx, expanded_left)
}

/// Determines whether the immediate background around a text box is dark (black narration box)
/// vs light (white/cream speech bubble).
fn box_background_is_dark(orig: &RgbImage, pw: f32, ph: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> bool {
    let ow = orig.width().max(1);
    let oh = orig.height().max(1);
    let sx = ow as f32 / pw.max(1.0);
    let sy = oh as f32 / ph.max(1.0);
    let ox1 = ((x1 * sx) as u32).min(ow - 1);
    let oy1 = ((y1 * sy) as u32).min(oh - 1);
    let ox2 = ((x2 * sx) as u32).clamp(ox1, ow - 1);
    let oy2 = ((y2 * sy) as u32).clamp(oy1, oh - 1);
    let mut dark = 0u32;
    let mut light = 0u32;
    for px in [ox1, (ox1 + ox2) / 2, ox2] {
        for py in [oy1.saturating_sub(2), (oy2 + 2).min(oh - 1)] {
            let l = rgb_luma(orig.get_pixel(px, py).0);
            if l <= 75 {
                dark += 1;
            } else if l >= 165 {
                light += 1;
            }
        }
    }
    dark > light
}

/// Checks whether a continuous speech-bubble outline or panel border sits in the EMPTY GAP
/// between two candidate text boxes in `orig_rgb` (prevents EVER merging separate twin bubbles
/// or crossing panel gutters, while keeping lines inside both light AND dark narration boxes intact!).
#[allow(clippy::too_many_arguments)]
fn has_dark_wall_between(
    orig: &RgbImage,
    proc_w: f32,
    proc_h: f32,
    ax1: f32,
    ay1: f32,
    ax2: f32,
    ay2: f32,
    bx1: f32,
    by1: f32,
    bx2: f32,
    by2: f32,
) -> bool {
    let dark_a = box_background_is_dark(orig, proc_w, proc_h, ax1, ay1, ax2, ay2);
    let dark_b = box_background_is_dark(orig, proc_w, proc_h, bx1, by1, bx2, by2);
    // Never merge a light speech bubble with a dark narration box!
    if dark_a != dark_b {
        return true;
    }

    let ow = orig.width().max(1);
    let oh = orig.height().max(1);
    let sx = ow as f32 / proc_w.max(1.0);
    let sy = oh as f32 / proc_h.max(1.0);
    let is_wall_px = |p: [u8; 3]| -> bool {
        let lum = rgb_luma(p);
        if dark_a {
            lum >= 185 // Bright divider between two separate black boxes
        } else {
            lum <= 95 // Dark ink border/gutter between two separate white bubbles
        }
    };

    // 1. Vertical gap check: inset by 2px from BOTH text boxes so letter ascenders/descenders
    // are NEVER mistaken for a border, and look for a continuous horizontal wall row across >= 4/5 samples!
    let (top_y2, bot_y1) = if ay2 < by1 {
        (ay2, by1)
    } else if by2 < ay1 {
        (by2, ay1)
    } else {
        (0.0, 0.0)
    };
    if bot_y1 > top_y2 {
        let y_start = ((top_y2 * sy).ceil() as u32).saturating_add(2).min(oh - 1);
        let y_end = ((bot_y1 * sy).floor() as u32).saturating_sub(2).min(oh - 1);
        if y_end > y_start {
            let cx_a = (ax1 + ax2) * 0.5;
            let cx_b = (bx1 + bx2) * 0.5;
            let ov_x1 = ax1.max(bx1).min(cx_a.min(cx_b));
            let ov_x2 = ax2.min(bx2).max(cx_a.max(cx_b));
            let x_lo = (ov_x1 * sx).clamp(0.0, (ow - 1) as f32);
            let x_hi = (ov_x2 * sx).clamp(x_lo, (ow - 1) as f32);

            for py in y_start..=y_end {
                let mut wall_hits = 0u32;
                for i in 0..5 {
                    let t = (i as f32 + 0.5) / 5.0;
                    let px =
                        (x_lo + (x_hi - x_lo) * t).round().clamp(0.0, (ow - 1) as f32) as u32;
                    if is_wall_px(orig.get_pixel(px, py).0) {
                        wall_hits += 1;
                    }
                }
                if wall_hits >= 4 {
                    return true;
                }
            }
        }
    }

    // 2. Horizontal gap check (side-by-side twin bubbles): look for a vertical border column across >= 3/5 rows
    let (left_x2, right_x1) = if ax2 < bx1 {
        (ax2, bx1)
    } else if bx2 < ax1 {
        (bx2, ax1)
    } else {
        (0.0, 0.0)
    };
    if right_x1 > left_x2 {
        let x_start = ((left_x2 * sx).ceil() as u32).saturating_add(2).min(ow - 1);
        let x_end = ((right_x1 * sx).floor() as u32).saturating_sub(2).min(ow - 1);
        if x_end > x_start {
            let y_lo = (ay1.max(by1).min(ay2.min(by2)) * sy).clamp(0.0, (oh - 1) as f32);
            let y_hi = (ay2.min(by2).max(ay1.max(by1)) * sy).clamp(y_lo, (oh - 1) as f32);
            for px in x_start..=x_end {
                let mut wall_hits = 0u32;
                for i in 0..5 {
                    let t = (i as f32 + 0.5) / 5.0;
                    let py =
                        (y_lo + (y_hi - y_lo) * t).round().clamp(0.0, (oh - 1) as f32) as u32;
                    if is_wall_px(orig.get_pixel(px, py).0) {
                        wall_hits += 1;
                    }
                }
                if wall_hits >= 3 {
                    return true;
                }
            }
        }
    }

    false
}

/// Groups individual OCR lines into coherent speech bubbles based on spatial overlap,
/// font-height compatibility, vertical gap, AND physical bubble-outline / panel-wall separation!
fn cluster_lines_into_bubbles(
    mut lines: Vec<RawOcrLineBox>,
    orig_opt: Option<(&RgbImage, f32, f32)>,
) -> Vec<BubbleCluster> {
    lines.sort_by(|a, b| {
        a.y1.partial_cmp(&b.y1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.x1.partial_cmp(&b.x1).unwrap_or(std::cmp::Ordering::Equal))
    });

    let mut clusters: Vec<BubbleCluster> = Vec::new();

    for line in lines {
        let lh = (line.y2 - line.y1).max(10.0);
        let l_cx = (line.x1 + line.x2) * 0.5;
        let l_w = (line.x2 - line.x1).max(12.0);

        let mut best_idx: Option<usize> = None;
        let mut best_dist = f32::MAX;

        for (idx, cl) in clusters.iter().enumerate() {
            let cl_w = (cl.x2 - cl.x1).max(12.0);
            let cl_cx = (cl.x1 + cl.x2) * 0.5;
            let avg_lh = cl
                .lines
                .iter()
                .map(|l| (l.y2 - l.y1).max(10.0))
                .sum::<f32>()
                / (cl.lines.len() as f32);

            // Lines in the same speech bubble have compatible font size; allow up to 2.45x ratio
            // because manhwa/manhua routinely emphasize 1 big bold italic line mid-bubble
            // (e.g. "O-OF / COURSE IT'S MINE, / I JUST BOUGHT IT")!
            let height_ratio = lh.max(avg_lh) / lh.min(avg_lh).max(1.0);
            if height_ratio > 2.45 {
                continue;
            }

            let v_gap = if line.y1 > cl.y2 {
                line.y1 - cl.y2
            } else if cl.y1 > line.y2 {
                cl.y1 - line.y2
            } else {
                0.0
            };

            // Tight speech-bubble line spacing (within ~1.28 line heights; separate bubbles sit farther apart)
            if v_gap > avg_lh.max(lh) * 1.28 {
                continue;
            }

            // Must overlap horizontally or be centered in the same speech bubble column
            let h_overlap = (line.x2.min(cl.x2) - line.x1.max(cl.x1)).max(0.0);
            let center_diff = (l_cx - cl_cx).abs();
            let horiz_ok = h_overlap > 0.0
                || center_diff <= (cl_w.max(l_w) * 0.55 + avg_lh * 0.70);

            // Prevent merging two separate distant bubbles side-by-side
            let max_merged_w = (line.x2.max(cl.x2) - line.x1.min(cl.x1)).max(1.0);
            let not_too_wide = max_merged_w <= (cl_w + l_w) * 1.20;

            if horiz_ok && not_too_wide {
                // Physical bubble-border / panel-gutter separation check!
                if let Some((orig, pw, ph)) = orig_opt
                    && has_dark_wall_between(
                        orig, pw, ph, cl.x1, cl.y1, cl.x2, cl.y2, line.x1, line.y1, line.x2,
                        line.y2,
                    )
                {
                    continue;
                }
                let score = v_gap + center_diff * 0.25;
                if score < best_dist {
                    best_dist = score;
                    best_idx = Some(idx);
                }
            }
        }

        if let Some(idx) = best_idx {
            let cl = &mut clusters[idx];
            cl.x1 = cl.x1.min(line.x1);
            cl.y1 = cl.y1.min(line.y1);
            cl.x2 = cl.x2.max(line.x2);
            cl.y2 = cl.y2.max(line.y2);
            cl.lines.push(line);
        } else {
            clusters.push(BubbleCluster {
                x1: line.x1,
                y1: line.y1,
                x2: line.x2,
                y2: line.y2,
                lines: vec![line],
            });
        }
    }

    // Sort lines inside each bubble top-to-bottom cleanly
    for cl in &mut clusters {
        cl.lines.sort_by(|a, b| {
            a.y1.partial_cmp(&b.y1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.x1.partial_cmp(&b.x1).unwrap_or(std::cmp::Ordering::Equal))
        });
    }

    // Sort bubbles top-to-bottom in reading order
    clusters.sort_by(|a, b| {
        let band_a = (a.y1 / 120.0).floor() as i32;
        let band_b = (b.y1 / 120.0).floor() as i32;
        band_a
            .cmp(&band_b)
            .then_with(|| a.x1.partial_cmp(&b.x1).unwrap_or(std::cmp::Ordering::Equal))
    });

    clusters
}

#[inline]
fn rgb_luma(p: [u8; 3]) -> u16 {
    (u16::from(p[0]) * 3 + u16::from(p[1]) * 6 + u16::from(p[2])) / 10
}

#[inline]
fn rgb_sat(p: [u8; 3]) -> u8 {
    p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])
}

#[inline]
fn rgb_manhattan(a: [u8; 3], b: [u8; 3]) -> u16 {
    u16::from(a[0].abs_diff(b[0]))
        + u16::from(a[1].abs_diff(b[1]))
        + u16::from(a[2].abs_diff(b[2]))
}

/// Perimeter-ring + interior speech-bubble validator & background color sampler!
/// Unlike tight-box checks that reject bold dense lettering inside real bubbles, this inspects
/// the 3px..8px ring AROUND the text lines (empty bubble interior!) + interior contrast,
/// supporting white, cream, gray, black, AND pastel/system manhwa boxes while still rejecting
/// busy painted character artwork & Japanese/Chinese SFX!
fn validate_and_sample_bubble_ring(
    orig: &RgbImage,
    nx1: f32,
    ny1: f32,
    nx2: f32,
    ny2: f32,
) -> Option<([u8; 3], String, String, bool)> {
    let w = orig.width().max(1);
    let h = orig.height().max(1);
    let x1 = ((nx1 * w as f32) as u32).min(w - 1);
    let y1 = ((ny1 * h as f32) as u32).min(h - 1);
    let x2 = ((nx2 * w as f32) as u32).clamp(x1, w - 1);
    let y2 = ((ny2 * h as f32) as u32).clamp(y1, h - 1);

    let mut interior: Vec<([u8; 3], u16, u8)> = Vec::new();
    let step_x = ((x2 - x1) / 12).max(1);
    let step_y = ((y2 - y1) / 10).max(1);

    let mut y = y1;
    while y <= y2 {
        let mut x = x1;
        while x <= x2 {
            let p = orig.get_pixel(x, y).0;
            interior.push((p, rgb_luma(p), rgb_sat(p)));
            x = x.saturating_add(step_x);
        }
        y = y.saturating_add(step_y);
    }

    // Sample 3px..7px outer perimeter ring around the text box (lands directly on clean bubble interior!)
    let mut ring: Vec<([u8; 3], u16, u8)> = Vec::new();
    for offset in [3u32, 6u32] {
        let rx1 = x1.saturating_sub(offset);
        let ry1 = y1.saturating_sub(offset);
        let rx2 = (x2 + offset).min(w - 1);
        let ry2 = (y2 + offset).min(h - 1);
        let rstep_x = ((rx2 - rx1) / 14).max(1);
        let rstep_y = ((ry2 - ry1) / 10).max(1);

        let mut rx = rx1;
        while rx <= rx2 {
            for &ry in &[ry1, ry2] {
                let p = orig.get_pixel(rx, ry).0;
                ring.push((p, rgb_luma(p), rgb_sat(p)));
            }
            rx = rx.saturating_add(rstep_x);
        }
        let mut ry = ry1;
        while ry <= ry2 {
            for &rx_edge in &[rx1, rx2] {
                let p = orig.get_pixel(rx_edge, ry).0;
                ring.push((p, rgb_luma(p), rgb_sat(p)));
            }
            ry = ry.saturating_add(rstep_y);
        }
    }

    if interior.is_empty() || ring.is_empty() {
        return None;
    }

    let int_total = interior.len();
    let ring_total = ring.len();

    // 1. Clean light / white / cream / pale-tinted speech bubble (works even with bold dense lettering!)
    let ring_light: Vec<_> = ring
        .iter()
        .filter(|s| s.1 >= 182 && s.2 <= 64)
        .copied()
        .collect();
    let int_light: Vec<_> = interior
        .iter()
        .filter(|s| s.1 >= 182 && s.2 <= 64)
        .copied()
        .collect();
    let int_dark_ink = interior.iter().filter(|s| s.1 <= 135).count();

    if (ring_light.len() * 100 / ring_total >= 34 || int_light.len() * 100 / int_total >= 36)
        && (int_light.len() * 100 / int_total >= 20)
        && (int_dark_ink * 100 / int_total >= 4)
    {
        let mut bg_pool = if ring_light.len() >= 6 {
            ring_light
        } else {
            int_light
        };
        bg_pool.sort_by_key(|s| s.1);
        let picked = bg_pool[bg_pool.len() * 65 / 100].0;
        let hex = format!("#{:02X}{:02X}{:02X}", picked[0], picked[1], picked[2]);
        return Some((picked, hex, "#111318".into(), false));
    }

    // 2. Clean black / dark-slate narration or inner-thought box with bright text
    let ring_dark: Vec<_> = ring
        .iter()
        .filter(|s| s.1 <= 68 && s.2 <= 58)
        .copied()
        .collect();
    let int_dark: Vec<_> = interior
        .iter()
        .filter(|s| s.1 <= 68 && s.2 <= 58)
        .copied()
        .collect();
    let int_bright_ink = interior.iter().filter(|s| s.1 >= 158).count();

    if (ring_dark.len() * 100 / ring_total >= 40 || int_dark.len() * 100 / int_total >= 44)
        && int_dark.len() * 100 / int_total >= 26
        && int_bright_ink * 100 / int_total >= 4
    {
        let mut bg_pool = if ring_dark.len() >= 6 {
            ring_dark
        } else {
            int_dark
        };
        bg_pool.sort_by_key(|s| s.1);
        let picked = bg_pool[bg_pool.len() / 2].0;
        let hex = format!("#{:02X}{:02X}{:02X}", picked[0], picked[1], picked[2]);
        return Some((picked, hex, "#F8FAFC".into(), true));
    }

    // 3. Uniform colored/pastel Manhwa system or thought boxes (e.g. sky-blue status window, soft pink/yellow box)
    let mut ring_by_lum = ring.clone();
    ring_by_lum.sort_by_key(|s| s.1);
    let med = ring_by_lum[ring_by_lum.len() / 2];
    let uniform_ring = ring
        .iter()
        .filter(|s| rgb_manhattan(s.0, med.0) <= 44)
        .count();
    let contrasting_ink = interior
        .iter()
        .filter(|s| s.1.abs_diff(med.1) >= 62)
        .count();

    if uniform_ring * 100 / ring_total >= 58 && contrasting_ink * 100 / int_total >= 6 {
        let is_dark = med.1 < 125;
        let hex = format!("#{:02X}{:02X}{:02X}", med.0[0], med.0[1], med.0[2]);
        let text_hex = if is_dark {
            "#F8FAFC".to_string()
        } else {
            "#111318".to_string()
        };
        return Some((med.0, hex, text_hex, is_dark));
    }

    // Reject busy/textured artwork regions (painted SFX, character hair, faces, clothes)
    None
}

/// Google Lens / Samsung Galaxy AI style pixel-level ink-only erasure patch builder!
/// - Operates ONLY inside each individual detected text line's tight rect (NOT the corners of an oval bubble!)
/// - Protects speech-bubble outlines & panel frames via boundary flood-fill so edges are NEVER notched
/// - Erases ONLY the dark/bright ink strokes + 2px anti-aliasing halo via 4-direction local background
///   interpolation (preserving gradients, off-white paper tint & screentone shading seamlessly!)
/// - Leaves EVERY untouched pixel 100% transparent (`alpha = 0`) -> ZERO white rectangular squares!
#[allow(clippy::too_many_arguments)]
fn build_lens_ink_erased_patch(
    orig: &RgbImage,
    nx1: f32,
    ny1: f32,
    nx2: f32,
    ny2: f32,
    proc_w: f32,
    proc_h: f32,
    lines: &[RawOcrLineBox],
    bg_rgb: [u8; 3],
    is_dark: bool,
) -> Option<String> {
    let ow = orig.width().max(1);
    let oh = orig.height().max(1);
    let bx1 = ((nx1 * ow as f32).floor() as u32).min(ow - 1);
    let by1 = ((ny1 * oh as f32).floor() as u32).min(oh - 1);
    let bx2 = ((nx2 * ow as f32).ceil() as u32).clamp(bx1 + 1, ow);
    let by2 = ((ny2 * oh as f32).ceil() as u32).clamp(by1 + 1, oh);

    let bw = (bx2 - bx1) as usize;
    let bh = (by2 - by1) as usize;
    if bw < 6 || bh < 6 || bw * bh > 2_200_000 {
        return None;
    }

    let bg_lum = rgb_luma(bg_rgb);
    let sx = ow as f32 / proc_w.max(1.0);
    let sy = oh as f32 / proc_h.max(1.0);

    // 1. Mark ONLY the tight pixel regions belonging to each individual OCR text line
    let mut in_line = vec![false; bw * bh];
    let mut in_line_pad = vec![false; bw * bh];
    for ln in lines {
        let lx1 = ((ln.x1 * sx).floor() as i32 - 2 - bx1 as i32).clamp(0, bw as i32 - 1) as usize;
        let ly1 = ((ln.y1 * sy).floor() as i32 - 2 - by1 as i32).clamp(0, bh as i32 - 1) as usize;
        let lx2 = ((ln.x2 * sx).ceil() as i32 + 2 - bx1 as i32).clamp(0, bw as i32) as usize;
        let ly2 = ((ln.y2 * sy).ceil() as i32 + 2 - by1 as i32).clamp(0, bh as i32) as usize;
        for y in ly1..ly2 {
            let row = y * bw;
            for x in lx1..lx2 {
                in_line[row + x] = true;
            }
        }
        let px1 = lx1.saturating_sub(2);
        let py1 = ly1.saturating_sub(2);
        let px2 = (lx2 + 2).min(bw);
        let py2 = (ly2 + 2).min(bh);
        for y in py1..py2 {
            let row = y * bw;
            for x in px1..px2 {
                in_line_pad[row + x] = true;
            }
        }
    }

    // Cache crop pixels & contrast classification
    let mut crop_rgb = vec![[0u8; 3]; bw * bh];
    let mut is_non_bg = vec![false; bw * bh];
    for y in 0..bh {
        let oy = by1 + y as u32;
        let row = y * bw;
        for x in 0..bw {
            let p = orig.get_pixel(bx1 + x as u32, oy).0;
            crop_rgb[row + x] = p;
            let lum = rgb_luma(p);
            let dist = rgb_manhattan(p, bg_rgb);
            let non_bg = if is_dark {
                lum > bg_lum.saturating_add(24) || dist > 56
            } else {
                lum < bg_lum.saturating_sub(24) || dist > 56
            };
            is_non_bg[row + x] = non_bg;
        }
    }

    // 2. Protect speech-bubble outlines / panel frames that touch the outer perimeter of the crop!
    // IMPORTANT: Never seed border protection from the raw TOP/BOTTOM edge of the image (`oy == 0`
    // or `oy == oh - 1`), because webtoon slices cut straight through speech-bubble text at image edges!
    let mut protected_border = vec![false; bw * bh];
    let mut visited = vec![false; bw * bh];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut comp: Vec<usize> = Vec::new();

    for y in 0..bh {
        for x in 0..bw {
            let oy = by1 + y as u32;
            let on_left_or_right = x == 0 || x + 1 == bw;
            let on_top_interior = y == 0 && oy > 0;
            let on_bot_interior = y + 1 == bh && oy + 1 < oh;
            let on_edge = on_left_or_right || on_top_interior || on_bot_interior;
            if !on_edge {
                continue;
            }
            let start = y * bw + x;
            if visited[start] || !is_non_bg[start] {
                continue;
            }
            comp.clear();
            visited[start] = true;
            queue.push_back(start);
            while let Some(cur) = queue.pop_front() {
                comp.push(cur);
                let cx = cur % bw;
                let cy = cur / bw;
                for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < bw && (ny as usize) < bh {
                        let ni = (ny as usize) * bw + (nx as usize);
                        if !visited[ni] && is_non_bg[ni] {
                            visited[ni] = true;
                            queue.push_back(ni);
                        }
                    }
                }
            }
            // Any non-bg structure touching crop edge spanning >= 16px (or > 18% of edge) is a bubble border / art!
            if comp.len() >= 16 {
                for &idx in &comp {
                    protected_border[idx] = true;
                }
            }
        }
    }

    // 3. Identify ONLY genuine text-ink pixels inside individual lines (excluding protected outlines)
    let mut raw_ink = vec![false; bw * bh];
    let mut ink_count = 0usize;
    let mut protected_in_line = 0usize;
    for i in 0..(bw * bh) {
        if in_line[i] && is_non_bg[i] {
            if protected_border[i] {
                protected_in_line += 1;
            } else {
                raw_ink[i] = true;
                ink_count += 1;
            }
        }
    }
    // Require genuine erasable interior ink (>= 16px and at least 42% of non-bg ink inside line rects);
    // if almost all dark pixels touched a frame/border (e.g. outlined title over detailed sky), skip
    // instead of drawing translated text on top of un-erased original text!
    let total_line_ink = ink_count + protected_in_line;
    if ink_count < 16 || (total_line_ink > 0 && ink_count * 100 / total_line_ink < 42) {
        return None;
    }

    // 4. Dilate ink mask by 2px (strictly within padded line rect & never touching protected borders)
    // to erase JPEG compression artifacts & anti-aliasing fringes around every English letter!
    let mut erase_mask = raw_ink.clone();
    for _pass in 0..2 {
        let prev = erase_mask.clone();
        for y in 0..bh {
            let row = y * bw;
            for x in 0..bw {
                if !prev[row + x] {
                    continue;
                }
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(bh - 1);
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(bw - 1);
                for ny in y0..=y1 {
                    let nrow = ny * bw;
                    for nx in x0..=x1 {
                        let ni = nrow + nx;
                        if in_line_pad[ni] && !protected_border[ni] {
                            erase_mask[ni] = true;
                        }
                    }
                }
            }
        }
    }

    // 5. Fast 4-direction local background interpolation (Telea-inspired inpainting in ~0.8ms!)
    let mut fill_rgb = crop_rgb.clone();
    let max_reach = 26usize;

    for y in 0..bh {
        let row = y * bw;
        for x in 0..bw {
            let idx = row + x;
            if !erase_mask[idx] {
                continue;
            }
            let mut acc_r = f32::from(bg_rgb[0]) * 0.12;
            let mut acc_g = f32::from(bg_rgb[1]) * 0.12;
            let mut acc_b = f32::from(bg_rgb[2]) * 0.12;
            let mut acc_w = 0.12_f32;

            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                for step in 1..=max_reach {
                    let nx = x as i32 + dx * step as i32;
                    let ny = y as i32 + dy * step as i32;
                    if nx < 0 || ny < 0 || (nx as usize) >= bw || (ny as usize) >= bh {
                        break;
                    }
                    let ni = (ny as usize) * bw + (nx as usize);
                    if !erase_mask[ni] && !is_non_bg[ni] && !protected_border[ni] {
                        let wt = 1.0 / (step as f32 + 0.5);
                        let p = crop_rgb[ni];
                        acc_r += f32::from(p[0]) * wt;
                        acc_g += f32::from(p[1]) * wt;
                        acc_b += f32::from(p[2]) * wt;
                        acc_w += wt;
                        break;
                    }
                }
            }
            fill_rgb[idx] = [
                (acc_r / acc_w).round().clamp(0.0, 255.0) as u8,
                (acc_g / acc_w).round().clamp(0.0, 255.0) as u8,
                (acc_b / acc_w).round().clamp(0.0, 255.0) as u8,
            ];
        }
    }

    // 1 fast 3x3 smoothing pass ONLY across erased ink pixels so tone transitions are invisible
    let before_smooth = fill_rgb.clone();
    for y in 1..bh.saturating_sub(1) {
        let row = y * bw;
        for x in 1..bw.saturating_sub(1) {
            let idx = row + x;
            if !erase_mask[idx] {
                continue;
            }
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut cnt = 0u32;
            for dy in [y - 1, y, y + 1] {
                let drow = dy * bw;
                for dx in [x - 1, x, x + 1] {
                    let ni = drow + dx;
                    if !protected_border[ni] {
                        let p = before_smooth[ni];
                        sr += u32::from(p[0]);
                        sg += u32::from(p[1]);
                        sb += u32::from(p[2]);
                        cnt += 1;
                    }
                }
            }
            if let (Some(r), Some(g), Some(b)) =
                (sr.checked_div(cnt), sg.checked_div(cnt), sb.checked_div(cnt))
            {
                fill_rgb[idx] = [r as u8, g as u8, b as u8];
            }
        }
    }

    // 6. Emit RGBA patch: erased ink pixels = opaque inpainted bg, 1px outer fringe = feathered alpha,
    // EVERY OTHER PIXEL = 100% TRANSPARENT (0, 0, 0, 0)!!
    let mut patch = RgbaImage::from_pixel(bw as u32, bh as u32, Rgba([0, 0, 0, 0]));
    for y in 0..bh {
        let row = y * bw;
        for x in 0..bw {
            let idx = row + x;
            if erase_mask[idx] {
                let p = fill_rgb[idx];
                patch.put_pixel(x as u32, y as u32, Rgba([p[0], p[1], p[2], 255]));
            } else if !protected_border[idx] {
                // 1px soft feather fringe around erased ink for invisible sub-pixel blending
                let has_erased_neighbor = (x > 0 && erase_mask[idx - 1])
                    || (x + 1 < bw && erase_mask[idx + 1])
                    || (y > 0 && erase_mask[idx - bw])
                    || (y + 1 < bh && erase_mask[idx + bw]);
                if has_erased_neighbor {
                    let p = fill_rgb[idx];
                    patch.put_pixel(x as u32, y as u32, Rgba([p[0], p[1], p[2], 145]));
                }
            }
        }
    }

    let mut png_bytes = Vec::new();
    let dyn_patch = DynamicImage::ImageRgba8(patch);
    dyn_patch
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{b64}"))
}

/// Checks if a single alphabetic token looks like plausible English (not garbled JP/CN/KR brush OCR!)
fn is_plausible_english_word(raw: &str) -> bool {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '\'' || *c == '-')
        .collect();
    if cleaned.is_empty() {
        return false;
    }
    let lower = cleaned.to_ascii_lowercase();
    // Common valid short words & RPG ranks
    if matches!(
        lower.as_str(),
        "i" | "a"
            | "to"
            | "of"
            | "in"
            | "it"
            | "is"
            | "be"
            | "as"
            | "at"
            | "so"
            | "we"
            | "he"
            | "by"
            | "or"
            | "on"
            | "do"
            | "if"
            | "me"
            | "my"
            | "up"
            | "an"
            | "go"
            | "no"
            | "us"
            | "am"
            | "ok"
            | "mr"
            | "ms"
            | "dr"
            | "s-rank"
            | "a-rank"
            | "b-rank"
            | "c-rank"
            | "d-rank"
            | "e-rank"
            | "f-rank"
            | "hp"
            | "mp"
            | "lv"
    ) {
        return true;
    }
    // Reject mixed digits glued inside letters like "1Enderwn" (except pure numbers like "100" or "2nd")
    let has_alpha = lower.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = lower.chars().any(|c| c.is_ascii_digit());
    if has_alpha
        && has_digit
        && !(lower.ends_with("st")
            || lower.ends_with("nd")
            || lower.ends_with("rd")
            || lower.ends_with("th")
            || lower.starts_with("lv"))
    {
        return false;
    }
    if !has_alpha {
        return true; // Pure numbers like "10" or "2026"
    }

    let letters: Vec<char> = lower.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if letters.len() <= 1 {
        return false;
    }

    // Reject mixed internal uppercase garbage like "APUa", "wMd", "aAvn" (real words are
    // lowercase, Title Case, or ALL CAPS — never random mixed-case OCR border artifacts!)
    let raw_letters: Vec<char> = cleaned.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if raw_letters.len() >= 3 {
        let upper_cnt = raw_letters.iter().filter(|c| c.is_ascii_uppercase()).count();
        let lower_cnt = raw_letters.len() - upper_cnt;
        let is_title_case = raw_letters[0].is_ascii_uppercase() && upper_cnt == 1;
        let is_camel_mc = cleaned.starts_with("Mc") || cleaned.starts_with("Mac");
        if upper_cnt >= 2 && lower_cnt >= 1 && !is_title_case && !is_camel_mc {
            return false;
        }
    }

    // Reject impossible English double-vowel/ending border noise ("aavn", "ta", "wmd")
    if matches!(lower.as_str(), "ta" | "aavn" | "apua" | "adpon" | "wmd" | "tn") {
        return false;
    }
    if lower.starts_with("aa") && lower.len() >= 3 {
        return false;
    }

    // Reject 3+ identical consecutive consonants like "wwwu", "nnnna" (SFX / OCR garbage),
    // while allowing expressive elongated manga vowels like "toooo...", "noooo!", "soooo!"
    let is_vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let mut run = 1usize;
    for i in 1..letters.len() {
        if letters[i] == letters[i - 1] {
            run += 1;
            if run >= 3 && !is_vowel(letters[i]) {
                return false;
            }
            if run >= 5 {
                return false;
            }
        } else {
            run = 1;
        }
    }

    // Must contain at least one vowel (a, e, i, o, u, y) and not 5+ consonants in a row
    let vowel_cnt = letters.iter().filter(|&&c| is_vowel(c)).count();
    if vowel_cnt == 0 {
        return false;
    }
    let mut cons_run = 0usize;
    for &c in &letters {
        if is_vowel(c) {
            cons_run = 0;
        } else {
            cons_run += 1;
            if cons_run >= 5 {
                return false;
            }
        }
    }
    // Reject very long garbage consonant-heavy strings (e.g. "skpsarlannna", "wmd")
    !(letters.len() >= 4 && (vowel_cnt * 100 / letters.len()) < 16)
}

/// Rejects breathing/fatigue sounds, SFX, and garbled JP/KR/CN OCR noise so ONLY genuine
/// readable English speech & narration bubbles are translated!
fn is_translatable_english_dialogue(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 2 || is_scanlator_watermark(trimmed) {
        return false;
    }
    let alpha_only: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() || c.is_whitespace() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = alpha_only.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }

    // Breathing, exhaustion, groans, animal noises & comic SFX that should NEVER be replaced/distorted
    const SFX_BREATHING_STOP: &[&str] = &[
        "haah", "hah", "ha", "haha", "hahaha", "huff", "pant", "gasp", "ugh", "uhh", "uh",
        "ahh", "ah", "argh", "arg", "grr", "grrr", "hmm", "hmph", "tsk", "tch", "pfft",
        "sigh", "sob", "cough", "wheeze", "gulp", "eek", "kyaa", "wah", "woah", "mhm",
        "eh", "oh", "ooh", "mm", "mmm", "whoosh", "boom", "bang", "crack", "slash",
        "thud", "shing", "clank", "drip", "fwoosh", "sfx", "maah", "aaah", "hehe", "phew",
        "snort", "snicker", "grunt", "groan", "panting", "huffing", "woof", "woff", "bark",
        "meow", "roar", "wham", "slam", "smack", "thump", "splat", "crunch", "chomp", "swish",
        "swoosh", "kaboom", "ding", "clack", "krak", "zzzt", "bzzz",
    ];
    if words.iter().all(|w| SFX_BREATHING_STOP.contains(w)) {
        return false;
    }

    // Single short word (<= 3 letters): allow real standalone manga exclamations/dialogue & currencies ("No!", "Yes!", "Yen")
    if words.len() == 1 {
        let w = words[0];
        if w.len() <= 3
            && !matches!(
                w,
                "no" | "ok"
                    | "me"
                    | "hi"
                    | "yo"
                    | "go"
                    | "up"
                    | "yes"
                    | "why"
                    | "who"
                    | "how"
                    | "now"
                    | "run"
                    | "die"
                    | "hey"
                    | "wow"
                    | "bye"
                    | "end"
                    | "god"
                    | "sir"
                    | "mom"
                    | "dad"
                    | "bro"
                    | "sis"
                    | "huh"
                    | "nah"
                    | "yep"
                    | "yup"
                    | "not"
                    | "all"
                    | "out"
                    | "bad"
                    | "mad"
                    | "you"
                    | "her"
                    | "him"
                    | "she"
                    | "one"
                    | "two"
                    | "man"
                    | "boy"
                    | "kid"
                    | "lie"
                    | "war"
                    | "win"
                    | "try"
                    | "hit"
                    | "cut"
                    | "see"
                    | "say"
                    | "yen"
                    | "won"
            )
        {
            return false;
        }
    }

    // Require strong majority of tokens to be plausible English words (blocks garbled JP/CN stroke OCR)
    let raw_tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let good_tokens = raw_tokens
        .iter()
        .filter(|tok| is_plausible_english_word(tok))
        .count();
    if good_tokens == 0 {
        return false;
    }
    // Single gibberish word or mostly garbled multi-word OCR
    if raw_tokens.len() == 1 {
        if words[0].len() >= 8 && !trimmed.contains('\'') && !trimmed.contains('-') {
            // Very long single OCR token without spaces often comes from merged SFX
            let v_cnt = words[0]
                .chars()
                .filter(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
                .count();
            if v_cnt * 100 / words[0].len() < 28 {
                return false;
            }
        }
        return true;
    }
    (good_tokens * 100 / raw_tokens.len()) >= 60
}

/// Strips unreadable OCR edge-noise words from the start/end of a real dialogue bubble
/// (e.g. `"Wmd wwwu if I want to pay..."` -> `"If I want to pay..."`).
fn trim_garbled_edge_words(text: &str) -> String {
    let mut tokens: Vec<&str> = text.split_whitespace().collect();
    while tokens.len() > 2 && !is_plausible_english_word(tokens[0]) {
        tokens.remove(0);
    }
    while tokens.len() > 2 && !is_plausible_english_word(tokens[tokens.len() - 1]) {
        tokens.pop();
    }
    let joined = tokens.join(" ");
    // Capitalize first letter cleanly after trimming leading noise
    let mut chars = joined.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
        }
        _ => joined,
    }
}

fn clean_manga_ocr_english(raw_lines: &[RawOcrLineBox]) -> String {
    let mut joined = String::new();
    for line in raw_lines {
        let part = line.text.trim();
        if part.is_empty() {
            continue;
        }
        if joined.ends_with('-') && part.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            // Re-join hyphenated word split across lines in narrow bubbles ("REINCAR-\nNATION")
            joined.pop();
            joined.push_str(part);
        } else {
            if !joined.is_empty() {
                joined.push(' ');
            }
            joined.push_str(part);
        }
    }
    // Fix common manga all-caps OCR artifacts ("I" misread as "|" or "l", excess spaces)
    let fixed = joined
        .replace('|', "I")
        .replace("  ", " ")
        .trim()
        .to_string();

    // If bubble is ALL CAPS (classic manga lettering), convert to clean sentence case so
    // neural translators preserve proper context instead of treating every word as an acronym!
    let letters: Vec<char> = fixed.chars().filter(|c| c.is_ascii_alphabetic()).collect();
    let upper_count = letters.iter().filter(|c| c.is_ascii_uppercase()).count();
    let mut result = if letters.len() >= 4 && upper_count * 100 / letters.len() >= 85 {
        let lower = fixed.to_ascii_lowercase();
        let mut out = String::with_capacity(lower.len());
        let mut cap_next = true;
        for ch in lower.chars() {
            if cap_next && ch.is_ascii_alphabetic() {
                out.push(ch.to_ascii_uppercase());
                cap_next = false;
            } else {
                out.push(ch);
                if matches!(ch, '.' | '!' | '?') {
                    cap_next = true;
                }
            }
        }
        // Restore standalone "i" / "i'm" / "i'll" / "i've" / "i'd"
        out.replace(" i ", " I ")
            .replace(" i'", " I'")
            .replace(" i.", " I.")
            .replace(" i!", " I!")
            .replace(" i?", " I?")
    } else {
        fixed
    };

    // Fix frequent comic ALL-CAPS & slanted bold-italic OCR confusions
    for (bad, good) in [
        ("hlinter", "hunter"),
        ("Hlinter", "Hunter"),
        ("dlingeon", "dungeon"),
        ("Dlingeon", "Dungeon"),
        ("dlngeon", "dungeon"),
        ("Dlngeon", "Dungeon"),
        (" lp ", " up "),
        (" lp.", " up."),
        (" lp!", " up!"),
        (" lp?", " up?"),
        ("give lp", "give up"),
        ("wake lp", "wake up"),
        ("stand lp", "stand up"),
        ("shut lp", "shut up"),
        ("level lp", "level up"),
        ("disci ple", "disciple"),
        ("Ijust ", "I just "),
        ("ijust ", "I just "),
        ("Ican't", "I can't"),
        ("ican't", "I can't"),
        ("Iwant ", "I want "),
        ("iwant ", "I want "),
        ("Idon't", "I don't"),
        ("idon't", "I don't"),
        ("Iwill ", "I will "),
        ("iwill ", "I will "),
        (" itig ", " it's "),
        ("Itig ", "It's "),
        ("didn't lome", "didn't come"),
        ("Didn't lome", "Didn't come"),
        (" lome ", " come "),
        (" lome?", " come?"),
        (" lome.", " come."),
        ("seizingwo bession", "by seizing possession"),
        ("Seizingwo bession", "By seizing possession"),
        ("isthis ", "is this "),
        ("Isthis ", "Is this "),
        (" itis ", " it is "),
        ("Itis ", "It is "),
        ("to g0", "to go"),
        ("To g0", "To go"),
        (" s0 ", " so "),
        (" i5 ", " is "),
        ("if t did", "if I did"),
        ("If t did", "If I did"),
        ("if I pid", "if I did"),
        ("If I pid", "If I did"),
        ("if i pid", "if I did"),
        ("emther", "either"),
        ("prevously", "previously"),
        ("Ie one day", "If one day"),
        ("ie one day", "if one day"),
        ("s-rank", "S-Rank"),
        ("a-rank", "A-Rank"),
        ("b-rank", "B-Rank"),
        ("c-rank", "C-Rank"),
        ("d-rank", "D-Rank"),
        ("e-rank", "E-Rank"),
    ] {
        if result.contains(bad) {
            result = result.replace(bad, good);
        }
    }
    result
}

/// Naturalizes Portuguese scanlation phrasing for Manga / Manhwa / Manhua dialogues!
fn polish_manga_ptbr(text: &str) -> String {
    let mut out = text.trim().to_string();
    let replacements = [
        ("Jovem mestre", "Jovem Mestre"),
        ("jovem mestre", "Jovem Mestre"),
        ("irmão mais velho sênior", "Irmão Sênior"),
        ("irmão sênior", "Irmão Sênior"),
        ("irmã sênior", "Irmã Sênior"),
        ("janela de status", "Janela de Status"),
        ("classificação S", "Rank S"),
        ("classificação A", "Rank A"),
        ("classificação B", "Rank B"),
        ("classificação C", "Rank C"),
        ("classificação D", "Rank D"),
        ("classificação E", "Rank E"),
        ("masmorra", "dungeon"),
        ("Masmorra", "Dungeon"),
        ("Não pode ser...", "Não pode ser..."),
        ("O que diabos", "Que diabos"),
        ("Que diabo", "Que diabos"),
        ("Droga!", "Droga!"),
    ];
    for (from, to) in replacements {
        if out.contains(from) {
            out = out.replace(from, to);
        }
    }
    out
}

/// Translates ALL speech bubbles on a page TOGETHER as a numbered dialogue sequence so the
/// translator preserves context across panels! Supports optional Gemini / OpenAI-compatible LLM
/// OR zero-config built-in contextual translator.
#[allow(clippy::too_many_arguments)]
async fn translate_bubbles_with_context(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    manga_title: &str,
    originals: &[String],
    target_lang: &str,
    provider: &str,
    api_key: Option<&str>,
    endpoint: Option<&str>,
    model: Option<&str>,
) -> (Vec<String>, String) {
    if originals.is_empty() {
        return (Vec::new(), "ocrs".to_string());
    }
    if target_lang.to_ascii_lowercase().starts_with("en") {
        return (originals.to_vec(), "ocrs (EN)".to_string());
    }

    // 1. Optional AI LLM Provider (Gemini or OpenAI-compatible / Local Ollama) for maximum scanlation quality!
    if provider == "gemini"
        && let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty())
        && let Some(llm_out) =
            translate_bubbles_via_gemini(client, key, model, manga_title, originals).await
    {
        return (llm_out, "OCRS Neural + Gemini Context AI".to_string());
    }

    if provider == "openai_compatible"
        && let Some(ep) = endpoint.map(str::trim).filter(|u| u.starts_with("http"))
        && let Some(llm_out) =
            translate_bubbles_via_openai_compat(client, ep, api_key, model, manga_title, originals)
                .await
    {
        return (llm_out, "OCRS Neural + Local/LLM Context AI".to_string());
    }

    // 2. Built-in Zero-Config Contextual Full-Page Translator
    // Sends all page bubbles separated by blank lines so Google's neural MT sees the full
    // dialogue context across panels without corrupting numbered markers!
    let joined = originals.join("\n\n");
    let batch_translated =
        translator::translate_text_cached(client, store, &joined, "pt-BR").await;

    let paragraphs: Vec<String> = batch_translated
        .split("\n\n")
        .map(|p| polish_manga_ptbr(p.trim()))
        .filter(|p| !p.is_empty())
        .collect();

    if paragraphs.len() == originals.len() {
        return (paragraphs, "OCRS Neural + Context PT-BR".to_string());
    }

    // Fallback: line-by-line split if paragraph count shifted slightly, or concurrent per-bubble
    let lines: Vec<String> = batch_translated
        .lines()
        .map(|l| polish_manga_ptbr(l.trim()))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() == originals.len() {
        return (lines, "OCRS Neural + Context PT-BR".to_string());
    }

    let futs = originals.iter().map(|orig| {
        let http = client.clone();
        let st = Arc::clone(store);
        let text = orig.clone();
        async move {
            let tr = translator::translate_text_cached(&http, &st, &text, "pt-BR").await;
            polish_manga_ptbr(&tr)
        }
    });
    let out = futures::future::join_all(futs).await;

    (out, "OCRS Neural + Context PT-BR".to_string())
}

async fn translate_bubbles_via_gemini(
    client: &Client,
    api_key: &str,
    model: Option<&str>,
    manga_title: &str,
    originals: &[String],
) -> Option<Vec<String>> {
    let model_name = model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("gemini-2.5-flash");
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent?key={api_key}"
    );
    let numbered: String = originals
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}: {}", i + 1, s))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Você é um tradutor profissional brasileiro de mangás, manhwas e manhuas. Traduza os balões abaixo da obra \"{manga_title}\" do inglês para português brasileiro natural, fluido e fiel ao contexto da cena (sem tradução literal seca; mantenha termos naturais de RPG/cultivo/artes marciais como Rank S, Mana, Dungeon, Seita, Jovem Mestre, Irmão Sênior). Retorne APENAS um array JSON de strings na mesma ordem e exatamente com {} itens.\n\n{}",
        originals.len(),
        numbered
    );

    let resp = client
        .post(&url)
        .json(&serde_json::json!({
            "contents": [{ "parts": [{ "text": prompt }] }],
            "generationConfig": { "responseMimeType": "application/json", "temperature": 0.25 }
        }))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let txt = val
        .get("candidates")?
        .as_array()?
        .first()?
        .get("content")?
        .get("parts")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()?;
    let arr: Vec<String> = serde_json::from_str(txt).ok()?;
    if arr.len() == originals.len() {
        Some(arr.into_iter().map(|s| polish_manga_ptbr(&s)).collect())
    } else {
        None
    }
}

async fn translate_bubbles_via_openai_compat(
    client: &Client,
    endpoint: &str,
    api_key: Option<&str>,
    model: Option<&str>,
    manga_title: &str,
    originals: &[String],
) -> Option<Vec<String>> {
    let model_name = model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("gpt-4o-mini");
    let numbered: String = originals
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}: {}", i + 1, s))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Traduza estes balões de mangá/manhwa da obra \"{manga_title}\" do inglês para português brasileiro natural e contextualizado. Responda SOMENTE um JSON array com exatamente {} strings:\n{}",
        originals.len(),
        numbered
    );

    let mut req = client
        .post(endpoint)
        .json(&serde_json::json!({
            "model": model_name,
            "temperature": 0.25,
            "messages": [
                { "role": "system", "content": "Você é um tradutor profissional de scanlation PT-BR. Responda apenas JSON válido." },
                { "role": "user", "content": prompt }
            ]
        }))
        .timeout(Duration::from_secs(25));
    if let Some(k) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let content = val
        .get("choices")?
        .as_array()?
        .first()?
        .get("message")?
        .get("content")?
        .as_str()?;
    let trimmed = content
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let arr: Vec<String> = serde_json::from_str(trimmed).ok()?;
    if arr.len() == originals.len() {
        Some(arr.into_iter().map(|s| polish_manga_ptbr(&s)).collect())
    } else {
        None
    }
}

/// Checks whether the very top or bottom edge of a sliced webtoon image cuts across a bright
/// speech bubble (so we know in ~0.1ms whether stitching a neighbor apron is worthwhile).
fn edge_has_cut_speech_bubble(img: &RgbImage, is_top: bool) -> bool {
    let (w, h) = img.dimensions();
    if w < 100 || h < 40 {
        return false;
    }
    let y_sample = if is_top { 2 } else { h - 3 };
    let y_inner = if is_top { 10.min(h - 1) } else { h.saturating_sub(11) };
    let mut run = 0u32;
    let mut max_run = 0u32;
    let mut x = 8u32;
    while x + 8 < w {
        let p1 = img.get_pixel(x, y_sample).0;
        let p2 = img.get_pixel(x, y_inner).0;
        let is_light_bubble =
            rgb_luma(p1) >= 220 && rgb_sat(p1) <= 32 && rgb_luma(p2) >= 210 && rgb_sat(p2) <= 36;
        if is_light_bubble {
            run += 4;
            if run > max_run {
                max_run = run;
                // A cut speech bubble spans at least ~55px horizontally across the slice edge
                if max_run >= 56 {
                    return true;
                }
            }
        } else {
            run = 0;
        }
        x += 4;
    }
    false
}

/// Full end-to-end Manga Page Speech-Bubble OCR + Context-Aware PT-BR Translation!
/// Supports optional `prev_image_url` / `next_image_url` for seamless vertical webtoon seam
/// stitching when scan sites slice images straight through the middle of a speech bubble!
#[allow(clippy::too_many_arguments)]
pub async fn translate_manga_page(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    app_data_dir: &Path,
    manga_title: &str,
    image_url: &str,
    referer: &str,
    target_lang: &str,
    provider: &str,
    api_key: Option<&str>,
    endpoint: Option<&str>,
    model: Option<&str>,
    prev_image_url: Option<&str>,
    next_image_url: Option<&str>,
) -> AppResult<MangaPageTranslationResult> {
    let cache_key = format!(
        "{image_url}|{target_lang}|{provider}|{}|{}",
        prev_image_url.unwrap_or(""),
        next_image_url.unwrap_or("")
    );
    if let Ok(guard) = translated_page_cache().lock()
        && let Some((ts, cached)) = guard.get(&cache_key)
        && ts.elapsed() < Duration::from_secs(30 * 60)
    {
        return Ok(cached.clone());
    }

    let (_, raw_bytes) = fetch_manga_page_bytes(client, image_url, referer).await?;
    // Fetch neighbor bytes concurrently ONLY if provided (usually 0ms cache hits in vertical reader!)
    let (prev_bytes, next_bytes) = tokio::join!(
        async {
            if let Some(pu) = prev_image_url.filter(|u| !u.is_empty()) {
                fetch_manga_page_bytes(client, pu, referer).await.ok().map(|(_, b)| b)
            } else {
                None
            }
        },
        async {
            if let Some(nu) = next_image_url.filter(|u| !u.is_empty()) {
                fetch_manga_page_bytes(client, nu, referer).await.ok().map(|(_, b)| b)
            } else {
                None
            }
        }
    );

    let result = translate_manga_page_from_bytes_with_neighbors(
        client,
        store,
        app_data_dir,
        manga_title,
        image_url,
        raw_bytes,
        prev_bytes,
        next_bytes,
        target_lang,
        provider,
        api_key,
        endpoint,
        model,
    )
    .await?;

    if let Ok(mut guard) = translated_page_cache().lock() {
        if guard.len() > 60 {
            guard.clear();
        }
        guard.insert(cache_key, (Instant::now(), result.clone()));
    }

    Ok(result)
}

#[allow(dead_code, clippy::too_many_arguments)]
pub async fn translate_manga_page_from_bytes(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    app_data_dir: &Path,
    manga_title: &str,
    image_url: &str,
    raw_bytes: Vec<u8>,
    target_lang: &str,
    provider: &str,
    api_key: Option<&str>,
    endpoint: Option<&str>,
    model: Option<&str>,
) -> AppResult<MangaPageTranslationResult> {
    translate_manga_page_from_bytes_with_neighbors(
        client,
        store,
        app_data_dir,
        manga_title,
        image_url,
        raw_bytes,
        None,
        None,
        target_lang,
        provider,
        api_key,
        endpoint,
        model,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn translate_manga_page_from_bytes_with_neighbors(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    app_data_dir: &Path,
    manga_title: &str,
    image_url: &str,
    raw_bytes: Vec<u8>,
    prev_bytes: Option<Vec<u8>>,
    next_bytes: Option<Vec<u8>>,
    target_lang: &str,
    provider: &str,
    api_key: Option<&str>,
    endpoint: Option<&str>,
    model: Option<&str>,
) -> AppResult<MangaPageTranslationResult> {
    let t0 = Instant::now();
    let engine = get_or_init_ocr_engine(client, app_data_dir).await?;

    struct DetectedBubbleRaw {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: String,
        bg_hex: String,
        text_hex: String,
        is_dark: bool,
        patch_data_url: Option<String>,
        erase_only: bool,
    }

    // Run CPU-intensive seam stitching + image enhancement + neural OCR + bubble clustering on Tokio blocking pool
    let (orig_w, orig_h, detected_bubbles) = tokio::task::spawn_blocking(move || -> AppResult<(u32, u32, Vec<DetectedBubbleRaw>)> {
        let dyn_img = image::load_from_memory(&raw_bytes)
            .map_err(|e| AppError::Parse(format!("Falha ao decodificar imagem: {e}")))?;
        let (orig_w, orig_h) = dyn_img.dimensions();
        let orig_rgb = dyn_img.to_rgb8();

        // Seamlessly stitch up to 340px from neighbor webtoon slices ONLY when a bubble is cut at y=0 or y=orig_h!
        const APRON_MAX: u32 = 340;
        let top_crop: Option<RgbImage> = if edge_has_cut_speech_bubble(&orig_rgb, true)
            && let Some(ref pb) = prev_bytes
            && let Ok(pimg) = image::load_from_memory(pb)
            && pimg.width() == orig_w
        {
            let ph_n = pimg.height();
            let ah = ph_n.min(APRON_MAX);
            if ah >= 24 {
                Some(image::imageops::crop_imm(&pimg.to_rgb8(), 0, ph_n - ah, orig_w, ah).to_image())
            } else {
                None
            }
        } else {
            None
        };

        let bot_crop: Option<RgbImage> = if edge_has_cut_speech_bubble(&orig_rgb, false)
            && let Some(ref nb) = next_bytes
            && let Ok(nimg) = image::load_from_memory(nb)
            && nimg.width() == orig_w
        {
            let nh_n = nimg.height();
            let ah = nh_n.min(APRON_MAX);
            if ah >= 24 {
                Some(image::imageops::crop_imm(&nimg.to_rgb8(), 0, 0, orig_w, ah).to_image())
            } else {
                None
            }
        } else {
            None
        };

        let top_apron = top_crop.as_ref().map(|i| i.height()).unwrap_or(0);
        let bot_apron = bot_crop.as_ref().map(|i| i.height()).unwrap_or(0);
        let stitched_h = top_apron + orig_h + bot_apron;

        let stitched_rgb: RgbImage = if top_apron == 0 && bot_apron == 0 {
            orig_rgb.clone()
        } else {
            let mut canvas = RgbImage::new(orig_w, stitched_h);
            if let Some(ref tc) = top_crop {
                image::imageops::replace(&mut canvas, tc, 0, 0);
            }
            image::imageops::replace(&mut canvas, &orig_rgb, 0, i64::from(top_apron));
            if let Some(ref bc) = bot_crop {
                image::imageops::replace(&mut canvas, bc, 0, i64::from(top_apron + orig_h));
            }
            canvas
        };

        let stitched_dyn = DynamicImage::ImageRgb8(stitched_rgb.clone());
        let (proc_rgb, proc_w, proc_h) = preprocess_manga_image_for_ocr(&stitched_dyn);
        let pw = proc_rgb.width();
        let ph = proc_rgb.height();

        // Build overlapping vertical tiles for tall webtoon strips, then skip pure-artwork tiles
        // in ~0.2ms and run neural OCR on remaining candidate tiles IN PARALLEL across CPU cores!
        let tile_h: u32 = if ph > pw.saturating_mul(2) { 1280 } else { ph };
        let overlap: u32 = if ph > pw.saturating_mul(2) { 140 } else { 0 };
        let mut tile_ranges: Vec<(u32, u32)> = Vec::new();
        let mut y_start: u32 = 0;
        while y_start < ph {
            let y_end = (y_start + tile_h).min(ph);
            if y_end - y_start < 24 {
                break;
            }
            tile_ranges.push((y_start, y_end));
            if y_end >= ph {
                break;
            }
            y_start = y_end.saturating_sub(overlap);
        }

        let per_tile_lines: Vec<(usize, Vec<RawOcrLineBox>)> = tile_ranges
            .par_iter()
            .enumerate()
            .filter_map(|(tile_idx, &(ys, ye))| {
                let cur_h = ye - ys;
                let tile_rgb = if ys == 0 && ye == ph {
                    proc_rgb.clone()
                } else {
                    image::imageops::crop_imm(&proc_rgb, 0, ys, pw, cur_h).to_image()
                };
                // Skip empty / art-only webtoon tiles before expensive neural DBNet!
                if tile_ranges.len() > 1 && !tile_has_candidate_speech_region(&tile_rgb) {
                    return None;
                }
                let img_source =
                    ImageSource::from_bytes(tile_rgb.as_raw(), tile_rgb.dimensions()).ok()?;
                let ocr_input = engine.prepare_input(img_source).ok()?;
                let word_rects = engine.detect_words(&ocr_input).ok()?;
                if word_rects.is_empty() {
                    return None;
                }
                let line_rects = engine.find_text_lines(&ocr_input, &word_rects);
                let line_texts = engine.recognize_text(&ocr_input, &line_rects).ok()?;

                let mut found = Vec::new();
                for maybe_line in line_texts {
                    let Some(line) = maybe_line else {
                        continue;
                    };
                    let txt = line.to_string();
                    if !is_meaningful_manga_text(&txt) {
                        continue;
                    }
                    let rect = line.bounding_rect();
                    found.push(RawOcrLineBox {
                        x1: rect.left() as f32,
                        y1: rect.top() as f32 + (ys as f32),
                        x2: rect.right() as f32,
                        y2: rect.bottom() as f32 + (ys as f32),
                        text: txt,
                    });
                }
                Some((tile_idx, found))
            })
            .collect();

        // CRITICAL: Deduplicate same-row duplicate detections (e.g. a cropped/garbled sub-box
        // sitting on the EXACT same vertical baseline across an overlapping tile seam) using
        // baseline center alignment `|cy1 - cy2| < 0.36 * min(h1, h2)` + horizontal overlap > 55%.
        // Stacked lines (even bold/italic lines whose slanted bbox touches the line above) have
        // `|cy1 - cy2| >= 0.65 * min(h1, h2)` so they are NEVER falsely dropped!
        let score_ocr_line = |l: &RawOcrLineBox| -> i32 {
            let good_words = l
                .text
                .split_whitespace()
                .filter(|w| is_plausible_english_word(w))
                .count() as i32;
            let alpha_cnt = l.text.chars().filter(|c| c.is_ascii_alphabetic()).count() as i32;
            let digit_pen = l.text.chars().filter(|c| c.is_ascii_digit()).count() as i32 * 4;
            good_words * 18 + alpha_cnt - digit_pen
        };

        let mut raw_tagged: Vec<(usize, RawOcrLineBox)> = Vec::new();
        for (tile_idx, batch) in per_tile_lines {
            for candidate in batch {
                if is_spiky_border_hallucination(&candidate, &proc_rgb) {
                    continue;
                }
                let ch = (candidate.y2 - candidate.y1).max(1.0);
                let cw = (candidate.x2 - candidate.x1).max(1.0);
                let ccy = (candidate.y1 + candidate.y2) * 0.5;

                let match_idx = raw_tagged.iter().position(|(prev_tile, prev)| {
                    let ix = prev.x2.min(candidate.x2) - prev.x1.max(candidate.x1);
                    let iy = prev.y2.min(candidate.y2) - prev.y1.max(candidate.y1);
                    if ix <= 0.0 || iy <= 0.0 {
                        return false;
                    }
                    let ph_l = (prev.y2 - prev.y1).max(1.0);
                    let pw_l = (prev.x2 - prev.x1).max(1.0);
                    let pcy = (prev.y1 + prev.y2) * 0.5;
                    let same_baseline =
                        (pcy - ccy).abs() < ph_l.min(ch) * 0.36 && ix / pw_l.min(cw) > 0.55;
                    if same_baseline {
                        return true;
                    }
                    if *prev_tile != tile_idx {
                        let inter = ix * iy;
                        let union = (pw_l * ph_l + cw * ch - inter).max(1.0);
                        return inter / union > 0.52;
                    }
                    false
                });

                if let Some(idx) = match_idx {
                    if score_ocr_line(&candidate) > score_ocr_line(&raw_tagged[idx].1) {
                        raw_tagged[idx] = (tile_idx, candidate);
                    }
                } else {
                    raw_tagged.push((tile_idx, candidate));
                }
            }
        }
        let raw_lines: Vec<RawOcrLineBox> = raw_tagged.into_iter().map(|(_, l)| l).collect();

        let clusters = cluster_lines_into_bubbles(raw_lines, Some((&stitched_rgb, proc_w, proc_h)));
        let sx_st = orig_w as f32 / proc_w.max(1.0);
        let sy_st = stitched_h as f32 / proc_h.max(1.0);
        let top_apron_f = top_apron as f32;
        let page_end_f = (top_apron + orig_h) as f32;

        // Validate bubbles + sweep orphan glyphs + map stitched seam bubbles back to current page!
        let bubbles_out: Vec<DetectedBubbleRaw> = clusters
            .into_par_iter()
            .filter_map(|mut cl| {
                // Drop spiky/garbled individual edge lines inside a cluster BEFORE cleaning
                if cl.lines.len() >= 2 {
                    cl.lines.retain(|ln| {
                        let toks: Vec<&str> = ln.text.split_whitespace().collect();
                        toks.iter().any(|t| is_plausible_english_word(t))
                    });
                    if cl.lines.is_empty() {
                        return None;
                    }
                    cl.x1 = cl.lines.iter().map(|l| l.x1).fold(f32::MAX, f32::min);
                    cl.y1 = cl.lines.iter().map(|l| l.y1).fold(f32::MAX, f32::min);
                    cl.x2 = cl.lines.iter().map(|l| l.x2).fold(0.0_f32, f32::max);
                    cl.y2 = cl.lines.iter().map(|l| l.y2).fold(0.0_f32, f32::max);
                }

                // Check whether this stitched bubble actually touches the current page [top_apron..page_end]
                let st_y1 = cl.y1 * sy_st;
                let st_y2 = cl.y2 * sy_st;
                let vis_y1 = st_y1.max(top_apron_f);
                let vis_y2 = st_y2.min(page_end_f);
                if vis_y2 <= vis_y1 + 4.0 {
                    return None;
                }

                let raw_clean = clean_manga_ocr_english(&cl.lines);
                let clean_en = trim_garbled_edge_words(&raw_clean);
                if !is_translatable_english_dialogue(&clean_en) {
                    return None;
                }

                // Initial normalized bounds in `stitched_rgb` for bubble background validation
                let pad_x = 5.0_f32;
                let pad_y = 4.0_f32;
                let init_nx1 = ((cl.x1 - pad_x) / proc_w).clamp(0.0, 0.98);
                let init_ny1 = ((cl.y1 - pad_y) / proc_h).clamp(0.0, 0.98);
                let init_nx2 = ((cl.x2 + pad_x) / proc_w).clamp(init_nx1 + 0.01, 1.0);
                let init_ny2 = ((cl.y2 + pad_y) / proc_h).clamp(init_ny1 + 0.01, 1.0);

                let (bg_rgb, bg_hex, text_hex, is_dark) = validate_and_sample_bubble_ring(
                    &stitched_rgb,
                    init_nx1,
                    init_ny1,
                    init_nx2,
                    init_ny2,
                )?;

                // Orphan single-glyph sweep on `stitched_rgb`
                let mut prepended_i = false;
                for (li, ln) in cl.lines.iter_mut().enumerate() {
                    let (new_x1, new_x2, expanded_left) = sweep_orphan_glyphs_in_line(
                        &stitched_rgb,
                        ln,
                        proc_w,
                        proc_h,
                        bg_rgb,
                        is_dark,
                    );
                    if new_x1 < ln.x1 {
                        ln.x1 = new_x1;
                        if li == 0 && expanded_left {
                            let low_l = ln.text.trim().to_ascii_lowercase();
                            if (low_l.starts_with("can't")
                                || low_l.starts_with("cant")
                                || low_l.starts_with("don't")
                                || low_l.starts_with("won't")
                                || low_l.starts_with("love ")
                                || low_l.starts_with("want ")
                                || low_l.starts_with("just ")
                                || low_l.starts_with("was ")
                                || low_l.starts_with("have ")
                                || low_l.starts_with("will ")
                                || low_l.starts_with("know ")
                                || low_l.starts_with("think ")
                                || low_l.starts_with("need "))
                                && !low_l.starts_with("i ")
                            {
                                prepended_i = true;
                            }
                        }
                    }
                    if new_x2 > ln.x2 {
                        ln.x2 = new_x2;
                    }
                }
                cl.x1 = cl.lines.iter().map(|l| l.x1).fold(f32::MAX, f32::min);
                cl.x2 = cl.lines.iter().map(|l| l.x2).fold(0.0_f32, f32::max);

                let final_en = if prepended_i {
                    format!(
                        "I {}",
                        clean_en
                            .chars()
                            .enumerate()
                            .map(|(i, c)| if i == 0 { c.to_ascii_lowercase() } else { c })
                            .collect::<String>()
                    )
                } else {
                    clean_en
                };

                // Determine seam ownership when a speech bubble spans across two sliced images:
                // - Larger half owns the full translated PT-BR text (tie goes to upper page)
                // - Smaller half becomes an `erase_only` patch so ZERO leftover English shows on neighbor page!
                let inside_h = vis_y2 - vis_y1;
                let prev_h = (top_apron_f - st_y1).max(0.0);
                let next_h = (st_y2 - page_end_f).max(0.0);
                let owns_text = if prev_h > 6.0 {
                    inside_h > prev_h
                } else if next_h > 6.0 {
                    inside_h >= next_h
                } else {
                    true
                };

                // Map line boxes & bubble bounds into THIS page's original pixel coords (`orig_w x orig_h`)
                let local_lines: Vec<RawOcrLineBox> = cl
                    .lines
                    .iter()
                    .filter_map(|ln| {
                        let ly1 = (ln.y1 * sy_st) - top_apron_f;
                        let ly2 = (ln.y2 * sy_st) - top_apron_f;
                        if ly2 <= 1.0 || ly1 >= orig_h as f32 - 1.0 {
                            return None;
                        }
                        Some(RawOcrLineBox {
                            x1: (ln.x1 * sx_st).clamp(0.0, orig_w as f32),
                            y1: ly1.clamp(0.0, orig_h as f32),
                            x2: (ln.x2 * sx_st).clamp(0.0, orig_w as f32),
                            y2: ly2.clamp(0.0, orig_h as f32),
                            text: ln.text.clone(),
                        })
                    })
                    .collect();
                if local_lines.is_empty() {
                    return None;
                }

                let local_x1 = local_lines.iter().map(|l| l.x1).fold(f32::MAX, f32::min);
                let local_y1 = local_lines.iter().map(|l| l.y1).fold(f32::MAX, f32::min);
                let local_x2 = local_lines.iter().map(|l| l.x2).fold(0.0_f32, f32::max);
                let local_y2 = local_lines.iter().map(|l| l.y2).fold(0.0_f32, f32::max);

                let nx1 = ((local_x1 - 5.0) / orig_w as f32).clamp(0.0, 0.98);
                let ny1 = ((local_y1 - 4.0) / orig_h as f32).clamp(0.0, 0.98);
                let nx2 = ((local_x2 + 5.0) / orig_w as f32).clamp(nx1 + 0.01, 1.0);
                let ny2 = ((local_y2 + 4.0) / orig_h as f32).clamp(ny1 + 0.01, 1.0);

                // Build Google Lens style transparent RGBA patch directly on `orig_rgb` (1:1 pixel coords!)
                let patch_data_url = build_lens_ink_erased_patch(
                    &orig_rgb,
                    nx1,
                    ny1,
                    nx2,
                    ny2,
                    orig_w as f32,
                    orig_h as f32,
                    &local_lines,
                    bg_rgb,
                    is_dark,
                )?;

                Some(DetectedBubbleRaw {
                    x: nx1,
                    y: ny1,
                    w: nx2 - nx1,
                    h: ny2 - ny1,
                    text: final_en,
                    bg_hex,
                    text_hex,
                    is_dark,
                    patch_data_url: Some(patch_data_url),
                    erase_only: !owns_text,
                })
            })
            .collect();

        Ok((orig_w, orig_h, bubbles_out))
    })
    .await
    .map_err(|e| AppError::Parse(e.to_string()))??;

    // Translate ONLY text-owning bubbles (skip `erase_only` secondary seam tails so zero duplicate text!)
    let translatable_indices: Vec<usize> = detected_bubbles
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.erase_only)
        .map(|(i, _)| i)
        .collect();
    let originals: Vec<String> = translatable_indices
        .iter()
        .map(|&i| detected_bubbles[i].text.clone())
        .collect();

    let (translated_subset, engine_label) = translate_bubbles_with_context(
        client,
        store,
        manga_title,
        &originals,
        target_lang,
        provider,
        api_key,
        endpoint,
        model,
    )
    .await;

    let mut translated_all = vec![String::new(); detected_bubbles.len()];
    for (pos, &orig_idx) in translatable_indices.iter().enumerate() {
        if let Some(tr) = translated_subset.get(pos) {
            translated_all[orig_idx] = tr.clone();
        }
    }

    let bubbles: Vec<TranslatedSpeechBubble> = detected_bubbles
        .into_iter()
        .zip(translated_all)
        .enumerate()
        .map(|(idx, (b, tr))| TranslatedSpeechBubble {
            id: idx + 1,
            x: b.x,
            y: b.y,
            width: b.w,
            height: b.h,
            original_text: if b.erase_only { String::new() } else { b.text },
            translated_text: tr,
            bg_hex: b.bg_hex,
            text_hex: b.text_hex,
            is_dark_box: b.is_dark,
            patch_data_url: b.patch_data_url,
        })
        .collect();

    let result = MangaPageTranslationResult {
        image_url: image_url.to_string(),
        image_width: orig_w,
        image_height: orig_h,
        engine_label,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        bubbles,
    };

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clusters_multiline_speech_bubble_and_normalizes_all_caps() {
        let lines = vec![
            RawOcrLineBox { x1: 100.0, y1: 100.0, x2: 240.0, y2: 122.0, text: "WAIT A".into() },
            RawOcrLineBox { x1: 95.0, y1: 126.0, x2: 245.0, y2: 148.0, text: "SECOND! I'M".into() },
            RawOcrLineBox { x1: 110.0, y1: 152.0, x2: 230.0, y2: 174.0, text: "NOT DONE!".into() },
            // Separate bubble far right
            RawOcrLineBox { x1: 500.0, y1: 110.0, x2: 640.0, y2: 132.0, text: "NO WAY!".into() },
        ];
        let clusters = cluster_lines_into_bubbles(lines, None);
        assert_eq!(clusters.len(), 2);
        let t1 = clean_manga_ocr_english(&clusters[0].lines);
        assert_eq!(t1, "Wait a second! I'm not done!");
        let t2 = clean_manga_ocr_english(&clusters[1].lines);
        assert_eq!(t2, "No way!");

        // Breathing / fatigue / SFX / garbled JP-CN OCR noise MUST be rejected
        assert!(!is_translatable_english_dialogue("Haah"));
        assert!(!is_translatable_english_dialogue("Huff... pant..."));
        assert!(!is_translatable_english_dialogue("Skpsarlannnna"));
        assert!(!is_translatable_english_dialogue("1Enderwn"));
        assert!(!is_translatable_english_dialogue("Wmd wwwu"));
        assert!(!is_translatable_english_dialogue("Tn n e"));
        assert!(!is_translatable_english_dialogue("APUa"));
        assert!(!is_translatable_english_dialogue("Mangabaznet"));
        assert!(!is_translatable_english_dialogue("MANGABAZ.NET"));
        // Real English dialogue MUST pass cleanly (including short replies like "No!", "Yes!")
        assert!(is_translatable_english_dialogue("No!"));
        assert!(is_translatable_english_dialogue("World's weakest hunter"));
        assert!(is_translatable_english_dialogue("I can't quit.."));
        assert_eq!(
            trim_garbled_edge_words("Wmd wwwu if I want to pay for my mother's medical bills adpon"),
            "If I want to pay for my mother's medical bills"
        );
    }

    #[tokio::test]
    #[ignore = "live test: downloads ocrs ONNX models (~12MB) and translates a real mgeko manga page"]
    async fn live_verify_real_manga_page_neural_ocr_and_ptbr_translation() {
        let client = crate::scraper::build_http_client().expect("http");
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(tmp.path().join("cat.json")).expect("store"),
        ));

        let pages = crate::manga_api::fetch_manga_chapter_pages(
            &client,
            "mgeko",
            "https://www.mgeko.cc/reader/en/solo-leveling-chapter-0-eng-li/",
        )
        .await
        .expect("chapter pages");
        assert!(pages.pages.len() >= 3);

        // Pick page #3 (dialogue page)
        let pg = &pages.pages[2.min(pages.pages.len() - 1)];
        let res = translate_manga_page(
            &client,
            &store,
            tmp.path(),
            "Solo Leveling",
            &pg.image_url,
            &pg.referer,
            "pt-BR",
            "builtin",
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .expect("ocr + translate");

        println!(
            "OCR+TRANSLATE ({}ms | {} | {}x{}): {} bubbles detected",
            res.elapsed_ms,
            res.engine_label,
            res.image_width,
            res.image_height,
            res.bubbles.len()
        );
        for b in &res.bubbles {
            println!(
                "  [{}] ({:.2},{:.2} {:.2}x{:.2}) bg={} | EN={:?} => PT={:?}",
                b.id, b.x, b.y, b.width, b.height, b.bg_hex, b.original_text, b.translated_text
            );
        }
        assert!(res.image_width > 100 && res.image_height > 100);
    }

    #[tokio::test]
    #[ignore = "live diagnostic on user screenshot chapters: Fated Villain Ch.375 & Starting With x10 Ch.13"]
    async fn live_diag_user_screenshot_chapters() {
        let client = crate::scraper::build_http_client().expect("http");
        let model_dir = std::env::temp_dir().join("yozora_ocr_models");
        let engine = get_or_init_ocr_engine(&client, &model_dir)
            .await
            .expect("ocr engine");

        let ch_urls = [
            ("fated_ch375", "https://www.mgeko.cc/reader/en/me-the-heavenly-destined-villain-mg1-chapter-375-eng-li/"),
            ("x10_ch13", "https://www.mgeko.cc/reader/en/xjaw-starting-with-x10-you-really-exploited-the-bug-chapter-13-eng-li/"),
        ];

        for (tag, url) in ch_urls {
            let pages = crate::manga_api::fetch_manga_chapter_pages(&client, "mgeko", url)
                .await
                .expect("pages");
            println!("=== {tag}: {} pages ===", pages.pages.len());
            let mut matched_pages = 0usize;
            for pg in &pages.pages {
                let Ok((_, raw_bytes)) = fetch_manga_page_bytes(&client, &pg.image_url, &pg.referer).await else {
                    continue;
                };
                let Ok(dyn_img) = image::load_from_memory(&raw_bytes) else {
                    continue;
                };
                let (ow, oh) = dyn_img.dimensions();
                let orig_rgb = dyn_img.to_rgb8();
                let (proc_rgb, proc_w, proc_h) = preprocess_manga_image_for_ocr(&dyn_img);
                let (pw, ph) = proc_rgb.dimensions();

                let tile_h: u32 = if ph > pw.saturating_mul(2) { 1280 } else { ph };
                let overlap: u32 = if ph > pw.saturating_mul(2) { 140 } else { 0 };
                let mut ys = 0u32;
                let mut all_lines: Vec<RawOcrLineBox> = Vec::new();
                while ys < ph {
                    let ye = (ys + tile_h).min(ph);
                    if ye - ys < 24 { break; }
                    let tile = if ys == 0 && ye == ph {
                        proc_rgb.clone()
                    } else {
                        image::imageops::crop_imm(&proc_rgb, 0, ys, pw, ye - ys).to_image()
                    };
                    if let Ok(src) = ImageSource::from_bytes(tile.as_raw(), tile.dimensions())
                        && let Ok(inp) = engine.prepare_input(src)
                        && let Ok(wrects) = engine.detect_words(&inp)
                    {
                        let lrects = engine.find_text_lines(&inp, &wrects);
                        if let Ok(ltexts) = engine.recognize_text(&inp, &lrects) {
                            for ml in ltexts.into_iter().flatten() {
                                let r = ml.bounding_rect();
                                all_lines.push(RawOcrLineBox {
                                    x1: r.left() as f32,
                                    y1: r.top() as f32 + ys as f32,
                                    x2: r.right() as f32,
                                    y2: r.bottom() as f32 + ys as f32,
                                    text: ml.to_string(),
                                });
                            }
                        }
                    }
                    if ye >= ph { break; }
                    ys = ye.saturating_sub(overlap);
                }

                let joined_all: String = all_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" | ");
                let low = joined_all.to_ascii_lowercase();
                if low.contains("miss wang") || low.contains("seizing") || low.contains("didn't") || low.contains("course") || low.contains("vitality") || low.contains("bought it") || low.contains("transcendence") || low.contains("planning") {
                    matched_pages += 1;
                    println!("  HIT {tag} pg#{} ({ow}x{oh}, proc {pw}x{ph}) url={}", pg.index, pg.image_url);
                    for (li, l) in all_lines.iter().enumerate() {
                        let spiky = is_spiky_border_hallucination(l, &proc_rgb);
                        let meaning = is_meaningful_manga_text(&l.text);
                        println!(
                            "    RAW[{li}] ({:.0},{:.0}..{:.0},{:.0} h={:.0}) meaning={meaning} spiky={spiky} text={:?}",
                            l.x1, l.y1, l.x2, l.y2, l.y2 - l.y1, l.text
                        );
                    }
                    // Also check clusters!
                    let mut dedup: Vec<RawOcrLineBox> = Vec::new();
                    for cand in all_lines {
                        if !is_meaningful_manga_text(&cand.text) || is_spiky_border_hallucination(&cand, &proc_rgb) {
                            continue;
                        }
                        let dup = dedup.iter().any(|prev| {
                            let ix = prev.x2.min(cand.x2) - prev.x1.max(cand.x1);
                            let iy = prev.y2.min(cand.y2) - prev.y1.max(cand.y1);
                            if ix <= 0.0 || iy <= 0.0 { return false; }
                            (ix * iy) / (((prev.x2 - prev.x1)*(prev.y2 - prev.y1)).min((cand.x2 - cand.x1)*(cand.y2 - cand.y1)).max(1.0)) > 0.45
                        });
                        if !dup { dedup.push(cand); }
                    }
                    let cls = cluster_lines_into_bubbles(dedup, Some((&orig_rgb, proc_w, proc_h)));
                    for (ci, cl) in cls.iter().enumerate() {
                        let en = trim_garbled_edge_words(&clean_manga_ocr_english(&cl.lines));
                        let ok_en = is_translatable_english_dialogue(&en);
                        let nx1 = ((cl.x1 - 5.0) / proc_w).clamp(0.0, 0.98);
                        let ny1 = ((cl.y1 - 4.0) / proc_h).clamp(0.0, 0.98);
                        let nx2 = ((cl.x2 + 5.0) / proc_w).clamp(nx1 + 0.01, 1.0);
                        let ny2 = ((cl.y2 + 4.0) / proc_h).clamp(ny1 + 0.01, 1.0);
                        let ring = validate_and_sample_bubble_ring(&orig_rgb, nx1, ny1, nx2, ny2);
                        println!(
                            "    CL[{ci}] lines={} ({:.0},{:.0}..{:.0},{:.0}) ok_en={ok_en} ring={} EN={:?}",
                            cl.lines.len(), cl.x1, cl.y1, cl.x2, cl.y2, ring.is_some(), en
                        );
                    }
                    if matched_pages >= 5 { break; }
                }
            }
        }
    }

    #[tokio::test]
    #[ignore = "live multi-manga visual benchmark: downloads 4 diverse mangas + low-res scan and exports Lens patches"]
    async fn live_verify_multi_manga_lens_translation_and_export() {
        let client = crate::scraper::build_http_client().expect("http");
        let out_dir = std::env::temp_dir().join("yozora_ocr_test");
        let _ = fs::create_dir_all(&out_dir);
        let model_dir = std::env::temp_dir().join("yozora_ocr_models");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(out_dir.join("test_store.json")).expect("store"),
        ));

        // Pre-warm OCR models once (simulates real app session where models stay loaded in OnceLock)
        let t_warm = Instant::now();
        let _ = get_or_init_ocr_engine(&client, &model_dir)
            .await
            .expect("init ocr");
        println!("OCR models ready in {}ms", t_warm.elapsed().as_millis());

        // Diverse real manga chapters:
        // 1. Manhwa full-color webtoon (Solo Leveling)
        // 2. Manhua full-color cultivation (I Am the Fated Villain on mgeko)
        // 3. Classic B&W Japanese Manga action/dialogue page (Chainsaw Man, page 5+)
        // 4. Manhwa with black narration boxes + white oval bubbles (Omniscient Reader)
        let targets = [
            ("01_manhwa_solo_leveling", "Solo Leveling", "mgeko", "https://www.mgeko.cc/reader/en/solo-leveling-chapter-0-eng-li/", 2usize),
            ("02_manhua_fated_villain", "I Am the Fated Villain", "mgeko", "https://www.mgeko.cc/manga/me-the-heavenly-destined-villain-mg1", 3usize),
            ("03_jp_bw_manga", "Chainsaw Man", "mgeko", "SEARCH:Chainsaw Man", 6usize),
            ("04_manhwa_orv", "Omniscient Reader", "mgeko", "SEARCH:Omniscient Reader", 3usize),
        ];

        for (slug, title, src_id, url_or_search, page_pick) in targets {
            let chapter_url = if let Some(q) = url_or_search.strip_prefix("SEARCH:") {
                let Ok(hub) = crate::manga_api::fetch_manga_hub(
                    &client, &store, None, q, None, None, None, "pt-BR",
                )
                .await
                else {
                    println!("SKIP {slug}: hub failed");
                    continue;
                };
                let Some(src) = hub.sources.first() else {
                    println!("SKIP {slug}: no sources");
                    continue;
                };
                // Pick an early readable chapter (near the end of newest-first list)
                let idx = src.chapters.len().saturating_sub(2);
                src.chapters[idx].url.clone()
            } else if !url_or_search.contains("/reader/") {
                let Ok(hub) = crate::manga_api::fetch_manga_hub(
                    &client,
                    &store,
                    None,
                    title,
                    Some("MangaGeko"),
                    Some(url_or_search),
                    None,
                    "pt-BR",
                )
                .await
                else {
                    println!("SKIP {slug}: hub failed");
                    continue;
                };
                let Some(src) = hub.sources.first() else {
                    println!("SKIP {slug}: no sources");
                    continue;
                };
                let idx = src.chapters.len().saturating_sub(2);
                src.chapters[idx].url.clone()
            } else {
                url_or_search.to_string()
            };

            let Ok(chap_pages) =
                crate::manga_api::fetch_manga_chapter_pages(&client, src_id, &chapter_url).await
            else {
                println!("SKIP {slug}: failed to fetch pages from {chapter_url}");
                continue;
            };
            if chap_pages.pages.is_empty() {
                println!("SKIP {slug}: 0 pages");
                continue;
            }

            // Pick a page with actual speech bubbles (scan up to 5 pages starting at page_pick)
            let mut chosen = None;
            for offset in 0..5 {
                let idx = (page_pick + offset).min(chap_pages.pages.len() - 1);
                let pg = &chap_pages.pages[idx];
                if let Ok(res) = translate_manga_page(
                    &client,
                    &store,
                    &model_dir,
                    title,
                    &pg.image_url,
                    &pg.referer,
                    "pt-BR",
                    "builtin",
                    None,
                    None,
                    None,
                    chap_pages.pages.get(idx.wrapping_sub(1)).map(|p| p.image_url.as_str()),
                    chap_pages.pages.get(idx + 1).map(|p| p.image_url.as_str()),
                )
                .await
                    && (res.bubbles.len() >= 2 || offset == 4)
                {
                    chosen = Some((pg.clone(), res));
                    break;
                }
            }

            if let Some((pg, res)) = chosen {
                if let Ok((_, raw_bytes)) =
                    fetch_manga_page_bytes(&client, &pg.image_url, &pg.referer).await
                {
                    let _ = fs::write(out_dir.join(format!("{slug}_orig.img")), &raw_bytes);
                }
                let json = serde_json::to_string_pretty(&res).expect("json");
                let _ = fs::write(out_dir.join(format!("{slug}_result.json")), json);
                println!(
                    "CASE {slug}: {}x{} | {}ms | {} bubbles (patches={})",
                    res.image_width,
                    res.image_height,
                    res.elapsed_ms,
                    res.bubbles.len(),
                    res.bubbles
                        .iter()
                        .filter(|b| b.patch_data_url.is_some())
                        .count()
                );
                for b in &res.bubbles {
                    println!(
                        "  [{}] ({:.2},{:.2} {:.2}x{:.2}) bg={} dark={} | EN={:?} => PT={:?}",
                        b.id,
                        b.x,
                        b.y,
                        b.width,
                        b.height,
                        b.bg_hex,
                        b.is_dark_box,
                        b.original_text,
                        b.translated_text
                    );
                }
            }
        }

        // Case 05: Deliberately degraded LOW-RESOLUTION (440px wide, JPEG quality 48!) scan test
        // to verify our CatmullRom upscaler + unsharp + auto-levels catches bubbles even on blurry scans!
        let src_low_path = out_dir.join("03_jp_bw_manga_orig.img");
        if let Ok(orig_bytes) = fs::read(&src_low_path)
            && let Ok(img) = image::load_from_memory(&orig_bytes)
        {
            let (ow, oh) = img.dimensions();
            let nw = 440u32;
            let nh = ((oh as f32) * (nw as f32 / ow.max(1) as f32)).round() as u32;
            let degraded = img.resize_exact(nw, nh, FilterType::Triangle).to_rgb8();
            let mut jpeg_buf = Vec::new();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_buf, 48);
            enc.encode_image(&degraded).expect("encode lowres jpeg");
            let _ = fs::write(out_dir.join("05_lowres_degraded_440px_orig.img"), &jpeg_buf);
            let low_res = translate_manga_page_from_bytes(
                &client,
                &store,
                &model_dir,
                "Chainsaw Man (Low-Res 440px Q48)",
                "local://lowres440",
                jpeg_buf,
                "pt-BR",
                "builtin",
                None,
                None,
                None,
            )
            .await
            .expect("lowres ocr");
            let _ = fs::write(
                out_dir.join("05_lowres_degraded_440px_result.json"),
                serde_json::to_string_pretty(&low_res).expect("json"),
            );
            println!(
                "CASE 05_lowres_degraded_440px: {}x{} | {}ms | {} bubbles (patches={})",
                low_res.image_width,
                low_res.image_height,
                low_res.elapsed_ms,
                low_res.bubbles.len(),
                low_res
                    .bubbles
                    .iter()
                    .filter(|b| b.patch_data_url.is_some())
                    .count()
            );
            for b in &low_res.bubbles {
                println!(
                    "  [{}] ({:.2},{:.2} {:.2}x{:.2}) bg={} | EN={:?} => PT={:?}",
                    b.id, b.x, b.y, b.width, b.height, b.bg_hex, b.original_text, b.translated_text
                );
            }
        }
    }

    #[tokio::test]
    #[ignore = "live visual verification of the user's EXACT 5 screenshot bug pages with seam stitching"]
    async fn live_verify_user_5_screenshots_fixed() {
        let client = crate::scraper::build_http_client().expect("http");
        let out_dir = std::env::temp_dir().join("yozora_ocr_visual_check");
        let _ = fs::create_dir_all(&out_dir);
        let model_dir = std::env::temp_dir().join("yozora_ocr_models");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(out_dir.join("store.json")).expect("store"),
        ));

        let _ = get_or_init_ocr_engine(&client, &model_dir)
            .await
            .expect("init ocr");

        let x10_pages = crate::manga_api::fetch_manga_chapter_pages(
            &client,
            "mgeko",
            "https://www.mgeko.cc/reader/en/xjaw-starting-with-x10-you-really-exploited-the-bug-chapter-13-eng-li/",
        )
        .await
        .expect("x10 ch13 pages");

        let fated_pages = crate::manga_api::fetch_manga_chapter_pages(
            &client,
            "mgeko",
            "https://www.mgeko.cc/reader/en/me-the-heavenly-destined-villain-mg1-chapter-375-eng-li/",
        )
        .await
        .expect("fated ch375 pages");

        // Exact pages from the user's 5 screenshots (including both sides of seam-sliced bubbles!)
        let jobs: Vec<(&str, &str, &Vec<crate::manga_api::MangaChapterPage>, usize)> = vec![
            ("s1_x10_pg3", "Starting With x10", &x10_pages.pages, 3),
            ("s2a_x10_pg10", "Starting With x10", &x10_pages.pages, 10),
            ("s2b_x10_pg11", "Starting With x10", &x10_pages.pages, 11),
            ("s3a_fated_pg0", "I Am The Fated Villain", &fated_pages.pages, 0),
            ("s3b_fated_pg1", "I Am The Fated Villain", &fated_pages.pages, 1),
            ("s4_fated_pg4", "I Am The Fated Villain", &fated_pages.pages, 4),
            ("s5_fated_pg5", "I Am The Fated Villain", &fated_pages.pages, 5),
        ];

        for (slug, title, pages, idx) in jobs {
            let pg = &pages[idx];
            let prev_u = idx.checked_sub(1).and_then(|i| pages.get(i)).map(|p| p.image_url.as_str());
            let next_u = pages.get(idx + 1).map(|p| p.image_url.as_str());

            let res = translate_manga_page(
                &client,
                &store,
                &model_dir,
                title,
                &pg.image_url,
                &pg.referer,
                "pt-BR",
                "builtin",
                None,
                None,
                None,
                prev_u,
                next_u,
            )
            .await
            .expect("translate user screenshot page");

            if let Ok((_, raw_bytes)) =
                fetch_manga_page_bytes(&client, &pg.image_url, &pg.referer).await
            {
                let _ = fs::write(out_dir.join(format!("{slug}_orig.img")), &raw_bytes);
            }
            let _ = fs::write(
                out_dir.join(format!("{slug}_result.json")),
                serde_json::to_string_pretty(&res).expect("json"),
            );

            println!(
                "USER_FIX {slug} ({}x{}, {}ms): {} bubbles",
                res.image_width,
                res.image_height,
                res.elapsed_ms,
                res.bubbles.len()
            );
            for b in &res.bubbles {
                println!(
                    "  [{}] ({:.3},{:.3} {:.3}x{:.3}) dark={} patch={} | EN={:?} => PT={:?}",
                    b.id,
                    b.x,
                    b.y,
                    b.width,
                    b.height,
                    b.is_dark_box,
                    b.patch_data_url.is_some(),
                    b.original_text,
                    b.translated_text
                );
            }
        }
    }
}

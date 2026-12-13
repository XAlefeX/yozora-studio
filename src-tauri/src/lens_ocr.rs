//! OCR do Google Lens (o mesmo serviço do Chrome) direto do Rust: reconhece
//! japonês, coreano, chinês e inglês, texto vertical e tiras longas. Substitui
//! só o OCR do pipeline de tradução de mangá; agrupamento em balões, apagar o
//! texto e traduzir continuam no `manga_ocr.rs`.

use image::RgbImage;
use prost::Message;

use crate::lens_proto as pb;

pub const LENS_URL: &str = "https://lensfrontend-pa.googleapis.com/v1/crupload";
/// Chave do Lens (a mesma que o Chrome usa). Não fica no código-fonte: entra na hora de
/// compilar, por `YOZORA_LENS_KEY` ou pelo arquivo `src-tauri/lens_key.txt` (fora do git,
/// ver `build.rs`). Sem ela o tradutor usa o OCR local.
const LENS_KEY: Option<&str> = option_env!("YOZORA_LENS_KEY");

fn lens_key() -> Result<&'static str, String> {
    LENS_KEY
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "Google Lens indisponível nesta compilação (sem YOZORA_LENS_KEY)".to_string())
}
const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Limite prático por imagem (spec: ≤ 3 MP).
pub const MAX_PIXELS: u64 = 3_000_000;
/// Sobreposição entre fatias de tiras longas (spec: 96 px).
pub const TILE_OVERLAP: u32 = 96;

/// Uma linha reconhecida, em pixels da imagem enviada.
#[derive(Debug, Clone, PartialEq)]
pub struct LensLine {
    pub text: String,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    /// Índice do parágrafo (linhas do mesmo balão costumam vir juntas).
    pub paragraph: usize,
}

/// Monta o protobuf da requisição (`AUTO_FILTER`, Chrome/Web, idioma da interface).
pub fn build_request(image_bytes: Vec<u8>, width: u32, height: u32, ui_lang: &str) -> Vec<u8> {
    use rand::Rng;
    let (language, region) = ui_lang.split_once('-').unwrap_or((ui_lang, ""));
    let mut analytics = vec![0u8; 16];
    rand::thread_rng().fill(&mut analytics[..]);
    pb::ServerRequest {
        objects_request: Some(pb::ObjectsRequest {
            request_context: Some(pb::RequestContext {
                request_id: Some(pb::RequestId {
                    uuid: rand::random::<u64>() | 1,
                    sequence_id: 1,
                    image_sequence_id: 1,
                    analytics_id: analytics,
                }),
                client_context: Some(pb::ClientContext {
                    platform: 3,
                    surface: 4,
                    locale_context: Some(pb::LocaleContext {
                        language: language.to_string(),
                        region: region.to_string(),
                        time_zone: String::new(),
                    }),
                    client_filters: Some(pb::AppliedFilters { filter: vec![pb::AppliedFilter { filter_type: 7 }] }),
                }),
            }),
            image_data: Some(pb::ImageData {
                payload: Some(pb::ImagePayload { image_bytes }),
                image_metadata: Some(pb::ImageMetadata { width: width as i32, height: height as i32 }),
            }),
        }),
    }
    .encode_to_vec()
}

fn half_px(v: f32) -> f32 {
    (v * 2.0).round() / 2.0
}

/// Linhas da resposta, convertidas para pixels de uma imagem `width × height`.
pub fn parse_response(bytes: &[u8], width: u32, height: u32) -> Result<Vec<LensLine>, String> {
    let resp = pb::ServerResponse::decode(bytes).map_err(|e| format!("resposta do Lens inválida: {e}"))?;
    if let Some(err) = resp.error
        && err.error_type != 0
    {
        return Err(format!("o Lens recusou a imagem (erro {})", err.error_type));
    }
    let paragraphs = resp
        .objects_response
        .and_then(|o| o.text)
        .and_then(|t| t.text_layout)
        .map(|l| l.paragraphs)
        .unwrap_or_default();
    let (w, h) = (width as f32, height as f32);
    let mut out = Vec::new();
    for (pi, p) in paragraphs.iter().enumerate() {
        for line in &p.lines {
            let mut text = String::new();
            for (i, wd) in line.words.iter().enumerate() {
                text.push_str(&wd.plain_text);
                if i + 1 < line.words.len()
                    && let Some(sep) = &wd.text_separator
                {
                    text.push_str(sep);
                }
            }
            let text = text.trim().to_string();
            if text.is_empty() {
                continue;
            }
            // Caixa da linha (ou união das palavras), em pixels, considerando a rotação.
            let boxes: Vec<pb::CenterRotatedBox> = match line.geometry.as_ref().and_then(|g| g.bounding_box.clone()) {
                Some(b) => vec![b],
                None => line.words.iter().filter_map(|wd| wd.geometry.as_ref()?.bounding_box.clone()).collect(),
            };
            if boxes.is_empty() {
                continue;
            }
            let (mut x1, mut y1, mut x2, mut y2) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for b in boxes {
                let (cx, cy) = (b.center_x * w, b.center_y * h);
                let (hw, hh) = (b.width * w / 2.0, b.height * h / 2.0);
                let (sin, cos) = b.rotation_z.sin_cos();
                let ex = hw * cos.abs() + hh * sin.abs();
                let ey = hw * sin.abs() + hh * cos.abs();
                x1 = x1.min(cx - ex);
                y1 = y1.min(cy - ey);
                x2 = x2.max(cx + ex);
                y2 = y2.max(cy + ey);
            }
            out.push(LensLine {
                text,
                x1: half_px(x1.max(0.0)),
                y1: half_px(y1.max(0.0)),
                x2: half_px(x2.min(w)),
                y2: half_px(y2.min(h)),
                paragraph: pi,
            });
        }
    }
    Ok(out)
}

/// Fatias verticais `(y0, y1)` para que cada pedaço tenha ≤ 3 MP, com sobreposição.
pub fn tile_tall_image(width: u32, height: u32) -> Vec<(u32, u32)> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    // Página comum (ou que cabe em 3 MP): uma requisição só (reduzida se preciso).
    if u64::from(width) * u64::from(height) <= MAX_PIXELS || height <= width.saturating_mul(2) {
        return vec![(0, height)];
    }
    let tile_h = ((MAX_PIXELS / u64::from(width)) as u32).max(TILE_OVERLAP * 3);
    let step = tile_h - TILE_OVERLAP;
    let mut out = Vec::new();
    let mut y = 0u32;
    loop {
        let end = (y + tile_h).min(height);
        out.push((y, end));
        if end >= height {
            break;
        }
        y += step;
    }
    out
}

async fn recognize_tile(client: &reqwest::Client, tile: RgbImage, ui_lang: &str) -> Result<Vec<LensLine>, String> {
    let key = lens_key()?;
    let (w, h) = tile.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    let scale = if pixels > MAX_PIXELS { (MAX_PIXELS as f64 / pixels as f64).sqrt() as f32 } else { 1.0 };
    let send = if scale < 1.0 {
        let (nw, nh) = (((w as f32) * scale) as u32, ((h as f32) * scale) as u32);
        image::imageops::resize(&tile, nw.max(1), nh.max(1), image::imageops::FilterType::Lanczos3)
    } else {
        tile
    };
    let (sw, sh) = send.dimensions();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92)
        .encode_image(&send)
        .map_err(|e| format!("jpeg: {e}"))?;
    let body = build_request(jpeg, sw, sh, ui_lang);
    let mut last_err = String::new();
    for wait_ms in [0u64, 1_500, 4_000] {
        if wait_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
        }
        let resp = client
            .post(LENS_URL)
            .header("Content-Type", "application/x-protobuf")
            .header("X-Goog-Api-Key", key)
            .header("User-Agent", CHROME_UA)
            .timeout(std::time::Duration::from_secs(25))
            .body(body.clone())
            .send()
            .await;
        match resp {
            Ok(r) if r.status().as_u16() == 429 || r.status().as_u16() == 503 => {
                last_err = format!("Lens ocupado ({})", r.status());
            }
            Ok(r) if r.status().is_success() => {
                let bytes = r.bytes().await.map_err(|e| e.to_string())?;
                let mut lines = parse_response(&bytes, sw, sh)?;
                if scale < 1.0 {
                    for l in &mut lines {
                        l.x1 /= scale;
                        l.y1 /= scale;
                        l.x2 /= scale;
                        l.y2 /= scale;
                    }
                }
                return Ok(lines);
            }
            Ok(r) => return Err(format!("Lens respondeu {}", r.status())),
            Err(e) => last_err = format!("Lens: {e}"),
        }
    }
    Err(last_err)
}

/// Reconhece o texto da imagem inteira: fatia tiras longas (até 3 em paralelo)
/// e descarta a metade de cada sobreposição para não duplicar linhas.
pub async fn recognize(client: &reqwest::Client, img: &RgbImage, ui_lang: &str) -> Result<Vec<LensLine>, String> {
    use futures::StreamExt;
    lens_key()?;
    let (w, h) = img.dimensions();
    let tiles = tile_tall_image(w, h);
    let last = tiles.len().saturating_sub(1);
    type TileResult = (usize, u32, u32, Result<Vec<LensLine>, String>);
    let results: Vec<TileResult> = futures::stream::iter(tiles.into_iter().enumerate())
        .map(|(i, (y0, y1))| {
            let tile = if y0 == 0 && y1 == h { img.clone() } else { image::imageops::crop_imm(img, 0, y0, w, y1 - y0).to_image() };
            async move { (i, y0, y1, recognize_tile(client, tile, ui_lang).await) }
        })
        .buffer_unordered(3)
        .collect()
        .await;
    let half = (TILE_OVERLAP / 2) as f32;
    let mut out = Vec::new();
    for (i, y0, y1, r) in results {
        for mut l in r? {
            let cy = (l.y1 + l.y2) / 2.0;
            if (i > 0 && cy < half) || (i < last && cy >= (y1 - y0) as f32 - half) {
                continue;
            }
            l.y1 += y0 as f32;
            l.y2 += y0 as f32;
            l.paragraph += i * 10_000;
            out.push(l);
        }
    }
    out.sort_by(|a, b| a.y1.total_cmp(&b.y1).then(a.x1.total_cmp(&b.x1)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nenhuma chave de API do Google ("AIza" + 35 caracteres) pode voltar ao código-fonte:
    /// o GitHub acusa vazamento. A chave do Lens entra só na compilação (ver `build.rs`).
    #[test]
    fn no_google_api_key_in_source_files() {
        fn is_key_char(c: u8) -> bool {
            c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
        }
        fn scan_file(p: &std::path::Path, found: &mut Vec<String>) {
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !matches!(ext, "rs" | "ts" | "tsx" | "js" | "json" | "toml" | "md" | "html" | "css" | "ps1" | "py" | "bat") {
                return;
            }
            let Ok(text) = std::fs::read(p) else { return };
            let prefix: &[u8] = b"AIza";
            for i in 0..text.len().saturating_sub(39) {
                if &text[i..i + 4] == prefix && text[i + 4..i + 39].iter().all(|&c| is_key_char(c)) {
                    found.push(format!("{} (byte {i})", p.display()));
                }
            }
        }
        fn scan_dir(dir: &std::path::Path, found: &mut Vec<String>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    scan_dir(&p, found);
                } else {
                    scan_file(&p, found);
                }
            }
        }
        let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = crate_dir.join("..");
        let mut found = Vec::new();
        scan_dir(&crate_dir.join("src"), &mut found);
        scan_dir(&repo.join("src"), &mut found);
        scan_dir(&repo.join("scripts"), &mut found);
        scan_dir(&repo.join("docs"), &mut found);
        for dir in [crate_dir, repo.as_path()] {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_file() {
                    scan_file(&e.path(), &mut found);
                }
            }
        }
        assert!(found.is_empty(), "chave de API no código-fonte: {found:?}");
    }

    /// O build.rs passa a chave do `lens_key.txt` (fora do git) para a compilação;
    /// sem arquivo nem variável, o Lens fica desligado e o tradutor usa o OCR local.
    #[test]
    fn lens_key_comes_from_the_local_key_file() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("lens_key.txt");
        let from_file = std::fs::read_to_string(file).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        match (from_file, std::env::var("YOZORA_LENS_KEY").ok()) {
            (Some(k), None) => assert_eq!(lens_key().ok(), Some(k.as_str()), "build.rs não passou a chave"),
            (None, None) => assert!(lens_key().is_err()),
            _ => {}
        }
    }

    fn bbox(cx: f32, cy: f32, w: f32, h: f32) -> Option<pb::Geometry> {
        Some(pb::Geometry {
            bounding_box: Some(pb::CenterRotatedBox { center_x: cx, center_y: cy, width: w, height: h, rotation_z: 0.0 }),
        })
    }

    fn word(t: &str, sep: Option<&str>) -> pb::Word {
        pb::Word { plain_text: t.into(), text_separator: sep.map(str::to_string), geometry: None }
    }

    #[test]
    fn lens_request_encodes_platform_surface_and_filter() {
        let bytes = build_request(vec![1, 2, 3], 640, 480, "pt-BR");
        let req = pb::ServerRequest::decode(bytes.as_slice()).unwrap();
        let obj = req.objects_request.unwrap();
        let ctx = obj.request_context.unwrap();
        let client = ctx.client_context.unwrap();
        assert_eq!((client.platform, client.surface), (3, 4));
        assert_eq!(client.client_filters.unwrap().filter[0].filter_type, 7);
        assert_eq!(client.locale_context.unwrap().language, "pt");
        assert!(ctx.request_id.unwrap().uuid != 0);
        let img = obj.image_data.unwrap();
        assert_eq!(img.payload.unwrap().image_bytes, vec![1, 2, 3]);
        let meta = img.image_metadata.unwrap();
        assert_eq!((meta.width, meta.height), (640, 480));
    }

    #[test]
    fn lens_response_decodes_lines() {
        let resp = pb::ServerResponse {
            error: None,
            objects_response: Some(pb::ObjectsResponse {
                text: Some(pb::Text {
                    content_language: "ja".into(),
                    text_layout: Some(pb::TextLayout {
                        paragraphs: vec![
                            pb::Paragraph {
                                lines: vec![pb::Line {
                                    words: vec![word("I", Some(" ")), word("can't", Some(" ")), word("go!", None)],
                                    geometry: bbox(0.5, 0.25, 0.5, 0.1),
                                }],
                                geometry: None,
                                writing_direction: 0,
                                content_language: "en".into(),
                            },
                            pb::Paragraph {
                                lines: vec![pb::Line { words: vec![word("行く", None), word("ぞ", None)], geometry: bbox(0.9, 0.5, 0.05, 0.4) }],
                                geometry: None,
                                writing_direction: 2,
                                content_language: "ja".into(),
                            },
                        ],
                    }),
                }),
            }),
        };
        let lines = parse_response(&resp.encode_to_vec(), 1000, 2000).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "I can't go!");
        assert_eq!((lines[0].x1, lines[0].y1, lines[0].x2, lines[0].y2), (250.0, 400.0, 750.0, 600.0));
        assert_eq!(lines[1].text, "行くぞ", "CJK sem espaço entre palavras");
        assert_eq!(lines[1].paragraph, 1);
    }

    #[test]
    fn lens_error_response_is_err() {
        let resp = pb::ServerResponse { error: Some(pb::ServerError { error_type: 2 }), objects_response: None };
        assert!(parse_response(&resp.encode_to_vec(), 10, 10).is_err());
    }

    /// Ao vivo: `YOZORA_LENS_SAMPLE=<png> cargo test --lib lens_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn lens_live_synthetic_page() {
        let path = std::env::var("YOZORA_LENS_SAMPLE").expect("defina YOZORA_LENS_SAMPLE");
        let img = image::open(path).unwrap().to_rgb8();
        let lines = recognize(&reqwest::Client::new(), &img, "pt-BR").await.unwrap();
        for l in &lines {
            println!("{:>5.0},{:>5.0} → {:>5.0},{:>5.0} [p{}] {}", l.x1, l.y1, l.x2, l.y2, l.paragraph, l.text);
        }
        assert!(lines.iter().any(|l| l.text.to_lowercase().contains("hello")));
    }

    #[test]
    fn tile_tall_image_respects_3mp_and_overlap() {
        assert_eq!(tile_tall_image(1000, 1500), vec![(0, 1500)], "página normal: uma fatia");
        let tiles = tile_tall_image(800, 12_000);
        assert!(tiles.len() >= 4);
        assert_eq!(tiles.first().unwrap().0, 0);
        assert_eq!(tiles.last().unwrap().1, 12_000);
        for w in tiles.windows(2) {
            assert_eq!(w[0].1 - w[1].0, TILE_OVERLAP, "sobreposição fixa");
        }
        assert!(tiles.iter().all(|(a, b)| u64::from(800 * (b - a)) <= MAX_PIXELS));
    }
}

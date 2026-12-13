use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

use crate::store::CatalogStore;

#[derive(Debug, Deserialize)]
struct GtxRoot {
    #[serde(default)]
    sentences: Vec<GtxSentence>,
}

#[derive(Debug, Deserialize)]
struct GtxSentence {
    trans: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MyMemoryRoot {
    #[serde(rename = "responseData")]
    response_data: Option<MyMemoryData>,
}

#[derive(Debug, Deserialize)]
struct MyMemoryData {
    #[serde(rename = "translatedText")]
    translated_text: Option<String>,
}

/// Refines neural PT-BR anime synopses so common literal English calques read naturally in Brazilian Portuguese.
pub fn polish_ptbr_anime_synopsis(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return text;
    }

    let replacements = [
        ("fatia da vida", "cotidiano"),
        ("Fatia da vida", "Cotidiano"),
        ("rei demônio", "Rei Demônio"),
        ("lorde demônio", "Lorde Demônio"),
        ("ensino médio", "colégio"),
        (" ,", ","),
        (" .", "."),
    ];
    for (from, to) in replacements {
        text = text.replace(from, to);
    }

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn build_cache_key(target_lang: &str, raw_text: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in raw_text.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{target_lang}:{hash:016x}:{}", raw_text.len())
}

fn extract_clients5_text(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Array(arr) => {
            let first = arr.first()?;
            extract_clients5_text(first)
        }
        _ => None,
    }
}

async fn try_clients5_neural(
    client: &Client,
    trimmed: &str,
    source_lang: &str,
    target_lang: &str,
) -> Option<String> {
    let mut url = Url::parse("https://clients5.google.com/translate_a/t").ok()?;
    url.query_pairs_mut()
        .append_pair("client", "dict-chrome-ex")
        .append_pair("sl", source_lang)
        .append_pair("tl", target_lang)
        .append_pair("q", trimmed);

    let resp = client
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .timeout(Duration::from_millis(5500))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let val: serde_json::Value = resp.json().await.ok()?;
    extract_clients5_text(&val)
}

async fn try_mymemory_neural(
    client: &Client,
    trimmed: &str,
    source_lang: &str,
    target_lang: &str,
) -> Option<String> {
    // MyMemory free tier supports up to 500 bytes per chunk
    if trimmed.len() > 490 {
        return None;
    }
    let sl = if source_lang == "auto" { "en" } else { source_lang };
    let mut url = Url::parse("https://api.mymemory.translated.net/get").ok()?;
    url.query_pairs_mut()
        .append_pair("q", trimmed)
        .append_pair("langpair", &format!("{sl}|{target_lang}"));

    let resp = client
        .get(url)
        .timeout(Duration::from_millis(5000))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed: MyMemoryRoot = resp.json().await.ok()?;
    parsed
        .response_data
        .and_then(|d| d.translated_text)
        .filter(|s| !s.trim().is_empty())
}

async fn try_gtx_fallback(
    client: &Client,
    trimmed: &str,
    source_lang: &str,
    target_lang: &str,
) -> Option<String> {
    let mut url = Url::parse("https://translate.googleapis.com/translate_a/single").ok()?;
    url.query_pairs_mut()
        .append_pair("client", "gtx")
        .append_pair("sl", source_lang)
        .append_pair("tl", target_lang)
        .append_pair("dt", "t")
        .append_pair("dj", "1")
        .append_pair("q", trimmed);

    let resp = client
        .get(url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .timeout(Duration::from_millis(4500))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed: GtxRoot = resp.json().await.ok()?;
    let joined: String = parsed
        .sentences
        .into_iter()
        .filter_map(|s| s.trans)
        .collect::<Vec<_>>()
        .join("");
    (!joined.trim().is_empty()).then(|| joined.trim().to_string())
}

async fn request_neural_translation(
    client: &Client,
    text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let raw = match try_clients5_neural(client, trimmed, source_lang, target_lang).await {
        Some(t) => Some(t),
        None => match try_mymemory_neural(client, trimmed, source_lang, target_lang).await {
            Some(t) => Some(t),
            None => try_gtx_fallback(client, trimmed, source_lang, target_lang).await,
        },
    }?;

    let out = if target_lang.starts_with("pt") {
        polish_ptbr_anime_synopsis(&raw)
    } else {
        raw.trim().to_string()
    };

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Igual a `translate_text_cached`, mas detecta o idioma de origem (japonês,
/// coreano, chinês…). Usado pelo tradutor de mangá com OCR do Lens.
pub async fn translate_text_cached_auto(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    raw_text: &str,
    target_lang: &str,
) -> String {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tl = if target_lang.to_ascii_lowercase().starts_with("en") { "en" } else { "pt-BR" };
    let key = format!("auto:{}", build_cache_key(tl, trimmed));
    if let Ok(guard) = store.lock()
        && let Some(cached) = guard.get_translation(&key)
    {
        return cached;
    }
    if let Some(translated) = request_neural_translation(client, trimmed, "auto", tl).await {
        if let Ok(mut guard) = store.lock() {
            guard.save_translations(vec![(key, translated.clone())]);
        }
        return translated;
    }
    trimmed.to_string()
}

/// Só consulta o cache de traduções (sem rede). Usado para responder rápido.
pub fn cached_translation(store: &Arc<Mutex<CatalogStore>>, raw_text: &str, target_lang: &str) -> Option<String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let norm_lang = if target_lang.to_ascii_lowercase().starts_with("en") { "en" } else { "pt-BR" };
    let key = build_cache_key(norm_lang, trimmed);
    store.lock().ok()?.get_translation(&key)
}

pub async fn translate_text_cached(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    raw_text: &str,
    target_lang: &str,
) -> String {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let norm_lang = if target_lang.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        "pt-BR"
    };

    let key = build_cache_key(norm_lang, trimmed);
    if let Ok(guard) = store.lock()
        && let Some(cached) = guard.get_translation(&key)
    {
        return cached;
    }

    let (sl_code, tl_code) = if norm_lang == "en" {
        ("auto", "en")
    } else {
        ("en", "pt-BR")
    };
    if let Some(translated) = request_neural_translation(client, trimmed, sl_code, tl_code).await {
        if let Ok(mut guard) = store.lock() {
            guard.save_translations(vec![(key, translated.clone())]);
        }
        return translated;
    }

    trimmed.to_string()
}

/// Translates multiple synopses concurrently (up to 4 in flight) with disk cache batching.
pub async fn translate_many_cached(
    client: &Client,
    store: &Arc<Mutex<CatalogStore>>,
    texts: Vec<String>,
    target_lang: &str,
) -> Vec<String> {
    let norm_lang = if target_lang.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        "pt-BR"
    };
    let (sl_code, tl_code) = if norm_lang == "en" {
        ("auto", "en")
    } else {
        ("en", "pt-BR")
    };

    let mut results = vec![String::new(); texts.len()];
    let mut misses: Vec<(usize, String, String)> = Vec::new();

    {
        let guard = store.lock().ok();
        for (idx, txt) in texts.into_iter().enumerate() {
            let trimmed = txt.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            let key = build_cache_key(norm_lang, &trimmed);
            if let Some(ref g) = guard
                && let Some(hit) = g.get_translation(&key)
            {
                results[idx] = hit;
            } else {
                results[idx] = trimmed.clone();
                misses.push((idx, key, trimmed));
            }
        }
    }

    if misses.is_empty() {
        return results;
    }

    let fetched: Vec<(usize, String, String)> = stream::iter(misses)
        .map(|(idx, key, raw)| {
            let http = client.clone();
            async move {
                request_neural_translation(&http, &raw, sl_code, tl_code)
                    .await
                    .map(|tr| (idx, key, tr))
            }
        })
        .buffer_unordered(4)
        .filter_map(|x| async move { x })
        .collect()
        .await;

    let mut to_persist = Vec::with_capacity(fetched.len());
    for (idx, key, tr) in fetched {
        results[idx] = tr.clone();
        to_persist.push((key, tr));
    }

    if !to_persist.is_empty()
        && let Ok(mut guard) = store.lock()
    {
        guard.save_translations(to_persist);
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polish_ptbr_should_clean_spacing_and_calques() {
        let raw = "Uma história de fatia da vida contra o rei demônio .";
        assert_eq!(
            polish_ptbr_anime_synopsis(raw),
            "Uma história de cotidiano contra o Rei Demônio."
        );
    }
}

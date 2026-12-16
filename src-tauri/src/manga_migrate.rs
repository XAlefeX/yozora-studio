//! Migração da lista de mangás: VyvyManga → MangaGeko só quando o título é idêntico,
//! e capa conferida (oficial só com título idêntico; senão a capa da própria fonte).
//!
//! Regras (spec 2026-12-13): nunca trocar para obra errada — na dúvida fica no vyvy;
//! fontes adultas e outras intocadas; mgeko uma busca por vez com ≥ 700 ms entre buscas e
//! cache por título; backup antes de gravar. Ferramenta de manutenção: roda pelo teste
//! ignorado `migrate_live_library_to_mgeko` (por isso o módulo só compila em teste).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use reqwest::Client;
use scraper::{Html, Selector};

use crate::mal::normalize_search_text;
use crate::user_library::LibraryEntry;

pub const MGEKO_BASE: &str = "https://www.mgeko.cc";
pub const VYVY_BASE: &str = "https://mangavyvy.net";
pub const MGEKO_GAP_MS: u64 = 700;
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Um resultado da busca do mgeko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceHit {
    pub title: String,
    pub url: String,
    pub cover_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationDecision {
    /// Troca para o mgeko (endereço completo, para o app abrir a obra exata).
    Migrate { url: String, cover_url: String, matched_title: String },
    /// Fica no vyvy: nenhum título idêntico no mgeko.
    KeepNoMatch,
    /// Fica no vyvy: mais de uma obra no mgeko com o mesmo título.
    KeepAmbiguous(Vec<String>),
    /// Fica no vyvy: o mgeko não respondeu.
    KeepSearchFailed,
    /// Não entra na migração (fonte adulta, já no mgeko, outra fonte).
    Untouched,
}

/// Uma obra oficial (AniList) candidata a dar a capa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialHit {
    pub anilist_id: u64,
    pub titles: Vec<String>,
    pub cover_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverDecision {
    Official { cover_url: String, anilist_id: u64 },
    Source(String),
    Keep,
}

/// Forma canônica para comparação estrita: sem etiquetas entre parênteses/colchetes,
/// apóstrofo colado ("Extra's" → "extras"), "&" → "and", sem acento/pontuação, sem "the" inicial.
pub fn canonical_title(raw: &str) -> String {
    let unbracketed = strip_bracket_groups(raw);
    let base = if unbracketed.trim().is_empty() { raw } else { unbracketed.as_str() };
    let glued: String = base
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´'))
        .collect::<String>()
        .replace('&', " and ");
    let norm = normalize_search_text(&glued);
    match norm.strip_prefix("the ") {
        Some(rest) => rest.to_string(),
        None => norm,
    }
}

fn strip_bracket_groups(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth = 0u32;
    for c in raw.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn compact(canon: &str) -> String {
    canon.split_whitespace().collect()
}

/// Verdadeiro só quando o candidato é o MESMO título de algum dos nomes conhecidos.
/// Continuação, spin-off e temporada nunca batem.
pub fn titles_match_strict(known: &[String], candidate: &str) -> bool {
    let cand = canonical_title(candidate);
    if cand.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return false;
    }
    let cand_compact = compact(&cand);
    known.iter().any(|k| {
        let kc = canonical_title(k);
        !kc.is_empty() && (kc == cand || compact(&kc) == cand_compact)
    })
}

/// Nomes conhecidos da obra na lista: título, título alternativo e apelidos (sem repetição).
pub fn known_titles(entry: &LibraryEntry) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let candidates = std::iter::once(entry.title.as_str())
        .chain(entry.title_alt.as_deref())
        .chain(entry.aliases.iter().map(String::as_str));
    for t in candidates {
        let t = t.trim();
        let key = canonical_title(t);
        if !key.is_empty() && seen.insert(key) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn is_vyvy(entry: &LibraryEntry) -> bool {
    entry.media_kind == "manga"
        && entry
            .source_name
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains("vyvy"))
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Maior trecho do título sem pontuação (a busca do site é por trecho exato, então isto acha a
/// obra mesmo quando a pontuação difere: vírgula, `%`, apóstrofo reto ou curvo).
fn longest_plain_segment(title: &str) -> Option<String> {
    title
        .split(|c: char| !(c.is_alphanumeric() || c == ' '))
        .map(collapse_spaces)
        .filter(|seg| seg.split(' ').count() >= 2 || seg.chars().count() >= 10)
        .max_by_key(|seg| seg.chars().count())
}

/// Até 2 buscas por obra: o título como está (sem etiquetas entre parênteses) e o maior trecho
/// sem pontuação; se não houver trecho diferente, o próximo nome em letras latinas.
pub fn search_queries(entry: &LibraryEntry) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |q: String, out: &mut Vec<String>| {
        if out.len() < 2
            && q.chars().filter(|c| c.is_alphanumeric()).count() >= 3
            && !out.iter().any(|x| x.eq_ignore_ascii_case(&q))
        {
            out.push(q);
        }
    };
    for t in known_titles(entry) {
        let full = collapse_spaces(&strip_bracket_groups(&t));
        let ascii_alpha = full.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let total_alpha = full.chars().filter(|c| c.is_alphabetic()).count();
        if ascii_alpha < 3 || ascii_alpha * 100 / total_alpha.max(1) < 70 {
            continue;
        }
        if let Some(seg) = longest_plain_segment(&full) {
            push(full, &mut out);
            push(seg, &mut out);
        } else {
            push(full, &mut out);
        }
        if out.len() == 2 {
            break;
        }
    }
    out
}

fn absolute(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http") {
        href.to_string()
    } else if href.starts_with('/') {
        format!("{base}{href}")
    } else {
        String::new()
    }
}

/// Lê os itens da página de busca do mgeko (capa vem em `data-src`, relativa).
pub fn parse_mgeko_search(html: &str) -> Vec<SourceHit> {
    let doc = Html::parse_document(html);
    let (Ok(li_sel), Ok(a_sel), Ok(img_sel)) = (
        Selector::parse("li.novel-item"),
        Selector::parse("a[href^='/manga/']"),
        Selector::parse("img"),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for li in doc.select(&li_sel) {
        let Some(a) = li.select(&a_sel).next() else {
            continue;
        };
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let title = a
            .value()
            .attr("title")
            .map(str::to_string)
            .unwrap_or_else(|| a.text().collect::<Vec<_>>().join(" "))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let cover = li
            .select(&img_sel)
            .next()
            .and_then(|im| {
                im.value()
                    .attr("data-src")
                    .or_else(|| im.value().attr("src"))
                    .filter(|src| !src.contains("loading."))
            })
            .map(|src| absolute(MGEKO_BASE, src))
            .unwrap_or_default();
        out.push(SourceHit {
            title,
            url: absolute(MGEKO_BASE, href).trim_end_matches('/').to_string(),
            cover_url: cover,
        });
    }
    out
}

pub fn extract_og_image(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("meta[property='og:image']").ok()?;
    doc.select(&sel)
        .filter_map(|m| m.value().attr("content"))
        .map(str::trim)
        .find(|c| c.starts_with("http"))
        .map(str::to_string)
}

fn slug_title(url: &str) -> String {
    let seg = url.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let seg = match seg.rfind("-mg") {
        Some(i) if seg[i + 3..].chars().all(|c| c.is_ascii_digit()) => &seg[..i],
        _ => seg,
    };
    seg.replace('-', " ")
}

pub fn decide_entry(known: &[String], hits: &[SourceHit]) -> MigrationDecision {
    let mut matched: Vec<&SourceHit> = Vec::new();
    let mut urls = HashSet::new();
    for h in hits {
        let url = h.url.trim_end_matches('/');
        let name = if h.title.trim().is_empty() { slug_title(url) } else { h.title.clone() };
        if url.starts_with("http") && titles_match_strict(known, &name) && urls.insert(url.to_string()) {
            matched.push(h);
        }
    }
    match matched.as_slice() {
        [] => MigrationDecision::KeepNoMatch,
        [one] => MigrationDecision::Migrate {
            url: one.url.trim_end_matches('/').to_string(),
            cover_url: one.cover_url.clone(),
            matched_title: one.title.clone(),
        },
        many => MigrationDecision::KeepAmbiguous(
            many.iter().map(|h| h.url.trim_end_matches('/').to_string()).collect(),
        ),
    }
}

pub async fn plan_migration<F>(entries: &[LibraryEntry], mut search: F) -> Vec<(String, MigrationDecision)>
where
    F: AsyncFnMut(&str) -> Option<Vec<SourceHit>>,
{
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        if !is_vyvy(e) {
            out.push((e.entry_key.clone(), MigrationDecision::Untouched));
            continue;
        }
        let known = known_titles(e);
        let mut hits: Vec<SourceHit> = Vec::new();
        let mut failed = false;
        let mut decision = MigrationDecision::KeepNoMatch;
        for q in search_queries(e) {
            match search(&q).await {
                None => failed = true,
                Some(found) => {
                    hits.extend(found);
                    decision = decide_entry(&known, &hits);
                    if !matches!(decision, MigrationDecision::KeepNoMatch) {
                        break;
                    }
                }
            }
        }
        if failed && decision == MigrationDecision::KeepNoMatch {
            decision = MigrationDecision::KeepSearchFailed;
        }
        out.push((e.entry_key.clone(), decision));
    }
    out
}

pub fn decide_cover(known: &[String], official: &[OfficialHit], source_cover: Option<&str>) -> CoverDecision {
    let mut ids: Vec<u64> = Vec::new();
    let mut chosen: Option<&OfficialHit> = None;
    for h in official {
        if h.titles.iter().any(|t| titles_match_strict(known, t)) && !ids.contains(&h.anilist_id) {
            ids.push(h.anilist_id);
            chosen = Some(h);
        }
    }
    if let (1, Some(h)) = (ids.len(), chosen)
        && h.cover_url.starts_with("http")
    {
        return CoverDecision::Official { cover_url: h.cover_url.clone(), anilist_id: h.anilist_id };
    }
    match source_cover.map(str::trim).filter(|c| c.starts_with("http")) {
        Some(c) => CoverDecision::Source(c.to_string()),
        None => CoverDecision::Keep,
    }
}

/// Aplica a decisão na entrada. Progresso de leitura, listas e status nunca mudam.
pub fn apply_entry(
    entry: &mut LibraryEntry,
    decision: &MigrationDecision,
    cover: &CoverDecision,
    clear_anilist: bool,
    now: &str,
) -> bool {
    if *decision == MigrationDecision::Untouched {
        return false;
    }
    let before = (entry.source_name.clone(), entry.source_url.clone(), entry.cover_url.clone(), entry.anilist_id);
    if let MigrationDecision::Migrate { url, .. } = decision {
        entry.source_name = Some("MangaGeko".to_string());
        entry.source_url = Some(url.clone());
    }
    match cover {
        CoverDecision::Official { cover_url, anilist_id } => {
            entry.cover_url = cover_url.clone();
            entry.anilist_id = Some(*anilist_id);
        }
        CoverDecision::Source(c) => {
            entry.cover_url = c.clone();
            if clear_anilist {
                entry.anilist_id = None;
            }
        }
        CoverDecision::Keep => {
            if clear_anilist {
                entry.anilist_id = None;
            }
        }
    }
    let after = (entry.source_name.clone(), entry.source_url.clone(), entry.cover_url.clone(), entry.anilist_id);
    let changed = before != after;
    if changed {
        entry.updated_at = now.to_string();
    }
    changed
}

// ---------- fase 2 (16/12): nomes alternativos para os que ficaram no vyvy ----------

/// Lista "A, B, C" → nomes; também pares vizinhos ("A, B") para nomes que têm vírgula.
/// Ignora marcadores vazios como "Updating".
pub fn split_name_list(list: &str) -> Vec<String> {
    let vazio = |s: &str| {
        let low = s.trim().to_lowercase();
        low.is_empty() || matches!(low.as_str(), "updating" | "n/a" | "na" | "none" | "unknown" | "tba" | "-")
    };
    let parts: Vec<String> = list.split([',', ';']).map(collapse_spaces).collect();
    let mut out: Vec<String> = Vec::new();
    let mut push = |n: String| {
        if !vazio(&n) && !out.contains(&n) {
            out.push(n);
        }
    };
    for p in &parts {
        push(p.clone());
    }
    for w in parts.windows(2) {
        if !vazio(&w[0]) && !vazio(&w[1]) {
            push(format!("{}, {}", w[0], w[1]));
        }
    }
    out
}

/// Etiquetas entre parênteses que não são nome de obra.
fn is_tag_word(s: &str) -> bool {
    matches!(
        s.trim().to_lowercase().as_str(),
        "official" | "manhwa" | "manhua" | "manga" | "webtoon" | "reuploaded" | "uncensored" | "censored"
            | "colored" | "english" | "raw" | "remake" | "novel"
    )
}

/// Nomes que um título carrega: ele sem parênteses e cada trecho entre parênteses.
pub fn names_in_title(title: &str) -> Vec<String> {
    let mut out = Vec::new();
    let outer = collapse_spaces(&strip_bracket_groups(title));
    if !outer.is_empty() {
        out.push(outer);
    }
    let mut depth = 0u32;
    let mut cur = String::new();
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => {
                if depth > 0 {
                    cur.push(c);
                } else {
                    cur.clear();
                }
                depth += 1;
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let n = collapse_spaces(&cur);
                    if !n.is_empty() && !is_tag_word(&n) && !out.contains(&n) {
                        out.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            _ if depth > 0 => cur.push(c),
            _ => {}
        }
    }
    out
}

/// Nomes alternativos da página da obra no mgeko (`h2.alternative-title`).
pub fn parse_mgeko_alt_names(html: &str) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse("h2.alternative-title") else {
        return Vec::new();
    };
    doc.select(&sel)
        .flat_map(|h| split_name_list(&h.text().collect::<Vec<_>>().join(" ")))
        .collect()
}

fn collect_alternate_names(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(map) => {
            let itens: Vec<&str> = match map.get("alternateName") {
                Some(serde_json::Value::String(s)) => vec![s.as_str()],
                Some(serde_json::Value::Array(arr)) => arr.iter().filter_map(|x| x.as_str()).collect(),
                _ => Vec::new(),
            };
            for item in itens {
                for n in split_name_list(item) {
                    if !out.contains(&n) {
                        out.push(n);
                    }
                }
            }
            for child in map.values() {
                collect_alternate_names(child, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for x in arr {
                collect_alternate_names(x, out);
            }
        }
        _ => {}
    }
}

/// Nomes alternativos da página do vyvy (`alternateName` do JSON-LD; texto ou lista).
pub fn parse_vyvy_alt_names(html: &str) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse(r#"script[type="application/ld+json"]"#) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for script in doc.select(&sel) {
        let text: String = script.text().collect();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            collect_alternate_names(&v, &mut out);
        }
    }
    out
}

/// Quantos nomes de `own` têm um igual (comparação estrita) em `other`.
pub fn count_name_matches(own: &[String], other: &[String]) -> usize {
    own.iter().filter(|n| titles_match_strict(other, n)).count()
}

/// Candidato do mgeko com os nomes que ele carrega (título, parênteses e página).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedCandidate {
    pub hit: SourceHit,
    pub names: Vec<String>,
}

/// Decide pelo cruzamento de nomes. Nomes próprios (lista + página do vyvy) valem mais que
/// os oficiais (AniList/MangaUpdates/MangaDex). Várias obras: fica a que bate mais nomes;
/// empate → fica no vyvy.
pub fn decide_by_names(own: &[String], official: &[String], candidates: &[NamedCandidate]) -> MigrationDecision {
    let mut seen = HashSet::new();
    let uniq: Vec<&NamedCandidate> = candidates
        .iter()
        .filter(|c| c.hit.url.starts_with("http") && seen.insert(c.hit.url.trim_end_matches('/').to_string()))
        .collect();
    for names in [own, official] {
        let scored: Vec<(usize, &NamedCandidate)> = uniq
            .iter()
            .map(|c| (count_name_matches(names, &c.names), *c))
            .filter(|(n, _)| *n > 0)
            .collect();
        let Some(best) = scored.iter().map(|(n, _)| *n).max() else {
            continue;
        };
        let top: Vec<&NamedCandidate> = scored.iter().filter(|(n, _)| *n == best).map(|(_, c)| *c).collect();
        return match top.as_slice() {
            [one] => MigrationDecision::Migrate {
                url: one.hit.url.trim_end_matches('/').to_string(),
                cover_url: one.hit.cover_url.clone(),
                matched_title: one.hit.title.clone(),
            },
            many => MigrationDecision::KeepAmbiguous(
                many.iter().map(|c| c.hit.url.trim_end_matches('/').to_string()).collect(),
            ),
        };
    }
    MigrationDecision::KeepNoMatch
}

/// Consultas para a busca do mgeko (que só acha pelo título principal): para cada nome em
/// letras latinas, ele inteiro, o maior trecho sem pontuação e as duas últimas palavras.
pub fn alt_search_queries(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |q: String| {
        if out.len() < 6
            && q.chars().filter(|c| c.is_alphanumeric()).count() >= 6
            && !out.iter().any(|x| x.eq_ignore_ascii_case(&q))
        {
            out.push(q);
        }
    };
    for name in names {
        let full = collapse_spaces(&strip_bracket_groups(name));
        let ascii = full.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let total = full.chars().filter(|c| c.is_alphabetic()).count();
        if ascii < 3 || ascii * 100 / total.max(1) < 70 {
            continue;
        }
        let words: Vec<&str> = full.split(' ').collect();
        push(full.clone());
        if let Some(seg) = longest_plain_segment(&full) {
            push(seg);
        }
        if words.len() >= 4 {
            push(words[words.len() - 2..].join(" "));
        }
    }
    out
}

const STOPWORDS: &[&str] = &["the", "of", "and", "a", "an", "to", "in", "is", "my", "i", "for", "with", "after", "from", "return"];

fn key_words(s: &str) -> HashSet<String> {
    // título inteiro (inclusive o que está entre parênteses), sem acento e pontuação
    let glued: String = s.chars().filter(|c| !matches!(c, '\'' | '’' | '‘' | '`' | '´')).collect();
    normalize_search_text(&glued)
        .split(' ')
        .filter(|w| w.chars().count() >= 4 && !STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

/// Dois nomes têm pelo menos 2 palavras-chave em comum (vale abrir a página para conferir).
pub fn shares_key_words(a: &str, b: &str) -> bool {
    key_words(a).intersection(&key_words(b)).count() >= 2
}

// ---------- rede (usada só pela migração real) ----------

pub fn http_client() -> Client {
    Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_default()
}

async fn fetch_text(client: &Client, url: &str, referer: &str) -> Option<String> {
    let resp = client
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header("Referer", referer)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.text().await.ok()
}

/// Uma busca no mgeko. `None` = não veio a página de busca (rede, bloqueio, desafio).
pub async fn search_mgeko(client: &Client, query: &str) -> Option<Vec<SourceHit>> {
    let enc: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = format!("{MGEKO_BASE}/search/?search={enc}");
    let html = fetch_text(client, &url, &format!("{MGEKO_BASE}/")).await?;
    html.contains("novel-list").then(|| parse_mgeko_search(&html))
}

/// Capa da página da obra no vyvy (og:image), só se for mesmo uma capa.
pub async fn fetch_vyvy_cover(client: &Client, source_url: &str) -> Option<String> {
    let url = absolute(VYVY_BASE, source_url);
    if !url.contains("/manga/") {
        return None;
    }
    let html = fetch_text(client, &url, &format!("{VYVY_BASE}/")).await?;
    extract_og_image(&html).filter(|c| c.to_ascii_lowercase().contains("cover"))
}

/// Nomes alternativos da página da obra no vyvy. `None` = a página não veio.
pub async fn fetch_vyvy_alt_names(client: &Client, source_url: &str) -> Option<Vec<String>> {
    let url = absolute(VYVY_BASE, source_url);
    if !url.contains("/manga/") {
        return None;
    }
    let html = fetch_text(client, &url, &format!("{VYVY_BASE}/")).await?;
    Some(parse_vyvy_alt_names(&html))
}

/// Nomes alternativos da página da obra no mgeko. `None` = a página não veio.
pub async fn fetch_mgeko_alt_names(client: &Client, url: &str) -> Option<Vec<String>> {
    let html = fetch_text(client, url, &format!("{MGEKO_BASE}/")).await?;
    Some(parse_mgeko_alt_names(&html))
}

fn plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    collapse_spaces(
        &out.replace("&amp;", "&").replace("&#039;", "'").replace("&#39;", "'").replace("&quot;", "\""),
    )
}

/// MangaUpdates: título + nomes associados da ÚNICA série cujo nome bate com `own`.
pub async fn mangaupdates_names(client: &Client, own: &[String], query: &str) -> Vec<String> {
    let Ok(resp) = client
        .post("https://api.mangaupdates.com/v1/series/search")
        .json(&serde_json::json!({ "search": query, "perpage": 10 }))
        .timeout(Duration::from_secs(20))
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(v) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let mut ids: Vec<u64> = Vec::new();
    for row in v.get("results").and_then(|r| r.as_array()).into_iter().flatten() {
        if row.pointer("/record/type").and_then(|x| x.as_str()).is_some_and(|k| k.eq_ignore_ascii_case("novel")) {
            continue;
        }
        let names: Vec<String> = [row.pointer("/record/title"), row.get("hit_title")]
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .map(plain_text)
            .collect();
        if count_name_matches(own, &names) > 0
            && let Some(id) = row.pointer("/record/series_id").and_then(|x| x.as_u64())
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    let [id] = ids.as_slice() else {
        return Vec::new();
    };
    tokio::time::sleep(Duration::from_millis(700)).await;
    let Ok(resp) = client
        .get(format!("https://api.mangaupdates.com/v1/series/{id}"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(d) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let mut out: Vec<String> = d.get("title").and_then(|x| x.as_str()).map(plain_text).into_iter().collect();
    for a in d.get("associated").and_then(|x| x.as_array()).into_iter().flatten() {
        if let Some(t) = a.get("title").and_then(|x| x.as_str()) {
            out.push(plain_text(t));
        }
    }
    out
}

/// MangaDex: títulos e títulos alternativos da ÚNICA obra cujo nome bate com `own`.
pub async fn mangadex_names(client: &Client, own: &[String], query: &str) -> Vec<String> {
    let enc: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let Ok(resp) = client
        .get(format!("https://api.mangadex.org/manga?limit=10&title={enc}"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(v) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let mut matched: Vec<(String, Vec<String>)> = Vec::new();
    for m in v.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
        let id = m.get("id").and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let mut names: Vec<String> = Vec::new();
        if let Some(obj) = m.pointer("/attributes/title").and_then(|x| x.as_object()) {
            names.extend(obj.values().filter_map(|x| x.as_str()).map(str::to_string));
        }
        for alt in m.pointer("/attributes/altTitles").and_then(|x| x.as_array()).into_iter().flatten() {
            if let Some(obj) = alt.as_object() {
                names.extend(obj.values().filter_map(|x| x.as_str()).map(str::to_string));
            }
        }
        if count_name_matches(own, &names) > 0 && !matched.iter().any(|(i, _)| *i == id) {
            matched.push((id, names));
        }
    }
    match matched.as_slice() {
        [(_, names)] => names.clone(),
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Default)]
pub struct OfficialLookup {
    /// A AniList respondeu (sem isso não se remove nenhum vínculo).
    pub ok: bool,
    /// A obra do id que a lista já tinha (para conferir se o título bate).
    pub by_id: Option<OfficialHit>,
    pub search: Vec<OfficialHit>,
}

impl OfficialLookup {
    pub fn all(&self) -> Vec<OfficialHit> {
        self.by_id.iter().cloned().chain(self.search.iter().cloned()).collect()
    }
}

const OFFICIAL_FIELDS: &str = "id title { romaji english native } synonyms coverImage { extraLarge large }";

/// Um pedido à AniList. Erro = (status e mensagem para o log, segundos que o servidor pediu).
async fn post_anilist(
    client: &Client,
    payload: &serde_json::Value,
) -> Result<serde_json::Value, (String, Option<u64>)> {
    let resp = client
        .post("https://graphql.anilist.co")
        .header("Accept", "application/json")
        .json(payload)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| (e.to_string(), None))?;
    let status = resp.status();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| (format!("HTTP {status}: {e}"), retry_after))?;
    if body.get("data").is_some_and(|d| !d.is_null()) {
        return Ok(body);
    }
    let msg = body.pointer("/errors/0/message").and_then(|m| m.as_str()).unwrap_or_default();
    Err((format!("HTTP {status}: {msg}"), retry_after))
}

fn official_from_node(node: &serde_json::Value) -> Option<OfficialHit> {
    let anilist_id = node.get("id")?.as_u64()?;
    let mut titles: Vec<String> = ["english", "romaji", "native"]
        .iter()
        .filter_map(|k| node.get("title")?.get(*k)?.as_str().map(str::to_string))
        .collect();
    if let Some(arr) = node.get("synonyms").and_then(|v| v.as_array()) {
        titles.extend(arr.iter().filter_map(|x| x.as_str().map(str::to_string)));
    }
    let cover_url = node
        .pointer("/coverImage/extraLarge")
        .and_then(|v| v.as_str())
        .or_else(|| node.pointer("/coverImage/large").and_then(|v| v.as_str()))
        .unwrap_or_default()
        .to_string();
    Some(OfficialHit { anilist_id, titles, cover_url })
}

/// AniList em lotes de 10 obras por pedido (~2,5 s entre pedidos). Por obra: busca pelo título
/// e, se a lista já tinha um id, a obra desse id. `items` = (chave, título, id atual).
pub async fn fetch_official(
    client: &Client,
    items: &[(String, String, Option<u64>)],
) -> HashMap<String, OfficialLookup> {
    let mut out = HashMap::new();
    for (n, chunk) in items.chunks(10).enumerate() {
        if n > 0 {
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
        let mut defs = Vec::new();
        let mut sels = Vec::new();
        let mut vars = serde_json::Map::new();
        for (slot, (_, title, id)) in chunk.iter().enumerate() {
            let q = strip_bracket_groups(title).trim().to_string();
            if q.len() >= 2 {
                defs.push(format!("$q{slot}: String"));
                vars.insert(format!("q{slot}"), serde_json::json!(q));
                sels.push(format!(
                    "p{slot}: Page(perPage: 5) {{ media(search: $q{slot}, type: MANGA, format_not: NOVEL) {{ {OFFICIAL_FIELDS} }} }}"
                ));
            }
            if let Some(id) = id {
                defs.push(format!("$i{slot}: Int"));
                vars.insert(format!("i{slot}"), serde_json::json!(id));
                sels.push(format!(
                    "m{slot}: Page(perPage: 1) {{ media(id: $i{slot}, type: MANGA) {{ {OFFICIAL_FIELDS} }} }}"
                ));
            }
        }
        if sels.is_empty() {
            continue;
        }
        let payload = serde_json::json!({
            "query": format!("query ({}) {{ {} }}", defs.join(", "), sels.join(" ")),
            "variables": vars,
        });
        let mut resp = None;
        let mut wait = 0u64;
        for attempt in 1..=6u64 {
            if wait > 0 {
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
            match post_anilist(client, &payload).await {
                Ok(v) => {
                    resp = Some(v);
                    break;
                }
                Err((err, retry_after)) => {
                    wait = retry_after.map_or(10 * attempt, |s| s + 2).min(90);
                    eprintln!("AniList falhou no lote {} ({err}); nova tentativa em {wait} s", n + 1);
                }
            }
        }
        let data = resp.as_ref().and_then(|v| v.get("data")).and_then(|d| d.as_object());
        let nodes = |key: String| -> Vec<OfficialHit> {
            data.and_then(|d| d.get(&key))
                .and_then(|p| p.get("media"))
                .and_then(|m| m.as_array())
                .map(|arr| arr.iter().filter_map(official_from_node).collect())
                .unwrap_or_default()
        };
        for (slot, (key, _, id)) in chunk.iter().enumerate() {
            let look = OfficialLookup {
                ok: data.is_some(),
                by_id: id.and_then(|_| nodes(format!("m{slot}")).into_iter().next()),
                search: nodes(format!("p{slot}")),
            };
            out.insert(key.clone(), look);
        }
        if n % 10 == 9 {
            eprintln!("... AniList: {} de {} obras", (n + 1) * 10, items.len());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, source: &str, url: &str) -> LibraryEntry {
        LibraryEntry {
            entry_key: format!("manga:{}", title.to_lowercase()),
            media_kind: "manga".into(),
            title: title.into(),
            title_alt: None,
            aliases: vec![],
            cover_url: "https://cdn.mangaupdates.com/image/errada.jpg".into(),
            year: None,
            score: None,
            genres: vec![],
            author: None,
            anilist_id: None,
            mal_id: None,
            imdb_id: None,
            source_name: Some(source.into()),
            source_url: Some(url.into()),
            is_favorite: false,
            watch_status: "watching".into(),
            list_ids: vec!["mihon_english".into()],
            user_rating: None,
            notes: None,
            completed_units: vec!["1".into(), "2".into()],
            total_units: Some(50),
            last_unit_number: Some(2.0),
            last_unit_label: Some("Chapter 2".into()),
            updated_at: "2026-12-07T00:00:00Z".into(),
        }
    }

    fn hit(title: &str, slug: &str) -> SourceHit {
        SourceHit {
            title: title.into(),
            url: format!("{MGEKO_BASE}/manga/{slug}/"),
            cover_url: format!("{MGEKO_BASE}/media/manga_covers/{slug}.png"),
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn title_match_accepts_alias_and_punctuation() {
        let known = s(&["The Extra's Academy Survival Guide", "Gukjeui Saengjon Gaideu"]);
        assert!(titles_match_strict(&known, "The Extras Academy Survival Guide"));
        assert!(titles_match_strict(&known, "the extra’s academy survival guide (Official)"));
        assert!(titles_match_strict(&known, "Extra's Academy Survival Guide"));
        assert!(titles_match_strict(&known, "Gukjeui Saengjon Gaideu"));
        assert!(titles_match_strict(&s(&["Re:Zero"]), "ReZero"));
        assert!(titles_match_strict(&s(&["Hero X Demon Queen"]), "Hero x Demon Queen"));
        assert!(titles_match_strict(&s(&["Kaguya-sama: Love Is War"]), "Kaguya sama Love is War"));
        assert!(titles_match_strict(&s(&["Pokémon Adventures"]), "Pokemon Adventures"));
    }

    #[test]
    fn title_match_rejects_sequel_and_spinoff() {
        let known = s(&["Solo Leveling"]);
        assert!(!titles_match_strict(&known, "Solo Leveling: Ragnarok"));
        assert!(!titles_match_strict(&known, "Solo Leveling Side Story"));
        assert!(!titles_match_strict(&s(&["Tower of God"]), "Tower of God Season 2"));
        assert!(!titles_match_strict(&s(&["Omniscient Reader"]), "Omniscient Reader's Viewpoint"));
        assert!(!titles_match_strict(&known, ""));
        assert!(!titles_match_strict(&s(&[""]), "Solo Leveling"));
        assert!(!titles_match_strict(&s(&["X"]), "X"));
    }

    #[test]
    fn search_queries_use_latin_titles_first_and_at_most_two() {
        let mut e = entry("Damn Reincarnation", "VyvyManga", "/manga/x");
        e.aliases = s(&["망할 환생", "Mangal Hwansaeng", "Third Alias"]);
        assert_eq!(search_queries(&e), s(&["Damn Reincarnation", "Mangal Hwansaeng"]));
        let mut e2 = entry("I'm the Great Immortal (Official)", "VyvyManga", "/manga/y");
        e2.title_alt = Some("I'm the Great Immortal".into());
        assert_eq!(search_queries(&e2), s(&["I'm the Great Immortal", "m the Great Immortal"]));
        // a busca do site é por trecho exato: título como está e o maior trecho sem pontuação
        let e3 = entry("After Signing In For 30 Days, I Can Annihilate Stars", "VyvyManga", "/manga/z");
        assert_eq!(
            search_queries(&e3),
            s(&["After Signing In For 30 Days, I Can Annihilate Stars", "After Signing In For 30 Days"])
        );
        let e4 = entry("Apocalypse 100% Drop Rate", "VyvyManga", "/manga/w");
        assert_eq!(search_queries(&e4), s(&["Apocalypse 100% Drop Rate", "Apocalypse 100"]));
    }

    #[test]
    fn parses_mgeko_search_items_with_lazy_cover() {
        let html = r#"<ul class="novel-list"><li class="novel-item"><a href="/manga/damn-reincarnation/" title="Damn Reincarnation"><img class="lazy" src="/static/img/loading.gif" data-src='/media/manga_covers/damn-reincarnation.png' alt="Damn Reincarnation" /></a></li><li class="novel-item"><a href="/manga/no-title-mg1/"><h4>No Title</h4></a></li></ul>"#;
        let hits = parse_mgeko_search(html);
        assert_eq!(hits.len(), 2);
        assert_eq!(
            hits[0],
            SourceHit {
                title: "Damn Reincarnation".into(),
                url: "https://www.mgeko.cc/manga/damn-reincarnation".into(),
                cover_url: "https://www.mgeko.cc/media/manga_covers/damn-reincarnation.png".into(),
            }
        );
        assert_eq!(hits[1].title, "No Title");
        assert_eq!(hits[1].cover_url, "");
    }

    #[test]
    fn reads_cover_from_og_image() {
        let html = r#"<html><head><meta property="og:image" content="https://pvzcdelcc.xyz/web/cover/81382/thumbnail.png"/></head></html>"#;
        assert_eq!(
            extract_og_image(html).as_deref(),
            Some("https://pvzcdelcc.xyz/web/cover/81382/thumbnail.png")
        );
        assert_eq!(extract_og_image("<html></html>"), None);
    }

    #[tokio::test]
    async fn plan_migration_keeps_adult_and_unmatched() {
        let entries = vec![
            entry("Damn Reincarnation", "VyvyManga", "/manga/damn-reincarnation"),
            entry("Solo Leveling", "VyvyManga", "/manga/solo-leveling"),
            entry("Wind Breaker", "VyvyManga", "/manga/wind-breaker"),
            entry("Outra Obra", "Outra Fonte", "/manhwa/outra-obra/"),
            entry("Xuantian Supreme", "MangaGeko", "/manga/xuantian-supreme/"),
            entry("Offline Title", "VyvyManga", "/manga/offline-title"),
        ];
        let fake: HashMap<&str, Option<Vec<SourceHit>>> = HashMap::from([
            (
                "Damn Reincarnation",
                Some(vec![
                    hit("Damn Reincarnation Side Story", "damn-side"),
                    hit("Damn Reincarnation", "damn-reincarnation"),
                ]),
            ),
            ("Solo Leveling", Some(vec![hit("Solo Leveling: Ragnarok", "solo-leveling-ragnarok")])),
            (
                "Wind Breaker",
                Some(vec![hit("Wind Breaker", "wind-breaker"), hit("Wind Breaker", "wind-breaker-mg1")]),
            ),
            ("Offline Title", None),
        ]);
        let mut asked: Vec<String> = Vec::new();
        let plan: HashMap<String, MigrationDecision> = plan_migration(&entries, async |q: &str| {
            asked.push(q.to_string());
            fake.get(q).cloned().unwrap_or(Some(Vec::new()))
        })
        .await
        .into_iter()
        .collect();

        assert_eq!(plan.len(), 6);
        assert_eq!(
            plan["manga:damn reincarnation"],
            MigrationDecision::Migrate {
                url: "https://www.mgeko.cc/manga/damn-reincarnation".into(),
                cover_url: "https://www.mgeko.cc/media/manga_covers/damn-reincarnation.png".into(),
                matched_title: "Damn Reincarnation".into(),
            }
        );
        assert_eq!(plan["manga:solo leveling"], MigrationDecision::KeepNoMatch);
        assert!(matches!(&plan["manga:wind breaker"], MigrationDecision::KeepAmbiguous(u) if u.len() == 2));
        assert_eq!(plan["manga:outra obra"], MigrationDecision::Untouched);
        assert_eq!(plan["manga:xuantian supreme"], MigrationDecision::Untouched);
        assert_eq!(plan["manga:offline title"], MigrationDecision::KeepSearchFailed);
        assert!(!asked.iter().any(|q| q == "Outra Obra" || q == "Xuantian Supreme"));
    }

    #[test]
    fn cover_uses_official_only_on_identical_title() {
        let known = s(&["Solo Leveling"]);
        let ragnarok = OfficialHit {
            anilist_id: 1,
            titles: s(&["Solo Leveling: Ragnarok"]),
            cover_url: "https://s4.anilist.co/ragnarok.jpg".into(),
        };
        let solo = OfficialHit {
            anilist_id: 2,
            titles: s(&["Na Honjaman Level Up", "Solo Leveling"]),
            cover_url: "https://s4.anilist.co/solo.jpg".into(),
        };
        let official = CoverDecision::Official { cover_url: "https://s4.anilist.co/solo.jpg".into(), anilist_id: 2 };
        assert_eq!(decide_cover(&known, &[ragnarok.clone(), solo.clone()], Some("https://www.mgeko.cc/c.png")), official);
        assert_eq!(decide_cover(&known, &[solo.clone(), solo.clone()], None), official);
        assert_eq!(
            decide_cover(&known, &[ragnarok], Some("https://www.mgeko.cc/c.png")),
            CoverDecision::Source("https://www.mgeko.cc/c.png".into())
        );
        let twins = [
            OfficialHit { anilist_id: 7, titles: s(&["Wind Breaker"]), cover_url: "https://s4.anilist.co/a.jpg".into() },
            OfficialHit { anilist_id: 8, titles: s(&["WIND BREAKER"]), cover_url: "https://s4.anilist.co/b.jpg".into() },
        ];
        assert_eq!(
            decide_cover(&s(&["Wind Breaker"]), &twins, Some("https://mangavyvy.net/c.png")),
            CoverDecision::Source("https://mangavyvy.net/c.png".into())
        );
        assert_eq!(decide_cover(&known, &[], None), CoverDecision::Keep);
        assert_eq!(decide_cover(&known, &[], Some("")), CoverDecision::Keep);
    }

    #[test]
    fn apply_switches_source_and_keeps_reading_progress() {
        let mut e = entry("Damn Reincarnation", "VyvyManga", "/manga/damn-reincarnation");
        e.anilist_id = Some(999);
        let decision = MigrationDecision::Migrate {
            url: "https://www.mgeko.cc/manga/damn-reincarnation".into(),
            cover_url: "https://www.mgeko.cc/media/manga_covers/damn-reincarnation.png".into(),
            matched_title: "Damn Reincarnation".into(),
        };
        let cover = CoverDecision::Official { cover_url: "https://s4.anilist.co/x.jpg".into(), anilist_id: 123 };
        assert!(apply_entry(&mut e, &decision, &cover, true, "2026-12-13T00:00:00Z"));
        assert_eq!(e.source_name.as_deref(), Some("MangaGeko"));
        assert_eq!(e.source_url.as_deref(), Some("https://www.mgeko.cc/manga/damn-reincarnation"));
        assert_eq!(e.cover_url, "https://s4.anilist.co/x.jpg");
        assert_eq!(e.anilist_id, Some(123));
        assert_eq!(e.completed_units, s(&["1", "2"]));
        assert_eq!(e.watch_status, "watching");
        assert_eq!(e.list_ids, s(&["mihon_english"]));
        assert_eq!(e.last_unit_number, Some(2.0));
        assert_eq!(e.updated_at, "2026-12-13T00:00:00Z");
    }

    #[test]
    fn apply_keeps_vyvy_and_drops_unverified_anilist_id() {
        let mut kept = entry("Solo Leveling", "VyvyManga", "/manga/solo-leveling");
        kept.anilist_id = Some(55);
        let cover = CoverDecision::Source("https://pvzcdelcc.xyz/web/cover/1/thumbnail.png".into());
        assert!(apply_entry(&mut kept, &MigrationDecision::KeepNoMatch, &cover, true, "agora"));
        assert_eq!(kept.source_name.as_deref(), Some("VyvyManga"));
        assert_eq!(kept.source_url.as_deref(), Some("/manga/solo-leveling"));
        assert_eq!(kept.cover_url, "https://pvzcdelcc.xyz/web/cover/1/thumbnail.png");
        assert_eq!(kept.anilist_id, None);

        let mut adult = entry("Outra Obra", "Outra Fonte", "/manhwa/outra-obra/");
        let before = format!("{adult:?}");
        assert!(!apply_entry(&mut adult, &MigrationDecision::Untouched, &cover, true, "agora"));
        assert_eq!(format!("{adult:?}"), before);

        let mut same = entry("Same", "VyvyManga", "/manga/same");
        assert!(!apply_entry(&mut same, &MigrationDecision::KeepNoMatch, &CoverDecision::Keep, false, "agora"));
        assert_eq!(same.updated_at, "2026-12-07T00:00:00Z");
    }

    #[test]
    fn names_in_title_include_the_part_in_parentheses() {
        assert_eq!(
            names_in_title("Fighting Again For A Lifetime (Return of the Youngest Grandmaster)"),
            s(&["Fighting Again For A Lifetime", "Return of the Youngest Grandmaster"])
        );
        assert_eq!(names_in_title("Damn Reincarnation"), s(&["Damn Reincarnation"]));
    }

    #[test]
    fn name_list_splits_on_commas_keeps_names_with_commas_and_drops_placeholders() {
        let names = split_name_list(
            "Bireomeogeul Hwansaeng, Updating, After Signing In For 30 Days, I Can Annihilate Stars, 빌어먹을 환생",
        );
        assert!(names.contains(&"Bireomeogeul Hwansaeng".to_string()), "{names:?}");
        assert!(names.contains(&"After Signing In For 30 Days, I Can Annihilate Stars".to_string()), "{names:?}");
        assert!(names.contains(&"빌어먹을 환생".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.eq_ignore_ascii_case("updating")), "{names:?}");
    }

    #[test]
    fn reads_alt_names_from_mgeko_and_vyvy_pages() {
        let mgeko = r#"<h1 itemprop="name" class="novel-title text2row"> Damn Reincarnation </h1> <h2 class="alternative-title text1row"> Bireomeogeul Hwansaeng, My Blasted Reincarnated Life, Updating, 빌어먹을 환생 </h2>"#;
        let names = parse_mgeko_alt_names(mgeko);
        assert!(names.contains(&"My Blasted Reincarnated Life".to_string()), "{names:?}");
        assert!(names.contains(&"빌어먹을 환생".to_string()), "{names:?}");
        let vyvy = r#"<script type="application/ld+json">{"@type":"Book","name":"Ice Flower Knight","alternateName":"Knight of the Frozen Flower"}</script><script type="application/ld+json">{"@type":"BreadcrumbList"}</script>"#;
        assert_eq!(parse_vyvy_alt_names(vyvy), s(&["Knight of the Frozen Flower"]));
        let lista = r#"<script type="application/ld+json">{"alternateName":["윈드브레이커","Windbreaker"]}</script>"#;
        assert_eq!(parse_vyvy_alt_names(lista), s(&["윈드브레이커", "Windbreaker"]));
    }

    #[test]
    fn decide_by_names_uses_own_names_first_then_official_and_breaks_ties() {
        let cand = |title: &str, slug: &str, extra: &[&str]| {
            let mut names = names_in_title(title);
            names.extend(s(extra));
            NamedCandidate { hit: hit(title, slug), names }
        };
        let d = decide_by_names(
            &s(&["Return of the Youngest Grandmaster"]),
            &[],
            &[
                cand("Fighting Again For A Lifetime (Return of the Youngest Grandmaster)", "fighting-again", &[]),
                cand("Return of the Youngest Grandmaster's Sword", "other", &[]),
            ],
        );
        assert!(matches!(&d, MigrationDecision::Migrate { url, .. } if url.ends_with("/fighting-again")), "{d:?}");

        let d = decide_by_names(
            &s(&["Ice Flower Knight", "Knight of the Frozen Flower"]),
            &[],
            &[cand("Knight of the Frozen Flower", "frozen", &[])],
        );
        assert!(matches!(d, MigrationDecision::Migrate { .. }), "{d:?}");

        let d = decide_by_names(
            &s(&["Kami no Techigai de Shindara"]),
            &s(&["Reborn as a Cheat Due to God's Mistake"]),
            &[cand("Reborn as a Cheat Due to God's Mistake", "reborn", &[])],
        );
        assert!(matches!(d, MigrationDecision::Migrate { .. }), "{d:?}");

        let d = decide_by_names(
            &s(&["Wind Breaker", "윈드브레이커"]),
            &[],
            &[
                cand("Wind Breaker", "wind-breaker-jp", &["ウィンドブレイカー"]),
                cand("Wind Breaker", "wind-breaker-kr", &["윈드브레이커"]),
            ],
        );
        assert!(matches!(&d, MigrationDecision::Migrate { url, .. } if url.ends_with("/wind-breaker-kr")), "{d:?}");

        let d = decide_by_names(
            &s(&["God of Martial Arts"]),
            &[],
            &[cand("God of Martial Arts", "a", &[]), cand("God of Martial Arts", "b", &[])],
        );
        assert!(matches!(d, MigrationDecision::KeepAmbiguous(_)), "{d:?}");

        let d = decide_by_names(
            &s(&["Solo Leveling"]),
            &[],
            &[cand("Solo Leveling: Ragnarok", "rag", &["Na Honjaman Level Up: Ragnarok"])],
        );
        assert_eq!(d, MigrationDecision::KeepNoMatch);
    }

    #[test]
    fn alt_queries_cover_full_name_segment_and_tail() {
        let q = alt_search_queries(&s(&[
            "Return of the Youngest Grandmaster",
            "神の手違いで死んだら",
            "After Signing In For 30 Days, I Can Annihilate Stars",
        ]));
        assert!(q.contains(&"Return of the Youngest Grandmaster".to_string()), "{q:?}");
        assert!(q.contains(&"Youngest Grandmaster".to_string()), "{q:?}");
        assert!(q.contains(&"After Signing In For 30 Days".to_string()), "{q:?}");
        assert!(!q.iter().any(|x| x.contains('神')), "{q:?}");
        assert!(q.len() <= 6, "{q:?}");
        assert!(shares_key_words("Fighting Again For A Lifetime (Return of the Youngest Grandmaster)", "Return of the Youngest Grandmaster"));
        assert!(!shares_key_words("The Return of the Hero", "Return of the Youngest Grandmaster"));
    }

    /// Migração real da lista (app fechado). Variáveis:
    /// - `YOZORA_MIGRATE_LIBRARY=<user_library.json.gz>` (obrigatória)
    /// - `YOZORA_MIGRATE_DRY=1` só simula: não grava lista nem backup
    /// - `YOZORA_MIGRATE_LIMIT=<n>` só as n primeiras obras do vyvy
    /// - `YOZORA_MIGRATE_REPORT_DIR` pasta do relatório (padrão: a da lista)
    #[tokio::test]
    #[ignore = "migração real da lista do usuário (rede + grava arquivo)"]
    async fn migrate_live_library_to_mgeko() {
        use crate::user_library::{decode_library_bytes, encode_library_bytes_gz};
        use std::fmt::Write as _;
        use std::path::PathBuf;
        use std::time::Instant;

        let Ok(path) = std::env::var("YOZORA_MIGRATE_LIBRARY") else {
            eprintln!("defina YOZORA_MIGRATE_LIBRARY");
            return;
        };
        let path = PathBuf::from(path);
        let dry = std::env::var("YOZORA_MIGRATE_DRY").is_ok();
        let limit: usize = std::env::var("YOZORA_MIGRATE_LIMIT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(usize::MAX);
        let report_dir = std::env::var("YOZORA_MIGRATE_REPORT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| path.parent().map(PathBuf::from).unwrap_or_default());

        let raw = std::fs::read(&path).expect("ler a lista");
        let mut data = decode_library_bytes(&raw).expect("lista ilegível: nada foi gravado");
        let total_before = data.entries.len();
        assert!(total_before > 0, "lista vazia: nada a fazer");
        let outside_before: Vec<(String, String)> = data
            .entries
            .values()
            .filter(|e| !is_vyvy(e))
            .map(|e| (e.entry_key.clone(), format!("{e:?}")))
            .collect();

        let local_now = chrono::Local::now();
        let stamp = local_now.format("%Y-%m-%d_%H%M%S").to_string();
        let day = local_now.format("%Y-%m-%d").to_string();
        let backup = PathBuf::from(format!("{}.bak-{stamp}", path.display()));
        if !dry {
            std::fs::write(&backup, &raw).expect("gravar backup");
            assert_eq!(std::fs::read(&backup).expect("ler backup"), raw, "backup diferente do original");
            eprintln!("backup: {}", backup.display());
        }

        let mut entries: Vec<LibraryEntry> = data.entries.values().cloned().collect();
        entries.sort_by(|a, b| a.entry_key.cmp(&b.entry_key));
        let mut vyvy_seen = 0usize;
        entries.retain(|e| {
            if is_vyvy(e) {
                vyvy_seen += 1;
                vyvy_seen <= limit
            } else {
                true
            }
        });

        let client = http_client();
        let started = Instant::now();

        // 1) mgeko: uma busca por vez, ≥ 700 ms entre buscas, cache por título.
        let mut cache: HashMap<String, Option<Vec<SourceHit>>> = HashMap::new();
        let mut last: Option<Instant> = None;
        let mut fails_in_row = 0u32;
        let mut broken = false;
        let mut searches = 0usize;
        let plan = plan_migration(&entries, async |q: &str| {
            let key = q.to_lowercase();
            if let Some(found) = cache.get(&key) {
                return found.clone();
            }
            if broken {
                return None;
            }
            if let Some(t) = last {
                tokio::time::sleep(Duration::from_millis(MGEKO_GAP_MS).saturating_sub(t.elapsed())).await;
            }
            last = Some(Instant::now());
            searches += 1;
            if searches.is_multiple_of(50) {
                eprintln!("... {searches} buscas no mgeko ({} s)", started.elapsed().as_secs());
            }
            let mut res = search_mgeko(&client, q).await;
            if res.is_none() {
                fails_in_row += 1;
                if fails_in_row >= 5 {
                    eprintln!("mgeko falhou 5 vezes seguidas: pausa de 60 s");
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    last = Some(Instant::now());
                    res = search_mgeko(&client, q).await;
                    if res.is_none() {
                        broken = true;
                        eprintln!("mgeko parou de responder: o resto fica no vyvy");
                    }
                }
            }
            if res.is_some() {
                fails_in_row = 0;
                cache.insert(key, res.clone());
            }
            res
        })
        .await;
        let decisions: HashMap<String, MigrationDecision> = plan.into_iter().collect();
        eprintln!("mgeko: {searches} buscas em {} s", started.elapsed().as_secs());

        // 2) Capa oficial (AniList), conferida pelo título, para todas as obras do vyvy.
        let targets: Vec<&LibraryEntry> = entries
            .iter()
            .filter(|e| decisions[&e.entry_key] != MigrationDecision::Untouched)
            .collect();
        let items: Vec<(String, String, Option<u64>)> = targets
            .iter()
            .map(|e| (e.entry_key.clone(), e.title.clone(), e.anilist_id))
            .collect();
        let lookups = fetch_official(&client, &items).await;
        let anilist_ok = lookups.values().filter(|l| l.ok).count();
        eprintln!("AniList respondeu para {anilist_ok} de {} obras", items.len());

        // 3) Capa da própria página do vyvy para as que ficam lá.
        let mut vyvy_covers: HashMap<String, Option<String>> = HashMap::new();
        let mut last_vyvy: Option<Instant> = None;
        for e in &targets {
            if matches!(decisions[&e.entry_key], MigrationDecision::Migrate { .. }) {
                continue;
            }
            let Some(src) = e.source_url.as_deref() else {
                continue;
            };
            if let Some(t) = last_vyvy {
                tokio::time::sleep(Duration::from_millis(MGEKO_GAP_MS).saturating_sub(t.elapsed())).await;
            }
            last_vyvy = Some(Instant::now());
            vyvy_covers.insert(e.entry_key.clone(), fetch_vyvy_cover(&client, src).await);
        }

        // 4) Aplica (progresso, listas e status nunca mudam).
        let now = chrono::Utc::now().to_rfc3339();
        let host = |u: &str| u.split('/').nth(2).unwrap_or("sem capa").to_string();
        let (mut migrated, mut kept_none, mut kept_amb, mut kept_fail) = (vec![], vec![], vec![], vec![]);
        let (mut cov_official, mut cov_source, mut cleared, mut cover_lines) = (0usize, 0usize, vec![], vec![]);
        for e in &targets {
            let decision = &decisions[&e.entry_key];
            let known = known_titles(e);
            let look = lookups.get(&e.entry_key);
            let official = look.map(OfficialLookup::all).unwrap_or_default();
            let source_cover = match decision {
                MigrationDecision::Migrate { cover_url, .. } => Some(cover_url.clone()),
                _ => vyvy_covers.get(&e.entry_key).cloned().flatten(),
            };
            let cover = decide_cover(&known, &official, source_cover.as_deref());
            let clear = e.anilist_id.is_some()
                && look.is_some_and(|l| {
                    l.ok
                        && !l
                            .by_id
                            .as_ref()
                            .is_some_and(|h| h.titles.iter().any(|t| titles_match_strict(&known, t)))
                });
            let entry = data.entries.get_mut(&e.entry_key).expect("entrada existe");
            let (old_cover, old_id) = (entry.cover_url.clone(), entry.anilist_id);
            apply_entry(entry, decision, &cover, clear, &now);
            if entry.cover_url != old_cover {
                if matches!(cover, CoverDecision::Official { .. }) {
                    cov_official += 1;
                } else {
                    cov_source += 1;
                }
                cover_lines.push(format!("- **{}**: {} → {}", e.title, host(&old_cover), host(&entry.cover_url)));
            }
            if let Some(id) = old_id
                && entry.anilist_id.is_none()
            {
                cleared.push(format!("- **{}** (AniList {id})", e.title));
            }
            let cover_kind = match &cover {
                CoverDecision::Official { .. } => "oficial",
                CoverDecision::Source(_) => "da fonte",
                CoverDecision::Keep => "mantida",
            };
            match decision {
                MigrationDecision::Migrate { url, matched_title, .. } => {
                    migrated.push(format!("- **{}** → [{matched_title}]({url}) · capa {cover_kind}", e.title))
                }
                MigrationDecision::KeepNoMatch => kept_none.push(format!("- **{}** · capa {cover_kind}", e.title)),
                MigrationDecision::KeepAmbiguous(urls) => {
                    kept_amb.push(format!("- **{}** · {} · capa {cover_kind}", e.title, urls.join(" | ")))
                }
                MigrationDecision::KeepSearchFailed => kept_fail.push(format!("- **{}** · capa {cover_kind}", e.title)),
                MigrationDecision::Untouched => {}
            }
        }

        // 5) Confere: nada fora do vyvy mudou e nenhuma obra sumiu.
        assert_eq!(data.entries.len(), total_before);
        for (key, dbg) in &outside_before {
            assert_eq!(&format!("{:?}", data.entries[key]), dbg, "entrada fora do vyvy mudou: {key}");
        }

        // 6) Grava com troca atômica e relê — só se o app estiver fechado e a lista não tiver
        //    mudado durante a migração (senão um lado apagaria o outro).
        if !dry {
            let tasks = std::process::Command::new("tasklist")
                .args(["/FO", "CSV", "/NH"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
                .unwrap_or_default();
            assert!(
                !tasks.contains("yozora anime.exe") && !tasks.contains("darkmahou-studio.exe"),
                "o app está aberto: feche e rode de novo (nada foi gravado; backup em {})",
                backup.display()
            );
            assert_eq!(
                std::fs::read(&path).expect("reler a lista"),
                raw,
                "a lista mudou durante a migração: nada foi gravado"
            );
            data.updated_at = now.clone();
            let bytes = encode_library_bytes_gz(&data).expect("codificar lista");
            let tmp = PathBuf::from(format!("{}.tmp", path.display()));
            std::fs::write(&tmp, &bytes).expect("gravar temporário");
            std::fs::rename(&tmp, &path).expect("trocar arquivo");
            let back = decode_library_bytes(&std::fs::read(&path).expect("reler")).expect("lista gravada ilegível");
            assert_eq!(back.entries.len(), total_before);
        }

        // 7) Relatório.
        let mut md = String::new();
        let sim = if dry { " — SIMULAÇÃO (nada foi gravado)" } else { "" };
        let _ = writeln!(md, "# Migração da lista: vyvy → mgeko ({day}){sim}\n");
        let _ = writeln!(md, "Lista: `{}`  ", path.display());
        if !dry {
            let _ = writeln!(md, "Backup: `{}`  ", backup.display());
        }
        let _ = writeln!(md, "\n| | Obras |\n|---|---|");
        let _ = writeln!(md, "| Passaram para o mgeko | {} |", migrated.len());
        let _ = writeln!(md, "| Ficaram no vyvy: sem título idêntico no mgeko | {} |", kept_none.len());
        let _ = writeln!(md, "| Ficaram no vyvy: mais de uma obra com o mesmo título | {} |", kept_amb.len());
        let _ = writeln!(md, "| Ficaram no vyvy: o mgeko não respondeu | {} |", kept_fail.len());
        let _ = writeln!(md, "| Outras fontes (adultas, já no mgeko): intocadas | {} |", outside_before.len());
        let _ = writeln!(md, "| Capas trocadas pela oficial (título idêntico) | {cov_official} |");
        let _ = writeln!(md, "| Capas trocadas pela da própria fonte | {cov_source} |");
        let _ = writeln!(md, "| Vínculos AniList removidos (o título não batia) | {} |", cleared.len());
        for (title, lines) in [
            ("Passaram para o mgeko", &migrated),
            ("Ficaram no vyvy: sem título idêntico no mgeko", &kept_none),
            ("Ficaram no vyvy: mais de uma obra com o mesmo título", &kept_amb),
            ("Ficaram no vyvy: o mgeko não respondeu (dá para rodar de novo)", &kept_fail),
            ("Capas trocadas", &cover_lines),
            ("Vínculos AniList removidos", &cleared),
        ] {
            if !lines.is_empty() {
                let _ = writeln!(md, "\n## {title}\n\n{}", lines.join("\n"));
            }
        }
        if !dry {
            let _ = writeln!(
                md,
                "\n## Para desfazer\n\nFeche o app e copie `{}` por cima de `{}`.",
                backup.display(),
                path.display()
            );
        }
        std::fs::create_dir_all(&report_dir).expect("pasta do relatório");
        let report = report_dir.join(format!("migracao_mgeko_{day}{}.md", if dry { "_simulacao" } else { "" }));
        std::fs::write(&report, md).expect("gravar relatório");
        eprintln!(
            "RESUMO migrados={} sem_titulo={} ambiguos={} sem_resposta={} capas_oficiais={cov_official} capas_fonte={cov_source} anilist_removidos={} tempo={}s relatorio={}",
            migrated.len(),
            kept_none.len(),
            kept_amb.len(),
            kept_fail.len(),
            cleared.len(),
            started.elapsed().as_secs(),
            report.display()
        );
    }

    /// Ritmo por site: espera o intervalo mínimo desde o último pedido àquele site.
    #[derive(Default)]
    struct Ritmo(HashMap<&'static str, std::time::Instant>);

    impl Ritmo {
        async fn esperar(&mut self, site: &'static str, ms: u64) {
            if let Some(t) = self.0.get(site) {
                tokio::time::sleep(Duration::from_millis(ms).saturating_sub(t.elapsed())).await;
            }
            self.0.insert(site, std::time::Instant::now());
        }
    }

    fn app_aberto() -> bool {
        let tasks = std::process::Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase())
            .unwrap_or_default();
        tasks.contains("yozora anime.exe") || tasks.contains("darkmahou-studio.exe")
    }

    /// Grava a lista com troca atômica — só com o app fechado e a lista igual à lida no início.
    fn gravar_lista(
        path: &std::path::Path,
        original: &[u8],
        data: &mut crate::user_library::UserLibraryData,
        now: &str,
        total_before: usize,
        backup: &std::path::Path,
    ) {
        use crate::user_library::{decode_library_bytes, encode_library_bytes_gz};
        assert!(!app_aberto(), "o app está aberto: feche e rode de novo (nada foi gravado; backup em {})", backup.display());
        assert_eq!(std::fs::read(path).expect("reler a lista"), original, "a lista mudou durante a migração: nada foi gravado");
        data.updated_at = now.to_string();
        let bytes = encode_library_bytes_gz(data).expect("codificar lista");
        let tmp = std::path::PathBuf::from(format!("{}.tmp", path.display()));
        std::fs::write(&tmp, &bytes).expect("gravar temporário");
        std::fs::rename(&tmp, path).expect("trocar arquivo");
        let back = decode_library_bytes(&std::fs::read(path).expect("reler")).expect("lista gravada ilegível");
        assert_eq!(back.entries.len(), total_before);
    }

    /// Fase 2 (16/12): os que ficaram no vyvy, procurando também pelos nomes alternativos
    /// (página do vyvy, MangaUpdates, MangaDex, AniList e a página do mgeko).
    /// Mesmas variáveis da fase 1: YOZORA_MIGRATE_LIBRARY, _DRY, _LIMIT, _REPORT_DIR.
    #[tokio::test]
    #[ignore = "migração real (fase 2, nomes alternativos) da lista do usuário"]
    async fn migrate_remaining_vyvy_by_alt_names() {
        use crate::user_library::decode_library_bytes;
        use std::fmt::Write as _;
        use std::path::PathBuf;
        use std::time::Instant;

        let Ok(path) = std::env::var("YOZORA_MIGRATE_LIBRARY") else {
            eprintln!("defina YOZORA_MIGRATE_LIBRARY");
            return;
        };
        let path = PathBuf::from(path);
        let dry = std::env::var("YOZORA_MIGRATE_DRY").is_ok();
        let limit: usize = std::env::var("YOZORA_MIGRATE_LIMIT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(usize::MAX);
        let report_dir = std::env::var("YOZORA_MIGRATE_REPORT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| path.parent().map(PathBuf::from).unwrap_or_default());

        let raw = std::fs::read(&path).expect("ler a lista");
        let mut data = decode_library_bytes(&raw).expect("lista ilegível: nada foi gravado");
        let total_before = data.entries.len();
        let outside_before: Vec<(String, String)> = data
            .entries
            .values()
            .filter(|e| !is_vyvy(e))
            .map(|e| (e.entry_key.clone(), format!("{e:?}")))
            .collect();
        let local_now = chrono::Local::now();
        let stamp = local_now.format("%Y-%m-%d_%H%M%S").to_string();
        let day = local_now.format("%Y-%m-%d").to_string();
        let backup = PathBuf::from(format!("{}.bak-{stamp}", path.display()));
        if !dry {
            std::fs::write(&backup, &raw).expect("gravar backup");
            assert_eq!(std::fs::read(&backup).expect("ler backup"), raw, "backup diferente do original");
            eprintln!("backup: {}", backup.display());
        }

        let mut entries: Vec<LibraryEntry> = data.entries.values().filter(|e| is_vyvy(e)).cloned().collect();
        entries.sort_by(|a, b| a.entry_key.cmp(&b.entry_key));
        entries.truncate(limit);
        let client = http_client();
        let started = Instant::now();
        let items: Vec<(String, String, Option<u64>)> =
            entries.iter().map(|e| (e.entry_key.clone(), e.title.clone(), e.anilist_id)).collect();
        let lookups = fetch_official(&client, &items).await;
        eprintln!(
            "AniList respondeu para {} de {} obras ({} s)",
            lookups.values().filter(|l| l.ok).count(),
            items.len(),
            started.elapsed().as_secs()
        );

        let mut ritmo = Ritmo::default();
        let mut cache: HashMap<String, Vec<SourceHit>> = HashMap::new();
        let mut falhas_mgeko = 0usize;
        let mut ultimo_gravado = raw.clone();
        let (mut migrados, mut sem_par, mut ambiguos): (Vec<String>, Vec<String>, Vec<String>) =
            (Vec::new(), Vec::new(), Vec::new());
        let mut analisadas = 0usize;
        for (n, e) in entries.iter().enumerate() {
            // nomes próprios: lista + página do vyvy
            let mut own = known_titles(e);
            ritmo.esperar("vyvy", MGEKO_GAP_MS).await;
            if let Some(src) = e.source_url.as_deref()
                && let Some(alt) = fetch_vyvy_alt_names(&client, src).await
            {
                for a in alt {
                    if count_name_matches(std::slice::from_ref(&a), &own) == 0 {
                        own.push(a);
                    }
                }
            }
            // nomes oficiais: só de obras únicas cujo nome bate com os próprios
            let mut official: Vec<String> = Vec::new();
            if let Some(l) = lookups.get(&e.entry_key) {
                let hits: Vec<OfficialHit> =
                    l.all().into_iter().filter(|h| count_name_matches(&own, &h.titles) > 0).collect();
                let ids: HashSet<u64> = hits.iter().map(|h| h.anilist_id).collect();
                if ids.len() == 1 {
                    official.extend(hits[0].titles.clone());
                }
            }
            ritmo.esperar("mangaupdates", 1000).await;
            official.extend(mangaupdates_names(&client, &own, &e.title).await);
            ritmo.esperar("mangadex", 400).await;
            official.extend(mangadex_names(&client, &own, &e.title).await);
            let mut oficiais: Vec<String> = Vec::new();
            for o in official {
                let um = std::slice::from_ref(&o);
                if count_name_matches(um, &own) == 0 && count_name_matches(um, &oficiais) == 0 {
                    oficiais.push(o);
                }
            }

            // busca no mgeko por todos os nomes
            let todos: Vec<String> = own.iter().chain(oficiais.iter()).cloned().collect();
            let mut hits: Vec<SourceHit> = Vec::new();
            for q in alt_search_queries(&todos) {
                let chave = q.to_lowercase();
                let found = match cache.get(&chave) {
                    Some(f) => f.clone(),
                    None => {
                        ritmo.esperar("mgeko", MGEKO_GAP_MS).await;
                        match search_mgeko(&client, &q).await {
                            Some(f) => {
                                cache.insert(chave, f.clone());
                                f
                            }
                            None => {
                                falhas_mgeko += 1;
                                Vec::new()
                            }
                        }
                    }
                };
                for h in found {
                    if !hits.iter().any(|x| x.url == h.url) {
                        hits.push(h);
                    }
                }
                if hits.iter().any(|h| count_name_matches(&own, &names_in_title(&h.title)) > 0) {
                    break;
                }
            }

            // candidatos: nomes do título; abre a página quando precisa desempatar ou procurar
            let mut cands: Vec<NamedCandidate> =
                hits.iter().map(|h| NamedCandidate { hit: h.clone(), names: names_in_title(&h.title) }).collect();
            let no_titulo: Vec<usize> =
                (0..cands.len()).filter(|&i| count_name_matches(&todos, &cands[i].names) > 0).collect();
            let abrir: Vec<usize> = match no_titulo.len() {
                0 => (0..cands.len())
                    .filter(|&i| todos.iter().any(|nm| shares_key_words(&cands[i].hit.title, nm)))
                    .collect(),
                1 => Vec::new(),
                _ => no_titulo.clone(),
            };
            for i in abrir.into_iter().take(6) {
                ritmo.esperar("mgeko", MGEKO_GAP_MS).await;
                if let Some(names) = fetch_mgeko_alt_names(&client, &cands[i].hit.url).await {
                    cands[i].names.extend(names);
                }
            }

            let decision = decide_by_names(&own, &oficiais, &cands);
            let via = match &decision {
                MigrationDecision::Migrate { url, .. } => {
                    let names = cands
                        .iter()
                        .find(|c| c.hit.url.trim_end_matches('/') == url)
                        .map(|c| c.names.clone())
                        .unwrap_or_default();
                    own.iter()
                        .find(|nm| titles_match_strict(&names, nm))
                        .map(|nm| format!("nome próprio «{nm}»"))
                        .or_else(|| {
                            oficiais.iter().find(|nm| titles_match_strict(&names, nm)).map(|nm| format!("nome oficial «{nm}»"))
                        })
                        .unwrap_or_default()
                }
                _ => String::new(),
            };
            if (n + 1) % 10 == 0 {
                eprintln!("... {} de {} obras ({} s)", n + 1, entries.len(), started.elapsed().as_secs());
            }

            // Aplica já (progresso, listas e status nunca mudam) e grava a cada 20 obras:
            // se a energia cair, o que já foi feito fica salvo e a próxima rodada pega o resto.
            let now = chrono::Utc::now().to_rfc3339();
            let cover = match &decision {
                MigrationDecision::Migrate { cover_url, .. }
                    if !e.cover_url.contains("anilist.co") && cover_url.starts_with("http") =>
                {
                    CoverDecision::Source(cover_url.clone())
                }
                _ => CoverDecision::Keep,
            };
            let entry = data.entries.get_mut(&e.entry_key).expect("entrada existe");
            apply_entry(entry, &decision, &cover, false, &now);
            match &decision {
                MigrationDecision::Migrate { url, matched_title, .. } => {
                    migrados.push(format!("- **{}** → [{matched_title}]({url}) · por {via}", e.title))
                }
                MigrationDecision::KeepAmbiguous(urls) => ambiguos.push(format!("- **{}** · {}", e.title, urls.join(" | "))),
                _ => sem_par.push(format!("- **{}**", e.title)),
            }
            analisadas += 1;
            if !dry && (analisadas.is_multiple_of(20) || analisadas == entries.len()) {
                assert_eq!(data.entries.len(), total_before);
                for (key, dbg) in &outside_before {
                    assert_eq!(&format!("{:?}", data.entries[key]), dbg, "entrada fora do vyvy mudou: {key}");
                }
                gravar_lista(&path, &ultimo_gravado, &mut data, &now, total_before, &backup);
                ultimo_gravado = std::fs::read(&path).expect("reler a lista");
                eprintln!("... gravado na lista: {analisadas} de {} obras", entries.len());
            }
        }
        eprintln!("mgeko: {} buscas diferentes, {falhas_mgeko} sem resposta", cache.len());
        assert_eq!(data.entries.len(), total_before);
        for (key, dbg) in &outside_before {
            assert_eq!(&format!("{:?}", data.entries[key]), dbg, "entrada fora do vyvy mudou: {key}");
        }

        let mut md = String::new();
        let sim = if dry { " — SIMULAÇÃO (nada foi gravado)" } else { "" };
        let _ = writeln!(md, "# Migração vyvy → mgeko pelos nomes alternativos ({day}){sim}\n");
        let _ = writeln!(md, "Lista: `{}`  ", path.display());
        if !dry {
            let _ = writeln!(md, "Backup: `{}`  ", backup.display());
        }
        let _ = writeln!(md, "\n| | Obras |\n|---|---|");
        let _ = writeln!(md, "| Analisadas (estavam no vyvy) | {analisadas} |");
        let _ = writeln!(md, "| Passaram para o mgeko | {} |", migrados.len());
        let _ = writeln!(md, "| Ficaram no vyvy: nenhum nome bateu no mgeko | {} |", sem_par.len());
        let _ = writeln!(md, "| Ficaram no vyvy: mais de uma obra com o mesmo nome | {} |", ambiguos.len());
        for (title, lines) in [
            ("Passaram para o mgeko", &migrados),
            ("Ficaram no vyvy: mais de uma obra com o mesmo nome", &ambiguos),
            ("Ficaram no vyvy: nenhum nome bateu no mgeko", &sem_par),
        ] {
            if !lines.is_empty() {
                let _ = writeln!(md, "\n## {title}\n\n{}", lines.join("\n"));
            }
        }
        if !dry {
            let _ = writeln!(
                md,
                "\n## Para desfazer\n\nFeche o app e copie `{}` por cima de `{}`.",
                backup.display(),
                path.display()
            );
        }
        std::fs::create_dir_all(&report_dir).expect("pasta do relatório");
        let report = report_dir.join(format!("migracao_mgeko_nomes_{day}{}.md", if dry { "_simulacao" } else { "" }));
        std::fs::write(&report, md).expect("gravar relatório");
        eprintln!(
            "RESUMO analisadas={} migrados={} sem_par={} ambiguos={} tempo={}s relatorio={}",
            analisadas,
            migrados.len(),
            sem_par.len(),
            ambiguos.len(),
            started.elapsed().as_secs(),
            report.display()
        );
    }
}

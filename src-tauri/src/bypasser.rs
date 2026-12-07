use reqwest::Client;
use reqwest::header::{COOKIE, HeaderMap, LOCATION, REFERER, SET_COOKIE};
use reqwest::redirect::Policy;
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Semaphore, watch};
use url::Url;

use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeDetail, BypassResult, DownloadFormatLink, ShortlinkProgressEvent, ShortlinkResolvedEvent,
};
use crate::store::CatalogStore;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const DEFAULT_REFERER: &str = "https://darkmahou.io/";
const MAX_CONCURRENT_BYPASSES: usize = 8;

type InFlightOutcome = Option<Result<String, String>>;
type InFlightMap = HashMap<String, watch::Receiver<InFlightOutcome>>;

pub struct ShortlinkResolver {
    http_no_redirect: Client,
    semaphore: Arc<Semaphore>,
    in_flight: Arc<Mutex<InFlightMap>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CentralAdConfig {
    #[serde(default)]
    secure: bool,
    #[serde(default)]
    remaining_seconds: u32,
    #[serde(default)]
    nonce: String,
}

#[derive(Debug, Deserialize)]
struct GateResolveResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    retry_after: Option<u64>,
}

struct BypassSelectors {
    ad_config: Selector,
    magnet_span: Selector,
    download_btn: Selector,
    proceed_form: Selector,
    hidden_inputs: Selector,
    any_anchor: Selector,
}

fn bypass_selectors() -> &'static BypassSelectors {
    static SEL: OnceLock<BypassSelectors> = OnceLock::new();
    SEL.get_or_init(|| BypassSelectors {
        ad_config: Selector::parse("script#centralAdConfig")
            .expect("static selector script#centralAdConfig must be valid"),
        magnet_span: Selector::parse("#magnetLink")
            .expect("static selector #magnetLink must be valid"),
        download_btn: Selector::parse("#downloadBtn")
            .expect("static selector #downloadBtn must be valid"),
        proceed_form: Selector::parse("form#proceedForm")
            .expect("static selector form#proceedForm must be valid"),
        hidden_inputs: Selector::parse("input[name]")
            .expect("static selector input[name] must be valid"),
        any_anchor: Selector::parse("a[href]").expect("static selector a[href] must be valid"),
    })
}

impl ShortlinkResolver {
    pub fn new() -> AppResult<Self> {
        let http_no_redirect = Client::builder()
            .user_agent(BROWSER_UA)
            .redirect(Policy::none())
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(12)
            .gzip(true)
            .deflate(true)
            .build()?;

        Ok(Self {
            http_no_redirect,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_BYPASSES)),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub async fn resolve(
        &self,
        app: Option<&AppHandle>,
        store: &Arc<Mutex<CatalogStore>>,
        raw_url: &str,
        link_id: Option<&str>,
    ) -> AppResult<BypassResult> {
        let trimmed = raw_url.trim();
        let started = Instant::now();

        if trimmed.is_empty() {
            return Err(AppError::Validation("URL vazia".into()));
        }

        // 1. Already a direct magnet URI
        if is_valid_magnet(trimmed) {
            let magnet_uri = trimmed.to_string();
            persist_resolved(store, trimmed, link_id, &magnet_uri);
            return Ok(BypassResult {
                input_url: trimmed.to_string(),
                display_name: extract_magnet_display_name(&magnet_uri),
                magnet_uri,
                from_cache: true,
                elapsed_ms: 0,
            });
        }

        // 2. Check persistent store cache by canonical key or link_id
        let canonical_key = canonical_shortlink_key(trimmed);
        let cached = {
            store.lock().ok().and_then(|guard| {
                guard
                    .get_resolved_shortlink(&canonical_key)
                    .or_else(|| link_id.and_then(|lid| guard.get_saved_magnet_by_link_id(lid)))
            })
        };
        if let Some(magnet_uri) = cached {
            return Ok(BypassResult {
                input_url: trimmed.to_string(),
                display_name: extract_magnet_display_name(&magnet_uri),
                magnet_uri,
                from_cache: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        // 3. Instant local extraction (Gen 2 ?url=<Base64> or reversed Base64)
        if let Some(magnet_uri) = try_instant_extract(trimmed) {
            persist_resolved(store, &canonical_key, link_id, &magnet_uri);
            emit_resolved(app, trimmed, &canonical_key, link_id, &magnet_uri);
            return Ok(BypassResult {
                input_url: trimmed.to_string(),
                display_name: extract_magnet_display_name(&magnet_uri),
                magnet_uri,
                from_cache: false,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        // 4. Join existing in-flight task for the same canonical shortlink if already running
        let existing_rx = {
            self.in_flight
                .lock()
                .ok()
                .and_then(|map| map.get(&canonical_key).cloned())
        };

        if let Some(mut rx) = existing_rx {
            let outcome = wait_for_watch(&mut rx).await?;
            persist_resolved(store, &canonical_key, link_id, &outcome);
            emit_resolved(app, trimmed, &canonical_key, link_id, &outcome);
            return Ok(BypassResult {
                input_url: trimmed.to_string(),
                display_name: extract_magnet_display_name(&outcome),
                magnet_uri: outcome,
                from_cache: false,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        // 5. Register in-flight task & execute network bypass
        let (tx, mut rx) = watch::channel::<InFlightOutcome>(None);
        let inserted_own = {
            let mut guard = self
                .in_flight
                .lock()
                .map_err(|_| AppError::Parse("in-flight bypass lock poisoned".into()))?;
            if let Some(existing) = guard.get(&canonical_key) {
                rx = existing.clone();
                false
            } else {
                guard.insert(canonical_key.clone(), rx.clone());
                true
            }
        };

        if !inserted_own {
            let outcome = wait_for_watch(&mut rx).await?;
            persist_resolved(store, &canonical_key, link_id, &outcome);
            return Ok(BypassResult {
                input_url: trimmed.to_string(),
                display_name: extract_magnet_display_name(&outcome),
                magnet_uri: outcome,
                from_cache: false,
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        let client = self.http_no_redirect.clone();
        let sem = Arc::clone(&self.semaphore);
        let in_flight_map = Arc::clone(&self.in_flight);
        let store_clone = Arc::clone(store);
        let app_clone = app.cloned();
        let url_owned = trimmed.to_string();
        let key_owned = canonical_key.clone();
        let link_id_owned = link_id.map(str::to_string);

        tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            let net_res = resolve_via_network(
                &client,
                app_clone.as_ref(),
                &url_owned,
                &key_owned,
                link_id_owned.as_deref(),
            )
            .await;

            match &net_res {
                Ok(magnet_uri) => {
                    persist_resolved(
                        &store_clone,
                        &key_owned,
                        link_id_owned.as_deref(),
                        magnet_uri,
                    );
                    emit_resolved(
                        app_clone.as_ref(),
                        &url_owned,
                        &key_owned,
                        link_id_owned.as_deref(),
                        magnet_uri,
                    );
                    let _ = tx.send(Some(Ok(magnet_uri.clone())));
                }
                Err(err) => {
                    let _ = tx.send(Some(Err(err.to_string())));
                }
            }

            if let Ok(mut guard) = in_flight_map.lock() {
                guard.remove(&key_owned);
            }
        });

        let magnet_uri = wait_for_watch(&mut rx).await?;
        Ok(BypassResult {
            input_url: trimmed.to_string(),
            display_name: extract_magnet_display_name(&magnet_uri),
            magnet_uri,
            from_cache: false,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Enqueues background pre-cracking for an anime's shortlinks so buttons turn into
    /// instant 0s magnets automatically without blocking the UI.
    pub fn spawn_prefetch_for_detail(
        self: &Arc<Self>,
        app: AppHandle,
        store: Arc<Mutex<CatalogStore>>,
        detail: &AnimeDetail,
        max_links: Option<usize>,
    ) -> usize {
        let candidates = prioritize_episode_shortlinks(detail, max_links);
        let queued = candidates.len();
        if queued == 0 {
            return 0;
        }

        let resolver = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let futs = candidates.into_iter().map(|link| {
                let resolver = Arc::clone(&resolver);
                let app = app.clone();
                let store = Arc::clone(&store);
                async move {
                    let _ = resolver
                        .resolve(Some(&app), &store, &link.url, Some(&link.link_id))
                        .await;
                }
            });
            futures::future::join_all(futs).await;
        });

        queued
    }
}

async fn wait_for_watch(rx: &mut watch::Receiver<InFlightOutcome>) -> AppResult<String> {
    loop {
        if let Some(res) = rx.borrow().as_ref() {
            return res.clone().map_err(AppError::Parse);
        }
        if rx.changed().await.is_err() {
            if let Some(res) = rx.borrow().as_ref() {
                return res.clone().map_err(AppError::Parse);
            }
            return Err(AppError::Parse(
                "tarefa de quebra do link encerrada inesperadamente".into(),
            ));
        }
    }
}

fn persist_resolved(
    store: &Arc<Mutex<CatalogStore>>,
    canonical_key: &str,
    link_id: Option<&str>,
    magnet_uri: &str,
) {
    if let Ok(mut guard) = store.lock() {
        let _ = guard.save_resolved_shortlink(canonical_key, link_id, magnet_uri);
    }
}

#[derive(Clone, Copy)]
struct ProgressCtx<'a> {
    app: Option<&'a AppHandle>,
    short_url: &'a str,
    canonical_key: &'a str,
    link_id: Option<&'a str>,
}

fn emit_progress(
    ctx: ProgressCtx<'_>,
    step: u8,
    total_steps: u8,
    remaining_seconds: u32,
    status: &str,
) {
    if let Some(handle) = ctx.app {
        let _ = handle.emit(
            "shortlink-progress",
            ShortlinkProgressEvent {
                short_url: ctx.short_url.to_string(),
                canonical_key: ctx.canonical_key.to_string(),
                link_id: ctx.link_id.map(str::to_string),
                step,
                total_steps,
                remaining_seconds,
                status: status.to_string(),
            },
        );
    }
}

fn emit_resolved(
    app: Option<&AppHandle>,
    short_url: &str,
    canonical_key: &str,
    link_id: Option<&str>,
    magnet_uri: &str,
) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "shortlink-resolved",
            ShortlinkResolvedEvent {
                short_url: short_url.to_string(),
                canonical_key: canonical_key.to_string(),
                link_id: link_id.map(str::to_string),
                magnet_uri: magnet_uri.to_string(),
                display_name: extract_magnet_display_name(magnet_uri),
            },
        );
    }
}

/// Prioritizes newest 3 episodes + Episode 01 first, skipping links already cached.
pub fn prioritize_episode_shortlinks(
    detail: &AnimeDetail,
    max_links: Option<usize>,
) -> Vec<DownloadFormatLink> {
    let total = detail.episodes.len();
    if total == 0 {
        return Vec::new();
    }

    let mut ordered_indices = Vec::with_capacity(total);
    // Latest 3 episode groups first (most commonly downloaded on ongoing releases)
    for idx in (total.saturating_sub(3)..total).rev() {
        ordered_indices.push(idx);
    }
    // Episode 01 next
    if !ordered_indices.contains(&0) {
        ordered_indices.push(0);
    }
    // Remaining episodes
    for idx in 1..total.saturating_sub(3) {
        if !ordered_indices.contains(&idx) {
            ordered_indices.push(idx);
        }
    }

    let limit = max_links.unwrap_or(usize::MAX);
    let mut seen_keys = std::collections::HashSet::new();
    let mut out = Vec::new();

    for idx in ordered_indices {
        if let Some(group) = detail.episodes.get(idx) {
            for link in &group.links {
                if link.is_magnet
                    || link.saved_magnet.is_some()
                    || !is_supported_shortlink(&link.url)
                {
                    continue;
                }
                let key = canonical_shortlink_key(&link.url);
                if seen_keys.insert(key) {
                    out.push(link.clone());
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
    }
    out
}

pub fn is_valid_magnet(uri: &str) -> bool {
    uri.trim()
        .to_ascii_lowercase()
        .starts_with("magnet:?xt=urn:")
}

pub fn is_supported_shortlink(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    host.contains("otakufilmes.")
        || path.contains("/encurtar/redirect.php")
        || (host.contains("darkmahou.") && parsed.query().is_some_and(|q| q.contains("id=")))
}

pub fn canonical_shortlink_key(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
        if host.contains("otakufilmes.") || parsed.path().contains("/encurtar/redirect.php") {
            for (k, v) in parsed.query_pairs() {
                if k.eq_ignore_ascii_case("id") && !v.trim().is_empty() {
                    return format!("otakufilmes:id:{}", v.trim().to_ascii_lowercase());
                }
                if (k.eq_ignore_ascii_case("url") || k.eq_ignore_ascii_case("magnet"))
                    && !v.trim().is_empty()
                {
                    return format!("otakufilmes:url:{}", v.trim());
                }
            }
        }
    }
    trimmed.to_string()
}

pub fn extract_magnet_display_name(magnet_uri: &str) -> Option<String> {
    let parsed = Url::parse(magnet_uri.trim()).ok()?;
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

/// Extracts all supported shortlink URLs or magnet links from free-form text.
pub fn extract_shortlinks_from_text(raw_text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for token in raw_text.split(|c: char| c.is_whitespace() || ['"', '\'', '<', '>'].contains(&c)) {
        let clean = token.trim_matches([',', ';', ')', '(', '[', ']']);
        if clean.is_empty() {
            continue;
        }
        if is_valid_magnet(clean) || is_supported_shortlink(clean) {
            let key = canonical_shortlink_key(clean);
            if seen.insert(key) {
                out.push(clean.to_string());
            }
        }
    }
    out
}

/// Instant 0ms local extraction for Gen 2 (`?url=<Base64>`) or reversed Base64 parameters.
pub fn try_instant_extract(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if is_valid_magnet(trimmed) {
        return Some(trimmed.to_string());
    }

    let parsed = Url::parse(trimmed).ok()?;
    for (k, v) in parsed.query_pairs() {
        let key_lower = k.to_ascii_lowercase();
        if !matches!(
            key_lower.as_str(),
            "url" | "magnet" | "link" | "id" | "dest" | "r" | "u"
        ) {
            continue;
        }
        let candidate = v.trim();
        if is_valid_magnet(candidate) {
            return Some(candidate.to_string());
        }
        if let Some(decoded) = decode_base64_utf8(candidate)
            && is_valid_magnet(&decoded)
        {
            return Some(unescape_html_entities(&decoded));
        }
        // Reversed Base64 pattern used by Brazilian ad shorteners
        let reversed: String = candidate.chars().rev().collect();
        if let Some(decoded) = decode_base64_utf8(&reversed)
            && is_valid_magnet(&decoded)
        {
            return Some(unescape_html_entities(&decoded));
        }
    }
    None
}

async fn resolve_via_network(
    client: &Client,
    app: Option<&AppHandle>,
    short_url: &str,
    canonical_key: &str,
    link_id: Option<&str>,
) -> AppResult<String> {
    let mut cookies: HashMap<String, String> = HashMap::new();
    let pctx = ProgressCtx {
        app,
        short_url,
        canonical_key,
        link_id,
    };

    emit_progress(pctx, 1, 2, 0, "Conectando ao protetor OtakuFilmes...");

    // Step 1: Fetch initial shortlink page while inspecting 30x redirects for direct magnet:
    let (step1_final_url, step1_html) =
        match fetch_page_with_cookies(client, short_url, DEFAULT_REFERER, &mut cookies).await? {
            PageOutcome::DirectMagnet(m) => return Ok(m),
            PageOutcome::Html { final_url, body } => (final_url, body),
        };

    // Check if HTML already contains the unlocked magnet URI
    if let Some(m) = extract_direct_magnet_from_html(&step1_html) {
        return Ok(m);
    }

    // Check Gen 1 SoraLink WordPress (`POST /wp-admin/admin-ajax.php`, 0s wait)
    if let Some((ajax_url, token, action)) = extract_soralink_payload(&step1_html, &step1_final_url)
    {
        emit_progress(pctx, 1, 1, 0, "Extraindo link direto via SoraLink...");
        if let Some(m) = submit_soralink_ajax(
            client,
            &ajax_url,
            &step1_final_url,
            &token,
            &action,
            &mut cookies,
        )
        .await?
        {
            return Ok(m);
        }
    }

    // Gen 3 OtakuFilmes (`OTAKUSHORTV2` + `centralAdConfig` + `step=download` + `action=resolve`)
    let cfg1 = extract_central_ad_config(&step1_html).ok_or_else(|| {
        AppError::Parse("não foi possível localizar configuração do encurtador na página".into())
    })?;

    let is_already_step2 = has_download_button(&step1_html);

    let (step2_url, step2_html, cfg2) = if is_already_step2 {
        (step1_final_url, step1_html, cfg1)
    } else {
        countdown_with_events(
            pctx,
            1,
            2,
            cfg1.remaining_seconds,
            "Quebrando etapa 1/2 em segundo plano",
        )
        .await;

        let next_url = build_step2_download_url(&step1_html, &step1_final_url)?;
        let (s2_url, s2_html) =
            match fetch_page_with_cookies(client, &next_url, &step1_final_url, &mut cookies).await?
            {
                PageOutcome::DirectMagnet(m) => return Ok(m),
                PageOutcome::Html { final_url, body } => (final_url, body),
            };

        if let Some(m) = extract_direct_magnet_from_html(&s2_html) {
            return Ok(m);
        }

        let parsed_cfg2 = extract_central_ad_config(&s2_html).ok_or_else(|| {
            AppError::Parse("configuração da etapa 2 ausente no OtakuFilmes".into())
        })?;
        (s2_url, s2_html, parsed_cfg2)
    };

    if let Some(m) = extract_direct_magnet_from_html(&step2_html) {
        return Ok(m);
    }

    if !cfg2.secure {
        return Err(AppError::Parse(
            "link magnet não encontrado na etapa final do encurtador".into(),
        ));
    }

    countdown_with_events(
        pctx,
        2,
        2,
        cfg2.remaining_seconds,
        "Liberando magnet na etapa 2/2",
    )
    .await;

    let mut resolve_url = Url::parse(&step2_url)?;
    resolve_url
        .query_pairs_mut()
        .append_pair("action", "resolve");

    // Attempt POST action=resolve, handling server 429 retry_after gracefully up to 3 times
    for attempt in 0..3u8 {
        emit_progress(pctx, 2, 2, 0, "Validando token e capturando magnet...");

        let mut req = client
            .post(resolve_url.as_str())
            .header(REFERER, &step2_url)
            .form(&[("flow", cfg2.nonce.as_str())]);

        if let Some(cookie_hdr) = format_cookie_header(&cookies) {
            req = req.header(COOKIE, cookie_hdr);
        }

        let resp = req.send().await?;
        store_response_cookies(resp.headers(), &mut cookies);
        let status = resp.status();

        if status.is_redirection()
            && let Some(loc) = resp.headers().get(LOCATION).and_then(|h| h.to_str().ok())
            && is_valid_magnet(loc)
        {
            return Ok(loc.trim().to_string());
        }

        let body_text = resp.text().await?;
        let parsed: GateResolveResponse = serde_json::from_str(&body_text).map_err(|_| {
            AppError::Parse(format!(
                "resposta inesperada na validação ({status}): {}",
                body_text.chars().take(120).collect::<String>()
            ))
        })?;

        if status.as_u16() == 429 && attempt < 2 {
            let wait_secs = parsed.retry_after.unwrap_or(2).clamp(1, 20) as u32;
            countdown_with_events(
                pctx,
                2,
                2,
                wait_secs,
                "Sincronizando janela final do servidor",
            )
            .await;
            continue;
        }

        if parsed.success
            && let Some(target_url) = parsed.url
        {
            let clean = unescape_html_entities(target_url.trim());
            if is_valid_magnet(&clean) {
                return Ok(clean);
            }
            // If redirect.php points to another supported shortlink hop, extract magnet if encoded
            if let Some(m) = try_instant_extract(&clean) {
                return Ok(m);
            }
            return Err(AppError::Parse(format!(
                "o encurtador retornou um link não-magnet: {clean}"
            )));
        }

        return Err(AppError::Parse(
            parsed
                .error
                .unwrap_or_else(|| "falha ao liberar link no OtakuFilmes".into()),
        ));
    }

    Err(AppError::Parse(
        "tempo limite excedido ao validar sessão do OtakuFilmes".into(),
    ))
}

async fn countdown_with_events(
    ctx: ProgressCtx<'_>,
    step: u8,
    total_steps: u8,
    seconds: u32,
    label: &str,
) {
    let capped = seconds.min(45);
    for rem in (1..=capped).rev() {
        emit_progress(ctx, step, total_steps, rem, &format!("{label} ({rem}s)"));
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    // Small clock-skew guard so PHP session timestamp comparison `time() >= deadline` passes on 1st try
    if capped > 0 {
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}

enum PageOutcome {
    DirectMagnet(String),
    Html { final_url: String, body: String },
}

async fn fetch_page_with_cookies(
    client: &Client,
    start_url: &str,
    referer: &str,
    cookies: &mut HashMap<String, String>,
) -> AppResult<PageOutcome> {
    let mut current_url = start_url.to_string();
    let mut current_referer = referer.to_string();

    for _hop in 0..6 {
        let mut req = client.get(&current_url).header(REFERER, &current_referer);

        if let Some(cookie_hdr) = format_cookie_header(cookies) {
            req = req.header(COOKIE, cookie_hdr);
        }

        let resp = req.send().await?;
        store_response_cookies(resp.headers(), cookies);
        let status = resp.status();

        if status.is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| AppError::Parse("redirecionamento sem cabeçalho Location".into()))?
                .trim();

            if is_valid_magnet(loc) {
                return Ok(PageOutcome::DirectMagnet(loc.to_string()));
            }

            let resolved_next = Url::parse(&current_url)?
                .join(loc)
                .map(|u| u.to_string())
                .unwrap_or_else(|_| loc.to_string());

            current_referer = current_url;
            current_url = resolved_next;
            continue;
        }

        if !status.is_success() {
            return Err(AppError::Parse(format!(
                "status HTTP inesperado {} em {}",
                status, current_url
            )));
        }

        let body = resp.text().await?;
        return Ok(PageOutcome::Html {
            final_url: current_url,
            body,
        });
    }

    Err(AppError::Parse(
        "excesso de redirecionamentos no encurtador".into(),
    ))
}

fn store_response_cookies(headers: &HeaderMap, jar: &mut HashMap<String, String>) {
    for val in headers.get_all(SET_COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        let Some(first_pair) = raw.split(';').next() else {
            continue;
        };
        if let Some((name, value)) = first_pair.split_once('=') {
            let k = name.trim();
            let v = value.trim();
            if !k.is_empty() {
                jar.insert(k.to_string(), v.to_string());
            }
        }
    }
}

fn format_cookie_header(jar: &HashMap<String, String>) -> Option<String> {
    if jar.is_empty() {
        return None;
    }
    let joined = jar
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    Some(joined)
}

fn has_download_button(html: &str) -> bool {
    let doc = Html::parse_document(html);
    doc.select(&bypass_selectors().download_btn)
        .next()
        .is_some()
}

fn extract_central_ad_config(html: &str) -> Option<CentralAdConfig> {
    let doc = Html::parse_document(html);
    let script = doc.select(&bypass_selectors().ad_config).next()?;
    let raw_json = script.text().collect::<String>();
    serde_json::from_str::<CentralAdConfig>(raw_json.trim()).ok()
}

pub fn extract_direct_magnet_from_html(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = bypass_selectors();

    if let Some(span) = doc.select(&sel.magnet_span).next() {
        let txt = unescape_html_entities(&span.text().collect::<String>());
        if is_valid_magnet(&txt) {
            return Some(txt.trim().to_string());
        }
    }

    if let Some(btn) = doc.select(&sel.download_btn).next()
        && let Some(href) = btn.value().attr("href")
    {
        let clean = unescape_html_entities(href);
        if is_valid_magnet(&clean) {
            return Some(clean.trim().to_string());
        }
    }

    for a in doc.select(&sel.any_anchor) {
        if let Some(href) = a.value().attr("href") {
            let clean = unescape_html_entities(href);
            if is_valid_magnet(&clean) {
                return Some(clean.trim().to_string());
            }
        }
    }

    // Fallback scan for literal magnet:?xt=urn:btih: inside inline scripts/noscript
    let lower = html.to_ascii_lowercase();
    if let Some(pos) = lower.find("magnet:?xt=urn:") {
        let tail = &html[pos..];
        let end = tail
            .find(['"', '\'', '<', '>', ' ', '\r', '\n'])
            .unwrap_or(tail.len());
        let candidate = unescape_html_entities(&tail[..end]);
        if is_valid_magnet(&candidate) {
            return Some(candidate);
        }
    }

    None
}

fn build_step2_download_url(step1_html: &str, base_url: &str) -> AppResult<String> {
    let base = Url::parse(base_url)?;
    let (action_attr, pairs) = {
        let doc = Html::parse_document(step1_html);
        let sel = bypass_selectors();
        if let Some(form) = doc.select(&sel.proceed_form).next() {
            let action = form
                .value()
                .attr("action")
                .unwrap_or("/encurtar/redirect.php")
                .to_string();
            let mut inputs = Vec::new();
            for inp in form.select(&sel.hidden_inputs) {
                if let Some(name) = inp.value().attr("name") {
                    let val = inp.value().attr("value").unwrap_or_default();
                    inputs.push((name.to_string(), val.to_string()));
                }
            }
            (Some(action), inputs)
        } else {
            (None, Vec::new())
        }
    };

    if let Some(action) = action_attr
        && !pairs.is_empty()
    {
        let mut target = base.join(&action)?;
        {
            let mut qp = target.query_pairs_mut();
            qp.clear();
            for (k, v) in pairs {
                qp.append_pair(&k, &v);
            }
        }
        return Ok(target.to_string());
    }

    // Fallback construction from Step 1 query parameters
    let mut fallback = base;
    let existing_id = fallback
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("id"))
        .map(|(_, v)| v.to_string())
        .ok_or_else(|| AppError::Parse("parâmetro id ausente no link OtakuFilmes".into()))?;

    {
        let mut qp = fallback.query_pairs_mut();
        qp.clear();
        qp.append_pair("id", &existing_id);
        qp.append_pair("step", "download");
        qp.append_pair("site", "");
    }
    Ok(fallback.to_string())
}

/// Parses legacy Gen 1 SoraLink WordPress variables (`token` + `soralink_z`).
pub fn extract_soralink_payload(html: &str, page_url: &str) -> Option<(String, String, String)> {
    let action = extract_json_string_field(html, "soralink_z")?;
    let token = extract_json_string_field(html, "token")?;
    let ajax_url = extract_json_string_field(html, "soralink_ajaxurl").or_else(|| {
        let parsed = Url::parse(page_url).ok()?;
        let origin = parsed.origin().ascii_serialization();
        Some(format!("{origin}/wp-admin/admin-ajax.php"))
    })?;
    Some((ajax_url, token, action))
}

async fn submit_soralink_ajax(
    client: &Client,
    ajax_url: &str,
    referer: &str,
    token: &str,
    action: &str,
    cookies: &mut HashMap<String, String>,
) -> AppResult<Option<String>> {
    let mut req = client
        .post(ajax_url)
        .header(REFERER, referer)
        .header("X-Requested-With", "XMLHttpRequest")
        .form(&[("token", token), ("action", action)]);

    if let Some(cookie_hdr) = format_cookie_header(cookies) {
        req = req.header(COOKIE, cookie_hdr);
    }

    let resp = req.send().await?;
    if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
        let clean = unescape_html_entities(loc.trim());
        if is_valid_magnet(&clean) {
            return Ok(Some(clean));
        }
    }
    Ok(None)
}

fn extract_json_string_field(haystack: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = haystack.find(&needle)?;
    let after_key = &haystack[start + needle.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let content = &after_colon[1..];
    let mut out = String::new();
    let mut chars = content.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                out.push(escaped);
            }
        } else if c == '"' {
            return (!out.is_empty()).then_some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn unescape_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#38;", "&")
        .replace("\\/", "/")
}

fn decode_base64_utf8(input: &str) -> Option<String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if clean.len() < 12 {
        return None;
    }

    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;

    for byte in clean {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }

    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_key_normalizes_step1_and_step2_urls() {
        let u1 = "https://otakufilmes.org/encurtar/redirect.php?id=1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043";
        let u2 = "https://otakufilmes.org/encurtar/redirect.php?id=1B033E41B0148B5CD8A42E51253B2B94C57FB3DC4B6C5043&step=download&site=";
        assert!(is_supported_shortlink(u1));
        assert!(is_supported_shortlink(u2));
        assert_eq!(canonical_shortlink_key(u1), canonical_shortlink_key(u2));
    }

    #[test]
    fn instant_extract_decodes_gen2_base64_and_direct_magnets() {
        // "magnet:?xt=urn:btih:763dd35a09b4e2b150d7a3db6acacf04fa1a662c" in Base64
        let gen2 = "https://otakufilmes.org/encurtar/redirect.php?url=bWFnbmV0Oj94dD11cm46YnRpaDo3NjNkZDM1YTA5YjRlMmIxNTBkN2EzZGI2YWNhY2YwNGZhMWE2NjJj";
        let resolved = try_instant_extract(gen2).expect("should decode base64 magnet");
        assert_eq!(
            resolved,
            "magnet:?xt=urn:btih:763dd35a09b4e2b150d7a3db6acacf04fa1a662c"
        );
    }

    #[test]
    fn parses_gen3_central_ad_config_and_step2_form() {
        let html = r#"
        <html><body>
          <form method="GET" action="/encurtar/redirect.php" id="proceedForm">
            <input type="hidden" name="id" value="1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043">
            <input type="hidden" name="step" value="download">
            <input type="hidden" name="site" value="">
          </form>
          <script id="centralAdConfig" type="application/json">{"secure":true,"remainingSeconds":15,"nonce":"abc123nonce"}</script>
        </body></html>
        "#;
        let cfg = extract_central_ad_config(html).expect("config must parse");
        assert!(cfg.secure);
        assert_eq!(cfg.remaining_seconds, 15);
        assert_eq!(cfg.nonce, "abc123nonce");

        let step2 = build_step2_download_url(
            html,
            "https://otakufilmes.org/encurtar/redirect.php?id=1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043",
        )
        .expect("step2 url");
        assert_eq!(
            step2,
            "https://otakufilmes.org/encurtar/redirect.php?id=1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043&step=download&site="
        );
    }

    #[test]
    fn parses_gen1_soralink_payload_and_magnet_dn() {
        let sora_html = r#"
        <script>
        var item = {"token":"dG9rZW4xMjM\/abc","id":"99"};
        var soralink = {"soralink_z":"0920370e","soralink_ajaxurl":"https:\/\/otakufilmes.org\/wp-admin\/admin-ajax.php"};
        </script>
        "#;
        let (ajax, tok, act) =
            extract_soralink_payload(sora_html, "https://otakufilmes.org/?id=xyz")
                .expect("soralink payload");
        assert_eq!(ajax, "https://otakufilmes.org/wp-admin/admin-ajax.php");
        assert_eq!(tok, "dG9rZW4xMjM/abc");
        assert_eq!(act, "0920370e");

        let dn = extract_magnet_display_name(
            "magnet:?xt=urn:btih:ea68068d55d78185f06b66c8f0b4e234d0a6c525&dn=%5BErai-raws%5D%20Dark%20Machine%20-%2001",
        );
        assert_eq!(dn.as_deref(), Some("[Erai-raws] Dark Machine - 01"));
    }

    #[test]
    fn extracts_multiple_shortlinks_from_pasted_text() {
        let raw = "EP1: https://otakufilmes.org/encurtar/redirect.php?id=aaa111\nEP2: https://otakufilmes.org/encurtar/redirect.php?id=bbb222 e repetido https://otakufilmes.org/encurtar/redirect.php?id=aaa111&step=download";
        let list = extract_shortlinks_from_text(raw);
        assert_eq!(list.len(), 2);
    }

    #[tokio::test]
    #[ignore = "live network test against otakufilmes.org/encurtar/redirect.php"]
    async fn live_resolve_otakufilmes_gen3_link() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Arc::new(Mutex::new(
            CatalogStore::load_or_create(dir.path().join("cat.json")).expect("store"),
        ));
        let resolver = ShortlinkResolver::new().expect("resolver");
        let url = "https://otakufilmes.org/encurtar/redirect.php?id=1b033e41b0148b5cd8a42e51253b2b94c57fb3dc4b6c5043";

        let res = resolver
            .resolve(None, &store, url, Some("dark-machine::0::1080p"))
            .await
            .expect("live bypass must succeed");

        assert!(
            res.magnet_uri
                .starts_with("magnet:?xt=urn:btih:ea68068d55d78185f06b66c8f0b4e234d0a6c525")
        );
        assert!(!res.from_cache);

        // Second call must resolve in 0ms from persistent cache!
        let cached_res = resolver
            .resolve(None, &store, url, None)
            .await
            .expect("cached bypass must succeed");
        assert!(cached_res.from_cache);
        assert_eq!(cached_res.magnet_uri, res.magnet_uri);
    }
}

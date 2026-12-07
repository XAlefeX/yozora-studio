use chrono::Utc;
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Client;
use scraper::{ElementRef, Html, Selector};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;
use url::Url;

use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeDetail, AnimeSummary, DownloadFormatLink, EpisodeGroup, HeroSlide, HomeFeed, ScheduleDay,
};

pub const BASE_URL: &str = "https://darkmahou.io";

pub fn build_http_client() -> AppResult<Client> {
    let client = Client::builder()
        .user_agent("DarkMahouStudio/1.0 (+https://darkmahou.io; Windows Desktop)")
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(8)
        .gzip(true)
        .deflate(true)
        .build()?;
    Ok(client)
}

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector must be valid")
}

struct Selectors {
    card: Selector,
    anchor: Selector,
    img: Selector,
    score: Selector,
    episode: Selector,
    format: Selector,
    h3: Selector,
    p: Selector,
    slide: Selector,
    slide_h2: Selector,
    slide_meta_span: Selector,
    slide_p: Selector,
    slide_cover_link: Selector,
    home_section: Selector,
    section_heading: Selector,
    entry_title: Selector,
    alter: Selector,
    mal_link: Selector,
    thumb_img: Selector,
    og_image: Selector,
    entry_content: Selector,
    genres: Selector,
    dm_fact: Selector,
    dt: Selector,
    dd: Selector,
    numscore: Selector,
    download_group: Selector,
    download_title: Selector,
    download_hosts_a: Selector,
    related_section: Selector,
    schedule_day_heading: Selector,
}

fn selectors() -> &'static Selectors {
    static SEL: OnceLock<Selectors> = OnceLock::new();
    SEL.get_or_init(|| Selectors {
        card: sel("article.dm-card"),
        anchor: sel("a[href]"),
        img: sel("img"),
        score: sel(".dm-score"),
        episode: sel(".dm-episode"),
        format: sel(".dm-format"),
        h3: sel("h3"),
        p: sel("p"),
        slide: sel("section.dm-slideshow article.dm-slide"),
        slide_h2: sel("h2"),
        slide_meta_span: sel(".dm-feature-meta span"),
        slide_p: sel(".dm-feature-copy p"),
        slide_cover_link: sel("a.dm-feature-cover"),
        home_section: sel("section.dm-home-section"),
        section_heading: sel("h1, h2, h3"),
        entry_title: sel("h1.entry-title"),
        alter: sel("span.alter"),
        mal_link: sel("a.dm-mal-link"),
        thumb_img: sel(".thumb img"),
        og_image: sel("meta[property='og:image']"),
        entry_content: sel(".entry-content"),
        genres: sel(".genxed a"),
        dm_fact: sel(".dm-fact"),
        dt: sel("dt"),
        dd: sel("dd"),
        numscore: sel(".numscore"),
        download_group: sel("details.dm-download-group"),
        download_title: sel(".dm-download-title"),
        download_hosts_a: sel(".dm-hosts a[href]"),
        related_section: sel("section.dm-related"),
        schedule_day_heading: sel("main h2, .postbody h2, section h2"),
    })
}

pub fn extract_slug(raw_url: &str) -> String {
    let trimmed = raw_url.trim().trim_end_matches('/');
    if let Ok(parsed) = Url::parse(trimmed)
        && let Some(mut segments) = parsed.path_segments()
        && let Some(last) = segments.rfind(|s| !s.is_empty())
    {
        return last.to_string();
    }
    trimmed
        .rsplit('/')
        .find(|seg| !seg.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

pub fn slug_to_title(slug: &str) -> String {
    slug.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_text(el: ElementRef<'_>) -> String {
    el.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_score(raw: String) -> Option<String> {
    let s = raw.replace('★', "").trim().to_string();
    if s.is_empty() || s == "N/A" || s == "-" {
        None
    } else {
        Some(s)
    }
}

fn clean_download_label(raw: &str) -> String {
    raw.replace("(abre em nova aba)", "")
        .replace('↗', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn infer_codec_tag(label: &str) -> String {
    let upper = label.to_uppercase();
    if upper.contains("AV1") {
        "AV1".to_string()
    } else if upper.contains("HEVC") || upper.contains("X265") || upper.contains("H265") {
        "HEVC".to_string()
    } else if upper.contains("4K") || upper.contains("2160") {
        "4K".to_string()
    } else if upper.contains("1080") {
        "1080p".to_string()
    } else if upper.contains("720") {
        "720p".to_string()
    } else if upper.contains("BD") || upper.contains("BLURAY") {
        "Blu-ray".to_string()
    } else {
        "Torrent".to_string()
    }
}

pub fn parse_episode_number(title: &str) -> Option<u32> {
    match crate::episode_matcher::parse_torrent_release(title).kind {
        crate::episode_matcher::EpisodeKind::Single(ep) => Some(ep),
        _ => None,
    }
}

pub fn extract_mal_id(mal_url: &str) -> Option<u64> {
    let parsed = Url::parse(mal_url).ok()?;
    let mut segments = parsed.path_segments()?;
    while let Some(seg) = segments.next() {
        if seg == "anime"
            && let Some(id_seg) = segments.next()
            && let Ok(id) = id_seg.parse::<u64>()
        {
            return Some(id);
        }
    }
    None
}

fn parse_card(card: ElementRef<'_>) -> Option<AnimeSummary> {
    let s = selectors();
    let link = card.select(&s.anchor).next()?;
    let url = link.value().attr("href")?.trim().to_string();
    if url.is_empty() || url.contains("/blog/") {
        return None;
    }
    let slug = extract_slug(&url);
    if slug.is_empty() {
        return None;
    }

    let img = card.select(&s.img).next();
    let cover_url = img
        .and_then(|i| i.value().attr("src").or_else(|| i.value().attr("data-src")))
        .unwrap_or_default()
        .trim()
        .to_string();

    let title = card
        .select(&s.h3)
        .next()
        .map(clean_text)
        .filter(|t| !t.is_empty())
        .or_else(|| {
            img.and_then(|i| i.value().attr("alt"))
                .map(|a| a.trim().to_string())
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_else(|| slug_to_title(&slug));

    let score = card
        .select(&s.score)
        .next()
        .map(clean_text)
        .and_then(clean_score);
    let episode_badge = card
        .select(&s.episode)
        .next()
        .map(clean_text)
        .filter(|v| !v.is_empty());
    let format = card
        .select(&s.format)
        .next()
        .map(clean_text)
        .filter(|v| !v.is_empty());
    let status = card
        .select(&s.p)
        .next()
        .map(clean_text)
        .filter(|v| !v.is_empty());

    Some(AnimeSummary {
        slug,
        url,
        title,
        cover_url,
        score,
        episode_badge,
        format,
        status,
        is_new: false,
        mal_id: None,
        alt_titles: Vec::new(),
        last_mod: None,
    })
}

pub fn parse_card_list_html(html: &str) -> Vec<AnimeSummary> {
    let doc = Html::parse_document(html);
    let s = selectors();
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for card in doc.select(&s.card) {
        if let Some(summary) = parse_card(card)
            && seen.insert(summary.slug.clone())
        {
            items.push(summary);
        }
    }
    items
}

pub fn parse_home_html(html: &str) -> HomeFeed {
    let doc = Html::parse_document(html);
    let s = selectors();

    let mut slides = Vec::new();
    for slide in doc.select(&s.slide) {
        let cover_a = slide.select(&s.slide_cover_link).next();
        let url = cover_a
            .and_then(|a| a.value().attr("href"))
            .or_else(|| {
                slide
                    .select(&s.anchor)
                    .next()
                    .and_then(|a| a.value().attr("href"))
            })
            .unwrap_or_default()
            .split('#')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        if url.is_empty() {
            continue;
        }
        let slug = extract_slug(&url);
        let title = slide
            .select(&s.slide_h2)
            .next()
            .map(clean_text)
            .unwrap_or_else(|| slug_to_title(&slug));
        let cover_url = slide
            .select(&s.img)
            .next()
            .and_then(|i| i.value().attr("src").or_else(|| i.value().attr("data-src")))
            .unwrap_or_default()
            .to_string();
        let blurb = slide
            .select(&s.slide_p)
            .next()
            .map(clean_text)
            .unwrap_or_default();

        let mut status = None;
        let mut score = None;
        for span in slide.select(&s.slide_meta_span) {
            let txt = clean_text(span);
            if txt.contains('★') {
                score = clean_score(txt);
            } else if !txt.is_empty() && status.is_none() {
                status = Some(txt);
            }
        }

        slides.push(HeroSlide {
            slug,
            url,
            title,
            status,
            score,
            blurb,
            cover_url,
        });
    }

    let mut latest_releases = Vec::new();
    let mut new_animes = Vec::new();
    let mut new_movies = Vec::new();
    let mut recommendations = Vec::new();

    for section in doc.select(&s.home_section) {
        let heading = section
            .select(&s.section_heading)
            .next()
            .map(clean_text)
            .unwrap_or_default()
            .to_lowercase();

        let mut cards = Vec::new();
        let mut seen = HashSet::new();
        for card in section.select(&s.card) {
            if let Some(summary) = parse_card(card)
                && seen.insert(summary.slug.clone())
            {
                cards.push(summary);
            }
        }

        if heading.contains("últimos")
            || heading.contains("ultimos")
            || heading.contains("lançamento")
        {
            latest_releases = cards;
        } else if heading.contains("novos animes") {
            new_animes = cards;
        } else if heading.contains("novos filmes") || heading.contains("filmes") {
            new_movies = cards;
        } else if heading.contains("recomenda") {
            recommendations = cards;
        } else if latest_releases.is_empty() && !cards.is_empty() {
            latest_releases = cards;
        }
    }

    HomeFeed {
        slides,
        latest_releases,
        new_animes,
        new_movies,
        recommendations,
        fetched_at: Utc::now().to_rfc3339(),
    }
}

pub fn parse_schedule_html(html: &str) -> Vec<ScheduleDay> {
    let doc = Html::parse_document(html);
    let s = selectors();
    let days_order = [
        "Segunda-feira",
        "Terça-feira",
        "Quarta-feira",
        "Quinta-feira",
        "Sexta-feira",
        "Sábado",
        "Domingo",
    ];

    let mut result = Vec::new();
    for heading in doc.select(&s.schedule_day_heading) {
        let text = clean_text(heading);
        let Some(&canonical_day) = days_order.iter().find(|&&d| {
            text.eq_ignore_ascii_case(d) || text.to_lowercase().contains(&d.to_lowercase())
        }) else {
            continue;
        };

        let mut items = Vec::new();
        let mut seen = HashSet::new();
        if let Some(parent) = heading.parent().and_then(ElementRef::wrap) {
            for card in parent.select(&s.card) {
                if let Some(summary) = parse_card(card)
                    && seen.insert(summary.slug.clone())
                {
                    items.push(summary);
                }
            }
        }
        if !items.is_empty() {
            result.push(ScheduleDay {
                day: canonical_day.to_string(),
                items,
            });
        }
    }

    if result.is_empty() {
        let all = parse_card_list_html(html);
        if !all.is_empty() {
            result.push(ScheduleDay {
                day: "Lançamentos da Semana".to_string(),
                items: all,
            });
        }
    }
    result
}

pub fn parse_anime_detail_html(html: &str, url: &str) -> AppResult<AnimeDetail> {
    let doc = Html::parse_document(html);
    let s = selectors();
    let slug = extract_slug(url);

    let title = doc
        .select(&s.entry_title)
        .next()
        .map(clean_text)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AppError::Parse(format!("missing anime title on {url}")))?;

    let alt_titles: Vec<String> = doc
        .select(&s.alter)
        .next()
        .map(clean_text)
        .unwrap_or_default()
        .split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect();

    let mal_url = doc
        .select(&s.mal_link)
        .next()
        .and_then(|a| a.value().attr("href"))
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());

    let mal_id = mal_url.as_deref().and_then(extract_mal_id);

    let cover_url = doc
        .select(&s.thumb_img)
        .next()
        .and_then(|i| i.value().attr("src").or_else(|| i.value().attr("data-src")))
        .or_else(|| {
            doc.select(&s.og_image)
                .next()
                .and_then(|m| m.value().attr("content"))
        })
        .unwrap_or_default()
        .trim()
        .to_string();

    let synopsis = doc
        .select(&s.entry_content)
        .next()
        .map(|content| {
            let paragraphs: Vec<String> = content
                .select(&s.p)
                .map(clean_text)
                .filter(|p| !p.is_empty())
                .collect();
            if paragraphs.is_empty() {
                clean_text(content)
            } else {
                paragraphs.join("\n\n")
            }
        })
        .unwrap_or_default();

    let score = doc
        .select(&s.numscore)
        .next()
        .map(clean_text)
        .and_then(clean_score);

    let mut status = None;
    let mut format = None;
    let mut studio = None;
    let mut season = None;
    let mut total_episodes = None;
    let mut duration = None;
    let mut premiered = None;
    let mut subtitles = None;

    for fact in doc.select(&s.dm_fact) {
        let key = fact
            .select(&s.dt)
            .next()
            .map(clean_text)
            .unwrap_or_default()
            .to_lowercase();
        let val = fact
            .select(&s.dd)
            .next()
            .map(clean_text)
            .filter(|v| !v.is_empty());
        match key.as_str() {
            "status" => status = val,
            "formato" => format = val,
            "estúdio" | "estudio" => studio = val,
            "temporada" => season = val,
            "episódios" | "episodios" => total_episodes = val,
            "duração" | "duracao" => duration = val,
            "estreia" => premiered = val,
            "legendas" => subtitles = val,
            _ => {}
        }
    }

    let mut seen_genres = HashSet::new();
    let genres: Vec<String> = doc
        .select(&s.genres)
        .map(clean_text)
        .filter(|g| !g.is_empty() && seen_genres.insert(g.to_lowercase()))
        .collect();

    let mut episodes = Vec::new();
    for (idx, group) in doc.select(&s.download_group).enumerate() {
        let ep_title = group
            .select(&s.download_title)
            .next()
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Grupo {}", idx + 1));

        let episode_number = parse_episode_number(&ep_title);
        let mut links = Vec::new();
        for (link_idx, a) in group.select(&s.download_hosts_a).enumerate() {
            let href = match a.value().attr("href") {
                Some(h) if !h.trim().is_empty() => h.trim().to_string(),
                _ => continue,
            };
            let label = clean_download_label(&clean_text(a));
            let label = if label.is_empty() {
                format!("Download {}", link_idx + 1)
            } else {
                label
            };
            let codec_tag = infer_codec_tag(&label);
            let is_magnet = href.to_lowercase().starts_with("magnet:");
            let is_shortlink = crate::bypasser::is_supported_shortlink(&href);
            let saved_magnet = if is_magnet {
                Some(href.clone())
            } else {
                crate::bypasser::try_instant_extract(&href)
            };
            let link_id = format!("{}::{}::{}", slug, idx, label.to_lowercase());
            links.push(DownloadFormatLink {
                link_id,
                label,
                codec_tag,
                url: href,
                is_magnet,
                is_shortlink,
                saved_magnet,
            });
        }
        if !links.is_empty() {
            episodes.push(EpisodeGroup {
                title: ep_title,
                episode_number,
                links,
            });
        }
    }

    let mut recommendations = Vec::new();
    if let Some(rel) = doc.select(&s.related_section).next() {
        let mut seen = HashSet::new();
        for card in rel.select(&s.card) {
            if let Some(summary) = parse_card(card)
                && summary.slug != slug
                && seen.insert(summary.slug.clone())
            {
                recommendations.push(summary);
            }
        }
    }

    let native_title = alt_titles
        .iter()
        .find(|t| t.chars().any(|c| ('\u{3040}'..='\u{9FFF}').contains(&c)))
        .cloned();

    let english_title = alt_titles
        .iter()
        .find(|t| {
            !t.eq_ignore_ascii_case(&title)
                && !t.chars().any(|c| ('\u{3040}'..='\u{9FFF}').contains(&c))
        })
        .cloned();

    Ok(AnimeDetail {
        slug,
        url: url.to_string(),
        title,
        alt_titles,
        english_title,
        native_title,
        mal_id,
        mal_url,
        cover_url,
        synopsis,
        score,
        status,
        format,
        studio,
        season,
        total_episodes,
        duration,
        premiered,
        subtitles,
        genres,
        episodes,
        recommendations,
        updated_at: Utc::now().to_rfc3339(),
    })
}

pub fn parse_sitemap_index_xml(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut locs = Vec::new();
    let mut in_loc = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.name().as_ref().ends_with(b"loc") => in_loc = true,
            Ok(Event::Text(t)) if in_loc => {
                if let Ok(text) = t.unescape() {
                    let s = text.trim().to_string();
                    if s.contains("post-sitemap") {
                        locs.push(s);
                    }
                }
            }
            Ok(Event::End(e)) if e.name().as_ref().ends_with(b"loc") => in_loc = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    locs
}

pub fn parse_post_sitemap_xml(xml: &str) -> Vec<AnimeSummary> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut items = Vec::new();
    let mut in_url = false;
    let mut current_tag = String::new();
    let mut loc = String::new();
    let mut lastmod = String::new();
    let mut image_loc = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "url" {
                    in_url = true;
                    loc.clear();
                    lastmod.clear();
                    image_loc.clear();
                } else if in_url {
                    current_tag = name;
                }
            }
            Ok(Event::Text(t)) if in_url => {
                if let Ok(text) = t.unescape() {
                    let val = text.trim();
                    match current_tag.as_str() {
                        "loc" => loc = val.to_string(),
                        "lastmod" => lastmod = val.to_string(),
                        "image:loc" if image_loc.is_empty() => {
                            image_loc = val.to_string();
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "url" && in_url {
                    in_url = false;
                    if loc.starts_with(BASE_URL)
                        && loc.trim_end_matches('/') != BASE_URL
                        && !loc.contains("/blog/")
                    {
                        let slug = extract_slug(&loc);
                        if !slug.is_empty() {
                            items.push(AnimeSummary {
                                title: slug_to_title(&slug),
                                slug,
                                url: loc.clone(),
                                cover_url: image_loc.clone(),
                                score: None,
                                episode_badge: None,
                                format: None,
                                status: None,
                                is_new: false,
                                mal_id: None,
                                alt_titles: Vec::new(),
                                last_mod: if lastmod.is_empty() {
                                    None
                                } else {
                                    Some(lastmod.clone())
                                },
                            });
                        }
                    }
                } else if current_tag == name {
                    current_tag.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    items
}

pub async fn fetch_text(client: &Client, url: &str) -> AppResult<String> {
    let mut attempt = 0u32;
    loop {
        let res = client.get(url).send().await;
        match res {
            Ok(resp) if resp.status().is_success() => return Ok(resp.text().await?),
            Ok(resp)
                if (resp.status().as_u16() == 429 || resp.status().is_server_error())
                    && attempt < 2 =>
            {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
            }
            Ok(resp) => {
                return Err(AppError::Parse(format!(
                    "unexpected status {} for {}",
                    resp.status(),
                    url
                )));
            }
            Err(_err) if attempt < 2 => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
            }
            Err(err) => return Err(AppError::Http(err)),
        }
    }
}

pub async fn fetch_home_feed(client: &Client) -> AppResult<HomeFeed> {
    let html = fetch_text(client, BASE_URL).await?;
    Ok(parse_home_html(&html))
}

pub async fn fetch_ongoing(client: &Client) -> AppResult<Vec<AnimeSummary>> {
    let html = fetch_text(client, &format!("{BASE_URL}/?dm_catalog=ongoing")).await?;
    Ok(parse_card_list_html(&html))
}

pub async fn fetch_popular(client: &Client) -> AppResult<Vec<AnimeSummary>> {
    let html = fetch_text(client, &format!("{BASE_URL}/animes-populares/")).await?;
    Ok(parse_card_list_html(&html))
}

pub async fn fetch_schedule(client: &Client) -> AppResult<Vec<ScheduleDay>> {
    let html = fetch_text(client, &format!("{BASE_URL}/lancamentos/")).await?;
    Ok(parse_schedule_html(&html))
}

pub async fn fetch_site_search(client: &Client, query: &str) -> AppResult<Vec<AnimeSummary>> {
    let mut url = Url::parse(BASE_URL)?;
    url.query_pairs_mut().append_pair("s", query.trim());
    let html = fetch_text(client, url.as_str()).await?;
    Ok(parse_card_list_html(&html))
}

pub async fn fetch_anime_detail(client: &Client, slug_or_url: &str) -> AppResult<AnimeDetail> {
    let url = if slug_or_url.starts_with("http://") || slug_or_url.starts_with("https://") {
        slug_or_url.to_string()
    } else {
        format!("{BASE_URL}/{}/", slug_or_url.trim_matches('/'))
    };
    let html = fetch_text(client, &url).await?;
    parse_anime_detail_html(&html, &url)
}

pub async fn fetch_all_sitemap_entries(client: &Client) -> AppResult<Vec<AnimeSummary>> {
    let index_xml = fetch_text(client, &format!("{BASE_URL}/sitemap_index.xml")).await?;
    let sitemap_urls = parse_sitemap_index_xml(&index_xml);

    let futures = sitemap_urls.into_iter().map(|sm_url| async move {
        match fetch_text(client, &sm_url).await {
            Ok(xml) => parse_post_sitemap_xml(&xml),
            Err(_) => Vec::new(),
        }
    });

    let batches = futures::future::join_all(futures).await;
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for batch in batches {
        for item in batch {
            if seen.insert(item.slug.clone()) {
                all.push(item);
            }
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CARD_HTML: &str = r#"
    <section class="dm-latest dm-home-section">
      <h2>Últimos lançamentos</h2>
      <div class="dm-grid">
        <article class="dm-card">
          <a href="https://darkmahou.io/sora-wa-akai-kawa-no-hotori/">
            <div class="dm-poster">
              <img src="https://darkmahou.io/wp-content/uploads/dm-optimized/poster-460.webp" alt="Sora wa Akai Kawa no Hotori">
              <span class="dm-score">★ 5.67</span>
              <span class="dm-episode">EP 22</span>
              <span class="dm-format">TV</span>
            </div>
            <h3>Sora wa Akai Kawa no Hotori</h3>
            <p>Em lançamento</p>
          </a>
        </article>
      </div>
    </section>
    "#;

    const SAMPLE_DETAIL_HTML: &str = r#"
    <html><body>
      <div class="thumb"><img src="https://darkmahou.io/wp-content/uploads/poster.webp"></div>
      <a class="dm-mal-link" href="https://myanimelist.net/anime/63489">MAL</a>
      <h1 class="entry-title">Sora wa Akai Kawa no Hotori</h1>
      <span class="alter">Red River, Anatolia Story, 天は赤い河のほとり</span>
      <div class="numscore">8.82</div>
      <div class="entry-content"><p>Yuri viaja no tempo para a antiga Anatólia.</p></div>
      <div class="genxed"><a href="/tag/action/">Ação</a><a href="/tag/romance/">Romance</a></div>
      <dl class="dm-facts-grid">
        <div class="dm-fact"><dt>Status</dt><dd>Em lançamento</dd></div>
        <div class="dm-fact"><dt>Estúdio</dt><dd>Tatsunoko Production</dd></div>
        <div class="dm-fact"><dt>Episódios</dt><dd>24</dd></div>
      </dl>
      <div class="dm-download-box">
        <details class="dm-download-group">
          <summary><span class="dm-download-title">Episódio 01</span></summary>
          <div class="dm-hosts">
            <a href="https://otakufilmes.org/encurtar/redirect.php?id=abc">1080p HEVC↗(abre em nova aba)</a>
            <a href="https://otakufilmes.org/encurtar/redirect.php?id=def">1080p↗(abre em nova aba)</a>
            <a href="magnet:?xt=urn:btih:1234567890">1080p AV1</a>
          </div>
        </details>
      </div>
    </body></html>
    "#;

    #[test]
    fn parse_home_should_extract_cards_and_metadata() {
        let feed = parse_home_html(SAMPLE_CARD_HTML);
        assert_eq!(feed.latest_releases.len(), 1);
        let item = &feed.latest_releases[0];
        assert_eq!(item.slug, "sora-wa-akai-kawa-no-hotori");
        assert_eq!(item.title, "Sora wa Akai Kawa no Hotori");
        assert_eq!(item.score.as_deref(), Some("5.67"));
        assert_eq!(item.episode_badge.as_deref(), Some("EP 22"));
        assert_eq!(item.format.as_deref(), Some("TV"));
        assert_eq!(item.status.as_deref(), Some("Em lançamento"));
    }

    #[test]
    fn parse_detail_should_extract_mal_alt_titles_and_format_buttons() {
        let detail = parse_anime_detail_html(
            SAMPLE_DETAIL_HTML,
            "https://darkmahou.io/sora-wa-akai-kawa-no-hotori/",
        )
        .expect("detail HTML should parse");
        assert_eq!(detail.mal_id, Some(63489));
        assert_eq!(detail.english_title.as_deref(), Some("Red River"));
        assert_eq!(detail.native_title.as_deref(), Some("天は赤い河のほとり"));
        assert_eq!(detail.studio.as_deref(), Some("Tatsunoko Production"));
        assert_eq!(detail.genres, vec!["Ação", "Romance"]);
        assert_eq!(detail.episodes.len(), 1);
        assert_eq!(detail.episodes[0].episode_number, Some(1));
        assert_eq!(detail.episodes[0].links.len(), 3);
        assert_eq!(detail.episodes[0].links[0].label, "1080p HEVC");
        assert_eq!(detail.episodes[0].links[0].codec_tag, "HEVC");
        assert!(!detail.episodes[0].links[0].is_magnet);
        assert!(detail.episodes[0].links[2].is_magnet);
    }

    #[test]
    fn parse_sitemap_xml_should_extract_entries_and_covers() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:image="http://www.google.com/schemas/sitemap-image/1.1">
          <url>
            <loc>https://darkmahou.io/sword-art-online/</loc>
            <lastmod>2026-11-11T19:10:02+00:00</lastmod>
            <image:image><image:loc>https://darkmahou.io/wp-content/uploads/sao.jpg</image:loc></image:image>
          </url>
        </urlset>"#;
        let items = parse_post_sitemap_xml(xml);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].slug, "sword-art-online");
        assert_eq!(items[0].title, "Sword Art Online");
        assert_eq!(
            items[0].cover_url,
            "https://darkmahou.io/wp-content/uploads/sao.jpg"
        );
    }

    #[tokio::test]
    #[ignore = "live network integration test against darkmahou.io and MyAnimeList/AniList"]
    async fn live_end_to_end_scrape_and_bilingual_mal_match() {
        let client = build_http_client().expect("http client");

        let home = fetch_home_feed(&client).await.expect("home feed");
        assert!(
            !home.latest_releases.is_empty(),
            "latest_releases should not be empty"
        );
        assert!(!home.slides.is_empty(), "hero slides should not be empty");

        let detail = fetch_anime_detail(&client, "sora-wa-akai-kawa-no-hotori")
            .await
            .expect("detail page");
        assert_eq!(detail.mal_id, Some(63489));
        assert!(!detail.episodes.is_empty(), "episodes should be parsed");
        assert!(
            detail.episodes[0]
                .links
                .iter()
                .any(|l| l.label.contains("1080p")),
            "expected 1080p format link"
        );

        let mal_matches = crate::mal::resolve_bilingual_titles(&client, "Red River").await;
        assert!(
            mal_matches.iter().any(|m| m.mal_id == 63489),
            "MAL/AniList should resolve Red River -> MAL #63489"
        );
        let terms = crate::mal::expand_search_terms("Red River", &mal_matches);
        let site_hits = fetch_site_search(&client, &terms[1])
            .await
            .expect("site search");
        assert!(
            site_hits
                .iter()
                .any(|a| a.slug == "sora-wa-akai-kawa-no-hotori"),
            "bilingual expanded search should find Sora wa Akai Kawa no Hotori on darkmahou.io"
        );
    }
}

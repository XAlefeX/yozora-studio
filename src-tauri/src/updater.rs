//! Atualização automática via GitHub Releases (XAlefeX/yozora-studio).
//! A release traz `manifest.json` (arquivos + SHA-256) e cada arquivo como
//! `.zip` individual: o app baixa só o que mudou, confere o hash, renomeia os
//! arquivos em uso para `*.old.*`, troca e reinicia.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::app_settings::AppSettingsStore;
use crate::commands::AppState;

pub const REPO: &str = "XAlefeX/yozora-studio";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogSection {
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub name: String,
    pub sha256: String,
    pub size: u64,
    /// Nome do asset `.zip` na release que contém este arquivo.
    pub asset: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub version: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

/// Ordem semver: `2.1.0-beta.1` < `2.1.0` < `2.1.1`. Aceita prefixo `v`.
pub fn cmp_versions(a: &str, b: &str) -> Ordering {
    fn parse(s: &str) -> (Vec<u64>, Vec<String>) {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let s = s.split('+').next().unwrap_or("");
        let (core, pre) = s.split_once('-').unwrap_or((s, ""));
        let mut nums: Vec<u64> = core.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        nums.resize(3, 0);
        let pre = if pre.is_empty() { Vec::new() } else { pre.split('.').map(str::to_string).collect() };
        (nums, pre)
    }
    let ((an, ap), (bn, bp)) = (parse(a), parse(b));
    an.cmp(&bn).then_with(|| match (ap.is_empty(), bp.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => {
            for (x, y) in ap.iter().zip(bp.iter()) {
                let o = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(i), Ok(j)) => i.cmp(&j),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            ap.len().cmp(&bp.len())
        }
    })
}

/// Seções `### Título` do corpo da release com os itens `- ...` de cada uma.
pub fn parse_changelog_sections(body: &str) -> Vec<ChangelogSection> {
    let mut out = Vec::new();
    let mut cur: Option<ChangelogSection> = None;
    let flush = |cur: &mut Option<ChangelogSection>, out: &mut Vec<ChangelogSection>| {
        if let Some(c) = cur.take()
            && !c.items.is_empty()
        {
            out.push(c);
        }
    };
    for line in body.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix("##") {
            flush(&mut cur, &mut out);
            cur = Some(ChangelogSection { title: h.trim_start_matches('#').trim().to_string(), items: Vec::new() });
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* "))
            && let Some(c) = cur.as_mut()
        {
            c.items.push(item.trim().to_string());
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// Release mais nova que `current` (sem rascunhos; beta só se `beta`).
pub fn pick_update<'a>(releases: &'a [GhRelease], current: &str, beta: bool) -> Option<&'a GhRelease> {
    releases
        .iter()
        .filter(|r| !r.draft && (beta || !r.prerelease) && cmp_versions(&r.tag_name, current) == Ordering::Greater)
        .max_by(|a, b| cmp_versions(&a.tag_name, &b.tag_name))
}

/// SHA-256 (hex minúsculo) de um arquivo, lendo em blocos.
pub fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher).ok()?;
    Some(format!("{:x}", hasher.finalize()))
}

/// Plano B sem limite de API: lê o feed `releases.atom` do GitHub.
pub fn parse_releases_atom(xml: &str) -> Vec<GhRelease> {
    fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
        let i = s.find(a)? + a.len();
        let j = s[i..].find(b)? + i;
        Some(&s[i..j])
    }
    fn unescape(s: &str) -> String {
        s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
    }
    /// HTML da release → markdown simples (### título, - item).
    fn html_to_md(html: &str) -> String {
        let marked = html
            .replace("<h1>", "\n### ")
            .replace("<h2>", "\n### ")
            .replace("<h3>", "\n### ")
            .replace("<li>", "\n- ")
            .replace("<br>", "\n")
            .replace("</p>", "\n");
        let mut out = String::with_capacity(marked.len());
        let mut in_tag = false;
        for c in marked.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => out.push(c),
                _ => {}
            }
        }
        unescape(&out)
    }
    xml.split("<entry>")
        .skip(1)
        .filter_map(|entry| {
            let href = between(entry, "rel=\"alternate\" type=\"text/html\" href=\"", "\"")?;
            let tag = href.rsplit('/').next()?.to_string();
            let content = between(entry, "<content type=\"html\">", "</content>").unwrap_or("");
            Some(GhRelease {
                prerelease: tag.contains('-'),
                tag_name: tag,
                name: between(entry, "<title>", "</title>").map(unescape),
                body: Some(html_to_md(&unescape(content))),
                draft: false,
                published_at: between(entry, "<updated>", "</updated>").map(str::to_string),
                html_url: href.to_string(),
                assets: Vec::new(),
            })
        })
        .collect()
}

/// Arquivos do manifesto que faltam ou têm hash diferente em `dir`.
pub fn plan_file_updates(manifest: &UpdateManifest, dir: &Path) -> Vec<ManifestFile> {
    manifest
        .files
        .iter()
        .filter(|f| sha256_file(&dir.join(&f.name)).as_deref() != Some(f.sha256.to_ascii_lowercase().as_str()))
        .cloned()
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub name: String,
    pub published_at: String,
    pub notes: String,
    pub sections: Vec<ChangelogSection>,
    pub html_url: String,
    pub prerelease: bool,
    pub assets: Vec<GhAsset>,
    /// Tamanho do zip completo (referência; o app baixa só o que mudou).
    pub full_size: u64,
}

fn to_info(r: &GhRelease) -> UpdateInfo {
    let notes = r.body.clone().unwrap_or_default();
    UpdateInfo {
        version: r.tag_name.trim_start_matches(['v', 'V']).to_string(),
        name: r.name.clone().unwrap_or_else(|| r.tag_name.clone()),
        published_at: r.published_at.clone().unwrap_or_default(),
        sections: parse_changelog_sections(&notes),
        notes,
        html_url: r.html_url.clone(),
        prerelease: r.prerelease,
        full_size: r.assets.iter().filter(|a| a.name.ends_with("-win-x64.zip")).map(|a| a.size).sum(),
        assets: r.assets.clone(),
    }
}

fn gh(http: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    http.get(url)
        .header("User-Agent", format!("Yozora-Anime/{CURRENT_VERSION}"))
        .header("Accept", "application/vnd.github+json")
}

async fn fetch_api_releases(http: &reqwest::Client) -> Result<Vec<GhRelease>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=15");
    gh(http, &url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GitHub: {e}"))?
        .json()
        .await
        .map_err(|e| format!("GitHub: {e}"))
}

async fn fetch_atom_releases(http: &reqwest::Client) -> Result<Vec<GhRelease>, String> {
    let url = format!("https://github.com/{REPO}/releases.atom");
    let xml = http
        .get(&url)
        .header("User-Agent", format!("Yozora-Anime/{CURRENT_VERSION}"))
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GitHub: {e}"))?
        .text()
        .await
        .map_err(|e| format!("GitHub: {e}"))?;
    Ok(parse_releases_atom(&xml))
}

/// Procura versão nova. A API do GitHub tem limite por IP (60/h sem login, e IP
/// compartilhado é comum); se ela recusar, usa o feed Atom, que não tem esse limite.
pub async fn check(http: &reqwest::Client, beta: bool) -> Result<Option<UpdateInfo>, String> {
    let releases = match fetch_api_releases(http).await {
        Ok(r) => r,
        Err(api_err) => fetch_atom_releases(http)
            .await
            .map_err(|atom_err| format!("{api_err} / {atom_err}"))?,
    };
    Ok(pick_update(&releases, CURRENT_VERSION, beta).map(to_info))
}

/// Asset da release; sem lista (feed Atom), monta o link direto de download.
fn asset_for(info: &UpdateInfo, name: &str) -> GhAsset {
    info.assets.iter().find(|a| a.name == name).cloned().unwrap_or_else(|| GhAsset {
        name: name.to_string(),
        browser_download_url: format!("https://github.com/{REPO}/releases/download/v{}/{name}", info.version),
        size: 0,
    })
}

fn old_name(p: &Path) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    match p.extension() {
        Some(ext) => p.with_file_name(format!("{stem}.old.{}", ext.to_string_lossy())),
        None => p.with_file_name(format!("{stem}.old")),
    }
}

/// Staging da atualização e lista das sobras `.old` que a própria atualização criou.
const STAGING_DIR: &str = ".yozora-update";
const OLD_FILES_LIST: &str = ".yozora-update-old.txt";

/// Nome simples de arquivo: sem pasta, sem unidade, sem `..`.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// Troca os arquivos: o atual vira `X.old.ext` (o Windows deixa renomear exe/dll
/// em uso) e o novo entra no lugar. Cada `.old` criado vai para a lista que a
/// limpeza da próxima abertura consome.
fn swap_in_files(dir: &Path, staging: &Path, names: &[String]) -> Result<(), String> {
    let mut olds = Vec::new();
    let result = names.iter().try_for_each(|name| {
        let target = dir.join(name);
        if target.exists() {
            let old = old_name(&target);
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&target, &old).map_err(|e| format!("trocar {name}: {e}"))?;
            if let Some(n) = old.file_name() {
                olds.push(n.to_string_lossy().into_owned());
            }
        }
        std::fs::rename(staging.join(name), &target).map_err(|e| format!("instalar {name}: {e}"))
    });
    record_old_files(dir, &olds);
    result
}

fn record_old_files(dir: &Path, names: &[String]) {
    use std::io::Write;
    if names.is_empty() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(OLD_FILES_LIST)) {
        for n in names {
            let _ = writeln!(f, "{n}");
        }
    }
}

/// Apaga só as sobras que a atualização anotou e a pasta de staging. Nunca varre
/// a pasta: o exe portátil pode estar na Área de Trabalho ou em Downloads.
pub fn cleanup_old_files(dir: &Path) {
    let list = dir.join(OLD_FILES_LIST);
    if let Ok(text) = std::fs::read_to_string(&list) {
        let mut pending = Vec::new();
        for name in text.lines().map(str::trim) {
            if !is_plain_file_name(name) || !name.to_ascii_lowercase().contains(".old") {
                continue;
            }
            let path = dir.join(name);
            if std::fs::remove_file(&path).is_err() && path.exists() {
                pending.push(name); // ainda em uso: tenta de novo na próxima abertura
            }
        }
        if pending.is_empty() {
            let _ = std::fs::remove_file(&list);
        } else {
            let _ = std::fs::write(&list, pending.join("\n") + "\n");
        }
    }
    let _ = std::fs::remove_dir_all(dir.join(STAGING_DIR));
}

/// Novo processo depois da atualização: espera o antigo sair (instância única).
pub fn wait_for_previous_instance() {
    let args: Vec<String> = std::env::args().collect();
    let Some(pid) = args
        .iter()
        .position(|a| a == "--wait-pid")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok())
    else {
        return;
    };
    #[cfg(windows)]
    // SAFETY: handle aberto aqui e fechado logo depois; PID vem do próprio app.
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 15_000);
            CloseHandle(h);
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

async fn download_to(
    app: &AppHandle,
    http: &reqwest::Client,
    asset: &GhAsset,
    dest: &Path,
    file: &str,
) -> Result<(), String> {
    use std::io::Write;
    let mut resp = gh(http, &asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("download {}: {e}", asset.name))?;
    let total = resp.content_length().unwrap_or(asset.size);
    let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut received = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        let _ = app.emit("update-progress", serde_json::json!({ "file": file, "received": received, "total": total }));
    }
    Ok(())
}

fn extract_single(zip_path: &Path, name: &str, dest: &Path) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut entry = match archive.index_for_name(name) {
        Some(i) => archive.by_index(i),
        None => archive.by_index(0),
    }
    .map_err(|e| e.to_string())?;
    let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    Ok(())
}

/// SIM: baixa só o que mudou, confere o SHA-256, troca os arquivos e reinicia.
pub async fn install(app: &AppHandle, http: &reqwest::Client, info: &UpdateInfo) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("A atualização automática só funciona no Yozora de release (.exe).".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("pasta do app desconhecida")?.to_path_buf();
    let manifest_asset = asset_for(info, "manifest.json");
    let manifest: UpdateManifest = gh(http, &manifest_asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("manifest: {e}"))?
        .json()
        .await
        .map_err(|e| format!("manifest: {e}"))?;
    if cmp_versions(&manifest.version, &info.version) != Ordering::Equal {
        return Err("manifest.json não bate com a versão da release.".into());
    }
    let plan = {
        let (m, d) = (manifest.clone(), dir.clone());
        tokio::task::spawn_blocking(move || plan_file_updates(&m, &d)).await.map_err(|e| e.to_string())?
    };
    let staging = dir.join(STAGING_DIR);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for f in &plan {
        let asset = asset_for(info, &f.asset);
        let zip_path = staging.join(&asset.name);
        download_to(app, http, &asset, &zip_path, &f.name).await?;
        let (zp, name, dest) = (zip_path.clone(), f.name.clone(), staging.join(&f.name));
        tokio::task::spawn_blocking(move || extract_single(&zp, &name, &dest))
            .await
            .map_err(|e| e.to_string())??;
        if sha256_file(&staging.join(&f.name)).as_deref() != Some(f.sha256.to_ascii_lowercase().as_str()) {
            return Err(format!("{} veio corrompido (SHA-256 diferente). Nada foi trocado.", f.name));
        }
    }
    let names: Vec<String> = plan.iter().map(|f| f.name.clone()).collect();
    swap_in_files(&dir, &staging, &names)?;
    let _ = std::fs::remove_dir_all(&staging);
    let _ = app
        .state::<AppSettingsStore>()
        .update(&serde_json::json!({ "lastUpdateNotes": serde_json::to_value(info).unwrap_or_default() }));
    crate::logging::write("INFO", &format!("atualizado para {} ({} arquivo(s))", info.version, plan.len()));
    std::process::Command::new(&exe)
        .args(["--updated", "--wait-pid", &std::process::id().to_string()])
        .spawn()
        .map_err(|e| format!("reiniciar: {e}"))?;
    crate::tray::QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn update_check(core: State<'_, AppState>, settings: State<'_, AppSettingsStore>) -> Result<Option<UpdateInfo>, String> {
    check(&core.http, settings.get().update_channel == "beta").await
}

#[tauri::command]
pub async fn update_install(app: AppHandle, core: State<'_, AppState>, info: UpdateInfo) -> Result<(), String> {
    install(&app, &core.http, &info).await
}

/// Notas da versão recém-instalada (uma vez só).
#[tauri::command]
pub fn update_take_notes(settings: State<'_, AppSettingsStore>) -> Option<serde_json::Value> {
    let notes = settings.get().last_update_notes;
    if notes.is_some() {
        let _ = settings.update(&serde_json::json!({ "lastUpdateNotes": null }));
    }
    notes
}

#[tauri::command]
pub fn app_version() -> String {
    CURRENT_VERSION.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn cleanup_only_removes_files_the_updater_renamed() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(app.join(".yozora-update")).unwrap();
        std::fs::write(app.join("Yozora Anime.old.exe"), b"antigo").unwrap();
        // Arquivos do usuário na mesma pasta (ex.: exe largado na Área de Trabalho).
        std::fs::write(app.join("fotos.old.zip"), b"usuario").unwrap();
        std::fs::write(app.join("notas.old"), b"usuario").unwrap();
        std::fs::write(root.path().join("fora.old.txt"), b"usuario").unwrap();
        std::fs::write(
            app.join(".yozora-update-old.txt"),
            "Yozora Anime.old.exe\n..\\fora.old.txt\n../fora.old.txt\n\n",
        )
        .unwrap();

        cleanup_old_files(&app);

        assert!(!app.join("Yozora Anime.old.exe").exists(), "sobra da atualização deve sair");
        assert!(app.join("fotos.old.zip").exists(), "arquivo do usuário não pode sumir");
        assert!(app.join("notas.old").exists(), "arquivo do usuário não pode sumir");
        assert!(root.path().join("fora.old.txt").exists(), "nada fora da pasta do app");
        assert!(!app.join(".yozora-update-old.txt").exists(), "lista consumida");
        assert!(!app.join(".yozora-update").exists(), "pasta de staging removida");
    }

    #[test]
    fn swap_in_files_renames_originals_and_lists_them_for_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let (app, staging) = (dir.path(), dir.path().join(".yozora-update"));
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(app.join("Yozora Anime.exe"), b"v1").unwrap();
        std::fs::write(staging.join("Yozora Anime.exe"), b"v2").unwrap();
        std::fs::write(staging.join("libmpv-2.dll"), b"novo").unwrap();

        swap_in_files(app, &staging, &["Yozora Anime.exe".to_string(), "libmpv-2.dll".to_string()]).unwrap();

        assert_eq!(std::fs::read(app.join("Yozora Anime.exe")).unwrap(), b"v2");
        assert_eq!(std::fs::read(app.join("Yozora Anime.old.exe")).unwrap(), b"v1");
        assert_eq!(std::fs::read(app.join("libmpv-2.dll")).unwrap(), b"novo");
        assert!(!app.join("libmpv-2.old.dll").exists(), "arquivo novo não gera .old");
        let listed = std::fs::read_to_string(app.join(".yozora-update-old.txt")).unwrap();
        assert_eq!(listed.lines().collect::<Vec<_>>(), vec!["Yozora Anime.old.exe"]);

        cleanup_old_files(app);
        assert!(!app.join("Yozora Anime.old.exe").exists());
        assert!(app.join("Yozora Anime.exe").exists());
    }

    /// Ao vivo (somente leitura): `cargo test --lib updater_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn updater_live_reads_github_releases() {
        let http = reqwest::Client::new();
        let found = check(&http, true).await.expect("API do GitHub respondeu");
        println!("versão atual {CURRENT_VERSION}; atualização: {:?}", found.as_ref().map(|i| &i.version));
    }

    #[test]
    fn atom_feed_parses_entries() {
        let xml = r#"<?xml version="1.0"?><feed><entry><id>tag:github.com,2008:Repository/1/v2.2.0</id>
<updated>2026-12-20T10:00:00Z</updated>
<link rel="alternate" type="text/html" href="https://github.com/XAlefeX/yozora-studio/releases/tag/v2.2.0"/>
<title>Yozora Anime v2.2.0</title>
<content type="html">&lt;h3&gt;Novidades&lt;/h3&gt;
&lt;ul&gt;
&lt;li&gt;Mini-player &amp;amp; PiP&lt;/li&gt;
&lt;/ul&gt;</content></entry>
<entry><updated>2026-12-01T10:00:00Z</updated>
<link rel="alternate" type="text/html" href="https://github.com/XAlefeX/yozora-studio/releases/tag/v2.1.1-beta.1"/>
<title>Beta</title><content type="html">x</content></entry></feed>"#;
        let rs = parse_releases_atom(xml);
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[0].tag_name, "v2.2.0");
        assert!(!rs[0].prerelease && rs[1].prerelease, "tag com '-' é beta");
        assert_eq!(rs[0].published_at.as_deref(), Some("2026-12-20T10:00:00Z"));
        let notes = parse_changelog_sections(rs[0].body.as_deref().unwrap_or(""));
        assert_eq!(notes, vec![ChangelogSection { title: "Novidades".into(), items: vec!["Mini-player & PiP".into()] }]);
    }

    #[test]
    fn semver_compare_handles_prerelease() {
        assert_eq!(cmp_versions("2.1.0", "2.0.9"), Ordering::Greater);
        assert_eq!(cmp_versions("v2.1.0", "2.1.0"), Ordering::Equal);
        assert_eq!(cmp_versions("2.1.0-beta.1", "2.1.0"), Ordering::Less);
        assert_eq!(cmp_versions("2.1.0-beta.2", "2.1.0-beta.10"), Ordering::Less);
        assert_eq!(cmp_versions("2.10.0", "2.9.9"), Ordering::Greater);
        assert_eq!(cmp_versions("2.0.0-beta.1", "2.0.0-alpha.9"), Ordering::Greater);
    }

    fn rel(tag: &str, pre: bool, draft: bool) -> GhRelease {
        GhRelease {
            tag_name: tag.into(),
            name: None,
            body: None,
            draft,
            prerelease: pre,
            published_at: None,
            html_url: String::new(),
            assets: vec![],
        }
    }

    #[test]
    fn pick_update_ignores_beta_drafts_and_same_version() {
        let rs = vec![rel("v2.1.0", false, false), rel("v2.2.0-beta.1", true, false), rel("v2.3.0", false, true)];
        assert!(pick_update(&rs, "2.1.0", false).is_none(), "mesma versão não avisa");
        assert_eq!(pick_update(&rs, "2.0.0", false).map(|r| r.tag_name.as_str()), Some("v2.1.0"));
        assert_eq!(pick_update(&rs, "2.1.0", true).map(|r| r.tag_name.as_str()), Some("v2.2.0-beta.1"));
    }

    #[test]
    fn changelog_sections_parse() {
        let body = "Texto solto\n\n### Novidades\n- Player embutido\n* Streaming sem disco\n\n### Correções\n- Som repetido\n\n### Vazia\n";
        assert_eq!(
            parse_changelog_sections(body),
            vec![
                ChangelogSection { title: "Novidades".into(), items: vec!["Player embutido".into(), "Streaming sem disco".into()] },
                ChangelogSection { title: "Correções".into(), items: vec!["Som repetido".into()] },
            ]
        );
    }

    #[test]
    fn plan_file_updates_skips_identical() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("same.dll"), b"abc").unwrap();
        std::fs::write(d.path().join("old.exe"), b"v1").unwrap();
        let hash = |b: &[u8]| format!("{:x}", Sha256::digest(b));
        let m = UpdateManifest {
            version: "2.1.1".into(),
            files: vec![
                ManifestFile { name: "same.dll".into(), sha256: hash(b"abc"), size: 3, asset: "same.dll.zip".into() },
                ManifestFile { name: "old.exe".into(), sha256: hash(b"v2"), size: 2, asset: "old.exe.zip".into() },
                ManifestFile { name: "new.dll".into(), sha256: hash(b"n"), size: 1, asset: "new.dll.zip".into() },
            ],
        };
        let names: Vec<String> = plan_file_updates(&m, d.path()).into_iter().map(|f| f.name).collect();
        assert_eq!(names, vec!["old.exe".to_string(), "new.dll".to_string()]);
    }
}

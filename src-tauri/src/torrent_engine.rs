use chrono::Utc;
use librqbit::api::TorrentIdOrHash;
use librqbit::{
    AddTorrent, AddTorrentOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentStatsState,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;
use url::Url;

use crate::episode_matcher::{EpisodeKind, clean_folder_anime_name, parse_torrent_release};
use crate::error::{AppError, AppResult};
use crate::mal::normalize_search_text;
use crate::nyaa::{FAST_PUBLIC_TRACKERS, QueuedEpisodePlan};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentCustomMeta {
    pub anime_title: String,
    pub episode_label: Option<String>,
    #[serde(default)]
    pub episode_number: Option<u32>,
    pub cover_url: Option<String>,
    pub target_folder: String,
    pub added_at: String,
    #[serde(default)]
    pub queue_order: u64,
    #[serde(default)]
    pub manually_paused: bool,
    /// Quando o download terminou nesta instalação (RFC 3339). None = desconhecido.
    #[serde(default)]
    pub completed_at: Option<String>,
    /// Já tocou som/notificação para esta conclusão (ou estava pronto ao abrir o app).
    #[serde(default)]
    pub notified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pDownloadItem {
    pub id: usize,
    pub info_hash: String,
    pub name: String,
    pub anime_title: String,
    pub episode_label: Option<String>,
    pub episode_number: Option<u32>,
    pub cover_url: Option<String>,
    pub output_folder: String,
    /// "downloading" | "initializing" | "queued" | "paused" | "completed" | "error"
    pub state: String,
    pub queue_position: Option<usize>,
    pub progress_percent: f64,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers_connected: u32,
    pub peers_seen: u32,
    pub eta_label: Option<String>,
    pub error_message: Option<String>,
    pub added_at: String,
    pub finished: bool,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pSessionSnapshot {
    pub items: Vec<P2pDownloadItem>,
    pub active_count: usize,
    pub queued_count: usize,
    pub completed_count: usize,
    pub total_download_bps: u64,
    pub total_upload_bps: u64,
    pub default_download_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEnqueueResult {
    pub anime_title: String,
    pub target_folder: String,
    pub queued_count: usize,
    pub skipped_existing_count: usize,
    pub episodes: Vec<String>,
}

pub fn sanitize_windows_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            _ => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c| c == '.' || c == ' ')
        .to_string();

    let fallback = if cleaned.is_empty() {
        "Anime".to_string()
    } else {
        cleaned
    };

    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2",
    ];
    if reserved.iter().any(|r| fallback.eq_ignore_ascii_case(r)) {
        format!("{fallback}_Anime")
    } else {
        fallback
    }
}

pub fn resolve_anime_subfolder(root_dir: &Path, anime_title: &str) -> AppResult<PathBuf> {
    if let Some(existing) = find_existing_matching_subfolder(root_dir, &[anime_title.to_string()]) {
        return Ok(existing);
    }
    let safe_name = sanitize_windows_folder_name(anime_title);
    let target = root_dir.join(safe_name);
    fs::create_dir_all(&target)?;
    Ok(target)
}

/// Checks if `root_dir` (e.g. `D:\Animes`) already contains a subfolder for this anime
/// even if the user downloaded it elsewhere with group suffixes like `- AniLiberty [WEB-DL 1080p HEVC]`.
pub fn find_existing_matching_subfolder(root_dir: &Path, candidate_titles: &[String]) -> Option<PathBuf> {
    let entries = fs::read_dir(root_dir).ok()?;
    let norm_targets: Vec<String> = candidate_titles
        .iter()
        .map(|t| normalize_search_text(&clean_folder_anime_name(t)))
        .filter(|s| s.len() >= 3)
        .collect();
    if norm_targets.is_empty() {
        return None;
    }

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let norm_folder = normalize_search_text(&clean_folder_anime_name(fname));
        if norm_folder.len() < 3 {
            continue;
        }
        let matched = norm_targets.iter().any(|nt| {
            norm_folder == *nt
                || (norm_folder.len() >= 10 && nt.len() >= 10 && (norm_folder.starts_with(nt) || nt.starts_with(&norm_folder)))
                || {
                    let f_words: Vec<&str> = norm_folder.split_whitespace().take(3).collect();
                    let t_words: Vec<&str> = nt.split_whitespace().take(3).collect();
                    f_words.len() >= 2 && f_words == t_words
                }
        });
        if matched {
            return Some(path);
        }
    }
    None
}

fn extract_btih_hex(uri: &str) -> Option<String> {
    let low = uri.to_ascii_lowercase();
    let idx = low.find("urn:btih:")?;
    let after = &low[idx + 9..];
    let hash: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if hash.len() == 40 {
        Some(hash)
    } else {
        None
    }
}

/// Pure queue planner (unit-testable without live network):
/// Given `(id, queue_order, finished, has_error, manually_paused)`, returns:
/// - `active_id`: the single torrent ID that MUST be unpaused/running right now (`max_active = 1`)
/// - `queued_positions`: map `id -> 1-based queue position` (`#1` waiting, `#2` waiting...) for items that must stay paused in queue.
pub fn compute_sequential_queue_state(
    entries: &[(usize, u64, bool, bool, bool)],
) -> (Option<usize>, HashMap<usize, usize>) {
    let mut eligible: Vec<(usize, u64)> = entries
        .iter()
        .filter(|&&(_, _, finished, has_err, manually_paused)| {
            !finished && !has_err && !manually_paused
        })
        .map(|&(id, order, _, _, _)| (id, order))
        .collect();

    eligible.sort_by_key(|&(id, order)| (order, id));

    let active_id = eligible.first().map(|&(id, _)| id);
    let mut queued_positions = HashMap::new();
    for (idx, &(id, _)) in eligible.iter().skip(1).enumerate() {
        queued_positions.insert(id, idx + 1);
    }
    (active_id, queued_positions)
}

/// Move os arquivos para a Lixeira e apaga as subpastas que ficaram vazias
/// dentro de `root` (a pasta raiz nunca é removida).
fn trash_files_and_empty_dirs(root: &Path, files: Vec<PathBuf>) -> AppResult<()> {
    let existing: Vec<PathBuf> = files.into_iter().filter(|p| p.starts_with(root) && p.exists()).collect();
    if existing.is_empty() {
        return Ok(());
    }
    trash::delete_all(&existing).map_err(|e| AppError::Parse(format!("Lixeira: {e}")))?;
    let mut dirs: Vec<PathBuf> = existing
        .iter()
        .flat_map(|p| p.ancestors().skip(1).take_while(|d| *d != root).map(Path::to_path_buf).collect::<Vec<_>>())
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let _ = fs::remove_dir(&d); // só remove se estiver vazia
    }
    Ok(())
}

/// Detecta conclusões reais desta sessão. Só dispara para torrents que já foram
/// vistos incompletos e ativos (não conta "initializing": arquivos já prontos que
/// o librqbit só está conferindo ao abrir o app). Devolve os itens concluídos agora
/// e se o `meta` mudou (para persistir).
pub fn collect_new_completions(
    meta: &mut HashMap<String, TorrentCustomMeta>,
    observed_unfinished: &mut HashSet<String>,
    items: &[P2pDownloadItem],
    now: &str,
) -> (Vec<P2pDownloadItem>, bool) {
    let mut fired = Vec::new();
    let mut changed = false;
    for it in items {
        if !it.finished {
            if it.state != "initializing" {
                observed_unfinished.insert(it.info_hash.clone());
            }
            continue;
        }
        let Some(m) = meta.get_mut(&it.info_hash) else { continue };
        if m.notified {
            continue;
        }
        m.notified = true;
        changed = true;
        if observed_unfinished.remove(&it.info_hash) {
            m.completed_at = Some(now.to_string());
            let mut done = it.clone();
            done.completed_at = m.completed_at.clone();
            fired.push(done);
        }
    }
    (fired, changed)
}

/// Ordem da aba Downloads: ativos → fila (#1, #2…) → pausados → erros →
/// concluídos do mais recente para o mais antigo (`completed_at`, senão `added_at`).
pub fn sort_snapshot_items(items: &mut [P2pDownloadItem]) {
    fn rank(state: &str) -> u8 {
        match state {
            "downloading" | "initializing" => 0,
            "queued" => 1,
            "paused" => 2,
            "error" => 3,
            _ => 4,
        }
    }
    items.sort_by(|a, b| {
        let (ra, rb) = (rank(&a.state), rank(&b.state));
        ra.cmp(&rb)
            .then_with(|| match ra {
                0 => a.added_at.cmp(&b.added_at),
                1 => a
                    .queue_position
                    .unwrap_or(usize::MAX)
                    .cmp(&b.queue_position.unwrap_or(usize::MAX))
                    .then_with(|| a.added_at.cmp(&b.added_at)),
                _ => {
                    let ka = a.completed_at.as_deref().unwrap_or(&a.added_at);
                    let kb = b.completed_at.as_deref().unwrap_or(&b.added_at);
                    kb.cmp(ka)
                }
            })
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub struct TorrentEngine {
    session_cell: OnceCell<Arc<Session>>,
    persistence_dir: PathBuf,
    default_root: Mutex<PathBuf>,
    meta_path: PathBuf,
    meta_by_hash: Mutex<HashMap<String, TorrentCustomMeta>>,
    queue_seq: AtomicU64,
    /// Torrents vistos incompletos e ativos nesta sessão (base para o som único).
    observed_unfinished: Mutex<HashSet<String>>,
    /// true enquanto o player toca um stream: a fila fica toda pausada.
    hold_for_stream: std::sync::atomic::AtomicBool,
}

impl TorrentEngine {
    pub fn new(app_data_dir: PathBuf, initial_download_dir: PathBuf) -> AppResult<Self> {
        let persistence_dir = app_data_dir.join("p2p_session");
        fs::create_dir_all(&persistence_dir)?;
        let _ = fs::create_dir_all(&initial_download_dir);

        let meta_path = app_data_dir.join("p2p_meta.json");
        let meta_by_hash: HashMap<String, TorrentCustomMeta> = if meta_path.exists() {
            fs::read_to_string(&meta_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        } else {
            HashMap::new()
        };

        let max_order = meta_by_hash
            .values()
            .map(|m| m.queue_order)
            .max()
            .unwrap_or(10);

        Ok(Self {
            session_cell: OnceCell::new(),
            persistence_dir,
            default_root: Mutex::new(initial_download_dir),
            meta_path,
            meta_by_hash: Mutex::new(meta_by_hash),
            queue_seq: AtomicU64::new(max_order + 1),
            observed_unfinished: Mutex::new(HashSet::new()),
            hold_for_stream: std::sync::atomic::AtomicBool::new(false),
        })
    }

    fn next_queue_order(&self) -> u64 {
        self.queue_seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn default_download_dir(&self) -> PathBuf {
        self.default_root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| PathBuf::from("."))
    }

    pub fn set_default_download_dir(&self, new_dir: PathBuf) -> AppResult<String> {
        fs::create_dir_all(&new_dir)?;
        let display = new_dir.to_string_lossy().to_string();
        if let Ok(mut guard) = self.default_root.lock() {
            *guard = new_dir;
        }
        Ok(display)
    }

    fn persist_meta(&self) {
        if let Ok(guard) = self.meta_by_hash.lock()
            && let Ok(bytes) = serde_json::to_vec(&*guard)
        {
            let _ = fs::write(&self.meta_path, bytes);
        }
    }

    async fn session(&self) -> AppResult<Arc<Session>> {
        let default_dir = self.default_download_dir();
        let persistence_folder = self.persistence_dir.clone();

        let sess = self
            .session_cell
            .get_or_try_init(|| async move {
                let mut tracker_urls = HashSet::new();
                for tr in FAST_PUBLIC_TRACKERS {
                    if let Ok(u) = Url::parse(tr) {
                        tracker_urls.insert(u);
                    }
                }
                let opts = SessionOptions {
                    fastresume: true,
                    persistence: Some(SessionPersistenceConfig::Json {
                        folder: Some(persistence_folder),
                    }),
                    trackers: tracker_urls,
                    concurrent_init_limit: Some(1),
                    ..Default::default()
                };
                Session::new_with_opts(default_dir, opts)
                    .await
                    .map_err(|e| AppError::Parse(format!("falha ao iniciar motor BitTorrent: {e}")))
            })
            .await?;

        Ok(Arc::clone(sess))
    }

    pub fn is_initialized(&self) -> bool {
        self.session_cell.initialized()
    }

    /// Liga a sessão P2P logo após abrir o app, para retomar downloads e listar
    /// os concluídos sem esperar o usuário adicionar algo.
    pub async fn warm_start(&self) -> AppResult<()> {
        self.session().await?;
        let _ = self.enforce_single_active_queue().await;
        Ok(())
    }

    /// Segura (pausa) toda a fila enquanto o player toca um stream; `false` devolve
    /// a fila ao normal (o próximo da fila volta a baixar).
    pub async fn set_hold_for_stream(&self, on: bool) {
        self.hold_for_stream.store(on, Ordering::SeqCst);
        let _ = self.enforce_single_active_queue().await;
    }

    /// Pausa tudo que está baixando ou na fila (menu da bandeja).
    pub async fn pause_all(&self) -> usize {
        let Ok(snap) = self.snapshot().await else { return 0 };
        let mut n = 0;
        for it in snap.items.iter().filter(|i| matches!(i.state.as_str(), "downloading" | "initializing" | "queued")) {
            if self.pause(it.id).await.is_ok() {
                n += 1;
            }
        }
        n
    }

    /// Retoma os pausados (menu da bandeja).
    pub async fn resume_all(&self) -> usize {
        let Ok(snap) = self.snapshot().await else { return 0 };
        let mut n = 0;
        for it in snap.items.iter().filter(|i| i.state == "paused") {
            if self.resume(it.id).await.is_ok() {
                n += 1;
            }
        }
        n
    }

    pub async fn handle_by_id(&self, id: usize) -> Option<Arc<ManagedTorrent>> {
        self.session().await.ok()?.get(TorrentIdOrHash::Id(id))
    }

    /// Mesmo torrent em outra abertura do app (o id do librqbit pode mudar; o hash não).
    pub async fn handle_by_hash(&self, info_hash: &str) -> Option<Arc<ManagedTorrent>> {
        let sess = self.session().await.ok()?;
        sess.with_torrents(|iter| {
            for (_, h) in iter {
                if format!("{:?}", h.info_hash()).trim_matches('"').eq_ignore_ascii_case(info_hash) {
                    return Some(Arc::clone(h));
                }
            }
            None
        })
    }

    /// Conclusões reais desde o último snapshot (persiste `notified`/`completed_at`).
    pub fn take_new_completions(&self, items: &[P2pDownloadItem]) -> Vec<P2pDownloadItem> {
        let now = Utc::now().to_rfc3339();
        let (fired, changed) = match (self.meta_by_hash.lock(), self.observed_unfinished.lock()) {
            (Ok(mut meta), Ok(mut observed)) => collect_new_completions(&mut meta, &mut observed, items, &now),
            _ => return Vec::new(),
        };
        if changed {
            self.persist_meta();
        }
        fired
    }

    /// Tira da lista os torrents concluídos (os arquivos ficam no disco).
    pub async fn clear_completed(&self) -> AppResult<usize> {
        let sess = self.session().await?;
        let done: Vec<(usize, String)> = sess.with_torrents(|iter| {
            iter.filter(|(_, h)| h.stats().finished)
                .map(|(id, h)| (id, format!("{:?}", h.info_hash()).trim_matches('"').to_ascii_lowercase()))
                .collect()
        });
        for (id, _) in &done {
            sess.delete(TorrentIdOrHash::Id(*id), false)
                .await
                .map_err(|e| AppError::Parse(e.to_string()))?;
        }
        if let Ok(mut guard) = self.meta_by_hash.lock() {
            for (_, hash) in &done {
                guard.remove(hash);
            }
        }
        self.persist_meta();
        Ok(done.len())
    }

    /// Returns episode numbers already queued/downloading/completed in TorrentEngine for a given anime folder.
    pub fn episodes_in_engine_for_folder(&self, target_folder: &Path) -> BTreeSet<u32> {
        let target_norm = target_folder.to_string_lossy().to_lowercase();
        let mut set = BTreeSet::new();
        if let Ok(guard) = self.meta_by_hash.lock() {
            for meta in guard.values() {
                if meta.target_folder.to_lowercase() == target_norm {
                    if let Some(ep) = meta.episode_number {
                        set.insert(ep);
                    } else if let Some(ref lbl) = meta.episode_label
                        && let EpisodeKind::Single(ep) = parse_torrent_release(lbl).kind
                    {
                        set.insert(ep);
                    }
                }
            }
        }
        set
    }

    /// Strictly enforces `max_active = 1`:
    /// - Pauses finished torrents so 100% of bandwidth serves the next queued episode.
    /// - Unpauses ONLY the #1 eligible item in FIFO queue order.
    /// - Keeps all other eligible items paused in `"queued"` state until #1 completes!
    pub async fn enforce_single_active_queue(&self) -> HashMap<usize, usize> {
        if !self.is_initialized() {
            return HashMap::new();
        }
        let Ok(sess) = self.session().await else {
            return HashMap::new();
        };

        let handles: Vec<(usize, Arc<ManagedTorrent>)> =
            sess.with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());

        let mut entries = Vec::with_capacity(handles.len());
        {
            let meta_guard = self.meta_by_hash.lock().ok();
            for (id, h) in &handles {
                let stats = h.stats();
                let hash_hex = format!("{:?}", h.info_hash())
                    .trim_matches('"')
                    .to_ascii_lowercase();
                let (order, manually_paused) = meta_guard
                    .as_ref()
                    .and_then(|g| g.get(&hash_hex))
                    .map(|m| (m.queue_order, m.manually_paused))
                    .unwrap_or((*id as u64, false));
                entries.push((
                    *id,
                    order,
                    stats.finished,
                    stats.error.is_some(),
                    manually_paused,
                ));
            }
        }

        let (active_id, queued_positions) = compute_sequential_queue_state(&entries);

        for (id, handle) in handles {
            let stats = handle.stats();
            let is_paused = handle.is_paused() || matches!(stats.state, TorrentStatsState::Paused);

            if stats.finished {
                // Stop active seeding when there is still a queue waiting, freeing bandwidth
                if active_id.is_some() && !is_paused {
                    let _ = sess.pause(&handle).await;
                }
                continue;
            }

            let holding = self.hold_for_stream.load(Ordering::SeqCst);
            if Some(id) == active_id && !holding {
                if is_paused {
                    let _ = sess.unpause(&handle).await;
                }
            } else if (queued_positions.contains_key(&id) || (holding && Some(id) == active_id)) && !is_paused {
                let _ = sess.pause(&handle).await;
            }
        }

        queued_positions
    }

    pub async fn add_download(
        &self,
        magnet_or_url: &str,
        anime_title: &str,
        episode_label: Option<String>,
        episode_number: Option<u32>,
        cover_url: Option<String>,
        custom_root_dir: Option<PathBuf>,
    ) -> AppResult<P2pDownloadItem> {
        let trimmed = magnet_or_url.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation("link torrent/magnet vazio".into()));
        }

        let root_dir = custom_root_dir.unwrap_or_else(|| self.default_download_dir());
        let anime_folder = resolve_anime_subfolder(&root_dir, anime_title)?;
        self.add_download_into_folder(
            magnet_or_url,
            anime_title,
            episode_label,
            episode_number,
            cover_url,
            anime_folder,
        )
        .await
    }

    pub async fn add_download_into_folder(
        &self,
        magnet_or_url: &str,
        anime_title: &str,
        episode_label: Option<String>,
        episode_number: Option<u32>,
        cover_url: Option<String>,
        anime_folder: PathBuf,
    ) -> AppResult<P2pDownloadItem> {
        self.add_download_into_folder_with(magnet_or_url, anime_title, episode_label, episode_number, cover_url, anime_folder, None)
            .await
    }

    /// Igual a `add_download_into_folder`, podendo baixar só alguns arquivos do torrent.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_download_into_folder_with(
        &self,
        magnet_or_url: &str,
        anime_title: &str,
        episode_label: Option<String>,
        episode_number: Option<u32>,
        cover_url: Option<String>,
        anime_folder: PathBuf,
        only_files: Option<Vec<usize>>,
    ) -> AppResult<P2pDownloadItem> {
        let trimmed = magnet_or_url.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation("link torrent/magnet vazio".into()));
        }
        fs::create_dir_all(&anime_folder)?;
        let anime_folder_str = anime_folder.to_string_lossy().to_string();

        let sess = self.session().await?;

        // Deduplicate if this exact info_hash is already in session
        if let Some(btih) = extract_btih_hex(trimmed) {
            let existing = sess.with_torrents(|iter| {
                for (id, h) in iter {
                    let h_hex = format!("{:?}", h.info_hash())
                        .trim_matches('"')
                        .to_ascii_lowercase();
                    if h_hex == btih {
                        return Some((id, Arc::clone(h)));
                    }
                }
                None
            });
            if let Some((existing_id, existing_handle)) = existing {
                let qmap = self.enforce_single_active_queue().await;
                return Ok(self.map_handle_to_item(
                    existing_id,
                    &existing_handle,
                    qmap.get(&existing_id).copied(),
                ));
            }
        }

        // Check if another download is ALREADY running so we add new ones into the queue paused!
        let has_running = sess.with_torrents(|iter| {
            for (_, h) in iter {
                let st = h.stats();
                if !st.finished && st.error.is_none() && !h.is_paused() {
                    return true;
                }
            }
            false
        });

        let final_uri = if let Some(clean_mag) = crate::nyaa::normalize_valid_magnet_uri(trimmed) {
            clean_mag
        } else if trimmed.to_ascii_lowercase().starts_with("magnet:") {
            return Err(AppError::Validation(
                "Link magnet inválido ou info_hash corrompido nesta fonte — tente outra opção da lista.".into(),
            ));
        } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_string()
        } else {
            return Err(AppError::Validation(
                "Formato de link torrent não suportado (esperado magnet:?xt=urn:btih:... ou URL .torrent).".into(),
            ));
        };

        let opts = AddTorrentOptions {
            paused: has_running,
            overwrite: true,
            only_files,
            output_folder: Some(anime_folder_str.clone()),
            trackers: Some(
                FAST_PUBLIC_TRACKERS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            ),
            ..Default::default()
        };

        let response = sess
            .add_torrent(AddTorrent::from_url(&final_uri), Some(opts))
            .await
            .map_err(|e| {
                AppError::Parse(format!(
                    "não foi possível adicionar torrent ({e}) — tente outra opção/fonte na lista"
                ))
            })?;

        let handle = response
            .into_handle()
            .ok_or_else(|| AppError::Parse("torrent não retornou handle ativo".into()))?;

        let hash_hex = format!("{:?}", handle.info_hash())
            .trim_matches('"')
            .to_ascii_lowercase();

        let inferred_ep = episode_number.or_else(|| {
            episode_label
                .as_deref()
                .and_then(|lbl| match parse_torrent_release(lbl).kind {
                    EpisodeKind::Single(ep) => Some(ep),
                    _ => None,
                })
        });

        let meta = TorrentCustomMeta {
            anime_title: anime_title.trim().to_string(),
            episode_label,
            episode_number: inferred_ep,
            cover_url,
            target_folder: anime_folder_str,
            added_at: Utc::now().to_rfc3339(),
            queue_order: self.next_queue_order(),
            manually_paused: false,
            completed_at: None,
            notified: false,
        };

        if let Ok(mut observed) = self.observed_unfinished.lock() {
            observed.insert(hash_hex.clone());
        }
        if let Ok(mut guard) = self.meta_by_hash.lock() {
            guard.insert(hash_hex, meta);
        }
        self.persist_meta();

        let qmap = self.enforce_single_active_queue().await;
        let id = handle.id();
        Ok(self.map_handle_to_item(id, &handle, qmap.get(&id).copied()))
    }

    pub async fn enqueue_full_anime_batch_into_folder(
        &self,
        anime_title: &str,
        cover_url: Option<String>,
        target_folder: PathBuf,
        plans: Vec<QueuedEpisodePlan>,
        skipped_existing_count: usize,
    ) -> AppResult<BatchEnqueueResult> {
        fs::create_dir_all(&target_folder)?;
        let target_folder_str = target_folder.to_string_lossy().to_string();

        if plans.is_empty() {
            if skipped_existing_count > 0 {
                return Ok(BatchEnqueueResult {
                    anime_title: anime_title.to_string(),
                    target_folder: target_folder_str,
                    queued_count: 0,
                    skipped_existing_count,
                    episodes: Vec::new(),
                });
            }
            return Err(AppError::Validation(
                "nenhum episódio novo encontrado para baixar".into(),
            ));
        }

        let mut queued_labels = Vec::with_capacity(plans.len());
        for plan in plans {
            let res = self
                .add_download_into_folder(
                    &plan.magnet_uri,
                    anime_title,
                    Some(plan.label.clone()),
                    plan.episode_number,
                    cover_url.clone(),
                    target_folder.clone(),
                )
                .await;
            if res.is_ok() {
                queued_labels.push(plan.label);
            }
        }

        let _ = self.enforce_single_active_queue().await;

        if queued_labels.is_empty() {
            return Err(AppError::Parse(
                "não foi possível iniciar os torrents selecionados".into(),
            ));
        }

        Ok(BatchEnqueueResult {
            anime_title: anime_title.to_string(),
            target_folder: target_folder_str,
            queued_count: queued_labels.len(),
            skipped_existing_count,
            episodes: queued_labels,
        })
    }

    pub async fn pause(&self, id: usize) -> AppResult<()> {
        let sess = self.session().await?;
        let handle = sess
            .get(TorrentIdOrHash::Id(id))
            .ok_or_else(|| AppError::Validation(format!("torrent #{id} não encontrado")))?;

        let hash_hex = format!("{:?}", handle.info_hash())
            .trim_matches('"')
            .to_ascii_lowercase();
        if let Ok(mut guard) = self.meta_by_hash.lock()
            && let Some(m) = guard.get_mut(&hash_hex)
        {
            m.manually_paused = true;
        }
        self.persist_meta();

        sess.pause(&handle)
            .await
            .map_err(|e| AppError::Parse(e.to_string()))?;
        let _ = self.enforce_single_active_queue().await;
        Ok(())
    }

    /// Moves `id` to the front of the sequential queue (so it downloads NOW while any other running item waits in queue).
    pub async fn resume(&self, id: usize) -> AppResult<()> {
        let sess = self.session().await?;
        let handle = sess
            .get(TorrentIdOrHash::Id(id))
            .ok_or_else(|| AppError::Validation(format!("torrent #{id} não encontrado")))?;

        let hash_hex = format!("{:?}", handle.info_hash())
            .trim_matches('"')
            .to_ascii_lowercase();
        if let Ok(mut guard) = self.meta_by_hash.lock() {
            let min_order = guard.values().map(|m| m.queue_order).min().unwrap_or(10);
            if let Some(m) = guard.get_mut(&hash_hex) {
                m.manually_paused = false;
                m.queue_order = min_order.saturating_sub(1);
            }
        }
        self.persist_meta();

        let _ = self.enforce_single_active_queue().await;
        Ok(())
    }

    /// Remove o torrent. Com `delete_files`, os arquivos vão para a Lixeira do
    /// Windows (nunca exclusão permanente) e as subpastas que ficarem vazias somem.
    pub async fn remove(&self, id: usize, delete_files: bool) -> AppResult<()> {
        let sess = self.session().await?;
        let mut files: Vec<PathBuf> = Vec::new();
        let mut root = PathBuf::new();
        if let Some(handle) = sess.get(TorrentIdOrHash::Id(id)) {
            let hash_hex = format!("{:?}", handle.info_hash())
                .trim_matches('"')
                .to_ascii_lowercase();
            if delete_files {
                root = handle.output_folder().to_path_buf();
                files = handle
                    .with_metadata(|m| {
                        m.file_infos
                            .iter()
                            .filter(|fi| !fi.relative_filename.components().any(|c| matches!(c, std::path::Component::ParentDir)))
                            .map(|fi| root.join(&fi.relative_filename))
                            .collect()
                    })
                    .unwrap_or_default();
            }
            if let Ok(mut guard) = self.meta_by_hash.lock() {
                guard.remove(&hash_hex);
            }
            self.persist_meta();
        }
        sess.delete(TorrentIdOrHash::Id(id), false)
            .await
            .map_err(|e| AppError::Parse(e.to_string()))?;
        if delete_files && !files.is_empty() {
            tokio::task::spawn_blocking(move || trash_files_and_empty_dirs(&root, files))
                .await
                .map_err(|e| AppError::Parse(e.to_string()))??;
        }
        let _ = self.enforce_single_active_queue().await;
        Ok(())
    }

    pub async fn snapshot(&self) -> AppResult<P2pSessionSnapshot> {
        let default_dir = self.default_download_dir().to_string_lossy().to_string();
        if !self.is_initialized() {
            return Ok(P2pSessionSnapshot {
                items: Vec::new(),
                active_count: 0,
                queued_count: 0,
                completed_count: 0,
                total_download_bps: 0,
                total_upload_bps: 0,
                default_download_dir: default_dir,
            });
        }

        let qmap = self.enforce_single_active_queue().await;
        let sess = self.session().await?;

        let mut items: Vec<P2pDownloadItem> = sess.with_torrents(|iter| {
            iter.map(|(id, h)| self.map_handle_to_item(id, h, qmap.get(&id).copied()))
                .collect()
        });
        sort_snapshot_items(&mut items);
        let active_count = items
            .iter()
            .filter(|i| i.state == "downloading" || i.state == "initializing")
            .count();
        let queued_count = items.iter().filter(|i| i.state == "queued").count();
        let completed_count = items.iter().filter(|i| i.finished).count();
        let total_download_bps = items.iter().map(|i| i.download_speed_bps).sum();
        let total_upload_bps = items.iter().map(|i| i.upload_speed_bps).sum();

        Ok(P2pSessionSnapshot {
            items,
            active_count,
            queued_count,
            completed_count,
            total_download_bps,
            total_upload_bps,
            default_download_dir: default_dir,
        })
    }

    fn map_handle_to_item(
        &self,
        id: usize,
        handle: &Arc<ManagedTorrent>,
        queue_pos: Option<usize>,
    ) -> P2pDownloadItem {
        let stats = handle.stats();
        let hash_hex = format!("{:?}", handle.info_hash())
            .trim_matches('"')
            .to_ascii_lowercase();

        let meta = self
            .meta_by_hash
            .lock()
            .ok()
            .and_then(|g| g.get(&hash_hex).cloned());

        let torrent_name = handle
            .name()
            .filter(|n| !n.is_empty())
            .or_else(|| meta.as_ref().and_then(|m| m.episode_label.clone()))
            .unwrap_or_else(|| format!("Torrent #{id}"));

        let anime_title = meta
            .as_ref()
            .map(|m| m.anime_title.clone())
            .unwrap_or_else(|| torrent_name.clone());

        let output_folder = meta
            .as_ref()
            .map(|m| m.target_folder.clone())
            .unwrap_or_else(|| handle.output_folder().to_string_lossy().to_string());

        let manually_paused = meta.as_ref().is_some_and(|m| m.manually_paused);
        let is_paused = handle.is_paused() || matches!(stats.state, TorrentStatsState::Paused);

        let state = if stats.error.is_some() || matches!(stats.state, TorrentStatsState::Error) {
            "error"
        } else if stats.finished {
            "completed"
        } else if manually_paused {
            "paused"
        } else if queue_pos.is_some() || is_paused {
            "queued"
        } else if matches!(stats.state, TorrentStatsState::Initializing { .. }) {
            "initializing"
        } else {
            "downloading"
        }
        .to_string();

        let progress_percent = if stats.total_bytes > 0 {
            ((stats.progress_bytes as f64 / stats.total_bytes as f64) * 100.0).clamp(0.0, 100.0)
        } else if stats.finished {
            100.0
        } else {
            0.0
        };

        let mut download_speed_bps = 0u64;
        let mut upload_speed_bps = 0u64;
        let mut eta_label = None;
        let mut peers_connected = 0u32;
        let mut peers_seen = 0u32;

        if let Some(live) = &stats.live {
            download_speed_bps = live.download_speed.as_bytes();
            upload_speed_bps = live.upload_speed.as_bytes();
            eta_label = live.time_remaining.as_ref().map(|d| d.to_string());
            if let Ok(snap_json) = serde_json::to_value(&live.snapshot)
                && let Some(ps) = snap_json.get("peer_stats")
            {
                peers_connected = ps.get("live").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                peers_seen = ps.get("seen").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            }
        }

        P2pDownloadItem {
            id,
            info_hash: hash_hex,
            name: torrent_name,
            anime_title,
            episode_label: meta.as_ref().and_then(|m| m.episode_label.clone()),
            episode_number: meta.as_ref().and_then(|m| m.episode_number),
            cover_url: meta.as_ref().and_then(|m| m.cover_url.clone()),
            output_folder,
            state,
            queue_position: queue_pos,
            progress_percent,
            progress_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            download_speed_bps,
            upload_speed_bps,
            peers_connected,
            peers_seen,
            eta_label,
            error_message: stats.error,
            completed_at: meta.as_ref().and_then(|m| m.completed_at.clone()),
            added_at: meta
                .map(|m| m.added_at)
                .unwrap_or_else(|| Utc::now().to_rfc3339()),
            finished: stats.finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-12T10:00:00+00:00";

    fn meta_entry() -> TorrentCustomMeta {
        TorrentCustomMeta {
            anime_title: "Anime".into(),
            episode_label: None,
            episode_number: None,
            cover_url: None,
            target_folder: "D:/Animes/Anime".into(),
            added_at: "2026-01-01T00:00:00+00:00".into(),
            queue_order: 1,
            manually_paused: false,
            completed_at: None,
            notified: false,
        }
    }

    fn item(hash: &str, state: &str, added: &str, completed: Option<&str>, qpos: Option<usize>) -> P2pDownloadItem {
        P2pDownloadItem {
            id: 0,
            info_hash: hash.into(),
            name: hash.into(),
            anime_title: "Anime".into(),
            episode_label: None,
            episode_number: None,
            cover_url: None,
            output_folder: String::new(),
            state: state.into(),
            queue_position: qpos,
            progress_percent: 0.0,
            progress_bytes: 0,
            total_bytes: 0,
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers_connected: 0,
            peers_seen: 0,
            eta_label: None,
            error_message: None,
            added_at: added.into(),
            finished: state == "completed",
            completed_at: completed.map(str::to_string),
        }
    }

    #[test]
    fn warm_start_marks_existing_completed_as_notified() {
        let mut meta = HashMap::from([("aa".to_string(), meta_entry())]);
        let mut observed = HashSet::new();
        let items = [item("aa", "completed", NOW, None, None)];
        let (fired, changed) = collect_new_completions(&mut meta, &mut observed, &items, NOW);
        assert!(fired.is_empty(), "torrent já pronto ao abrir não pode tocar som");
        assert!(changed);
        assert!(meta["aa"].notified);
        assert_eq!(meta["aa"].completed_at, None);
    }

    #[test]
    fn take_new_completions_fires_once() {
        let mut meta = HashMap::from([("bb".to_string(), meta_entry())]);
        let mut observed = HashSet::new();
        let downloading = [item("bb", "downloading", NOW, None, None)];
        assert!(collect_new_completions(&mut meta, &mut observed, &downloading, NOW).0.is_empty());
        let done = [item("bb", "completed", NOW, None, None)];
        let (fired, _) = collect_new_completions(&mut meta, &mut observed, &done, NOW);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].completed_at.as_deref(), Some(NOW));
        assert_eq!(meta["bb"].completed_at.as_deref(), Some(NOW));
        let (again, changed) = collect_new_completions(&mut meta, &mut observed, &done, NOW);
        assert!(again.is_empty() && !changed, "a mesma conclusão só toca uma vez");
    }

    #[test]
    fn initializing_then_finished_does_not_fire() {
        let mut meta = HashMap::from([("cc".to_string(), meta_entry())]);
        let mut observed = HashSet::new();
        collect_new_completions(&mut meta, &mut observed, &[item("cc", "initializing", NOW, None, None)], NOW);
        let (fired, _) = collect_new_completions(&mut meta, &mut observed, &[item("cc", "completed", NOW, None, None)], NOW);
        assert!(fired.is_empty(), "conferência de arquivos já baixados não é conclusão nova");
    }

    #[test]
    fn snapshot_sort_puts_newest_completed_first() {
        let mut items = vec![
            item("c_old", "completed", "2025-12-01T00:00:00+00:00", Some("2026-01-01T00:00:00+00:00"), None),
            item("q2", "queued", "2026-01-05T00:00:00+00:00", None, Some(2)),
            item("c_new", "completed", "2025-12-02T00:00:00+00:00", Some("2026-02-01T00:00:00+00:00"), None),
            item("err", "error", "2026-01-03T00:00:00+00:00", None, None),
            item("q1", "queued", "2026-01-06T00:00:00+00:00", None, Some(1)),
            item("c_legacy", "completed", "2026-03-01T00:00:00+00:00", None, None),
            item("p", "paused", "2026-01-04T00:00:00+00:00", None, None),
            item("dl", "downloading", "2026-01-02T00:00:00+00:00", None, None),
        ];
        sort_snapshot_items(&mut items);
        let order: Vec<&str> = items.iter().map(|i| i.info_hash.as_str()).collect();
        assert_eq!(order, ["dl", "q1", "q2", "p", "err", "c_legacy", "c_new", "c_old"]);
    }
    use tempfile::tempdir;

    #[test]
    fn sanitize_folder_name_should_clean_illegal_windows_chars() {
        assert_eq!(
            sanitize_windows_folder_name("Nanatsu no Taizai: Fundo no Shinpan? *1080p*"),
            "Nanatsu no Taizai Fundo no Shinpan 1080p"
        );
        assert_eq!(sanitize_windows_folder_name("CON"), "CON_Anime");
    }

    #[test]
    fn resolve_anime_subfolder_should_create_organized_directory() {
        let root = tempdir().expect("tempdir");
        let sub = resolve_anime_subfolder(root.path(), "Sousou no Frieren: 2ª Temporada")
            .expect("subfolder");
        assert!(sub.exists());
        assert!(sub.ends_with("Sousou no Frieren 2ª Temporada"));
    }

    #[test]
    fn sequential_queue_must_allow_strictly_one_active_download_at_a_time() {
        // (id, queue_order, finished, has_error, manually_paused)
        let entries = vec![
            (10, 1, true, false, false),  // Ep 1 already finished
            (11, 2, false, false, true),  // Ep 2 manually paused by user
            (12, 3, false, false, false), // Ep 3 -> MUST be the ONLY active download!
            (13, 4, false, false, false), // Ep 4 -> MUST be queued (#1 waiting)
            (14, 5, false, false, false), // Ep 5 -> MUST be queued (#2 waiting)
        ];
        let (active, queued) = compute_sequential_queue_state(&entries);
        assert_eq!(active, Some(12));
        assert_eq!(queued.get(&13), Some(&1));
        assert_eq!(queued.get(&14), Some(&2));
        assert!(!queued.contains_key(&12));
        assert!(!queued.contains_key(&11));
    }
}

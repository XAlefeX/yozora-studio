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

/// Checks if `root_dir` (e.g. `Downloads/Yozora`) already contains a subfolder for this anime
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

pub struct TorrentEngine {
    session_cell: OnceCell<Arc<Session>>,
    persistence_dir: PathBuf,
    default_root: Mutex<PathBuf>,
    meta_path: PathBuf,
    meta_by_hash: Mutex<HashMap<String, TorrentCustomMeta>>,
    queue_seq: AtomicU64,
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

            if Some(id) == active_id {
                if is_paused {
                    let _ = sess.unpause(&handle).await;
                }
            } else if queued_positions.contains_key(&id) && !is_paused {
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
        };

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

    pub async fn remove(&self, id: usize, delete_files: bool) -> AppResult<()> {
        let sess = self.session().await?;
        if let Some(handle) = sess.get(TorrentIdOrHash::Id(id)) {
            let hash_hex = format!("{:?}", handle.info_hash())
                .trim_matches('"')
                .to_ascii_lowercase();
            if let Ok(mut guard) = self.meta_by_hash.lock() {
                guard.remove(&hash_hex);
            }
            self.persist_meta();
        }
        sess.delete(TorrentIdOrHash::Id(id), delete_files)
            .await
            .map_err(|e| AppError::Parse(e.to_string()))?;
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

        let mut items_with_order: Vec<(u64, P2pDownloadItem)> = sess.with_torrents(|iter| {
            iter.map(|(id, h)| {
                let hash_hex = format!("{:?}", h.info_hash())
                    .trim_matches('"')
                    .to_ascii_lowercase();
                let order = self
                    .meta_by_hash
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&hash_hex).map(|m| m.queue_order))
                    .unwrap_or(id as u64);
                (order, self.map_handle_to_item(id, h, qmap.get(&id).copied()))
            })
            .collect()
        });

        // Sort: Active downloading first -> Queued in order (#1, #2, #3...) -> Paused -> Completed
        items_with_order.sort_by(|(ord_a, a), (ord_b, b)| {
            let rank = |st: &str| match st {
                "downloading" | "initializing" => 0u8,
                "queued" => 1u8,
                "paused" => 2u8,
                "error" => 3u8,
                _ => 4u8,
            };
            rank(&a.state)
                .cmp(&rank(&b.state))
                .then_with(|| ord_a.cmp(ord_b))
                .then_with(|| a.id.cmp(&b.id))
        });

        let items: Vec<P2pDownloadItem> = items_with_order.into_iter().map(|(_, it)| it).collect();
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

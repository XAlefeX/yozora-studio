//! Motor de streaming: sessão librqbit própria (sem persistência, nada volta
//! depois de fechar), um stream por vez, RAM ou temporário esparso, pré-buffer
//! e limite de velocidade adaptativo. Ver ADR "Streaming sem disco".

use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent, Session, SessionOptions,
    TorrentStats,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::memory_storage::{MemoryStorageFactory, SharedPieces};
use super::pack::{PackEpisode, PackFile, is_video_name, order_pack};
use super::server::{StreamServer, StreamSource};
use super::throttle::{StorageKind, choose_storage, free_ram_bytes, rate_limit_for, target_buffer_secs};
use crate::episode_matcher::{EpisodeKind, parse_torrent_release};
use crate::error::{AppError, AppResult};
use crate::nyaa::FAST_PUBLIC_TRACKERS;

/// Metadados de um magnet guardados por este tempo (escolher/trocar episódio sem buscar de novo).
const LISTED_TTL: Duration = Duration::from_secs(30 * 60);
/// Sem nenhum peer depois disso → erro amigável (spec: 90 s).
const NO_PEERS_TIMEOUT: Duration = Duration::from_secs(90);
const SLOW_TIMEOUT: Duration = Duration::from_secs(240);
const PREBUFFER_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamStarted {
    pub url: String,
    pub file_name: String,
    pub file_size: u64,
    /// "ram" | "disk"
    pub storage: String,
    /// true = sessão de streaming própria; false = torrent da aba Downloads
    pub own_session: bool,
}

/// Episódios de um torrent na ordem de assistir (pacote de temporada/série).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackListing {
    pub info_hash: String,
    pub episodes: Vec<PackEpisode>,
}

/// Lista de arquivos + .torrent de um magnet já lido.
#[derive(Clone)]
struct ListedTorrent {
    at: Instant,
    info_hash: String,
    files: Vec<PackFile>,
    torrent_bytes: Vec<u8>,
    seen_peers: Vec<SocketAddr>,
}

/// Arquivo a tocar: o escolhido na lista do pacote (se for vídeo), senão o
/// episódio pedido pelo nome, senão o maior vídeo.
pub fn choose_file(files: &[PackFile], file_id: Option<usize>, episode: Option<u32>) -> Option<usize> {
    if let Some(id) = file_id
        && let Some(f) = files.iter().find(|f| f.file_id == id)
        && f.path.last().is_some_and(|n| is_video_name(n))
    {
        return Some(id);
    }
    let named: Vec<(String, u64)> =
        files.iter().map(|f| (f.path.last().cloned().unwrap_or_default(), f.size)).collect();
    pick_video_file(&named, episode).map(|i| files[i].file_id)
}

/// Arquivos de um torrent que já está na sessão (aba Downloads).
fn files_of(handle: &ManagedTorrent) -> AppResult<Vec<PackFile>> {
    handle
        .with_metadata(|m| {
            m.file_infos
                .iter()
                .enumerate()
                .map(|(i, fi)| PackFile {
                    file_id: i,
                    path: fi.relative_filename.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect(),
                    size: fi.len,
                })
                .collect()
        })
        .map_err(|e| AppError::Parse(e.to_string()))
}

/// Pacote de um torrent da aba Downloads.
pub fn pack_for_handle(handle: &ManagedTorrent, info_hash: &str) -> AppResult<PackListing> {
    Ok(PackListing { info_hash: info_hash.to_ascii_lowercase(), episodes: order_pack(&files_of(handle)?) })
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamProgress {
    /// "metadata" | "buffering" | "ready" | "playing"
    pub phase: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub down_rate: u64,
    pub peers: u32,
    pub storage: String,
    pub ram_bytes: u64,
    pub ready: bool,
}

struct ActiveStream {
    handle: Arc<ManagedTorrent>,
    /// Some = torrent da sessão de streaming (é removido ao parar)
    torrent_id: Option<usize>,
    file_id: usize,
    file_size: u64,
    storage: StorageKind,
    pieces: Option<Arc<SharedPieces>>,
    disk_dir: Option<PathBuf>,
    token: String,
    magnet: Option<String>,
    /// "Manter na biblioteca": entregue à aba Downloads quando o stream parar.
    keep: Option<KeepTarget>,
}

#[derive(Debug, Clone)]
pub struct KeepTarget {
    pub folder: PathBuf,
    pub title: String,
    pub episode_label: Option<String>,
    pub episode_number: Option<u32>,
    pub cover_url: Option<String>,
}

/// Arquivo de vídeo a tocar: o episódio pedido (pelo nome) ou o maior vídeo.
pub fn pick_video_file(files: &[(String, u64)], episode: Option<u32>) -> Option<usize> {
    let videos: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| is_video_name(name))
        .map(|(i, _)| i)
        .collect();
    if let Some(ep) = episode
        && let Some(i) = videos
            .iter()
            .copied()
            .find(|&i| matches!(parse_torrent_release(&files[i].0).kind, EpisodeKind::Single(e) if e == ep))
    {
        return Some(i);
    }
    videos.into_iter().max_by_key(|&i| files[i].1)
}

fn live_numbers(stats: &TorrentStats) -> (u64, u32) {
    let Some(live) = &stats.live else { return (0, 0) };
    let peers = serde_json::to_value(&live.snapshot)
        .ok()
        .and_then(|v| v.get("peer_stats").and_then(|p| p.get("live")).and_then(|n| n.as_u64()))
        .unwrap_or(0) as u32;
    (live.download_speed.as_bytes(), peers)
}

async fn read_range(handle: Arc<ManagedTorrent>, file_id: usize, start: u64, len: u64) -> anyhow::Result<()> {
    let mut s = Box::pin(handle.stream(file_id).await?);
    s.seek(SeekFrom::Start(start)).await?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut left = len;
    while left > 0 {
        let want = (left as usize).min(buf.len());
        let n = s.read(&mut buf[..want]).await?;
        if n == 0 {
            break;
        }
        left -= n as u64;
    }
    Ok(())
}

fn emit_progress(app: &AppHandle, p: &StreamProgress) {
    let _ = app.emit("stream-progress", p);
}

pub struct StreamEngine {
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    temp_root: PathBuf,
    server: tokio::sync::OnceCell<Arc<StreamServer>>,
    active: Mutex<Option<ActiveStream>>,
    downloads: Arc<crate::torrent_engine::TorrentEngine>,
    /// Magnets já lidos (chave = magnet), ver `LISTED_TTL`.
    listed: Mutex<HashMap<String, ListedTorrent>>,
}

impl StreamEngine {
    pub fn new(temp_root: PathBuf, downloads: Arc<crate::torrent_engine::TorrentEngine>) -> Self {
        Self {
            session: Default::default(),
            temp_root,
            server: Default::default(),
            active: Mutex::new(None),
            downloads,
            listed: Mutex::new(HashMap::new()),
        }
    }

    /// Lê (ou reaproveita) a lista de arquivos do magnet sem baixar vídeo nenhum.
    async fn list_magnet(&self, magnet: &str) -> AppResult<ListedTorrent> {
        let cached = self.listed.lock().ok().and_then(|g| g.get(magnet).cloned());
        if let Some(hit) = cached.filter(|l| l.at.elapsed() < LISTED_TTL) {
            return Ok(hit);
        }
        let sess = self.session().await?;
        let trackers: Vec<String> = FAST_PUBLIC_TRACKERS.iter().map(|s| (*s).to_string()).collect();
        let listed = tokio::time::timeout(
            NO_PEERS_TIMEOUT,
            sess.add_torrent(
                AddTorrent::from_url(magnet),
                Some(AddTorrentOptions { list_only: true, trackers: Some(trackers), ..Default::default() }),
            ),
        )
        .await
        .map_err(|_| AppError::Validation("Poucas fontes: ninguém compartilhando este torrent agora. Tente outro.".into()))?
        .map_err(|e| AppError::Parse(format!("torrent: {e}")))?;
        let AddTorrentResponse::ListOnly(lo) = listed else {
            return Err(AppError::Parse("resposta inesperada do motor de torrent".into()));
        };
        let out = ListedTorrent {
            at: Instant::now(),
            info_hash: format!("{:?}", lo.info_hash).trim_matches('"').to_ascii_lowercase(),
            files: lo
                .info
                .iter_file_details()
                .enumerate()
                .map(|(i, fd)| PackFile { file_id: i, path: fd.filename.to_vec(), size: fd.len })
                .collect(),
            torrent_bytes: lo.torrent_bytes.to_vec(),
            seen_peers: lo.seen_peers.clone(),
        };
        if let Ok(mut g) = self.listed.lock() {
            g.retain(|_, v| v.at.elapsed() < LISTED_TTL);
            g.insert(magnet.to_string(), out.clone());
        }
        Ok(out)
    }

    /// Episódios do pacote na ordem de assistir (só metadados; nada é baixado).
    pub async fn pack_for_magnet(&self, magnet: &str) -> AppResult<PackListing> {
        let l = self.list_magnet(magnet).await?;
        Ok(PackListing { info_hash: l.info_hash, episodes: order_pack(&l.files) })
    }

    /// Marca o stream atual para ir à biblioteca quando parar (o vídeo não é interrompido).
    pub fn mark_keep(&self, target: KeepTarget) -> AppResult<()> {
        let mut g = self.active.lock().map_err(|_| AppError::Parse("stream travado".into()))?;
        let a = g.as_mut().ok_or_else(|| AppError::Validation("Nada tocando agora.".into()))?;
        if a.magnet.is_none() {
            return Err(AppError::Validation("Este episódio já está na aba Downloads.".into()));
        }
        a.keep = Some(target);
        Ok(())
    }

    /// Apaga restos de streams de uma execução anterior (crash, fechamento abrupto).
    pub fn cleanup_leftovers(&self) {
        let _ = std::fs::remove_dir_all(&self.temp_root);
    }

    async fn server(&self) -> AppResult<Arc<StreamServer>> {
        self.server
            .get_or_try_init(|| async { StreamServer::start().await.map_err(AppError::from) })
            .await
            .cloned()
    }

    async fn session(&self) -> AppResult<Arc<Session>> {
        let mut guard = self.session.lock().await;
        if let Some(s) = guard.as_ref() {
            return Ok(Arc::clone(s));
        }
        std::fs::create_dir_all(&self.temp_root)?;
        let opts = SessionOptions {
            // DHT ligado, mas sem gravar nada em disco; sem porta de entrada.
            dht: Some(DhtSessionConfig { persistence: None, ..Default::default() }),
            persistence: None,
            fastresume: false,
            listen: None,
            trackers: FAST_PUBLIC_TRACKERS.iter().filter_map(|t| url::Url::parse(t).ok()).collect(),
            ..Default::default()
        };
        let s = Session::new_with_opts(self.temp_root.clone(), opts)
            .await
            .map_err(|e| AppError::Parse(format!("motor de streaming: {e}")))?;
        *guard = Some(Arc::clone(&s));
        Ok(s)
    }

    /// Assiste um magnet/URL .torrent sem baixar para a biblioteca. `file_id` é o
    /// arquivo escolhido na lista do pacote; sem ele vale o `episode` pelo nome.
    pub async fn start_magnet(
        &self,
        app: &AppHandle,
        magnet: &str,
        episode: Option<u32>,
        file_id: Option<usize>,
        storage_mode: &str,
    ) -> AppResult<StreamStarted> {
        self.stop().await;
        let sess = self.session().await?;
        emit_progress(app, &StreamProgress { phase: "metadata".into(), ..Default::default() });
        let trackers: Vec<String> = FAST_PUBLIC_TRACKERS.iter().map(|s| (*s).to_string()).collect();
        let listed = self.list_magnet(magnet).await?;
        let idx = choose_file(&listed.files, file_id, episode)
            .ok_or_else(|| AppError::Validation("Este torrent não tem arquivo de vídeo.".into()))?;
        let chosen = listed.files.iter().find(|f| f.file_id == idx).cloned().unwrap_or_else(|| listed.files[0].clone());
        let file_size = chosen.size;
        let storage = choose_storage(file_size, free_ram_bytes(), storage_mode);
        let info_hash = listed.info_hash.clone();
        let disk_dir = self.temp_root.join(&info_hash);
        let pieces = Arc::new(SharedPieces::default());
        let opts = AddTorrentOptions {
            only_files: Some(vec![idx]),
            overwrite: true,
            output_folder: Some(disk_dir.to_string_lossy().to_string()),
            storage_factory: (storage == StorageKind::Ram)
                .then(|| MemoryStorageFactory { pieces: Arc::clone(&pieces) }.boxed()),
            initial_peers: Some(listed.seen_peers.clone()),
            trackers: Some(trackers),
            ..Default::default()
        };
        let added = sess
            .add_torrent(AddTorrent::from_bytes(listed.torrent_bytes.clone()), Some(opts))
            .await
            .map_err(|e| AppError::Parse(format!("torrent: {e}")))?;
        let (tid, handle) = match added {
            AddTorrentResponse::Added(id, h) | AddTorrentResponse::AlreadyManaged(id, h) => (id, h),
            AddTorrentResponse::ListOnly(_) => return Err(AppError::Parse("torrent não foi adicionado".into())),
        };
        let active = ActiveStream {
            handle,
            torrent_id: Some(tid),
            file_id: idx,
            file_size,
            storage,
            pieces: (storage == StorageKind::Ram).then_some(pieces),
            disk_dir: (storage == StorageKind::Disk).then_some(disk_dir),
            token: String::new(),
            magnet: Some(magnet.to_string()),
            keep: None,
        };
        self.activate(app, active, chosen.path.last().cloned().unwrap_or_default()).await
    }

    /// Assiste um torrent que já está na aba Downloads (assistir enquanto baixa).
    /// `file_id` = episódio escolhido na lista do pacote.
    pub async fn start_existing(
        &self,
        app: &AppHandle,
        handle: Arc<ManagedTorrent>,
        file_id: Option<usize>,
    ) -> AppResult<StreamStarted> {
        self.stop().await;
        let files = files_of(&handle)?;
        let idx = choose_file(&files, file_id, None)
            .ok_or_else(|| AppError::Validation("Este torrent não tem arquivo de vídeo.".into()))?;
        let chosen = files.iter().find(|f| f.file_id == idx).cloned().unwrap_or_else(|| files[0].clone());
        let active = ActiveStream {
            handle,
            torrent_id: None,
            file_id: idx,
            file_size: chosen.size,
            storage: StorageKind::Disk,
            pieces: None,
            disk_dir: None,
            token: String::new(),
            magnet: None,
            keep: None,
        };
        self.activate(app, active, chosen.path.last().cloned().unwrap_or_default()).await
    }

    async fn activate(&self, app: &AppHandle, mut active: ActiveStream, file_name: String) -> AppResult<StreamStarted> {
        let server = self.server().await?;
        let (token, url) = server.register(StreamSource {
            torrent: Arc::clone(&active.handle),
            file_id: active.file_id,
            size: active.file_size,
            name: file_name.clone(),
            last_read: Arc::new(AtomicU64::new(0)),
        });
        active.token = token;
        let started = StreamStarted {
            url,
            file_name,
            file_size: active.file_size,
            storage: active.storage.as_str().into(),
            own_session: active.torrent_id.is_some(),
        };
        let (handle, file_id, size) = (Arc::clone(&active.handle), active.file_id, active.file_size);
        if let Ok(mut g) = self.active.lock() {
            *g = Some(active);
        }
        if let Err(e) = self.prebuffer(app, &handle, file_id, size).await {
            self.stop().await;
            return Err(e);
        }
        // Fim do arquivo (índice do MKV) em segundo plano: o mpv pede isso logo ao abrir.
        tokio::spawn(read_range(handle, file_id, size.saturating_sub(PREBUFFER_BYTES), PREBUFFER_BYTES.min(size)));
        Ok(started)
    }

    async fn prebuffer(&self, app: &AppHandle, handle: &Arc<ManagedTorrent>, file_id: usize, size: u64) -> AppResult<()> {
        let started = Instant::now();
        let head = read_range(Arc::clone(handle), file_id, 0, PREBUFFER_BYTES.min(size));
        tokio::pin!(head);
        let mut ticker = tokio::time::interval(Duration::from_millis(700));
        loop {
            tokio::select! {
                r = &mut head => {
                    r.map_err(|e| AppError::Parse(format!("stream: {e}")))?;
                    emit_progress(app, &self.progress_now("ready"));
                    return Ok(());
                }
                _ = ticker.tick() => {
                    let p = self.progress_now("buffering");
                    if p.peers == 0 && started.elapsed() > NO_PEERS_TIMEOUT {
                        return Err(AppError::Validation("Poucas fontes: nenhum peer em 90 s. Tente outro torrent.".into()));
                    }
                    if started.elapsed() > SLOW_TIMEOUT {
                        return Err(AppError::Validation("Torrent lento demais para assistir agora. Tente outro.".into()));
                    }
                    emit_progress(app, &p);
                }
            }
        }
    }

    /// Estado atual do stream (para a UI).
    pub fn progress_now(&self, phase: &str) -> StreamProgress {
        let Ok(g) = self.active.lock() else { return StreamProgress::default() };
        let Some(a) = g.as_ref() else { return StreamProgress::default() };
        let stats = a.handle.stats();
        let (down_rate, peers) = live_numbers(&stats);
        StreamProgress {
            phase: phase.into(),
            downloaded_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            down_rate,
            peers,
            storage: a.storage.as_str().into(),
            ram_bytes: a.pieces.as_ref().map(|p| p.allocated.load(Ordering::Relaxed)).unwrap_or(0),
            ready: phase == "ready" || phase == "playing",
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Para o stream: tira o torrent da sessão, apaga o temporário e solta a RAM.
    pub async fn stop(&self) {
        let Some(a) = self.active.lock().ok().and_then(|mut g| g.take()) else { return };
        if let Some(srv) = self.server.get() {
            srv.unregister(&a.token);
        }
        if let Some(tid) = a.torrent_id {
            let sess = self.session.lock().await.clone();
            if let Some(sess) = sess {
                let _ = sess.delete(TorrentIdOrHash::Id(tid), false).await;
                sess.ratelimits.set_download_bps(None);
            }
        }
        if let (Some(target), Some(magnet)) = (a.keep.clone(), a.magnet.clone())
            && let Err(e) = self.hand_off(&a, target, &magnet).await
        {
            eprintln!("[stream] manter na biblioteca falhou: {e}");
        }
        if let Some(dir) = a.disk_dir {
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir)).await;
        }
    }

    /// Limite adaptativo (só na sessão de streaming): mantém ~`buffer_minutes` à frente.
    pub fn tick_throttle(&self, position: f64, duration: f64, buffer_minutes: u32) {
        let Ok(g) = self.active.lock() else { return };
        let Some(a) = g.as_ref() else { return };
        if a.torrent_id.is_none() || duration <= 0.0 || a.file_size == 0 {
            return;
        }
        let bitrate = a.file_size as f64 / duration;
        let downloaded = a.handle.stats().progress_bytes as f64;
        let playback = (position / duration).clamp(0.0, 1.0) * a.file_size as f64;
        let ahead_secs = (downloaded - playback).max(0.0) / bitrate;
        let limit = rate_limit_for(ahead_secs, bitrate, target_buffer_secs(buffer_minutes, bitrate));
        if let Ok(s) = self.session.try_lock()
            && let Some(sess) = s.as_ref()
        {
            sess.ratelimits.set_download_bps(limit.and_then(NonZeroU32::new));
        }
    }

    /// Grava o que já chegou na pasta do anime e entrega o torrent à aba
    /// Downloads, que confere as peças e baixa só o que falta.
    async fn hand_off(&self, a: &ActiveStream, target: KeepTarget, magnet: &str) -> AppResult<()> {
        let (rel, file_offset) = a
            .handle
            .with_metadata(|m| (m.file_infos[a.file_id].relative_filename.clone(), m.file_infos[a.file_id].offset_in_torrent))
            .map_err(|e| AppError::Parse(e.to_string()))?;
        let dest = target.folder.join(&rel);
        let src_on_disk = a.disk_dir.as_ref().map(|d| d.join(&rel));
        let (storage, pieces, file_size) = (a.storage, a.pieces.clone(), a.file_size);
        tokio::task::spawn_blocking(move || -> AppResult<()> {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match (storage, src_on_disk, pieces) {
                (StorageKind::Disk, Some(src), _) => {
                    if std::fs::rename(&src, &dest).is_err() {
                        std::fs::copy(&src, &dest)?;
                    }
                }
                (StorageKind::Ram, _, Some(p)) => write_pieces_to_file(&p, &dest, file_offset, file_size)?,
                _ => {}
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::Parse(e.to_string()))??;
        self.downloads
            .add_download_into_folder_with(
                magnet,
                &target.title,
                target.episode_label,
                target.episode_number,
                target.cover_url,
                target.folder,
                Some(vec![a.file_id]),
            )
            .await?;
        Ok(())
    }
}

/// Copia as peças em RAM para o arquivo final (trechos que faltam ficam vazios).
fn write_pieces_to_file(pieces: &SharedPieces, dest: &std::path::Path, file_offset: u64, file_size: u64) -> AppResult<()> {
    use std::io::{Seek, Write};
    let piece_len = pieces.piece_len.load(Ordering::Relaxed).max(1);
    let mut f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dest)?;
    f.set_len(file_size)?;
    let map = pieces.map.read().map_err(|_| AppError::Parse("peças travadas".into()))?;
    let (file_start, file_end) = (file_offset, file_offset + file_size);
    for (idx, bytes) in map.iter() {
        let piece_start = idx * piece_len;
        let (s, e) = (piece_start.max(file_start), (piece_start + piece_len).min(file_end));
        if s >= e {
            continue;
        }
        f.seek(std::io::SeekFrom::Start(s - file_start))?;
        f.write_all(&bytes[(s - piece_start) as usize..(e - piece_start) as usize])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_video_file_prefers_episode_then_largest() {
        let files = vec![
            ("[SubsPlease] Frieren - 01 (1080p).mkv".to_string(), 1_400),
            ("[SubsPlease] Frieren - 02 (1080p).mkv".to_string(), 1_300),
            ("Extras/NCOP.mkv".to_string(), 100),
            ("leia-me.txt".to_string(), 99_999),
        ];
        assert_eq!(pick_video_file(&files, Some(2)), Some(1));
        assert_eq!(pick_video_file(&files, Some(9)), Some(0), "episódio ausente → maior vídeo");
        assert_eq!(pick_video_file(&files, None), Some(0));
        assert_eq!(pick_video_file(&[("a.txt".to_string(), 5)], None), None);
    }

    #[test]
    fn choose_file_prefers_the_episode_picked_from_the_pack() {
        let f = |id: usize, name: &str, size: u64| PackFile { file_id: id, path: vec!["Naruto".into(), name.into()], size };
        let files = vec![f(0, "Naruto - 001.mkv", 300), f(1, "Naruto - 002.mkv", 900), f(2, "leia-me.txt", 5)];
        assert_eq!(choose_file(&files, Some(0), None), Some(0), "arquivo escolhido na lista ganha do maior");
        assert_eq!(choose_file(&files, Some(2), None), Some(1), "índice que não é vídeo é ignorado");
        assert_eq!(choose_file(&files, Some(99), Some(1)), Some(0), "índice inválido cai no episódio pedido");
        assert_eq!(choose_file(&files, None, None), Some(1));
    }
}

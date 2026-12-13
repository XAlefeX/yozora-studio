//! Player embutido: comandos Tauri, eventos para o React e progresso.
//! Fluxo: `player_open` (fonte → URL/arquivo, janela host, mpv) → eventos
//! `player-state` / `player-input` / `player-ended` / `stream-progress` →
//! `player_close` (salva, fecha o mpv, para o stream, solta a fila).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};

use super::layout::{HoleRect, Rect, layout_changed};
use super::mpv_client::{EventCallback, MpvEvent, MpvPlayer};
use super::mpv_ffi::MpvApi;
use super::progress::{ProgressStore, WatchProgress, resume_position};
use crate::app_settings::{AppSettingsStore, PlayerSettings};
use crate::commands::AppState;
use crate::error::{AppError, AppResult};
use crate::stream::engine::{PackListing, StreamEngine, StreamStarted};

#[cfg(windows)]
use super::embed_win::{HostWindow, set_input_handler};

/// Propriedades do mpv que o React acompanha (barra, menus e menu do botão direito).
const OBSERVED: [&str; 21] = [
    "deband",
    "deinterlace",
    "sub-scale",
    "video-aspect-override",
    "audio-delay",
    "contrast",
    "saturation",
    "time-pos",
    "duration",
    "pause",
    "volume",
    "mute",
    "speed",
    "track-list",
    "chapter-list",
    "paused-for-cache",
    "demuxer-cache-time",
    "aid",
    "sid",
    "sub-delay",
    "eof-reached",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PlayerSource {
    File {
        path: String,
    },
    Magnet {
        magnet: String,
        #[serde(default)]
        episode: Option<u32>,
        /// Arquivo escolhido na lista do pacote (temporada/série inteira).
        #[serde(default, rename = "fileId", skip_serializing_if = "Option::is_none")]
        file_id: Option<usize>,
    },
    P2p {
        #[serde(rename = "torrentId")]
        torrent_id: usize,
        /// O id do librqbit pode mudar entre sessões; o hash encontra o mesmo torrent.
        #[serde(default, rename = "infoHash", skip_serializing_if = "Option::is_none")]
        info_hash: Option<String>,
        #[serde(default, rename = "fileId", skip_serializing_if = "Option::is_none")]
        file_id: Option<usize>,
    },
}

/// Pedido do front. Também é guardado (sem `startAt`) para reabrir pelo "Continuar assistindo".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerOpenRequest {
    pub source: PlayerSource,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Chave do progresso (ex.: "anime:<anilistId>:ep:3").
    pub progress_key: String,
    #[serde(default)]
    pub mal_id: Option<u64>,
    #[serde(default)]
    pub episode: Option<u32>,
    #[serde(default)]
    pub start_at: Option<f64>,
    /// Filmes/séries: baixa a legenda e carrega no vídeo (temporário).
    #[serde(default)]
    pub subtitle_track: Option<SubtitleRequest>,
    /// "anime" | "movie" | "series": em qual "Continuar assistindo" aparece.
    #[serde(default)]
    pub category: Option<String>,
    /// Junta os episódios da mesma obra no "Continuar assistindo".
    #[serde(default)]
    pub group_key: Option<String>,
    /// Argumentos de `library_toggle_unit` para marcar como assistido ao passar de 90%
    /// (o front repete ao retomar pelo "Continuar assistindo").
    #[serde(default)]
    pub watched_unit: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleRequest {
    pub imdb_id: String,
    pub media_type: String,
    pub title: String,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
    #[serde(default)]
    pub release_hint: Option<String>,
    #[serde(default = "default_sub_lang")]
    pub lang: String,
}

fn default_sub_lang() -> String {
    "pt-BR".into()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerOpened {
    pub title: String,
    pub resumed_from: Option<f64>,
    pub stream: Option<StreamStarted>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerAvailability {
    pub available: bool,
    pub reason: Option<String>,
    pub version: Option<String>,
}

#[derive(Default)]
struct Media {
    open: bool,
    key: String,
    title: String,
    subtitle: Option<String>,
    cover_url: Option<String>,
    mal_id: Option<u64>,
    episode: Option<u32>,
    category: Option<String>,
    group_key: Option<String>,
    reopen: Option<Value>,
    position: f64,
    duration: f64,
    last_saved_ms: u64,
    last_throttle_ms: u64,
    last_emit_ms: u64,
    skip_requested: bool,
}

impl Media {
    fn to_progress(&self) -> WatchProgress {
        WatchProgress {
            key: self.key.clone(),
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            cover_url: self.cover_url.clone(),
            position: self.position,
            duration: self.duration,
            updated_at: chrono::Utc::now().to_rfc3339(),
            finished: false,
            category: self.category.clone(),
            group_key: self.group_key.clone(),
            reopen: self.reopen.clone(),
        }
    }
}

/// Quando gravar o progresso: a cada 5 s tocando e na hora em que pausa (fechar
/// pela bandeja ou desligar o PC com o vídeo pausado não perde a posição).
fn should_save_progress(name: &str, value: &Value, now_ms: u64, last_saved_ms: u64) -> bool {
    match name {
        "pause" => value.as_bool() == Some(true),
        "time-pos" | "duration" => now_ms.saturating_sub(last_saved_ms) >= 5_000,
        _ => false,
    }
}

/// Propriedades que o menu do botão direito pode mudar (lista fechada).
fn menu_property(action: &str) -> Option<&'static str> {
    Some(match action {
        "set-deband" => "deband",
        "set-deinterlace" => "deinterlace",
        "set-sub-scale" => "sub-scale",
        "set-aspect" => "video-aspect-override",
        "set-audio-delay" => "audio-delay",
        "set-contrast" => "contrast",
        "set-saturation" => "saturation",
        _ => return None,
    })
}

/// Liga/desliga vindo do front (`true`/`false`) no formato do mpv (`yes`/`no`).
fn mpv_value(v: &str) -> &str {
    match v {
        "true" => "yes",
        "false" => "no",
        other => other,
    }
}

#[derive(Clone)]
struct Runtime {
    player: Arc<MpvPlayer>,
    #[cfg(windows)]
    host: HostWindow,
}

struct Shared {
    progress: ProgressStore,
    api: OnceLock<Result<Arc<MpvApi>, String>>,
    runtime: Mutex<Option<Runtime>>,
    media: Mutex<Media>,
    snapshot: Mutex<serde_json::Map<String, Value>>,
    /// Último layout aplicado na janela do vídeo (evita redesenho repetido → pisca).
    last_layout: Mutex<Option<(Rect, Vec<HoleRect>)>>,
}

pub struct PlayerManager {
    shared: Arc<Shared>,
}

fn now_ms() -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn base_options(prefs: &PlayerSettings) -> Vec<(String, String)> {
    [
        // Imagem e som: portable_config/mpv.conf do usuário, sem SVP, OSC e janela
        ("vo", "gpu-next,gpu,"),
        ("hwdec", "auto-safe"),
        ("hwdec-codecs", "all"),
        ("d3d11-flip", "no"), // necessário para respeitar os recortes da janela
        ("target-colorspace-hint", "yes"),
        ("tone-mapping", "spline"),
        ("icc-profile-auto", "no"),
        ("deband", "yes"),
        ("contrast", "5"),
        ("saturation", "3"),
        ("hr-seek-framedrop", "no"),
        ("volume", "70"),
        ("volume-max", "120"),
        ("sub-color", "#dadee3"),
        ("sub-font-size", "36"),
        ("blend-subtitles", "yes"),
        ("audio-file-auto", "fuzzy"),
        // Interface: tudo pelo React
        ("keep-open", "yes"),
        ("idle", "yes"),
        ("force-window", "yes"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("input-cursor", "no"),
        ("cursor-autohide", "no"),
        ("ytdl", "no"),
        ("load-stats-overlay", "no"),
        ("load-console", "no"),
        ("load-auto-profiles", "no"),
        ("terminal", "no"),
        ("msg-level", "all=warn"),
        // Cache só em RAM
        ("cache", "yes"),
        ("demuxer-max-bytes", "64MiB"),
        ("demuxer-max-back-bytes", "16MiB"),
        ("cache-on-disk", "no"),
        ("network-timeout", "60"),
        ("sub-auto", "fuzzy"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .chain([("alang".to_string(), prefs.audio_langs.clone()), ("slang".to_string(), prefs.sub_langs.clone())])
    .collect()
}

fn event_callback(app: AppHandle, shared: Arc<Shared>, stream: Arc<StreamEngine>) -> EventCallback {
    Box::new(move |ev| match ev {
        MpvEvent::Property { name, value } => {
            let now = now_ms();
            let mut emit_now = !matches!(name.as_str(), "time-pos" | "demuxer-cache-time");
            if let Ok(mut snap) = shared.snapshot.lock() {
                snap.insert(name.clone(), value.clone());
            }
            if name == "pause"
                && let Ok(mut m) = shared.media.lock()
                && m.open
                && m.duration > 0.0
                && should_save_progress(&name, &value, now, m.last_saved_ms)
            {
                m.last_saved_ms = now;
                shared.progress.record(m.to_progress());
            }
            if (name == "time-pos" || name == "duration")
                && let Ok(mut m) = shared.media.lock()
            {
                if let Some(v) = value.as_f64() {
                    if name == "time-pos" { m.position = v } else { m.duration = v }
                }
                if m.open && m.duration > 0.0 && should_save_progress(&name, &value, now, m.last_saved_ms) {
                    m.last_saved_ms = now;
                    shared.progress.record(m.to_progress());
                }
                if now.saturating_sub(m.last_throttle_ms) >= 2_000 {
                    m.last_throttle_ms = now;
                    let minutes = app.state::<AppSettingsStore>().get().player.buffer_minutes;
                    stream.tick_throttle(m.position, m.duration, minutes);
                    if stream.is_active() {
                        let _ = app.emit("stream-progress", stream.progress_now("playing"));
                    }
                }
                if !m.skip_requested
                    && m.duration > 0.0
                    && let (Some(mal), Some(ep)) = (m.mal_id, m.episode)
                {
                    m.skip_requested = true;
                    let (app2, duration) = (app.clone(), m.duration);
                    tauri::async_runtime::spawn(async move {
                        let http = app2.state::<AppState>().http.clone();
                        let intervals = super::aniskip::fetch_skip_times(&http, mal, ep, duration).await;
                        let _ = app2.emit("player-skip", json!({ "intervals": intervals }));
                    });
                }
                if now.saturating_sub(m.last_emit_ms) >= 250 {
                    m.last_emit_ms = now;
                    emit_now = true;
                }
            }
            if emit_now && let Ok(snap) = shared.snapshot.lock() {
                let _ = app.emit("player-state", &*snap);
            }
        }
        MpvEvent::EndFile { reason, error } => {
            let _ = app.emit("player-ended", json!({ "reason": reason, "error": error }));
        }
        MpvEvent::FileLoaded => {
            let _ = app.emit("player-file-loaded", ());
        }
        MpvEvent::Log { level, text } if level == "error" || level == "fatal" => {
            eprintln!("[mpv] {text}");
        }
        _ => {}
    })
}

impl PlayerManager {
    pub fn new(progress_path: std::path::PathBuf) -> Self {
        Self {
            shared: Arc::new(Shared {
                progress: ProgressStore::load(progress_path),
                api: OnceLock::new(),
                runtime: Mutex::new(None),
                media: Mutex::new(Media::default()),
                snapshot: Mutex::new(serde_json::Map::new()),
                last_layout: Mutex::new(None),
            }),
        }
    }

    fn api(&self) -> Result<Arc<MpvApi>, String> {
        self.shared
            .api
            .get_or_init(|| {
                let path = super::find_libmpv()
                    .ok_or_else(|| "Componente do player (libmpv-2.dll) não encontrado ao lado do Yozora.".to_string())?;
                MpvApi::load(&path).map(Arc::new)
            })
            .clone()
    }

    fn player(&self) -> AppResult<Arc<MpvPlayer>> {
        self.shared
            .runtime
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|r| Arc::clone(&r.player)))
            .ok_or_else(|| AppError::Validation("Nenhum vídeo aberto.".into()))
    }

    /// Grava a posição exata agora (fechar o player, sair do app).
    pub fn save_now(&self) {
        if let Ok(m) = self.shared.media.lock()
            && m.open
            && m.duration > 0.0
        {
            self.shared.progress.record(m.to_progress());
        }
    }

    #[cfg(windows)]
    async fn ensure_runtime(
        &self,
        app: &AppHandle,
        api: Arc<MpvApi>,
        prefs: &PlayerSettings,
        stream: Arc<StreamEngine>,
    ) -> AppResult<Arc<MpvPlayer>> {
        if let Ok(player) = self.player() {
            return Ok(player);
        }
        let win = app.get_webview_window("main").ok_or_else(|| AppError::Parse("janela principal não existe".into()))?;
        let parent = win.hwnd().map_err(|e| AppError::Parse(e.to_string()))?.0 as isize;
        let size = win.inner_size().map_err(|e| AppError::Parse(e.to_string()))?;
        let full = Rect { x: 0, y: 0, w: size.width as i32, h: size.height as i32 };
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let created = HostWindow::create(parent).inspect(|h| {
                h.set_layout(full, &[]);
                h.show(true);
            });
            let _ = tx.send(created);
        })
        .map_err(|e| AppError::Parse(e.to_string()))?;
        let host = rx
            .await
            .map_err(|e| AppError::Parse(e.to_string()))?
            .map_err(AppError::Parse)?;
        let app_input = app.clone();
        set_input_handler(Some(Box::new(move |input| {
            let _ = app_input.emit("player-input", &input);
        })));
        let callback = event_callback(app.clone(), Arc::clone(&self.shared), stream);
        let opts = base_options(prefs);
        let wid = host.hwnd() as i64;
        let created = tokio::task::spawn_blocking(move || {
            let o: Vec<(&str, &str)> = opts.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            MpvPlayer::new(api, Some(wid), &o, callback)
        })
        .await
        .map_err(|e| AppError::Parse(e.to_string()))?;
        let player = match created {
            Ok(p) => Arc::new(p),
            Err(e) => {
                set_input_handler(None);
                let _ = app.run_on_main_thread(move || host.destroy());
                return Err(AppError::Parse(e));
            }
        };
        for prop in OBSERVED {
            let _ = player.observe(prop);
        }
        if let Ok(mut g) = self.shared.runtime.lock() {
            *g = Some(Runtime { player: Arc::clone(&player), host });
        }
        Ok(player)
    }

    #[cfg(not(windows))]
    async fn ensure_runtime(
        &self,
        _app: &AppHandle,
        _api: Arc<MpvApi>,
        _prefs: &PlayerSettings,
        _stream: Arc<StreamEngine>,
    ) -> AppResult<Arc<MpvPlayer>> {
        Err(AppError::Validation("O player embutido só existe no Windows.".into()))
    }
}

impl PlayerManager {
    /// Diagnóstico (testes ao vivo): lê uma propriedade do mpv aberto.
    #[cfg(debug_assertions)]
    pub fn debug_property(&self, name: &str) -> Option<String> {
        self.player().ok()?.get_property(name)
    }
}

fn shader_dir(app: &AppHandle) -> std::path::PathBuf {
    app.path().app_data_dir().unwrap_or_default().join("shaders")
}

fn apply_anime4k(app: &AppHandle, player: &MpvPlayer, mode: &str) -> AppResult<()> {
    let legacy = matches!(mode, "light" | "strong");
    if !legacy && !super::anime4k::ANIME4K_MODES.contains(&mode) {
        return Err(AppError::Validation(format!("Modo Anime4K desconhecido: {mode}")));
    }
    let chain = super::anime4k::shader_chain(mode, &shader_dir(app)).map_err(AppError::Parse)?;
    player.set_property("glsl-shaders", &chain).map_err(AppError::Parse)
}

#[tauri::command]
pub fn player_availability(state: State<'_, PlayerManager>) -> PlayerAvailability {
    match state.api() {
        Ok(api) => PlayerAvailability { available: true, reason: None, version: Some(api.api_version()) },
        Err(reason) => PlayerAvailability { available: false, reason: Some(reason), version: None },
    }
}

#[tauri::command]
pub async fn player_open(
    app: AppHandle,
    state: State<'_, PlayerManager>,
    stream: State<'_, Arc<StreamEngine>>,
    settings: State<'_, AppSettingsStore>,
    core: State<'_, AppState>,
    req: PlayerOpenRequest,
) -> AppResult<PlayerOpened> {
    let api = state.api().map_err(AppError::Validation)?;
    let prefs = settings.get().player;
    state.save_now();

    let (target, stream_info) = match &req.source {
        PlayerSource::File { path } => {
            if !Path::new(path).is_file() {
                return Err(AppError::Validation("Arquivo não encontrado no disco.".into()));
            }
            stream.stop().await;
            (path.clone(), None)
        }
        PlayerSource::Magnet { magnet, episode, file_id } => {
            if prefs.pause_downloads {
                core.torrent.set_hold_for_stream(true).await;
            }
            match stream.start_magnet(&app, magnet, episode.or(req.episode), *file_id, &prefs.storage_mode).await {
                Ok(s) => (s.url.clone(), Some(s)),
                Err(e) => {
                    core.torrent.set_hold_for_stream(false).await;
                    return Err(e);
                }
            }
        }
        PlayerSource::P2p { torrent_id, info_hash, file_id } => {
            // O hash manda: o id pode ser de outra sessão do librqbit.
            let handle = match info_hash {
                Some(hash) => core.torrent.handle_by_hash(hash).await,
                None => core.torrent.handle_by_id(*torrent_id).await,
            }
            .ok_or_else(|| AppError::Validation("Download não encontrado.".into()))?;
            let s = stream.start_existing(&app, handle, *file_id).await?;
            (s.url.clone(), Some(s))
        }
    };

    let player = state.ensure_runtime(&app, api, &prefs, Arc::clone(&stream)).await?;
    let resumed_from = req
        .start_at
        .or_else(|| state.shared.progress.get(&req.progress_key).and_then(|p| resume_position(&p)));
    let reopen = serde_json::to_value(PlayerOpenRequest { start_at: None, ..req.clone() }).ok();
    if let Ok(mut m) = state.shared.media.lock() {
        *m = Media {
            open: true,
            key: req.progress_key.clone(),
            title: req.title.clone(),
            subtitle: req.subtitle.clone(),
            cover_url: req.cover_url.clone(),
            mal_id: req.mal_id,
            episode: req.episode,
            category: req.category.clone(),
            group_key: req.group_key.clone(),
            reopen,
            ..Media::default()
        };
    }
    if let Ok(mut s) = state.shared.snapshot.lock() {
        s.clear();
    }
    let title_line = match &req.subtitle {
        Some(sub) => format!("{} · {sub}", req.title),
        None => req.title.clone(),
    };
    let _ = player.set_property("force-media-title", &title_line);
    let _ = player.set_property("alang", &prefs.audio_langs);
    let _ = player.set_property("slang", &prefs.sub_langs);
    let _ = apply_anime4k(&app, &player, &prefs.anime4k);
    let start = resumed_from.map(|s| format!("start={s:.1}")).unwrap_or_else(|| "start=none".into());
    player.command(&["loadfile", &target, "replace", "-1", &start]).map_err(AppError::Parse)?;
    let _ = player.set_property("pause", "no");
    if let Some(sub) = req.subtitle_track.clone() {
        let http = core.http.clone();
        let dir = app
            .path()
            .app_local_data_dir()
            .unwrap_or_default()
            .join("stream_tmp")
            .join("subs");
        let (player_sub, app_sub) = (Arc::clone(&player), app.clone());
        tauri::async_runtime::spawn(async move {
            let _ = std::fs::create_dir_all(&dir);
            let found = crate::subtitles::download_best_subtitle_for_lang(
                &http,
                &sub.imdb_id,
                &sub.media_type,
                &sub.title,
                sub.season,
                sub.episode,
                sub.release_hint.as_deref(),
                &dir,
                &sub.lang,
            )
            .await;
            if let Ok(Some(f)) = found
                && player_sub.command(&["sub-add", &f.saved_path, "select"]).is_ok()
            {
                let _ = app_sub.emit("player-subtitle", json!({ "lang": f.lang, "file": f.file_name }));
            }
        });
    }
    Ok(PlayerOpened { title: title_line, resumed_from, stream: stream_info })
}

#[tauri::command]
pub fn player_command(
    app: AppHandle,
    state: State<'_, PlayerManager>,
    action: String,
    value: Option<Value>,
) -> AppResult<()> {
    let player = state.player()?;
    let v = value
        .as_ref()
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let r = match action.as_str() {
        "toggle-pause" => player.command_async(&["cycle", "pause"]),
        "set-pause" => player.set_property("pause", if v == "true" { "yes" } else { "no" }),
        "seek-relative" => player.command_async(&["seek", &v, "relative+exact"]),
        "seek-absolute" => player.command_async(&["seek", &v, "absolute"]),
        "set-volume" => player.set_property("volume", &v),
        "toggle-mute" => player.command_async(&["cycle", "mute"]),
        "set-speed" => player.set_property("speed", &v),
        "set-audio" => player.set_property("aid", &v),
        "set-sub" => player.set_property("sid", &v),
        "set-sub-delay" => player.set_property("sub-delay", &v),
        "set-sub-pos" => player.set_property("sub-pos", &v),
        "set-anime4k" => return apply_anime4k(&app, &player, &v),
        "stop" => player.command_async(&["stop"]),
        other => match menu_property(other) {
            Some(prop) => player.set_property(prop, mpv_value(&v)),
            None => Err(format!("ação desconhecida: {other}")),
        },
    };
    r.map_err(AppError::Parse)
}

#[tauri::command]
pub fn player_set_layout(
    app: AppHandle,
    state: State<'_, PlayerManager>,
    video: Rect,
    holes: Vec<HoleRect>,
) -> AppResult<()> {
    #[cfg(windows)]
    {
        let host = state.shared.runtime.lock().ok().and_then(|g| g.as_ref().map(|r| r.host));
        if let Some(host) = host {
            if let Ok(mut last) = state.shared.last_layout.lock() {
                if !layout_changed(last.as_ref(), &video, &holes) {
                    return Ok(());
                }
                *last = Some((video, holes.clone()));
            }
            app.run_on_main_thread(move || host.set_layout(video, &holes))
                .map_err(|e| AppError::Parse(e.to_string()))?;
        }
    }
    #[cfg(not(windows))]
    let _ = (app, state, video, holes);
    Ok(())
}

#[tauri::command]
pub async fn player_close(
    app: AppHandle,
    state: State<'_, PlayerManager>,
    stream: State<'_, Arc<StreamEngine>>,
    core: State<'_, AppState>,
) -> AppResult<()> {
    state.save_now();
    if let Ok(mut m) = state.shared.media.lock() {
        m.open = false;
    }
    let runtime = state.shared.runtime.lock().ok().and_then(|mut g| g.take());
    if let Some(rt) = runtime {
        #[cfg(windows)]
        set_input_handler(None);
        // Último Arc do mpv cai numa thread de bloqueio (nunca na thread de eventos).
        let player = rt.player;
        let _ = tokio::task::spawn_blocking(move || drop(player)).await;
        #[cfg(windows)]
        {
            let host = rt.host;
            let _ = app.run_on_main_thread(move || host.destroy());
        }
    }
    // Janela do vídeo destruída: a próxima precisa receber o layout de novo.
    if let Ok(mut last) = state.shared.last_layout.lock() {
        *last = None;
    }
    stream.stop().await;
    core.torrent.set_hold_for_stream(false).await;
    if let Ok(mut s) = state.shared.snapshot.lock() {
        s.clear();
    }
    let _ = app.emit("player-closed", ());
    Ok(())
}

#[tauri::command]
pub fn player_set_fullscreen(app: AppHandle, on: bool) -> AppResult<()> {
    let win = app.get_webview_window("main").ok_or_else(|| AppError::Parse("janela principal não existe".into()))?;
    win.set_fullscreen(on).map_err(|e| AppError::Parse(e.to_string()))
}

#[tauri::command]
pub fn watch_progress_list(state: State<'_, PlayerManager>) -> Vec<WatchProgress> {
    state.shared.progress.list()
}

/// Episódios de um magnet na ordem de assistir (pacote de temporada/série). Só lê
/// os metadados do torrent; nada é baixado e o vídeo que estiver tocando segue.
#[tauri::command]
pub async fn stream_pack_list(stream: State<'_, Arc<StreamEngine>>, magnet: String) -> AppResult<PackListing> {
    stream.pack_for_magnet(&magnet).await
}

/// Mesmo para um torrent da aba Downloads (achado pelo infohash).
#[tauri::command]
pub async fn stream_pack_list_p2p(core: State<'_, AppState>, info_hash: String) -> AppResult<PackListing> {
    let handle = core
        .torrent
        .handle_by_hash(&info_hash)
        .await
        .ok_or_else(|| AppError::Validation("Download não encontrado.".into()))?;
    crate::stream::engine::pack_for_handle(&handle, &info_hash)
}

/// "Continuar assistindo" de uma categoria ("anime" | "movie" | "series").
#[tauri::command]
pub fn watch_continue_list(state: State<'_, PlayerManager>, category: String) -> Vec<WatchProgress> {
    super::progress::continue_watching(state.shared.progress.list(), &category)
}

#[tauri::command]
pub fn watch_history_remove(state: State<'_, PlayerManager>, key: String) -> bool {
    state.shared.progress.remove(&key)
}

#[tauri::command]
pub fn stream_status(stream: State<'_, Arc<StreamEngine>>) -> Value {
    json!(stream.progress_now("playing"))
}

/// "Manter na biblioteca": quando o player fechar, o que já chegou vai para a
/// pasta do anime e a aba Downloads baixa o resto. O vídeo não é interrompido.
#[tauri::command]
pub fn stream_keep(
    stream: State<'_, Arc<StreamEngine>>,
    folder: String,
    title: String,
    episode_label: Option<String>,
    episode_number: Option<u32>,
    cover_url: Option<String>,
) -> AppResult<()> {
    stream.mark_keep(crate::stream::engine::KeepTarget {
        folder: folder.into(),
        title,
        episode_label,
        episode_number,
        cover_url,
    })
}

/// Arquivo do episódio `episode` dentro de `folder` (até 2 níveis de subpasta).
pub fn find_episode_file(dir: &Path, episode: u32, depth: u8) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if depth < 2 {
                subdirs.push(entry.path());
            }
            continue;
        }
        let name = entry.file_name();
        let Some(n) = name.to_str() else { continue };
        if !crate::episode_matcher::is_video_filename(&n.to_lowercase()) {
            continue;
        }
        if matches!(
            crate::episode_matcher::parse_torrent_release(n).kind,
            crate::episode_matcher::EpisodeKind::Single(x) if x == episode
        ) {
            return Some(entry.path());
        }
    }
    subdirs.into_iter().find_map(|d| find_episode_file(&d, episode, depth + 1))
}

#[tauri::command]
pub async fn player_find_episode_file(folder: String, episode: u32) -> Option<String> {
    tokio::task::spawn_blocking(move || find_episode_file(Path::new(&folder), episode, 0))
        .await
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_episode_file_matches_episode_in_subfolder() {
        let d = tempfile::tempdir().unwrap();
        let season = d.path().join("Season 1");
        std::fs::create_dir(&season).unwrap();
        std::fs::write(d.path().join("[SubsPlease] Frieren - 01 (1080p).mkv"), b"x").unwrap();
        std::fs::write(season.join("[SubsPlease] Frieren - 02 (1080p).mkv"), b"x").unwrap();
        std::fs::write(d.path().join("[SubsPlease] Frieren - 03 (1080p).mkv.part"), b"x").unwrap();
        assert_eq!(find_episode_file(d.path(), 2, 0), Some(season.join("[SubsPlease] Frieren - 02 (1080p).mkv")));
        assert_eq!(find_episode_file(d.path(), 3, 0), None, "arquivo incompleto não conta");
        assert_eq!(find_episode_file(d.path(), 9, 0), None);
    }

    #[test]
    fn base_options_follow_the_users_mpv_conf() {
        let opts = base_options(&PlayerSettings::default());
        let get = |k: &str| opts.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        // portable_config/mpv.conf do usuário (sem as partes do SVP/OSC/janela)
        for (k, v) in [
            ("hwdec-codecs", "all"),
            ("hr-seek-framedrop", "no"),
            ("sub-color", "#dadee3"),
            ("sub-font-size", "36"),
            ("blend-subtitles", "yes"),
            ("volume", "70"),
            ("volume-max", "120"),
            ("contrast", "5"),
            ("saturation", "3"),
            ("sub-auto", "fuzzy"),
            ("audio-file-auto", "fuzzy"),
            ("icc-profile-auto", "no"),
            ("tone-mapping", "spline"),
        ] {
            assert_eq!(get(k), Some(v), "opção {k}");
        }
        let prefs = PlayerSettings::default();
        assert_eq!(get("alang"), Some(prefs.audio_langs.as_str()));
        assert_eq!(get("slang"), Some(prefs.sub_langs.as_str()));
        assert_eq!(get("d3d11-flip"), Some("no"), "o recorte da janela continua exigindo isso");
    }

    #[test]
    fn progress_is_saved_every_5s_while_playing_and_right_when_paused() {
        assert!(should_save_progress("pause", &json!(true), 1_000, 900), "pausou: grava na hora");
        assert!(!should_save_progress("pause", &json!(false), 99_000, 0));
        assert!(should_save_progress("time-pos", &json!(12.0), 10_000, 4_000));
        assert!(!should_save_progress("time-pos", &json!(12.0), 6_000, 4_000));
        assert!(!should_save_progress("volume", &json!(50), 99_000, 0));
    }

    #[test]
    fn menu_only_sets_whitelisted_mpv_properties() {
        assert_eq!(menu_property("set-deband"), Some("deband"));
        assert_eq!(menu_property("set-deinterlace"), Some("deinterlace"));
        assert_eq!(menu_property("set-sub-scale"), Some("sub-scale"));
        assert_eq!(menu_property("set-aspect"), Some("video-aspect-override"));
        assert_eq!(menu_property("set-audio-delay"), Some("audio-delay"));
        assert_eq!(menu_property("set-contrast"), Some("contrast"));
        assert_eq!(menu_property("set-saturation"), Some("saturation"));
        assert_eq!(menu_property("set-glsl-shaders"), None, "shaders só pelos modos Anime4K");
        assert_eq!(menu_property("set-input-ipc-server"), None);
        assert_eq!(mpv_value("true"), "yes");
        assert_eq!(mpv_value("false"), "no");
        assert_eq!(mpv_value("1.1"), "1.1");
    }
}

//! Validação do embutimento (Fase 0) — só em debug, e só com a variável
//! `YOZORA_PLAYER_SPIKE=<caminho de um vídeo>`. Abre o mpv sobre a janela com um
//! recorte no canto inferior esquerdo e grava um relatório em
//! `%TEMP%\yozora_player_probe.json`.

use super::embed_win::HostWindow;
use super::layout::{HoleRect, Rect};
use super::mpv_client::{MpvEvent, MpvPlayer};
use super::mpv_ffi::MpvApi;
use serde_json::json;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub fn maybe_start(app: AppHandle) {
    let Ok(video) = std::env::var("YOZORA_PLAYER_SPIKE") else { return };
    std::thread::spawn(move || {
        let out = std::env::temp_dir().join("yozora_player_probe.json");
        let report = run(&app, &video).unwrap_or_else(|e| json!({ "error": e }));
        let _ = std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap_or_default());
        eprintln!("[player-spike] relatório: {}", out.display());
    });
}

/// Teste ao vivo da interface do player: `YOZORA_PLAYER_UI=<vídeo>` faz o React
/// abrir o player com o arquivo (2 min adiante), como se o usuário clicasse em
/// "Assistir". Chave de progresso `dev:ui-test` (apagar do watch_progress.json depois).
pub fn maybe_open_ui(app: AppHandle) {
    use tauri::Emitter;
    let Ok(video) = std::env::var("YOZORA_PLAYER_UI") else { return };
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let _ = app.emit("dev-open-player", json!({ "path": video, "startAt": 120.0 }));
    });
}

fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())
}

fn run(app: &AppHandle, video: &str) -> Result<serde_json::Value, String> {
    std::thread::sleep(Duration::from_secs(6));
    let win = app.get_webview_window("main").ok_or("janela main não existe")?;
    let parent = win.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let size = win.inner_size().map_err(|e| e.to_string())?;
    let video_rect = Rect { x: 0, y: 0, w: size.width as i32, h: size.height as i32 };
    let hole = HoleRect { x: 40, y: video_rect.h - 160, w: 360, h: 120, radius: 16 };

    let host = on_main(app, move || HostWindow::create(parent))??;
    on_main(app, move || {
        host.set_layout(video_rect, &[hole]);
        host.show(true);
    })?;

    let dll = super::find_libmpv().ok_or("libmpv-2.dll não encontrado")?;
    let api = Arc::new(MpvApi::load(&dll)?);
    let version = api.api_version();
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let ev = events.clone();
    let player = MpvPlayer::new(
        api,
        Some(host.hwnd() as i64),
        &[
            ("vo", "gpu-next"),
            ("hwdec", "auto-safe"),
            ("d3d11-flip", "no"),
            ("keep-open", "yes"),
            ("osc", "no"),
            ("input-default-bindings", "no"),
            ("terminal", "no"),
        ],
        Box::new(move |e| {
            let line = match e {
                MpvEvent::Log { level, text } => format!("log[{level}] {text}"),
                other => format!("{other:?}"),
            };
            if let Ok(mut v) = ev.lock()
                && v.len() < 60
            {
                v.push(line);
            }
        }),
    )?;
    player.command(&["loadfile", video])?;
    std::thread::sleep(Duration::from_secs(8));

    let probe = on_main(app, move || {
        host.probe(&[
            (hole.x + hole.w / 2, hole.y + hole.h / 2),
            (video_rect.w / 2, video_rect.h / 3),
        ])
    })?;
    let props: serde_json::Map<String, serde_json::Value> =
        ["vo-configured", "width", "height", "time-pos", "current-vo", "hwdec-current", "mpv-version"]
            .iter()
            .map(|p| (p.to_string(), json!(player.get_property(p))))
            .collect();
    let report = json!({
        "dll": dll, "apiVersion": version, "window": [video_rect.w, video_rect.h], "hole": hole,
        "probe": probe, "mpv": props, "events": events.lock().map(|v| v.clone()).unwrap_or_default(),
    });
    // Mantém o vídeo tocando até fechar o app (só neste teste).
    std::mem::forget(player);
    Ok(report)
}

/// Teste ao vivo do streaming (só debug): `YOZORA_STREAM_TEST=<magnet>`.
/// Abre o player mudo, mede o 1º quadro, faz seek para 40%, confere o disco e
/// fecha. Relatório em `%TEMP%\\yozora_stream_probe.json`.
pub fn maybe_start_stream_test(app: AppHandle) {
    let Ok(magnet) = std::env::var("YOZORA_STREAM_TEST") else { return };
    tauri::async_runtime::spawn(async move {
        let out = std::env::temp_dir().join("yozora_stream_probe.json");
        let report = run_stream_test(&app, &magnet).await.unwrap_or_else(|e| json!({ "error": e }));
        let _ = std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap_or_default());
        eprintln!("[stream-test] relatório: {}", out.display());
    });
}

fn count_files(dir: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => {
                if e.file_name() == "subs" { 0 } else { count_files(&e.path()) }
            }
            Ok(_) => 1,
            Err(_) => 0,
        })
        .sum()
}

async fn run_stream_test(app: &AppHandle, magnet: &str) -> Result<serde_json::Value, String> {
    use super::manager::{self, PlayerManager, PlayerOpenRequest, PlayerSource};
    use crate::stream::engine::StreamEngine;
    tokio::time::sleep(Duration::from_secs(8)).await;
    let tmp_root = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("stream_tmp");
    let started = std::time::Instant::now();
    let req = PlayerOpenRequest {
        source: PlayerSource::Magnet { magnet: magnet.to_string(), episode: None, file_id: None },
        title: "Teste de streaming".into(),
        subtitle: None,
        cover_url: None,
        progress_key: "test:stream".into(),
        mal_id: None,
        episode: None,
        start_at: Some(0.0),
        subtitle_track: None,
        category: None,
        group_key: None,
        watched_unit: None,
    };
    let opened = manager::player_open(app.clone(), app.state(), app.state(), app.state(), app.state(), req)
        .await
        .map_err(|e| e.to_string())?;
    let open_secs = started.elapsed().as_secs_f64();
    let _ = manager::player_command(app.clone(), app.state(), "set-volume".into(), Some(json!(0)));
    let pm = app.state::<PlayerManager>();
    // espera o primeiro quadro
    let mut first_frame_secs = None;
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if pm.debug_property("time-pos").and_then(|v| v.parse::<f64>().ok()).is_some_and(|t| t > 0.5) {
            first_frame_secs = Some(started.elapsed().as_secs_f64());
            break;
        }
    }
    tokio::time::sleep(Duration::from_secs(6)).await;
    let duration = pm.debug_property("duration").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let files_during = count_files(&tmp_root);
    let progress_before = app.state::<Arc<StreamEngine>>().progress_now("playing");
    let target = duration * 0.4;
    let _ = manager::player_command(app.clone(), app.state(), "seek-absolute".into(), Some(json!(target)));
    let seek_started = std::time::Instant::now();
    let mut seek_ok_secs = None;
    for _ in 0..120 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if pm.debug_property("time-pos").and_then(|v| v.parse::<f64>().ok()).is_some_and(|t| t >= target + 1.0) {
            seek_ok_secs = Some(seek_started.elapsed().as_secs_f64());
            break;
        }
    }
    let props: serde_json::Map<String, serde_json::Value> = ["time-pos", "duration", "width", "height", "hwdec-current", "current-vo", "file-format"]
        .iter()
        .map(|p| (p.to_string(), json!(pm.debug_property(p))))
        .collect();
    let progress_after = app.state::<Arc<StreamEngine>>().progress_now("playing");
    manager::player_close(app.clone(), app.state(), app.state(), app.state())
        .await
        .map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    Ok(json!({
        "opened": opened,
        "openSecs": open_secs,
        "firstFrameSecs": first_frame_secs,
        "seekTarget": target,
        "seekOkSecs": seek_ok_secs,
        "mpv": props,
        "progressBeforeSeek": progress_before,
        "progressAfterSeek": progress_after,
        "tempFilesDuring": files_during,
        "tempFilesAfterClose": count_files(&tmp_root),
    }))
}

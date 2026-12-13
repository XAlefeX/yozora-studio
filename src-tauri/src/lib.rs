mod app_settings;
mod bypasser;
mod catalog_api;
mod cinema_api;
mod cinema_torrents;
mod cloud_sync;
mod commands;
mod deletions;
mod cover_cache;
mod episode_matcher;
mod feedback;
mod error;
mod folder_scan;
mod lens_ocr;
mod lens_proto;
mod library_scanner;
mod logging;
mod mal;
mod manga_api;
mod manga_cbz;
#[cfg(test)]
mod manga_migrate;
mod manga_ocr;
mod mihon_backup;
mod mobile_sync;
mod models;
mod nekobt;
mod nyaa;
mod player;
mod scraper;
mod seasons;
mod series_tracker;
mod store;
mod stream;
mod subtitles;
mod torrent_engine;
mod translator;
mod tray;
mod updater;
mod user_library;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Manager};

use crate::bypasser::ShortlinkResolver;
use crate::commands::AppState;
use crate::manga_cbz::MangaCbzManager;
use crate::mobile_sync::MobileSyncBridge;
use crate::store::CatalogStore;
use crate::torrent_engine::TorrentEngine;
use crate::user_library::UserLibraryStore;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Depois de uma atualização: espera a versão antiga fechar (instância única).
    updater::wait_for_previous_instance();
    tauri::Builder::default()
        // Instância única PRIMEIRO: abrir o exe de novo só mostra a janela existente.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| tray::show_main(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .register_asynchronous_uri_scheme_protocol("yozora", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                let parsed = url::Url::parse(&uri).ok();
                let path = parsed.as_ref().map(|u| u.path()).unwrap_or("/");

                let result: Option<(String, Vec<u8>)> = if path.starts_with("/cbz") {
                    let mut cbz_p = String::new();
                    let mut entry_n = String::new();
                    if let Some(ref u) = parsed {
                        for (k, v) in u.query_pairs() {
                            if k == "p" {
                                cbz_p = v.to_string();
                            } else if k == "e" {
                                entry_n = v.to_string();
                            }
                        }
                    }
                    if !cbz_p.is_empty() && !entry_n.is_empty() {
                        manga_cbz::read_cbz_page_bytes(&PathBuf::from(&cbz_p), &entry_n).ok()
                    } else {
                        None
                    }
                } else if path.starts_with("/localfile") {
                    let mut file_p = String::new();
                    if let Some(ref u) = parsed {
                        for (k, v) in u.query_pairs() {
                            if k == "p" {
                                file_p = v.to_string();
                            }
                        }
                    }
                    let p = PathBuf::from(&file_p);
                    let ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    let mime = match ext.as_str() {
                        "png" => Some("image/png"),
                        "jpg" | "jpeg" => Some("image/jpeg"),
                        "webp" => Some("image/webp"),
                        "gif" => Some("image/gif"),
                        "bmp" => Some("image/bmp"),
                        "avif" => Some("image/avif"),
                        "mp3" => Some("audio/mpeg"),
                        "wav" => Some("audio/wav"),
                        "ogg" | "opus" => Some("audio/ogg"),
                        "flac" => Some("audio/flac"),
                        "m4a" | "aac" => Some("audio/mp4"),
                        _ => None,
                    };
                    if let Some(m) = mime
                        && let Ok(bytes) = std::fs::read(&p)
                    {
                        Some((m.to_string(), bytes))
                    } else {
                        None
                    }
                } else {
                    let mut raw_u = String::new();
                    let mut title_h: Option<String> = None;
                    let mut kind_h: Option<String> = None;
                    let mut key_h: Option<String> = None;
                    if let Some(ref u) = parsed {
                        for (k, v) in u.query_pairs() {
                            match k.as_ref() {
                                "u" => raw_u = v.to_string(),
                                "title" if !v.trim().is_empty() => title_h = Some(v.to_string()),
                                "kind" if !v.trim().is_empty() => kind_h = Some(v.to_string()),
                                "key" if !v.trim().is_empty() => key_h = Some(v.to_string()),
                                _ => {}
                            }
                        }
                    }
                    cover_cache::get_or_fetch_cached_cover(
                        &state.http,
                        &state.data_dir,
                        Some(&state.library),
                        &raw_u,
                        title_h.as_deref(),
                        kind_h.as_deref(),
                        key_h.as_deref(),
                    )
                    .await
                };

                let resp = match result {
                    Some((mime, bytes)) => tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", mime)
                        .header("Cache-Control", "public, max-age=2592000, immutable")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(bytes)
                        .unwrap_or_else(|_| {
                            tauri::http::Response::builder()
                                .status(500)
                                .body(Vec::new())
                                .unwrap()
                        }),
                    None => tauri::http::Response::builder()
                        .status(404)
                        .header("Access-Control-Allow-Origin", "*")
                        .body(Vec::new())
                        .unwrap(),
                };
                responder.respond(resp);
            });
        })
        .setup(|app| {
            #[cfg(all(windows, debug_assertions))]
            player::spike::maybe_start(app.handle().clone());
            #[cfg(all(windows, debug_assertions))]
            player::spike::maybe_start_stream_test(app.handle().clone());
            #[cfg(all(windows, debug_assertions))]
            player::spike::maybe_open_ui(app.handle().clone());
            let data_dir = app.path().app_data_dir()?;
            logging::init(data_dir.join("logs"));
            if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
                updater::cleanup_old_files(&exe_dir);
            }
            manga_api::init_manga_disk_caches(&data_dir);
            let store_path = data_dir.join("darkmahou_catalog.json");
            let loaded_store = CatalogStore::load_or_create(store_path)?;

            let default_dl_dir = loaded_store
                .default_download_dir()
                .map(PathBuf::from)
                .or_else(|| {
                    let d_animes = PathBuf::from(r"D:\Animes");
                    d_animes.exists().then_some(d_animes)
                })
                .or_else(|| {
                    app.path()
                        .download_dir()
                        .ok()
                        .map(|d| d.join("Yozora Animes"))
                })
                .unwrap_or_else(|| data_dir.join("downloads"));

            let store = Arc::new(Mutex::new(loaded_store));
            let library_path = data_dir.join("user_library.json.gz");
            let library = Arc::new(Mutex::new(UserLibraryStore::load_or_create(library_path)?));
            let http = scraper::build_http_client()?;
            let resolver = Arc::new(ShortlinkResolver::new()?);
            let torrent = Arc::new(TorrentEngine::new(data_dir.clone(), default_dl_dir)?);
            let manga_cbz = Arc::new(MangaCbzManager::new());
            // Player embutido + streaming sem disco + configurações do Rust
            app.manage(app_settings::AppSettingsStore::load(data_dir.join("app_settings.json")));
            let stream_root = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| data_dir.clone())
                .join("stream_tmp");
            let stream_engine = Arc::new(stream::engine::StreamEngine::new(stream_root, Arc::clone(&torrent)));
            stream_engine.cleanup_leftovers();
            app.manage(stream_engine);
            app.manage(player::manager::PlayerManager::new(data_dir.join("watch_progress.json")));
            // Bandeja + iniciar minimizado (autostart do Windows passa --minimized).
            if let Err(e) = tray::setup_tray(app) {
                logging::write("ERROR", &format!("bandeja: {e}"));
            }
            if std::env::args().any(|a| a == "--minimized")
                && let Some(w) = app.get_webview_window("main")
            {
                let _ = w.hide();
            }
            let mobile_sync = Arc::new(MobileSyncBridge::new());

            // Automatic startup self-healing for saved library mangas with dead/migrated/missing covers
            // so ANY user importing a backup or upgrading gets crisp working covers with zero clicks!
            let heal_http = http.clone();
            let heal_lib = Arc::clone(&library);
            let heal_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(4)).await;
                let has_broken = heal_lib
                    .lock()
                    .ok()
                    .map(|g| {
                        g.data().entries.values().any(|e| {
                            e.media_kind == "manga"
                                && manga_api::is_known_broken_cover_url(&e.cover_url)
                        })
                    })
                    .unwrap_or(false);
                if has_broken
                    && let Ok(rep) =
                        manga_api::repair_library_manga_covers(&heal_http, &heal_lib, 1500).await
                    && rep.repaired > 0
                {
                    let _ = heal_handle.emit("library-covers-repaired", &rep);
                }
            });

            // Background new-release monitor (metadata notification only, no background link pre-cataloger)
            let bg_http = http.clone();
            let bg_store = Arc::clone(&store);
            let bg_handle = app.handle().clone();

            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(90)).await;
                let mut ticker = tokio::time::interval(Duration::from_secs(15 * 60));
                loop {
                    ticker.tick().await;
                    if let Ok(home) = scraper::fetch_home_feed(&bg_http).await {
                        let mut fresh = Vec::new();
                        fresh.extend(home.latest_releases);
                        fresh.extend(home.new_animes);
                        fresh.extend(home.new_movies);

                        if let Ok(mut guard) = bg_store.lock() {
                            let report = guard.detect_new_releases(&fresh);
                            let _ = guard.persist();
                            let changed = !report.new_animes.is_empty()
                                || !report.updated_episodes.is_empty();
                            if changed {
                                let _ = bg_handle.emit("new-releases-detected", &report);
                            }
                        }
                    }
                }
            });

            // Background Auto-Sync watcher for airing animes & tracked TV series folders (every 20 minutes)
            let sync_http = http.clone();
            let sync_store = Arc::clone(&store);
            let sync_resolver = Arc::clone(&resolver);
            let sync_torrent = Arc::clone(&torrent);
            let sync_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(35)).await;
                let _ = library_scanner::run_auto_sync_pass(
                    &sync_handle,
                    &sync_http,
                    &sync_store,
                    &sync_resolver,
                    &sync_torrent,
                    None,
                )
                .await;
                let _ = series_tracker::run_series_auto_sync_pass(
                    &sync_handle,
                    &sync_http,
                    &sync_store,
                    &sync_torrent,
                    None,
                )
                .await;
                let mut ticker = tokio::time::interval(Duration::from_secs(20 * 60));
                loop {
                    ticker.tick().await;
                    let _ = library_scanner::run_auto_sync_pass(
                        &sync_handle,
                        &sync_http,
                        &sync_store,
                        &sync_resolver,
                        &sync_torrent,
                        None,
                    )
                    .await;
                    let _ = series_tracker::run_series_auto_sync_pass(
                        &sync_handle,
                        &sync_http,
                        &sync_store,
                        &sync_torrent,
                        None,
                    )
                    .await;
                }
            });

            // Gentle Startup Pre-Warmer: warms Cinema releases, Recent Uploads (IMDb synced) & Cinema Schedule
            // right after startup so opening any tab or cover is instant!
            let warm_http = http.clone();
            let warm_store = Arc::clone(&store);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let lang = warm_store
                    .lock()
                    .ok()
                    .map(|g| g.app_language())
                    .unwrap_or_else(|| "pt-BR".to_string());
                let (rel_res, rec_res, _sched_res) = tokio::join!(
                    cinema_api::fetch_cinema_catalog(&warm_http, "releases", None, None, 1, &lang),
                    cinema_api::fetch_cinema_catalog(
                        &warm_http,
                        "recent_uploads",
                        None,
                        None,
                        1,
                        &lang
                    ),
                    cinema_api::fetch_cinema_schedule(&warm_http, &warm_store, &lang),
                );
                // Pre-warm metadata & torrents for the top 4 recent uploads + top 4 releases
                let mut seed_items = Vec::new();
                if let Ok(rec) = rec_res {
                    seed_items.extend(rec.items.into_iter().take(4));
                }
                if let Ok(rel) = rel_res {
                    seed_items.extend(rel.items.into_iter().take(4));
                }
                for item in seed_items {
                    let season = if item.media_type == "series" {
                        Some(item.upload_season.unwrap_or(1))
                    } else {
                        None
                    };
                    let _ = tokio::join!(
                        cinema_api::fetch_cinema_meta_resolved(
                            &warm_http,
                            &warm_store,
                            &item.imdb_id,
                            &item.media_type,
                            &lang,
                            Some(&item.title_pt),
                            item.year.as_deref(),
                            Some(&item.poster_url),
                            item.source_site.as_deref(),
                            item.source_page_url.as_deref(),
                            item.upload_season,
                        ),
                        cinema_api::fetch_cinema_torrents_summary(
                            &warm_http,
                            &item.imdb_id,
                            &item.media_type,
                            &item.title_pt,
                            &item.title_original,
                            item.year.as_deref(),
                            season,
                            None,
                            item.source_site.as_deref(),
                            item.source_page_url.as_deref(),
                            &lang,
                        ),
                    );
                }

                // Pre-warm top Manga tabs gently so switching between Capítulos Recentes / Top Hoje /
                // Top Semana / Top Mês / Novos Lançamentos is instant (<10ms)!
                for feed_id in [
                    "latest_chapters",
                    "top_today",
                    "top_week",
                    "top_month",
                    "new_releases",
                ] {
                    let _ = manga_api::fetch_manga_catalog(
                        &warm_http,
                        &warm_store,
                        feed_id,
                        None,
                        None,
                        None,
                        1,
                        &lang,
                    )
                    .await;
                    tokio::time::sleep(Duration::from_millis(600)).await;
                }
            });

            // Background Manga Freshness Watchdog: keeps tracked favorite mangas up-to-date continuously
            let mf_http = http.clone();
            let mf_lib = Arc::clone(&library);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(75)).await;
                let mut page_cursor: u32 = 1;
                let mut ticker = tokio::time::interval(Duration::from_secs(25 * 60));
                loop {
                    ticker.tick().await;
                    let rep = manga_api::fetch_manga_schedule_page(
                        &mf_http,
                        &mf_lib,
                        page_cursor,
                        12,
                        None,
                        None,
                        true,
                    )
                    .await;
                    page_cursor = if rep.has_next_page { page_cursor + 1 } else { 1 };
                }
            });

            // Sessão P2P ligada ~2 s após abrir: retoma downloads e lista os concluídos.
            let warm_engine = Arc::clone(&torrent);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Err(e) = warm_engine.warm_start().await {
                    eprintln!("[p2p] falha ao iniciar a sessão: {e}");
                }
            });

            // Telemetria P2P + avanço da fila (1 s). Emite o tick só quando algo mudou
            // (no máximo a cada 5 s com a janela oculta) e `p2p-download-completed`
            // uma única vez por conclusão real.
            let p2p_engine = Arc::clone(&torrent);
            let p2p_handle = app.handle().clone();
            let p2p_store = Arc::clone(&store);
            tauri::async_runtime::spawn(async move {
                use tauri_plugin_notification::NotificationExt;
                let mut ticker = tokio::time::interval(Duration::from_secs(1));
                let mut last_sig = String::new();
                let mut last_emit = std::time::Instant::now() - Duration::from_secs(60);
                let mut last_active = usize::MAX;
                loop {
                    ticker.tick().await;
                    if !p2p_engine.is_initialized() {
                        continue;
                    }
                    let Ok(snap) = p2p_engine.snapshot().await else { continue };
                    let visible = p2p_handle
                        .get_webview_window("main")
                        .map(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false))
                        .unwrap_or(true);
                    let fired = p2p_engine.take_new_completions(&snap.items);
                    if !fired.is_empty() {
                        let _ = p2p_handle.emit("p2p-download-completed", serde_json::json!({ "items": &fired }));
                        if !visible {
                            let pt = p2p_store.lock().map(|s| s.app_language() != "en").unwrap_or(true);
                            let title = match (fired.len(), pt) {
                                (1, true) => "Download concluído".to_string(),
                                (1, false) => "Download completed".to_string(),
                                (n, true) => format!("{n} downloads concluídos"),
                                (n, false) => format!("{n} downloads completed"),
                            };
                            let body = fired
                                .iter()
                                .map(|i| match &i.episode_label {
                                    Some(ep) => format!("{} · {ep}", i.anime_title),
                                    None => i.anime_title.clone(),
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            let _ = p2p_handle.notification().builder().title(title).body(body).show();
                        }
                    }
                    if snap.active_count != last_active {
                        last_active = snap.active_count;
                        let pt = p2p_store.lock().map(|s| s.app_language() != "en").unwrap_or(true);
                        tray::update_status(&p2p_handle, snap.active_count, pt);
                    }
                    let sig = serde_json::to_string(&snap.items).unwrap_or_default();
                    let min_gap = Duration::from_secs(if visible { 1 } else { 5 });
                    if sig != last_sig && last_emit.elapsed() >= min_gap {
                        let _ = p2p_handle.emit("p2p-downloads-tick", &snap);
                        last_sig = sig;
                        last_emit = std::time::Instant::now();
                    }
                }
            });

            app.manage(AppState {
                http,
                store,
                library,
                data_dir,
                resolver,
                torrent,
                manga_cbz,
                mobile_sync,
            });
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::get_home_feed,
            commands::get_ongoing,
            commands::get_popular,
            commands::get_schedule,
            commands::sync_full_catalog,
            commands::check_new_releases,
            commands::get_local_catalog,
            commands::get_catalog_stats,
            commands::search_animes,
            commands::get_anime_detail,
            commands::save_episode_magnet,
            commands::open_external_link,
            commands::open_folder_in_explorer,
            commands::resolve_episode_link,
            commands::resolve_batch_links,
            commands::prefetch_all_anime_magnets,
            commands::get_seasonal_animes,
            commands::get_live_airing_calendar,
            commands::get_panoramic_wallpapers,
            commands::get_unified_catalog,
            commands::get_unified_anime_hub,
            commands::get_app_language,
            commands::set_app_language,
            commands::scan_anime_library,
            commands::set_anime_auto_sync,
            commands::run_library_auto_sync,
            commands::get_cinema_catalog,
            commands::get_cinema_wallpapers,
            commands::get_cinema_meta,
            commands::get_cinema_torrents,
            commands::get_cinema_hub,
            commands::cinema_download_torrent,
            commands::cinema_download_subtitle_only,
            commands::prefetch_anime_hubs,
            commands::prefetch_cinema_items,
            commands::get_cinema_schedule,
            commands::get_series_folder_status,
            commands::list_tracked_series_folders,
            commands::set_series_auto_sync,
            commands::download_missing_series_episodes,
            commands::run_series_auto_sync,
            commands::search_nyaa_ptbr,
            commands::p2p_get_default_dir,
            commands::p2p_set_default_dir,
            commands::get_media_download_dirs,
            commands::set_cinema_download_dir,
            commands::set_manga_download_dir,
            commands::get_cover_cache_stats,
            commands::clear_cover_cache,
            commands::p2p_add_download,
            commands::p2p_download_full_anime,
            commands::p2p_get_snapshot,
            commands::p2p_pause,
            commands::p2p_resume,
            commands::p2p_remove,
            commands::p2p_clear_completed,
            updater::update_check,
            updater::update_install,
            updater::update_take_notes,
            updater::app_version,
            feedback::feedback_diagnostics,
            feedback::feedback_build,
            logging::log_frontend_error,
            logging::logs_folder_path,
            tray::app_set_autostart,
            app_settings::app_settings_get,
            app_settings::app_settings_set,
            player::manager::player_availability,
            player::manager::player_open,
            player::manager::player_command,
            player::manager::player_set_layout,
            player::manager::player_close,
            player::manager::player_set_fullscreen,
            player::manager::watch_progress_list,
            player::manager::watch_history_remove,
            player::manager::watch_continue_list,
            player::manager::stream_pack_list,
            player::manager::stream_pack_list_p2p,
            player::manager::stream_status,
            player::manager::stream_keep,
            player::manager::player_find_episode_file,
            deletions::manga_cbz_remove_job,
            deletions::manga_delete_offline_folder,
            deletions::library_delete_anime_folder,
            deletions::series_stop_tracking,
            deletions::delete_episode_file,
            deletions::translation_clear_cache,
            commands::get_manga_catalog,
            commands::get_manga_schedule_updates,
            commands::get_manga_schedule_page,
            commands::get_manga_hub,
            commands::get_manga_chapter_pages,
            commands::get_manga_page_data_url,
            commands::download_manga_chapter_cbz,
            commands::manga_cbz_start_batch,
            commands::manga_cbz_get_jobs,
            commands::manga_cbz_cancel_job,
            commands::manga_cbz_clear_finished,
            commands::manga_scan_offline_library,
            commands::manga_find_offline_chapters,
            commands::manga_get_cbz_pages,
            commands::mobile_sync_get_status,
            commands::mobile_sync_start,
            commands::mobile_sync_stop,
            commands::mobile_sync_regenerate_pin,
            commands::get_ocr_status,
            commands::translate_manga_page_bubbles,
            commands::library_get_state,
            commands::library_query_entries,
            commands::library_list_all_manga,
            commands::library_find_manga_entry,
            commands::library_get_entry,
            commands::library_upsert_entry,
            commands::library_remove_entry,
            commands::library_toggle_unit,
            commands::library_mark_units_batch,
            commands::library_create_list,
            commands::library_delete_list,
            commands::library_update_settings,
            commands::library_import_mihon_backup,
            commands::library_repair_covers,
            commands::library_export_backup_file,
            commands::library_import_backup_file,
            commands::cloud_list_providers,
            commands::cloud_detect_local_folders,
            commands::cloud_connect_oauth_pkce,
            commands::cloud_save_account,
            commands::cloud_remove_account,
            commands::cloud_check_quota,
            commands::cloud_sync_upload,
            commands::cloud_sync_all_accounts,
            commands::cloud_sync_restore,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Yozora Anime")
        .run(|app, event| {
            // Sair pela bandeja (ou fechar sem bandeja) com vídeo aberto: grava a posição exata.
            if let tauri::RunEvent::Exit = event
                && let Some(player) = app.try_state::<player::manager::PlayerManager>()
            {
                player.save_now();
            }
        });
}

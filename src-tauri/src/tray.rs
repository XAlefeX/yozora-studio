//! Segundo plano: ícone na bandeja (perto do relógio), fechar a janela só
//! esconde (configurável), e a janela avisa o React quando fica oculta.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;
use tauri::menu::{MenuBuilder, MenuItem, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Emitter, Manager, Window, WindowEvent, Wry};

use crate::app_settings::AppSettingsStore;
use crate::commands::AppState;

/// true quando o usuário escolheu "Sair" (a janela fecha de verdade).
pub static QUITTING: AtomicBool = AtomicBool::new(false);

/// Item do menu da bandeja com o número de downloads ativos.
pub struct TrayStatus(pub MenuItem<Wry>);

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = app.emit("app-visibility", json!({ "visible": true }));
}

pub fn setup_tray(app: &App) -> tauri::Result<()> {
    let open = MenuItemBuilder::with_id("open", "Abrir Yozora").build(app)?;
    let status = MenuItemBuilder::with_id("status", "Nenhum download ativo").enabled(false).build(app)?;
    let pause = MenuItemBuilder::with_id("pause", "Pausar downloads").build(app)?;
    let resume = MenuItemBuilder::with_id("resume", "Retomar downloads").build(app)?;
    let update = MenuItemBuilder::with_id("update", "Verificar atualização").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Sair do Yozora").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&open, &status])
        .separator()
        .items(&[&pause, &resume, &update])
        .separator()
        .item(&quit)
        .build()?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Yozora Anime")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "pause" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let n = app.state::<AppState>().torrent.pause_all().await;
                    crate::logging::write("INFO", &format!("bandeja: {n} download(s) pausado(s)"));
                });
            }
            "resume" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let n = app.state::<AppState>().torrent.resume_all().await;
                    crate::logging::write("INFO", &format!("bandeja: {n} download(s) retomado(s)"));
                });
            }
            "update" => {
                show_main(app);
                let _ = app.emit("update-check-requested", ());
            }
            "quit" => {
                QUITTING.store(true, Ordering::SeqCst);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    app.manage(TrayStatus(status));
    Ok(())
}

/// Atualiza o texto "N downloads ativos" (chamado pelo tick de 1 s).
pub fn update_status(app: &AppHandle, active: usize, pt: bool) {
    if let Some(s) = app.try_state::<TrayStatus>() {
        let text = match (active, pt) {
            (0, true) => "Nenhum download ativo".to_string(),
            (0, false) => "No active downloads".to_string(),
            (1, true) => "↓ 1 download ativo".to_string(),
            (1, false) => "↓ 1 active download".to_string(),
            (n, true) => format!("↓ {n} downloads ativos"),
            (n, false) => format!("↓ {n} active downloads"),
        };
        let _ = s.0.set_text(text);
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let store = app.state::<AppSettingsStore>();
            let settings = store.get();
            if settings.keep_in_tray && !QUITTING.load(Ordering::SeqCst) {
                api.prevent_close();
                let _ = window.hide();
                let _ = app.emit("app-visibility", json!({ "visible": false }));
                if !settings.tray_hint_shown {
                    use tauri_plugin_notification::NotificationExt;
                    let _ = app
                        .notification()
                        .builder()
                        .title("O Yozora continua aberto")
                        .body("Ele fica perto do relógio, terminando os downloads. Para sair, clique com o botão direito no ícone → Sair.")
                        .show();
                    let _ = store.update(&json!({ "trayHintShown": true }));
                }
            }
        }
        WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => {
            let _ = app.emit("app-visibility", json!({ "visible": false }));
        }
        _ => {}
    }
}

/// Liga/desliga "Iniciar com o Windows" (abre minimizado na bandeja).
#[tauri::command]
pub fn app_set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let r = if enabled { manager.enable() } else { manager.disable() };
    r.map_err(|e| e.to_string())?;
    let _ = app.state::<AppSettingsStore>().update(&json!({ "autostart": enabled }));
    manager.is_enabled().map_err(|e| e.to_string())
}

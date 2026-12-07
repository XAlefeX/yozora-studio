use chrono::Utc;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::error::{AppError, AppResult};
use crate::user_library::{
    UserLibraryData, UserLibraryStore, decode_library_bytes, encode_library_bytes_gz,
};

pub const DEFAULT_MOBILE_SYNC_PORT: u16 = 47832;
pub const MOBILE_SYNC_PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileSyncStatus {
    pub running: bool,
    pub host_ip: String,
    pub port: u16,
    pub base_url: String,
    pub pairing_pin: String,
    pub auth_token_preview: String,
    pub protocol_version: u32,
    pub pairing_payload_json: String,
    pub last_mobile_sync_at: Option<String>,
    pub last_mobile_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileSyncEventPayload {
    pub device_name: String,
    pub added: usize,
    pub updated: usize,
    pub synced_at: String,
}

#[derive(Default)]
struct RunningServerState {
    shutdown_tx: Option<oneshot::Sender<()>>,
    port: u16,
    pin: String,
    token: String,
    last_sync_at: Option<String>,
    last_device: Option<String>,
}

pub struct MobileSyncBridge {
    inner: Arc<Mutex<RunningServerState>>,
}

impl MobileSyncBridge {
    pub fn new() -> Self {
        let pin = generate_six_digit_pin();
        let token = generate_bearer_token();
        Self {
            inner: Arc::new(Mutex::new(RunningServerState {
                shutdown_tx: None,
                port: DEFAULT_MOBILE_SYNC_PORT,
                pin,
                token,
                last_sync_at: None,
                last_device: None,
            })),
        }
    }

    pub fn detect_lan_ipv4() -> String {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect("8.8.8.8:80").is_ok()
            && let Ok(local) = sock.local_addr()
        {
            return local.ip().to_string();
        }
        "127.0.0.1".to_string()
    }

    pub fn status(&self) -> MobileSyncStatus {
        let host_ip = Self::detect_lan_ipv4();
        let g = self.inner.lock().ok();
        let running = g.as_ref().is_some_and(|s| s.shutdown_tx.is_some());
        let port = g.as_ref().map(|s| s.port).unwrap_or(DEFAULT_MOBILE_SYNC_PORT);
        let pin = g
            .as_ref()
            .map(|s| s.pin.clone())
            .unwrap_or_else(generate_six_digit_pin);
        let token = g.as_ref().map(|s| s.token.clone()).unwrap_or_default();
        let preview = if token.len() >= 8 {
            format!("{}••••", &token[..6])
        } else {
            "••••".to_string()
        };
        let base_url = format!("http://{host_ip}:{port}");
        let pairing_payload_json = serde_json::json!({
            "app": "yozora",
            "protocolVersion": MOBILE_SYNC_PROTOCOL_VERSION,
            "baseUrl": base_url,
            "pin": pin,
            "endpoints": {
                "health": "/api/v1/health",
                "pair": "/api/v1/pair",
                "status": "/api/v1/sync/status",
                "pull": "/api/v1/sync/pull",
                "merge": "/api/v1/sync/merge"
            }
        })
        .to_string();

        MobileSyncStatus {
            running,
            host_ip,
            port,
            base_url,
            pairing_pin: pin,
            auth_token_preview: preview,
            protocol_version: MOBILE_SYNC_PROTOCOL_VERSION,
            pairing_payload_json,
            last_mobile_sync_at: g.as_ref().and_then(|s| s.last_sync_at.clone()),
            last_mobile_device: g.as_ref().and_then(|s| s.last_device.clone()),
        }
    }

    pub fn regenerate_pin(&self) -> MobileSyncStatus {
        if let Ok(mut g) = self.inner.lock() {
            g.pin = generate_six_digit_pin();
            g.token = generate_bearer_token();
        }
        self.status()
    }

    pub fn stop(&self) -> MobileSyncStatus {
        if let Ok(mut g) = self.inner.lock()
            && let Some(tx) = g.shutdown_tx.take()
        {
            let _ = tx.send(());
        }
        self.status()
    }

    /// Starts the local LAN HTTP/JSON+GZIP sync server ready for the future Kotlin Android app!
    pub async fn start(
        &self,
        app: AppHandle,
        library: Arc<Mutex<UserLibraryStore>>,
        port: Option<u16>,
    ) -> AppResult<MobileSyncStatus> {
        let target_port = port.unwrap_or(DEFAULT_MOBILE_SYNC_PORT);
        // Stop existing listener if running
        {
            if let Ok(mut g) = self.inner.lock()
                && let Some(tx) = g.shutdown_tx.take()
            {
                let _ = tx.send(());
            }
        }

        let listener = TcpListener::bind(("0.0.0.0", target_port))
            .await
            .map_err(|e| {
                AppError::Validation(format!(
                    "Não foi possível iniciar o servidor de sync móvel na porta {target_port}: {e}"
                ))
            })?;
        let actual_port = listener.local_addr()?.port();
        let (tx, mut rx) = oneshot::channel::<()>();

        if let Ok(mut g) = self.inner.lock() {
            g.port = actual_port;
            g.shutdown_tx = Some(tx);
        }

        let state_arc = Arc::clone(&self.inner);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => {
                        break;
                    }
                    accept_res = listener.accept() => {
                        if let Ok((sock, _addr)) = accept_res {
                            let lib_c = Arc::clone(&library);
                            let st_c = Arc::clone(&state_arc);
                            let app_c = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = handle_mobile_http_connection(sock, lib_c, st_c, app_c).await;
                            });
                        }
                    }
                }
            }
        });

        Ok(self.status())
    }
}

fn generate_six_digit_pin() -> String {
    let n: u32 = rand::thread_rng().gen_range(100_000..=999_999);
    format!("{n:06}")
}

fn generate_bearer_token() -> String {
    (0..24)
        .map(|_| format!("{:02x}", rand::thread_rng().r#gen::<u8>()))
        .collect()
}

fn sanitize_library_for_mobile(mut data: UserLibraryData) -> UserLibraryData {
    // Strip desktop OAuth tokens/secrets when transmitting to mobile devices over LAN
    data.cloud_accounts.clear();
    data.settings.translator_api_key = None;
    data
}

async fn handle_mobile_http_connection(
    mut sock: tokio::net::TcpStream,
    library: Arc<Mutex<UserLibraryStore>>,
    state: Arc<Mutex<RunningServerState>>,
    app: AppHandle,
) -> AppResult<()> {
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), sock.read(&mut chunk))
            .await
            .map_err(|_| AppError::Parse("timeout".into()))??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            return Ok(());
        }
    }

    let head_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head_str.lines();
    let req_line = lines.next().unwrap_or_default();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/").split('?').next().unwrap_or("/");

    let mut content_length = 0usize;
    let mut auth_header = String::new();
    let mut accept_gzip = false;
    let mut device_header = "Android App".to_string();
    for ln in lines {
        if let Some((k, v)) = ln.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim();
            if kl == "content-length" {
                content_length = vt.parse().unwrap_or(0);
            } else if kl == "authorization" {
                auth_header = vt.to_string();
            } else if kl == "accept-encoding" && vt.to_ascii_lowercase().contains("gzip") {
                accept_gzip = true;
            } else if kl == "x-yozora-device" && !vt.is_empty() {
                device_header = vt.to_string();
            }
        }
    }

    if content_length > 25 * 1024 * 1024 {
        send_json_resp(&mut sock, "413 Payload Too Large", &serde_json::json!({"error": "payload too large"})).await?;
        return Ok(());
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = tokio::time::timeout(std::time::Duration::from_secs(15), sock.read(&mut chunk))
            .await
            .map_err(|_| AppError::Parse("body timeout".into()))??;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    // CORS preflight support
    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Authorization, Content-Type, X-Yozora-Device\r\nConnection: close\r\n\r\n";
        let _ = sock.write_all(resp.as_bytes()).await;
        return Ok(());
    }

    // 1. Public health endpoint
    if method == "GET" && path == "/api/v1/health" {
        return send_json_resp(
            &mut sock,
            "200 OK",
            &serde_json::json!({
                "app": "yozora-desktop",
                "protocolVersion": MOBILE_SYNC_PROTOCOL_VERSION,
                "status": "ok",
                "serverTime": Utc::now().to_rfc3339()
            }),
        )
        .await;
    }

    // 2. Pair endpoint (exchanges 6-digit PIN for persistent Bearer token)
    if method == "POST" && path == "/api/v1/pair" {
        let Ok(req_json) = serde_json::from_slice::<serde_json::Value>(&body) else {
            return send_json_resp(&mut sock, "400 Bad Request", &serde_json::json!({"error": "invalid json"})).await;
        };
        let pin_in = req_json.get("pin").and_then(|v| v.as_str()).unwrap_or("").trim();
        let dev_name = req_json
            .get("deviceName")
            .and_then(|v| v.as_str())
            .unwrap_or(&device_header)
            .to_string();

        let (expected_pin, token) = state
            .lock()
            .map(|g| (g.pin.clone(), g.token.clone()))
            .unwrap_or_default();

        if pin_in != expected_pin {
            return send_json_resp(&mut sock, "401 Unauthorized", &serde_json::json!({"error": "PIN inválido"})).await;
        }
        if let Ok(mut g) = state.lock() {
            g.last_device = Some(dev_name);
        }
        return send_json_resp(
            &mut sock,
            "200 OK",
            &serde_json::json!({
                "token": token,
                "protocolVersion": MOBILE_SYNC_PROTOCOL_VERSION,
                "syncFormat": "yozora-sync-v1"
            }),
        )
        .await;
    }

    // Protected endpoints require `Authorization: Bearer <token>`
    let expected_token = state.lock().map(|g| g.token.clone()).unwrap_or_default();
    let provided_token = auth_header.strip_prefix("Bearer ").unwrap_or("").trim();
    if expected_token.is_empty() || provided_token != expected_token {
        return send_json_resp(&mut sock, "401 Unauthorized", &serde_json::json!({"error": "Unauthorized — pareie novamente com o PIN"})).await;
    }

    // 3. GET /api/v1/sync/status
    if method == "GET" && path == "/api/v1/sync/status" {
        let stats = library
            .lock()
            .map_err(|_| AppError::Parse("lock".into()))?
            .stats();
        return send_json_resp(&mut sock, "200 OK", &stats).await;
    }

    // 4. GET /api/v1/sync/pull (returns full portable library snapshot)
    if method == "GET" && path == "/api/v1/sync/pull" {
        let sanitized = {
            let guard = library.lock().map_err(|_| AppError::Parse("lock".into()))?;
            sanitize_library_for_mobile(guard.data().clone())
        };
        if accept_gzip {
            let gz = encode_library_bytes_gz(&sanitized)?;
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
                gz.len()
            );
            sock.write_all(head.as_bytes()).await?;
            sock.write_all(&gz).await?;
            return Ok(());
        }
        return send_json_resp(&mut sock, "200 OK", &sanitized).await;
    }

    // 5. POST /api/v1/sync/merge (bidirectional CRDT-style merge: PC <-> Android Kotlin app!)
    if method == "POST" && (path == "/api/v1/sync/merge" || path == "/api/v1/sync/push") {
        let incoming = decode_library_bytes(&body)?;
        let (added, updated, merged_clean) = {
            let mut guard = library.lock().map_err(|_| AppError::Parse("lock".into()))?;
            let (a, u) = guard.merge_restored_backup(incoming)?;
            let clean = sanitize_library_for_mobile(guard.data().clone());
            (a, u, clean)
        };

        let now = Utc::now().to_rfc3339();
        if let Ok(mut g) = state.lock() {
            g.last_sync_at = Some(now.clone());
            g.last_device = Some(device_header.clone());
        }
        let _ = app.emit(
            "mobile-sync-updated",
            &MobileSyncEventPayload {
                device_name: device_header,
                added,
                updated,
                synced_at: now,
            },
        );

        return send_json_resp(
            &mut sock,
            "200 OK",
            &serde_json::json!({
                "merged": true,
                "added": added,
                "updated": updated,
                "library": merged_clean
            }),
        )
        .await;
    }

    send_json_resp(&mut sock, "404 Not Found", &serde_json::json!({"error": "unknown endpoint"})).await
}

async fn send_json_resp<T: Serialize>(
    sock: &mut tokio::net::TcpStream,
    status: &str,
    payload: &T,
) -> AppResult<()> {
    let body = serde_json::to_vec(payload)?;
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(&body).await?;
    let _ = sock.shutdown().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_6_digit_pin_and_pairing_payload() {
        let bridge = MobileSyncBridge::new();
        let st = bridge.status();
        assert_eq!(st.pairing_pin.len(), 6);
        assert!(st.pairing_pin.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(st.protocol_version, MOBILE_SYNC_PROTOCOL_VERSION);
        assert!(st.pairing_payload_json.contains("/api/v1/sync/merge"));
    }
}

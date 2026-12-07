use base64::Engine;
use chrono::Utc;
use rand::Rng;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::error::{AppError, AppResult};
use crate::user_library::{
    CloudAccountConfig, UserLibraryData, decode_library_bytes,
};

const BACKUP_FILE_NAME: &str = "yozora-backup.json.gz";
const MIN_FREE_BUFFER_BYTES: u64 = 5 * 1024 * 1024; // Require at least 5 MB headroom above backup size

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudProviderCatalogItem {
    pub id: String,
    pub name: String,
    pub free_tier: String,
    pub auth_mode: String, // "oauth_pkce" | "token" | "webdav" | "local_folder"
    /// Clear grouping for the UI: "zero_api" | "app_password" | "oauth_api"
    pub category: String,
    pub needs_api_pt: String,
    pub needs_api_en: String,
    pub setup_url: Option<String>,
    pub setup_steps_pt: Vec<String>,
    pub setup_steps_en: Vec<String>,
    pub quota_check_supported: bool,
    pub notes_pt: String,
    pub notes_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudQuotaStatus {
    pub account_id: String,
    pub provider: String,
    pub account_email: Option<String>,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub has_enough_space: bool,
    pub required_bytes: u64,
    pub backup_exists_in_cloud: bool,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncResult {
    pub account_id: String,
    pub provider: String,
    pub uploaded_bytes: u64,
    pub free_bytes_after: Option<u64>,
    pub remote_location: String,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedLocalCloudFolder {
    pub provider: String,
    pub label: String,
    pub path: String,
    pub free_tier: String,
}

pub fn list_supported_cloud_providers() -> Vec<CloudProviderCatalogItem> {
    vec![
        CloudProviderCatalogItem {
            id: "local_cloud".into(),
            name: "Pasta Sincronizada (Drive Desktop · OneDrive · MEGA · Proton · iCloud)".into(),
            free_tier: "5–20 GB grátis".into(),
            auth_mode: "local_folder".into(),
            category: "zero_api".into(),
            needs_api_pt: "SEM API (1 clique)".into(),
            needs_api_en: "NO API (1 click)".into(),
            setup_url: None,
            setup_steps_pt: vec![
                "Escolha a pasta do Google Drive para Desktop, OneDrive, Dropbox, MEGA, Proton ou iCloud já instalada no Windows.".into(),
                "Zero Client ID, zero erro 403 do Google e sincronização automática após checar espaço livre.".into(),
            ],
            setup_steps_en: vec![
                "Pick your Google Drive for Desktop, OneDrive, Dropbox, MEGA, Proton, or iCloud folder on Windows.".into(),
                "Zero Client ID, zero Google 403 errors, automatic sync with free-space verification.".into(),
            ],
            quota_check_supported: true,
            notes_pt: "Mais fácil e sem API: aponte para a pasta da sua nuvem no PC e o backup sobe sozinho.".into(),
            notes_en: "Easiest zero-API option: point to any cloud-synced folder on your PC.".into(),
        },
        CloudProviderCatalogItem {
            id: "terabox".into(),
            name: "TeraBox (1 TB Grátis)".into(),
            free_tier: "1 TB grátis".into(),
            auth_mode: "local_folder".into(),
            category: "zero_api".into(),
            needs_api_pt: "SEM API (Pasta TeraBox)".into(),
            needs_api_en: "NO API (TeraBox Folder)".into(),
            setup_url: Some("https://www.terabox.com/".into()),
            setup_steps_pt: vec![
                "Instale o TeraBox Desktop (1 TB gratuito) e ative a pasta de sincronização local.".into(),
                "Selecione a pasta do TeraBox abaixo para backup automático com checagem de espaço.".into(),
            ],
            setup_steps_en: vec![
                "Install TeraBox Desktop (1 TB free) and enable local sync folder.".into(),
                "Select the TeraBox folder below for automatic synced backups.".into(),
            ],
            quota_check_supported: true,
            notes_pt: "1 TB gratuito sem criar nenhuma chave de API: basta selecionar a pasta do TeraBox Desktop.".into(),
            notes_en: "1 TB free with zero API setup via TeraBox Desktop sync folder.".into(),
        },
        CloudProviderCatalogItem {
            id: "webdav".into(),
            name: "WebDAV (Koofr 10 GB · InfiniCLOUD 20 GB · Nextcloud)".into(),
            free_tier: "10–20 GB grátis".into(),
            auth_mode: "webdav".into(),
            category: "app_password".into(),
            needs_api_pt: "SEM API (E-mail + Senha de App)".into(),
            needs_api_en: "NO API (Email + App Password)".into(),
            setup_url: Some("https://app.koofr.net/app/admin/preferences/password".into()),
            setup_steps_pt: vec![
                "Crie conta grátis no Koofr (10 GB) ou InfiniCLOUD (20 GB) — não precisa de Google Cloud nem OAuth!".into(),
                "Gere uma Senha de Aplicativo nas configurações da conta.".into(),
                "Cole a URL WebDAV (ex: https://app.koofr.net/dav/Koofr/Yozora), seu e-mail e a senha de app.".into(),
            ],
            setup_steps_en: vec![
                "Create a free Koofr (10 GB) or InfiniCLOUD (20 GB) account — no OAuth developer console needed!".into(),
                "Generate an App Password in account settings.".into(),
                "Paste WebDAV URL (e.g., https://app.koofr.net/dav/Koofr/Yozora), email, and app password.".into(),
            ],
            quota_check_supported: true,
            notes_pt: "Nuvem direta pela internet SEM precisar criar API OAuth (ideal com Koofr 10 GB ou InfiniCLOUD 20 GB).".into(),
            notes_en: "Direct cloud sync over HTTPS with NO OAuth app needed (Koofr 10 GB / InfiniCLOUD 20 GB).".into(),
        },
        CloudProviderCatalogItem {
            id: "google_drive".into(),
            name: "Google Drive (API OAuth 2.0)".into(),
            free_tier: "15 GB grátis".into(),
            auth_mode: "oauth_pkce".into(),
            category: "oauth_api".into(),
            needs_api_pt: "API: Client ID + Client Secret + Gmail em Usuários de Teste".into(),
            needs_api_en: "API: Client ID + Client Secret + Gmail in Test Users".into(),
            setup_url: Some("https://console.cloud.google.com/auth/audience".into()),
            setup_steps_pt: vec![
                "1) No Google Cloud Console, ative a 'Google Drive API' e crie uma credencial OAuth tipo 'App para computador' (Desktop app) — copie o Client ID E a Chave secreta do cliente (Client Secret: GOCSPX-...).".into(),
                "2) OBRIGATÓRIO (evita Erro 403 access_denied): abra Google Auth Platform → Público-alvo (Audience) → Usuários de teste (Test users) → '+ Add users' e adicione o SEU PRÓPRIO GMAIL!".into(),
                "3) Cole AMBOS os campos (Client ID + Client Secret) abaixo e clique em Entrar no Navegador (o Google exige Client Secret mesmo com PKCE!).".into(),
                "Dica: se não quiser configurar o Google Cloud, instale o Google Drive para Desktop e use a aba 'Sem API' acima!".into(),
            ],
            setup_steps_en: vec![
                "1) In Google Cloud Console, enable 'Google Drive API' and create a 'Desktop app' OAuth Client — copy BOTH Client ID AND Client Secret (GOCSPX-...).".into(),
                "2) REQUIRED (fixes Error 403 access_denied): open Google Auth Platform → Audience → Test users → '+ Add users' and add YOUR OWN Gmail!".into(),
                "3) Paste BOTH Client ID and Client Secret below and click Sign In (Google requires Client Secret for Desktop apps even with PKCE!).".into(),
                "Tip: to skip Google Cloud setup completely, use Google Drive for Desktop in the No-API section above!".into(),
            ],
            quota_check_supported: true,
            notes_pt: "Conecta na API oficial Drive v3 (appDataFolder) com checagem exata dos 15 GB. Requer seu Gmail nos Usuários de Teste se o app estiver em modo Testes.".into(),
            notes_en: "Connects to Drive API v3 (appDataFolder) with live 15 GB quota checks. Requires adding your Gmail to Test Users while in Testing mode.".into(),
        },
        CloudProviderCatalogItem {
            id: "onedrive".into(),
            name: "Microsoft OneDrive (API Graph)".into(),
            free_tier: "5 GB grátis".into(),
            auth_mode: "oauth_pkce".into(),
            category: "oauth_api".into(),
            needs_api_pt: "API: Azure Application (Client) ID".into(),
            needs_api_en: "API: Azure Application (Client) ID".into(),
            setup_url: Some("https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade".into()),
            setup_steps_pt: vec![
                "1) Crie um registro de app grátis no Azure (Contas pessoais Microsoft) com Redirect URI: http://127.0.0.1 (tipo Cliente público/móvel).".into(),
                "2) Ative a permissão delegada 'Files.ReadWrite.AppFolder' e cole o Application (Client) ID.".into(),
                "Dica: o Windows já tem a pasta OneDrive nativa — você pode conectá-la em 1 clique na seção 'Sem API'!".into(),
            ],
            setup_steps_en: vec![
                "1) Register a free app in Azure (Personal Microsoft accounts) with Mobile/Desktop Redirect URI: http://127.0.0.1.".into(),
                "2) Add delegated permission 'Files.ReadWrite.AppFolder' and paste the Application (Client) ID.".into(),
                "Tip: Windows already includes a native OneDrive folder you can connect in 1 click under 'No API'!".into(),
            ],
            quota_check_supported: true,
            notes_pt: "Microsoft Graph API com checagem de espaço. Ou conecte a pasta nativa do OneDrive no Windows sem precisar de API.".into(),
            notes_en: "Microsoft Graph API with quota check, or connect Windows native OneDrive folder with zero API.".into(),
        },
        CloudProviderCatalogItem {
            id: "dropbox".into(),
            name: "Dropbox (API OAuth 2.0)".into(),
            free_tier: "2 GB grátis".into(),
            auth_mode: "oauth_pkce".into(),
            category: "oauth_api".into(),
            needs_api_pt: "API: App Key (Dropbox Developers)".into(),
            needs_api_en: "API: App Key (Dropbox Developers)".into(),
            setup_url: Some("https://www.dropbox.com/developers/apps".into()),
            setup_steps_pt: vec![
                "1) No Dropbox App Console, clique em Create App → Scoped access → App folder.".into(),
                "2) Em Permissions marque 'files.content.write', 'files.content.read' e 'account_info.read'.".into(),
                "3) Copie a App Key para o campo Client ID (não precisa de modo de verificação como o Google!).".into(),
            ],
            setup_steps_en: vec![
                "1) In Dropbox App Console, click Create App → Scoped access → App folder.".into(),
                "2) Enable 'files.content.write', 'files.content.read', and 'account_info.read'.".into(),
                "3) Paste App Key into Client ID (no Google-style testing block!).".into(),
            ],
            quota_check_supported: true,
            notes_pt: "API oficial Dropbox v2 com PKCE e checagem de cota. Mais simples que Google Cloud (sem erro 403 de verificação).".into(),
            notes_en: "Official Dropbox API v2 with PKCE and storage quota check.".into(),
        },
        CloudProviderCatalogItem {
            id: "pcloud".into(),
            name: "pCloud (API Token)".into(),
            free_tier: "10 GB grátis".into(),
            auth_mode: "token".into(),
            category: "oauth_api".into(),
            needs_api_pt: "API: Access Token OAuth pCloud".into(),
            needs_api_en: "API: pCloud OAuth Access Token".into(),
            setup_url: Some("https://docs.pcloud.com/my_apps/".into()),
            setup_steps_pt: vec![
                "1) Crie um app no portal pCloud Developers e gere seu Access Token OAuth.".into(),
                "2) Cole o token abaixo para checagem de cota (10 GB grátis) e backup.".into(),
            ],
            setup_steps_en: vec![
                "1) Create an app in pCloud Developers and generate an OAuth Access Token.".into(),
                "2) Paste the token below for 10 GB quota check and backups.".into(),
            ],
            quota_check_supported: true,
            notes_pt: "10 GB grátis via API pCloud com leitura de espaço livre (`userinfo`).".into(),
            notes_en: "10 GB free via pCloud REST API with live quota verification.".into(),
        },
        CloudProviderCatalogItem {
            id: "yandex".into(),
            name: "Yandex Disk (API Token)".into(),
            free_tier: "5 GB grátis".into(),
            auth_mode: "token".into(),
            category: "oauth_api".into(),
            needs_api_pt: "API: OAuth Token Yandex".into(),
            needs_api_en: "API: Yandex OAuth Token".into(),
            setup_url: Some("https://oauth.yandex.com/".into()),
            setup_steps_pt: vec![
                "1) Acesse oauth.yandex.com, crie um app com escopo 'cloud_api:disk.app_folder' e 'cloud_api:disk.info'.".into(),
                "2) Gere o OAuth Token e cole abaixo para backup e restauração direta.".into(),
            ],
            setup_steps_en: vec![
                "1) Open oauth.yandex.com, register an app with 'cloud_api:disk.app_folder' and 'cloud_api:disk.info'.".into(),
                "2) Paste your OAuth Token below for direct sync & restore.".into(),
            ],
            quota_check_supported: true,
            notes_pt: "5 GB grátis via API REST Yandex Disk com leitura exata de espaço e upload/restore.".into(),
            notes_en: "5 GB free via Yandex Disk REST API with exact quota check.".into(),
        },
    ]
}

/// Auto-detects already-installed Windows cloud sync folders (OneDrive, Google Drive Desktop, Dropbox, TeraBox, MEGA, Proton Drive, iCloud).
pub fn detect_local_cloud_folders() -> Vec<DetectedLocalCloudFolder> {
    let mut found = Vec::new();
    let user_profile = std::env::var("USERPROFILE").unwrap_or_default();

    let candidates: Vec<(&str, &str, PathBuf, &str)> = vec![
        (
            "onedrive",
            "Microsoft OneDrive (Windows)",
            std::env::var("OneDrive")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from(&user_profile).join("OneDrive")),
            "5 GB grátis",
        ),
        (
            "google_drive",
            "Google Drive Desktop (G:\\Meu Drive)",
            PathBuf::from(r"G:\Meu Drive"),
            "15 GB grátis",
        ),
        (
            "google_drive",
            "Google Drive Desktop (G:\\My Drive)",
            PathBuf::from(r"G:\My Drive"),
            "15 GB grátis",
        ),
        (
            "google_drive",
            "Google Drive (Perfil)",
            PathBuf::from(&user_profile).join("Google Drive"),
            "15 GB grátis",
        ),
        (
            "dropbox",
            "Dropbox",
            PathBuf::from(&user_profile).join("Dropbox"),
            "2 GB grátis",
        ),
        (
            "terabox",
            "TeraBox",
            PathBuf::from(&user_profile).join("TeraBox"),
            "1 TB grátis",
        ),
        (
            "local_cloud",
            "MEGA Sync",
            PathBuf::from(&user_profile).join("MEGAsync"),
            "20 GB grátis",
        ),
        (
            "local_cloud",
            "Proton Drive",
            PathBuf::from(&user_profile).join("Proton Drive"),
            "5 GB grátis",
        ),
        (
            "local_cloud",
            "iCloud Drive",
            PathBuf::from(&user_profile).join("iCloudDrive"),
            "5 GB grátis",
        ),
    ];

    let mut seen = std::collections::HashSet::new();
    for (prov, label, p, tier) in candidates {
        if p.exists() && p.is_dir() {
            let s = p.to_string_lossy().to_string();
            if seen.insert(s.to_ascii_lowercase()) {
                found.push(DetectedLocalCloudFolder {
                    provider: prov.to_string(),
                    label: label.to_string(),
                    path: s,
                    free_tier: tier.to_string(),
                });
            }
        }
    }
    found
}

#[cfg(target_os = "windows")]
fn query_windows_disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }

    let check_path = if path.exists() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let wide: Vec<u16> = OsStr::new(check_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail = 0u64;
    let mut total_bytes = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        )
    };
    if ok != 0 {
        Some((free_avail, total_bytes))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn query_windows_disk_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

// =============================================================================
// OFFICIAL OAUTH 2.0 LOOPBACK PKCE FLOW (Google Drive / OneDrive / Dropbox)
// =============================================================================

fn generate_pkce_pair() -> (String, String) {
    let mut rng = rand::thread_rng();
    let raw: Vec<u8> = (0..32).map(|_| rng.r#gen::<u8>()).collect();
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&raw);
    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    (verifier, challenge)
}

/// Runs a real desktop OAuth 2.0 Loopback PKCE login in the user's default browser
/// for Google Drive, OneDrive, or Dropbox and returns the connected `CloudAccountConfig`.
pub async fn run_oauth_pkce_connect(
    client: &Client,
    provider: &str,
    client_id: &str,
    client_secret: Option<&str>,
    custom_display_name: Option<&str>,
    open_browser: impl FnOnce(&str) -> AppResult<()>,
) -> AppResult<CloudAccountConfig> {
    let cid = client_id.trim();
    if cid.is_empty() {
        return Err(AppError::Validation(
            "Informe o Client ID OAuth 2.0 (ou use a conexão rápida via Pasta Sincronizada / WebDAV)".into(),
        ));
    }
    let csec = client_secret.map(str::trim).filter(|s| !s.is_empty());
    if provider == "google_drive" && csec.is_none() {
        return Err(AppError::Validation(
            "O Google Drive exige a Chave secreta do cliente (Client Secret — começa com GOCSPX-...) além do Client ID! Copie o Client Secret lá em Google Cloud Console → Credenciais → seu Client OAuth, cole no campo 'Client Secret' e tente novamente.".into(),
        ));
    }

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let (verifier, challenge) = generate_pkce_pair();
    let state_token: String = (0..12)
        .map(|_| format!("{:02x}", rand::thread_rng().r#gen::<u8>()))
        .collect();

    let (auth_url, token_url) = match provider {
        "google_drive" => (
            format!(
                "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=consent&state={}",
                url::form_urlencoded::byte_serialize(cid.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(redirect_uri.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(b"https://www.googleapis.com/auth/drive.appdata https://www.googleapis.com/auth/drive.file").collect::<String>(),
                challenge,
                state_token,
            ),
            "https://oauth2.googleapis.com/token",
        ),
        "onedrive" => (
            format!(
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
                url::form_urlencoded::byte_serialize(cid.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(redirect_uri.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(b"offline_access Files.ReadWrite.AppFolder User.Read").collect::<String>(),
                challenge,
                state_token,
            ),
            "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        ),
        "dropbox" => (
            format!(
                "https://www.dropbox.com/oauth2/authorize?client_id={}&redirect_uri={}&response_type=code&token_access_type=offline&code_challenge={}&code_challenge_method=S256&state={}",
                url::form_urlencoded::byte_serialize(cid.as_bytes()).collect::<String>(),
                url::form_urlencoded::byte_serialize(redirect_uri.as_bytes()).collect::<String>(),
                challenge,
                state_token,
            ),
            "https://api.dropboxapi.com/oauth2/token",
        ),
        _ => {
            return Err(AppError::Validation(format!(
                "Provedor OAuth não suportado: {provider}"
            )));
        }
    };

    open_browser(&auth_url)?;

    // Wait up to 3 minutes for the REAL `/callback` HTTP request (browsers often open empty
    // speculative TCP sockets or ask for `/favicon.ico` first — ignore those and keep listening!)
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    let (mut socket, parsed_cb) = loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err(AppError::Validation(
                "Tempo esgotado aguardando autorização no navegador".into(),
            ));
        }
        let rem = deadline - now;
        let (mut sock, _) = tokio::time::timeout(rem, listener.accept())
            .await
            .map_err(|_| {
                AppError::Validation("Tempo esgotado aguardando autorização no navegador".into())
            })??;

        let mut req_buf = vec![0u8; 8192];
        let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut req_buf))
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(0);
        if n == 0 {
            continue;
        }
        let req_str = String::from_utf8_lossy(&req_buf[..n]);
        let first_line = req_str.lines().next().unwrap_or_default();
        let req_path = first_line.split_whitespace().nth(1).unwrap_or("/");
        if req_path.starts_with("/favicon") || (!req_path.starts_with("/callback") && !req_path.contains("code=") && !req_path.contains("error=")) {
            let _ = sock
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .await;
            let _ = sock.shutdown().await;
            continue;
        }
        let parsed = url::Url::parse(&format!("http://127.0.0.1:{port}{req_path}"))
            .map_err(|e| AppError::Parse(e.to_string()))?;
        break (sock, parsed);
    };

    let mut code: Option<String> = None;
    let mut cb_state: Option<String> = None;
    let mut cb_error: Option<String> = None;
    let mut cb_error_desc: Option<String> = None;
    for (k, v) in parsed_cb.query_pairs() {
        if k == "code" {
            code = Some(v.to_string());
        } else if k == "state" {
            cb_state = Some(v.to_string());
        } else if k == "error" {
            cb_error = Some(v.to_string());
        } else if k == "error_description" {
            cb_error_desc = Some(v.to_string());
        }
    }

    if let Some(err_code) = cb_error {
        let is_google_403 = provider == "google_drive" && err_code == "access_denied";
        let err_html = if is_google_403 {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;padding:24px'><div style='max-width:560px;background:#111728;border:1px solid #f59e0b;border-radius:16px;padding:24px'><h2 style='color:#fbbf24'>Erro 403: access_denied (Google em modo Testes)</h2><p>Seu app OAuth no Google Cloud ainda está em <b>Modo de Testes</b> sem o seu Gmail autorizado.</p><p><b>Como resolver em 15 segundos:</b><br>1. Abra <a style='color:#38bdf8' href='https://console.cloud.google.com/auth/audience'>Google Auth Platform → Público-alvo</a><br>2. Em <b>Usuários de teste (Test users)</b>, clique em <b>+ Add users</b><br>3. Adicione seu próprio Gmail, salve e clique em Conectar no Yozora novamente!</p></div></body></html>"
        } else {
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2>Autorização cancelada ou recusada</h2><p>Volte ao Yozora para ver os detalhes.</p></div></body></html>"
        };
        let _ = socket.write_all(err_html.as_bytes()).await;
        let _ = socket.shutdown().await;
        if is_google_403 {
            return Err(AppError::Validation(
                "Erro 403 (access_denied) do Google: seu app no Google Cloud está em 'Testes' sem seu Gmail na lista de Testadores! Abra Google Cloud Console → Google Auth Platform → Público-alvo (Audience) → Usuários de teste (+ Add users) → adicione seu próprio Gmail e tente novamente (ou use Google Drive Desktop na aba 'Sem API').".into(),
            ));
        }
        return Err(AppError::Validation(format!(
            "Autorização recusada ({err_code}): {}",
            cb_error_desc.unwrap_or_else(|| "cancelado pelo provedor".into())
        )));
    }

    let Some(auth_code) = code else {
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2 style='color:#f87171'>Autorizacao sem codigo OAuth</h2><p>Volte ao Yozora e tente novamente.</p></div></body></html>")
            .await;
        let _ = socket.shutdown().await;
        return Err(AppError::Validation(
            "Autorização cancelada ou sem código de retorno".into(),
        ));
    };
    if cb_state.as_deref() != Some(state_token.as_str()) {
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh'><div><h2 style='color:#f87171'>Sessao OAuth invalida (state)</h2><p>Feche abas antigas e clique em Conectar novamente no Yozora.</p></div></body></html>")
            .await;
        let _ = socket.shutdown().await;
        return Err(AppError::Validation("Falha de verificação state OAuth".into()));
    }

    // Exchange authorization code for tokens FIRST — NEVER tell the browser "conectado com sucesso!"
    // before the token exchange actually succeeds!
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", auth_code),
        ("redirect_uri", redirect_uri),
        ("client_id", cid.to_string()),
        ("code_verifier", verifier),
    ];
    if let Some(sec) = csec {
        form.push(("client_secret", sec.to_string()));
    }

    let token_resp = client
        .post(token_url)
        .form(&form)
        .timeout(Duration::from_secs(20))
        .send()
        .await?;
    if !token_resp.status().is_success() {
        let err_txt = token_resp.text().await.unwrap_or_default();
        let friendly = if err_txt.contains("client_secret is missing")
            || err_txt.contains("invalid_client")
        {
            "Client Secret ausente ou incorreto! No Google Cloud Console → Credenciais → abra seu Client OAuth (Desktop app), copie a 'Chave secreta do cliente' (GOCSPX-...) e cole no campo Client Secret do Yozora."
        } else if err_txt.contains("redirect_uri_mismatch") {
            "Tipo de credencial incorreto (redirect_uri_mismatch): crie o Client ID no Google Cloud como 'App para computador' (Desktop app), não 'Aplicativo da Web'."
        } else {
            "O provedor recusou a troca do token OAuth. Confira Client ID e Client Secret no Yozora."
        };
        let safe_detail = err_txt.replace('<', "&lt;").replace('>', "&gt;");
        let fail_html = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;padding:24px'><div style='max-width:600px;background:#1a0d14;border:1px solid #ef4444;border-radius:16px;padding:24px'><h2 style='color:#f87171'>Falha ao concluir conexão com a nuvem</h2><p>{friendly}</p><pre style='background:#090B12;padding:12px;border-radius:8px;overflow:auto;font-size:12px;color:#fca5a5'>{safe_detail}</pre></div></body></html>"
        );
        let _ = socket.write_all(fail_html.as_bytes()).await;
        let _ = socket.shutdown().await;
        return Err(AppError::Validation(format!(
            "{friendly} ({err_txt})"
        )));
    }
    let tok_json: serde_json::Value = token_resp.json().await?;
    let access_token = tok_json
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::Parse("access_token ausente na resposta OAuth".into()))?
        .to_string();
    let refresh_token = tok_json
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let default_name = match provider {
        "google_drive" => "Google Drive",
        "onedrive" => "Microsoft OneDrive",
        "dropbox" => "Dropbox",
        _ => provider,
    };
    let display_name = custom_display_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_name)
        .to_string();

    let mut account = CloudAccountConfig {
        id: format!("{provider}_{}", Utc::now().timestamp_millis()),
        provider: provider.to_string(),
        display_name,
        account_email: None,
        client_id: Some(cid.to_string()),
        client_secret: csec.map(str::to_string),
        access_token: Some(access_token),
        refresh_token,
        webdav_url: None,
        username: None,
        password: None,
        local_sync_path: None,
        last_synced_at: None,
        last_used_bytes: None,
        last_total_bytes: None,
        last_free_bytes: None,
    };

    // Immediately verify email & free cloud storage so the account card shows Gmail + GB free right away!
    if let Ok(q) = check_cloud_account_quota(client, &account, 1024).await {
        account.account_email = q.account_email;
        account.last_used_bytes = Some(q.used_bytes);
        account.last_total_bytes = Some(q.total_bytes);
        account.last_free_bytes = Some(q.free_bytes);
    }

    let email_badge = account
        .account_email
        .as_deref()
        .map(|e| format!("<p style='color:#6ee7b7;font-weight:bold'>Conta conectada: {e}</p>"))
        .unwrap_or_default();
    let ok_html = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='background:#090B12;color:#fff;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;padding:24px'><div style='max-width:520px;background:#0b1a14;border:1px solid #10b981;border-radius:16px;padding:24px;text-align:center'><h2 style='color:#34d399'>Yozora conectado com sucesso!</h2>{email_badge}<p style='color:#cbd5e1'>Sua conta já foi salva em <b>Contas em Nuvem Conectadas</b>. Você já pode fechar esta aba e voltar ao aplicativo.</p></div></body></html>"
    );
    let _ = socket.write_all(ok_html.as_bytes()).await;
    let _ = socket.shutdown().await;

    Ok(account)
}

/// Extracts actionable Portuguese instructions + exact activation URL from Google Drive API errors
/// (e.g., `403 SERVICE_DISABLED` when Google Drive API has not been enabled yet in the user's project!).
fn format_google_drive_api_error(status: reqwest::StatusCode, body: &str) -> String {
    let low = body.to_ascii_lowercase();
    if status.as_u16() == 403
        && (low.contains("has not been used in project")
            || low.contains("accessnotconfigured")
            || low.contains("service_disabled")
            || low.contains("is disabled"))
    {
        let enable_url = body
            .split_whitespace()
            .find(|tok| {
                tok.starts_with("https://console.developers.google.com/")
                    || tok.starts_with("https://console.cloud.google.com/")
            })
            .map(|u| u.trim_end_matches(['.', ',', '"', '\'', ')', ';']))
            .unwrap_or("https://console.cloud.google.com/apis/library/drive.googleapis.com");
        return format!(
            "A 'Google Drive API' ainda não foi ativada no seu projeto do Google Cloud! Abra {enable_url} , clique no botão azul 'ATIVAR' (ENABLE), aguarde ~1 minuto e clique em Checar Espaço / Sincronizar novamente (não precisa reconectar a conta)."
        );
    }
    if status.as_u16() == 403 && low.contains("insufficient") {
        return "Permissão insuficiente no Google Drive (403): clique em remover a conta e conecte novamente marcando a caixa de permissão do Google Drive na tela do Google.".to_string();
    }
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(180).collect());
    format!("Erro Google Drive API ({status}): {detail}")
}

/// Refreshes an expired Google Drive OAuth `access_token` silently using `refresh_token` + `client_id` + `client_secret`.
pub async fn refresh_google_access_token_if_possible(
    client: &Client,
    account: &mut CloudAccountConfig,
) -> Option<String> {
    if account.provider != "google_drive" {
        return None;
    }
    let cid = account.client_id.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
    let rtok = account.refresh_token.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("client_id", cid.to_string()),
        ("refresh_token", rtok.to_string()),
    ];
    if let Some(sec) = account.client_secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        form.push(("client_secret", sec.to_string()));
    }
    let resp = client
        .post("https://oauth2.googleapis.com/token")
        .form(&form)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    let new_tok = val.get("access_token").and_then(|v| v.as_str())?.to_string();
    account.access_token = Some(new_tok.clone());
    Some(new_tok)
}

// =============================================================================
// LIVE STORAGE QUOTA VERIFICATION BEFORE EVERY UPLOAD
// =============================================================================

pub async fn check_cloud_account_quota(
    client: &Client,
    account: &CloudAccountConfig,
    backup_size_bytes: u64,
) -> AppResult<CloudQuotaStatus> {
    let required_bytes = backup_size_bytes + MIN_FREE_BUFFER_BYTES;
    let now = Utc::now().to_rfc3339();

    match account.provider.as_str() {
        "local_cloud" | "terabox" => {
            let folder = account
                .local_sync_path
                .as_deref()
                .ok_or_else(|| AppError::Validation("Pasta sincronizada não configurada".into()))?;
            let path = Path::new(folder);
            fs::create_dir_all(path)?;
            let (free_bytes, total_bytes) =
                query_windows_disk_space(path).unwrap_or((10 * 1024 * 1024 * 1024, 100 * 1024 * 1024 * 1024));
            let used_bytes = total_bytes.saturating_sub(free_bytes);
            let backup_exists = path.join(BACKUP_FILE_NAME).exists();
            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: account.provider.clone(),
                account_email: account.account_email.clone(),
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: backup_exists,
                checked_at: now,
            })
        }
        "google_drive" => {
            if let Some(ref local) = account.local_sync_path
                && !local.is_empty()
            {
                let mut cloned = account.clone();
                cloned.provider = "local_cloud".to_string();
                let mut st = Box::pin(check_cloud_account_quota(client, &cloned, backup_size_bytes)).await?;
                st.provider = "google_drive".to_string();
                return Ok(st);
            }
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Conta Google Drive sem token ativo".into()))?;
            let resp = client
                .get("https://www.googleapis.com/drive/v3/about?fields=user(emailAddress),storageQuota")
                .bearer_auth(tok)
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::Validation(format_google_drive_api_error(
                    status, &body,
                )));
            }
            let val: serde_json::Value = resp.json().await?;
            let email = val
                .get("user")
                .and_then(|u| u.get("emailAddress"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let q = val.get("storageQuota");
            let total_bytes = q
                .and_then(|x| x.get("limit"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(15 * 1024 * 1024 * 1024);
            let used_bytes = q
                .and_then(|x| x.get("usage"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let free_bytes = total_bytes.saturating_sub(used_bytes);
            let existing = find_gdrive_backup_file_id(client, tok).await.ok().flatten().is_some();

            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "google_drive".into(),
                account_email: email,
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: existing,
                checked_at: now,
            })
        }
        "onedrive" => {
            if let Some(ref local) = account.local_sync_path
                && !local.is_empty()
            {
                let mut cloned = account.clone();
                cloned.provider = "local_cloud".to_string();
                let mut st = Box::pin(check_cloud_account_quota(client, &cloned, backup_size_bytes)).await?;
                st.provider = "onedrive".to_string();
                return Ok(st);
            }
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Conta OneDrive sem token ativo".into()))?;
            let resp = client
                .get("https://graph.microsoft.com/v1.0/me/drive")
                .bearer_auth(tok)
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!("Erro OneDrive API ({})", resp.status())));
            }
            let val: serde_json::Value = resp.json().await?;
            let quota = val.get("quota");
            let total_bytes = quota.and_then(|q| q.get("total")).and_then(|v| v.as_u64()).unwrap_or(5 * 1024 * 1024 * 1024);
            let used_bytes = quota.and_then(|q| q.get("used")).and_then(|v| v.as_u64()).unwrap_or(0);
            let free_bytes = quota
                .and_then(|q| q.get("remaining"))
                .and_then(|v| v.as_u64())
                .unwrap_or_else(|| total_bytes.saturating_sub(used_bytes));
            let email = val
                .get("owner")
                .and_then(|o| o.get("user"))
                .and_then(|u| u.get("displayName"))
                .and_then(|v| v.as_str())
                .map(str::to_string);

            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "onedrive".into(),
                account_email: email,
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: false,
                checked_at: now,
            })
        }
        "dropbox" => {
            if let Some(ref local) = account.local_sync_path
                && !local.is_empty()
            {
                let mut cloned = account.clone();
                cloned.provider = "local_cloud".to_string();
                let mut st = Box::pin(check_cloud_account_quota(client, &cloned, backup_size_bytes)).await?;
                st.provider = "dropbox".to_string();
                return Ok(st);
            }
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Conta Dropbox sem token ativo".into()))?;
            let resp = client
                .post("https://api.dropboxapi.com/2/users/get_space_usage")
                .bearer_auth(tok)
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!("Erro Dropbox API ({})", resp.status())));
            }
            let val: serde_json::Value = resp.json().await?;
            let used_bytes = val.get("used").and_then(|v| v.as_u64()).unwrap_or(0);
            let total_bytes = val
                .get("allocation")
                .and_then(|a| a.get("allocated"))
                .and_then(|v| v.as_u64())
                .unwrap_or(2 * 1024 * 1024 * 1024);
            let free_bytes = total_bytes.saturating_sub(used_bytes);
            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "dropbox".into(),
                account_email: account.account_email.clone(),
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: false,
                checked_at: now,
            })
        }
        "pcloud" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Informe o token de acesso do pCloud".into()))?;
            let resp = client
                .get("https://api.pcloud.com/userinfo")
                .bearer_auth(tok)
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            let val: serde_json::Value = resp.json().await?;
            let total_bytes = val.get("quota").and_then(|v| v.as_u64()).unwrap_or(10 * 1024 * 1024 * 1024);
            let used_bytes = val.get("usedquota").and_then(|v| v.as_u64()).unwrap_or(0);
            let free_bytes = total_bytes.saturating_sub(used_bytes);
            let email = val.get("email").and_then(|v| v.as_str()).map(str::to_string);
            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "pcloud".into(),
                account_email: email,
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: false,
                checked_at: now,
            })
        }
        "yandex" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Informe o OAuth token do Yandex Disk".into()))?;
            let resp = client
                .get("https://cloud-api.yandex.net/v1/disk/")
                .header("Authorization", format!("OAuth {tok}"))
                .timeout(Duration::from_secs(12))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!("Erro Yandex Disk ({})", resp.status())));
            }
            let val: serde_json::Value = resp.json().await?;
            let total_bytes = val.get("total_space").and_then(|v| v.as_u64()).unwrap_or(5 * 1024 * 1024 * 1024);
            let used_bytes = val.get("used_space").and_then(|v| v.as_u64()).unwrap_or(0);
            let free_bytes = total_bytes.saturating_sub(used_bytes);
            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "yandex".into(),
                account_email: val
                    .get("user")
                    .and_then(|u| u.get("login"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: false,
                checked_at: now,
            })
        }
        "webdav" => {
            let url = account
                .webdav_url
                .as_deref()
                .ok_or_else(|| AppError::Validation("URL WebDAV não informada".into()))?;
            let propfind_body = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:quota-available-bytes/><D:quota-used-bytes/></D:prop></D:propfind>"#;
            let method = reqwest::Method::from_bytes(b"PROPFIND").expect("PROPFIND");
            let mut req = client
                .request(method, url)
                .header("Depth", "0")
                .header("Content-Type", "application/xml")
                .body(propfind_body)
                .timeout(Duration::from_secs(12));
            if let (Some(u), Some(p)) = (account.username.as_deref(), account.password.as_deref()) {
                let auth = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                req = req.header("Authorization", format!("Basic {auth}"));
            }
            let resp = req.send().await?;
            if !resp.status().is_success() && resp.status().as_u16() != 207 {
                return Err(AppError::Validation(format!("WebDAV retornou HTTP {}", resp.status())));
            }
            let xml = resp.text().await.unwrap_or_default();
            let free_bytes = extract_xml_u64(&xml, "quota-available-bytes")
                .unwrap_or(5 * 1024 * 1024 * 1024);
            let used_bytes = extract_xml_u64(&xml, "quota-used-bytes").unwrap_or(0);
            let total_bytes = used_bytes.saturating_add(free_bytes);
            Ok(CloudQuotaStatus {
                account_id: account.id.clone(),
                provider: "webdav".into(),
                account_email: account.username.clone(),
                used_bytes,
                total_bytes,
                free_bytes,
                has_enough_space: free_bytes >= required_bytes,
                required_bytes,
                backup_exists_in_cloud: false,
                checked_at: now,
            })
        }
        other => Err(AppError::Validation(format!("Provedor desconhecido: {other}"))),
    }
}

fn extract_xml_u64(xml: &str, tag_local: &str) -> Option<u64> {
    let low = xml.to_ascii_lowercase();
    let needle = tag_local.to_ascii_lowercase();
    let idx = low.find(&needle)?;
    let after_open = low[idx..].find('>')? + idx + 1;
    let close = low[after_open..].find('<')? + after_open;
    xml[after_open..close].trim().parse::<u64>().ok()
}

async fn find_gdrive_backup_file_id(client: &Client, tok: &str) -> AppResult<Option<String>> {
    let url = format!(
        "https://www.googleapis.com/drive/v3/files?spaces=appDataFolder&q=name%3D%27{BACKUP_FILE_NAME}%27&fields=files(id,name,modifiedTime)"
    );
    let resp = client
        .get(&url)
        .bearer_auth(tok)
        .timeout(Duration::from_secs(12))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let val: serde_json::Value = resp.json().await?;
    Ok(val
        .get("files")
        .and_then(|f| f.as_array())
        .and_then(|arr| arr.first())
        .and_then(|item| item.get("id"))
        .and_then(|v| v.as_str())
        .map(str::to_string))
}

/// Uploads the compressed Yozora library backup AFTER verifying free storage quota!
pub async fn upload_backup_to_cloud(
    client: &Client,
    account: &CloudAccountConfig,
    payload_gz: &[u8],
) -> AppResult<CloudSyncResult> {
    let quota = check_cloud_account_quota(client, account, payload_gz.len() as u64).await?;
    if !quota.has_enough_space {
        return Err(AppError::Validation(format!(
            "Espaço insuficiente em {} (livre: {:.1} MB, necessário: {:.1} MB)",
            account.display_name,
            quota.free_bytes as f64 / (1024.0 * 1024.0),
            quota.required_bytes as f64 / (1024.0 * 1024.0)
        )));
    }

    let now = Utc::now().to_rfc3339();
    let uploaded_bytes = payload_gz.len() as u64;

    if let Some(ref local) = account.local_sync_path
        && !local.is_empty()
    {
        let dir = Path::new(local);
        fs::create_dir_all(dir)?;
        let dst = dir.join(BACKUP_FILE_NAME);
        fs::write(&dst, payload_gz)?;
        return Ok(CloudSyncResult {
            account_id: account.id.clone(),
            provider: account.provider.clone(),
            uploaded_bytes,
            free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
            remote_location: dst.to_string_lossy().to_string(),
            synced_at: now,
        });
    }

    match account.provider.as_str() {
        "google_drive" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Google Drive sem token".into()))?;
            let existing_id = find_gdrive_backup_file_id(client, tok).await?;
            let resp = if let Some(fid) = existing_id {
                client
                    .patch(format!(
                        "https://www.googleapis.com/upload/drive/v3/files/{fid}?uploadType=media"
                    ))
                    .bearer_auth(tok)
                    .header("Content-Type", "application/gzip")
                    .body(payload_gz.to_vec())
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await?
            } else {
                let boundary = "yozora_gdrive_boundary_2026";
                let meta = serde_json::json!({
                    "name": BACKUP_FILE_NAME,
                    "parents": ["appDataFolder"]
                });
                let mut body = Vec::new();
                body.extend_from_slice(
                    format!(
                        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: application/gzip\r\n\r\n",
                        meta
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(payload_gz);
                body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
                client
                    .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart")
                    .bearer_auth(tok)
                    .header(
                        "Content-Type",
                        format!("multipart/related; boundary={boundary}"),
                    )
                    .body(body)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await?
            };
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!(
                    "Erro ao enviar backup ao Google Drive ({})",
                    resp.status()
                )));
            }
            Ok(CloudSyncResult {
                account_id: account.id.clone(),
                provider: "google_drive".into(),
                uploaded_bytes,
                free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
                remote_location: format!("Google Drive appDataFolder/{BACKUP_FILE_NAME}"),
                synced_at: now,
            })
        }
        "onedrive" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("OneDrive sem token".into()))?;
            let resp = client
                .put(format!(
                    "https://graph.microsoft.com/v1.0/me/drive/special/approot:/{BACKUP_FILE_NAME}:/content"
                ))
                .bearer_auth(tok)
                .header("Content-Type", "application/gzip")
                .body(payload_gz.to_vec())
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!(
                    "Erro ao enviar ao OneDrive ({})",
                    resp.status()
                )));
            }
            Ok(CloudSyncResult {
                account_id: account.id.clone(),
                provider: "onedrive".into(),
                uploaded_bytes,
                free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
                remote_location: format!("OneDrive AppFolder/{BACKUP_FILE_NAME}"),
                synced_at: now,
            })
        }
        "dropbox" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Dropbox sem token".into()))?;
            let arg = serde_json::json!({
                "path": format!("/{BACKUP_FILE_NAME}"),
                "mode": "overwrite",
                "mute": true
            });
            let resp = client
                .post("https://content.dropboxapi.com/2/files/upload")
                .bearer_auth(tok)
                .header("Dropbox-API-Arg", arg.to_string())
                .header("Content-Type", "application/octet-stream")
                .body(payload_gz.to_vec())
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!(
                    "Erro ao enviar ao Dropbox ({})",
                    resp.status()
                )));
            }
            Ok(CloudSyncResult {
                account_id: account.id.clone(),
                provider: "dropbox".into(),
                uploaded_bytes,
                free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
                remote_location: format!("Dropbox/{BACKUP_FILE_NAME}"),
                synced_at: now,
            })
        }
        "webdav" => {
            let base = account
                .webdav_url
                .as_deref()
                .ok_or_else(|| AppError::Validation("URL WebDAV não informada".into()))?;
            let dst_url = format!("{}/{BACKUP_FILE_NAME}", base.trim_end_matches('/'));
            let mut req = client
                .put(&dst_url)
                .header("Content-Type", "application/gzip")
                .body(payload_gz.to_vec())
                .timeout(Duration::from_secs(30));
            if let (Some(u), Some(p)) = (account.username.as_deref(), account.password.as_deref()) {
                let auth = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                req = req.header("Authorization", format!("Basic {auth}"));
            }
            let resp = req.send().await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation(format!(
                    "Erro WebDAV PUT ({})",
                    resp.status()
                )));
            }
            Ok(CloudSyncResult {
                account_id: account.id.clone(),
                provider: "webdav".into(),
                uploaded_bytes,
                free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
                remote_location: dst_url,
                synced_at: now,
            })
        }
        "yandex" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Yandex Disk sem token".into()))?;
            let get_href = client
                .get(format!(
                    "https://cloud-api.yandex.net/v1/disk/resources/upload?path=app:/{BACKUP_FILE_NAME}&overwrite=true"
                ))
                .header("Authorization", format!("OAuth {tok}"))
                .send()
                .await?;
            let val: serde_json::Value = get_href.json().await?;
            let href = val
                .get("href")
                .and_then(|v| v.as_str())
                .ok_or_else(|| AppError::Validation("URL de upload Yandex indisponível".into()))?;
            let put_res = client.put(href).body(payload_gz.to_vec()).send().await?;
            if !put_res.status().is_success() {
                return Err(AppError::Validation(format!(
                    "Erro upload Yandex ({})",
                    put_res.status()
                )));
            }
            Ok(CloudSyncResult {
                account_id: account.id.clone(),
                provider: "yandex".into(),
                uploaded_bytes,
                free_bytes_after: Some(quota.free_bytes.saturating_sub(uploaded_bytes)),
                remote_location: format!("Yandex Disk/app:/{BACKUP_FILE_NAME}"),
                synced_at: now,
            })
        }
        other => Err(AppError::Validation(format!(
            "Upload direto ainda não suportado para {other}; use Pasta Sincronizada ou WebDAV"
        ))),
    }
}

pub async fn download_backup_from_cloud(
    client: &Client,
    account: &CloudAccountConfig,
) -> AppResult<UserLibraryData> {
    if let Some(ref local) = account.local_sync_path
        && !local.is_empty()
    {
        let p = Path::new(local).join(BACKUP_FILE_NAME);
        let bytes = fs::read(&p).map_err(|_| {
            AppError::Validation(format!(
                "Nenhum backup {BACKUP_FILE_NAME} encontrado em {}",
                p.to_string_lossy()
            ))
        })?;
        return decode_library_bytes(&bytes);
    }

    let bytes = match account.provider.as_str() {
        "google_drive" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Google Drive sem token".into()))?;
            let fid = find_gdrive_backup_file_id(client, tok)
                .await?
                .ok_or_else(|| {
                    AppError::Validation("Nenhum backup do Yozora encontrado neste Google Drive".into())
                })?;
            let resp = client
                .get(format!(
                    "https://www.googleapis.com/drive/v3/files/{fid}?alt=media"
                ))
                .bearer_auth(tok)
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::Validation(format_google_drive_api_error(
                    status, &body,
                )));
            }
            resp.bytes().await?.to_vec()
        }
        "onedrive" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("OneDrive sem token".into()))?;
            let resp = client
                .get(format!(
                    "https://graph.microsoft.com/v1.0/me/drive/special/approot:/{BACKUP_FILE_NAME}:/content"
                ))
                .bearer_auth(tok)
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation("Backup não encontrado no OneDrive".into()));
            }
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::Validation(format_google_drive_api_error(
                    status, &body,
                )));
            }
            resp.bytes().await?.to_vec()
        }
        "dropbox" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Dropbox sem token".into()))?;
            let arg = serde_json::json!({ "path": format!("/{BACKUP_FILE_NAME}") });
            let resp = client
                .post("https://content.dropboxapi.com/2/files/download")
                .bearer_auth(tok)
                .header("Dropbox-API-Arg", arg.to_string())
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation("Backup não encontrado no Dropbox".into()));
            }
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::Validation(format_google_drive_api_error(
                    status, &body,
                )));
            }
            resp.bytes().await?.to_vec()
        }
        "webdav" => {
            let base = account
                .webdav_url
                .as_deref()
                .ok_or_else(|| AppError::Validation("URL WebDAV não informada".into()))?;
            let src_url = format!("{}/{BACKUP_FILE_NAME}", base.trim_end_matches('/'));
            let mut req = client.get(&src_url).timeout(Duration::from_secs(30));
            if let (Some(u), Some(p)) = (account.username.as_deref(), account.password.as_deref()) {
                let auth = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                req = req.header("Authorization", format!("Basic {auth}"));
            }
            let resp = req.send().await?;
            if !resp.status().is_success() {
                return Err(AppError::Validation("Backup não encontrado no WebDAV".into()));
            }
            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::Validation(format_google_drive_api_error(
                    status, &body,
                )));
            }
            resp.bytes().await?.to_vec()
        }
        "yandex" => {
            let tok = account
                .access_token
                .as_deref()
                .ok_or_else(|| AppError::Validation("Yandex Disk sem token".into()))?;
            let get_href = client
                .get(format!(
                    "https://cloud-api.yandex.net/v1/disk/resources/download?path=app:/{BACKUP_FILE_NAME}"
                ))
                .header("Authorization", format!("OAuth {tok}"))
                .send()
                .await?;
            let val: serde_json::Value = get_href.json().await?;
            let href = val
                .get("href")
                .and_then(|v| v.as_str())
                .ok_or_else(|| AppError::Validation("Backup não encontrado no Yandex Disk".into()))?;
            client.get(href).send().await?.bytes().await?.to_vec()
        }
        other => {
            return Err(AppError::Validation(format!(
                "Restore não suportado para {other}"
            )));
        }
    };

    decode_library_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_library::encode_library_bytes_gz;
    use tempfile::tempdir;

    #[tokio::test]
    async fn local_cloud_folder_verifies_quota_uploads_and_restores_roundtrip() {
        let dir = tempdir().expect("tempdir");
        let client = crate::scraper::build_http_client().expect("http");
        let acc = CloudAccountConfig {
            id: "test_local".into(),
            provider: "terabox".into(),
            display_name: "TeraBox Sync".into(),
            account_email: None,
            client_id: None,
            client_secret: None,
            access_token: None,
            refresh_token: None,
            webdav_url: None,
            username: None,
            password: None,
            local_sync_path: Some(dir.path().to_string_lossy().to_string()),
            last_synced_at: None,
            last_used_bytes: None,
            last_total_bytes: None,
            last_free_bytes: None,
        };

        let sample = UserLibraryData::default();
        let gz = encode_library_bytes_gz(&sample).expect("gz");

        let quota = check_cloud_account_quota(&client, &acc, gz.len() as u64)
            .await
            .expect("quota");
        assert!(quota.has_enough_space);
        assert!(quota.free_bytes > 0);

        let synced = upload_backup_to_cloud(&client, &acc, &gz)
            .await
            .expect("upload");
        assert_eq!(synced.uploaded_bytes, gz.len() as u64);

        let restored = download_backup_from_cloud(&client, &acc)
            .await
            .expect("restore");
        assert_eq!(restored.custom_lists.len(), sample.custom_lists.len());
    }

    #[tokio::test]
    async fn google_oauth_rejects_missing_client_secret_before_opening_browser() {
        let client = crate::scraper::build_http_client().expect("http");
        let mut opened = false;
        let err = run_oauth_pkce_connect(
            &client,
            "google_drive",
            "12345.apps.googleusercontent.com",
            None,
            Some("Meu Drive"),
            |_| {
                opened = true;
                Ok(())
            },
        )
        .await
        .expect_err("Google Drive without Client Secret must fail upfront");
        assert!(!opened, "Must NOT open browser before validating Google Client Secret");
        assert!(err.to_string().contains("Client Secret"));
    }
}

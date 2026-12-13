//! "Relatar bug / Sugerir melhoria": monta a Issue do GitHub já preenchida,
//! com diagnóstico SEM dados pessoais (caminho do usuário e chaves removidos).

use serde::Serialize;
use tauri::State;

use crate::updater::{CURRENT_VERSION, REPO};

/// Limite prático de URL para o navegador/GitHub.
pub const MAX_ISSUE_URL: usize = 7_000;

/// Troca `C:\Users\<nome>` por `%USERPROFILE%` e remove chaves/tokens.
pub fn sanitize_diagnostics(text: &str) -> String {
    mask_secrets(&mask_user_paths(text))
}

fn mask_user_paths(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let (b, lb) = (s.as_bytes(), lower.as_bytes());
    let sep = |c: u8| c == b'\\' || c == b'/';
    let mut out = String::with_capacity(s.len());
    let (mut i, mut last) = (0usize, 0usize);
    while i + 9 <= b.len() {
        if b[i].is_ascii_alphabetic() && b[i + 1] == b':' && sep(b[i + 2]) && &lb[i + 3..i + 8] == b"users" && sep(b[i + 8]) {
            let mut j = i + 9;
            while j < b.len() && !sep(b[j]) && !matches!(b[j], b'"' | b'\'' | b'\n' | b'\r') {
                j += 1;
            }
            out.push_str(&s[last..i]);
            out.push_str("%USERPROFILE%");
            i = j;
            last = j;
            continue;
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

fn mask_secrets(s: &str) -> String {
    const MASK: &str = "[chave removida]";
    let mut out = s.to_string();
    for prefix in ["AIza", "sk-", "ghp_", "github_pat_", "Bearer "] {
        let mut from = 0usize;
        while let Some(pos) = out[from..].find(prefix) {
            let start = from + pos;
            let tok = start + prefix.len();
            let end = out[tok..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .map(|e| tok + e)
                .unwrap_or(out.len());
            if end - tok >= 16 {
                out.replace_range(start..end, MASK);
                from = start + MASK.len();
            } else {
                from = tok;
            }
        }
    }
    out
}

/// URL da Issue nova. Se o texto não couber, corta o corpo e devolve `true`
/// (o app copia o relatório completo para a área de transferência).
pub fn build_issue_url(kind: &str, title: &str, body: &str) -> (String, bool) {
    fn enc(s: &str) -> String {
        url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
    }
    let (label, prefix) = match kind {
        "bug" => ("bug", "[Bug] "),
        "feature" => ("enhancement", "[Sugestão] "),
        _ => ("question", ""),
    };
    let base = format!(
        "https://github.com/{REPO}/issues/new?labels={}&title={}&body=",
        enc(label),
        enc(&format!("{prefix}{title}"))
    );
    let url = format!("{base}{}", enc(body));
    if url.len() <= MAX_ISSUE_URL {
        return (url, false);
    }
    let note = "\n\n_(relatório cortado: o texto completo foi copiado para a área de transferência)_";
    let mut chars: Vec<char> = body.chars().collect();
    loop {
        chars.truncate(chars.len() * 8 / 10);
        let text: String = chars.iter().collect::<String>() + note;
        let url = format!("{base}{}", enc(&text));
        if url.len() <= MAX_ISSUE_URL || chars.is_empty() {
            return (url, true);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackDraft {
    pub url: String,
    pub truncated: bool,
    pub full_body: String,
}

fn windows_version() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        std::env::consts::OS.to_string()
    }
}

/// Diagnóstico (já sem dados pessoais) para anexar ao relatório.
#[tauri::command]
pub fn feedback_diagnostics(player: State<'_, crate::player::manager::PlayerManager>) -> String {
    let avail = crate::player::manager::player_availability(player);
    let mpv = avail.version.map(|v| format!("libmpv API {v}")).or(avail.reason).unwrap_or_default();
    let raw = format!(
        "Yozora {CURRENT_VERSION}\nSistema: {}\nArquitetura: {}\nPlayer: {mpv}\n\nLog recente:\n{}",
        windows_version(),
        std::env::consts::ARCH,
        crate::logging::tail(60).join("\n")
    );
    sanitize_diagnostics(&raw)
}

/// Monta a Issue: devolve a URL e o texto completo (para a área de transferência).
#[tauri::command]
pub fn feedback_build(kind: String, title: String, description: String, steps: String, diagnostics: Option<String>) -> FeedbackDraft {
    let diag = diagnostics.map(|d| sanitize_diagnostics(&d));
    let body = compose_issue_body(&description, &steps, diag.as_deref());
    let (url, truncated) = build_issue_url(&kind, &title, &body);
    FeedbackDraft { url, truncated, full_body: body }
}

/// Corpo da Issue em markdown.
pub fn compose_issue_body(description: &str, steps: &str, diagnostics: Option<&str>) -> String {
    let mut body = format!("## Descrição\n{}\n", description.trim());
    if !steps.trim().is_empty() {
        body.push_str(&format!("\n## Passos para reproduzir\n{}\n", steps.trim()));
    }
    if let Some(d) = diagnostics {
        body.push_str(&format!("\n<details><summary>Diagnóstico</summary>\n\n```\n{}\n```\n</details>\n", d.trim()));
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_removes_user_paths_and_keys() {
        // chave falsa montada na hora: nenhum texto com cara de chave real fica no código-fonte
        let fake_key = format!("{}{}", "AIza", "x".repeat(35));
        let raw = format!(
            "falhou C:\\Users\\Joana\\AppData\\Roaming\\x.log e c:/users/Fulano Silva/y.txt \
             chave {fake_key} token Bearer abcdefghijklmnopqrstuvwxyz0123 fim"
        );
        let s = sanitize_diagnostics(&raw);
        assert!(s.contains("%USERPROFILE%\\AppData\\Roaming\\x.log"), "{s}");
        assert!(s.contains("%USERPROFILE%/y.txt"), "{s}");
        assert!(!s.contains("Joana") && !s.contains("Fulano"), "{s}");
        assert!(!s.contains(&fake_key) && !s.contains("abcdefghijklmnop"), "{s}");
        assert!(s.contains("falhou") && s.ends_with("fim"));
    }

    #[test]
    fn issue_url_truncates_long_body() {
        let (short, cut) = build_issue_url("bug", "Player trava", "Passos: abrir o episódio");
        assert!(!cut);
        assert!(short.starts_with("https://github.com/XAlefeX/yozora-studio/issues/new?"));
        assert!(short.contains("labels=bug"));
        assert!(short.contains("title=%5BBug%5D+Player+trava"), "{short}");
        let long = "x".repeat(20_000);
        let (url, cut) = build_issue_url("feature", "Ideia", &long);
        assert!(cut);
        assert!(url.len() <= MAX_ISSUE_URL, "{}", url.len());
        assert!(url.contains("labels=enhancement"));
    }
}

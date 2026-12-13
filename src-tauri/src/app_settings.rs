//! Configurações que o Rust precisa conhecer (`app_settings.json`): player e
//! streaming (Fase 4); bandeja, inicialização e atualização (Fase 5).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerSettings {
    /// "auto" (RAM quando cabe), "ram" ou "disk"
    pub storage_mode: String,
    /// Buffer à frente em minutos (spec: 3)
    pub buffer_minutes: u32,
    /// Pausar os outros downloads enquanto assiste
    pub pause_downloads: bool,
    /// "off" ou um modo de `player::anime4k::ANIME4K_MODES` ("light"/"strong" antigos valem)
    pub anime4k: String,
    /// Preferência de áudio (lista do mpv `alang`)
    pub audio_langs: String,
    /// Preferência de legenda (lista do mpv `slang`)
    pub sub_langs: String,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            storage_mode: "auto".into(),
            buffer_minutes: 3,
            pause_downloads: true,
            anime4k: "off".into(),
            // Pedido do usuário: português primeiro, depois inglês (áudio e legenda).
            audio_langs: "por,pt,pt-BR,ptbr,pob,eng,en".into(),
            sub_langs: "pt-BR,pt,por,ptbr,pob,eng,en".into(),
        }
    }
}

/// Padrão de áudio das versões anteriores (japonês primeiro). Quem nunca mexeu
/// nele passa para o padrão novo; valor personalizado fica como está.
const OLD_DEFAULT_AUDIO_LANGS: &str = "jpn,ja,por,pt";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub player: PlayerSettings,
    /// Fechar a janela mantém o app na bandeja (padrão: ligado).
    pub keep_in_tray: bool,
    /// Já mostrou o aviso "o Yozora continua na bandeja".
    pub tray_hint_shown: bool,
    /// Iniciar com o Windows, minimizado (padrão: desligado).
    pub autostart: bool,
    /// "stable" ou "beta".
    pub update_channel: String,
    /// Notas da versão recém-instalada, mostradas uma vez ("o que mudou").
    pub last_update_notes: Option<serde_json::Value>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            player: PlayerSettings::default(),
            keep_in_tray: true,
            tray_hint_shown: false,
            autostart: false,
            update_channel: "stable".into(),
            last_update_notes: None,
        }
    }
}

/// Mescla `patch` (objeto JSON parcial) por cima de `base`, campo a campo.
pub fn merge_settings(base: &AppSettings, patch: &serde_json::Value) -> Result<AppSettings, String> {
    let mut value = serde_json::to_value(base).map_err(|e| e.to_string())?;
    merge_json(&mut value, patch);
    serde_json::from_value(value).map_err(|e| format!("configuração inválida: {e}"))
}

fn merge_json(dst: &mut serde_json::Value, src: &serde_json::Value) {
    match (dst, src) {
        (serde_json::Value::Object(d), serde_json::Value::Object(s)) => {
            for (k, v) in s {
                merge_json(d.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (d, s) => *d = s.clone(),
    }
}

pub struct AppSettingsStore {
    path: PathBuf,
    data: Mutex<AppSettings>,
}

impl AppSettingsStore {
    pub fn load(path: PathBuf) -> Self {
        let mut data: AppSettings = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if data.player.audio_langs == OLD_DEFAULT_AUDIO_LANGS {
            data.player.audio_langs = PlayerSettings::default().audio_langs;
        }
        Self { path, data: Mutex::new(data) }
    }

    pub fn get(&self) -> AppSettings {
        self.data.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn update(&self, patch: &serde_json::Value) -> Result<AppSettings, String> {
        let mut g = self.data.lock().map_err(|_| "configurações travadas".to_string())?;
        let next = merge_settings(&g, patch)?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, bytes).map_err(|e| e.to_string())?;
        *g = next.clone();
        Ok(next)
    }
}

#[tauri::command]
pub fn app_settings_get(state: tauri::State<'_, AppSettingsStore>) -> AppSettings {
    state.get()
}

#[tauri::command]
pub fn app_settings_set(state: tauri::State<'_, AppSettingsStore>, patch: serde_json::Value) -> Result<AppSettings, String> {
    state.update(&patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_merges_nested_fields() {
        let base = AppSettings::default();
        let next = merge_settings(&base, &serde_json::json!({ "player": { "bufferMinutes": 5 } })).unwrap();
        assert_eq!(next.player.buffer_minutes, 5);
        assert_eq!(next.player.storage_mode, "auto", "campos fora do patch ficam");
        assert!(merge_settings(&base, &serde_json::json!({ "player": { "bufferMinutes": "x" } })).is_err());
    }

    #[test]
    fn settings_load_tolerates_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app_settings.json");
        std::fs::write(&path, br#"{"player":{"anime4k":"light"}}"#).unwrap();
        let store = AppSettingsStore::load(path);
        let s = store.get();
        assert_eq!(s.player.anime4k, "light");
        assert_eq!(s.player.buffer_minutes, 3);
    }

    #[test]
    fn player_prefers_portuguese_then_english_for_audio_and_subs() {
        let p = PlayerSettings::default();
        let is_pt = |t: &str| matches!(t, "pt" | "por" | "pt-BR" | "ptbr" | "pob");
        let is_en = |t: &str| matches!(t, "en" | "eng");
        for list in [&p.audio_langs, &p.sub_langs] {
            let tags: Vec<&str> = list.split(',').collect();
            let last_pt = tags.iter().rposition(|t| is_pt(t)).expect("tem português");
            let first_en = tags.iter().position(|t| is_en(t)).expect("tem inglês");
            assert!(last_pt < first_en, "português antes do inglês: {list}");
            assert!(!tags.contains(&"jpn") && !tags.contains(&"ja"), "japonês fora da preferência: {list}");
        }
    }

    #[test]
    fn old_default_audio_langs_migrate_on_load_but_custom_value_stays() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.json");
        std::fs::write(&old, br#"{"player":{"audioLangs":"jpn,ja,por,pt"}}"#).unwrap();
        let migrated = AppSettingsStore::load(old).get().player.audio_langs;
        assert_ne!(migrated, "jpn,ja,por,pt", "o padrão antigo (japonês primeiro) é trocado");
        assert_eq!(migrated, PlayerSettings::default().audio_langs);
        let custom = dir.path().join("custom.json");
        std::fs::write(&custom, br#"{"player":{"audioLangs":"jpn,eng"}}"#).unwrap();
        assert_eq!(AppSettingsStore::load(custom).get().player.audio_langs, "jpn,eng");
    }
}

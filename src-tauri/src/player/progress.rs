//! Progresso de reprodução (`watch_progress.json`): retomar de onde parou e
//! alimentar "Continuar assistindo".

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Fração da duração a partir da qual o episódio conta como assistido (spec: 90%).
pub const WATCHED_FRACTION: f64 = 0.9;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatchProgress {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    pub position: f64,
    pub duration: f64,
    pub updated_at: String,
    #[serde(default)]
    pub finished: bool,
    /// "anime" | "movie" | "series": em qual "Continuar assistindo" aparece.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Junta os episódios da mesma obra (ex.: "anime:<anilistId>").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_key: Option<String>,
    /// Pedido do player para reabrir daqui (o mesmo que o front mandou, sem `startAt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopen: Option<serde_json::Value>,
}

/// "Continuar assistindo" de uma categoria: o episódio mais recente de cada obra,
/// só se dá para reabrir, já passou de 30 s e não terminou. Mais novos primeiro.
pub fn continue_watching(entries: Vec<WatchProgress>, category: &str) -> Vec<WatchProgress> {
    let mut latest: HashMap<String, WatchProgress> = HashMap::new();
    for e in entries.into_iter().filter(|e| e.category.as_deref() == Some(category)) {
        let group = e.group_key.clone().unwrap_or_else(|| e.key.clone());
        match latest.get(&group) {
            Some(cur) if cur.updated_at >= e.updated_at => {}
            _ => {
                latest.insert(group, e);
            }
        }
    }
    let mut out: Vec<WatchProgress> = latest
        .into_values()
        .filter(|e| e.reopen.is_some() && resume_position(e).is_some())
        .collect();
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out
}

pub fn should_mark_watched(position: f64, duration: f64) -> bool {
    duration > 0.0 && position / duration >= WATCHED_FRACTION
}

/// Posição para retomar: nada se faltar pouco (já assistido) ou se mal começou.
pub fn resume_position(p: &WatchProgress) -> Option<f64> {
    if p.finished || should_mark_watched(p.position, p.duration) || p.position < 30.0 {
        None
    } else {
        Some(p.position)
    }
}

pub struct ProgressStore {
    path: PathBuf,
    data: Mutex<HashMap<String, WatchProgress>>,
}

impl ProgressStore {
    pub fn load(path: PathBuf) -> Self {
        let data = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { path, data: Mutex::new(data) }
    }

    pub fn get(&self, key: &str) -> Option<WatchProgress> {
        self.data.lock().ok()?.get(key).cloned()
    }

    pub fn record(&self, entry: WatchProgress) {
        let mut entry = entry;
        entry.finished = should_mark_watched(entry.position, entry.duration);
        if let Ok(mut g) = self.data.lock() {
            g.insert(entry.key.clone(), entry);
        }
        self.persist();
    }

    /// Mais recentes primeiro.
    pub fn list(&self) -> Vec<WatchProgress> {
        let mut v: Vec<WatchProgress> = self.data.lock().map(|g| g.values().cloned().collect()).unwrap_or_default();
        v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        v
    }

    pub fn remove(&self, key: &str) -> bool {
        let removed = self.data.lock().map(|mut g| g.remove(key).is_some()).unwrap_or(false);
        if removed {
            self.persist();
        }
        removed
    }

    fn persist(&self) {
        if let Ok(g) = self.data.lock()
            && let Ok(bytes) = serde_json::to_vec(&*g)
        {
            let _ = std::fs::write(&self.path, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, position: f64, duration: f64, at: &str) -> WatchProgress {
        WatchProgress {
            key: key.into(),
            title: "Frieren".into(),
            subtitle: Some("Episódio 3".into()),
            cover_url: None,
            position,
            duration,
            updated_at: at.into(),
            finished: false,
            category: None,
            group_key: None,
            reopen: None,
        }
    }

    #[test]
    fn continue_watching_keeps_latest_unfinished_episode_per_show() {
        let mk = |key: &str, group: &str, cat: &str, pos: f64, at: &str| WatchProgress {
            category: Some(cat.into()),
            group_key: Some(group.into()),
            reopen: Some(serde_json::json!({ "progressKey": key })),
            ..entry(key, pos, 1440.0, at)
        };
        let list = vec![
            mk("anime:1:ep:3", "anime:1", "anime", 600.0, "2026-12-10T00:00:00Z"),
            mk("anime:1:ep:4", "anime:1", "anime", 300.0, "2026-12-11T00:00:00Z"),
            mk("anime:2:ep:1", "anime:2", "anime", 1400.0, "2026-12-12T00:00:00Z"),
            mk("anime:3:ep:1", "anime:3", "anime", 10.0, "2026-12-12T00:00:00Z"),
            mk("movie:tt1", "movie:tt1", "movie", 900.0, "2026-12-12T01:00:00Z"),
            WatchProgress { reopen: None, ..mk("anime:4:ep:2", "anime:4", "anime", 700.0, "2026-12-12T02:00:00Z") },
            mk("anime:5:ep:9", "anime:5", "anime", 800.0, "2026-12-12T03:00:00Z"),
            mk("anime:6:ep:1", "anime:6", "anime", 600.0, "2026-12-09T00:00:00Z"),
            mk("anime:6:ep:2", "anime:6", "anime", 1430.0, "2026-12-12T04:00:00Z"),
        ];
        let keys = |cat: &str| -> Vec<String> { continue_watching(list.clone(), cat).into_iter().map(|p| p.key).collect() };
        // 1: o episódio mais recente da obra; 2: terminado; 3: < 30 s; 4: sem como reabrir;
        // 6: o último episódio visto terminou, então a obra sai da fila.
        assert_eq!(keys("anime"), vec!["anime:5:ep:9", "anime:1:ep:4"]);
        assert_eq!(keys("movie"), vec!["movie:tt1"]);
        assert!(keys("series").is_empty());
    }

    #[test]
    fn progress_marks_watched_at_90_percent() {
        assert!(!should_mark_watched(1200.0, 1440.0));
        assert!(should_mark_watched(1296.0, 1440.0));
        assert!(!should_mark_watched(10.0, 0.0), "sem duração não marca");
    }

    #[test]
    fn resume_position_skips_start_and_finished() {
        assert_eq!(resume_position(&entry("a", 600.0, 1440.0, "x")), Some(600.0));
        assert_eq!(resume_position(&entry("a", 20.0, 1440.0, "x")), None, "menos de 30 s não retoma");
        assert_eq!(resume_position(&entry("a", 1400.0, 1440.0, "x")), None, "já assistido começa do zero");
    }

    #[test]
    fn progress_store_records_and_lists_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("watch_progress.json");
        let store = ProgressStore::load(path.clone());
        store.record(entry("old", 100.0, 1440.0, "2026-12-01T00:00:00Z"));
        store.record(entry("new", 1350.0, 1440.0, "2026-12-12T00:00:00Z"));
        let list = store.list();
        assert_eq!(list[0].key, "new");
        assert!(list[0].finished, "≥ 90% vira assistido");
        let reloaded = ProgressStore::load(path);
        assert_eq!(reloaded.get("old").map(|p| p.position), Some(100.0));
        assert!(reloaded.remove("old"));
        assert!(reloaded.get("old").is_none());
    }
}

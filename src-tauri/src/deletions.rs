//! Exclusões seguras: tudo vai para a Lixeira do Windows (nunca exclusão
//! permanente) e só dentro das pastas de mídia configuradas no Yozora.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::commands::AppState;
use crate::error::{AppError, AppResult};
use crate::library_scanner::make_rule_key;
use crate::manga_cbz::CbzDownloadJob;

/// Confere que `path` existe e fica DENTRO de uma das raízes (nunca a própria
/// raiz, nunca com `..`). Devolve o caminho original quando é seguro apagar.
pub fn ensure_inside_roots(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("caminho com '..' não é permitido".into());
    }
    let target = std::fs::canonicalize(path).map_err(|_| format!("{} não existe", path.display()))?;
    let inside = roots
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|r| target != r && target.starts_with(&r));
    if inside {
        Ok(path.to_path_buf())
    } else {
        Err(format!("{} está fora das pastas de mídia do Yozora", path.display()))
    }
}

/// Raízes de mídia: pastas de anime, filmes/séries e mangás + pastas-mãe das
/// regras de auto-sync (pastas de anime fora da raiz padrão).
fn media_roots(state: &AppState) -> Vec<PathBuf> {
    let mut roots = vec![state.torrent.default_download_dir()];
    if let Ok(g) = state.store.lock() {
        roots.extend(g.default_download_dir().map(PathBuf::from));
        roots.extend(g.cinema_download_dir().map(PathBuf::from));
        roots.extend(g.manga_download_dir().map(PathBuf::from));
        roots.extend(
            g.list_auto_sync_rules()
                .iter()
                .filter_map(|r| Path::new(&r.folder_path).parent().map(Path::to_path_buf)),
        );
    }
    roots
}

async fn trash_inside_roots(path: String, roots: Vec<PathBuf>) -> AppResult<()> {
    tokio::task::spawn_blocking(move || {
        let ok = ensure_inside_roots(Path::new(&path), &roots).map_err(AppError::Validation)?;
        trash::delete(&ok).map_err(|e| AppError::Parse(format!("Lixeira: {e}")))
    })
    .await
    .map_err(|e| AppError::Parse(e.to_string()))?
}

/// Remove um job da lista de downloads CBZ (cancela antes se estiver rodando).
#[tauri::command]
pub async fn manga_cbz_remove_job(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
) -> AppResult<Vec<CbzDownloadJob>> {
    let jobs = state.manga_cbz.remove_job(&job_id);
    let _ = app.emit("manga-cbz-downloads-tick", &jobs);
    Ok(jobs)
}

/// Pasta de mangá offline → Lixeira.
#[tauri::command]
pub async fn manga_delete_offline_folder(state: State<'_, AppState>, path: String) -> AppResult<()> {
    trash_inside_roots(path, media_roots(&state)).await
}

/// Pasta de anime → Lixeira, e esquece regra de auto-sync e metadados dela.
#[tauri::command]
pub async fn library_delete_anime_folder(state: State<'_, AppState>, path: String) -> AppResult<()> {
    let folder_key = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(make_rule_key);
    trash_inside_roots(path.clone(), media_roots(&state)).await?;
    if let Ok(mut g) = state.store.lock() {
        g.remove_auto_sync_rules_for_folder(&path);
        if let Some(k) = folder_key {
            let _ = g.remove_folder_metas(&[k]);
        }
    }
    Ok(())
}

/// Para de acompanhar uma série (os arquivos ficam).
#[tauri::command]
pub async fn series_stop_tracking(state: State<'_, AppState>, imdb_id: String) -> AppResult<bool> {
    let store = Arc::clone(&state.store);
    let mut g = store.lock().map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    Ok(g.remove_series_auto_sync_rule(&imdb_id))
}

/// Um arquivo de episódio → Lixeira.
#[tauri::command]
pub async fn delete_episode_file(state: State<'_, AppState>, path: String) -> AppResult<()> {
    trash_inside_roots(path, media_roots(&state)).await
}

/// Apaga o cache de textos traduzidos (sinopses etc.). Devolve quantos itens saíram.
#[tauri::command]
pub async fn translation_clear_cache(state: State<'_, AppState>) -> AppResult<usize> {
    let mut g = state.store.lock().map_err(|_| AppError::Parse("catalog lock poisoned".into()))?;
    Ok(g.clear_translations())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_guard_accepts_child() {
        let root = tempfile::tempdir().unwrap();
        let anime = root.path().join("Frieren");
        std::fs::create_dir(&anime).unwrap();
        assert_eq!(ensure_inside_roots(&anime, &[root.path().to_path_buf()]), Ok(anime));
    }

    #[test]
    fn delete_guard_rejects_outside_roots() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let f = other.path().join("pessoal.txt");
        std::fs::write(&f, b"x").unwrap();
        assert!(ensure_inside_roots(&f, &[root.path().to_path_buf()]).is_err());
    }

    #[test]
    fn delete_guard_rejects_parent_traversal() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("a")).unwrap();
        let sneaky = root.path().join("a").join("..").join("..").join(other.path().file_name().unwrap());
        assert!(ensure_inside_roots(&sneaky, &[root.path().to_path_buf()]).is_err());
    }

    #[test]
    fn delete_guard_rejects_root_itself_and_missing_paths() {
        let root = tempfile::tempdir().unwrap();
        let roots = [root.path().to_path_buf()];
        assert!(ensure_inside_roots(root.path(), &roots).is_err(), "a raiz nunca é apagada");
        assert!(ensure_inside_roots(&root.path().join("nao-existe"), &roots).is_err());
    }
}

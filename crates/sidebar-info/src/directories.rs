use crate::Source;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub(crate) struct WorkspaceDirectory {
    id: String,
    path: PathBuf,
    descendants: bool,
}

pub(crate) async fn canonical_directory(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let canonical = tokio::fs::canonicalize(path).await.ok()?;
    tokio::fs::metadata(&canonical)
        .await
        .ok()?
        .is_dir()
        .then_some(canonical)
}

pub(crate) async fn workspace_directories(
    source: &Source,
    roots: &BTreeMap<String, String>,
) -> Vec<WorkspaceDirectory> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let home = match home {
        Some(p) => canonical_directory(Path::new(&p)).await,
        None => None,
    };
    let mut result = Vec::new();
    for workspace in &source.workspaces {
        let root = roots.get(&workspace.id).filter(|s| !s.is_empty());
        let path = root.unwrap_or(&workspace.path);
        if let Some(path) = canonical_directory(Path::new(path)).await {
            let descendants =
                root.is_some() && Some(&path) != home.as_ref() && path.parent().is_some();
            result.push(WorkspaceDirectory {
                id: workspace.id.clone(),
                path,
                descendants,
            });
        }
    }
    result
}

pub(crate) async fn workspace_for_directory(
    path: &str,
    candidates: &[WorkspaceDirectory],
) -> Option<String> {
    let path = canonical_directory(Path::new(path)).await?;
    let mut best = None;
    let mut depth = 0;
    let mut count = 0;
    for candidate in candidates {
        if path != candidate.path && !(candidate.descendants && path.starts_with(&candidate.path)) {
            continue;
        }
        let candidate_depth = candidate.path.components().count();
        if candidate_depth > depth {
            depth = candidate_depth;
            count = 1;
            best = Some(candidate.id.clone());
        } else if candidate_depth == depth {
            count += 1;
        }
    }
    if count == 1 { best } else { None }
}

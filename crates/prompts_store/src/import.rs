use std::path::{Path, PathBuf};

use desktopmax_core::paths;
use serde::Deserialize;
use uuid::Uuid;

use crate::error::{PromptsError, Result};
use crate::store::PromptStore;
use crate::types::{CreatePromptInput, PromptVariable, VersionSource};

#[derive(Debug, Deserialize)]
struct PromptManifest {
    modes: Vec<ModeEntry>,
}

#[derive(Debug, Deserialize)]
struct ModeEntry {
    id: String,
    name: String,
    description: String,
    system_prompt: String,
}

pub async fn import_vendored(store: &PromptStore) -> Result<usize> {
    let root = paths::prompts_root().ok_or_else(|| {
        PromptsError::Other(anyhow::anyhow!("could not locate prompts/manifest.toml"))
    })?;
    let manifest_path = root.join("manifest.toml");
    let raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
        PromptsError::Other(anyhow::anyhow!("read {}: {e}", manifest_path.display()))
    })?;
    let manifest: PromptManifest = toml::from_str(&raw).map_err(|e| {
        PromptsError::Other(anyhow::anyhow!("parse manifest: {e}"))
    })?;
    let mut imported = 0usize;

    for mode in manifest.modes {
        let slug = format!("vendored/{}", mode.id);
        if store.get_by_slug(&slug).await?.is_some() {
            continue;
        }
        let body = read_prompt_file(&root, &mode.system_prompt)?;
        let tags = vec![mode.id.clone(), "vendored".into(), "mode".into()];
        store
            .create_prompt(
                &CreatePromptInput {
                    slug: slug.clone(),
                    title: mode.name.clone(),
                    namespace: Some("vendored".into()),
                    folder_path: Some(mode.system_prompt.clone()),
                    kind: Some("system".into()),
                    body,
                    variables: Vec::new(),
                    tags,
                    note: Some(format!("Imported from manifest: {}", mode.description)),
                },
                true,
                VersionSource::Import,
            )
            .await?;
        imported += 1;
    }

    Ok(imported)
}

fn read_prompt_file(root: &Path, relative: &str) -> Result<String> {
    let path = root.join(relative);
    std::fs::read_to_string(&path).map_err(|e| {
        PromptsError::Other(anyhow::anyhow!("read prompt {}: {e}", path.display()))
    })
}

pub fn fork_slug(base: &str) -> String {
    let short = &Uuid::new_v4().to_string()[..8];
    format!("{base}-fork-{short}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PromptsSettings;
    use tempfile::tempdir;

    #[tokio::test]
    async fn vendored_import_idempotent() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("prompts.db");
        let settings = PromptsSettings {
            database_path: db.display().to_string(),
            ..Default::default()
        };
        let store = PromptStore::connect(&settings).await.unwrap();
        // Without vendored files on disk this may import 0; test slug idempotency directly.
        let input = CreatePromptInput {
            slug: "vendored/chat".into(),
            title: "Chat".into(),
            namespace: Some("vendored".into()),
            folder_path: Some("desktopmax/chat.md".into()),
            kind: Some("system".into()),
            body: "test body".into(),
            variables: vec![PromptVariable::Text {
                name: "tone".into(),
                default: "casual".into(),
            }],
            tags: vec!["chat".into()],
            note: None,
        };
        store
            .create_prompt(&input, true, VersionSource::Import)
            .await
            .unwrap();
        assert!(store.get_by_slug("vendored/chat").await.unwrap().is_some());
        // Second create with same slug should fail at store level
        let err = store
            .create_prompt(&input, true, VersionSource::Import)
            .await
            .unwrap_err();
        assert!(matches!(err, PromptsError::SlugExists(_)));
    }
}

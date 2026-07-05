use crate::state::AppState;
use desktopmax_prompts_store::{
    CreatePromptInput, CreateVersionInput, PromptVariable, VersionSource,
};
use serde::Deserialize;
use tauri::State;
use tokio::sync::Mutex;

fn prompt_to_json(p: &desktopmax_prompts_store::PromptRecord) -> serde_json::Value {
    serde_json::json!({
        "id": p.id,
        "slug": p.slug,
        "title": p.title,
        "namespace": p.namespace,
        "folder_path": p.folder_path,
        "kind": p.kind,
        "current_version_id": p.current_version_id,
        "is_vendored": p.is_vendored,
        "archived": p.archived,
        "tags": p.tags,
        "created_at": p.created_at.to_rfc3339(),
        "updated_at": p.updated_at.to_rfc3339(),
    })
}

fn version_to_json(v: &desktopmax_prompts_store::PromptVersionRecord) -> serde_json::Value {
    serde_json::json!({
        "id": v.id,
        "prompt_id": v.prompt_id,
        "version": v.version,
        "body": v.body,
        "variables": v.variables,
        "parent_version_id": v.parent_version_id,
        "source": v.source.as_str(),
        "eval_score": v.eval_score,
        "note": v.note,
        "created_at": v.created_at.to_rfc3339(),
    })
}

#[tauri::command]
pub async fn prompt_list(
    include_archived: Option<bool>,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let items = rt
        .store()
        .list_prompts(include_archived.unwrap_or(false), 200)
        .await
        .map_err(|e| e.to_string())?;
    Ok(items.iter().map(prompt_to_json).collect())
}

#[tauri::command]
pub async fn prompt_get(
    id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let pv = rt
        .store()
        .get_with_current(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "prompt": prompt_to_json(&pv.prompt),
        "version": version_to_json(&pv.version),
    }))
}

#[tauri::command]
pub async fn prompt_get_version(
    version_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let vid = uuid::Uuid::parse_str(&version_id).map_err(|e| e.to_string())?;
    let version = rt
        .store()
        .get_version(vid)
        .await
        .map_err(|e| e.to_string())?;
    let prompt = rt
        .store()
        .get_prompt(version.prompt_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "prompt": prompt_to_json(&prompt),
        "version": version_to_json(&version),
    }))
}

#[derive(Deserialize)]
pub struct CreatePromptRequest {
    pub slug: String,
    pub title: String,
    pub body: String,
    pub namespace: Option<String>,
    pub folder_path: Option<String>,
    pub kind: Option<String>,
    pub tags: Option<Vec<String>>,
    pub variables: Option<Vec<PromptVariable>>,
    pub note: Option<String>,
}

#[tauri::command]
pub async fn prompt_create(
    payload: CreatePromptRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let pv = rt
        .store()
        .create_prompt(
            &CreatePromptInput {
                slug: payload.slug,
                title: payload.title,
                namespace: payload.namespace,
                folder_path: payload.folder_path,
                kind: payload.kind,
                body: payload.body,
                variables: payload.variables.unwrap_or_default(),
                tags: payload.tags.unwrap_or_default(),
                note: payload.note,
            },
            false,
            VersionSource::Manual,
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "prompt": prompt_to_json(&pv.prompt),
        "version": version_to_json(&pv.version),
    }))
}

#[tauri::command]
pub async fn prompt_fork(
    id: String,
    slug: Option<String>,
    title: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let pv = rt
        .store()
        .fork_prompt(uuid, slug, title)
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "prompt": prompt_to_json(&pv.prompt),
        "version": version_to_json(&pv.version),
    }))
}

#[derive(Deserialize)]
pub struct CreateVersionRequest {
    pub prompt_id: String,
    pub body: String,
    pub variables: Option<Vec<PromptVariable>>,
    pub parent_version_id: Option<String>,
    pub note: Option<String>,
}

#[tauri::command]
pub async fn prompt_version_create(
    payload: CreateVersionRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let prompt_id = uuid::Uuid::parse_str(&payload.prompt_id).map_err(|e| e.to_string())?;
    let parent = payload
        .parent_version_id
        .as_ref()
        .map(|s| uuid::Uuid::parse_str(s))
        .transpose()
        .map_err(|e| e.to_string())?;
    let version = rt
        .store()
        .create_version(&CreateVersionInput {
            prompt_id,
            body: payload.body,
            variables: payload.variables.unwrap_or_default(),
            source: VersionSource::Manual,
            parent_version_id: parent,
            note: payload.note,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(version_to_json(&version))
}

#[tauri::command]
pub async fn prompt_version_list(
    prompt_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&prompt_id).map_err(|e| e.to_string())?;
    let versions = rt
        .store()
        .list_versions(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(versions.iter().map(version_to_json).collect())
}

#[tauri::command]
pub async fn prompt_set_current_version(
    prompt_id: String,
    version_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let pid = uuid::Uuid::parse_str(&prompt_id).map_err(|e| e.to_string())?;
    let vid = uuid::Uuid::parse_str(&version_id).map_err(|e| e.to_string())?;
    let pv = rt
        .store()
        .set_current_version(pid, vid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "prompt": prompt_to_json(&pv.prompt),
        "version": version_to_json(&pv.version),
    }))
}

#[tauri::command]
pub async fn prompt_search(
    query: String,
    limit: Option<i64>,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let hits = rt
        .store()
        .search(&query, limit.unwrap_or(30))
        .await
        .map_err(|e| e.to_string())?;
    Ok(hits
        .into_iter()
        .map(|h| {
            serde_json::json!({
                "prompt_id": h.prompt_id,
                "slug": h.slug,
                "title": h.title,
                "snippet": h.snippet,
                "is_vendored": h.is_vendored,
                "tags": h.tags,
            })
        })
        .collect())
}

#[tauri::command]
pub async fn prompt_diff(
    from_version_id: String,
    to_version_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let rt = state
        .prompts_store()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Prompt library is disabled.")?;
    let from = uuid::Uuid::parse_str(&from_version_id).map_err(|e| e.to_string())?;
    let to = uuid::Uuid::parse_str(&to_version_id).map_err(|e| e.to_string())?;
    let lines = rt.store().diff(from, to).await.map_err(|e| e.to_string())?;
    Ok(lines
        .into_iter()
        .map(|l| {
            serde_json::json!({
                "kind": match l.kind {
                    desktopmax_prompts_store::DiffLineKind::Unchanged => "unchanged",
                    desktopmax_prompts_store::DiffLineKind::Added => "added",
                    desktopmax_prompts_store::DiffLineKind::Removed => "removed",
                },
                "text": l.text,
                "old_line": l.old_line,
                "new_line": l.new_line,
            })
        })
        .collect())
}

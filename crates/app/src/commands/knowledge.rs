use crate::state::AppState;
use serde::Deserialize;
use tauri::State;
use tokio::sync::Mutex;

#[tauri::command]
pub async fn knowledge_list_sources(
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let knowledge = state
        .knowledge()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Knowledge is not enabled. Turn it on in Settings.")?;
    let k = knowledge.lock().await;
    let sources = k
        .list_sources(&state.session)
        .await
        .map_err(|e| e.to_string())?;
    Ok(sources
        .into_iter()
        .map(|s| {
            serde_json::json!({
                "id": s.id,
                "display_name": s.display_name,
                "source_type": s.source_type,
                "enabled": s.enabled,
                "base_url": s.base_url,
                "health_status": format!("{:?}", s.health.status).to_lowercase(),
                "health_message": s.health.message,
                "active_scope_id": s.active_scope_id,
                "active_scope_name": s.active_scope_name,
                "manage_url": s.manage_url,
            })
        })
        .collect())
}

#[tauri::command]
pub async fn knowledge_list_scopes(
    source_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let knowledge = state
        .knowledge()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Knowledge is not enabled.")?;
    let k = knowledge.lock().await;
    let scopes = k.list_scopes(&source_id).await.map_err(|e| e.to_string())?;
    Ok(scopes
        .into_iter()
        .map(|s| serde_json::json!({ "id": s.id, "name": s.name, "description": s.description }))
        .collect())
}

#[derive(Deserialize)]
pub struct SetScopeRequest {
    pub source_id: String,
    pub scope_id: String,
    pub scope_name: Option<String>,
}

#[tauri::command]
pub async fn knowledge_set_scope(
    payload: SetScopeRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let knowledge = state
        .knowledge()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Knowledge is not enabled.")?;
    let mut k = knowledge.lock().await;
    k.set_scope(
        &mut state.session,
        &payload.source_id,
        &payload.scope_id,
        payload.scope_name.as_deref(),
    );
    Ok(())
}

#[tauri::command]
pub async fn knowledge_set_source_enabled(
    source_id: String,
    enabled: bool,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let knowledge = state
        .knowledge()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Knowledge is not enabled.")?;
    let mut k = knowledge.lock().await;
    k.set_source_enabled(&source_id, enabled);
    Ok(())
}

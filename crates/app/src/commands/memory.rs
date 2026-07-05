use crate::state::AppState;
use desktopmax_memory::{MemoryCategory, MemoryConsolidator};
use serde::Deserialize;
use tauri::State;
use tokio::sync::Mutex;

#[tauri::command]
pub async fn memory_list_pending(
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled. Turn it on in Settings.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let items = mem
        .store()
        .list_pending(user_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(items
        .into_iter()
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "text": p.object_text,
                "category": p.category.as_str(),
                "category_label": p.category.friendly_label(),
                "subject": p.subject,
                "created_at": p.created_at.to_rfc3339(),
            })
        })
        .collect())
}

#[tauri::command]
pub async fn memory_list_saved(
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for cat in [
        MemoryCategory::Profile,
        MemoryCategory::Objective,
        MemoryCategory::Opinion,
        MemoryCategory::Temporal,
        MemoryCategory::Preference,
        MemoryCategory::Relationship,
        MemoryCategory::Project,
        MemoryCategory::Constraint,
    ] {
        let facts = mem
            .store()
            .list_active_facts_by_category(user_id, cat, 50)
            .await
            .map_err(|e| e.to_string())?;
        for f in facts {
            out.push(serde_json::json!({
                "id": f.id,
                "text": f.object_text,
                "category": cat.as_str(),
                "category_label": cat.friendly_label(),
                "since": f.valid_from.format("%b %d, %Y").to_string(),
            }));
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn memory_approve(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store()
        .approve_pending(user_id, uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn memory_dismiss(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store()
        .reject_pending(user_id, uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn memory_update(
    id: String,
    text: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store()
        .update_pending_text(user_id, uuid, &text)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Deserialize)]
pub struct AddMemoryRequest {
    pub category: String,
    pub text: String,
}

#[tauri::command]
pub async fn memory_add(
    payload: AddMemoryRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let cat = MemoryCategory::parse_category(&payload.category).unwrap_or(MemoryCategory::Profile);
    mem.store()
        .add_manual_fact(user_id, cat, &payload.text, None)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn memory_delete(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store()
        .delete_active_fact(user_id, uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn memory_list_questions(
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let questions = MemoryConsolidator::list_pending_resolutions(mem.store(), user_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(questions
        .into_iter()
        .map(|q| {
            serde_json::json!({
                "id": q.id,
                "text": q.question_text,
                "options": q.options.iter().map(|o| serde_json::json!({
                    "id": o.id,
                    "label": o.label,
                    "description": o.description,
                })).collect::<Vec<_>>(),
            })
        })
        .collect())
}

#[tauri::command]
pub async fn memory_resolve(
    question_id: String,
    option_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state
        .memory()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let qid = uuid::Uuid::parse_str(&question_id).map_err(|e| e.to_string())?;
    MemoryConsolidator::resolve_question(mem.store(), user_id, qid, &option_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

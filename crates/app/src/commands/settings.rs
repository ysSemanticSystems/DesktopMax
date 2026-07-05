use std::time::Duration;

use crate::state::AppState;
use desktopmax_core::provider::factory;
use desktopmax_core::{AppConfig, ModeId, ProviderKind, Session};
use desktopmax_knowledge::KnowledgeRuntime;
use desktopmax_memory::MemoryConsolidator;
use serde::{Deserialize, Serialize};
use tauri::State;
use tokio::sync::Mutex;

#[derive(Serialize)]
pub struct Dashboard {
    pub connected: bool,
    pub provider_label: String,
    pub mode: String,
    pub mode_label: String,
    pub memory_enabled: bool,
    pub memory_connected: bool,
    pub pending_memory_count: i64,
    pub pending_questions_count: usize,
    pub saved_memory_count: i64,
    pub knowledge_enabled: bool,
    pub knowledge_scope_label: Option<String>,
    pub active_conversation_id: Option<String>,
}

fn mode_label(mode: &str) -> &'static str {
    match mode {
        "code" => "Code assistant",
        "cowork" => "Cowork",
        _ => "Chat",
    }
}

fn provider_label(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Anthropic => "Claude (Anthropic)",
        ProviderKind::Lmstudio => "Local model (LM Studio)",
    }
}

#[tauri::command]
pub async fn get_dashboard(state: State<'_, Mutex<AppState>>) -> Result<Dashboard, String> {
    let mut state = state.lock().await;
    let connected = state.agent.is_some();
    let mode = state.session.mode.as_str().to_string();
    let provider = state.config.provider.kind;

    let mut memory_connected = false;
    let mut pending_memory_count = 0i64;
    let mut pending_questions_count = 0usize;
    let mut saved_memory_count = 0i64;

    if state.config.memory.enabled {
        let memory_stats = tokio::time::timeout(Duration::from_millis(800), async {
            if let Ok(Some(mem)) = state.memory().await {
                let user_id = mem.store().ensure_user().await.ok()?;
                let pending_memory_count = mem.store().count_pending(user_id).await.unwrap_or(0);
                let pending_questions_count =
                    MemoryConsolidator::list_pending_resolutions(mem.store(), user_id)
                        .await
                        .map(|q| q.len())
                        .unwrap_or(0);
                let stats = mem.store().stats(user_id).await.ok()?;
                Some((true, pending_memory_count, pending_questions_count, stats.2))
            } else {
                None
            }
        })
        .await;

        if let Ok(Some((connected, pending, questions, saved))) = memory_stats {
            memory_connected = connected;
            pending_memory_count = pending;
            pending_questions_count = questions;
            saved_memory_count = saved;
        }
    }

    Ok(Dashboard {
        connected,
        provider_label: provider_label(provider).into(),
        mode: mode.clone(),
        mode_label: mode_label(&mode).into(),
        memory_enabled: state.config.memory.enabled,
        memory_connected,
        pending_memory_count,
        pending_questions_count,
        saved_memory_count,
        knowledge_enabled: state.config.knowledge.enabled,
        knowledge_scope_label: KnowledgeRuntime::active_scope_label(&state.session),
        active_conversation_id: state.active_conversation_id.map(|u| u.to_string()),
    })
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Mutex<AppState>>) -> Result<serde_json::Value, String> {
    let state = state.lock().await;
    Ok(serde_json::json!({
        "provider": match state.config.provider.kind {
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Lmstudio => "lmstudio",
        },
        "mode": state.session.mode.as_str(),
        "anthropic_model": state.config.anthropic.model,
        "lmstudio_model": state.config.lmstudio.model,
        "model": match state.config.provider.kind {
            ProviderKind::Anthropic => state.config.anthropic.model.clone(),
            ProviderKind::Lmstudio => state.config.lmstudio.model.clone(),
        },
        "lmstudio_url": state.config.lmstudio.base_url,
        "memory_enabled": state.config.memory.enabled,
        "knowledge_enabled": state.config.knowledge.enabled,
        "conversations_enabled": state.config.conversations.enabled,
        "conversations_encrypt": state.config.conversations.encrypt_content,
        "api_key_required": state.config.provider.kind == ProviderKind::Anthropic,
        "has_api_key": match state.config.provider.kind {
            ProviderKind::Anthropic => !state.config.anthropic.api_key.is_empty(),
            ProviderKind::Lmstudio => true,
        },
    }))
}

#[derive(Deserialize)]
pub struct SaveSettingsRequest {
    pub provider: String,
    pub mode: String,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub lmstudio_url: Option<String>,
    pub memory_enabled: Option<bool>,
    pub knowledge_enabled: Option<bool>,
    pub conversations_enabled: Option<bool>,
    pub conversations_encrypt: Option<bool>,
}

pub fn apply_settings_config(config: &mut AppConfig, payload: &SaveSettingsRequest) {
    config.provider.kind = match payload.provider.as_str() {
        "lmstudio" => ProviderKind::Lmstudio,
        _ => ProviderKind::Anthropic,
    };
    if let Some(key) = &payload.api_key {
        if !key.is_empty() {
            match payload.provider.as_str() {
                "lmstudio" => config.lmstudio.api_key = key.clone(),
                _ => config.anthropic.api_key = key.clone(),
            }
        }
    }
    if let Some(url) = &payload.lmstudio_url {
        if !url.is_empty() {
            config.lmstudio.base_url = url.clone();
        }
    }
    if let Some(model) = &payload.model {
        if !model.is_empty() {
            match payload.provider.as_str() {
                "lmstudio" => config.lmstudio.model = model.clone(),
                _ => config.anthropic.model = model.clone(),
            }
        }
    }
    if let Some(enabled) = payload.memory_enabled {
        config.memory.enabled = enabled;
    }
    if let Some(enabled) = payload.knowledge_enabled {
        config.knowledge.enabled = enabled;
    }
    if let Some(enabled) = payload.conversations_enabled {
        config.conversations.enabled = enabled;
    }
    if let Some(enabled) = payload.conversations_encrypt {
        config.conversations.encrypt_content = enabled;
    }
}

pub fn apply_settings(
    config: &mut AppConfig,
    session: &mut Session,
    payload: &SaveSettingsRequest,
) {
    apply_settings_config(config, payload);
    if let Some(mode) = ModeId::from_str_id(&payload.mode) {
        session.set_mode(mode);
    }
}

#[tauri::command]
pub async fn save_settings(
    payload: SaveSettingsRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    {
        let AppState {
            ref mut config,
            ref mut session,
            ..
        } = &mut *state;
        apply_settings(config, session, &payload);
    }
    if payload.memory_enabled.is_some() {
        state.clear_memory();
    }
    if payload.knowledge_enabled.is_some() {
        state.clear_knowledge();
    }
    if payload.conversations_enabled.is_some() || payload.conversations_encrypt.is_some() {
        state.clear_conversations();
    }
    state.config.save().map_err(|e| e.to_string())?;
    state.reload_agent().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn list_models(
    payload: SaveSettingsRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let test_config = {
        let state = state.lock().await;
        let mut test_config = state.config.clone();
        apply_settings_config(&mut test_config, &payload);
        test_config
    };

    if test_config.provider.kind == ProviderKind::Anthropic
        && test_config.anthropic.api_key.is_empty()
    {
        return Ok(vec![
            serde_json::json!({"id": "claude-sonnet-4-6", "name": "Claude Sonnet 4.6"}),
            serde_json::json!({"id": "claude-opus-4-6", "name": "Claude Opus 4.6"}),
            serde_json::json!({"id": "claude-haiku-4-5-20251001", "name": "Claude Haiku 4.5"}),
        ]);
    }

    let provider = factory::from_config(&test_config).map_err(|e| e.to_string())?;
    let models = provider.list_models().await.map_err(|e| e.to_string())?;
    Ok(models
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "name": m.name,
            })
        })
        .collect())
}

#[tauri::command]
pub async fn test_connection(
    payload: SaveSettingsRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let test_config = {
        let state = state.lock().await;
        let mut test_config = state.config.clone();
        apply_settings_config(&mut test_config, &payload);
        test_config
    };
    factory::health_check(&test_config)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_skills(
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let state = state.lock().await;
    let agent = state.agent.as_ref().ok_or("Not connected")?;
    Ok(agent
        .skills()
        .list()
        .iter()
        .map(|s| {
            serde_json::json!({
                "id": s.id,
                "name": s.name,
                "description": s.description,
            })
        })
        .collect())
}

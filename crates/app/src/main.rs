#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bootstrap;
mod state;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bootstrap::{ensure_user_config, init_bundled_resources, start_background_services};

use desktopmax_conversations::{
    EventBus, ExportFormat, ForkMessageInput, UpdateConversationMetaInput,
};
use desktopmax_core::messages::Role;
use desktopmax_core::provider::factory;
use desktopmax_core::{
    estimate_tokens, AgentEvent, AppConfig, ContextBudget, ContextBudgetSegment, ModeId,
    ProviderKind, Session,
};
use desktopmax_knowledge::{CommandOutcome, KnowledgeRuntime};
use desktopmax_memory::{MemoryCategory, MemoryConsolidator};
use desktopmax_prompts_store::{
    CreatePromptInput, CreateVersionInput, PromptVariable, VersionSource,
};
use serde::{Deserialize, Serialize};
use state::AppState;
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;
use tracing_subscriber::EnvFilter;

#[derive(Serialize, Clone)]
struct ChatEvent {
    kind: String,
    content: String,
    tool_name: Option<String>,
    is_error: Option<bool>,
    citations: Option<Vec<desktopmax_core::session::SessionCitation>>,
}

#[derive(Serialize)]
struct Dashboard {
    connected: bool,
    provider_label: String,
    mode: String,
    mode_label: String,
    memory_enabled: bool,
    memory_connected: bool,
    pending_memory_count: i64,
    pending_questions_count: usize,
    saved_memory_count: i64,
    knowledge_enabled: bool,
    knowledge_scope_label: Option<String>,
    active_conversation_id: Option<String>,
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
async fn get_dashboard(state: State<'_, Mutex<AppState>>) -> Result<Dashboard, String> {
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
async fn get_settings(state: State<'_, Mutex<AppState>>) -> Result<serde_json::Value, String> {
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
struct SaveSettingsRequest {
    provider: String,
    mode: String,
    model: Option<String>,
    api_key: Option<String>,
    lmstudio_url: Option<String>,
    memory_enabled: Option<bool>,
    knowledge_enabled: Option<bool>,
    conversations_enabled: Option<bool>,
    conversations_encrypt: Option<bool>,
}

fn apply_settings_config(config: &mut AppConfig, payload: &SaveSettingsRequest) {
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

fn apply_settings(config: &mut AppConfig, session: &mut Session, payload: &SaveSettingsRequest) {
    apply_settings_config(config, payload);
    if let Some(mode) = ModeId::from_str_id(&payload.mode) {
        session.set_mode(mode);
    }
}

#[tauri::command]
async fn save_settings(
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
async fn list_models(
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
async fn test_connection(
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
async fn conversation_list(
    include_archived: Option<bool>,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled in Settings.")?;
    let items = conv
        .store()
        .list_conversations(include_archived.unwrap_or(false), 100)
        .await
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for c in items {
        let tags = conv.store().list_tags(c.id).await.unwrap_or_default();
        out.push(serde_json::json!({
            "id": c.id,
            "title": c.title,
            "mode": c.mode,
            "pinned": c.pinned,
            "archived": c.archived,
            "tags": tags,
            "created_at": c.created_at.to_rfc3339(),
            "updated_at": c.updated_at.to_rfc3339(),
        }));
    }
    Ok(out)
}

#[tauri::command]
async fn conversation_get(
    id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let loaded = conv_rt
        .store()
        .get_with_active_path(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "conversation": {
            "id": loaded.conversation.id,
            "title": loaded.conversation.title,
            "mode": loaded.conversation.mode,
            "pinned": loaded.conversation.pinned,
            "archived": loaded.conversation.archived,
            "created_at": loaded.conversation.created_at.to_rfc3339(),
            "updated_at": loaded.conversation.updated_at.to_rfc3339(),
        },
        "messages": loaded.messages.iter().map(|m| serde_json::json!({
            "id": m.id,
            "role": match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            },
            "content": m.content,
            "model": m.model,
            "provider": m.provider,
            "created_at": m.created_at.to_rfc3339(),
        })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct CreateConversationRequest {
    title: Option<String>,
    mode: Option<String>,
}

#[tauri::command]
async fn conversation_create(
    payload: CreateConversationRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let mode = payload
        .mode
        .unwrap_or_else(|| state.session.mode.as_str().to_string());
    let record = conv_rt
        .store()
        .create_conversation(&desktopmax_conversations::CreateConversationInput {
            title: payload.title,
            project_id: None,
            mode,
            system_prompt_version_id: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    state.active_conversation_id = Some(record.id);
    state.session.messages.clear();
    state.session.title = record.title.clone();
    Ok(serde_json::json!({
        "id": record.id,
        "title": record.title,
        "mode": record.mode,
    }))
}

#[tauri::command]
async fn conversation_switch(
    id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let loaded = conv_rt
        .store()
        .get_with_active_path(uuid)
        .await
        .map_err(|e| e.to_string())?;
    state.active_conversation_id = Some(uuid);
    state.session.title = loaded.conversation.title.clone();
    if let Some(mode) = desktopmax_core::ModeId::from_str_id(&loaded.conversation.mode) {
        state.session.set_mode(mode);
    }
    state.session.system_prompt_version_id = loaded.conversation.system_prompt_version_id;
    desktopmax_conversations::ConversationRuntime::load_session_messages(
        &mut state.session,
        &loaded.messages,
    );
    state
        .resolve_custom_system_prompt()
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "conversation": {
            "id": loaded.conversation.id,
            "title": loaded.conversation.title,
            "mode": loaded.conversation.mode,
            "system_prompt_version_id": loaded.conversation.system_prompt_version_id,
        },
        "messages": loaded.messages.iter().map(|m| serde_json::json!({
            "id": m.id,
            "role": match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            },
            "content": m.searchable_text(),
            "created_at": m.created_at.to_rfc3339(),
        })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct AppendMessageRequest {
    conversation_id: String,
    role: String,
    content: String,
    model: Option<String>,
    provider: Option<String>,
}

#[tauri::command]
async fn conversation_append_message(
    payload: AppendMessageRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let conversation_id =
        uuid::Uuid::parse_str(&payload.conversation_id).map_err(|e| e.to_string())?;
    let role = match payload.role.as_str() {
        "assistant" => Role::Assistant,
        "system" => Role::System,
        _ => Role::User,
    };
    let record = conv_rt
        .store()
        .append_message(&desktopmax_conversations::AppendMessageInput {
            conversation_id,
            role,
            content: vec![desktopmax_core::messages::ContentBlock::Text {
                text: payload.content,
            }],
            parent_id: None,
            model: payload.model,
            provider: payload.provider,
            prompt_version_id: None,
            token_in: None,
            token_out: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "id": record.id,
        "conversation_id": record.conversation_id,
    }))
}

#[tauri::command]
async fn conversation_search(
    query: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let hits = conv_rt
        .store()
        .search(&query, 50)
        .await
        .map_err(|e| e.to_string())?;
    Ok(hits
        .into_iter()
        .map(|h| {
            serde_json::json!({
                "message_id": h.message_id,
                "conversation_id": h.conversation_id,
                "role": match h.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "system",
                },
                "snippet": h.snippet,
                "rank": h.rank,
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct UpdateMetaRequest {
    id: String,
    title: Option<String>,
    pinned: Option<bool>,
    archived: Option<bool>,
}

#[tauri::command]
async fn conversation_update_meta(
    payload: UpdateMetaRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&payload.id).map_err(|e| e.to_string())?;
    let record = conv_rt
        .store()
        .update_conversation_meta(
            uuid,
            &UpdateConversationMetaInput {
                title: payload.title,
                pinned: payload.pinned,
                archived: payload.archived,
                retention_policy: None,
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "id": record.id,
        "title": record.title,
        "pinned": record.pinned,
        "archived": record.archived,
    }))
}

#[tauri::command]
async fn conversation_set_active_branch(
    message_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let msg_uuid = uuid::Uuid::parse_str(&message_id).map_err(|e| e.to_string())?;
    let msg = conv_rt
        .store()
        .get_message(msg_uuid)
        .await
        .map_err(|e| e.to_string())?;
    conv_rt
        .store()
        .set_active_branch(msg_uuid)
        .await
        .map_err(|e| e.to_string())?;
    let loaded = conv_rt
        .store()
        .get_with_active_path(msg.conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    if state.active_conversation_id == Some(msg.conversation_id) {
        desktopmax_conversations::ConversationRuntime::load_session_messages(
            &mut state.session,
            &loaded.messages,
        );
    }
    Ok(serde_json::json!({
        "conversation_id": msg.conversation_id,
        "messages": loaded.messages.iter().map(|m| serde_json::json!({
            "id": m.id,
            "role": match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            },
            "content": m.content,
            "created_at": m.created_at.to_rfc3339(),
        })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
struct ForkRequest {
    source_message_id: String,
    role: String,
    content: String,
    model: Option<String>,
    provider: Option<String>,
}

#[tauri::command]
async fn conversation_fork(
    payload: ForkRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let source_id = uuid::Uuid::parse_str(&payload.source_message_id).map_err(|e| e.to_string())?;
    let role = match payload.role.as_str() {
        "assistant" => Role::Assistant,
        "system" => Role::System,
        _ => Role::User,
    };
    let record = conv_rt
        .store()
        .fork_message(&ForkMessageInput {
            source_message_id: source_id,
            role,
            content: vec![desktopmax_core::messages::ContentBlock::Text {
                text: payload.content,
            }],
            model: payload.model,
            provider: payload.provider,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "id": record.id,
        "conversation_id": record.conversation_id,
    }))
}

#[tauri::command]
async fn conversation_export(
    id: String,
    format: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let fmt = ExportFormat::from_str_id(&format).ok_or("Unknown export format")?;
    conv_rt
        .store()
        .export(uuid, fmt)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn conversation_add_tag(
    conversation_id: String,
    tag: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&conversation_id).map_err(|e| e.to_string())?;
    conv_rt
        .store()
        .add_tag(uuid, &tag)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn conversation_remove_tag(
    conversation_id: String,
    tag: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&conversation_id).map_err(|e| e.to_string())?;
    conv_rt
        .store()
        .remove_tag(uuid, &tag)
        .await
        .map_err(|e| e.to_string())
}

fn stub_embed(text: &str, dims: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; dims];
    for (i, ch) in text.chars().enumerate() {
        v[i % dims] += (ch as u32 % 256) as f32 / 256.0;
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

#[tauri::command]
async fn conversation_semantic_search(
    query: String,
    limit: Option<i64>,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let dims = state.config.memory.embedding_dimensions.max(384);
    let embedding = stub_embed(&query, dims);
    let hits = conv_rt
        .store()
        .semantic_search(&embedding, limit.unwrap_or(50))
        .await
        .map_err(|e| e.to_string())?;
    Ok(hits
        .into_iter()
        .map(|h| {
            serde_json::json!({
                "message_id": h.message_id,
                "conversation_id": h.conversation_id,
                "role": match h.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "system",
                },
                "snippet": h.snippet,
                "score": h.score,
            })
        })
        .collect())
}

#[tauri::command]
async fn conversation_branches(
    conversation_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&conversation_id).map_err(|e| e.to_string())?;
    let forks = conv_rt
        .store()
        .list_fork_points(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(forks
        .into_iter()
        .map(|f| {
            serde_json::json!({
                "active_message_id": f.active_message_id,
                "role": match f.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::System => "system",
                },
                "preview": f.preview,
                "siblings": f.siblings.iter().map(|s| serde_json::json!({
                    "message_id": s.message_id,
                    "role": match s.role {
                        Role::User => "user",
                        Role::Assistant => "assistant",
                        Role::System => "system",
                    },
                    "preview": s.preview,
                    "is_active": s.is_active,
                })).collect::<Vec<_>>(),
            })
        })
        .collect())
}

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
async fn prompt_list(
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
async fn prompt_get(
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
async fn prompt_get_version(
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
struct CreatePromptRequest {
    slug: String,
    title: String,
    body: String,
    namespace: Option<String>,
    folder_path: Option<String>,
    kind: Option<String>,
    tags: Option<Vec<String>>,
    variables: Option<Vec<PromptVariable>>,
    note: Option<String>,
}

#[tauri::command]
async fn prompt_create(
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
async fn prompt_fork(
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
struct CreateVersionRequest {
    prompt_id: String,
    body: String,
    variables: Option<Vec<PromptVariable>>,
    parent_version_id: Option<String>,
    note: Option<String>,
}

#[tauri::command]
async fn prompt_version_create(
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
async fn prompt_version_list(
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
async fn prompt_set_current_version(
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
async fn prompt_search(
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
async fn prompt_diff(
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

#[derive(Deserialize)]
struct SetSystemPromptRequest {
    conversation_id: String,
    version_id: Option<String>,
    variable_values: Option<std::collections::HashMap<String, String>>,
}

#[tauri::command]
async fn conversation_set_system_prompt(
    payload: SetSystemPromptRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let conv_id = uuid::Uuid::parse_str(&payload.conversation_id).map_err(|e| e.to_string())?;
    let version_id = payload
        .version_id
        .as_ref()
        .map(|s| uuid::Uuid::parse_str(s))
        .transpose()
        .map_err(|e| e.to_string())?;

    conv_rt
        .store()
        .set_system_prompt_version(conv_id, version_id)
        .await
        .map_err(|e| e.to_string())?;

    if let Some(vid) = version_id {
        if let Some(rt) = state.prompts_store().await.map_err(|e| e.to_string())? {
            rt.store()
                .record_conversation_use(conv_id, vid)
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    if state.active_conversation_id == Some(conv_id) {
        state.session.system_prompt_version_id = version_id;
        if let Some(values) = payload.variable_values {
            if let (Some(vid), Some(rt)) = (
                version_id,
                state.prompts_store().await.map_err(|e| e.to_string())?,
            ) {
                let body = rt
                    .store()
                    .resolve_version_body(vid, &values)
                    .await
                    .map_err(|e| e.to_string())?;
                state.session.custom_system_prompt = Some(body);
            }
        } else {
            state
                .resolve_custom_system_prompt()
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    Ok(serde_json::json!({
        "conversation_id": conv_id,
        "system_prompt_version_id": version_id,
    }))
}

#[tauri::command]
async fn get_context_budget(state: State<'_, Mutex<AppState>>) -> Result<ContextBudget, String> {
    use desktopmax_core::session::{build_prompt_context, build_system_prompt};

    let mut state = state.lock().await;
    let _ = state.resolve_custom_system_prompt().await;
    let model_limit: u32 = 200_000;
    let mut segments = Vec::new();

    if let Some(agent) = &state.agent {
        let compact = agent.provider_handle().compact_prompts();
        let ctx = build_prompt_context(
            &state.session,
            agent.provider_handle().model(),
            agent.provider_handle().model(),
            agent.skills(),
            compact,
        );
        let system =
            build_system_prompt(agent.prompts(), &state.session, &ctx, compact).unwrap_or_default();
        segments.push(ContextBudgetSegment {
            label: "System prompt".into(),
            tokens: estimate_tokens(&system),
        });
    }

    if let Some(mem) = &state.session.memory_context {
        segments.push(ContextBudgetSegment {
            label: "Memory".into(),
            tokens: estimate_tokens(mem),
        });
    }
    if let Some(know) = &state.session.knowledge_context {
        segments.push(ContextBudgetSegment {
            label: "Knowledge".into(),
            tokens: estimate_tokens(know),
        });
    }

    let history_text: String = state
        .session
        .messages
        .iter()
        .map(|m| m.text())
        .collect::<Vec<_>>()
        .join("\n");
    segments.push(ContextBudgetSegment {
        label: "History".into(),
        tokens: estimate_tokens(&history_text),
    });

    Ok(ContextBudget::from_segments(segments, model_limit))
}

#[tauri::command]
async fn stop_generation(state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let state = state.lock().await;
    state
        .generation_cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
async fn send_message(
    message: String,
    on_event: Channel<ChatEvent>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let (
        agent,
        memory_enabled,
        knowledge_enabled,
        conversations_enabled,
        provider_kind,
        model_name,
        cancel_flag,
    ) = {
        let state = state.lock().await;
        state
            .generation_cancel
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let cancel_flag = state.generation_cancel.clone();
        let agent = state
            .agent
            .clone()
            .ok_or_else(|| "Please connect your AI provider in Settings first.".to_string())?;
        let provider_kind = state.config.provider.kind;
        let model_name = match provider_kind {
            ProviderKind::Anthropic => state.config.anthropic.model.clone(),
            ProviderKind::Lmstudio => state.config.lmstudio.model.clone(),
        };
        (
            agent,
            state.config.memory.enabled,
            state.config.knowledge.enabled,
            state.config.conversations.enabled,
            provider_kind,
            model_name,
            cancel_flag,
        )
    };

    {
        let mut state = state.lock().await;
        if knowledge_enabled {
            if let Some(knowledge) = state.knowledge().await.map_err(|e| e.to_string())? {
                let mut k = knowledge.lock().await;
                match k.handle_slash_command(&mut state.session, &message).await {
                    Ok(CommandOutcome::Handled(msg)) => {
                        on_event
                            .send(ChatEvent {
                                kind: "handled".into(),
                                content: msg,
                                tool_name: None,
                                is_error: None,
                                citations: None,
                            })
                            .map_err(|e| e.to_string())?;
                        return Ok(());
                    }
                    Ok(CommandOutcome::Continue) => {}
                    Err(e) => return Err(e.to_string()),
                }
                k.prepare_turn(&mut state.session, &message)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        if memory_enabled {
            state
                .ensure_memory_session()
                .await
                .map_err(|e| e.to_string())?;
            if let Some(mem) = state.memory().await.map_err(|e| e.to_string())? {
                mem.prepare_turn(&mut state.session, &message)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        state
            .resolve_custom_system_prompt()
            .await
            .map_err(|e| e.to_string())?;
        if conversations_enabled {
            if let Some(conv_rt) = state.conversations().await.map_err(|e| e.to_string())? {
                let title = state.session.title.clone();
                let mode = state.session.mode.as_str().to_string();
                conv_rt
                    .ensure_conversation(&mut state.active_conversation_id, title, &mode)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    let channel = on_event.clone();
    let app = app.clone();
    let provider_label =
        desktopmax_conversations::ConversationRuntime::provider_label(provider_kind).to_string();

    tauri::async_runtime::spawn(async move {
        let state_handle = app.state::<Mutex<AppState>>();
        let (before_count, conversation_id, turn_id) = {
            let mut state = state_handle.lock().await;
            let mut conversation_id = None;
            let mut turn_id = None;
            if conversations_enabled {
                if let Ok(Some(conv_rt)) = state.conversations().await {
                    let title = state.session.title.clone();
                    let mode = state.session.mode.as_str().to_string();
                    if let Ok(cid) = conv_rt
                        .ensure_conversation(&mut state.active_conversation_id, title, &mode)
                        .await
                    {
                        turn_id = Some(conv_rt.begin_turn(cid));
                        conversation_id = Some(cid);
                    }
                }
            }
            (state.session.messages.len(), conversation_id, turn_id)
        };

        let result = async {
            let mut state = state_handle.lock().await;
            agent
                .stream_send(
                    &mut state.session,
                    &message,
                    |event| {
                        let _ = send_chat(&channel, event);
                    },
                    Some(&cancel_flag),
                )
                .await
        }
        .await;

        if let Err(err) = result {
            let _ = send_chat(&channel, AgentEvent::Error(err.to_string()));
        }
        let citations = {
            let state = state_handle.lock().await;
            if state.config.knowledge.show_citations_in_ui
                && !state.session.knowledge_citations.is_empty()
            {
                Some(state.session.knowledge_citations.clone())
            } else {
                None
            }
        };
        let final_text = {
            let state = state_handle.lock().await;
            state
                .session
                .messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Assistant)
                .map(|m| m.text())
                .unwrap_or_default()
        };
        let _ = channel.send(ChatEvent {
            kind: "done".into(),
            content: final_text,
            tool_name: None,
            is_error: None,
            citations,
        });

        // Persist messages & queue memories (non-blocking for user)
        let mut state = state_handle.lock().await;
        if conversations_enabled {
            if let (Some(cid), Some(conv_rt)) =
                (conversation_id, state.conversations().await.ok().flatten())
            {
                for msg in &state.session.messages[before_count..] {
                    let model = if msg.role == Role::Assistant {
                        Some(model_name.as_str())
                    } else {
                        None
                    };
                    match conv_rt
                        .persist_message(cid, msg, model, Some(provider_label.as_str()), None, None)
                        .await
                    {
                        Ok(message_id) => {
                            let text = msg.text();
                            if !text.is_empty() {
                                let dims = state.config.memory.embedding_dimensions.max(384);
                                let embedding = stub_embed(&text, dims);
                                let _ = conv_rt.store().embed_message(message_id, &embedding).await;
                            }
                        }
                        Err(e) => {
                            tracing::warn!("failed to persist conversation message: {e}");
                        }
                    }
                }
                if let Some(tid) = turn_id {
                    conv_rt.complete_turn(cid, tid);
                }
            }
        }
        if let Ok(Some(mem)) = state.memory().await {
            let mut last_assistant_id = None;
            for msg in &state.session.messages[before_count..] {
                if let Ok(Some(id)) = mem.persist_message(&state.session, msg).await {
                    if msg.role == Role::Assistant {
                        last_assistant_id = Some(id);
                    }
                }
            }
            if let Some(msg_id) = last_assistant_id {
                if let Some(conv_id) = state.session.db_conversation_id {
                    let provider = agent.provider_handle();
                    mem.spawn_extraction(provider, conv_id, Some(msg_id));
                }
            }
        }
        let _ = app.emit("memory-queue-updated", ());

        // Extraction runs in background; notify again when it likely finishes.
        let app_delayed = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let _ = app_delayed.emit("memory-queue-updated", ());
        });
    });

    Ok(())
}

fn send_chat(channel: &Channel<ChatEvent>, event: AgentEvent) -> Result<(), String> {
    let payload = match event {
        AgentEvent::TextDelta(delta) => ChatEvent {
            kind: "text_delta".into(),
            content: delta,
            tool_name: None,
            is_error: None,
            citations: None,
        },
        AgentEvent::ToolUse { name, input, .. } => ChatEvent {
            kind: "tool_use".into(),
            content: input,
            tool_name: Some(name),
            is_error: None,
            citations: None,
        },
        AgentEvent::ToolResult {
            name,
            content,
            is_error,
        } => ChatEvent {
            kind: "tool_result".into(),
            content,
            tool_name: Some(name),
            is_error: Some(is_error),
            citations: None,
        },
        AgentEvent::TurnComplete { message } => ChatEvent {
            kind: "turn_complete".into(),
            content: message.text(),
            tool_name: None,
            is_error: None,
            citations: None,
        },
        AgentEvent::Error(err) => ChatEvent {
            kind: "error".into(),
            content: err,
            tool_name: None,
            is_error: Some(true),
            citations: None,
        },
    };
    channel.send(payload).map_err(|e| e.to_string())
}

#[tauri::command]
async fn memory_list_pending(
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
async fn memory_list_saved(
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
async fn memory_approve(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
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
async fn memory_dismiss(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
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
async fn memory_update(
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
struct AddMemoryRequest {
    category: String,
    text: String,
}

#[tauri::command]
async fn memory_add(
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
async fn memory_delete(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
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
async fn memory_list_questions(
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
async fn memory_resolve(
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

#[tauri::command]
async fn knowledge_list_sources(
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
async fn knowledge_list_scopes(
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
struct SetScopeRequest {
    source_id: String,
    scope_id: String,
    scope_name: Option<String>,
}

#[tauri::command]
async fn knowledge_set_scope(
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
async fn knowledge_set_source_enabled(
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

#[tauri::command]
async fn list_skills(state: State<'_, Mutex<AppState>>) -> Result<Vec<serde_json::Value>, String> {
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

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    ensure_user_config();
    desktopmax_core::paths::init_resource_env();
    let config = AppConfig::load().unwrap_or_default();
    let workdir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mode = ModeId::from_str_id(&config.app.default_mode).unwrap_or(ModeId::Chat);
    let session = Session::new(mode, workdir);
    let boot_config = config.clone();
    let event_bus = Arc::new(EventBus::default());
    let app_state = AppState::new(config, session, event_bus);

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .setup(move |app| {
            init_bundled_resources(app.handle());
            let cfg = boot_config.clone();
            tauri::async_runtime::spawn(async move {
                start_background_services(&cfg).await;
            });
            Ok(())
        })
        .manage(Mutex::new(app_state))
        .invoke_handler(tauri::generate_handler![
            get_dashboard,
            get_settings,
            save_settings,
            list_models,
            test_connection,
            send_message,
            list_skills,
            conversation_list,
            conversation_get,
            conversation_create,
            conversation_switch,
            conversation_append_message,
            conversation_search,
            conversation_update_meta,
            conversation_set_active_branch,
            conversation_fork,
            conversation_export,
            conversation_add_tag,
            conversation_remove_tag,
            conversation_semantic_search,
            conversation_branches,
            conversation_set_system_prompt,
            prompt_list,
            prompt_get,
            prompt_get_version,
            prompt_create,
            prompt_fork,
            prompt_version_create,
            prompt_version_list,
            prompt_set_current_version,
            prompt_search,
            prompt_diff,
            get_context_budget,
            stop_generation,
            memory_list_pending,
            memory_list_saved,
            memory_approve,
            memory_dismiss,
            memory_update,
            memory_add,
            memory_delete,
            memory_list_questions,
            memory_resolve,
            knowledge_list_sources,
            knowledge_list_scopes,
            knowledge_set_scope,
            knowledge_set_source_enabled,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DesktopMax");
}

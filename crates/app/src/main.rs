#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bootstrap;
mod state;

use std::path::PathBuf;
use std::time::Duration;

use bootstrap::{ensure_user_config, init_bundled_resources, start_background_services};

use desktopmax_core::messages::Role;
use desktopmax_core::provider::factory;
use desktopmax_core::{AgentEvent, AppConfig, ModeId, ProviderKind, Session};
use desktopmax_knowledge::{CommandOutcome, KnowledgeRuntime};
use desktopmax_memory::{MemoryCategory, MemoryConsolidator};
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
                Some((
                    true,
                    pending_memory_count,
                    pending_questions_count,
                    stats.2,
                ))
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
async fn send_message(
    message: String,
    on_event: Channel<ChatEvent>,
    app: AppHandle,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let (agent, memory_enabled, knowledge_enabled) = {
        let state = state.lock().await;
        let agent = state
            .agent
            .clone()
            .ok_or_else(|| "Please connect your AI provider in Settings first.".to_string())?;
        (
            agent,
            state.config.memory.enabled,
            state.config.knowledge.enabled,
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
            state.ensure_memory_session().await.map_err(|e| e.to_string())?;
            if let Some(mem) = state.memory().await.map_err(|e| e.to_string())? {
                mem.prepare_turn(&mut state.session, &message)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    let channel = on_event.clone();
    let app = app.clone();

    tauri::async_runtime::spawn(async move {
        let state_handle = app.state::<Mutex<AppState>>();
        let before_count = {
            let state = state_handle.lock().await;
            state.session.messages.len()
        };

        let result = async {
            let mut state = state_handle.lock().await;
            agent
                .stream_send(&mut state.session, &message, |event| {
                    let _ = send_chat(&channel, event);
                })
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
async fn memory_list_pending(state: State<'_, Mutex<AppState>>) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let mem = state.memory().await.map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled. Turn it on in Settings.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let items = mem.store().list_pending(user_id).await.map_err(|e| e.to_string())?;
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
async fn memory_list_saved(state: State<'_, Mutex<AppState>>) -> Result<Vec<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let mem = state.memory().await.map_err(|e| e.to_string())?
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
    let mem = state.memory().await.map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store().approve_pending(user_id, uuid).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn memory_dismiss(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state.memory().await.map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let uuid = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    mem.store().reject_pending(user_id, uuid).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn memory_update(
    id: String,
    text: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state.memory().await.map_err(|e| e.to_string())?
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
    let mem = state.memory().await.map_err(|e| e.to_string())?
        .ok_or("Memory is not enabled.")?;
    let user_id = mem.store().ensure_user().await.map_err(|e| e.to_string())?;
    let cat = MemoryCategory::from_str(&payload.category)
        .unwrap_or(MemoryCategory::Profile);
    mem.store()
        .add_manual_fact(user_id, cat, &payload.text, None)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn memory_delete(id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let mut state = state.lock().await;
    let mem = state.memory().await.map_err(|e| e.to_string())?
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
    let mem = state.memory().await.map_err(|e| e.to_string())?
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
    let mem = state.memory().await.map_err(|e| e.to_string())?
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
    let sources = k.list_sources(&state.session).await.map_err(|e| e.to_string())?;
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
    let app_state = AppState::new(config.clone(), session);
    let boot_config = config;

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

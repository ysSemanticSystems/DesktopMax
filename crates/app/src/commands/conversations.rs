use crate::state::AppState;
use desktopmax_conversations::events::ConversationEvent;
use desktopmax_conversations::{ExportFormat, ForkMessageInput, UpdateConversationMetaInput};
use desktopmax_core::messages::Role;
use desktopmax_core::{estimate_tokens, ContextBudget, ContextBudgetSegment};
use serde::Deserialize;
use tauri::State;
use tokio::sync::Mutex;

#[tauri::command]
pub async fn conversation_list(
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
pub async fn conversation_get(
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
pub struct CreateConversationRequest {
    pub title: Option<String>,
    pub mode: Option<String>,
}

#[tauri::command]
pub async fn conversation_create(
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
pub async fn conversation_switch(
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
pub struct AppendMessageRequest {
    pub conversation_id: String,
    pub role: String,
    pub content: String,
    pub model: Option<String>,
    pub provider: Option<String>,
}

#[tauri::command]
pub async fn conversation_append_message(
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
pub async fn conversation_search(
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
pub struct UpdateMetaRequest {
    pub id: String,
    pub title: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
}

#[tauri::command]
pub async fn conversation_update_meta(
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
pub async fn conversation_set_active_branch(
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

    if let Some((conv_id, parent_id, chosen, rejected)) = conv_rt
        .store()
        .preference_on_branch_switch(msg_uuid)
        .await
        .map_err(|e| e.to_string())?
    {
        conv_rt
            .store()
            .record_preference_candidate(conv_id, parent_id, chosen, &rejected)
            .await
            .map_err(|e| e.to_string())?;
        let pair_ids = conv_rt
            .store()
            .materialize_preference_pairs(conv_id, parent_id, chosen, &rejected, "side_by_side")
            .await
            .map_err(|e| e.to_string())?;
        for pair_id in pair_ids {
            conv_rt
                .events()
                .emit(ConversationEvent::PreferencePairCreated {
                    pair_id,
                    conversation_id: conv_id,
                    source: "side_by_side".into(),
                });
        }
        conv_rt
            .events()
            .emit(ConversationEvent::PreferenceCandidateRecorded {
                conversation_id: conv_id,
                parent_id,
                chosen_message_id: chosen,
                rejected_message_ids: rejected,
                timestamp: desktopmax_conversations::chrono::Utc::now(),
            });
    }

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
pub struct ForkRequest {
    pub source_message_id: String,
    pub role: String,
    pub content: String,
    pub model: Option<String>,
    pub provider: Option<String>,
}

#[tauri::command]
pub async fn conversation_fork(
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
pub async fn conversation_export(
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
pub async fn conversation_add_tag(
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
pub async fn conversation_remove_tag(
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

pub(crate) fn stub_embed(text: &str, dims: usize) -> Vec<f32> {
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
pub async fn conversation_semantic_search(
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
pub async fn conversation_branches(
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

#[derive(Deserialize)]
pub struct SetSystemPromptRequest {
    pub conversation_id: String,
    pub version_id: Option<String>,
    pub variable_values: Option<std::collections::HashMap<String, String>>,
}

#[tauri::command]
pub async fn conversation_set_system_prompt(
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
pub async fn get_context_budget(
    state: State<'_, Mutex<AppState>>,
) -> Result<ContextBudget, String> {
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
            is_estimate: true,
        });
    }

    if let Some(mem) = &state.session.memory_context {
        segments.push(ContextBudgetSegment {
            label: "Memory".into(),
            tokens: estimate_tokens(mem),
            is_estimate: true,
        });
    }
    if let Some(know) = &state.session.knowledge_context {
        segments.push(ContextBudgetSegment {
            label: "Knowledge".into(),
            tokens: estimate_tokens(know),
            is_estimate: true,
        });
    }

    let (history_tokens, history_is_estimate) = history_budget_tokens(&state.session.messages);
    segments.push(ContextBudgetSegment {
        label: "History".into(),
        tokens: history_tokens,
        is_estimate: history_is_estimate,
    });

    Ok(ContextBudget::from_segments(segments, model_limit))
}

fn history_budget_tokens(messages: &[desktopmax_core::messages::Message]) -> (u32, bool) {
    use desktopmax_core::messages::Role;

    if messages.is_empty() {
        return (0, true);
    }
    let mut total = 0u32;
    let mut all_measured = true;
    for msg in messages {
        match (msg.token_in, msg.token_out) {
            (Some(ti), Some(to)) => {
                total = total.saturating_add(ti).saturating_add(to);
            }
            (_, Some(to)) if msg.role == Role::Assistant => {
                total = total.saturating_add(to);
            }
            (Some(ti), None) if msg.role == Role::Assistant => {
                total = total.saturating_add(ti);
            }
            _ => {
                all_measured = false;
                total = total.saturating_add(estimate_tokens(&msg.text()));
            }
        }
    }
    (total, !all_measured)
}

#[tauri::command]
pub async fn conversation_message_siblings(
    message_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = uuid::Uuid::parse_str(&message_id).map_err(|e| e.to_string())?;
    let siblings = conv_rt
        .store()
        .list_siblings(uuid)
        .await
        .map_err(|e| e.to_string())?;
    let active_idx = siblings.iter().position(|s| s.id == uuid).unwrap_or(0);
    Ok(serde_json::json!({
        "active_index": active_idx,
        "total": siblings.len(),
        "siblings": siblings.iter().enumerate().map(|(i, s)| serde_json::json!({
            "index": i,
            "message_id": s.id,
            "role": match s.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            },
            "preview": s.searchable_text().chars().take(120).collect::<String>(),
            "is_active": i == active_idx,
        })).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
pub struct RegenerateRequest {
    pub message_id: String,
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// Fork a new assistant sibling for regeneration and switch the active branch to it.
#[tauri::command]
pub async fn conversation_regenerate(
    payload: RegenerateRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let source_id = uuid::Uuid::parse_str(&payload.message_id).map_err(|e| e.to_string())?;
    let source = conv_rt
        .store()
        .get_message(source_id)
        .await
        .map_err(|e| e.to_string())?;
    if source.role != Role::Assistant {
        return Err("Regenerate applies to assistant messages only.".into());
    }
    let record = conv_rt
        .store()
        .fork_message(&ForkMessageInput {
            source_message_id: source_id,
            role: Role::Assistant,
            content: vec![desktopmax_core::messages::ContentBlock::Text {
                text: String::new(),
            }],
            model: payload.model,
            provider: payload.provider,
        })
        .await
        .map_err(|e| e.to_string())?;
    conv_rt
        .store()
        .set_active_branch(record.id)
        .await
        .map_err(|e| e.to_string())?;
    let loaded = conv_rt
        .store()
        .get_with_active_path(source.conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    if state.active_conversation_id == Some(source.conversation_id) {
        desktopmax_conversations::ConversationRuntime::load_session_messages(
            &mut state.session,
            &loaded.messages,
        );
        state
            .resolve_custom_system_prompt()
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(serde_json::json!({
        "new_message_id": record.id,
        "conversation_id": source.conversation_id,
        "messages": loaded.messages.iter().map(message_json).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
pub struct EditTurnRequest {
    pub message_id: String,
    pub new_content: String,
}

/// Edit a past user turn by forking a sibling with new content and switching branch.
#[tauri::command]
pub async fn conversation_edit_turn(
    payload: EditTurnRequest,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let source_id = uuid::Uuid::parse_str(&payload.message_id).map_err(|e| e.to_string())?;
    let source = conv_rt
        .store()
        .get_message(source_id)
        .await
        .map_err(|e| e.to_string())?;
    if source.role != Role::User {
        return Err("Edit turn applies to user messages only.".into());
    }
    let record = conv_rt
        .store()
        .fork_message(&ForkMessageInput {
            source_message_id: source_id,
            role: Role::User,
            content: vec![desktopmax_core::messages::ContentBlock::Text {
                text: payload.new_content,
            }],
            model: None,
            provider: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    conv_rt
        .store()
        .set_active_branch(record.id)
        .await
        .map_err(|e| e.to_string())?;
    let loaded = conv_rt
        .store()
        .get_with_active_path(source.conversation_id)
        .await
        .map_err(|e| e.to_string())?;
    if state.active_conversation_id == Some(source.conversation_id) {
        desktopmax_conversations::ConversationRuntime::load_session_messages(
            &mut state.session,
            &loaded.messages,
        );
        state
            .resolve_custom_system_prompt()
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(serde_json::json!({
        "new_message_id": record.id,
        "conversation_id": source.conversation_id,
        "messages": loaded.messages.iter().map(message_json).collect::<Vec<_>>(),
    }))
}

fn message_json(m: &desktopmax_conversations::MessageRecord) -> serde_json::Value {
    serde_json::json!({
        "id": m.id,
        "role": match m.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
        },
        "content": m.searchable_text(),
        "created_at": m.created_at.to_rfc3339(),
    })
}

use crate::commands::conversations::stub_embed;
use crate::state::AppState;
use desktopmax_core::messages::Role;
use desktopmax_core::{AgentEvent, ProviderKind};
use desktopmax_knowledge::CommandOutcome;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

#[derive(Serialize, Clone)]
pub struct ChatEvent {
    pub kind: String,
    pub content: String,
    pub tool_name: Option<String>,
    pub is_error: Option<bool>,
    pub citations: Option<Vec<desktopmax_core::session::SessionCitation>>,
    /// Set on `done` after messages are persisted so the UI can attach controls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
}

impl ChatEvent {
    fn new(kind: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            content: content.into(),
            tool_name: None,
            is_error: None,
            citations: None,
            conversation_id: None,
        }
    }
}

#[tauri::command]
pub async fn stop_generation(state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let state = state.lock().await;
    state
        .generation_cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn send_message(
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
                            .send(ChatEvent::new("handled", msg))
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
        // Persist messages before `done` so the UI can reload with stable message IDs.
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
                        .persist_message(
                            cid,
                            msg,
                            model,
                            Some(provider_label.as_str()),
                            msg.token_in.map(i64::from),
                            msg.token_out.map(i64::from),
                        )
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
        let active_conversation_id = state.active_conversation_id.map(|u| u.to_string());
        drop(state);

        let _ = channel.send(ChatEvent {
            kind: "done".into(),
            content: final_text,
            tool_name: None,
            is_error: None,
            citations,
            conversation_id: active_conversation_id,
        });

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

pub fn send_chat(channel: &Channel<ChatEvent>, event: AgentEvent) -> Result<(), String> {
    let payload = match event {
        AgentEvent::TextDelta(delta) => ChatEvent::new("text_delta", delta),
        AgentEvent::ToolUse { name, input, .. } => {
            let mut ev = ChatEvent::new("tool_use", input);
            ev.tool_name = Some(name);
            ev
        }
        AgentEvent::ToolResult {
            name,
            content,
            is_error,
        } => {
            let mut ev = ChatEvent::new("tool_result", content);
            ev.tool_name = Some(name);
            ev.is_error = Some(is_error);
            ev
        }
        AgentEvent::TurnComplete { message } => ChatEvent::new("turn_complete", message.text()),
        AgentEvent::Error(err) => {
            let mut ev = ChatEvent::new("error", err);
            ev.is_error = Some(true);
            ev
        }
    };
    channel.send(payload).map_err(|e| e.to_string())
}

use desktopmax_conversations::{
    ConversationEvent, ConversationRuntime, FeedbackExportFormat, FeedbackLabels,
    FeedbackTargetKind, RecordFeedbackInput,
};
use serde::Deserialize;
use tauri::State;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::state::AppState;

#[derive(Deserialize)]
pub struct FeedbackSubmitPayload {
    pub target_kind: String,
    pub conversation_id: String,
    pub message_id: Option<String>,
    pub rating: Option<i32>,
    pub labels: Option<FeedbackLabels>,
    pub comment: Option<String>,
}

#[tauri::command]
pub async fn feedback_submit(
    payload: FeedbackSubmitPayload,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;

    let target_kind = FeedbackTargetKind::from_str_id(&payload.target_kind)
        .ok_or_else(|| format!("unknown target_kind: {}", payload.target_kind))?;
    let conversation_id = Uuid::parse_str(&payload.conversation_id).map_err(|e| e.to_string())?;
    let message_id = payload
        .message_id
        .as_ref()
        .map(|s| Uuid::parse_str(s))
        .transpose()
        .map_err(|e| e.to_string())?;

    let (model, provider, prompt_version_id) = if target_kind == FeedbackTargetKind::Message {
        if let Some(mid) = message_id {
            let msg = conv_rt
                .store()
                .get_message(mid)
                .await
                .map_err(|e| e.to_string())?;
            (
                msg.model,
                msg.provider,
                msg.prompt_version_id
                    .or(state.session.system_prompt_version_id),
            )
        } else {
            (None, None, state.session.system_prompt_version_id)
        }
    } else {
        let model = state
            .agent
            .as_ref()
            .map(|a| a.provider_handle().model().to_string());
        let provider = state
            .agent
            .as_ref()
            .map(|_| ConversationRuntime::provider_label(state.config.provider.kind).to_string());
        (model, provider, state.session.system_prompt_version_id)
    };

    let record = conv_rt
        .store()
        .record_feedback(&RecordFeedbackInput {
            target_kind,
            message_id,
            conversation_id,
            rating: payload.rating,
            labels: payload.labels.unwrap_or_default(),
            comment: payload.comment,
            model,
            provider,
            prompt_version_id,
        })
        .await
        .map_err(|e| e.to_string())?;

    conv_rt.events().emit(ConversationEvent::FeedbackRecorded {
        feedback_id: record.id,
        conversation_id: record.conversation_id,
        message_id: record.message_id,
        rating: record.rating,
    });

    Ok(serde_json::json!({
        "id": record.id,
        "rating": record.rating,
        "labels": record.labels,
        "comment": record.comment,
    }))
}

#[tauri::command]
pub async fn feedback_get_message(
    message_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Option<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = Uuid::parse_str(&message_id).map_err(|e| e.to_string())?;
    let fb = conv_rt
        .store()
        .get_feedback_for_message(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(fb.map(|r| {
        serde_json::json!({
            "id": r.id,
            "rating": r.rating,
            "labels": r.labels,
            "comment": r.comment,
        })
    }))
}

#[tauri::command]
pub async fn feedback_get_conversation(
    conversation_id: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<Option<serde_json::Value>, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let uuid = Uuid::parse_str(&conversation_id).map_err(|e| e.to_string())?;
    let fb = conv_rt
        .store()
        .get_feedback_for_conversation(uuid)
        .await
        .map_err(|e| e.to_string())?;
    Ok(fb.map(|r| {
        serde_json::json!({
            "id": r.id,
            "rating": r.rating,
            "labels": r.labels,
            "comment": r.comment,
        })
    }))
}

#[tauri::command]
pub async fn feedback_analytics(
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let analytics = conv_rt
        .store()
        .feedback_analytics()
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(analytics).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn feedback_export(
    format: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let mut state = state.lock().await;
    let conv_rt = state
        .conversations()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Conversations persistence is disabled.")?;
    let export_format = FeedbackExportFormat::from_str_id(&format)
        .ok_or_else(|| format!("unknown export format: {format} (use kto, dpo, or sft)"))?;
    conv_rt
        .store()
        .export_feedback(export_format)
        .await
        .map_err(|e| e.to_string())
}

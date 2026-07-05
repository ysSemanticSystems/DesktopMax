use serde_json::json;
use uuid::Uuid;

use desktopmax_core::messages::Role;

use crate::error::{ConversationsError, Result};
use crate::types::{ConversationWithPath, ExportFormat, MessageRecord};

pub fn export_conversation(data: &ConversationWithPath, format: ExportFormat) -> Result<String> {
    match format {
        ExportFormat::Markdown => export_markdown(data),
        ExportFormat::Json => export_json(data),
        ExportFormat::ChatMlJsonl => export_chatml_jsonl(data),
    }
}

fn export_markdown(data: &ConversationWithPath) -> Result<String> {
    let title = data
        .conversation
        .title
        .as_deref()
        .unwrap_or("Untitled conversation");
    let mut out = format!("# {title}\n\n");
    out.push_str(&format!(
        "_Mode: {} · Created: {}_\n\n",
        data.conversation.mode,
        data.conversation.created_at.format("%Y-%m-%d %H:%M UTC")
    ));
    for msg in &data.messages {
        let heading = match msg.role {
            Role::User => "**User**",
            Role::Assistant => "**Assistant**",
            Role::System => "**System**",
        };
        out.push_str(&format!("### {heading}\n\n"));
        out.push_str(&msg.searchable_text());
        out.push('\n');
        if let Some(model) = &msg.model {
            out.push_str(&format!("\n_Model: {model}_\n"));
        }
        out.push('\n');
    }
    Ok(out)
}

fn export_json(data: &ConversationWithPath) -> Result<String> {
    serde_json::to_string_pretty(data).map_err(|e| ConversationsError::Other(e.into()))
}

fn export_chatml_jsonl(data: &ConversationWithPath) -> Result<String> {
    let mut lines = Vec::new();
    for msg in &data.messages {
        let role = match msg.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
        };
        let line = json!({
            "messages": [{
                "role": role,
                "content": msg.searchable_text(),
            }]
        });
        lines.push(
            serde_json::to_string(&line)
                .map_err(|e| ConversationsError::Other(e.into()))?,
        );
    }
    Ok(lines.join("\n"))
}

/// Validate ChatML JSONL export shape (used in tests).
pub fn chatml_line_valid(line: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    v.get("messages")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter().all(|entry| {
                entry.get("role").and_then(|r| r.as_str()).is_some()
                    && entry.get("content").and_then(|c| c.as_str()).is_some()
            })
        })
        .unwrap_or(false)
}

pub fn message_export_id(id: Uuid) -> String {
    id.to_string()
}

pub fn format_message_for_export(msg: &MessageRecord) -> serde_json::Value {
    json!({
        "id": msg.id,
        "role": match msg.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
        },
        "content": msg.searchable_text(),
        "created_at": msg.created_at.to_rfc3339(),
    })
}

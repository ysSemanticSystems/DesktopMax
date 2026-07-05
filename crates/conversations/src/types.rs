use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use desktopmax_core::messages::{ContentBlock, Message, Role};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationsSettings {
    pub enabled: bool,
    pub database_path: String,
    /// When true, message content is encrypted at rest and FTS is disabled.
    #[serde(default)]
    pub encrypt_content: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub id: Uuid,
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub mode: String,
    pub system_prompt_version_id: Option<Uuid>,
    pub retention_policy: String,
    pub pinned: bool,
    pub archived: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRecord {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub active_child_id: Option<Uuid>,
    pub role: Role,
    pub content: Vec<ContentBlock>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub prompt_version_id: Option<Uuid>,
    pub token_in: Option<i64>,
    pub token_out: Option<i64>,
    pub created_at: DateTime<Utc>,
}

impl MessageRecord {
    pub fn to_core_message(&self) -> Message {
        Message {
            role: self.role,
            content: self.content.clone(),
            token_in: self.token_in.map(|v| v as u32),
            token_out: self.token_out.map(|v| v as u32),
        }
    }

    pub fn searchable_text(&self) -> String {
        self.content
            .iter()
            .map(|block| match block {
                ContentBlock::Text { text } => text.as_str(),
                ContentBlock::ToolUse { name, .. } => name.as_str(),
                ContentBlock::ToolResult { content, .. } => content.as_str(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateConversationInput {
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub mode: String,
    pub system_prompt_version_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppendMessageInput {
    pub conversation_id: Uuid,
    pub role: Role,
    pub content: Vec<ContentBlock>,
    pub parent_id: Option<Uuid>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub prompt_version_id: Option<Uuid>,
    pub token_in: Option<i64>,
    pub token_out: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub role: Role,
    pub snippet: String,
    pub rank: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationWithPath {
    pub conversation: ConversationRecord,
    pub messages: Vec<MessageRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Markdown,
    Json,
    #[serde(rename = "chatml_jsonl")]
    ChatMlJsonl,
}

impl ExportFormat {
    pub fn from_str_id(s: &str) -> Option<Self> {
        match s {
            "markdown" | "md" => Some(Self::Markdown),
            "json" => Some(Self::Json),
            "chatml_jsonl" | "chatml" => Some(Self::ChatMlJsonl),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateConversationMetaInput {
    pub title: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub retention_policy: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkMessageInput {
    pub source_message_id: Uuid,
    pub role: Role,
    pub content: Vec<ContentBlock>,
    pub model: Option<String>,
    pub provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticSearchHit {
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub role: Role,
    pub snippet: String,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkPoint {
    pub active_message_id: Uuid,
    pub role: Role,
    pub preview: String,
    pub siblings: Vec<ForkSibling>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkSibling {
    pub message_id: Uuid,
    pub role: Role,
    pub preview: String,
    pub is_active: bool,
}

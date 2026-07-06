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

/// Feedback target: single message, whole conversation, or explicit comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackTargetKind {
    Message,
    Conversation,
    Comparison,
}

impl FeedbackTargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Conversation => "conversation",
            Self::Comparison => "comparison",
        }
    }

    pub fn from_str_id(s: &str) -> Option<Self> {
        match s {
            "message" => Some(Self::Message),
            "conversation" => Some(Self::Conversation),
            "comparison" => Some(Self::Comparison),
            _ => None,
        }
    }
}

/// Taxonomy chips persisted in `feedback.labels` JSON.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackLabels {
    #[serde(default)]
    pub accuracy: bool,
    #[serde(default)]
    pub helpfulness: bool,
    #[serde(default)]
    pub tone: bool,
    #[serde(default)]
    pub formatting: bool,
    #[serde(default)]
    pub safety: bool,
    #[serde(default)]
    pub hallucination: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedbackRecord {
    pub id: Uuid,
    pub target_kind: FeedbackTargetKind,
    pub message_id: Option<Uuid>,
    pub conversation_id: Uuid,
    pub rating: Option<i32>,
    pub labels: FeedbackLabels,
    pub comment: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub prompt_version_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordFeedbackInput {
    pub target_kind: FeedbackTargetKind,
    pub message_id: Option<Uuid>,
    pub conversation_id: Uuid,
    pub rating: Option<i32>,
    pub labels: FeedbackLabels,
    pub comment: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub prompt_version_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreferencePairRecord {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub prompt: String,
    pub chosen_message_id: Uuid,
    pub rejected_message_id: Uuid,
    pub source: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedbackExportFormat {
    Kto,
    Dpo,
    Sft,
}

impl FeedbackExportFormat {
    pub fn from_str_id(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "kto" => Some(Self::Kto),
            "dpo" => Some(Self::Dpo),
            "sft" | "chatml" | "chatml_jsonl" => Some(Self::Sft),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackLabelCounts {
    #[serde(default)]
    pub accuracy: i64,
    #[serde(default)]
    pub helpfulness: i64,
    #[serde(default)]
    pub tone: i64,
    #[serde(default)]
    pub formatting: i64,
    #[serde(default)]
    pub safety: i64,
    #[serde(default)]
    pub hallucination: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedbackAnalytics {
    pub total_feedback: i64,
    pub positive_count: i64,
    pub negative_count: i64,
    pub by_model: Vec<ModelFeedbackStats>,
    pub by_prompt_version: Vec<PromptFeedbackStats>,
    pub label_counts: FeedbackLabelCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelFeedbackStats {
    pub model: String,
    pub provider: Option<String>,
    pub total: i64,
    pub positive: i64,
    pub negative: i64,
    pub win_rate: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptFeedbackStats {
    pub prompt_version_id: Uuid,
    pub total: i64,
    pub positive: i64,
    pub negative: i64,
    pub win_rate: f32,
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptsSettings {
    pub enabled: bool,
    pub database_path: String,
    pub auto_import_vendored: bool,
}

impl Default for PromptsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            database_path: String::new(),
            auto_import_vendored: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    Manual,
    Import,
    Fork,
    SelfRevision,
}

impl VersionSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Import => "import",
            Self::Fork => "fork",
            Self::SelfRevision => "self_revision",
        }
    }

    pub fn from_str_id(s: &str) -> Option<Self> {
        match s {
            "manual" => Some(Self::Manual),
            "import" => Some(Self::Import),
            "fork" => Some(Self::Fork),
            "self_revision" => Some(Self::SelfRevision),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PromptVariable {
    Text {
        name: String,
        #[serde(default)]
        default: String,
    },
    Enum {
        name: String,
        options: Vec<String>,
        #[serde(default)]
        default: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptRecord {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub namespace: String,
    pub folder_path: String,
    pub kind: String,
    pub current_version_id: Option<Uuid>,
    pub is_vendored: bool,
    pub archived: bool,
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptVersionRecord {
    pub id: Uuid,
    pub prompt_id: Uuid,
    pub version: i32,
    pub body: String,
    pub variables: Vec<PromptVariable>,
    pub parent_version_id: Option<Uuid>,
    pub source: VersionSource,
    pub eval_score: Option<f32>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptWithVersion {
    pub prompt: PromptRecord,
    pub version: PromptVersionRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatePromptInput {
    pub slug: String,
    pub title: String,
    pub namespace: Option<String>,
    pub folder_path: Option<String>,
    pub kind: Option<String>,
    pub body: String,
    pub variables: Vec<PromptVariable>,
    pub tags: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateVersionInput {
    pub prompt_id: Uuid,
    pub body: String,
    pub variables: Vec<PromptVariable>,
    pub source: VersionSource,
    pub parent_version_id: Option<Uuid>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptSearchHit {
    pub prompt_id: Uuid,
    pub slug: String,
    pub title: String,
    pub snippet: String,
    pub is_vendored: bool,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiffLineKind {
    Unchanged,
    Added,
    Removed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

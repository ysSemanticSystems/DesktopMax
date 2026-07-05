use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySettings {
    pub enabled: bool,
    pub database_url: String,
    pub extract_after_turn: bool,
    pub inject_into_prompt: bool,
    pub max_injected_facts: usize,
    pub max_injected_episodes: usize,
    pub user_external_id: String,
    pub embedding_dimensions: usize,
    pub consolidate_after_extract: bool,
    pub duplicate_similarity_threshold: f32,
    pub require_approval: bool,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            database_url: "postgres://desktopmax:desktopmax@127.0.0.1:15433/desktopmax_memory"
                .into(),
            extract_after_turn: true,
            inject_into_prompt: true,
            max_injected_facts: 24,
            max_injected_episodes: 6,
            user_external_id: "local".into(),
            embedding_dimensions: 384,
            consolidate_after_extract: true,
            duplicate_similarity_threshold: 0.55,
            require_approval: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryCategory {
    Profile,
    Objective,
    Opinion,
    Temporal,
    Preference,
    Relationship,
    Project,
    Constraint,
}

impl MemoryCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Objective => "objective",
            Self::Opinion => "opinion",
            Self::Temporal => "temporal",
            Self::Preference => "preference",
            Self::Relationship => "relationship",
            Self::Project => "project",
            Self::Constraint => "constraint",
        }
    }

    pub fn parse_category(s: &str) -> Option<Self> {
        s.parse().ok()
    }
}

impl std::str::FromStr for MemoryCategory {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "profile" => Ok(Self::Profile),
            "objective" => Ok(Self::Objective),
            "opinion" => Ok(Self::Opinion),
            "temporal" => Ok(Self::Temporal),
            "preference" => Ok(Self::Preference),
            "relationship" => Ok(Self::Relationship),
            "project" => Ok(Self::Project),
            "constraint" => Ok(Self::Constraint),
            _ => Err(()),
        }
    }
}

impl MemoryCategory {
    pub fn section_title(&self) -> &'static str {
        self.friendly_label()
    }

    pub fn friendly_label(&self) -> &'static str {
        match self {
            Self::Profile => "About you",
            Self::Objective => "Goals",
            Self::Opinion => "Opinions",
            Self::Temporal => "Dates & schedules",
            Self::Preference => "Preferences",
            Self::Relationship => "People & teams",
            Self::Project => "Projects",
            Self::Constraint => "Constraints",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConversationRecord {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: Option<String>,
    pub mode: String,
}

#[derive(Debug, Clone)]
pub struct MemoryFactRecord {
    pub id: Uuid,
    pub category: MemoryCategory,
    pub object_text: String,
    pub subject: Option<String>,
    pub confidence: f32,
    pub valid_from: DateTime<Utc>,
    pub valid_until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryContext {
    pub facts_by_category: Vec<(MemoryCategory, Vec<String>)>,
    pub episodes: Vec<String>,
    pub formatted: String,
}

impl MemoryContext {
    pub fn is_empty(&self) -> bool {
        self.formatted.trim().is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct ResolutionQuestion {
    pub id: Uuid,
    pub question_text: String,
    pub fact_ids: Vec<Uuid>,
    pub options: Vec<ResolutionOption>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ResolutionOption {
    pub id: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, Default)]
pub struct ConsolidationResult {
    pub auto_merged: usize,
    pub questions_created: usize,
}

#[derive(Debug, Clone)]
pub struct PendingMemoryRecord {
    pub id: Uuid,
    pub category: MemoryCategory,
    pub object_text: String,
    pub subject: Option<String>,
    pub confidence: f32,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExtractedFact {
    pub category: String,
    pub object_text: String,
    pub subject: Option<String>,
    pub predicate: Option<String>,
    pub confidence: Option<f32>,
    pub valid_from: Option<String>,
    pub valid_until: Option<String>,
    pub supersedes_text: Option<String>,
    pub entities: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExtractionResult {
    pub facts: Vec<ExtractedFact>,
    pub episode_summary: Option<String>,
    pub episode_content: Option<String>,
}

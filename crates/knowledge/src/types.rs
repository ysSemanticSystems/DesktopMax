use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct KnowledgeSettings {
    pub enabled: bool,
    pub inject_into_prompt: bool,
    pub max_chunks_per_source: usize,
    pub max_total_prompt_chars: usize,
    pub auto_retrieve: bool,
    pub show_citations_in_ui: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeScope {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceHealth {
    pub status: HealthStatus,
    pub message: String,
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Healthy,
    Degraded,
    Unreachable,
}

#[derive(Debug, Clone)]
pub struct RetrieveRequest {
    pub query: String,
    pub scope_id: Option<String>,
    pub limit: usize,
    pub source_kinds: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeChunk {
    pub id: String,
    pub title: String,
    pub content: String,
    pub source_kind: String,
    pub score: f32,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CitationLink {
    pub label: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Citation {
    pub source_id: String,
    pub title: String,
    pub source_kind: String,
    pub excerpt: String,
    pub score: f32,
    pub links: Vec<CitationLink>,
}

#[derive(Debug, Clone)]
pub struct RetrieveResponse {
    pub source_id: String,
    pub source_name: String,
    pub scope_id: Option<String>,
    pub scope_name: Option<String>,
    pub chunks: Vec<KnowledgeChunk>,
    pub prompt_block: String,
    pub citations: Vec<Citation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceInfo {
    pub id: String,
    pub display_name: String,
    pub source_type: String,
    pub enabled: bool,
    pub base_url: String,
    pub health: SourceHealth,
    pub active_scope_id: Option<String>,
    pub active_scope_name: Option<String>,
    pub manage_url: Option<String>,
}

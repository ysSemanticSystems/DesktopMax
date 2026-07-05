use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Anthropic,
    Lmstudio,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub provider: ProviderSection,
    #[serde(default)]
    pub anthropic: AnthropicConfig,
    #[serde(default)]
    pub lmstudio: LmStudioConfig,
    #[serde(default)]
    pub app: AppSection,
    #[serde(default)]
    pub skills: SkillsSection,
    #[serde(default)]
    pub memory: MemorySection,
    #[serde(default)]
    pub knowledge: KnowledgeSection,
    #[serde(default)]
    pub conversations: ConversationsSection,
    #[serde(default)]
    pub prompts: PromptsSection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSection {
    #[serde(rename = "type", default = "default_provider")]
    pub kind: ProviderKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnthropicConfig {
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_anthropic_model")]
    pub model: String,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LmStudioConfig {
    #[serde(default = "default_lmstudio_url")]
    pub base_url: String,
    #[serde(default = "default_lmstudio_key")]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    /// Use short system prompts instead of full Claude prompts (recommended for local models).
    #[serde(default = "default_true")]
    pub compact_prompts: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSection {
    #[serde(default = "default_mode")]
    pub default_mode: String,
    #[serde(default = "default_working_dir")]
    pub working_directory: String,
    #[serde(default = "default_true")]
    pub stream_responses: bool,
    #[serde(default = "default_true")]
    pub include_env_context: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsSection {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_load_project_skills: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySection {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_memory_url")]
    pub database_url: String,
    #[serde(default = "default_true")]
    pub extract_after_turn: bool,
    #[serde(default = "default_true")]
    pub inject_into_prompt: bool,
    #[serde(default = "default_max_injected_facts")]
    pub max_injected_facts: usize,
    #[serde(default = "default_max_injected_episodes")]
    pub max_injected_episodes: usize,
    #[serde(default = "default_user_external_id")]
    pub user_external_id: String,
    #[serde(default = "default_embedding_dimensions")]
    pub embedding_dimensions: usize,
    #[serde(default = "default_true")]
    pub consolidate_after_extract: bool,
    #[serde(default = "default_similarity_threshold")]
    pub duplicate_similarity_threshold: f32,
    #[serde(default = "default_true")]
    pub require_approval: bool,
    /// Start Docker memory stack automatically when the app launches.
    #[serde(default = "default_true")]
    pub auto_start_stack: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationsSection {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Empty → ~/.config/desktopmax/conversations.db
    #[serde(default)]
    pub database_path: String,
    /// Encrypt message content at rest (disables FTS; use semantic search).
    #[serde(default)]
    pub encrypt_content: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptsSection {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Empty → ~/.config/desktopmax/prompts.db
    #[serde(default)]
    pub database_path: String,
    #[serde(default = "default_true")]
    pub auto_import_vendored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeSection {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub inject_into_prompt: bool,
    #[serde(default = "default_max_chunks_per_source")]
    pub max_chunks_per_source: usize,
    #[serde(default = "default_max_knowledge_chars")]
    pub max_total_prompt_chars: usize,
    #[serde(default = "default_true")]
    pub auto_retrieve: bool,
    #[serde(default = "default_true")]
    pub show_citations_in_ui: bool,
    #[serde(default)]
    pub sources: Vec<KnowledgeSourceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeSourceEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub source_type: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_yrt_url")]
    pub base_url: String,
    #[serde(default)]
    pub default_scope_id: Option<String>,
    #[serde(default = "default_true")]
    pub health_check_on_startup: bool,
    /// When true, DesktopMax starts the companion if health check fails (see start_script).
    #[serde(default)]
    pub auto_start: bool,
    /// Shell script to launch the companion (e.g. YRT's scripts/run.sh).
    #[serde(default)]
    pub start_script: Option<String>,
    #[serde(default = "default_startup_timeout")]
    pub startup_timeout_secs: u64,
}

fn default_startup_timeout() -> u64 {
    90
}

impl Default for KnowledgeSourceEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            source_type: "yrt".into(),
            enabled: true,
            display_name: String::new(),
            base_url: default_yrt_url(),
            default_scope_id: None,
            health_check_on_startup: true,
            auto_start: false,
            start_script: None,
            startup_timeout_secs: default_startup_timeout(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            provider: ProviderSection::default(),
            anthropic: AnthropicConfig::default(),
            lmstudio: LmStudioConfig::default(),
            app: AppSection::default(),
            skills: SkillsSection::default(),
            memory: MemorySection::default(),
            knowledge: KnowledgeSection::default(),
            conversations: ConversationsSection::default(),
            prompts: PromptsSection::default(),
        }
    }
}

impl Default for ProviderSection {
    fn default() -> Self {
        Self {
            kind: default_provider(),
        }
    }
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: default_anthropic_model(),
            max_tokens: default_max_tokens(),
            base_url: None,
        }
    }
}

impl Default for LmStudioConfig {
    fn default() -> Self {
        Self {
            base_url: default_lmstudio_url(),
            api_key: default_lmstudio_key(),
            model: String::new(),
            max_tokens: default_max_tokens(),
            compact_prompts: true,
        }
    }
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            default_mode: default_mode(),
            working_directory: default_working_dir(),
            stream_responses: true,
            include_env_context: true,
        }
    }
}

impl Default for SkillsSection {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_load_project_skills: true,
        }
    }
}

impl Default for ConversationsSection {
    fn default() -> Self {
        Self {
            enabled: true,
            database_path: String::new(),
            encrypt_content: false,
        }
    }
}

impl Default for PromptsSection {
    fn default() -> Self {
        Self {
            enabled: true,
            database_path: String::new(),
            auto_import_vendored: true,
        }
    }
}

impl Default for MemorySection {
    fn default() -> Self {
        Self {
            enabled: false,
            database_url: default_memory_url(),
            extract_after_turn: true,
            inject_into_prompt: true,
            max_injected_facts: default_max_injected_facts(),
            max_injected_episodes: default_max_injected_episodes(),
            user_external_id: default_user_external_id(),
            embedding_dimensions: default_embedding_dimensions(),
            consolidate_after_extract: true,
            duplicate_similarity_threshold: default_similarity_threshold(),
            require_approval: true,
            auto_start_stack: true,
        }
    }
}

impl Default for KnowledgeSection {
    fn default() -> Self {
        Self {
            enabled: false,
            inject_into_prompt: true,
            max_chunks_per_source: default_max_chunks_per_source(),
            max_total_prompt_chars: default_max_knowledge_chars(),
            auto_retrieve: true,
            show_citations_in_ui: true,
            sources: Vec::new(),
        }
    }
}

fn default_provider() -> ProviderKind {
    ProviderKind::Anthropic
}

fn default_anthropic_model() -> String {
    "claude-sonnet-4-6".into()
}

fn default_lmstudio_url() -> String {
    "http://localhost:1234/v1".into()
}

fn default_lmstudio_key() -> String {
    "lm-studio".into()
}

fn default_max_tokens() -> u32 {
    8192
}

fn default_mode() -> String {
    "chat".into()
}

fn default_working_dir() -> String {
    ".".into()
}

fn default_true() -> bool {
    true
}

fn default_memory_url() -> String {
    "postgres://desktopmax:desktopmax@127.0.0.1:15433/desktopmax_memory".into()
}

fn default_max_injected_facts() -> usize {
    24
}

fn default_max_injected_episodes() -> usize {
    6
}

fn default_user_external_id() -> String {
    "local".into()
}

fn default_embedding_dimensions() -> usize {
    384
}

fn default_similarity_threshold() -> f32 {
    0.55
}

fn default_max_chunks_per_source() -> usize {
    8
}

fn default_max_knowledge_chars() -> usize {
    12_000
}

fn default_yrt_url() -> String {
    "http://127.0.0.1:8787".into()
}

impl AppConfig {
    pub fn load() -> crate::Result<Self> {
        if let Some(path) = discover_config_path() {
            return Self::load_from(&path);
        }
        let mut config = Self::default();
        config.apply_env_overrides();
        Ok(config)
    }

    pub fn load_from(path: &Path) -> crate::Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        let mut config: Self = toml::from_str(&raw)?;
        config.apply_env_overrides();
        Ok(config)
    }

    pub fn apply_env_overrides(&mut self) {
        if let Ok(key) = std::env::var("DESKTOPMAX_ANTHROPIC_API_KEY") {
            if !key.is_empty() {
                self.anthropic.api_key = key;
            }
        }
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            if self.anthropic.api_key.is_empty() && !key.is_empty() {
                self.anthropic.api_key = key;
            }
        }
        if let Ok(url) = std::env::var("DESKTOPMAX_LMSTUDIO_URL") {
            if !url.is_empty() {
                self.lmstudio.base_url = url;
            }
        }
        if let Ok(model) = std::env::var("DESKTOPMAX_MODEL") {
            if !model.is_empty() {
                match self.provider.kind {
                    ProviderKind::Anthropic => self.anthropic.model = model,
                    ProviderKind::Lmstudio => self.lmstudio.model = model,
                }
            }
        }
        if let Ok(kind) = std::env::var("DESKTOPMAX_PROVIDER") {
            self.provider.kind = match kind.to_lowercase().as_str() {
                "lmstudio" | "local" | "openai" => ProviderKind::Lmstudio,
                _ => ProviderKind::Anthropic,
            };
        }
        if let Ok(url) = std::env::var("DESKTOPMAX_MEMORY_URL") {
            if !url.is_empty() {
                self.memory.database_url = url;
            }
        }
        if let Ok(enabled) = std::env::var("DESKTOPMAX_MEMORY_ENABLED") {
            self.memory.enabled = matches!(enabled.to_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(enabled) = std::env::var("DESKTOPMAX_KNOWLEDGE_ENABLED") {
            self.knowledge.enabled = matches!(enabled.to_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(url) = std::env::var("DESKTOPMAX_YRT_URL") {
            if !url.is_empty() {
                for source in &mut self.knowledge.sources {
                    if source.source_type == "yrt" {
                        source.base_url = url.clone();
                    }
                }
            }
        }
        if let Ok(project) = std::env::var("DESKTOPMAX_YRT_PROJECT") {
            if !project.is_empty() {
                for source in &mut self.knowledge.sources {
                    if source.source_type == "yrt" {
                        source.default_scope_id = Some(project.clone());
                    }
                }
            }
        }
        if let Ok(enabled) = std::env::var("DESKTOPMAX_CONVERSATIONS_ENABLED") {
            self.conversations.enabled =
                matches!(enabled.to_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(path) = std::env::var("DESKTOPMAX_CONVERSATIONS_DB") {
            if !path.is_empty() {
                self.conversations.database_path = path;
            }
        }
        if let Ok(enc) = std::env::var("DESKTOPMAX_CONVERSATIONS_ENCRYPT") {
            self.conversations.encrypt_content =
                matches!(enc.to_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(enabled) = std::env::var("DESKTOPMAX_PROMPTS_ENABLED") {
            self.prompts.enabled =
                matches!(enabled.to_lowercase().as_str(), "1" | "true" | "yes");
        }
        if let Ok(path) = std::env::var("DESKTOPMAX_PROMPTS_DB") {
            if !path.is_empty() {
                self.prompts.database_path = path;
            }
        }
    }

    pub fn config_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("desktopmax"))
    }

    pub fn ensure_config_dir() -> crate::Result<PathBuf> {
        let dir = Self::config_dir().ok_or_else(|| {
            crate::Error::Config("could not resolve config directory".into())
        })?;
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Path used for persisting config (existing file or `~/.config/desktopmax/config.toml`).
    pub fn save_path() -> crate::Result<PathBuf> {
        config_write_path()
    }

    pub fn save(&self) -> crate::Result<PathBuf> {
        let path = config_write_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|e| crate::Error::Config(format!("failed to serialize config: {e}")))?;
        std::fs::write(&path, body).map_err(|e| {
            crate::Error::Io(std::io::Error::new(
                e.kind(),
                format!("failed to write config to {}: {e}", path.display()),
            ))
        })?;
        Ok(path)
    }
}

pub fn config_write_path() -> crate::Result<PathBuf> {
    if let Some(path) = discover_config_path() {
        return Ok(path);
    }
    Ok(AppConfig::ensure_config_dir()?.join("config.toml"))
}

pub fn discover_config_path() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("desktopmax.toml"),
        PathBuf::from("config.toml"),
        dirs::config_dir()
            .map(|d| d.join("desktopmax").join("config.toml"))
            .unwrap_or_default(),
    ];
    candidates.into_iter().find(|p| p.exists())
}

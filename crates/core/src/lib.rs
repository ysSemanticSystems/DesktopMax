pub mod paths;
pub mod agent;
pub mod config;
pub mod error;
pub mod messages;
pub mod prompts;
pub mod provider;
pub mod session;
pub mod skills;

pub use agent::{Agent, AgentEvent, AgentOptions};
pub use config::{AppConfig, ProviderKind};
pub use error::{Error, Result};
pub use messages::{ContentBlock, Message, Role, ToolDefinition, ToolResult};
pub use prompts::{ModeId, PromptBundle, PromptRegistry};
pub use provider::{CompletionRequest, CompletionResponse, LlmProvider, ModelInfo, StreamChunk};
pub use session::Session;
pub use skills::{Skill, SkillRegistry};

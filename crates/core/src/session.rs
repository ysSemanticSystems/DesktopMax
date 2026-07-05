use std::collections::HashMap;
use std::path::PathBuf;
use uuid::Uuid;

use crate::messages::{ContentBlock, Message, Role};
use crate::prompts::{ModeId, PromptContext, PromptRegistry};
use crate::skills::SkillRegistry;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionCitation {
    pub source_id: String,
    pub title: String,
    pub source_kind: String,
    pub excerpt: String,
    pub score: f32,
    pub links: Vec<SessionCitationLink>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionCitationLink {
    pub label: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: Uuid,
    pub mode: ModeId,
    pub title: Option<String>,
    pub messages: Vec<Message>,
    pub working_directory: PathBuf,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub memory_context: Option<String>,
    pub knowledge_context: Option<String>,
    pub knowledge_citations: Vec<SessionCitation>,
    pub knowledge_scopes: HashMap<String, String>,
    pub knowledge_scope_labels: HashMap<String, String>,
    pub knowledge_force_retrieve: bool,
    pub db_conversation_id: Option<Uuid>,
    pub db_user_id: Option<Uuid>,
}

impl Session {
    pub fn new(mode: ModeId, working_directory: PathBuf) -> Self {
        Self {
            id: Uuid::new_v4(),
            mode,
            title: None,
            messages: Vec::new(),
            working_directory,
            created_at: chrono::Utc::now(),
            memory_context: None,
            knowledge_context: None,
            knowledge_citations: Vec::new(),
            knowledge_scopes: HashMap::new(),
            knowledge_scope_labels: HashMap::new(),
            knowledge_force_retrieve: false,
            db_conversation_id: None,
            db_user_id: None,
        }
    }

    pub fn push_user(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.title.is_none() {
            self.title = Some(truncate_title(&text));
        }
        self.messages.push(Message::user(text));
    }

    pub fn push_assistant(&mut self, message: Message) {
        self.messages.push(message);
    }

    pub fn push_tool_results(&mut self, results: Vec<ContentBlock>) {
        self.messages.push(Message {
            role: Role::User,
            content: results,
        });
    }

    pub fn set_mode(&mut self, mode: ModeId) {
        self.mode = mode;
    }
}

fn truncate_title(text: &str) -> String {
    let first_line = text.lines().next().unwrap_or("New chat");
    if first_line.chars().count() > 60 {
        format!("{}...", first_line.chars().take(57).collect::<String>())
    } else {
        first_line.to_string()
    }
}

pub fn build_prompt_context(
    session: &Session,
    model_name: &str,
    model_id: &str,
    skills: &SkillRegistry,
) -> PromptContext {
    let mut ctx = PromptContext::from_env(model_name, model_id, &session.working_directory);
    let summary = skills.summary_for_prompt();
    if !summary.is_empty() {
        ctx.skills_summary = Some(summary);
    }
    if let Some(memory) = &session.memory_context {
        if !memory.is_empty() {
            ctx.memory_summary = Some(memory.clone());
        }
    }
    if let Some(knowledge) = &session.knowledge_context {
        if !knowledge.is_empty() {
            ctx.knowledge_summary = Some(knowledge.clone());
        }
    }
    ctx
}

pub fn build_system_prompt(
    registry: &PromptRegistry,
    session: &Session,
    ctx: &PromptContext,
) -> crate::Result<String> {
    let bundle = registry.build(session.mode, ctx)?;
    Ok(bundle.system_prompt)
}

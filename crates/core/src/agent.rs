use futures::StreamExt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::messages::{ContentBlock, Message, Role};
use crate::prompts::{ModeId, PromptRegistry};
use crate::provider::anthropic::builtin_tools;
use crate::provider::{CompletionRequest, LlmProvider, StreamChunk};
use crate::session::{build_prompt_context, build_system_prompt, Session};
use crate::skills::SkillRegistry;

#[derive(Debug, Clone)]
pub struct AgentOptions {
    pub stream: bool,
    pub max_tool_rounds: usize,
}

impl Default for AgentOptions {
    fn default() -> Self {
        Self {
            stream: true,
            max_tool_rounds: 12,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
    TextDelta(String),
    ToolUse {
        id: String,
        name: String,
        input: String,
    },
    ToolResult {
        name: String,
        content: String,
        is_error: bool,
    },
    TurnComplete {
        message: Message,
    },
    Error(String),
}

pub struct Agent {
    provider: Arc<dyn LlmProvider>,
    prompts: PromptRegistry,
    skills: SkillRegistry,
    options: AgentOptions,
}

impl Agent {
    pub fn new(provider: Arc<dyn LlmProvider>) -> crate::Result<Self> {
        Self::from_parts(
            provider,
            PromptRegistry::discover()?,
            SkillRegistry::discover()?,
        )
    }

    pub fn from_parts(
        provider: Arc<dyn LlmProvider>,
        prompts: PromptRegistry,
        skills: SkillRegistry,
    ) -> crate::Result<Self> {
        Ok(Self {
            provider,
            prompts,
            skills,
            options: AgentOptions::default(),
        })
    }

    pub fn with_options(mut self, options: AgentOptions) -> Self {
        self.options = options;
        self
    }

    pub fn prompts(&self) -> &PromptRegistry {
        &self.prompts
    }

    pub fn skills(&self) -> &SkillRegistry {
        &self.skills
    }

    pub fn provider(&self) -> &dyn LlmProvider {
        self.provider.as_ref()
    }

    pub fn provider_handle(&self) -> Arc<dyn LlmProvider> {
        Arc::clone(&self.provider)
    }

    pub async fn send(
        &self,
        session: &mut Session,
        user_input: &str,
    ) -> crate::Result<Vec<AgentEvent>> {
        let mut events = Vec::new();

        if let Some(skill) = self.skills.resolve_slash(user_input) {
            let expanded = self.skills.expand_skill_prompt(&skill.id, user_input)?;
            session.push_user(expanded);
        } else {
            session.push_user(user_input);
        }

        let mut rounds = 0;
        loop {
            rounds += 1;
            if rounds > self.options.max_tool_rounds {
                events.push(AgentEvent::Error("max tool rounds exceeded".into()));
                break;
            }

            let response = self.complete_turn(session).await?;
            let mut assistant_message = response.message.clone();
            assistant_message.token_in = response.input_tokens;
            assistant_message.token_out = response.output_tokens;
            let tool_uses: Vec<_> = assistant_message
                .content
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::ToolUse { id, name, input } => {
                        Some((id.clone(), name.clone(), input.clone()))
                    }
                    _ => None,
                })
                .collect();

            if !assistant_message.text().is_empty() {
                events.push(AgentEvent::TurnComplete {
                    message: assistant_message.clone(),
                });
            }

            session.push_assistant(assistant_message);

            if tool_uses.is_empty() {
                break;
            }

            let mut tool_results = Vec::new();
            for (id, name, input) in tool_uses {
                events.push(AgentEvent::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    input: input.to_string(),
                });

                let (content, is_error) = self.execute_tool(session, &name, &input).await;
                events.push(AgentEvent::ToolResult {
                    name: name.clone(),
                    content: content.clone(),
                    is_error,
                });
                tool_results.push(ContentBlock::ToolResult {
                    tool_use_id: id,
                    content,
                    is_error,
                });
            }
            session.push_tool_results(tool_results);
        }

        Ok(events)
    }

    pub async fn stream_send(
        &self,
        session: &mut Session,
        user_input: &str,
        mut on_event: impl FnMut(AgentEvent),
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> crate::Result<()> {
        if let Some(skill) = self.skills.resolve_slash(user_input) {
            let expanded = self.skills.expand_skill_prompt(&skill.id, user_input)?;
            session.push_user(expanded);
        } else {
            session.push_user(user_input);
        }

        let mut rounds = 0;
        loop {
            rounds += 1;
            if rounds > self.options.max_tool_rounds {
                on_event(AgentEvent::Error("max tool rounds exceeded".into()));
                break;
            }

            let request = self.build_request(session)?;
            let mut stream = self.provider.stream(request).await?;
            let mut final_message = Message {
                role: Role::Assistant,
                content: vec![],
                token_in: None,
                token_out: None,
            };
            let mut text = String::new();
            let mut current_tool: Option<(String, String)> = None;
            let mut tool_input = String::new();

            while let Some(chunk) = stream.next().await {
                if cancel
                    .map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                    .unwrap_or(false)
                {
                    if !text.is_empty() {
                        final_message
                            .content
                            .insert(0, ContentBlock::Text { text: text.clone() });
                    }
                    on_event(AgentEvent::TurnComplete {
                        message: final_message.clone(),
                    });
                    session.push_assistant(final_message);
                    return Ok(());
                }
                match chunk {
                    StreamChunk::TextDelta(delta) => {
                        text.push_str(&delta);
                        on_event(AgentEvent::TextDelta(delta));
                    }
                    StreamChunk::ToolUseStart { id, name } => {
                        current_tool = Some((id, name));
                        tool_input.clear();
                    }
                    StreamChunk::ToolInputDelta(delta) => tool_input.push_str(&delta),
                    StreamChunk::ToolUseEnd => {
                        if let Some((id, name)) = current_tool.take() {
                            let input: serde_json::Value =
                                serde_json::from_str(&tool_input).unwrap_or_default();
                            on_event(AgentEvent::ToolUse {
                                id: id.clone(),
                                name: name.clone(),
                                input: tool_input.clone(),
                            });
                            final_message.content.push(ContentBlock::ToolUse {
                                id,
                                name: name.clone(),
                                input,
                            });
                        }
                    }
                    StreamChunk::Done(done) => {
                        final_message = done.message;
                        final_message.token_in = done.input_tokens;
                        final_message.token_out = done.output_tokens;
                        if !text.is_empty()
                            && !final_message
                                .content
                                .iter()
                                .any(|b| matches!(b, ContentBlock::Text { .. }))
                        {
                            final_message
                                .content
                                .insert(0, ContentBlock::Text { text: text.clone() });
                        }
                    }
                    StreamChunk::Error(err) => {
                        on_event(AgentEvent::Error(err));
                        return Ok(());
                    }
                }
            }

            on_event(AgentEvent::TurnComplete {
                message: final_message.clone(),
            });
            session.push_assistant(final_message.clone());

            let tool_uses: Vec<_> = final_message
                .content
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::ToolUse { id, name, input } => {
                        Some((id.clone(), name.clone(), input.clone()))
                    }
                    _ => None,
                })
                .collect();

            if tool_uses.is_empty() {
                break;
            }

            let mut tool_results = Vec::new();
            for (id, name, input) in tool_uses {
                let (content, is_error) = self.execute_tool(session, &name, &input).await;
                on_event(AgentEvent::ToolResult {
                    name: name.clone(),
                    content: content.clone(),
                    is_error,
                });
                tool_results.push(ContentBlock::ToolResult {
                    tool_use_id: id,
                    content,
                    is_error,
                });
            }
            session.push_tool_results(tool_results);
        }

        Ok(())
    }

    async fn complete_turn(
        &self,
        session: &Session,
    ) -> crate::Result<crate::provider::CompletionResponse> {
        let request = self.build_request(session)?;
        self.provider.complete(request).await
    }

    fn build_request(&self, session: &Session) -> crate::Result<CompletionRequest> {
        let compact = self.provider.compact_prompts();
        let ctx = build_prompt_context(
            session,
            self.provider.model(),
            self.provider.model(),
            &self.skills,
            compact,
        );
        let system = build_system_prompt(&self.prompts, session, &ctx, compact)?;
        let tools = if compact || session.mode == ModeId::Chat {
            vec![]
        } else {
            builtin_tools()
        };

        Ok(CompletionRequest {
            system,
            messages: session.messages.clone(),
            tools,
            max_tokens: 0,
            model: String::new(),
            stream: self.options.stream,
        })
    }

    async fn execute_tool(
        &self,
        session: &Session,
        name: &str,
        input: &serde_json::Value,
    ) -> (String, bool) {
        match name {
            "Skill" => {
                let skill_name = input
                    .get("skill")
                    .or_else(|| input.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.skills.get(skill_name) {
                    Some(skill) => (skill.content.clone(), false),
                    None => (format!("Skill not found: {skill_name}"), true),
                }
            }
            "Read" => {
                let path = input
                    .get("path")
                    .or_else(|| input.get("file_path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let full = resolve_path(&session.working_directory, path);
                match std::fs::read_to_string(&full) {
                    Ok(content) => (content, false),
                    Err(e) => (format!("Failed to read {}: {e}", full.display()), true),
                }
            }
            "Glob" => {
                let pattern = input.get("pattern").and_then(|v| v.as_str()).unwrap_or("*");
                let base = input
                    .get("path")
                    .and_then(|v| v.as_str())
                    .map(|p| resolve_path(&session.working_directory, p))
                    .unwrap_or_else(|| session.working_directory.clone());
                let full_pattern = base.join(pattern);
                match glob::glob(&full_pattern.to_string_lossy()) {
                    Ok(paths) => {
                        let listing: Vec<_> = paths
                            .filter_map(|p| p.ok())
                            .map(|p| p.display().to_string())
                            .take(200)
                            .collect();
                        (listing.join("\n"), false)
                    }
                    Err(e) => (format!("Glob error: {e}"), true),
                }
            }
            "Grep" => {
                let pattern = input.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
                let path = input.get("path").and_then(|v| v.as_str()).unwrap_or(".");
                let full = resolve_path(&session.working_directory, path);
                match grep_simple(&full, pattern) {
                    Ok(matches) => (matches, false),
                    Err(e) => (e, true),
                }
            }
            "Bash" => {
                let command = input.get("command").and_then(|v| v.as_str()).unwrap_or("");
                match run_shell(command, &session.working_directory).await {
                    Ok(output) => (output, false),
                    Err(e) => (e, true),
                }
            }
            "Agent" => {
                let description = input
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sub-agent task");
                let prompt = input.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
                (
                    format!(
                        "Sub-agent '{description}' would run with prompt:\n{prompt}\n\n(Sub-agent execution is available in full desktop mode.)"
                    ),
                    false,
                )
            }
            _ => (
                format!("Tool '{name}' is registered but not yet implemented in this build."),
                true,
            ),
        }
    }
}

fn resolve_path(base: &std::path::Path, path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        p
    } else {
        base.join(p)
    }
}

fn grep_simple(path: &std::path::Path, pattern: &str) -> Result<String, String> {
    let re = regex::Regex::new(pattern).map_err(|e| e.to_string())?;
    let mut results = Vec::new();

    if path.is_file() {
        let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        for (i, line) in content.lines().enumerate() {
            if re.is_match(line) {
                results.push(format!("{}:{}:{}", path.display(), i + 1, line));
            }
        }
    } else if path.is_dir() {
        for entry in walkdir::WalkDir::new(path)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .take(500)
        {
            if let Ok(content) = std::fs::read_to_string(entry.path()) {
                for (i, line) in content.lines().enumerate() {
                    if re.is_match(line) {
                        results.push(format!("{}:{}:{}", entry.path().display(), i + 1, line));
                    }
                }
            }
            if results.len() >= 100 {
                break;
            }
        }
    }

    if results.is_empty() {
        Ok("No matches found.".into())
    } else {
        Ok(results.join("\n"))
    }
}

async fn run_shell(command: &str, cwd: &PathBuf) -> Result<String, String> {
    let output = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .output()
        .await
        .map_err(|e| e.to_string())?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Ok(format!("{stdout}{stderr}"))
}

use async_trait::async_trait;
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_stream::wrappers::UnboundedReceiverStream;

use super::{
    CompletionRequest, CompletionResponse, LlmProvider, ModelInfo, ResponseStream, StreamChunk,
};
use crate::messages::{ContentBlock, Message, Role, ToolDefinition};

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    client: Client,
    api_key: String,
    model: String,
    max_tokens: u32,
    base_url: String,
}

impl AnthropicProvider {
    pub fn new(api_key: impl Into<String>, model: impl Into<String>, max_tokens: u32) -> Self {
        Self {
            client: Client::new(),
            api_key: api_key.into(),
            model: model.into(),
            max_tokens,
            base_url: DEFAULT_BASE_URL.into(),
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    fn headers(&self) -> crate::Result<HeaderMap> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(
            "x-api-key",
            HeaderValue::from_str(&self.api_key)
                .map_err(|e| crate::Error::Provider(e.to_string()))?,
        );
        headers.insert(
            "anthropic-version",
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        Ok(headers)
    }

    fn build_body(&self, request: &CompletionRequest, stream: bool) -> Value {
        let messages = request
            .messages
            .iter()
            .filter_map(anthropic_message)
            .collect::<Vec<_>>();

        let mut body = json!({
            "model": if request.model.is_empty() { &self.model } else { &request.model },
            "max_tokens": if request.max_tokens == 0 { self.max_tokens } else { request.max_tokens },
            "system": request.system,
            "messages": messages,
            "stream": stream,
        });

        if !request.tools.is_empty() {
            body["tools"] = json!(request
                .tools
                .iter()
                .map(|t| json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                }))
                .collect::<Vec<_>>());
        }

        body
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn list_models(&self) -> crate::Result<Vec<ModelInfo>> {
        Ok(vec![
            ModelInfo {
                id: "claude-sonnet-4-6".into(),
                name: "Claude Sonnet 4.6".into(),
                provider: "anthropic".into(),
            },
            ModelInfo {
                id: "claude-opus-4-6".into(),
                name: "Claude Opus 4.6".into(),
                provider: "anthropic".into(),
            },
            ModelInfo {
                id: "claude-haiku-4-5-20251001".into(),
                name: "Claude Haiku 4.5".into(),
                provider: "anthropic".into(),
            },
        ])
    }

    async fn complete(&self, request: CompletionRequest) -> crate::Result<CompletionResponse> {
        let url = format!("{}/messages", self.base_url.trim_end_matches('/'));
        let body = self.build_body(&request, false);
        let response = self
            .client
            .post(&url)
            .headers(self.headers()?)
            .json(&body)
            .send()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(crate::Error::Provider(format!("{status}: {text}")));
        }

        let payload: AnthropicResponse = response
            .json()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        Ok(CompletionResponse {
            message: parse_anthropic_message(&payload.content),
            stop_reason: payload.stop_reason,
            model: payload.model,
            input_tokens: payload.usage.as_ref().map(|u| u.input_tokens),
            output_tokens: payload.usage.as_ref().map(|u| u.output_tokens),
        })
    }

    async fn stream(&self, request: CompletionRequest) -> crate::Result<ResponseStream> {
        let url = format!("{}/messages", self.base_url.trim_end_matches('/'));
        let body = self.build_body(&request, true);
        let response = self
            .client
            .post(&url)
            .headers(self.headers()?)
            .json(&body)
            .send()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(crate::Error::Provider(format!("{status}: {text}")));
        }

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let byte_stream = response.bytes_stream();

        tokio::spawn(async move {
            let mut buffer = String::new();
            let mut current_tool: Option<(String, String)> = None;
            let mut tool_input = String::new();
            let mut text = String::new();
            let mut final_message = Message {
                role: Role::Assistant,
                content: vec![],
                token_in: None,
                token_out: None,
            };
            let mut model = String::new();
            let mut stop_reason = None;
            let mut stream_input_tokens: Option<u32> = None;
            let mut stream_output_tokens: Option<u32> = None;

            let mut stream = std::pin::pin!(byte_stream);
            while let Some(chunk) = stream.next().await {
                let chunk = match chunk {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(StreamChunk::Error(e.to_string()));
                        return;
                    }
                };
                buffer.push_str(&String::from_utf8_lossy(&chunk));

                while let Some(pos) = buffer.find("\n\n") {
                    let event_block = buffer[..pos].to_string();
                    buffer = buffer[pos + 2..].to_string();

                    for line in event_block.lines() {
                        if let Some(data) = line.strip_prefix("data: ") {
                            if data == "[DONE]" {
                                continue;
                            }
                            let Ok(event) = serde_json::from_str::<Value>(data) else {
                                continue;
                            };
                            match event.get("type").and_then(|v| v.as_str()) {
                                Some("message_start") => {
                                    if let Some(m) =
                                        event.pointer("/message/model").and_then(|v| v.as_str())
                                    {
                                        model = m.to_string();
                                    }
                                    if let Some(input) = event
                                        .pointer("/message/usage/input_tokens")
                                        .and_then(|v| v.as_u64())
                                    {
                                        stream_input_tokens = Some(input as u32);
                                    }
                                }
                                Some("content_block_start") => {
                                    if let Some(block) = event.get("content_block") {
                                        if block.get("type").and_then(|v| v.as_str())
                                            == Some("tool_use")
                                        {
                                            let id = block
                                                .get("id")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .to_string();
                                            let name = block
                                                .get("name")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("")
                                                .to_string();
                                            current_tool = Some((id.clone(), name.clone()));
                                            tool_input.clear();
                                            let _ = tx.send(StreamChunk::ToolUseStart { id, name });
                                        }
                                    }
                                }
                                Some("content_block_delta") => {
                                    if let Some(delta) = event.get("delta") {
                                        match delta.get("type").and_then(|v| v.as_str()) {
                                            Some("text_delta") => {
                                                if let Some(t) =
                                                    delta.get("text").and_then(|v| v.as_str())
                                                {
                                                    text.push_str(t);
                                                    let _ =
                                                        tx.send(StreamChunk::TextDelta(t.into()));
                                                }
                                            }
                                            Some("input_json_delta") => {
                                                if let Some(partial) = delta
                                                    .get("partial_json")
                                                    .and_then(|v| v.as_str())
                                                {
                                                    tool_input.push_str(partial);
                                                    let _ = tx.send(StreamChunk::ToolInputDelta(
                                                        partial.into(),
                                                    ));
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                Some("content_block_stop") => {
                                    if let Some((id, name)) = current_tool.take() {
                                        let input: Value =
                                            serde_json::from_str(&tool_input).unwrap_or(json!({}));
                                        final_message.content.push(ContentBlock::ToolUse {
                                            id,
                                            name,
                                            input,
                                        });
                                        tool_input.clear();
                                        let _ = tx.send(StreamChunk::ToolUseEnd);
                                    }
                                }
                                Some("message_delta") => {
                                    stop_reason = event
                                        .pointer("/delta/stop_reason")
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string);
                                    if let Some(output) = event
                                        .pointer("/usage/output_tokens")
                                        .and_then(|v| v.as_u64())
                                    {
                                        stream_output_tokens = Some(output as u32);
                                    }
                                }
                                Some("message_stop") => {
                                    if !text.is_empty() {
                                        final_message
                                            .content
                                            .insert(0, ContentBlock::Text { text: text.clone() });
                                    }
                                    let _ = tx.send(StreamChunk::Done(CompletionResponse {
                                        message: final_message.clone(),
                                        stop_reason: stop_reason.clone(),
                                        model: model.clone(),
                                        input_tokens: stream_input_tokens,
                                        output_tokens: stream_output_tokens,
                                    }));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        });

        Ok(Box::pin(UnboundedReceiverStream::new(rx)))
    }
}

#[derive(Debug, Deserialize)]
struct AnthropicResponse {
    content: Vec<AnthropicContentBlock>,
    model: String,
    stop_reason: Option<String>,
    usage: Option<AnthropicUsage>,
}

#[derive(Debug, Deserialize)]
struct AnthropicUsage {
    input_tokens: u32,
    output_tokens: u32,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicContentBlock {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
}

fn anthropic_message(message: &Message) -> Option<Value> {
    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::System => return None,
    };

    let content: Vec<Value> = message
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } => json!({ "type": "text", "text": text }),
            ContentBlock::ToolUse { id, name, input } => json!({
                "type": "tool_use",
                "id": id,
                "name": name,
                "input": input,
            }),
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => json!({
                "type": "tool_result",
                "tool_use_id": tool_use_id,
                "content": content,
                "is_error": is_error,
            }),
        })
        .collect();

    Some(json!({ "role": role, "content": content }))
}

fn parse_anthropic_message(blocks: &[AnthropicContentBlock]) -> Message {
    let content = blocks
        .iter()
        .map(|block| match block {
            AnthropicContentBlock::Text { text } => ContentBlock::Text { text: text.clone() },
            AnthropicContentBlock::ToolUse { id, name, input } => ContentBlock::ToolUse {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            },
        })
        .collect();

    Message {
        role: Role::Assistant,
        content,
        token_in: None,
        token_out: None,
    }
}

pub fn builtin_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::simple("Read", "Read a file from the filesystem"),
        ToolDefinition::simple("Write", "Write content to a file"),
        ToolDefinition::simple("Edit", "Edit a file by replacing text"),
        ToolDefinition::simple("Bash", "Run a shell command"),
        ToolDefinition::simple("Glob", "Find files by glob pattern"),
        ToolDefinition::simple("Grep", "Search file contents with regex"),
        ToolDefinition::simple("Skill", "Load and execute a skill by name"),
        ToolDefinition::simple("Agent", "Spawn a sub-agent for a complex task"),
    ]
}

pub type SharedProvider = Arc<dyn LlmProvider>;

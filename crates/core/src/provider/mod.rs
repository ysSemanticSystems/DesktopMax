use async_trait::async_trait;
use futures::Stream;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

use crate::messages::{Message, ToolDefinition};

pub mod anthropic;
pub mod factory;
pub mod openai_compat;

#[derive(Debug, Clone)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub provider: String,
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub max_tokens: u32,
    pub model: String,
    pub stream: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub message: Message,
    pub stop_reason: Option<String>,
    pub model: String,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum StreamChunk {
    TextDelta(String),
    ToolUseStart { id: String, name: String },
    ToolInputDelta(String),
    ToolUseEnd,
    Done(CompletionResponse),
    Error(String),
}

pub type ResponseStream = Pin<Box<dyn Stream<Item = StreamChunk> + Send>>;

#[async_trait]
pub trait LlmProvider: Send + Sync {
    fn name(&self) -> &str;
    fn model(&self) -> &str;
    /// Use short system prompts suited to small local context windows.
    fn compact_prompts(&self) -> bool {
        false
    }
    async fn list_models(&self) -> crate::Result<Vec<ModelInfo>>;
    async fn complete(&self, request: CompletionRequest) -> crate::Result<CompletionResponse>;
    async fn stream(&self, request: CompletionRequest) -> crate::Result<ResponseStream>;
}

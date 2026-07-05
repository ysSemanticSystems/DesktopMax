use async_trait::async_trait;
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_stream::wrappers::UnboundedReceiverStream;

use super::{
    CompletionRequest, CompletionResponse, LlmProvider, ModelInfo, ResponseStream, StreamChunk,
};
use crate::messages::{Message, Role};

/// OpenAI-compatible provider for LM Studio, Ollama, vLLM, etc.
pub struct OpenAiCompatibleProvider {
    client: Client,
    api_key: String,
    model: String,
    max_tokens: u32,
    base_url: String,
    provider_label: String,
}

impl OpenAiCompatibleProvider {
    pub fn lmstudio(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
        max_tokens: u32,
    ) -> Self {
        Self {
            client: Client::new(),
            api_key: api_key.into(),
            model: model.into(),
            max_tokens,
            base_url: base_url.into(),
            provider_label: "lmstudio".into(),
        }
    }

    fn headers(&self) -> crate::Result<HeaderMap> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if !self.api_key.is_empty() {
            headers.insert(
                AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {}", self.api_key))
                    .map_err(|e| crate::Error::Provider(e.to_string()))?,
            );
        }
        Ok(headers)
    }

    fn build_messages(&self, request: &CompletionRequest) -> Vec<Value> {
        let mut messages = vec![json!({
            "role": "system",
            "content": request.system,
        })];

        for message in &request.messages {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::System => "system",
            };

            let text = message.text();
            if !text.is_empty() {
                messages.push(json!({ "role": role, "content": text }));
            }

            for (_, name, input) in message.tool_uses() {
                messages.push(json!({
                    "role": "assistant",
                    "tool_calls": [{
                        "id": uuid::Uuid::new_v4().to_string(),
                        "type": "function",
                        "function": {
                            "name": name,
                            "arguments": input.to_string(),
                        }
                    }]
                }));
            }
        }

        messages
    }

    async fn resolve_model(&self, requested: &str) -> crate::Result<String> {
        if !requested.is_empty() {
            return Ok(requested.to_string());
        }
        if !self.model.is_empty() {
            return Ok(self.model.clone());
        }
        let models = self.list_models().await?;
        models
            .first()
            .map(|m| m.id.clone())
            .ok_or_else(|| crate::Error::Provider("no models loaded in LM Studio".into()))
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &str {
        &self.provider_label
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn list_models(&self) -> crate::Result<Vec<ModelInfo>> {
        let url = format!("{}/models", self.base_url.trim_end_matches('/'));
        let response = self
            .client
            .get(&url)
            .headers(self.headers()?)
            .send()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(crate::Error::Provider(format!("{status}: {text}")));
        }

        let payload: OpenAiModelsResponse = response
            .json()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        Ok(payload
            .data
            .into_iter()
            .map(|m| ModelInfo {
                id: m.id.clone(),
                name: m.id,
                provider: self.provider_label.clone(),
            })
            .collect())
    }

    async fn complete(&self, request: CompletionRequest) -> crate::Result<CompletionResponse> {
        let model = self.resolve_model(&request.model).await?;
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let body = json!({
            "model": model,
            "messages": self.build_messages(&request),
            "max_tokens": if request.max_tokens == 0 { self.max_tokens } else { request.max_tokens },
            "stream": false,
        });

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

        let payload: OpenAiChatResponse = response
            .json()
            .await
            .map_err(|e| crate::Error::Provider(e.to_string()))?;

        let choice = payload
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| crate::Error::Provider("empty response".into()))?;

        Ok(CompletionResponse {
            message: Message::assistant_text(choice.message.content.unwrap_or_default()),
            stop_reason: choice.finish_reason,
            model: payload.model,
            input_tokens: payload.usage.as_ref().map(|u| u.prompt_tokens),
            output_tokens: payload.usage.as_ref().map(|u| u.completion_tokens),
        })
    }

    async fn stream(&self, request: CompletionRequest) -> crate::Result<ResponseStream> {
        let model = self.resolve_model(&request.model).await?;
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let body = json!({
            "model": model.clone(),
            "messages": self.build_messages(&request),
            "max_tokens": if request.max_tokens == 0 { self.max_tokens } else { request.max_tokens },
            "stream": true,
        });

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
            let mut text = String::new();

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

                while let Some(pos) = buffer.find('\n') {
                    let line = buffer[..pos].trim().to_string();
                    buffer = buffer[pos + 1..].to_string();
                    if let Some(data) = line.strip_prefix("data: ") {
                        if data == "[DONE]" {
                            let _ = tx.send(StreamChunk::Done(CompletionResponse {
                                message: Message::assistant_text(text.clone()),
                                stop_reason: Some("stop".into()),
                                model: model.clone(),
                                input_tokens: None,
                                output_tokens: None,
                            }));
                            return;
                        }
                        if let Ok(event) = serde_json::from_str::<OpenAiStreamChunk>(data) {
                            if let Some(delta) = event
                                .choices
                                .and_then(|c| c.into_iter().next())
                                .and_then(|c| c.delta)
                                .and_then(|d| d.content)
                            {
                                text.push_str(&delta);
                                let _ = tx.send(StreamChunk::TextDelta(delta));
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
struct OpenAiModelsResponse {
    data: Vec<OpenAiModelEntry>,
}

#[derive(Debug, Deserialize)]
struct OpenAiModelEntry {
    id: String,
}

#[derive(Debug, Deserialize)]
struct OpenAiChatResponse {
    model: String,
    choices: Vec<OpenAiChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamChunk {
    choices: Option<Vec<OpenAiStreamChoice>>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamChoice {
    delta: Option<OpenAiStreamDelta>,
}

#[derive(Debug, Deserialize)]
struct OpenAiStreamDelta {
    content: Option<String>,
}

pub type SharedProvider = Arc<dyn LlmProvider>;

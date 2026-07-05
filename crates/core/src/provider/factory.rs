use std::sync::Arc;
use std::time::Duration;

use crate::config::{AppConfig, ProviderKind};
use crate::provider::anthropic::AnthropicProvider;
use crate::provider::openai_compat::OpenAiCompatibleProvider;
use crate::provider::LlmProvider;
use reqwest::Client;

fn probe_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// No request timeout — local models can spend minutes processing the prompt
/// before the first token arrives.
fn inference_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| Client::new())
}

pub fn from_config(config: &AppConfig) -> crate::Result<Arc<dyn LlmProvider>> {
    match config.provider.kind {
        ProviderKind::Anthropic => {
            if config.anthropic.api_key.is_empty() {
                return Err(crate::Error::Config(
                    "Anthropic API key not set. Set DESKTOPMAX_ANTHROPIC_API_KEY or anthropic.api_key in config.".into(),
                ));
            }
            let mut provider = AnthropicProvider::new(
                &config.anthropic.api_key,
                &config.anthropic.model,
                config.anthropic.max_tokens,
            );
            if let Some(base) = &config.anthropic.base_url {
                provider = provider.with_base_url(base);
            }
            Ok(Arc::new(provider))
        }
        ProviderKind::Lmstudio => {
            let provider = OpenAiCompatibleProvider::lmstudio_with_client(
                inference_client(),
                &config.lmstudio.base_url,
                &config.lmstudio.api_key,
                &config.lmstudio.model,
                config.lmstudio.max_tokens,
                config.lmstudio.compact_prompts,
            );
            Ok(Arc::new(provider))
        }
    }
}

/// Fast connectivity check — single short HTTP round-trip for local servers.
pub async fn health_check(config: &AppConfig) -> crate::Result<String> {
    match config.provider.kind {
        ProviderKind::Lmstudio => {
            let url = format!(
                "{}/models",
                config.lmstudio.base_url.trim_end_matches('/')
            );
            let client = probe_client();
            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|e| crate::Error::Provider(format!("LM Studio unreachable: {e}")))?;
            if !response.status().is_success() {
                return Err(crate::Error::Provider(format!(
                    "LM Studio returned {}",
                    response.status()
                )));
            }
            let body: serde_json::Value = response
                .json()
                .await
                .map_err(|e| crate::Error::Provider(e.to_string()))?;
            let count = body
                .get("data")
                .and_then(|d| d.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            let model = if config.lmstudio.model.is_empty() {
                "auto".into()
            } else {
                config.lmstudio.model.clone()
            };
            Ok(format!(
                "Connected to LM Studio. {count} model(s) loaded{}.",
                if model == "auto" {
                    String::new()
                } else {
                    format!(" ({model})")
                }
            ))
        }
        ProviderKind::Anthropic => {
            let provider = from_config(config)?;
            Ok(format!(
                "Connected to Claude ({}).",
                provider.model()
            ))
        }
    }
}

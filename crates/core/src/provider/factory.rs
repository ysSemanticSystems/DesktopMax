use std::sync::Arc;

use crate::config::{AppConfig, ProviderKind};
use crate::provider::anthropic::AnthropicProvider;
use crate::provider::openai_compat::OpenAiCompatibleProvider;
use crate::provider::LlmProvider;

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
            let provider = OpenAiCompatibleProvider::lmstudio(
                &config.lmstudio.base_url,
                &config.lmstudio.api_key,
                &config.lmstudio.model,
                config.lmstudio.max_tokens,
            );
            Ok(Arc::new(provider))
        }
    }
}

pub async fn health_check(config: &AppConfig) -> crate::Result<String> {
    let provider = from_config(config)?;
    let models = provider.list_models().await?;
    Ok(format!(
        "Connected to {} ({}). {} model(s) available.",
        provider.name(),
        provider.model(),
        models.len()
    ))
}

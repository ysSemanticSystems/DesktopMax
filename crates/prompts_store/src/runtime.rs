use std::collections::HashMap;
use std::sync::Arc;

use desktopmax_core::prompts::{PromptBundle, PromptContext, PromptRegistry};
use desktopmax_core::ModeId;
use uuid::Uuid;

use crate::error::{PromptsError, Result};
use crate::import::import_vendored;
use crate::store::PromptStore;
use crate::types::PromptsSettings;

pub struct PromptStoreRuntime {
    store: Arc<PromptStore>,
    settings: PromptsSettings,
}

impl PromptStoreRuntime {
    pub async fn connect(settings: PromptsSettings) -> Result<Self> {
        let store = Arc::new(PromptStore::connect(&settings).await?);
        let rt = Self { store, settings };
        if rt.settings.auto_import_vendored {
            if let Err(e) = import_vendored(&rt.store).await {
                tracing::warn!("vendored prompt import: {e}");
            }
        }
        Ok(rt)
    }

    pub fn store(&self) -> &PromptStore {
        &self.store
    }

    /// Resolve system prompt: custom version override, else registry default for session mode.
    pub async fn resolve_for_session(
        &self,
        registry: &PromptRegistry,
        mode: ModeId,
        ctx: &PromptContext,
        compact: bool,
        system_prompt_version_id: Option<Uuid>,
        variable_values: &HashMap<String, String>,
    ) -> Result<PromptBundle> {
        if let Some(version_id) = system_prompt_version_id {
            let version = self.store.get_version(version_id).await?;
            let prompt = self.store.get_prompt(version.prompt_id).await?;
            let body = self
                .store
                .resolve_version_body(version_id, variable_values)
                .await?;
            return Ok(PromptBundle {
                mode,
                name: prompt.title,
                description: prompt.slug,
                system_prompt: inject_runtime_context(&body, ctx),
            });
        }

        let bundle = if compact {
            registry
                .build_compact(mode, ctx)
                .map_err(|e| PromptsError::Other(anyhow::anyhow!("{e}")))?
        } else {
            registry
                .build(mode, ctx)
                .map_err(|e| PromptsError::Other(anyhow::anyhow!("{e}")))?
        };
        Ok(bundle)
    }
}

fn inject_runtime_context(body: &str, ctx: &PromptContext) -> String {
    let mut result = body.to_string();
    if let Some(memory) = &ctx.memory_summary {
        if !memory.is_empty() {
            result.push_str("\n\n");
            result.push_str(memory);
        }
    }
    if let Some(knowledge) = &ctx.knowledge_summary {
        if !knowledge.is_empty() {
            result.push_str("\n\n");
            result.push_str(knowledge);
        }
    }
    if let Some(skills) = &ctx.skills_summary {
        if !skills.is_empty() {
            result.push_str("\n\nAvailable slash commands: ");
            result.push_str(skills);
        }
    }
    result.push_str("\n\n");
    result.push_str(&format!(
        "Environment: {} | Model: {} | Date: {}",
        ctx.working_directory, ctx.model_name, ctx.current_date
    ));
    result
}

pub fn settings_from_config(section: &desktopmax_core::PromptsSection) -> PromptsSettings {
    PromptsSettings {
        enabled: section.enabled,
        database_path: section.database_path.clone(),
        auto_import_vendored: section.auto_import_vendored,
    }
}

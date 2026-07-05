use std::sync::Arc;

use desktopmax_core::config::MemorySection;
use desktopmax_core::messages::Message;
use desktopmax_core::provider::LlmProvider;
use desktopmax_core::session::Session;
use desktopmax_core::Result;
use tracing::warn;
use uuid::Uuid;

use crate::consolidate::{format_resolution_prompt, MemoryConsolidator};
use crate::extract::run_extraction;
use crate::retrieve::MemoryRetriever;
use crate::store::MemoryStore;
use crate::types::MemorySettings;

pub fn settings_from_config(section: &MemorySection) -> MemorySettings {
    MemorySettings {
        enabled: section.enabled,
        database_url: section.database_url.clone(),
        extract_after_turn: section.extract_after_turn,
        inject_into_prompt: section.inject_into_prompt,
        max_injected_facts: section.max_injected_facts,
        max_injected_episodes: section.max_injected_episodes,
        user_external_id: section.user_external_id.clone(),
        embedding_dimensions: section.embedding_dimensions,
        consolidate_after_extract: section.consolidate_after_extract,
        duplicate_similarity_threshold: section.duplicate_similarity_threshold,
        require_approval: section.require_approval,
    }
}

pub struct MemoryRuntime {
    store: MemoryStore,
    settings: MemorySettings,
    user_id: Uuid,
}

impl MemoryRuntime {
    pub async fn connect(settings: &MemorySettings) -> Result<Self> {
        let store = MemoryStore::connect(settings).await?;
        let user_id = store.ensure_user().await?;
        Ok(Self {
            store,
            settings: settings.clone(),
            user_id,
        })
    }

    pub fn store(&self) -> &MemoryStore {
        &self.store
    }

    pub async fn ensure_conversation(&self, session: &mut Session) -> Result<()> {
        if session.db_user_id.is_none() {
            session.db_user_id = Some(self.user_id);
        }
        if session.db_conversation_id.is_some() {
            return Ok(());
        }
        let conv = self
            .store
            .create_conversation(
                self.user_id,
                session.title.as_deref(),
                session.mode.as_str(),
                &session.working_directory.display().to_string(),
            )
            .await?;
        session.db_conversation_id = Some(conv.id);
        Ok(())
    }

    pub async fn prepare_turn(&self, session: &mut Session, user_input: &str) -> Result<()> {
        if !self.settings.inject_into_prompt {
            return Ok(());
        }
        let ctx =
            MemoryRetriever::build_context(&self.store, self.user_id, user_input, &self.settings)
                .await?;
        let pending = if self.settings.require_approval {
            vec![]
        } else {
            MemoryConsolidator::list_pending_resolutions(&self.store, self.user_id).await?
        };
        let resolution_block = format_resolution_prompt(&pending);

        let mut combined = String::new();
        if !ctx.is_empty() {
            combined.push_str(&ctx.formatted);
        }
        if !resolution_block.is_empty() {
            combined.push_str(&resolution_block);
        }
        if !combined.is_empty() {
            session.memory_context = Some(combined);
        }
        Ok(())
    }

    pub async fn persist_message(
        &self,
        session: &Session,
        message: &Message,
    ) -> Result<Option<Uuid>> {
        let Some(conversation_id) = session.db_conversation_id else {
            return Ok(None);
        };
        let id = self.store.append_message(conversation_id, message).await?;
        if let Some(title) = &session.title {
            let _ = self
                .store
                .touch_conversation(conversation_id, Some(title))
                .await;
        }
        Ok(Some(id))
    }

    pub fn spawn_extraction(
        &self,
        provider: Arc<dyn LlmProvider>,
        conversation_id: Uuid,
        source_message_id: Option<Uuid>,
    ) {
        if !self.settings.extract_after_turn {
            return;
        }
        let store = self.store.clone_inner();
        let user_id = self.user_id;
        let settings = self.settings.clone();
        let provider = provider;
        tokio::spawn(async move {
            let queued = match run_extraction(
                &store,
                provider.clone(),
                user_id,
                conversation_id,
                source_message_id,
                settings.require_approval,
            )
            .await
            {
                Ok(n) => n,
                Err(e) => {
                    warn!("background memory extraction failed: {e}");
                    return;
                }
            };

            if !settings.require_approval && settings.consolidate_after_extract {
                if let Err(e) = MemoryConsolidator::consolidate(&store, user_id, &settings).await {
                    warn!("memory consolidation failed: {e}");
                }
            }

            let _ = queued;
        });
    }

    pub async fn run_consolidation(&self) -> Result<crate::types::ConsolidationResult> {
        MemoryConsolidator::consolidate(&self.store, self.user_id, &self.settings).await
    }
}

// Internal clone helper — MemoryStore is not Clone, re-export pool access
impl MemoryStore {
    pub(crate) fn clone_inner(&self) -> MemoryStore {
        MemoryStore {
            pool: self.pool.clone(),
            settings: self.settings.clone(),
        }
    }
}

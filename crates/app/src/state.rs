use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use desktopmax_conversations::{settings_from_config, ConversationRuntime, EventBus};
use desktopmax_core::provider::factory;
use desktopmax_core::session::build_prompt_context;
use desktopmax_core::{Agent, AppConfig, PromptRegistry, Session, SkillRegistry};
use desktopmax_knowledge::KnowledgeRuntime;
use desktopmax_memory::{settings_from_config as memory_settings_from_config, MemoryRuntime};
use desktopmax_prompts_store::{
    settings_from_config as prompts_settings_from_config, PromptStoreRuntime,
};
use uuid::Uuid;

pub struct AppState {
    pub config: AppConfig,
    pub session: Session,
    pub agent: Option<Arc<Agent>>,
    pub active_conversation_id: Option<Uuid>,
    pub generation_cancel: Arc<AtomicBool>,
    prompts: PromptRegistry,
    skills: SkillRegistry,
    memory: Option<Arc<MemoryRuntime>>,
    knowledge: Option<Arc<tokio::sync::Mutex<KnowledgeRuntime>>>,
    conversations: Option<Arc<ConversationRuntime>>,
    prompts_store: Option<Arc<PromptStoreRuntime>>,
    events: Arc<EventBus>,
}

impl AppState {
    pub fn new(config: AppConfig, session: Session, events: Arc<EventBus>) -> Self {
        let prompts = PromptRegistry::discover().expect("prompt registry");
        let skills = SkillRegistry::discover().expect("skill registry");
        let mut state = Self {
            config,
            session,
            agent: None,
            active_conversation_id: None,
            generation_cancel: Arc::new(AtomicBool::new(false)),
            prompts,
            skills,
            memory: None,
            knowledge: None,
            conversations: None,
            prompts_store: None,
            events,
        };
        let _ = state.reload_agent();
        state
    }

    pub fn reload_agent(&mut self) -> desktopmax_core::Result<()> {
        let provider = factory::from_config(&self.config)?;
        let agent = Agent::from_parts(
            provider,
            self.prompts.clone_registry(),
            self.skills.clone_registry(),
        )?;
        self.agent = Some(Arc::new(agent));
        Ok(())
    }

    pub fn clear_memory(&mut self) {
        self.memory = None;
    }

    pub fn clear_knowledge(&mut self) {
        self.knowledge = None;
    }

    pub fn clear_conversations(&mut self) {
        self.conversations = None;
        self.active_conversation_id = None;
    }

    #[allow(dead_code)]
    pub fn clear_prompts_store(&mut self) {
        self.prompts_store = None;
    }

    #[allow(dead_code)]
    pub fn prompts_registry(&self) -> &PromptRegistry {
        &self.prompts
    }

    pub async fn prompts_store(
        &mut self,
    ) -> desktopmax_core::Result<Option<Arc<PromptStoreRuntime>>> {
        if !self.config.prompts.enabled {
            self.prompts_store = None;
            return Ok(None);
        }
        if self.prompts_store.is_none() {
            let settings = prompts_settings_from_config(&self.config.prompts);
            let rt = PromptStoreRuntime::connect(settings)
                .await
                .map_err(|e| desktopmax_core::Error::Other(anyhow::anyhow!("{e}")))?;
            self.prompts_store = Some(Arc::new(rt));
        }
        Ok(self.prompts_store.clone())
    }

    pub async fn conversations(
        &mut self,
    ) -> desktopmax_core::Result<Option<Arc<ConversationRuntime>>> {
        if !self.config.conversations.enabled {
            self.conversations = None;
            return Ok(None);
        }
        if self.conversations.is_none() {
            let settings = settings_from_config(&self.config.conversations);
            let rt = ConversationRuntime::connect(&settings, self.events.clone())
                .await
                .map_err(|e| desktopmax_core::Error::Other(anyhow::anyhow!("{e}")))?;
            self.conversations = Some(Arc::new(rt));
        }
        Ok(self.conversations.clone())
    }

    #[allow(dead_code)]
    pub fn event_bus(&self) -> &EventBus {
        &self.events
    }

    pub async fn memory(&mut self) -> desktopmax_core::Result<Option<Arc<MemoryRuntime>>> {
        if !self.config.memory.enabled {
            self.memory = None;
            return Ok(None);
        }
        if self.memory.is_none() {
            let settings = memory_settings_from_config(&self.config.memory);
            let rt = MemoryRuntime::connect(&settings).await?;
            self.memory = Some(Arc::new(rt));
        }
        Ok(self.memory.clone())
    }

    pub async fn knowledge(
        &mut self,
    ) -> desktopmax_core::Result<Option<Arc<tokio::sync::Mutex<KnowledgeRuntime>>>> {
        if !self.config.knowledge.enabled {
            self.knowledge = None;
            return Ok(None);
        }
        if self.knowledge.is_none() {
            let rt = KnowledgeRuntime::from_config(&self.config.knowledge);
            rt.apply_config_defaults(&mut self.session).await;
            self.knowledge = Some(Arc::new(tokio::sync::Mutex::new(rt)));
        }
        Ok(self.knowledge.clone())
    }

    pub async fn ensure_memory_session(&mut self) -> desktopmax_core::Result<()> {
        if let Some(mem) = self.memory().await? {
            mem.ensure_conversation(&mut self.session).await?;
        }
        Ok(())
    }

    /// Resolve `session.custom_system_prompt` from prompts_store when a version override is set.
    pub async fn resolve_custom_system_prompt(&mut self) -> desktopmax_core::Result<()> {
        let Some(version_id) = self.session.system_prompt_version_id else {
            self.session.custom_system_prompt = None;
            return Ok(());
        };
        let Some(rt) = self.prompts_store().await? else {
            self.session.custom_system_prompt = None;
            return Ok(());
        };
        let Some(agent) = &self.agent else {
            return Ok(());
        };
        let compact = agent.provider_handle().compact_prompts();
        let ctx = build_prompt_context(
            &self.session,
            agent.provider_handle().model(),
            agent.provider_handle().model(),
            agent.skills(),
            compact,
        );
        let bundle = rt
            .resolve_for_session(
                &self.prompts,
                self.session.mode,
                &ctx,
                compact,
                Some(version_id),
                &HashMap::new(),
            )
            .await
            .map_err(|e| desktopmax_core::Error::Other(anyhow::anyhow!("{e}")))?;
        self.session.custom_system_prompt = Some(bundle.system_prompt);
        Ok(())
    }
}

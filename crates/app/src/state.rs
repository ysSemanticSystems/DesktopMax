use std::sync::Arc;

use desktopmax_core::provider::factory;
use desktopmax_core::{Agent, AppConfig, PromptRegistry, Session, SkillRegistry};
use desktopmax_knowledge::KnowledgeRuntime;
use desktopmax_memory::{settings_from_config, MemoryRuntime};

pub struct AppState {
    pub config: AppConfig,
    pub session: Session,
    pub agent: Option<Arc<Agent>>,
    prompts: PromptRegistry,
    skills: SkillRegistry,
    memory: Option<Arc<MemoryRuntime>>,
    knowledge: Option<Arc<tokio::sync::Mutex<KnowledgeRuntime>>>,
}

impl AppState {
    pub fn new(config: AppConfig, session: Session) -> Self {
        let prompts = PromptRegistry::discover().expect("prompt registry");
        let skills = SkillRegistry::discover().expect("skill registry");
        let mut state = Self {
            config,
            session,
            agent: None,
            prompts,
            skills,
            memory: None,
            knowledge: None,
        };
        let _ = state.reload_agent();
        state
    }

    pub fn reload_agent(&mut self) -> desktopmax_core::Result<()> {
        let provider = factory::from_config(&self.config)?;
        let agent = Agent::from_parts(provider, self.prompts.clone_registry(), self.skills.clone_registry())?;
        self.agent = Some(Arc::new(agent));
        Ok(())
    }

    pub fn clear_memory(&mut self) {
        self.memory = None;
    }

    pub fn clear_knowledge(&mut self) {
        self.knowledge = None;
    }

    pub async fn memory(&mut self) -> desktopmax_core::Result<Option<Arc<MemoryRuntime>>> {
        if !self.config.memory.enabled {
            self.memory = None;
            return Ok(None);
        }
        if self.memory.is_none() {
            let settings = settings_from_config(&self.config.memory);
            let rt = MemoryRuntime::connect(&settings).await?;
            self.memory = Some(Arc::new(rt));
        }
        Ok(self.memory.clone())
    }

    pub async fn knowledge(&mut self) -> desktopmax_core::Result<Option<Arc<tokio::sync::Mutex<KnowledgeRuntime>>>> {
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
}

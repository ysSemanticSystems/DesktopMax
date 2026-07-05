use std::collections::HashMap;
use std::sync::Arc;

use desktopmax_core::config::KnowledgeSection;
use tracing::warn;

use crate::source::KnowledgeSource;
use crate::types::KnowledgeSettings;
use crate::yrt::YrtKnowledgeSource;

pub struct KnowledgeRegistry {
    sources: HashMap<String, Arc<dyn KnowledgeSource>>,
    source_configs: HashMap<String, desktopmax_core::config::KnowledgeSourceEntry>,
}

impl KnowledgeRegistry {
    pub fn from_config(section: &KnowledgeSection) -> Self {
        let mut sources: HashMap<String, Arc<dyn KnowledgeSource>> = HashMap::new();
        let mut source_configs = HashMap::new();

        for entry in &section.sources {
            if !entry.enabled {
                continue;
            }
            let source: Arc<dyn KnowledgeSource> = match entry.source_type.as_str() {
                "yrt" | "youtube-recordings" => Arc::new(YrtKnowledgeSource::new(entry.clone())),
                other => {
                    warn!(
                        "unknown knowledge source type '{other}' for id {}",
                        entry.id
                    );
                    continue;
                }
            };
            source_configs.insert(entry.id.clone(), entry.clone());
            sources.insert(entry.id.clone(), source);
        }

        Self {
            sources,
            source_configs,
        }
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn KnowledgeSource>> {
        self.sources.get(id).cloned()
    }

    pub fn list_ids(&self) -> Vec<String> {
        self.sources.keys().cloned().collect()
    }

    pub fn config(&self, id: &str) -> Option<&desktopmax_core::config::KnowledgeSourceEntry> {
        self.source_configs.get(id)
    }

    pub fn sources(&self) -> impl Iterator<Item = Arc<dyn KnowledgeSource>> + '_ {
        self.sources.values().cloned()
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
}

pub fn settings_from_config(section: &KnowledgeSection) -> KnowledgeSettings {
    KnowledgeSettings {
        enabled: section.enabled,
        inject_into_prompt: section.inject_into_prompt,
        max_chunks_per_source: section.max_chunks_per_source,
        max_total_prompt_chars: section.max_total_prompt_chars,
        auto_retrieve: section.auto_retrieve,
        show_citations_in_ui: section.show_citations_in_ui,
    }
}

pub mod bootstrap;
pub mod consolidate;
pub mod extract;
pub mod retrieve;
pub mod runtime;
pub mod store;
pub mod types;

pub use bootstrap::ensure_memory_stack;
pub use consolidate::{format_resolution_prompt, MemoryConsolidator};
pub use extract::MemoryExtractor;
pub use retrieve::MemoryRetriever;
pub use runtime::{settings_from_config, MemoryRuntime};
pub use store::MemoryStore;
pub use types::{
    ConversationRecord, MemoryCategory, MemoryContext, MemoryFactRecord, MemorySettings,
};

use desktopmax_core::Result;

pub async fn connect(settings: &MemorySettings) -> Result<MemoryStore> {
    MemoryStore::connect(settings).await
}

pub async fn health_check(database_url: &str) -> Result<String> {
    MemoryStore::health_check(database_url).await
}

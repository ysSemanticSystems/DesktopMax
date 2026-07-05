pub mod crypto;
pub mod embedding;
pub mod error;
pub mod events;
pub mod export;
pub mod runtime;
pub mod store;
pub mod types;

pub use crypto::{CryptoContext, CryptoMetaRow};
pub use embedding::{blob_to_vec, cosine_similarity, vec_to_blob, EmbeddingProvider};
pub use error::{ConversationsError, Result};
pub use events::{ConversationEvent, EventBus};
pub use export::{chatml_line_valid, export_conversation};
pub use runtime::{settings_from_config, ConversationRuntime};
pub use store::ConversationStore;
pub use types::{
    AppendMessageInput, ConversationRecord, ConversationWithPath, ConversationsSettings,
    CreateConversationInput, ExportFormat, ForkMessageInput, ForkPoint, ForkSibling, MessageRecord,
    SearchHit, SemanticSearchHit, UpdateConversationMetaInput,
};

/// Re-export for composition-root event timestamps.
pub use chrono;

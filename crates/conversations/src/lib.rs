pub mod crypto;
pub mod error;
pub mod embedding;
pub mod events;
pub mod export;
pub mod runtime;
pub mod store;
pub mod types;

pub use crypto::{CryptoContext, CryptoMetaRow};
pub use error::{ConversationsError, Result};
pub use embedding::{blob_to_vec, cosine_similarity, vec_to_blob, EmbeddingProvider};
pub use events::{ConversationEvent, EventBus};
pub use export::{export_conversation, chatml_line_valid};
pub use runtime::{settings_from_config, ConversationRuntime};
pub use store::ConversationStore;
pub use types::{
    AppendMessageInput, ConversationRecord, ConversationWithPath, ConversationsSettings,
    CreateConversationInput, ExportFormat, ForkMessageInput, ForkPoint, ForkSibling,
    MessageRecord, SearchHit,
    SemanticSearchHit, UpdateConversationMetaInput,
};

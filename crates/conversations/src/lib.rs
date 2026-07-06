pub mod crypto;
pub mod embedding;
pub mod error;
pub mod events;
pub mod export;
pub mod feedback;
pub mod runtime;
pub mod store;
pub mod types;

pub use crypto::{CryptoContext, CryptoMetaRow};
pub use embedding::{blob_to_vec, cosine_similarity, vec_to_blob, EmbeddingProvider};
pub use error::{ConversationsError, Result};
pub use events::{ConversationEvent, EventBus};
pub use export::{chatml_line_valid, export_conversation};
pub use feedback::{
    dpo_line, format_message_chain_prompt, is_negative_feedback, is_positive_feedback, kto_line,
    merge_label_counts, rating_to_kto_label, sft_line, validate_dpo_line, validate_kto_line,
    validate_sft_line,
};
pub use runtime::{settings_from_config, ConversationRuntime};
pub use store::ConversationStore;
pub use types::{
    AppendMessageInput, ConversationRecord, ConversationWithPath, ConversationsSettings,
    CreateConversationInput, ExportFormat, FeedbackAnalytics, FeedbackExportFormat,
    FeedbackLabelCounts, FeedbackLabels, FeedbackRecord, FeedbackTargetKind, ForkMessageInput,
    ForkPoint, ForkSibling, MessageRecord, ModelFeedbackStats, PreferencePairRecord,
    PromptFeedbackStats, RecordFeedbackInput, SearchHit, SemanticSearchHit,
    UpdateConversationMetaInput,
};

/// Re-export for composition-root event timestamps.
pub use chrono;

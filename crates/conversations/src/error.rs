use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConversationsError {
    #[error("conversations database error at {path}: {source} (set DESKTOPMAX_CONVERSATIONS_DB or check DESKTOPMAX_CONVERSATIONS_ENABLED)")]
    Database {
        path: String,
        #[source]
        source: sqlx::Error,
    },
    #[error("conversation not found: {0}")]
    NotFound(uuid::Uuid),
    #[error("message not found: {0}")]
    MessageNotFound(uuid::Uuid),
    #[error("encryption error: {0}")]
    Crypto(String),
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

pub type Result<T> = std::result::Result<T, ConversationsError>;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, PromptsError>;

#[derive(Debug, Error)]
pub enum PromptsError {
    #[error("prompt not found: {0}")]
    NotFound(String),
    #[error("prompt slug already exists: {0}")]
    SlugExists(String),
    #[error("vendored prompts are read-only: {0}")]
    VendoredReadOnly(String),
    #[error("variable error: {0}")]
    Variable(String),
    #[error("database error at {path}: {source}")]
    Database {
        path: String,
        #[source]
        source: sqlx::Error,
    },
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

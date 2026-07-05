use async_trait::async_trait;

use crate::types::{HealthStatus, KnowledgeScope, RetrieveRequest, RetrieveResponse, SourceHealth};

#[async_trait]
pub trait KnowledgeSource: Send + Sync {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    fn manage_url(&self) -> Option<String> {
        None
    }

    async fn health(&self) -> desktopmax_core::Result<SourceHealth>;
    async fn list_scopes(&self) -> desktopmax_core::Result<Vec<KnowledgeScope>>;
    async fn retrieve(&self, request: RetrieveRequest)
        -> desktopmax_core::Result<RetrieveResponse>;
}

pub fn unreachable_health(err: impl std::fmt::Display) -> SourceHealth {
    SourceHealth {
        status: HealthStatus::Unreachable,
        message: err.to_string(),
        latency_ms: None,
    }
}

pub fn healthy_health(latency_ms: u64) -> SourceHealth {
    SourceHealth {
        status: HealthStatus::Healthy,
        message: "Connected".into(),
        latency_ms: Some(latency_ms),
    }
}

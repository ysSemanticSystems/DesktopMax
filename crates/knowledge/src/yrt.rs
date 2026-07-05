use std::time::Instant;

use async_trait::async_trait;
use desktopmax_core::config::KnowledgeSourceEntry;
use desktopmax_core::Error;
use serde::Deserialize;

use crate::format::{build_prompt_block, map_yrt_results};
use crate::source::{healthy_health, unreachable_health, KnowledgeSource};
use crate::types::{
    KnowledgeScope, RetrieveRequest, RetrieveResponse, SourceHealth,
};

const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8787";

pub struct YrtKnowledgeSource {
    config: KnowledgeSourceEntry,
    client: reqwest::Client,
}

impl YrtKnowledgeSource {
    pub fn new(config: KnowledgeSourceEntry) -> Self {
        Self {
            config,
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    fn base_url(&self) -> &str {
        if self.config.base_url.is_empty() {
            DEFAULT_BASE_URL
        } else {
            &self.config.base_url
        }
    }

    async fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> desktopmax_core::Result<T> {
        let url = format!("{}{}", self.base_url().trim_end_matches('/'), path);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("YRT request failed ({url}): {e}")))?;
        if !resp.status().is_success() {
            return Err(Error::Other(anyhow::anyhow!(
                "YRT returned {} for {url}",
                resp.status()
            )));
        }
        resp.json()
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("YRT JSON parse failed: {e}")))
    }
}

#[derive(Debug, Deserialize)]
struct YrtHealth {
    status: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YrtProject {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
}

#[async_trait]
impl KnowledgeSource for YrtKnowledgeSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn display_name(&self) -> &str {
        if self.config.display_name.is_empty() {
            "YouTube Recordings"
        } else {
            &self.config.display_name
        }
    }

    fn manage_url(&self) -> Option<String> {
        Some(self.base_url().to_string())
    }

    async fn health(&self) -> desktopmax_core::Result<SourceHealth> {
        let start = Instant::now();
        let url = format!("{}/api/health", self.base_url().trim_end_matches('/'));
        match self.client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let latency = start.elapsed().as_millis() as u64;
                match resp.json::<YrtHealth>().await {
                    Ok(body) => {
                        let msg = body
                            .message
                            .or(body.status)
                            .unwrap_or_else(|| "ok".into());
                        let mut h = healthy_health(latency);
                        h.message = msg;
                        Ok(h)
                    }
                    Err(_) => Ok(healthy_health(latency)),
                }
            }
            Ok(resp) => Ok(unreachable_health(format!(
                "YRT health check returned {}",
                resp.status()
            ))),
            Err(e) => Ok(unreachable_health(format!(
                "Cannot reach YRT at {} — start the service (./scripts/run.sh): {e}",
                self.base_url()
            ))),
        }
    }

    async fn list_scopes(&self) -> desktopmax_core::Result<Vec<KnowledgeScope>> {
        let projects: Vec<YrtProject> = self.get_json("/api/projects").await?;
        Ok(projects
            .into_iter()
            .map(|p| KnowledgeScope {
                id: p.id,
                name: p.name,
                description: p.description,
            })
            .collect())
    }

    async fn retrieve(&self, request: RetrieveRequest) -> desktopmax_core::Result<RetrieveResponse> {
        let scope_id = request
            .scope_id
            .as_deref()
            .or_else(|| {
                self.config
                    .default_scope_id
                    .as_ref()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.as_str())
            })
            .ok_or_else(|| {
                Error::Other(anyhow::anyhow!(
                    "No YRT project selected — set a scope in Knowledge settings or use /yt project <name>"
                ))
            })?;

        let limit = request.limit.max(1);
        let mut path = format!(
            "/api/search?project_id={}&q={}&limit={}",
            urlencoding::encode(scope_id),
            urlencoding::encode(&request.query),
            limit
        );
        if let Some(kinds) = &request.source_kinds {
            for kind in kinds {
                path.push_str("&source_kind=");
                path.push_str(&urlencoding::encode(kind));
            }
        }

        let results: Vec<YrtSearchResult> = self.get_json(&path).await?;
        let scope_name = self
            .list_scopes()
            .await
            .ok()
            .and_then(|scopes| {
                scopes
                    .into_iter()
                    .find(|s| s.id == scope_id)
                    .map(|s| s.name)
            });

        let (chunks, citations) = map_yrt_results(self.id(), &results);
        let prompt_block = build_prompt_block(
            self.id(),
            self.display_name(),
            scope_id,
            scope_name.as_deref(),
            &chunks,
        );

        Ok(RetrieveResponse {
            source_id: self.id().to_string(),
            source_name: self.display_name().to_string(),
            scope_id: Some(scope_id.to_string()),
            scope_name,
            chunks,
            prompt_block,
            citations,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct YrtSearchChunk {
    pub id: String,
    pub title: String,
    pub content: String,
    pub source_kind: String,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct YrtSearchResult {
    pub score: f32,
    pub chunk: YrtSearchChunk,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_fixture() {
        let raw = include_str!("../tests/fixtures/yrt_search_response.json");
        let results: Vec<YrtSearchResult> = serde_json::from_str(raw).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].chunk.source_kind, "transcription");
    }
}

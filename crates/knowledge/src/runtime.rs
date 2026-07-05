use desktopmax_core::config::KnowledgeSection;
use desktopmax_core::session::Session;
use desktopmax_core::Result;
use tracing::warn;

use crate::format::format_for_injection;
use crate::registry::{settings_from_config, KnowledgeRegistry};
use crate::types::{
    Citation, KnowledgeScope, KnowledgeSettings, RetrieveRequest, RetrieveResponse, SourceInfo,
};

// Re-export CommandOutcome from here
#[derive(Debug, Clone)]
pub enum CommandOutcome {
    Continue,
    Handled(String),
}

pub struct KnowledgeRuntime {
    registry: KnowledgeRegistry,
    settings: KnowledgeSettings,
    /// Per-session active source ids (subset of configured enabled sources)
    session_enabled: Vec<String>,
}

impl KnowledgeRuntime {
    pub fn from_config(section: &KnowledgeSection) -> Self {
        let registry = KnowledgeRegistry::from_config(section);
        let session_enabled: Vec<String> = registry.list_ids();
        Self {
            registry,
            settings: settings_from_config(section),
            session_enabled,
        }
    }

    pub fn settings(&self) -> &KnowledgeSettings {
        &self.settings
    }

    pub fn registry(&self) -> &KnowledgeRegistry {
        &self.registry
    }

    pub fn session_enabled_sources(&self) -> &[String] {
        &self.session_enabled
    }

    pub fn set_source_enabled(&mut self, source_id: &str, enabled: bool) {
        if enabled {
            if self.registry.get(source_id).is_some()
                && !self.session_enabled.contains(&source_id.to_string())
            {
                self.session_enabled.push(source_id.to_string());
            }
        } else {
            self.session_enabled.retain(|id| id != source_id);
        }
    }

    pub fn set_scope(
        &mut self,
        session: &mut Session,
        source_id: &str,
        scope_id: &str,
        scope_name: Option<&str>,
    ) {
        session
            .knowledge_scopes
            .insert(source_id.to_string(), scope_id.to_string());
        if let Some(name) = scope_name {
            session
                .knowledge_scope_labels
                .insert(source_id.to_string(), name.to_string());
        }
    }

    pub fn active_scope_label(session: &Session) -> Option<String> {
        session.knowledge_scope_labels.values().next().cloned()
    }

    pub async fn list_sources(&self, session: &Session) -> Result<Vec<SourceInfo>> {
        let mut out = Vec::new();
        for id in self.registry.list_ids() {
            if let Some(info) = self.source_info(&id, session).await {
                out.push(info);
            }
        }
        Ok(out)
    }

    pub async fn source_info(&self, source_id: &str, session: &Session) -> Option<SourceInfo> {
        let source = self.registry.get(source_id)?;
        let config = self.registry.config(source_id)?;
        let health = source
            .health()
            .await
            .unwrap_or_else(crate::source::unreachable_health);
        let active_scope_id = session
            .knowledge_scopes
            .get(source_id)
            .cloned()
            .or_else(|| config.default_scope_id.clone());
        let active_scope_name = session.knowledge_scope_labels.get(source_id).cloned();

        Some(SourceInfo {
            id: source_id.to_string(),
            display_name: source.display_name().to_string(),
            source_type: config.source_type.clone(),
            enabled: self.session_enabled.contains(&source_id.to_string()),
            base_url: config.base_url.clone(),
            health,
            active_scope_id,
            active_scope_name,
            manage_url: source.manage_url(),
        })
    }

    pub async fn list_scopes(&self, source_id: &str) -> Result<Vec<KnowledgeScope>> {
        let source = self
            .registry
            .get(source_id)
            .ok_or_else(|| desktopmax_core::Error::Config(format!("unknown source {source_id}")))?;
        source.list_scopes().await
    }

    pub async fn handle_slash_command(
        &mut self,
        session: &mut Session,
        input: &str,
    ) -> Result<CommandOutcome> {
        let trimmed = input.trim();
        if !trimmed.starts_with("/yt") {
            return Ok(CommandOutcome::Continue);
        }

        let rest = trimmed.strip_prefix("/yt").unwrap_or("").trim();
        if rest.is_empty() {
            return self.cmd_list_projects(session).await;
        }

        if rest.starts_with("project ") {
            let arg = rest.strip_prefix("project ").unwrap_or("").trim();
            return self.cmd_set_project(session, arg).await;
        }

        // Force retrieve for explicit question; prepare_turn runs in handle_turn
        session.knowledge_force_retrieve = true;
        Ok(CommandOutcome::Continue)
    }

    async fn cmd_list_projects(&self, session: &Session) -> Result<CommandOutcome> {
        let source_id = self
            .registry
            .list_ids()
            .into_iter()
            .find(|id| {
                id.contains("youtube")
                    || self.registry.config(id).map(|c| c.source_type.as_str()) == Some("yrt")
            })
            .unwrap_or_else(|| "youtube-recordings".into());

        let source = self.registry.get(&source_id).ok_or_else(|| {
            desktopmax_core::Error::Config("YouTube knowledge source is not configured".into())
        })?;

        let scopes = source.list_scopes().await?;
        let active = session.knowledge_scopes.get(&source_id);

        let mut lines = vec![format!("**{}** projects:", source.display_name())];
        if scopes.is_empty() {
            lines.push("No projects found. Open YRT to create one.".into());
        } else {
            for scope in &scopes {
                let marker = if active == Some(&scope.id) {
                    " (active)"
                } else {
                    ""
                };
                lines.push(format!("- {} — `{}{marker}`", scope.name, scope.id));
            }
        }
        if let Some(id) = active {
            if let Some(name) = session.knowledge_scope_labels.get(&source_id) {
                lines.push(format!("\nActive project: **{name}** (`{id}`)"));
            }
        } else {
            lines.push(
                "\nNo active project. Use `/yt project <name-or-uuid>` to select one.".into(),
            );
        }

        Ok(CommandOutcome::Handled(lines.join("\n")))
    }

    async fn cmd_set_project(
        &mut self,
        session: &mut Session,
        arg: &str,
    ) -> Result<CommandOutcome> {
        let source_id = "youtube-recordings".to_string();
        let source = self.registry.get(&source_id).ok_or_else(|| {
            desktopmax_core::Error::Config("YouTube knowledge source is not configured".into())
        })?;
        let scopes = source.list_scopes().await?;
        let arg_lower = arg.to_lowercase();
        let chosen = scopes
            .iter()
            .find(|s| s.id == arg || s.name.to_lowercase() == arg_lower)
            .or_else(|| {
                scopes
                    .iter()
                    .find(|s| s.name.to_lowercase().contains(&arg_lower))
            });

        let Some(scope) = chosen else {
            return Ok(CommandOutcome::Handled(format!(
                "No project matching '{arg}'. Use `/yt` to list projects."
            )));
        };

        self.set_scope(session, &source_id, &scope.id, Some(&scope.name));
        Ok(CommandOutcome::Handled(format!(
            "Active project set to **{}** (`{}`).",
            scope.name, scope.id
        )))
    }

    pub async fn prepare_turn(&mut self, session: &mut Session, user_input: &str) -> Result<()> {
        session.knowledge_context = None;
        session.knowledge_citations.clear();

        if !self.settings.enabled || self.registry.is_empty() {
            return Ok(());
        }

        let should_retrieve = self.settings.auto_retrieve
            || session.knowledge_force_retrieve
            || user_input.trim().starts_with("/yt");
        session.knowledge_force_retrieve = false;

        if !should_retrieve {
            return Ok(());
        }

        let query = user_input
            .trim()
            .strip_prefix("/yt")
            .unwrap_or(user_input)
            .trim()
            .to_string();
        if query.is_empty() {
            return Ok(());
        }

        let mut responses = Vec::new();
        for source_id in &self.session_enabled.clone() {
            let Some(source) = self.registry.get(source_id) else {
                continue;
            };
            let scope_id = session.knowledge_scopes.get(source_id).cloned();
            let request = RetrieveRequest {
                query: query.clone(),
                scope_id,
                limit: self.settings.max_chunks_per_source,
                source_kinds: None,
            };
            match source.retrieve(request).await {
                Ok(response) => {
                    if !response.chunks.is_empty() {
                        responses.push(response);
                    }
                }
                Err(e) => {
                    warn!("knowledge retrieve failed for {source_id}: {e}");
                }
            }
        }

        if responses.is_empty() {
            return Ok(());
        }

        for response in &responses {
            for c in &response.citations {
                session.knowledge_citations.push(to_session_citation(c));
            }
        }

        if self.settings.inject_into_prompt {
            let block = format_for_injection(&responses, self.settings.max_total_prompt_chars);
            if !block.is_empty() {
                session.knowledge_context = Some(block);
            }
        }

        Ok(())
    }

    pub fn format_for_injection(responses: &[RetrieveResponse]) -> String {
        format_for_injection(responses, 12_000)
    }

    pub fn citations_for_ui(session: &Session) -> &[desktopmax_core::session::SessionCitation] {
        &session.knowledge_citations
    }

    pub async fn apply_config_defaults(&self, session: &mut Session) {
        for id in self.registry.list_ids() {
            if session.knowledge_scopes.contains_key(&id) {
                continue;
            }
            if let Some(config) = self.registry.config(&id) {
                if let Some(scope_id) = &config.default_scope_id {
                    if !scope_id.is_empty() {
                        session
                            .knowledge_scopes
                            .insert(id.clone(), scope_id.clone());
                    }
                }
            }
        }
    }

    pub async fn startup_health_checks(&self, section: &KnowledgeSection) {
        for entry in &section.sources {
            if !entry.enabled || !entry.health_check_on_startup {
                continue;
            }
            if let Some(source) = self.registry.get(&entry.id) {
                match source.health().await {
                    Ok(h) if h.status == crate::types::HealthStatus::Healthy => {}
                    Ok(h) => warn!(
                        "knowledge source '{}' health: {:?} — {}",
                        entry.id, h.status, h.message
                    ),
                    Err(e) => warn!("knowledge source '{}' health check failed: {e}", entry.id),
                }
            }
        }
    }
}

fn to_session_citation(c: &Citation) -> desktopmax_core::session::SessionCitation {
    desktopmax_core::session::SessionCitation {
        source_id: c.source_id.clone(),
        title: c.title.clone(),
        source_kind: c.source_kind.clone(),
        excerpt: c.excerpt.clone(),
        score: c.score,
        links: c
            .links
            .iter()
            .map(|l| desktopmax_core::session::SessionCitationLink {
                label: l.label.clone(),
                url: l.url.clone(),
            })
            .collect(),
    }
}

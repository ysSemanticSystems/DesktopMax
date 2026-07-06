use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDateTime, Utc};
use desktopmax_core::messages::Role;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use crate::crypto::{CryptoContext, CryptoMetaRow};
use crate::embedding::{blob_to_vec, cosine_similarity, vec_to_blob};
use crate::error::{ConversationsError, Result};
use crate::export::export_conversation;
use crate::feedback::{
    dpo_line, format_message_chain_prompt, is_negative_feedback, is_positive_feedback, kto_line,
    merge_label_counts, rating_to_kto_label, sft_line,
};
use crate::types::{
    AppendMessageInput, ConversationRecord, ConversationWithPath, ConversationsSettings,
    CreateConversationInput, ExportFormat, FeedbackAnalytics, FeedbackExportFormat,
    FeedbackLabelCounts, FeedbackLabels, FeedbackRecord, FeedbackTargetKind, ForkMessageInput,
    ForkPoint, ForkSibling, MessageRecord, ModelFeedbackStats, PreferencePairRecord,
    PromptFeedbackStats, RecordFeedbackInput, SearchHit, SemanticSearchHit,
    UpdateConversationMetaInput,
};

pub struct ConversationStore {
    pool: SqlitePool,
    db_path: PathBuf,
    encrypt_content: bool,
    crypto: Option<CryptoContext>,
}

impl ConversationStore {
    pub async fn connect(settings: &ConversationsSettings) -> Result<Self> {
        let db_path = resolve_database_path(&settings.database_path);
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                ConversationsError::Other(anyhow::anyhow!(
                    "failed to create conversations db directory {}: {e}",
                    parent.display()
                ))
            })?;
        }

        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .map_err(|e| ConversationsError::Database {
                path: db_path.display().to_string(),
                source: e,
            })?;

        let store = Self {
            pool,
            db_path,
            encrypt_content: settings.encrypt_content,
            crypto: None,
        };
        store.migrate().await?;
        let crypto = if settings.encrypt_content {
            Some(store.setup_crypto().await?)
        } else {
            None
        };
        Ok(Self {
            pool: store.pool,
            db_path: store.db_path,
            encrypt_content: settings.encrypt_content,
            crypto,
        })
    }

    pub fn crypto_enabled(&self) -> bool {
        self.crypto.is_some()
    }

    pub fn encrypt_content(&self) -> bool {
        self.encrypt_content
    }

    pub fn database_path(&self) -> &Path {
        &self.db_path
    }

    async fn migrate(&self) -> Result<()> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL DEFAULT (datetime('now'))
            )
            "#,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let migrations: &[(&str, i32)] = &[
            (include_str!("../migrations/sqlite/001_init.sql"), 1),
            (include_str!("../migrations/sqlite/002_tags.sql"), 2),
            (include_str!("../migrations/sqlite/003_crypto_meta.sql"), 3),
            (
                include_str!("../migrations/sqlite/004_preference_candidate.sql"),
                4,
            ),
            (include_str!("../migrations/sqlite/005_feedback.sql"), 5),
        ];

        for (sql, version) in migrations {
            let applied: Option<i32> =
                sqlx::query_scalar("SELECT version FROM schema_migrations WHERE version = ?1")
                    .bind(version)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(|e| self.db_err(e))?;

            if applied.is_some() {
                continue;
            }

            for statement in sql.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                sqlx::query(statement)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| self.db_err(e))?;
            }

            sqlx::query("INSERT OR IGNORE INTO schema_migrations (version) VALUES (?1)")
                .bind(version)
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        Ok(())
    }

    pub async fn create_conversation(
        &self,
        input: &CreateConversationInput,
    ) -> Result<ConversationRecord> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            r#"
            INSERT INTO conversation (
                id, title, project_id, mode, system_prompt_version_id,
                retention_policy, pinned, archived, created_at, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, 'default', 0, 0, ?6, ?6)
            "#,
        )
        .bind(id.to_string())
        .bind(&input.title)
        .bind(&input.project_id)
        .bind(&input.mode)
        .bind(input.system_prompt_version_id.map(|u| u.to_string()))
        .bind(now.to_rfc3339())
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        Ok(ConversationRecord {
            id,
            title: input.title.clone(),
            project_id: input.project_id.clone(),
            mode: input.mode.clone(),
            system_prompt_version_id: input.system_prompt_version_id,
            retention_policy: "default".into(),
            pinned: false,
            archived: false,
            created_at: now,
            updated_at: now,
        })
    }

    pub async fn get_conversation(&self, id: Uuid) -> Result<ConversationRecord> {
        let row = sqlx::query(
            r#"
            SELECT id, title, project_id, mode, system_prompt_version_id,
                   retention_policy, pinned, archived, created_at, updated_at
            FROM conversation WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?
        .ok_or(ConversationsError::NotFound(id))?;

        row_to_conversation(&row)
    }

    pub async fn list_conversations(
        &self,
        include_archived: bool,
        limit: i64,
    ) -> Result<Vec<ConversationRecord>> {
        let rows = if include_archived {
            sqlx::query(
                r#"
                SELECT id, title, project_id, mode, system_prompt_version_id,
                       retention_policy, pinned, archived, created_at, updated_at
                FROM conversation
                ORDER BY pinned DESC, updated_at DESC
                LIMIT ?1
                "#,
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                r#"
                SELECT id, title, project_id, mode, system_prompt_version_id,
                       retention_policy, pinned, archived, created_at, updated_at
                FROM conversation
                WHERE archived = 0
                ORDER BY pinned DESC, updated_at DESC
                LIMIT ?1
                "#,
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|e| self.db_err(e))?;

        rows.iter().map(row_to_conversation).collect()
    }

    pub async fn get_with_active_path(&self, id: Uuid) -> Result<ConversationWithPath> {
        let conversation = self.get_conversation(id).await?;
        let messages = self.active_path(id).await?;
        Ok(ConversationWithPath {
            conversation,
            messages,
        })
    }

    pub async fn append_message(&self, input: &AppendMessageInput) -> Result<MessageRecord> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let content_json = serde_json::to_string(&input.content)
            .map_err(|e| ConversationsError::Other(e.into()))?;
        let stored_content = self.encode_content(id, &content_json)?;

        let parent_id = match input.parent_id {
            Some(pid) => Some(pid),
            None => self.tip_message_id(input.conversation_id).await?,
        };

        let mut tx = self.pool.begin().await.map_err(|e| self.db_err(e))?;

        sqlx::query(
            r#"
            INSERT INTO message (
                id, conversation_id, parent_id, active_child_id, role, content,
                model, provider, prompt_version_id, token_in, token_out, created_at
            )
            VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            "#,
        )
        .bind(id.to_string())
        .bind(input.conversation_id.to_string())
        .bind(parent_id.map(|p| p.to_string()))
        .bind(role_str(input.role))
        .bind(&stored_content)
        .bind(&input.model)
        .bind(&input.provider)
        .bind(input.prompt_version_id.map(|u| u.to_string()))
        .bind(input.token_in)
        .bind(input.token_out)
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err(e))?;

        if let Some(pid) = parent_id {
            sqlx::query("UPDATE message SET active_child_id = ?1 WHERE id = ?2")
                .bind(id.to_string())
                .bind(pid.to_string())
                .execute(&mut *tx)
                .await
                .map_err(|e| self.db_err(e))?;
        }

        let record = MessageRecord {
            id,
            conversation_id: input.conversation_id,
            parent_id,
            active_child_id: None,
            role: input.role,
            content: input.content.clone(),
            model: input.model.clone(),
            provider: input.provider.clone(),
            prompt_version_id: input.prompt_version_id,
            token_in: input.token_in,
            token_out: input.token_out,
            created_at: now,
        };

        let body_text = record.searchable_text();
        if !self.encrypt_content {
            sqlx::query("INSERT INTO message_fts (message_id, conversation_id, body_text) VALUES (?1, ?2, ?3)")
                .bind(id.to_string())
                .bind(input.conversation_id.to_string())
                .bind(&body_text)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.db_err(e))?;
        }

        sqlx::query("UPDATE conversation SET updated_at = ?1 WHERE id = ?2")
            .bind(now.to_rfc3339())
            .bind(input.conversation_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| self.db_err(e))?;

        tx.commit().await.map_err(|e| self.db_err(e))?;

        Ok(record)
    }

    pub async fn active_path(&self, conversation_id: Uuid) -> Result<Vec<MessageRecord>> {
        let roots = sqlx::query(
            r#"
            SELECT id, conversation_id, parent_id, active_child_id, role, content,
                   model, provider, prompt_version_id, token_in, token_out, created_at
            FROM message
            WHERE conversation_id = ?1 AND parent_id IS NULL
            ORDER BY created_at ASC
            "#,
        )
        .bind(conversation_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        if roots.is_empty() {
            return Ok(vec![]);
        }

        let mut path = Vec::new();
        let mut current = self.row_to_message(&roots[0]).await?;

        loop {
            path.push(current.clone());
            let Some(child_id) = current.active_child_id else {
                break;
            };
            current = self.get_message(child_id).await?;
        }

        Ok(path)
    }

    pub async fn search(&self, query: &str, limit: i64) -> Result<Vec<SearchHit>> {
        if query.trim().is_empty() {
            return Ok(vec![]);
        }
        if self.encrypt_content {
            return Ok(vec![]);
        }

        let rows = sqlx::query(
            r#"
            SELECT message_id, conversation_id, snippet(message_fts, 0, '…', '…', '…', 32) AS snippet,
                   bm25(message_fts) AS rank
            FROM message_fts
            WHERE message_fts MATCH ?1
            ORDER BY rank
            LIMIT ?2
            "#,
        )
        .bind(query)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let mut hits = Vec::new();
        for row in rows {
            let message_id = Uuid::parse_str(row.get::<String, _>("message_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?;
            let conversation_id = Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?;
            let msg = self.get_message(message_id).await?;
            hits.push(SearchHit {
                message_id,
                conversation_id,
                role: msg.role,
                snippet: row.get("snippet"),
                rank: row.get("rank"),
            });
        }
        Ok(hits)
    }

    pub async fn update_conversation_meta(
        &self,
        id: Uuid,
        input: &UpdateConversationMetaInput,
    ) -> Result<ConversationRecord> {
        let _ = self.get_conversation(id).await?;
        let now = Utc::now().to_rfc3339();

        if let Some(title) = &input.title {
            sqlx::query("UPDATE conversation SET title = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(title)
                .bind(&now)
                .bind(id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        if let Some(pinned) = input.pinned {
            sqlx::query("UPDATE conversation SET pinned = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(if pinned { 1i64 } else { 0 })
                .bind(&now)
                .bind(id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        if let Some(archived) = input.archived {
            sqlx::query("UPDATE conversation SET archived = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(if archived { 1i64 } else { 0 })
                .bind(&now)
                .bind(id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        if let Some(policy) = &input.retention_policy {
            sqlx::query(
                "UPDATE conversation SET retention_policy = ?1, updated_at = ?2 WHERE id = ?3",
            )
            .bind(policy)
            .bind(&now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
        }

        self.get_conversation(id).await
    }

    pub async fn set_system_prompt_version(
        &self,
        id: Uuid,
        version_id: Option<Uuid>,
    ) -> Result<ConversationRecord> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE conversation SET system_prompt_version_id = ?1, updated_at = ?2 WHERE id = ?3",
        )
        .bind(version_id.map(|u| u.to_string()))
        .bind(&now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        self.get_conversation(id).await
    }

    pub async fn set_active_branch(&self, leaf_id: Uuid) -> Result<()> {
        let chain = self.path_ids_to_root(leaf_id).await?;
        if chain.len() < 2 {
            return Ok(());
        }
        for window in chain.windows(2) {
            let parent_id = window[0];
            let child_id = window[1];
            sqlx::query("UPDATE message SET active_child_id = ?1 WHERE id = ?2")
                .bind(child_id.to_string())
                .bind(parent_id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        Ok(())
    }

    pub async fn fork_message(&self, input: &ForkMessageInput) -> Result<MessageRecord> {
        let source = self.get_message(input.source_message_id).await?;
        self.append_message(&AppendMessageInput {
            conversation_id: source.conversation_id,
            role: input.role,
            content: input.content.clone(),
            parent_id: source.parent_id,
            model: input.model.clone(),
            provider: input.provider.clone(),
            prompt_version_id: None,
            token_in: None,
            token_out: None,
        })
        .await
    }

    pub async fn list_siblings(&self, message_id: Uuid) -> Result<Vec<MessageRecord>> {
        let msg = self.get_message(message_id).await?;
        let rows = if let Some(pid) = msg.parent_id {
            sqlx::query(
                r#"
                SELECT id, conversation_id, parent_id, active_child_id, role, content,
                       model, provider, prompt_version_id, token_in, token_out, created_at
                FROM message WHERE parent_id = ?1
                ORDER BY created_at ASC
                "#,
            )
            .bind(pid.to_string())
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                r#"
                SELECT id, conversation_id, parent_id, active_child_id, role, content,
                       model, provider, prompt_version_id, token_in, token_out, created_at
                FROM message WHERE conversation_id = ?1 AND parent_id IS NULL
                ORDER BY created_at ASC
                "#,
            )
            .bind(msg.conversation_id.to_string())
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|e| self.db_err(e))?;

        let mut siblings = Vec::with_capacity(rows.len());
        for row in &rows {
            siblings.push(self.row_to_message(row).await?);
        }
        Ok(siblings)
    }

    /// Record a DPO preference pair when the user selects one assistant sibling over others.
    pub async fn record_preference_candidate(
        &self,
        conversation_id: Uuid,
        parent_id: Uuid,
        chosen_message_id: Uuid,
        rejected_message_ids: &[Uuid],
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        let rejected_json = serde_json::to_string(rejected_message_ids).map_err(|e| {
            ConversationsError::Other(anyhow::anyhow!("serialize rejected ids: {e}"))
        })?;
        sqlx::query(
            r#"
            INSERT INTO preference_candidate (
                id, conversation_id, parent_id, chosen_message_id,
                rejected_message_ids, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))
            "#,
        )
        .bind(id.to_string())
        .bind(conversation_id.to_string())
        .bind(parent_id.to_string())
        .bind(chosen_message_id.to_string())
        .bind(rejected_json)
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        Ok(id)
    }

    /// If `chosen_message_id` is an assistant sibling among alternatives, return preference metadata.
    pub async fn preference_on_branch_switch(
        &self,
        chosen_message_id: Uuid,
    ) -> Result<Option<(Uuid, Uuid, Uuid, Vec<Uuid>)>> {
        let msg = self.get_message(chosen_message_id).await?;
        if msg.role != Role::Assistant {
            return Ok(None);
        }
        let siblings = self.list_siblings(chosen_message_id).await?;
        if siblings.len() < 2 {
            return Ok(None);
        }
        let rejected: Vec<Uuid> = siblings
            .iter()
            .filter(|s| s.id != chosen_message_id)
            .map(|s| s.id)
            .collect();
        if rejected.is_empty() {
            return Ok(None);
        }
        let parent_id = msg.parent_id.ok_or_else(|| {
            ConversationsError::Other(anyhow::anyhow!(
                "assistant message {chosen_message_id} has no parent for preference capture"
            ))
        })?;
        Ok(Some((
            msg.conversation_id,
            parent_id,
            chosen_message_id,
            rejected,
        )))
    }

    /// Create DPO `preference_pair` rows for each rejected sibling.
    pub async fn materialize_preference_pairs(
        &self,
        conversation_id: Uuid,
        parent_id: Uuid,
        chosen_message_id: Uuid,
        rejected_message_ids: &[Uuid],
        source: &str,
    ) -> Result<Vec<Uuid>> {
        let prompt = self.build_dpo_prompt(parent_id).await?;
        let mut ids = Vec::with_capacity(rejected_message_ids.len());
        for rejected in rejected_message_ids {
            let id = Uuid::new_v4();
            sqlx::query(
                r#"
                INSERT INTO preference_pair (
                    id, conversation_id, prompt, chosen_message_id,
                    rejected_message_id, source, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'))
                "#,
            )
            .bind(id.to_string())
            .bind(conversation_id.to_string())
            .bind(&prompt)
            .bind(chosen_message_id.to_string())
            .bind(rejected.to_string())
            .bind(source)
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
            ids.push(id);
        }
        Ok(ids)
    }

    async fn build_dpo_prompt(&self, through_message_id: Uuid) -> Result<String> {
        let chain = self.message_chain_to_root(through_message_id).await?;
        let pairs: Vec<(Role, String)> = chain
            .iter()
            .map(|m| (m.role, m.searchable_text()))
            .collect();
        Ok(format_message_chain_prompt(&pairs))
    }

    async fn message_chain_to_root(&self, tip_id: Uuid) -> Result<Vec<MessageRecord>> {
        let mut chain = Vec::new();
        let mut current = self.get_message(tip_id).await?;
        loop {
            chain.push(current.clone());
            match current.parent_id {
                None => break,
                Some(pid) => current = self.get_message(pid).await?,
            }
        }
        chain.reverse();
        Ok(chain)
    }

    pub async fn record_feedback(&self, input: &RecordFeedbackInput) -> Result<FeedbackRecord> {
        if input.target_kind == FeedbackTargetKind::Message && input.message_id.is_none() {
            return Err(ConversationsError::Other(anyhow::anyhow!(
                "message feedback requires message_id"
            )));
        }
        let id = Uuid::new_v4();
        let labels_json = serde_json::to_string(&input.labels)
            .map_err(|e| ConversationsError::Other(e.into()))?;
        let now = Utc::now().to_rfc3339();

        if input.target_kind == FeedbackTargetKind::Message {
            if let Some(mid) = input.message_id {
                if let Some(existing) = self.get_feedback_for_message(mid).await? {
                    sqlx::query(
                        r#"
                        UPDATE feedback SET
                            rating = ?1, labels = ?2, comment = ?3,
                            model = ?4, provider = ?5, prompt_version_id = ?6,
                            updated_at = ?7
                        WHERE id = ?8
                        "#,
                    )
                    .bind(input.rating)
                    .bind(&labels_json)
                    .bind(&input.comment)
                    .bind(&input.model)
                    .bind(&input.provider)
                    .bind(input.prompt_version_id.map(|u| u.to_string()))
                    .bind(&now)
                    .bind(existing.id.to_string())
                    .execute(&self.pool)
                    .await
                    .map_err(|e| self.db_err(e))?;
                    return self.get_feedback_by_id(existing.id).await;
                }
            }
        } else if input.target_kind == FeedbackTargetKind::Conversation {
            if let Some(existing) = self
                .get_feedback_for_conversation(input.conversation_id)
                .await?
            {
                sqlx::query(
                    r#"
                    UPDATE feedback SET
                        rating = ?1, labels = ?2, comment = ?3,
                        model = ?4, provider = ?5, prompt_version_id = ?6,
                        updated_at = ?7
                    WHERE id = ?8
                    "#,
                )
                .bind(input.rating)
                .bind(&labels_json)
                .bind(&input.comment)
                .bind(&input.model)
                .bind(&input.provider)
                .bind(input.prompt_version_id.map(|u| u.to_string()))
                .bind(&now)
                .bind(existing.id.to_string())
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
                return self.get_feedback_by_id(existing.id).await;
            }
        }

        sqlx::query(
            r#"
            INSERT INTO feedback (
                id, target_kind, message_id, conversation_id, rating, labels,
                comment, model, provider, prompt_version_id, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)
            "#,
        )
        .bind(id.to_string())
        .bind(input.target_kind.as_str())
        .bind(input.message_id.map(|u| u.to_string()))
        .bind(input.conversation_id.to_string())
        .bind(input.rating)
        .bind(&labels_json)
        .bind(&input.comment)
        .bind(&input.model)
        .bind(&input.provider)
        .bind(input.prompt_version_id.map(|u| u.to_string()))
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        self.get_feedback_by_id(id).await
    }

    pub async fn get_feedback_for_message(
        &self,
        message_id: Uuid,
    ) -> Result<Option<FeedbackRecord>> {
        let row = sqlx::query(
            r#"
            SELECT id, target_kind, message_id, conversation_id, rating, labels,
                   comment, model, provider, prompt_version_id, created_at, updated_at
            FROM feedback
            WHERE target_kind = 'message' AND message_id = ?1
            "#,
        )
        .bind(message_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        row.as_ref().map(row_to_feedback).transpose()
    }

    pub async fn get_feedback_for_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<FeedbackRecord>> {
        let row = sqlx::query(
            r#"
            SELECT id, target_kind, message_id, conversation_id, rating, labels,
                   comment, model, provider, prompt_version_id, created_at, updated_at
            FROM feedback
            WHERE target_kind = 'conversation' AND conversation_id = ?1
            "#,
        )
        .bind(conversation_id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        row.as_ref().map(row_to_feedback).transpose()
    }

    async fn get_feedback_by_id(&self, id: Uuid) -> Result<FeedbackRecord> {
        let row = sqlx::query(
            r#"
            SELECT id, target_kind, message_id, conversation_id, rating, labels,
                   comment, model, provider, prompt_version_id, created_at, updated_at
            FROM feedback WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?
        .ok_or_else(|| ConversationsError::Other(anyhow::anyhow!("feedback {id} not found")))?;
        row_to_feedback(&row)
    }

    pub async fn list_preference_pairs(&self, limit: i64) -> Result<Vec<PreferencePairRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, conversation_id, prompt, chosen_message_id,
                   rejected_message_id, source, created_at
            FROM preference_pair
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        rows.iter().map(row_to_preference_pair).collect()
    }

    pub async fn export_feedback(&self, format: FeedbackExportFormat) -> Result<String> {
        match format {
            FeedbackExportFormat::Kto => self.export_kto_jsonl().await,
            FeedbackExportFormat::Dpo => self.export_dpo_jsonl().await,
            FeedbackExportFormat::Sft => self.export_sft_jsonl().await,
        }
    }

    async fn export_kto_jsonl(&self) -> Result<String> {
        let rows = sqlx::query(
            r#"
            SELECT id, target_kind, message_id, conversation_id, rating, labels,
                   comment, model, provider, prompt_version_id, created_at, updated_at
            FROM feedback
            WHERE target_kind = 'message' AND rating IS NOT NULL
            ORDER BY created_at ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let mut lines = Vec::new();
        for row in &rows {
            let fb = row_to_feedback(row)?;
            let Some(rating) = fb.rating else { continue };
            let Some(label) = rating_to_kto_label(rating) else {
                continue;
            };
            let message_id = fb.message_id.ok_or_else(|| {
                ConversationsError::Other(anyhow::anyhow!("KTO row missing message_id"))
            })?;
            let msg = self.get_message(message_id).await?;
            if msg.role != Role::Assistant {
                continue;
            }
            let parent_id = msg.parent_id.ok_or_else(|| {
                ConversationsError::Other(anyhow::anyhow!(
                    "assistant message {message_id} has no parent for KTO export"
                ))
            })?;
            let prompt = self.build_dpo_prompt(parent_id).await?;
            let completion = msg.searchable_text();
            lines.push(kto_line(&prompt, &completion, label)?);
        }
        Ok(lines.join("\n"))
    }

    async fn export_dpo_jsonl(&self) -> Result<String> {
        let pairs = self.list_preference_pairs(10_000).await?;
        let mut lines = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let chosen = self.get_message(pair.chosen_message_id).await?;
            let rejected = self.get_message(pair.rejected_message_id).await?;
            lines.push(dpo_line(
                &pair.prompt,
                &chosen.searchable_text(),
                &rejected.searchable_text(),
            )?);
        }
        Ok(lines.join("\n"))
    }

    async fn export_sft_jsonl(&self) -> Result<String> {
        let conv_rows = sqlx::query(
            r#"
            SELECT conversation_id FROM feedback
            WHERE target_kind = 'conversation' AND rating IS NOT NULL AND rating >= 4
            UNION
            SELECT DISTINCT conversation_id FROM feedback
            WHERE target_kind = 'message' AND rating IS NOT NULL AND rating >= 4
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let mut lines = Vec::new();
        for row in conv_rows {
            let conv_id = Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?;
            let loaded = self.get_with_active_path(conv_id).await?;
            let messages: Vec<(Role, String)> = loaded
                .messages
                .iter()
                .map(|m| (m.role, m.searchable_text()))
                .collect();
            if messages.is_empty() {
                continue;
            }
            lines.push(sft_line(&messages)?);
        }
        Ok(lines.join("\n"))
    }

    pub async fn feedback_analytics(&self) -> Result<FeedbackAnalytics> {
        let rows = sqlx::query(
            r#"
            SELECT id, target_kind, message_id, conversation_id, rating, labels,
                   comment, model, provider, prompt_version_id, created_at, updated_at
            FROM feedback
            ORDER BY created_at DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let mut total = 0i64;
        let mut positive = 0i64;
        let mut negative = 0i64;
        let mut label_counts = FeedbackLabelCounts::default();
        let mut by_model: std::collections::HashMap<String, (Option<String>, i64, i64, i64)> =
            std::collections::HashMap::new();
        let mut by_prompt: std::collections::HashMap<Uuid, (i64, i64, i64)> =
            std::collections::HashMap::new();

        for row in &rows {
            let fb = row_to_feedback(row)?;
            total += 1;
            if is_positive_feedback(&fb) {
                positive += 1;
            }
            if is_negative_feedback(&fb) {
                negative += 1;
            }
            merge_label_counts(&mut label_counts, &fb.labels);

            if let Some(model) = &fb.model {
                let entry = by_model
                    .entry(model.clone())
                    .or_insert((fb.provider.clone(), 0, 0, 0));
                entry.1 += 1;
                if is_positive_feedback(&fb) {
                    entry.2 += 1;
                }
                if is_negative_feedback(&fb) {
                    entry.3 += 1;
                }
            }

            if let Some(pid) = fb.prompt_version_id {
                let entry = by_prompt.entry(pid).or_insert((0, 0, 0));
                entry.0 += 1;
                if is_positive_feedback(&fb) {
                    entry.1 += 1;
                }
                if is_negative_feedback(&fb) {
                    entry.2 += 1;
                }
            }
        }

        let by_model = by_model
            .into_iter()
            .map(|(model, (provider, tot, pos, neg))| ModelFeedbackStats {
                model,
                provider,
                total: tot,
                positive: pos,
                negative: neg,
                win_rate: if tot > 0 {
                    pos as f32 / tot as f32
                } else {
                    0.0
                },
            })
            .collect();

        let by_prompt_version = by_prompt
            .into_iter()
            .map(|(prompt_version_id, (tot, pos, neg))| PromptFeedbackStats {
                prompt_version_id,
                total: tot,
                positive: pos,
                negative: neg,
                win_rate: if tot > 0 {
                    pos as f32 / tot as f32
                } else {
                    0.0
                },
            })
            .collect();

        Ok(FeedbackAnalytics {
            total_feedback: total,
            positive_count: positive,
            negative_count: negative,
            by_model,
            by_prompt_version,
            label_counts,
        })
    }

    pub async fn list_fork_points(&self, conversation_id: Uuid) -> Result<Vec<ForkPoint>> {
        let path = self.active_path(conversation_id).await?;
        let mut forks = Vec::new();
        for msg in &path {
            let siblings = self.list_siblings(msg.id).await?;
            if siblings.len() < 2 {
                continue;
            }
            forks.push(ForkPoint {
                active_message_id: msg.id,
                role: msg.role,
                preview: truncate_preview(&msg.searchable_text(), 80),
                siblings: siblings
                    .iter()
                    .map(|s| ForkSibling {
                        message_id: s.id,
                        role: s.role,
                        preview: truncate_preview(&s.searchable_text(), 80),
                        is_active: s.id == msg.id,
                    })
                    .collect(),
            });
        }
        Ok(forks)
    }

    pub async fn add_tag(&self, conversation_id: Uuid, tag: &str) -> Result<()> {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() {
            return Ok(());
        }
        let _ = self.get_conversation(conversation_id).await?;
        sqlx::query(
            "INSERT OR IGNORE INTO conversation_tag (conversation_id, tag) VALUES (?1, ?2)",
        )
        .bind(conversation_id.to_string())
        .bind(&tag)
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    pub async fn remove_tag(&self, conversation_id: Uuid, tag: &str) -> Result<()> {
        sqlx::query("DELETE FROM conversation_tag WHERE conversation_id = ?1 AND tag = ?2")
            .bind(conversation_id.to_string())
            .bind(tag.trim().to_lowercase())
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    pub async fn list_tags(&self, conversation_id: Uuid) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT tag FROM conversation_tag WHERE conversation_id = ?1 ORDER BY tag ASC",
        )
        .bind(conversation_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        Ok(rows.iter().map(|r| r.get::<String, _>("tag")).collect())
    }

    pub async fn export(&self, id: Uuid, format: ExportFormat) -> Result<String> {
        let data = self.get_with_active_path(id).await?;
        export_conversation(&data, format)
    }

    pub async fn embed_message(&self, message_id: Uuid, vector: &[f32]) -> Result<()> {
        let _ = self.get_message(message_id).await?;
        let blob = vec_to_blob(vector);
        sqlx::query(
            r#"
            INSERT INTO message_embedding (message_id, embedding)
            VALUES (?1, ?2)
            ON CONFLICT(message_id) DO UPDATE SET embedding = excluded.embedding
            "#,
        )
        .bind(message_id.to_string())
        .bind(blob)
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    pub async fn semantic_search(
        &self,
        query_embedding: &[f32],
        limit: i64,
    ) -> Result<Vec<SemanticSearchHit>> {
        let rows = sqlx::query(
            r#"
            SELECT me.message_id, me.embedding, m.conversation_id, m.role, m.content
            FROM message_embedding me
            JOIN message m ON m.id = me.message_id
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let mut scored: Vec<(f32, SemanticSearchHit)> = Vec::new();
        for row in rows {
            let message_id = Uuid::parse_str(row.get::<String, _>("message_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?;
            let conversation_id = Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?;
            let blob: Vec<u8> = row.get("embedding");
            let stored = blob_to_vec(&blob);
            let score = cosine_similarity(query_embedding, &stored);
            let role = parse_role(row.get::<String, _>("role").as_str())?;
            let content_str: String = row.get("content");
            let content = self.decode_content(message_id, &content_str).await?;
            let snippet: String = content
                .iter()
                .filter_map(|block| match block {
                    desktopmax_core::messages::ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(120)
                .collect();
            scored.push((
                score,
                SemanticSearchHit {
                    message_id,
                    conversation_id,
                    role,
                    snippet,
                    score,
                },
            ));
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored
            .into_iter()
            .take(limit as usize)
            .map(|(_, hit)| hit)
            .collect())
    }

    async fn path_ids_to_root(&self, leaf_id: Uuid) -> Result<Vec<Uuid>> {
        let mut chain = vec![leaf_id];
        let mut current = self.get_message(leaf_id).await?;
        while let Some(pid) = current.parent_id {
            chain.push(pid);
            current = self.get_message(pid).await?;
        }
        chain.reverse();
        Ok(chain)
    }

    async fn tip_message_id(&self, conversation_id: Uuid) -> Result<Option<Uuid>> {
        let path = self.active_path(conversation_id).await?;
        Ok(path.last().map(|m| m.id))
    }

    pub async fn get_message(&self, id: Uuid) -> Result<MessageRecord> {
        let row = sqlx::query(
            r#"
            SELECT id, conversation_id, parent_id, active_child_id, role, content,
                   model, provider, prompt_version_id, token_in, token_out, created_at
            FROM message WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?
        .ok_or(ConversationsError::MessageNotFound(id))?;

        self.row_to_message(&row).await
    }

    async fn row_to_message(&self, row: &sqlx::sqlite::SqliteRow) -> Result<MessageRecord> {
        let id = Uuid::parse_str(row.get::<String, _>("id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?;
        let content_str: String = row.get("content");
        let content = self.decode_content(id, &content_str).await?;

        Ok(MessageRecord {
            id,
            conversation_id: Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
                .map_err(|e| ConversationsError::Other(e.into()))?,
            parent_id: opt_uuid(row.get("parent_id"))?,
            active_child_id: opt_uuid(row.get("active_child_id"))?,
            role: parse_role(row.get::<String, _>("role").as_str())?,
            content,
            model: row.get("model"),
            provider: row.get("provider"),
            prompt_version_id: opt_uuid(row.get("prompt_version_id"))?,
            token_in: row.get("token_in"),
            token_out: row.get("token_out"),
            created_at: parse_dt(row.get::<String, _>("created_at").as_str())?,
        })
    }

    fn encode_content(&self, message_id: Uuid, plaintext_json: &str) -> Result<String> {
        match &self.crypto {
            Some(ctx) => ctx.encrypt_content(message_id, plaintext_json),
            None => Ok(plaintext_json.to_string()),
        }
    }

    async fn decode_content(
        &self,
        message_id: Uuid,
        stored: &str,
    ) -> Result<Vec<desktopmax_core::messages::ContentBlock>> {
        let json = if CryptoContext::is_encrypted_stored(stored) {
            let ctx = self.crypto.as_ref().ok_or_else(|| {
                ConversationsError::Crypto(
                    "database contains encrypted messages but encrypt_content is disabled in config"
                        .into(),
                )
            })?;
            let json = ctx.decrypt_content(message_id, stored)?;
            if CryptoContext::is_v1_stored(stored) {
                let upgraded = ctx.encrypt_content(message_id, &json)?;
                sqlx::query("UPDATE message SET content = ?1 WHERE id = ?2")
                    .bind(&upgraded)
                    .bind(message_id.to_string())
                    .execute(&self.pool)
                    .await
                    .map_err(|e| self.db_err(e))?;
            }
            json
        } else {
            stored.to_string()
        };
        serde_json::from_str(&json).map_err(|e| ConversationsError::Other(e.into()))
    }

    async fn setup_crypto(&self) -> Result<CryptoContext> {
        let row = sqlx::query(
            "SELECT kem_algorithm, kem_ciphertext, public_key FROM crypto_meta WHERE id = 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let ctx = if let Some(row) = row {
            let meta = CryptoMetaRow {
                kem_algorithm: row.get("kem_algorithm"),
                kem_ciphertext: row.get("kem_ciphertext"),
                public_key: row.get("public_key"),
            };
            CryptoContext::unlock(&meta)?
        } else {
            let (ctx, meta) = CryptoContext::initialize()?;
            sqlx::query(
                r#"
                INSERT INTO crypto_meta (id, kem_algorithm, kem_ciphertext, public_key)
                VALUES (1, ?1, ?2, ?3)
                "#,
            )
            .bind(&meta.kem_algorithm)
            .bind(&meta.kem_ciphertext)
            .bind(&meta.public_key)
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
            ctx
        };

        self.reencrypt_plaintext_messages(&ctx).await?;
        self.reencrypt_v1_messages(&ctx).await?;
        Ok(ctx)
    }

    async fn reencrypt_v1_messages(&self, ctx: &CryptoContext) -> Result<()> {
        let rows = sqlx::query("SELECT id, content FROM message")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;

        for row in rows {
            let id_str: String = row.get("id");
            let content: String = row.get("content");
            if !CryptoContext::is_v1_stored(&content) {
                continue;
            }
            let id = Uuid::parse_str(&id_str).map_err(|e| ConversationsError::Other(e.into()))?;
            let plain = ctx.decrypt_content(id, &content)?;
            let upgraded = ctx.encrypt_content(id, &plain)?;
            sqlx::query("UPDATE message SET content = ?1 WHERE id = ?2")
                .bind(&upgraded)
                .bind(&id_str)
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        Ok(())
    }

    async fn reencrypt_plaintext_messages(&self, ctx: &CryptoContext) -> Result<()> {
        let rows = sqlx::query("SELECT id, content FROM message")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;

        for row in rows {
            let id_str: String = row.get("id");
            let content: String = row.get("content");
            if CryptoContext::is_encrypted_stored(&content) {
                continue;
            }
            let id = Uuid::parse_str(&id_str).map_err(|e| ConversationsError::Other(e.into()))?;
            let encrypted = ctx.encrypt_content(id, &content)?;
            sqlx::query("UPDATE message SET content = ?1 WHERE id = ?2")
                .bind(&encrypted)
                .bind(&id_str)
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
            // Plaintext was in FTS — remove since we cannot search encrypted content
            sqlx::query("DELETE FROM message_fts WHERE message_id = ?1")
                .bind(&id_str)
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }
        Ok(())
    }

    fn db_err(&self, source: sqlx::Error) -> ConversationsError {
        ConversationsError::Database {
            path: self.db_path.display().to_string(),
            source,
        }
    }
}

fn truncate_preview(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(max).collect::<String>())
    }
}

fn resolve_database_path(configured: &str) -> PathBuf {
    if !configured.is_empty() {
        return PathBuf::from(configured);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("desktopmax")
        .join("conversations.db")
}

fn role_str(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::System => "system",
    }
}

fn parse_role(s: &str) -> Result<Role> {
    match s {
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        "system" => Ok(Role::System),
        other => Err(ConversationsError::Other(anyhow::anyhow!(
            "unknown role: {other}"
        ))),
    }
}

fn parse_dt(s: &str) -> Result<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Ok(dt.with_timezone(&Utc));
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Ok(ndt.and_utc());
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%f") {
        return Ok(ndt.and_utc());
    }
    Err(ConversationsError::Other(anyhow::anyhow!(
        "invalid datetime: {s}"
    )))
}

fn opt_uuid(s: Option<String>) -> Result<Option<Uuid>> {
    match s {
        None => Ok(None),
        Some(v) if v.is_empty() => Ok(None),
        Some(v) => Uuid::parse_str(&v)
            .map(Some)
            .map_err(|e| ConversationsError::Other(e.into())),
    }
}

fn row_to_feedback(row: &sqlx::sqlite::SqliteRow) -> Result<FeedbackRecord> {
    let kind_str: String = row.get("target_kind");
    let target_kind = FeedbackTargetKind::from_str_id(&kind_str).ok_or_else(|| {
        ConversationsError::Other(anyhow::anyhow!("unknown feedback target_kind: {kind_str}"))
    })?;
    let labels_str: String = row.get("labels");
    let labels: FeedbackLabels = serde_json::from_str(&labels_str).unwrap_or_default();
    Ok(FeedbackRecord {
        id: Uuid::parse_str(row.get::<String, _>("id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        target_kind,
        message_id: opt_uuid(row.get("message_id"))?,
        conversation_id: Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        rating: row.get("rating"),
        labels,
        comment: row.get("comment"),
        model: row.get("model"),
        provider: row.get("provider"),
        prompt_version_id: opt_uuid(row.get("prompt_version_id"))?,
        created_at: parse_dt(row.get::<String, _>("created_at").as_str())?,
        updated_at: parse_dt(row.get::<String, _>("updated_at").as_str())?,
    })
}

fn row_to_preference_pair(row: &sqlx::sqlite::SqliteRow) -> Result<PreferencePairRecord> {
    Ok(PreferencePairRecord {
        id: Uuid::parse_str(row.get::<String, _>("id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        conversation_id: Uuid::parse_str(row.get::<String, _>("conversation_id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        prompt: row.get("prompt"),
        chosen_message_id: Uuid::parse_str(row.get::<String, _>("chosen_message_id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        rejected_message_id: Uuid::parse_str(row.get::<String, _>("rejected_message_id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        source: row.get("source"),
        created_at: parse_dt(row.get::<String, _>("created_at").as_str())?,
    })
}

fn row_to_conversation(row: &sqlx::sqlite::SqliteRow) -> Result<ConversationRecord> {
    Ok(ConversationRecord {
        id: Uuid::parse_str(row.get::<String, _>("id").as_str())
            .map_err(|e| ConversationsError::Other(e.into()))?,
        title: row.get("title"),
        project_id: row.get("project_id"),
        mode: row.get("mode"),
        system_prompt_version_id: opt_uuid(row.get("system_prompt_version_id"))?,
        retention_policy: row.get("retention_policy"),
        pinned: row.get::<i64, _>("pinned") != 0,
        archived: row.get::<i64, _>("archived") != 0,
        created_at: parse_dt(row.get::<String, _>("created_at").as_str())?,
        updated_at: parse_dt(row.get::<String, _>("updated_at").as_str())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use desktopmax_core::messages::ContentBlock;
    use tempfile::TempDir;
    #[tokio::test]
    async fn round_trip_survives_restart() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("persist.db");
        let settings = ConversationsSettings {
            enabled: true,
            database_path: path.display().to_string(),
            encrypt_content: false,
        };

        let conv_id = {
            let store = ConversationStore::connect(&settings).await.unwrap();
            let conv = store
                .create_conversation(&CreateConversationInput {
                    title: Some("Test chat".into()),
                    project_id: None,
                    mode: "chat".into(),
                    system_prompt_version_id: None,
                })
                .await
                .unwrap();
            store
                .append_message(&AppendMessageInput {
                    conversation_id: conv.id,
                    role: Role::User,
                    content: vec![ContentBlock::Text {
                        text: "Hello persistence".into(),
                    }],
                    parent_id: None,
                    model: None,
                    provider: None,
                    prompt_version_id: None,
                    token_in: None,
                    token_out: None,
                })
                .await
                .unwrap();
            store
                .append_message(&AppendMessageInput {
                    conversation_id: conv.id,
                    role: Role::Assistant,
                    content: vec![ContentBlock::Text {
                        text: "Hi there".into(),
                    }],
                    parent_id: None,
                    model: Some("test-model".into()),
                    provider: Some("lmstudio".into()),
                    prompt_version_id: None,
                    token_in: Some(10),
                    token_out: Some(5),
                })
                .await
                .unwrap();
            conv.id
        };

        let store2 = ConversationStore::connect(&settings).await.unwrap();
        let loaded = store2.get_with_active_path(conv_id).await.unwrap();
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[0].searchable_text(), "Hello persistence");
        assert_eq!(loaded.messages[1].model.as_deref(), Some("test-model"));
    }

    #[tokio::test]
    async fn fts_returns_past_message() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("fts.db");
        let settings = ConversationsSettings {
            enabled: true,
            database_path: path.display().to_string(),
            encrypt_content: false,
        };
        let store = ConversationStore::connect(&settings).await.unwrap();
        let conv = store
            .create_conversation(&CreateConversationInput {
                title: None,
                project_id: None,
                mode: "chat".into(),
                system_prompt_version_id: None,
            })
            .await
            .unwrap();
        store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::User,
                content: vec![ContentBlock::Text {
                    text: "The secret keyword is xyzzyplugh".into(),
                }],
                parent_id: None,
                model: None,
                provider: None,
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();

        let hits = store.search("xyzzyplugh", 10).await.unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].conversation_id, conv.id);
    }

    #[tokio::test]
    async fn branch_fork_produces_siblings() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("branch.db");
        let settings = ConversationsSettings {
            enabled: true,
            database_path: path.display().to_string(),
            encrypt_content: false,
        };
        let store = ConversationStore::connect(&settings).await.unwrap();
        let conv = store
            .create_conversation(&CreateConversationInput {
                title: Some("Branch test".into()),
                project_id: None,
                mode: "chat".into(),
                system_prompt_version_id: None,
            })
            .await
            .unwrap();
        let user = store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::User,
                content: vec![ContentBlock::Text {
                    text: "Hello".into(),
                }],
                parent_id: None,
                model: None,
                provider: None,
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();
        let assistant_a = store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Response A".into(),
                }],
                parent_id: Some(user.id),
                model: None,
                provider: None,
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();
        let assistant_b = store
            .fork_message(&ForkMessageInput {
                source_message_id: assistant_a.id,
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Response B".into(),
                }],
                model: None,
                provider: None,
            })
            .await
            .unwrap();

        let siblings = store.list_siblings(assistant_a.id).await.unwrap();
        assert_eq!(siblings.len(), 2);

        store.set_active_branch(assistant_b.id).await.unwrap();
        let path = store.active_path(conv.id).await.unwrap();
        assert_eq!(path.len(), 2);
        assert_eq!(path[1].searchable_text(), "Response B");
    }

    #[tokio::test]
    async fn export_chatml_jsonl_validates() {
        use crate::export::chatml_line_valid;

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("export.db");
        let settings = ConversationsSettings {
            enabled: true,
            database_path: path.display().to_string(),
            encrypt_content: false,
        };
        let store = ConversationStore::connect(&settings).await.unwrap();
        let conv = store
            .create_conversation(&CreateConversationInput {
                title: Some("Export".into()),
                project_id: None,
                mode: "chat".into(),
                system_prompt_version_id: None,
            })
            .await
            .unwrap();
        store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::User,
                content: vec![ContentBlock::Text { text: "Hi".into() }],
                parent_id: None,
                model: None,
                provider: None,
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();

        let exported = store
            .export(conv.id, ExportFormat::ChatMlJsonl)
            .await
            .unwrap();
        for line in exported.lines() {
            assert!(chatml_line_valid(line));
        }
    }

    #[tokio::test]
    async fn encrypted_round_trip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("encrypted.db");
        let settings = ConversationsSettings {
            enabled: true,
            database_path: path.display().to_string(),
            encrypt_content: true,
        };

        let conv_id = {
            let store = ConversationStore::connect(&settings).await.unwrap();
            assert!(store.crypto_enabled());
            let conv = store
                .create_conversation(&CreateConversationInput {
                    title: Some("Secret".into()),
                    project_id: None,
                    mode: "chat".into(),
                    system_prompt_version_id: None,
                })
                .await
                .unwrap();
            store
                .append_message(&AppendMessageInput {
                    conversation_id: conv.id,
                    role: Role::User,
                    content: vec![ContentBlock::Text {
                        text: "classified payload".into(),
                    }],
                    parent_id: None,
                    model: None,
                    provider: None,
                    prompt_version_id: None,
                    token_in: None,
                    token_out: None,
                })
                .await
                .unwrap();
            conv.id
        };

        // Raw DB must not contain plaintext
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(false);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .unwrap();
        let raw: String = sqlx::query_scalar("SELECT content FROM message LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(raw.starts_with("enc:v2:"));
        assert!(!raw.contains("classified"));

        let store2 = ConversationStore::connect(&settings).await.unwrap();
        let loaded = store2.get_with_active_path(conv_id).await.unwrap();
        assert_eq!(loaded.messages[0].searchable_text(), "classified payload");

        // FTS disabled under encryption
        let hits = store2.search("classified", 10).await.unwrap();
        assert!(hits.is_empty());
    }

    #[tokio::test]
    async fn feedback_and_export_fixtures() {
        use crate::feedback::{validate_dpo_line, validate_kto_line, validate_sft_line};
        use crate::types::{
            FeedbackExportFormat, FeedbackLabels, FeedbackTargetKind, RecordFeedbackInput,
        };

        let dir = TempDir::new().unwrap();
        let settings = ConversationsSettings {
            enabled: true,
            database_path: dir.path().join("feedback.db").display().to_string(),
            encrypt_content: false,
        };
        let store = ConversationStore::connect(&settings).await.unwrap();
        let conv = store
            .create_conversation(&CreateConversationInput {
                title: Some("Feedback test".into()),
                project_id: None,
                mode: "chat".into(),
                system_prompt_version_id: None,
            })
            .await
            .unwrap();
        let user = store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::User,
                content: vec![ContentBlock::Text {
                    text: "Explain Rust".into(),
                }],
                parent_id: None,
                model: None,
                provider: None,
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();
        let assistant = store
            .append_message(&AppendMessageInput {
                conversation_id: conv.id,
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Rust is a systems language.".into(),
                }],
                parent_id: Some(user.id),
                model: Some("claude-test".into()),
                provider: Some("anthropic".into()),
                prompt_version_id: None,
                token_in: None,
                token_out: None,
            })
            .await
            .unwrap();
        let alt = store
            .fork_message(&ForkMessageInput {
                source_message_id: assistant.id,
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Rust emphasizes safety.".into(),
                }],
                model: None,
                provider: None,
            })
            .await
            .unwrap();

        store
            .record_feedback(&RecordFeedbackInput {
                target_kind: FeedbackTargetKind::Message,
                message_id: Some(assistant.id),
                conversation_id: conv.id,
                rating: Some(5),
                labels: FeedbackLabels {
                    helpfulness: true,
                    ..Default::default()
                },
                comment: None,
                model: Some("claude-test".into()),
                provider: Some("anthropic".into()),
                prompt_version_id: None,
            })
            .await
            .unwrap();

        store
            .materialize_preference_pairs(conv.id, user.id, assistant.id, &[alt.id], "regenerate")
            .await
            .unwrap();

        let kto = store
            .export_feedback(FeedbackExportFormat::Kto)
            .await
            .unwrap();
        for line in kto.lines().filter(|l| !l.is_empty()) {
            assert!(validate_kto_line(line));
        }
        let dpo = store
            .export_feedback(FeedbackExportFormat::Dpo)
            .await
            .unwrap();
        for line in dpo.lines().filter(|l| !l.is_empty()) {
            assert!(validate_dpo_line(line));
        }

        store
            .record_feedback(&RecordFeedbackInput {
                target_kind: FeedbackTargetKind::Conversation,
                message_id: None,
                conversation_id: conv.id,
                rating: Some(5),
                labels: FeedbackLabels::default(),
                comment: None,
                model: None,
                provider: None,
                prompt_version_id: None,
            })
            .await
            .unwrap();

        let sft = store
            .export_feedback(FeedbackExportFormat::Sft)
            .await
            .unwrap();
        for line in sft.lines().filter(|l| !l.is_empty()) {
            assert!(validate_sft_line(line));
        }

        let analytics = store.feedback_analytics().await.unwrap();
        assert!(analytics.total_feedback >= 2);
        assert!(analytics.positive_count >= 1);
    }
}

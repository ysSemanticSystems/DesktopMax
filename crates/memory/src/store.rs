use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::types::{
    ConversationRecord, ExtractedFact, MemoryCategory, MemoryFactRecord, MemorySettings,
};
use desktopmax_core::messages::Message;
use desktopmax_core::{Error, Result};

pub struct MemoryStore {
    pub(crate) pool: PgPool,
    pub(crate) settings: MemorySettings,
}

impl MemoryStore {
    pub async fn connect(settings: &MemorySettings) -> Result<Self> {
        let pool = tokio::time::timeout(
            Duration::from_secs(2),
            PgPoolOptions::new()
                .max_connections(8)
                .acquire_timeout(Duration::from_secs(2))
                .connect(&settings.database_url),
        )
        .await
        .map_err(|_| Error::Other(anyhow::anyhow!("memory db connect timed out")))?
        .map_err(|e| Error::Other(anyhow::anyhow!("memory db connect: {e}")))?;
        Ok(Self {
            pool,
            settings: settings.clone(),
        })
    }

    pub async fn health_check(database_url: &str) -> Result<String> {
        let pool = tokio::time::timeout(
            Duration::from_secs(2),
            PgPoolOptions::new()
                .max_connections(1)
                .acquire_timeout(Duration::from_secs(2))
                .connect(database_url),
        )
        .await
        .map_err(|_| Error::Other(anyhow::anyhow!("memory db connect timed out")))?
        .map_err(|e| Error::Other(anyhow::anyhow!("memory db connect: {e}")))?;

        let version: (i32,) =
            sqlx::query_as("SELECT COALESCE(MAX(version), 0) FROM schema_migrations")
                .fetch_one(&pool)
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("schema check: {e}")))?;

        let users: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
            .fetch_one(&pool)
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("users check: {e}")))?;

        Ok(format!(
            "Memory DB healthy. schema_version={}, users={}",
            version.0, users.0
        ))
    }

    pub fn settings(&self) -> &MemorySettings {
        &self.settings
    }

    pub async fn ensure_user(&self) -> Result<Uuid> {
        let row = sqlx::query(
            r#"
            INSERT INTO users (external_id, display_name)
            VALUES ($1, 'Local User')
            ON CONFLICT (external_id) DO UPDATE SET updated_at = NOW()
            RETURNING id
            "#,
        )
        .bind(&self.settings.user_external_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("ensure user: {e}")))?;

        Ok(row.get("id"))
    }

    pub async fn create_conversation(
        &self,
        user_id: Uuid,
        title: Option<&str>,
        mode: &str,
        working_directory: &str,
    ) -> Result<ConversationRecord> {
        let row = sqlx::query(
            r#"
            INSERT INTO conversations (user_id, title, mode, working_directory)
            VALUES ($1, $2, $3, $4)
            RETURNING id, user_id, title, mode
            "#,
        )
        .bind(user_id)
        .bind(title)
        .bind(mode)
        .bind(working_directory)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("create conversation: {e}")))?;

        Ok(ConversationRecord {
            id: row.get("id"),
            user_id: row.get("user_id"),
            title: row.get("title"),
            mode: row.get("mode"),
        })
    }

    pub async fn touch_conversation(
        &self,
        conversation_id: Uuid,
        title: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE conversations
            SET updated_at = NOW(), title = COALESCE($2, title)
            WHERE id = $1
            "#,
        )
        .bind(conversation_id)
        .bind(title)
        .execute(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("touch conversation: {e}")))?;
        Ok(())
    }

    pub async fn append_message(&self, conversation_id: Uuid, message: &Message) -> Result<Uuid> {
        let role = match message.role {
            desktopmax_core::messages::Role::User => "user",
            desktopmax_core::messages::Role::Assistant => "assistant",
            desktopmax_core::messages::Role::System => "system",
        };
        let content = serde_json::to_value(message)
            .map_err(|e| Error::Other(anyhow::anyhow!("serialize message: {e}")))?;
        let text = message.text();

        let row = sqlx::query(
            r#"
            INSERT INTO messages (conversation_id, role, content, text_content)
            VALUES ($1, $2, $3, $4)
            RETURNING id
            "#,
        )
        .bind(conversation_id)
        .bind(role)
        .bind(content)
        .bind(&text)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("append message: {e}")))?;

        Ok(row.get("id"))
    }

    pub async fn recent_turn_text(&self, conversation_id: Uuid, limit: i64) -> Result<String> {
        let rows = sqlx::query(
            r#"
            SELECT role, text_content
            FROM messages
            WHERE conversation_id = $1
            ORDER BY created_at DESC
            LIMIT $2
            "#,
        )
        .bind(conversation_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("recent turn: {e}")))?;

        let parts: Vec<String> = rows
            .into_iter()
            .rev()
            .map(|r| {
                let role: String = r.get("role");
                let text: String = r.get("text_content");
                format!("{role}: {text}")
            })
            .collect();
        Ok(parts.join("\n"))
    }

    pub async fn list_active_facts_by_category(
        &self,
        user_id: Uuid,
        category: MemoryCategory,
        limit: i64,
    ) -> Result<Vec<MemoryFactRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, category, object_text, subject, confidence, valid_from, valid_until
            FROM memory_facts
            WHERE user_id = $1 AND is_active = TRUE AND category = $2
            ORDER BY updated_at DESC
            LIMIT $3
            "#,
        )
        .bind(user_id)
        .bind(category.as_str())
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("list facts: {e}")))?;

        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let cat: String = r.get("category");
                Some(MemoryFactRecord {
                    id: r.get("id"),
                    category: MemoryCategory::parse_category(&cat)?,
                    object_text: r.get("object_text"),
                    subject: r.get("subject"),
                    confidence: r.get("confidence"),
                    valid_from: r.get("valid_from"),
                    valid_until: r.get("valid_until"),
                })
            })
            .collect())
    }

    pub async fn search_facts_fts(
        &self,
        user_id: Uuid,
        query: &str,
        limit: i64,
    ) -> Result<Vec<MemoryFactRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, category, object_text, subject, confidence, valid_from, valid_until,
                   ts_rank(to_tsvector('english', object_text), plainto_tsquery('english', $2)) AS rank
            FROM memory_facts
            WHERE user_id = $1
              AND is_active = TRUE
              AND to_tsvector('english', object_text) @@ plainto_tsquery('english', $2)
            ORDER BY rank DESC, updated_at DESC
            LIMIT $3
            "#,
        )
        .bind(user_id)
        .bind(query)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("search facts: {e}")))?;

        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let cat: String = r.get("category");
                Some(MemoryFactRecord {
                    id: r.get("id"),
                    category: MemoryCategory::parse_category(&cat)?,
                    object_text: r.get("object_text"),
                    subject: r.get("subject"),
                    confidence: r.get("confidence"),
                    valid_from: r.get("valid_from"),
                    valid_until: r.get("valid_until"),
                })
            })
            .collect())
    }

    pub async fn search_episodes_fts(
        &self,
        user_id: Uuid,
        query: &str,
        limit: i64,
    ) -> Result<Vec<String>> {
        let rows = sqlx::query(
            r#"
            SELECT summary, content,
                   ts_rank(to_tsvector('english', summary || ' ' || content), plainto_tsquery('english', $2)) AS rank
            FROM memory_episodes
            WHERE user_id = $1
              AND to_tsvector('english', summary || ' ' || content) @@ plainto_tsquery('english', $2)
            ORDER BY rank DESC, occurred_at DESC
            LIMIT $3
            "#,
        )
        .bind(user_id)
        .bind(query)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("search episodes: {e}")))?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let summary: String = r.get("summary");
                let content: String = r.get("content");
                if content.is_empty() {
                    summary
                } else {
                    format!("{summary} — {content}")
                }
            })
            .collect())
    }

    pub async fn apply_extraction(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        source_message_id: Option<Uuid>,
        facts: &[ExtractedFact],
        episode_summary: Option<&str>,
        episode_content: Option<&str>,
    ) -> Result<(usize, usize)> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("tx begin: {e}")))?;

        let job_id = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO memory_extraction_jobs (conversation_id, message_id, status)
            VALUES ($1, $2, 'running')
            RETURNING id
            "#,
        )
        .bind(conversation_id)
        .bind(source_message_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("job insert: {e}")))?;

        let mut facts_written = 0usize;
        for fact in facts {
            if fact.object_text.trim().is_empty() {
                continue;
            }
            let category =
                MemoryCategory::parse_category(&fact.category).unwrap_or(MemoryCategory::Profile);
            let confidence = fact.confidence.unwrap_or(0.75);

            if let Some(old_text) = &fact.supersedes_text {
                sqlx::query(
                    r#"
                    UPDATE memory_facts
                    SET is_active = FALSE,
                        valid_until = NOW(),
                        updated_at = NOW()
                    WHERE user_id = $1
                      AND is_active = TRUE
                      AND object_text ILIKE '%' || $2 || '%'
                    "#,
                )
                .bind(user_id)
                .bind(old_text)
                .execute(&mut *tx)
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("supersede: {e}")))?;
            }

            let new_id = sqlx::query_scalar::<_, Uuid>(
                r#"
                INSERT INTO memory_facts (
                    user_id, conversation_id, source_message_id,
                    category, subject, predicate, object_text, confidence,
                    valid_from, valid_until
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8,
                        COALESCE($9::timestamptz, NOW()), $10::timestamptz)
                RETURNING id
                "#,
            )
            .bind(user_id)
            .bind(conversation_id)
            .bind(source_message_id)
            .bind(category.as_str())
            .bind(&fact.subject)
            .bind(&fact.predicate)
            .bind(&fact.object_text)
            .bind(confidence)
            .bind(&fact.valid_from)
            .bind(&fact.valid_until)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("insert fact: {e}")))?;

            if let Some(entities) = &fact.entities {
                for entity_name in entities {
                    let trimmed = entity_name.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let entity_id = sqlx::query_scalar::<_, Uuid>(
                        r#"
                        INSERT INTO memory_entities (user_id, name)
                        VALUES ($1, $2)
                        ON CONFLICT (user_id, name) DO UPDATE SET updated_at = NOW()
                        RETURNING id
                        "#,
                    )
                    .bind(user_id)
                    .bind(trimmed)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| Error::Other(anyhow::anyhow!("entity upsert: {e}")))?;

                    sqlx::query(
                        "INSERT INTO memory_fact_entities (fact_id, entity_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                    )
                    .bind(new_id)
                    .bind(entity_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| Error::Other(anyhow::anyhow!("link entity: {e}")))?;
                }
            }

            facts_written += 1;
        }

        let mut episodes_written = 0usize;
        if let Some(summary) = episode_summary {
            if !summary.trim().is_empty() {
                sqlx::query(
                    r#"
                    INSERT INTO memory_episodes (user_id, conversation_id, summary, content, occurred_at)
                    VALUES ($1, $2, $3, $4, NOW())
                    "#,
                )
                .bind(user_id)
                .bind(conversation_id)
                .bind(summary)
                .bind(episode_content.unwrap_or(""))
                .execute(&mut *tx)
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("insert episode: {e}")))?;
                episodes_written = 1;
            }
        }

        sqlx::query(
            r#"
            UPDATE memory_extraction_jobs
            SET status = 'completed',
                facts_written = $2,
                episodes_written = $3,
                completed_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(job_id)
        .bind(facts_written as i32)
        .bind(episodes_written as i32)
        .execute(&mut *tx)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("job complete: {e}")))?;

        tx.commit()
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("tx commit: {e}")))?;

        Ok((facts_written, episodes_written))
    }

    pub async fn stats(&self, user_id: Uuid) -> Result<(i64, i64, i64, i64)> {
        let conversations: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM conversations WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("stats: {e}")))?;

        let messages: (i64,) = sqlx::query_as(
            r#"
            SELECT COUNT(*) FROM messages m
            JOIN conversations c ON c.id = m.conversation_id
            WHERE c.user_id = $1
            "#,
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("stats: {e}")))?;

        let facts: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM memory_facts WHERE user_id = $1 AND is_active = TRUE",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("stats: {e}")))?;

        let episodes: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM memory_episodes WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("stats: {e}")))?;

        Ok((conversations.0, messages.0, facts.0, episodes.0))
    }

    pub async fn list_all_active_facts(&self, user_id: Uuid) -> Result<Vec<MemoryFactRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, category, object_text, subject, confidence, valid_from, valid_until
            FROM memory_facts
            WHERE user_id = $1 AND is_active = TRUE
            ORDER BY category, updated_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("list all facts: {e}")))?;

        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let cat: String = r.get("category");
                Some(MemoryFactRecord {
                    id: r.get("id"),
                    category: MemoryCategory::parse_category(&cat)?,
                    object_text: r.get("object_text"),
                    subject: r.get("subject"),
                    confidence: r.get("confidence"),
                    valid_from: r.get("valid_from"),
                    valid_until: r.get("valid_until"),
                })
            })
            .collect())
    }

    pub async fn merge_facts(
        &self,
        user_id: Uuid,
        canonical_id: Uuid,
        merged_id: Uuid,
        reason: &str,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;

        sqlx::query(
            r#"
            UPDATE memory_facts
            SET is_active = FALSE,
                valid_until = NOW(),
                superseded_by = $3,
                updated_at = NOW()
            WHERE id = $2 AND user_id = $1
            "#,
        )
        .bind(user_id)
        .bind(merged_id)
        .bind(canonical_id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        sqlx::query(
            r#"
            INSERT INTO memory_fact_merges (user_id, canonical_fact_id, merged_fact_ids, merge_reason)
            VALUES ($1, $2, ARRAY[$3]::uuid[], $4)
            "#,
        )
        .bind(user_id)
        .bind(canonical_id)
        .bind(merged_id)
        .bind(reason)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn supersede_fact(
        &self,
        user_id: Uuid,
        older_id: Uuid,
        newer_id: Uuid,
        reason: &str,
    ) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_facts
            SET valid_until = NOW(),
                superseded_by = $3,
                is_active = FALSE,
                updated_at = NOW()
            WHERE id = $2 AND user_id = $1
            "#,
        )
        .bind(user_id)
        .bind(older_id)
        .bind(newer_id)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;

        sqlx::query(
            r#"
            INSERT INTO memory_fact_merges (user_id, canonical_fact_id, merged_fact_ids, merge_reason)
            VALUES ($1, $2, ARRAY[$3]::uuid[], $4)
            "#,
        )
        .bind(user_id)
        .bind(newer_id)
        .bind(older_id)
        .bind(reason)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(())
    }

    pub async fn create_resolution_question(
        &self,
        user_id: Uuid,
        question: &crate::types::ResolutionQuestion,
    ) -> Result<Uuid> {
        let options = serde_json::to_value(&question.options)
            .map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
        let row = sqlx::query(
            r#"
            INSERT INTO memory_resolution_questions (id, user_id, question_text, fact_ids, options)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id
            "#,
        )
        .bind(question.id)
        .bind(user_id)
        .bind(&question.question_text)
        .bind(&question.fact_ids)
        .bind(options)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(row.get("id"))
    }

    pub async fn has_pending_resolution_for_facts(&self, fact_ids: &[Uuid]) -> Result<bool> {
        let row: (bool,) = sqlx::query_as(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM memory_resolution_questions
                WHERE status = 'pending' AND fact_ids && $1::uuid[]
            )
            "#,
        )
        .bind(fact_ids)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(row.0)
    }

    pub async fn list_pending_resolutions(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<crate::types::ResolutionQuestion>> {
        let rows = sqlx::query(
            r#"
            SELECT id, question_text, fact_ids, options
            FROM memory_resolution_questions
            WHERE user_id = $1 AND status = 'pending'
            ORDER BY created_at ASC
            LIMIT 10
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let options: Vec<crate::types::ResolutionOption> =
                    serde_json::from_value(r.get("options")).unwrap_or_default();
                crate::types::ResolutionQuestion {
                    id: r.get("id"),
                    question_text: r.get("question_text"),
                    fact_ids: r.get("fact_ids"),
                    options,
                }
            })
            .collect())
    }

    pub async fn get_resolution_question(
        &self,
        user_id: Uuid,
        question_id: Uuid,
    ) -> Result<Option<crate::types::ResolutionQuestion>> {
        let row = sqlx::query(
            r#"
            SELECT id, question_text, fact_ids, options
            FROM memory_resolution_questions
            WHERE user_id = $1 AND id = $2
            "#,
        )
        .bind(user_id)
        .bind(question_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(row.map(|r| {
            let options: Vec<crate::types::ResolutionOption> =
                serde_json::from_value(r.get("options")).unwrap_or_default();
            crate::types::ResolutionQuestion {
                id: r.get("id"),
                question_text: r.get("question_text"),
                fact_ids: r.get("fact_ids"),
                options,
            }
        }))
    }

    pub async fn resolve_question(
        &self,
        question_id: Uuid,
        option_id: &str,
        resolution: serde_json::Value,
    ) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_resolution_questions
            SET status = 'resolved',
                resolution = $2,
                resolved_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(question_id)
        .bind(serde_json::json!({ "option_id": option_id, "detail": resolution }))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn dismiss_resolution(&self, question_id: Uuid, option_id: &str) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_resolution_questions
            SET status = 'dismissed',
                resolution = $2,
                resolved_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(question_id)
        .bind(serde_json::json!({ "option_id": option_id }))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn newer_fact_id(&self, a: Uuid, b: Uuid) -> Result<Uuid> {
        let row = sqlx::query(
            r#"
            SELECT id FROM memory_facts
            WHERE id = ANY(ARRAY[$1, $2]::uuid[])
            ORDER BY valid_from DESC
            LIMIT 1
            "#,
        )
        .bind(a)
        .bind(b)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.get("id"))
    }

    pub async fn older_fact_id(&self, a: Uuid, b: Uuid) -> Result<Uuid> {
        let row = sqlx::query(
            r#"
            SELECT id FROM memory_facts
            WHERE id = ANY(ARRAY[$1, $2]::uuid[])
            ORDER BY valid_from ASC
            LIMIT 1
            "#,
        )
        .bind(a)
        .bind(b)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.get("id"))
    }

    pub async fn longer_fact_id(&self, a: Uuid, b: Uuid) -> Result<Uuid> {
        let rows = sqlx::query(
            r#"
            SELECT id, length(object_text) AS len
            FROM memory_facts
            WHERE id = ANY(ARRAY[$1, $2]::uuid[])
            ORDER BY len DESC
            LIMIT 1
            "#,
        )
        .bind(a)
        .bind(b)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.get("id"))
    }

    // --- Pending approval queue ---

    pub async fn queue_extracted_facts(
        &self,
        user_id: Uuid,
        conversation_id: Uuid,
        source_message_id: Option<Uuid>,
        facts: &[ExtractedFact],
    ) -> Result<usize> {
        let mut queued = 0usize;
        for fact in facts {
            if fact.object_text.trim().is_empty() {
                continue;
            }
            let category =
                MemoryCategory::parse_category(&fact.category).unwrap_or(MemoryCategory::Profile);
            sqlx::query(
                r#"
                INSERT INTO memory_pending (
                    user_id, conversation_id, source_message_id,
                    category, subject, object_text, confidence
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(user_id)
            .bind(conversation_id)
            .bind(source_message_id)
            .bind(category.as_str())
            .bind(&fact.subject)
            .bind(&fact.object_text)
            .bind(fact.confidence.unwrap_or(0.75))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
            queued += 1;
        }
        Ok(queued)
    }

    pub async fn count_pending(&self, user_id: Uuid) -> Result<i64> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM memory_pending WHERE user_id = $1 AND status = 'pending'",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.0)
    }

    pub async fn list_pending(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<crate::types::PendingMemoryRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, category, object_text, subject, confidence, created_at
            FROM memory_pending
            WHERE user_id = $1 AND status = 'pending'
            ORDER BY created_at ASC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let cat: String = r.get("category");
                Some(crate::types::PendingMemoryRecord {
                    id: r.get("id"),
                    category: MemoryCategory::parse_category(&cat)?,
                    object_text: r.get("object_text"),
                    subject: r.get("subject"),
                    confidence: r.get("confidence"),
                    created_at: r.get("created_at"),
                })
            })
            .collect())
    }

    pub async fn approve_pending(&self, user_id: Uuid, pending_id: Uuid) -> Result<Uuid> {
        let row = sqlx::query(
            r#"
            SELECT conversation_id, source_message_id, category, subject, object_text, confidence
            FROM memory_pending
            WHERE id = $1 AND user_id = $2 AND status = 'pending'
            "#,
        )
        .bind(pending_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?
        .ok_or_else(|| Error::Other(anyhow::anyhow!("pending memory not found")))?;

        let conversation_id: Option<Uuid> = row.get("conversation_id");
        let source_message_id: Option<Uuid> = row.get("source_message_id");
        let category: String = row.get("category");
        let subject: Option<String> = row.get("subject");
        let object_text: String = row.get("object_text");
        let confidence: f32 = row.get("confidence");

        let fact_id = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO memory_facts (
                user_id, conversation_id, source_message_id,
                category, subject, object_text, confidence
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id
            "#,
        )
        .bind(user_id)
        .bind(conversation_id)
        .bind(source_message_id)
        .bind(&category)
        .bind(&subject)
        .bind(&object_text)
        .bind(confidence)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;

        sqlx::query(
            r#"
            UPDATE memory_pending
            SET status = 'approved', reviewed_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(pending_id)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;

        Ok(fact_id)
    }

    pub async fn reject_pending(&self, user_id: Uuid, pending_id: Uuid) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_pending
            SET status = 'rejected', reviewed_at = NOW()
            WHERE id = $1 AND user_id = $2 AND status = 'pending'
            "#,
        )
        .bind(pending_id)
        .bind(user_id)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn update_pending_text(
        &self,
        user_id: Uuid,
        pending_id: Uuid,
        object_text: &str,
    ) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_pending
            SET object_text = $3
            WHERE id = $1 AND user_id = $2 AND status = 'pending'
            "#,
        )
        .bind(pending_id)
        .bind(user_id)
        .bind(object_text)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn add_manual_fact(
        &self,
        user_id: Uuid,
        category: MemoryCategory,
        object_text: &str,
        subject: Option<&str>,
    ) -> Result<Uuid> {
        let id = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO memory_facts (user_id, category, subject, object_text, confidence)
            VALUES ($1, $2, $3, $4, 1.0)
            RETURNING id
            "#,
        )
        .bind(user_id)
        .bind(category.as_str())
        .bind(subject)
        .bind(object_text)
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(id)
    }

    pub async fn delete_active_fact(&self, user_id: Uuid, fact_id: Uuid) -> Result<()> {
        sqlx::query(
            r#"
            UPDATE memory_facts
            SET is_active = FALSE, valid_until = NOW(), updated_at = NOW()
            WHERE id = $2 AND user_id = $1
            "#,
        )
        .bind(user_id)
        .bind(fact_id)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}

fn db_err(e: sqlx::Error) -> Error {
    Error::Other(anyhow::anyhow!("{e}"))
}

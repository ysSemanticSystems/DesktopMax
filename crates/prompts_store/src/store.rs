use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use crate::diff::diff_versions;
use crate::error::{PromptsError, Result};
use crate::types::{
    CreatePromptInput, CreateVersionInput, DiffLine, PromptRecord, PromptSearchHit, PromptVariable,
    PromptVersionRecord, PromptWithVersion, PromptsSettings, VersionSource,
};

pub struct PromptStore {
    pool: SqlitePool,
    db_path: PathBuf,
}

impl PromptStore {
    pub async fn connect(settings: &PromptsSettings) -> Result<Self> {
        let db_path = resolve_database_path(&settings.database_path);
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                PromptsError::Other(anyhow::anyhow!(
                    "failed to create prompts db directory {}: {e}",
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
            .map_err(|e| PromptsError::Database {
                path: db_path.display().to_string(),
                source: e,
            })?;

        let store = Self { pool, db_path };
        store.migrate().await?;
        Ok(store)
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

        let migrations: &[(&str, i32)] = &[(include_str!("../migrations/sqlite/001_init.sql"), 1)];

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

            sqlx::query("INSERT INTO schema_migrations (version) VALUES (?1)")
                .bind(version)
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        }

        self.migrate_conversation_prompt_use_log().await?;
        Ok(())
    }

    /// Migration 002: recreate `conversation_prompt_use` as append-only log (id PK).
    async fn migrate_conversation_prompt_use_log(&self) -> Result<()> {
        let applied: Option<i32> =
            sqlx::query_scalar("SELECT version FROM schema_migrations WHERE version = 2")
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
        if applied.is_some() {
            return Ok(());
        }

        let has_id: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM pragma_table_info('conversation_prompt_use') WHERE name = 'id' LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        if has_id.is_some() {
            sqlx::query("INSERT INTO schema_migrations (version) VALUES (2)")
                .execute(&self.pool)
                .await
                .map_err(|e| self.db_err(e))?;
            return Ok(());
        }

        let table_exists: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'conversation_prompt_use' LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        if table_exists.is_some() {
            let legacy_sql =
                include_str!("../migrations/sqlite/002_conversation_prompt_use_log.sql");
            for statement in legacy_sql
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                sqlx::query(statement)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| self.db_err(e))?;
            }
        }

        sqlx::query("INSERT INTO schema_migrations (version) VALUES (2)")
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    fn db_err(&self, source: sqlx::Error) -> PromptsError {
        PromptsError::Database {
            path: self.db_path.display().to_string(),
            source,
        }
    }

    #[cfg(test)]
    fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub async fn list_prompts(
        &self,
        include_archived: bool,
        limit: i64,
    ) -> Result<Vec<PromptRecord>> {
        let rows = if include_archived {
            sqlx::query(
                r#"
                SELECT id, slug, title, namespace, folder_path, kind, current_version_id,
                       is_vendored, archived, created_at, updated_at
                FROM prompt
                ORDER BY updated_at DESC
                LIMIT ?1
                "#,
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
        } else {
            sqlx::query(
                r#"
                SELECT id, slug, title, namespace, folder_path, kind, current_version_id,
                       is_vendored, archived, created_at, updated_at
                FROM prompt
                WHERE archived = 0
                ORDER BY updated_at DESC
                LIMIT ?1
                "#,
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await
        }
        .map_err(|e| self.db_err(e))?;

        let mut out = Vec::new();
        for row in rows {
            out.push(self.row_to_prompt(&row).await?);
        }
        Ok(out)
    }

    pub async fn get_by_slug(&self, slug: &str) -> Result<Option<PromptRecord>> {
        let row = sqlx::query(
            r#"
            SELECT id, slug, title, namespace, folder_path, kind, current_version_id,
                   is_vendored, archived, created_at, updated_at
            FROM prompt WHERE slug = ?1
            "#,
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        match row {
            Some(r) => Ok(Some(self.row_to_prompt(&r).await?)),
            None => Ok(None),
        }
    }

    pub async fn get_prompt(&self, id: Uuid) -> Result<PromptRecord> {
        let row = sqlx::query(
            r#"
            SELECT id, slug, title, namespace, folder_path, kind, current_version_id,
                   is_vendored, archived, created_at, updated_at
            FROM prompt WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?
        .ok_or_else(|| PromptsError::NotFound(id.to_string()))?;

        self.row_to_prompt(&row).await
    }

    pub async fn get_with_current(&self, id: Uuid) -> Result<PromptWithVersion> {
        let prompt = self.get_prompt(id).await?;
        let version_id = prompt
            .current_version_id
            .ok_or_else(|| PromptsError::NotFound(format!("no current version for {id}")))?;
        let version = self.get_version(version_id).await?;
        Ok(PromptWithVersion { prompt, version })
    }

    pub async fn get_version(&self, id: Uuid) -> Result<PromptVersionRecord> {
        let row = sqlx::query(
            r#"
            SELECT id, prompt_id, version, body, variables, parent_version_id,
                   source, eval_score, note, created_at
            FROM prompt_version WHERE id = ?1
            "#,
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?
        .ok_or_else(|| PromptsError::NotFound(id.to_string()))?;

        self.row_to_version(&row)
    }

    pub async fn list_versions(&self, prompt_id: Uuid) -> Result<Vec<PromptVersionRecord>> {
        let rows = sqlx::query(
            r#"
            SELECT id, prompt_id, version, body, variables, parent_version_id,
                   source, eval_score, note, created_at
            FROM prompt_version
            WHERE prompt_id = ?1
            ORDER BY version DESC
            "#,
        )
        .bind(prompt_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        rows.iter().map(|r| self.row_to_version(r)).collect()
    }

    pub async fn create_prompt(
        &self,
        input: &CreatePromptInput,
        is_vendored: bool,
        source: VersionSource,
    ) -> Result<PromptWithVersion> {
        if self.get_by_slug(&input.slug).await?.is_some() {
            return Err(PromptsError::SlugExists(input.slug.clone()));
        }

        let prompt_id = Uuid::new_v4();
        let version_id = Uuid::new_v4();
        let now = Utc::now();
        let namespace = input.namespace.clone().unwrap_or_else(|| "user".into());
        let folder_path = input.folder_path.clone().unwrap_or_default();
        let kind = input.kind.clone().unwrap_or_else(|| "system".into());
        let variables_json = serde_json::to_string(&input.variables)
            .map_err(|e| PromptsError::Other(anyhow::anyhow!("serialize variables: {e}")))?;

        let mut tx = self.pool.begin().await.map_err(|e| self.db_err(e))?;

        sqlx::query(
            r#"
            INSERT INTO prompt (
                id, slug, title, namespace, folder_path, kind, current_version_id,
                is_vendored, archived, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?9)
            "#,
        )
        .bind(prompt_id.to_string())
        .bind(&input.slug)
        .bind(&input.title)
        .bind(&namespace)
        .bind(&folder_path)
        .bind(&kind)
        .bind(version_id.to_string())
        .bind(is_vendored as i32)
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err(e))?;

        sqlx::query(
            r#"
            INSERT INTO prompt_version (
                id, prompt_id, version, body, variables, parent_version_id,
                source, eval_score, note, created_at
            ) VALUES (?1, ?2, 1, ?3, ?4, NULL, ?5, NULL, ?6, ?7)
            "#,
        )
        .bind(version_id.to_string())
        .bind(prompt_id.to_string())
        .bind(&input.body)
        .bind(&variables_json)
        .bind(source.as_str())
        .bind(&input.note)
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err(e))?;

        for tag in &input.tags {
            sqlx::query("INSERT INTO prompt_tag (prompt_id, tag) VALUES (?1, ?2)")
                .bind(prompt_id.to_string())
                .bind(tag)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.db_err(e))?;
        }

        self.index_fts_tx(&mut tx, prompt_id, &input.title, &input.body)
            .await?;

        tx.commit().await.map_err(|e| self.db_err(e))?;

        self.get_with_current(prompt_id).await
    }

    pub async fn fork_prompt(
        &self,
        source_id: Uuid,
        new_slug: Option<String>,
        new_title: Option<String>,
    ) -> Result<PromptWithVersion> {
        let source = self.get_with_current(source_id).await?;
        let slug = new_slug
            .unwrap_or_else(|| crate::import::fork_slug(&source.prompt.slug.replace('/', "-")));
        let title = new_title.unwrap_or_else(|| format!("{} (fork)", source.prompt.title));

        self.create_prompt(
            &CreatePromptInput {
                slug,
                title,
                namespace: Some("user".into()),
                folder_path: Some(source.prompt.folder_path.clone()),
                kind: Some(source.prompt.kind.clone()),
                body: source.version.body.clone(),
                variables: source.version.variables.clone(),
                tags: source.prompt.tags.clone(),
                note: Some(format!("Forked from {}", source.prompt.slug)),
            },
            false,
            VersionSource::Fork,
        )
        .await
    }

    pub async fn create_version(&self, input: &CreateVersionInput) -> Result<PromptVersionRecord> {
        let prompt = self.get_prompt(input.prompt_id).await?;
        if prompt.is_vendored {
            return Err(PromptsError::VendoredReadOnly(prompt.slug));
        }

        let next_version: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM prompt_version WHERE prompt_id = ?1",
        )
        .bind(input.prompt_id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;

        let version_id = Uuid::new_v4();
        let now = Utc::now();
        let variables_json = serde_json::to_string(&input.variables)
            .map_err(|e| PromptsError::Other(anyhow::anyhow!("serialize variables: {e}")))?;

        let mut tx = self.pool.begin().await.map_err(|e| self.db_err(e))?;

        sqlx::query(
            r#"
            INSERT INTO prompt_version (
                id, prompt_id, version, body, variables, parent_version_id,
                source, eval_score, note, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9)
            "#,
        )
        .bind(version_id.to_string())
        .bind(input.prompt_id.to_string())
        .bind(next_version)
        .bind(&input.body)
        .bind(&variables_json)
        .bind(input.parent_version_id.map(|u| u.to_string()))
        .bind(input.source.as_str())
        .bind(&input.note)
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err(e))?;

        sqlx::query("UPDATE prompt SET current_version_id = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(version_id.to_string())
            .bind(now.to_rfc3339())
            .bind(input.prompt_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| self.db_err(e))?;

        self.reindex_fts_tx(&mut tx, input.prompt_id).await?;

        tx.commit().await.map_err(|e| self.db_err(e))?;

        self.get_version(version_id).await
    }

    pub async fn set_current_version(
        &self,
        prompt_id: Uuid,
        version_id: Uuid,
    ) -> Result<PromptWithVersion> {
        let prompt = self.get_prompt(prompt_id).await?;
        if prompt.is_vendored {
            return Err(PromptsError::VendoredReadOnly(prompt.slug));
        }
        let version = self.get_version(version_id).await?;
        if version.prompt_id != prompt_id {
            return Err(PromptsError::NotFound(format!(
                "version {version_id} not owned by prompt {prompt_id}"
            )));
        }

        sqlx::query("UPDATE prompt SET current_version_id = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(version_id.to_string())
            .bind(Utc::now().to_rfc3339())
            .bind(prompt_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;

        self.get_with_current(prompt_id).await
    }

    pub async fn search(&self, query: &str, limit: i64) -> Result<Vec<PromptSearchHit>> {
        let fts_query = query
            .split_whitespace()
            .map(|w| format!("\"{}\"", w.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" AND ");

        let rows = if fts_query.is_empty() {
            Vec::new()
        } else {
            sqlx::query(
                r#"
                SELECT f.prompt_id, snippet(prompt_fts, 2, '…', '…', '…', 32) AS snippet
                FROM prompt_fts f
                WHERE prompt_fts MATCH ?1
                LIMIT ?2
                "#,
            )
            .bind(&fts_query)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?
        };

        let mut hits = Vec::new();
        for row in rows {
            let prompt_id: String = row.get("prompt_id");
            let snippet: String = row.get("snippet");
            let pid = Uuid::parse_str(&prompt_id)
                .map_err(|e| PromptsError::Other(anyhow::anyhow!("bad prompt id: {e}")))?;
            let prompt = self.get_prompt(pid).await?;
            hits.push(PromptSearchHit {
                prompt_id: pid,
                slug: prompt.slug,
                title: prompt.title,
                snippet,
                is_vendored: prompt.is_vendored,
                tags: prompt.tags,
            });
        }
        Ok(hits)
    }

    pub async fn diff(&self, from_id: Uuid, to_id: Uuid) -> Result<Vec<DiffLine>> {
        let from = self.get_version(from_id).await?;
        let to = self.get_version(to_id).await?;
        Ok(diff_versions(&from.body, &to.body))
    }

    pub async fn record_conversation_use(
        &self,
        conversation_id: Uuid,
        version_id: Uuid,
    ) -> Result<()> {
        sqlx::query(
            r#"
            INSERT INTO conversation_prompt_use (id, conversation_id, prompt_version_id, used_at)
            VALUES (?1, ?2, ?3, datetime('now'))
            "#,
        )
        .bind(Uuid::new_v4().to_string())
        .bind(conversation_id.to_string())
        .bind(version_id.to_string())
        .execute(&self.pool)
        .await
        .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    pub async fn resolve_version_body(
        &self,
        version_id: Uuid,
        values: &HashMap<String, String>,
    ) -> Result<String> {
        let version = self.get_version(version_id).await?;
        if version.variables.is_empty() {
            return Ok(version.body);
        }
        crate::variables::apply_variables(&version.body, &version.variables, values)
    }

    async fn row_to_prompt(&self, row: &sqlx::sqlite::SqliteRow) -> Result<PromptRecord> {
        let id: String = row.get("id");
        let current_version_id: Option<String> = row.get("current_version_id");
        let tags = self.list_tags(Uuid::parse_str(&id).unwrap()).await?;
        Ok(PromptRecord {
            id: Uuid::parse_str(&id).map_err(|e| PromptsError::Other(anyhow::anyhow!("{e}")))?,
            slug: row.get("slug"),
            title: row.get("title"),
            namespace: row.get("namespace"),
            folder_path: row.get("folder_path"),
            kind: row.get("kind"),
            current_version_id: current_version_id.and_then(|s| Uuid::parse_str(&s).ok()),
            is_vendored: row.get::<i32, _>("is_vendored") != 0,
            archived: row.get::<i32, _>("archived") != 0,
            tags,
            created_at: parse_dt(row.get::<String, _>("created_at"))?,
            updated_at: parse_dt(row.get::<String, _>("updated_at"))?,
        })
    }

    fn row_to_version(&self, row: &sqlx::sqlite::SqliteRow) -> Result<PromptVersionRecord> {
        let variables_raw: String = row.get("variables");
        let variables: Vec<PromptVariable> =
            serde_json::from_str(&variables_raw).unwrap_or_default();
        let parent: Option<String> = row.get("parent_version_id");
        let source_str: String = row.get("source");
        Ok(PromptVersionRecord {
            id: Uuid::parse_str(&row.get::<String, _>("id"))
                .map_err(|e| PromptsError::Other(anyhow::anyhow!("{e}")))?,
            prompt_id: Uuid::parse_str(&row.get::<String, _>("prompt_id"))
                .map_err(|e| PromptsError::Other(anyhow::anyhow!("{e}")))?,
            version: row.get("version"),
            body: row.get("body"),
            variables,
            parent_version_id: parent.and_then(|s| Uuid::parse_str(&s).ok()),
            source: VersionSource::from_str_id(&source_str).unwrap_or(VersionSource::Manual),
            eval_score: row.get("eval_score"),
            note: row.get("note"),
            created_at: parse_dt(row.get::<String, _>("created_at"))?,
        })
    }

    async fn list_tags(&self, prompt_id: Uuid) -> Result<Vec<String>> {
        let rows = sqlx::query("SELECT tag FROM prompt_tag WHERE prompt_id = ?1 ORDER BY tag")
            .bind(prompt_id.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(|e| self.db_err(e))?;
        Ok(rows.iter().map(|r| r.get::<String, _>("tag")).collect())
    }

    async fn index_fts_tx(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        prompt_id: Uuid,
        title: &str,
        body: &str,
    ) -> Result<()> {
        sqlx::query("DELETE FROM prompt_fts WHERE prompt_id = ?1")
            .bind(prompt_id.to_string())
            .execute(&mut **tx)
            .await
            .map_err(|e| self.db_err(e))?;
        sqlx::query("INSERT INTO prompt_fts (prompt_id, title, body_text) VALUES (?1, ?2, ?3)")
            .bind(prompt_id.to_string())
            .bind(title)
            .bind(body)
            .execute(&mut **tx)
            .await
            .map_err(|e| self.db_err(e))?;
        Ok(())
    }

    async fn reindex_fts_tx(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        prompt_id: Uuid,
    ) -> Result<()> {
        let prompt = sqlx::query("SELECT title, current_version_id FROM prompt WHERE id = ?1")
            .bind(prompt_id.to_string())
            .fetch_one(&mut **tx)
            .await
            .map_err(|e| self.db_err(e))?;
        let title: String = prompt.get("title");
        let version_id: Option<String> = prompt.get("current_version_id");
        let body = if let Some(vid) = version_id {
            let row = sqlx::query("SELECT body FROM prompt_version WHERE id = ?1")
                .bind(vid)
                .fetch_one(&mut **tx)
                .await
                .map_err(|e| self.db_err(e))?;
            row.get::<String, _>("body")
        } else {
            String::new()
        };
        self.index_fts_tx(tx, prompt_id, &title, &body).await
    }
}

fn resolve_database_path(configured: &str) -> PathBuf {
    if !configured.is_empty() {
        return PathBuf::from(configured);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("desktopmax")
        .join("prompts.db")
}

fn parse_dt(s: String) -> Result<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(&s) {
        return Ok(dt.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S")
        .map(|n| n.and_utc())
        .map_err(|e| PromptsError::Other(anyhow::anyhow!("parse datetime {s}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CreateVersionInput, PromptVariable, VersionSource};

    async fn test_store() -> (PromptStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let settings = PromptsSettings {
            database_path: dir.path().join("p.db").display().to_string(),
            ..Default::default()
        };
        let store = PromptStore::connect(&settings).await.unwrap();
        (store, dir)
    }

    #[tokio::test]
    async fn rollback_updates_current_version() {
        let (store, _dir) = test_store().await;
        let created = store
            .create_prompt(
                &CreatePromptInput {
                    slug: "test/rollback".into(),
                    title: "Rollback".into(),
                    namespace: None,
                    folder_path: None,
                    kind: None,
                    body: "version one".into(),
                    variables: Vec::new(),
                    tags: vec![],
                    note: None,
                },
                false,
                VersionSource::Manual,
            )
            .await
            .unwrap();
        let v1_id = created.version.id;
        let v2 = store
            .create_version(&CreateVersionInput {
                prompt_id: created.prompt.id,
                body: "version two".into(),
                variables: Vec::new(),
                source: VersionSource::Manual,
                parent_version_id: Some(v1_id),
                note: None,
            })
            .await
            .unwrap();
        assert_eq!(v2.version, 2);
        store
            .set_current_version(created.prompt.id, v1_id)
            .await
            .unwrap();
        let current = store.get_with_current(created.prompt.id).await.unwrap();
        assert_eq!(current.version.id, v1_id);
        assert_eq!(current.version.body, "version one");
    }

    #[tokio::test]
    async fn conversation_use_append_only_log() {
        let (store, _dir) = test_store().await;
        let created = store
            .create_prompt(
                &CreatePromptInput {
                    slug: "test/use-log".into(),
                    title: "Use log".into(),
                    namespace: None,
                    folder_path: None,
                    kind: None,
                    body: "body".into(),
                    variables: Vec::new(),
                    tags: vec![],
                    note: None,
                },
                false,
                VersionSource::Manual,
            )
            .await
            .unwrap();
        let conv_id = Uuid::new_v4();
        let version_id = created.version.id;
        store
            .record_conversation_use(conv_id, version_id)
            .await
            .unwrap();
        store
            .record_conversation_use(conv_id, version_id)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM conversation_prompt_use WHERE conversation_id = ?1 AND prompt_version_id = ?2",
        )
        .bind(conv_id.to_string())
        .bind(version_id.to_string())
        .fetch_one(store.pool())
        .await
        .unwrap();
        assert_eq!(count, 2);
    }

    #[tokio::test]
    async fn fork_creates_editable_copy() {
        let (store, _dir) = test_store().await;
        let vendored = store
            .create_prompt(
                &CreatePromptInput {
                    slug: "vendored/chat".into(),
                    title: "Chat".into(),
                    namespace: Some("vendored".into()),
                    folder_path: None,
                    kind: None,
                    body: "seed".into(),
                    variables: vec![PromptVariable::Text {
                        name: "tone".into(),
                        default: "casual".into(),
                    }],
                    tags: vec!["chat".into()],
                    note: None,
                },
                true,
                VersionSource::Import,
            )
            .await
            .unwrap();
        let forked = store
            .fork_prompt(vendored.prompt.id, None, None)
            .await
            .unwrap();
        assert!(!forked.prompt.is_vendored);
        assert_ne!(forked.prompt.slug, vendored.prompt.slug);
    }
}

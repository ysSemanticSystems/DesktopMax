CREATE TABLE IF NOT EXISTS prompt (
    id TEXT PRIMARY KEY NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    namespace TEXT NOT NULL DEFAULT 'user',
    folder_path TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT 'system',
    current_version_id TEXT,
    is_vendored INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS prompt_version (
    id TEXT PRIMARY KEY NOT NULL,
    prompt_id TEXT NOT NULL REFERENCES prompt(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    body TEXT NOT NULL,
    variables TEXT NOT NULL DEFAULT '[]',
    parent_version_id TEXT REFERENCES prompt_version(id) ON DELETE SET NULL,
    source TEXT NOT NULL DEFAULT 'manual',
    eval_score REAL,
    note TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (prompt_id, version)
);

CREATE INDEX IF NOT EXISTS idx_prompt_version_prompt ON prompt_version(prompt_id);

CREATE TABLE IF NOT EXISTS prompt_tag (
    prompt_id TEXT NOT NULL REFERENCES prompt(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (prompt_id, tag)
);

CREATE TABLE IF NOT EXISTS conversation_prompt_use (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL,
    prompt_version_id TEXT NOT NULL REFERENCES prompt_version(id) ON DELETE CASCADE,
    used_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_conversation_prompt_use_conversation
    ON conversation_prompt_use(conversation_id, used_at);

CREATE INDEX IF NOT EXISTS idx_conversation_prompt_use_version
    ON conversation_prompt_use(prompt_version_id);

CREATE VIRTUAL TABLE IF NOT EXISTS prompt_fts USING fts5(
    prompt_id UNINDEXED,
    title,
    body_text,
    tokenize = 'unicode61'
);

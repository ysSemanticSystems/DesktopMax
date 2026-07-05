-- Recreate conversation_prompt_use as an append-only log (Phase 6 eval sequences).
CREATE TABLE conversation_prompt_use_new (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL,
    prompt_version_id TEXT NOT NULL REFERENCES prompt_version(id) ON DELETE CASCADE,
    used_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO conversation_prompt_use_new (id, conversation_id, prompt_version_id, used_at)
SELECT
    lower(
        hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4' || substr(hex(randomblob(2)), 2)
        || '-' || substr('ab89', 1 + (abs(random()) % 4), 1) || substr(hex(randomblob(2)), 2)
        || '-' || hex(randomblob(6))
    ),
    conversation_id,
    prompt_version_id,
    used_at
FROM conversation_prompt_use;

DROP TABLE conversation_prompt_use;

ALTER TABLE conversation_prompt_use_new RENAME TO conversation_prompt_use;

CREATE INDEX IF NOT EXISTS idx_conversation_prompt_use_conversation
    ON conversation_prompt_use(conversation_id, used_at);

CREATE INDEX IF NOT EXISTS idx_conversation_prompt_use_version
    ON conversation_prompt_use(prompt_version_id);

CREATE TABLE IF NOT EXISTS feedback (
    id TEXT PRIMARY KEY NOT NULL,
    target_kind TEXT NOT NULL,
    message_id TEXT REFERENCES message(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
    rating INTEGER,
    labels TEXT NOT NULL DEFAULT '{}',
    comment TEXT,
    model TEXT,
    provider TEXT,
    prompt_version_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_feedback_message_unique
    ON feedback(message_id)
    WHERE target_kind = 'message' AND message_id IS NOT NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_feedback_conversation_unique
    ON feedback(conversation_id)
    WHERE target_kind = 'conversation';

CREATE INDEX IF NOT EXISTS idx_feedback_conversation_created
    ON feedback(conversation_id, created_at DESC);

CREATE TABLE IF NOT EXISTS preference_pair (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
    prompt TEXT NOT NULL,
    chosen_message_id TEXT NOT NULL REFERENCES message(id) ON DELETE CASCADE,
    rejected_message_id TEXT NOT NULL REFERENCES message(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_preference_pair_conversation
    ON preference_pair(conversation_id, created_at DESC);

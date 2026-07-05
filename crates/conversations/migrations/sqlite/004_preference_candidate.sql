CREATE TABLE IF NOT EXISTS preference_candidate (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL REFERENCES message(id) ON DELETE CASCADE,
    chosen_message_id TEXT NOT NULL REFERENCES message(id) ON DELETE CASCADE,
    rejected_message_ids TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_preference_candidate_conversation
    ON preference_candidate(conversation_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_preference_candidate_parent
    ON preference_candidate(parent_id);

CREATE TABLE IF NOT EXISTS conversation_tag (
    conversation_id TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (conversation_id, tag)
);

CREATE INDEX IF NOT EXISTS idx_conversation_tag_tag ON conversation_tag(tag);

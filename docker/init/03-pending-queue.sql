-- Pending memory queue: extracted facts await user approval before becoming active memory

CREATE TABLE IF NOT EXISTS memory_pending (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id UUID REFERENCES conversations(id) ON DELETE SET NULL,
    source_message_id UUID REFERENCES messages(id) ON DELETE SET NULL,
    category TEXT NOT NULL,
    subject TEXT,
    object_text TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0.8,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'rejected')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    reviewed_at TIMESTAMPTZ,
    CONSTRAINT memory_pending_category_check CHECK (
        category IN (
            'profile', 'objective', 'opinion', 'temporal',
            'preference', 'relationship', 'project', 'constraint'
        )
    )
);

CREATE INDEX IF NOT EXISTS idx_memory_pending_user_status
    ON memory_pending (user_id, status, created_at DESC);

INSERT INTO schema_migrations (version) VALUES (3)
ON CONFLICT (version) DO NOTHING;

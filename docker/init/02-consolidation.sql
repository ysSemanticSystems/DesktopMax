-- Migration 2: consolidation, duplicate detection, resolution questions
-- Applied on fresh installs after 01-schema.sql

CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- When duplicate facts cannot be auto-merged, queue a user/agent resolution question
CREATE TABLE IF NOT EXISTS memory_resolution_questions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'resolved', 'dismissed')),
    question_text TEXT NOT NULL,
    fact_ids UUID[] NOT NULL,
    options JSONB NOT NULL DEFAULT '[]',
    resolution JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_resolution_questions_user_pending
    ON memory_resolution_questions (user_id, status)
    WHERE status = 'pending';

-- Audit trail for merges (temporal lineage preserved via superseded facts)
CREATE TABLE IF NOT EXISTS memory_fact_merges (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    canonical_fact_id UUID NOT NULL REFERENCES memory_facts(id) ON DELETE CASCADE,
    merged_fact_ids UUID[] NOT NULL,
    merge_reason TEXT NOT NULL,
    merged_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_memory_facts_trgm
    ON memory_facts USING GIN (object_text gin_trgm_ops);

INSERT INTO schema_migrations (version) VALUES (2)
ON CONFLICT (version) DO NOTHING;

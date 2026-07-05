-- DesktopMax memory store initialization
-- Runs once on first container start (empty volume).

CREATE EXTENSION IF NOT EXISTS vector;
CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- Default local user profile (expand to multi-user later)
CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    external_id TEXT NOT NULL UNIQUE,
    display_name TEXT,
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS conversations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title TEXT,
    mode TEXT NOT NULL DEFAULT 'chat',
    working_directory TEXT,
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_conversations_user_updated
    ON conversations (user_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content JSONB NOT NULL,
    text_content TEXT NOT NULL DEFAULT '',
    token_estimate INT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_messages_conversation_created
    ON messages (conversation_id, created_at ASC);

CREATE INDEX IF NOT EXISTS idx_messages_fts
    ON messages USING GIN (to_tsvector('english', text_content));

-- Distilled facts: profile, objectives, opinions, temporal, etc.
CREATE TABLE IF NOT EXISTS memory_facts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id UUID REFERENCES conversations(id) ON DELETE SET NULL,
    source_message_id UUID REFERENCES messages(id) ON DELETE SET NULL,
    category TEXT NOT NULL,
    subject TEXT,
    predicate TEXT,
    object_text TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0.8,
    valid_from TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    valid_until TIMESTAMPTZ,
    superseded_by UUID REFERENCES memory_facts(id) ON DELETE SET NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    embedding vector(384),
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT memory_facts_category_check CHECK (
        category IN (
            'profile', 'objective', 'opinion', 'temporal',
            'preference', 'relationship', 'project', 'constraint'
        )
    )
);

CREATE INDEX IF NOT EXISTS idx_memory_facts_user_active_category
    ON memory_facts (user_id, is_active, category);

CREATE INDEX IF NOT EXISTS idx_memory_facts_validity
    ON memory_facts (user_id, valid_from, valid_until);

CREATE INDEX IF NOT EXISTS idx_memory_facts_fts
    ON memory_facts USING GIN (to_tsvector('english', object_text));

CREATE INDEX IF NOT EXISTS idx_memory_facts_embedding
    ON memory_facts USING hnsw (embedding vector_cosine_ops)
    WITH (m = 16, ef_construction = 64);

-- Episodic summaries (conversation chunks)
CREATE TABLE IF NOT EXISTS memory_episodes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id UUID REFERENCES conversations(id) ON DELETE SET NULL,
    summary TEXT NOT NULL,
    content TEXT NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    embedding vector(384),
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_memory_episodes_user_occurred
    ON memory_episodes (user_id, occurred_at DESC);

CREATE INDEX IF NOT EXISTS idx_memory_episodes_fts
    ON memory_episodes USING GIN (to_tsvector('english', summary || ' ' || content));

CREATE INDEX IF NOT EXISTS idx_memory_episodes_embedding
    ON memory_episodes USING hnsw (embedding vector_cosine_ops)
    WITH (m = 16, ef_construction = 64);

-- Named entities for linking and retrieval boost
CREATE TABLE IF NOT EXISTS memory_entities (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    entity_type TEXT NOT NULL DEFAULT 'concept',
    aliases TEXT[] NOT NULL DEFAULT '{}',
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (user_id, name)
);

CREATE TABLE IF NOT EXISTS memory_fact_entities (
    fact_id UUID NOT NULL REFERENCES memory_facts(id) ON DELETE CASCADE,
    entity_id UUID NOT NULL REFERENCES memory_entities(id) ON DELETE CASCADE,
    PRIMARY KEY (fact_id, entity_id)
);

-- Extraction job log (debugging, retries)
CREATE TABLE IF NOT EXISTS memory_extraction_jobs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    message_id UUID REFERENCES messages(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    error_text TEXT,
    facts_written INT NOT NULL DEFAULT 0,
    episodes_written INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_extraction_jobs_conversation
    ON memory_extraction_jobs (conversation_id, created_at DESC);

-- Schema version for idempotent upgrades
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INT PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO schema_migrations (version) VALUES (1)
ON CONFLICT (version) DO NOTHING;

-- Bootstrap default local user
INSERT INTO users (external_id, display_name)
VALUES ('local', 'Local User')
ON CONFLICT (external_id) DO NOTHING;

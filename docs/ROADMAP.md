# DesktopMax Roadmap (Phases 0–6)

This document is the authoritative implementation plan for transforming DesktopMax into a local-first, user-owned Claude Desktop replacement. **Phase 7 (Immich + media memory) is intentionally excluded** — it will be planned separately once Phases 0–6 are stable.

Each phase must **compile, ship, and be independently testable** before the next begins. Cross-cutting invariants from [AGENTS.md](../AGENTS.md) apply throughout.

---

## Cross-cutting invariants

| Rule | Rationale |
|------|-----------|
| `desktopmax-core` must not depend on memory, knowledge, conversations, prompts_store, mcp, or any persistence crate | Avoid circular deps; mirror `MemoryRuntime::prepare_turn()` wiring at cli/app composition root |
| Port hygiene: memory **15433**, YRT **16333/8787**, never **6333** | Documented in [MEMORY.md](MEMORY.md), [KNOWLEDGE.md](KNOWLEDGE.md) |
| Secrets via OS keychain, never plaintext TOML | API keys, MCP env vars with credentials |
| User-facing DB errors mention path + relevant `DESKTOPMAX_*` env var | Debuggability for local-first users |
| No telemetry by default | User-owned data stays local |
| Every persisted subsystem gets `docs/*.md` + `[section]` in `config.example.toml` | Discoverability |
| `#[ignore]` live-integration tests gated by env vars | CI stays offline-safe |
| Minimal diffs; match existing patterns: async-trait, sqlx, uuid, chrono, thiserror, tracing | Consistency |

### Composition-root wiring pattern

```
User action (Tauri / CLI)
    → AppState / CLI bootstrap
        → MemoryRuntime::prepare_turn()      [optional]
        → KnowledgeRuntime::prepare_turn()   [optional]
        → ConversationRuntime (persist)      [optional]
        → McpManager::prepare_turn()         [Phase 5]
        → PromptStore::resolve_system()      [Phase 2]
    → Agent::stream_send() / complete()
    → post-turn: persist, extract, feedback, events
```

Core sees only `Session`, `Message`, `LlmProvider`, and prompt/skill registries.

### Phase dependency graph

```mermaid
flowchart LR
    P0[Phase 0\nConversations + EventBus]
    P1[Phase 1\nHistory UI + Branching]
    P2[Phase 2\nPrompt Library]
    P3[Phase 3\nFeedback + Export]
    P4[Phase 4\nMemory Graph Upgrade]
    P5[Phase 5\nMCP Client + Manager]
    P6[Phase 6\nSelf-Revising Prompts]

    P0 --> P1
    P0 --> P3
    P1 --> P3
    P2 --> P6
    P3 --> P6
    P0 --> P5
    P2 --> P5
    P4 --> P5
    P1 --> P2
```

Phases 4 and 5 can proceed in parallel after Phase 0; Phase 6 requires Phases 2 and 3.

---

## Phase 0 — Conversation persistence + event bus

**Status: Shipped** (see [CONVERSATIONS.md](CONVERSATIONS.md))

### Goal

Persist searchable, branch-ready conversations locally. Emit lifecycle events for downstream subsystems (UI, analytics, training export).

### Crate

`crates/conversations` — SQLite via sqlx (default), optional `postgres` feature flag (stub only today).

### Schema (SQLite)

| Table | Key columns |
|-------|-------------|
| `conversation` | `id`, `title`, `project_id`, `mode`, `system_prompt_version_id`, `retention_policy`, `pinned`, `archived`, timestamps |
| `message` | `id`, `conversation_id`, `parent_id`, `active_child_id`, `role`, `content` (JSON blocks), `model`, `provider`, `prompt_version_id`, `token_in`, `token_out`, `created_at` |
| `message_fts` | FTS5 over searchable text |
| `message_embedding` | `message_id`, `embedding` BLOB (reserved) |

Tree semantics: linear chat = chain of `parent_id` + `active_child_id`. Branching (Phase 1) = siblings sharing `parent_id`.

### API surface

- `ConversationStore`: CRUD, `active_path()`, `search()`
- `ConversationRuntime`: `ensure_conversation()`, `persist_message()`, turn events
- `EventBus`: `TurnStarted`, `MessagePersisted`, `TurnCompleted`

### Wiring

- `[conversations]` in `AppConfig` / `config.example.toml`
- `AppState.active_conversation_id` — separate from memory Postgres `session.db_conversation_id`
- `send_message` persists user + assistant after each turn

### Tauri commands (shipped)

`conversation_list`, `conversation_get`, `conversation_create`, `conversation_append_message`, `conversation_search`

### Tests (shipped)

- `round_trip_survives_restart`
- `fts_returns_past_message`

### Acceptance criteria

- [x] Chat survives app restart (messages reloadable via API)
- [x] FTS finds past message content
- [x] Core crate has zero dependency on conversations
- [x] Events emitted on turn boundaries

### Known gaps (deferred)

- Postgres backend not implemented (SQLite only)

---

## Phase 0 + 1 — Shipped checklist

| Capability | Phase | Status |
|------------|-------|--------|
| SQLite persistence + FTS | 0 | Shipped |
| Turn lifecycle event bus | 0 | Shipped |
| Core ↔ conversations dep isolation | 0 | Shipped |
| History sidebar + search | 1 | Shipped |
| Pin / archive / tags | 1 | Shipped |
| Branch switcher UI | 1 | Shipped |
| Context budget bar | 1 | Shipped |
| Export MD / JSON / ChatML | 1 | Shipped |
| Streaming stop + continue | 1 | Shipped |
| ML-KEM-768 + XChaCha20 encryption | 1 | Shipped |
| Encryption threat-model docs + enc:v2 AAD | 1 | Shipped |
| Provider usage token capture + budget estimates | 1 | Shipped |
| Feedback + training export (Phase 3) | 3 | Shipped |
| Semantic search (stub embedder) | 1 | Shipped — real embeddings in Phase 4 |
| In-chat regenerate/fork UI | 1 | Shipped |
| GitHub Actions CI (check/lint/fresh-clone tripwire) | 1 | Shipped |
| Postgres conversations backend | 0 | Deferred |

---

## Phase 1 — History & chat controls

**Status: Shipped** (see [CONVERSATIONS.md](CONVERSATIONS.md))

### Goal

Make persisted conversations usable day-to-day: browse, pin, archive, tag, search (FTS + semantic), export, branch/regenerate, context budget visualization, streaming stop/continue, encryption at rest.

### Dependencies

Phase 0 complete.

### Schema additions (SQLite migrations)

```sql
-- 002_tags.sql
CREATE TABLE conversation_tag (
    conversation_id TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    PRIMARY KEY (conversation_id, tag)
);

-- Extend conversation: no new columns required for pin/archive (already exist)

-- message_embedding populated in this phase
```

### New / extended store methods

| Method | Purpose |
|--------|---------|
| `update_conversation_meta` | title, pin, archive, retention_policy |
| `set_active_branch(message_id)` | Walk ancestors, rewrite `active_child_id` chain |
| `fork_message(message_id, new_content?)` | Create sibling on branch |
| `list_tags` / `add_tag` / `remove_tag` | Organization |
| `export_conversation(id, format)` | MD, JSON, ChatML JSONL |
| `embed_message(message_id, vector)` | Populate `message_embedding` |
| `semantic_search(query_embedding, limit)` | Hybrid with FTS |

### Semantic search path

Reuse memory embedding infrastructure where possible:

1. **Preferred**: call memory crate's embedding interface (same 384-dim model) from app composition root — conversations crate exposes `EmbeddingProvider` trait, app injects memory or fastembed impl.
2. **Fallback**: Phase 4 `fastembed` local ONNX — conversations uses injected provider only.

Do **not** add memory dependency inside `desktopmax-conversations`.

### Context window visualizer

Instrument prompt assembly in app/cli (not core):

| Block | Source | Token estimate |
|-------|--------|----------------|
| System prompt | `PromptRegistry` | tiktoken/heuristic |
| `<user_memory>` | `session.memory_context` | counted before inject |
| `<external_knowledge>` | `session.knowledge_context` | counted |
| MCP context | Phase 5 `session.mcp_context` | counted |
| History | `session.messages` on active path | counted |
| Tool definitions | agent `builtin_tools()` | counted |

Render budget bar in Tauri UI: stacked segments with hover tooltips. Warn when >90% of model context.

Implementation: new `crates/core` helper `estimate_tokens(text) -> u32` (heuristic: chars/4) — no new crate deps. App aggregates and sends via `get_context_budget` command.

### Branching semantics

| User action | Behavior |
|-------------|----------|
| **Fork** | New message with same `parent_id` as selected; set parent's `active_child_id` to new fork |
| **Edit past turn** | Fork from parent of edited message with new user content; truncate active path |
| **Regenerate** | New assistant sibling; record preference candidate (Phase 3) |
| **Switch branch** | `set_active_branch(leaf_id)` updates ancestor chain |

### Streaming controls

- **Stop**: cancel `stream_send` via `tokio::sync::watch` or `AbortHandle` stored in `AppState`
- **Continue**: append partial assistant message, re-invoke provider with "continue" system hint

Tauri: `stop_generation`, extend `send_message` to accept `Channel` cancellation.

### Encryption at rest

**Shipped:** XChaCha20-Poly1305 AEAD + OS keychain custody of key material. ML-KEM-768 key-wrapping is retained but security-equivalent to direct symmetric-key keychain storage in this single-device threat model (see [CONVERSATIONS.md](CONVERSATIONS.md)).

| Layer | Algorithm | Purpose |
|-------|-----------|---------|
| Key wrap | ML-KEM-768 | Derives content key via HKDF; seed in OS keychain |
| Secret storage | OS keychain | 64-byte ML-KEM seed (`desktopmax` / `conversations-ml-kem768-seed`) |
| Bulk AEAD | XChaCha20-Poly1305 | Per-message JSON encryption (`enc:v2:` + random nonce + AAD = message id) |
| KDF | HKDF-SHA256 | Derive 256-bit content key from ML-KEM shared secret |

When `encrypt_content = true`: FTS is disabled; use semantic search. Plaintext and legacy `enc:v1:` messages are re-encrypted to `enc:v2:` on connect or read.

```toml
[conversations]
encrypt_content = true
```

```bash
export DESKTOPMAX_CONVERSATIONS_ENCRYPT=true
```

Integration test: `encrypted_round_trip` (gated by `cfg(test)` keychain bypass).

### UI (vanilla JS, `crates/app/ui/`)

| Component | Description |
|-----------|-------------|
| **History sidebar** | List with pin/archive filters, tag chips, relative timestamps |
| **Search bar** | FTS + semantic toggle |
| **Branch switcher** | Tree or sibling list at fork points |
| **Context budget bar** | Above composer |
| **Export menu** | MD / JSON / ChatML JSONL |

### Tauri commands (shipped)

```
conversation_update_meta
conversation_set_active_branch
conversation_fork
conversation_export
conversation_add_tag / conversation_remove_tag
conversation_semantic_search
conversation_branches
get_context_budget
stop_generation
```

### Tests

- Branch fork produces two siblings; `active_path` follows selected branch
- Export ChatML JSONL validates against fixture schema
- Encrypted round-trip (gated `DESKTOPMAX_TEST_ENCRYPTION=1`)
- Context budget sums match known fixture prompt

### Docs

Update [CONVERSATIONS.md](CONVERSATIONS.md) with branching, export formats, encryption.

### Acceptance criteria

- [x] User can browse, pin, archive, tag conversations in UI
- [x] FTS + semantic search return relevant past messages (FTS shipped; semantic uses stub embedder until Phase 4 fastembed)
- [x] Export produces valid MD/JSON/ChatML
- [x] Fork / edit-past-turn / regenerate create correct tree (store + `conversation_fork` command)
- [x] Context budget bar reflects real prompt composition
- [x] Stop halts streaming (cancel flag in `stream_send`)
- [x] Optional encryption: content unreadable on disk without keychain key (ML-KEM-768 + XChaCha20-Poly1305)

---

## Phase 2 — Prompt library

**Status: Shipped** (see [PROMPTS.md](PROMPTS.md))

### Goal

Versioned, searchable prompt library with vendored seeds, per-conversation/project system prompts, diff/rollback, variable substitution (LibreChat-style), Cmd/Ctrl-K switcher.

### Crate

`crates/prompts_store` — SQLite at `~/.config/desktopmax/prompts.db`

### Schema

| Table | Key columns |
|-------|-------------|
| `prompt` | `id`, `slug`, `title`, `namespace`, `folder_path`, `kind`, `current_version_id`, `is_vendored`, `archived`, timestamps |
| `prompt_version` | `id`, `prompt_id`, `version`, `body`, `variables` JSONB, `parent_version_id`, `source`, `eval_score`, `note`, `created_at` |
| `prompt_tag` | `prompt_id`, `tag` |
| `conversation_prompt_use` | Append-only log: `id`, `conversation_id`, `prompt_version_id`, `used_at` |

`source` enum: `manual`, `import`, `fork`, `self_revision` (Phase 6)

### Vendored import

On first connect, import `prompts/manifest.toml` + referenced files as `is_vendored=true`, read-only. **Fork-to-edit** creates editable copy with new slug.

Current manifest modes (`chat`, `code`, `cowork`) become seeded prompts; `PromptRegistry` continues to load runtime bundles — prompts_store is the **editorial source of truth** for user overrides.

### Variable system

```json
{
  "variables": [
    {"name": "tone", "type": "enum", "options": ["formal", "casual"], "default": "casual"},
    {"name": "project_name", "type": "text", "default": ""}
  ]
}
```

UI: dropdown for `enum`, text input for `text`, validated before apply. Rendered body stored in `prompt_version.body` after substitution (immutable version snapshot).

### Wiring

- `PromptStoreRuntime::resolve_for_session(session) -> PromptBundle` at composition root
- Replaces direct `PromptRegistry::build()` when user selects custom prompt
- `conversation.system_prompt_version_id` links conversation to active version

### UI

| Surface | Behavior |
|---------|----------|
| **Cmd/Ctrl-K switcher** | Filter by tag, folder, recency; semantic search on title+body |
| **Prompt editor** | Monaco or textarea with variable panel |
| **Diff viewer** | Side-by-side version diff |
| **Lineage DAG** | Visualize `parent_version_id` chain |
| **Rollback** | Set `prompt.current_version_id` to prior version |

### Tauri commands (planned)

```
prompt_list / prompt_get / prompt_create / prompt_fork
prompt_version_create / prompt_version_list
prompt_set_current_version
prompt_search
prompt_diff
conversation_set_system_prompt
```

### Config

```toml
[prompts]
enabled = true
database_path = ""
auto_import_vendored = true
```

Env: `DESKTOPMAX_PROMPTS_DB`, `DESKTOPMAX_PROMPTS_ENABLED`

### Tests

- Vendored import idempotent (no duplicate slugs)
- Variable substitution round-trip
- Diff between versions matches expected hunks
- Rollback updates `current_version_id` and next turn uses old body

### Docs

`docs/PROMPTS.md`

### Acceptance criteria

- [x] Vendored desktopmax prompts imported as read-only seeds
- [x] User can fork, edit, version, rollback prompts
- [x] Per-conversation system prompt override works
- [x] Cmd/Ctrl-K switcher finds prompts by tag and FTS query
- [x] Variables render with typed UI controls

---

## Phase 3 — Feedback + training export

**Status: Shipped** (see [FEEDBACK.md](FEEDBACK.md))

### Goal

Capture structured feedback on messages and conversations; export training datasets (KTO, DPO, SFT); analytics on model/prompt performance.

### Storage

**Option A:** Extend `conversations.db` (same SQLite file, new migration)  
**Option B:** Separate `feedback.db`  

**Recommendation:** Same file, namespace `feedback_*` tables — simplifies joins with messages.

### Schema

```sql
CREATE TABLE feedback (
    id TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL,  -- 'message' | 'conversation' | 'comparison'
    message_id TEXT REFERENCES message(id),
    conversation_id TEXT NOT NULL REFERENCES conversation(id),
    rating INTEGER,             -- 1-5 stars, nullable if thumbs only
    labels JSONB NOT NULL DEFAULT '{}',  -- accuracy, helpfulness, tone, format, safety, hallucination
    comment TEXT,
    model TEXT,
    provider TEXT,
    prompt_version_id TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE preference_pair (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    prompt TEXT NOT NULL,       -- shared context hash or text
    chosen_message_id TEXT NOT NULL REFERENCES message(id),
    rejected_message_id TEXT NOT NULL REFERENCES message(id),
    source TEXT NOT NULL,       -- 'regenerate' | 'side_by_side' | 'manual'
    created_at TEXT NOT NULL
);
```

### UI

| Control | Location |
|---------|----------|
| Thumbs up/down | Each assistant message |
| 5-star + taxonomy chips | Expandable feedback panel on message |
| Conversation-level rating | History sidebar / conversation header |
| Side-by-side compare | Branch switcher when siblings exist |

Labels (multi-select chips): `accuracy`, `helpfulness`, `tone`, `format`, `safety`, `hallucination`

### Exporters

| Format | Source | Output |
|--------|--------|--------|
| **KTO JSONL** | Unary thumbs | `{prompt, completion, label: true/false}` |
| **DPO JSONL** | Regenerate-keep pairs, comparisons | `{prompt, chosen, rejected}` |
| **ChatML SFT JSONL** | Thumbs-up full conversations | `{messages: [{role, content}]}` |

CLI: `desktopmax export feedback --format kto --output train.jsonl`

### Analytics view

Aggregate win rates:

- By `model`
- By `prompt_version_id`
- By label dimension (e.g. hallucination rate)

Tauri: `feedback_analytics` command → chart data for canvas/simple bars.

### Events

Extend `EventBus`:

```rust
FeedbackRecorded { feedback_id, conversation_id, message_id, rating }
PreferencePairCreated { pair_id, conversation_id }
```

### Wiring

- Regenerate (Phase 1) auto-creates `preference_pair` when user keeps new response
- `send_message` attaches `model`, `provider`, `prompt_version_id` to feedback context

### Tests

- KTO/DPO/ChatML export fixtures validate against JSON schema
- Analytics aggregation matches seeded feedback

### Docs

`docs/FEEDBACK.md`

### Acceptance criteria

- [x] Thumbs, stars, and label chips persist and survive restart
- [x] Regenerate-with-keep creates preference pair
- [x] Exporters produce valid JSONL for all three formats
- [x] Analytics show win rates per model and prompt version
- [x] Feedback events emitted on bus

---

## Phase 4 — Memory upgrade + inspector

**Status: Planned**

### Goal

Temporal memory graph (Graphiti-style edges), new fact categories, local embeddings via fastembed, Tauri memory inspector, optional sleeptime consolidation.

### Schema additions (`docker/init/`)

```sql
-- 04-memory-graph.sql

ALTER TYPE ... -- add categories: 'decision', 'artifact'

CREATE TABLE memory_edges (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id),
    src_id UUID NOT NULL,
    dst_id UUID NOT NULL,
    src_kind TEXT NOT NULL,  -- 'fact' | 'episode' | 'entity'
    dst_kind TEXT NOT NULL,
    relation TEXT NOT NULL,  -- 'supports' | 'contradicts' | 'derived_from' | 'mentions' | ...
    valid_from TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    valid_until TIMESTAMPTZ,
    metadata JSONB NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_memory_edges_src ON memory_edges (user_id, src_id, relation);
CREATE INDEX idx_memory_edges_dst ON memory_edges (user_id, dst_id, relation);
```

Update `memory_facts_category_check` to include `decision`, `artifact`.

### New fact categories

| Category | Examples |
|----------|----------|
| `decision` | "Chose Postgres over SQLite for memory", "Decided to use LM Studio" |
| `artifact` | "Architecture doc v2", "Exported dataset X" |

### Local embeddings (fastembed)

- ONNX via `fastembed` crate behind existing embedding trait in `crates/memory`
- No API cost; default when `memory.embedding_provider = "local"`
- Same 384 dimensions to preserve pgvector indexes (or migration if model differs)

Config:

```toml
[memory]
embedding_provider = "local"  # "local" | "api" (future)
embedding_model = "BAAI/bge-small-en-v1.5"
```

### Memory inspector UI

Tauri tab (extend existing Memory panel):

| Action | Entity |
|--------|--------|
| List / search | facts, episodes, entities |
| Edit / delete / approve | pending facts (existing) + active facts |
| Show provenance | source episode, `valid_from`/`valid_until` |
| Resolve | `memory_resolution_questions` (existing) |
| Graph view | multi-hop edges from selected fact (read-only v1) |

Commands: extend existing `memory_*` + `memory_list_edges`, `memory_graph_neighbors`.

### Sleeptime consolidation (optional, config-gated)

Idle trigger (no input for N minutes):

1. Merge duplicate facts (existing consolidator + edge creation)
2. Distill episodes → semantic facts (Letta-style)
3. Never block hot path; runs as background job

```toml
[memory]
sleeptime_consolidation = false
sleeptime_idle_secs = 600
```

### Retrieval

Keep hybrid: vector + FTS + entity + recency. **LLM out of hot path** for retrieval.

Multi-hop: 1-hop edge expansion boosts related facts in `MemoryRetriever`.

### Tests

- Edge CRUD + neighbor query
- fastembed produces 384-dim vectors (gated `DESKTOPMAX_TEST_FASTEMBED=1`)
- Inspector list/edit round-trip
- Consolidation job merges duplicates (unit test with fixture store)

### Docs

Update [MEMORY.md](MEMORY.md) with graph model, fastembed, sleeptime.

### Acceptance criteria

- [ ] `decision` and `artifact` facts extract and retrieve correctly
- [ ] `memory_edges` enable multi-hop retrieval boost
- [ ] Local embeddings work without external API
- [ ] Inspector can list/edit/delete/approve all memory types
- [ ] Sleeptime job runs when enabled and idle

---

## Phase 5 — MCP client + manager

**Status: Planned — see [MCP.md](MCP.md) for full permissions spec**

### Goal

First-class MCP integration with granular permission controls comparable to Cursor and Claude Desktop, dual dispatch for tool-capable vs text-only providers, server manager UI.

### Crate

`crates/mcp` — wraps `rmcp` 0.16 (client features; stdio + Streamable HTTP transports)

### High-level architecture

```
config [[mcp.servers]]
    → McpManager::load()
        → handshake, list tools/resources/prompts
        → PermissionEngine::evaluate() on each call
    → dispatch:
        Anthropic/OpenAI-tools → Agent::execute_tool → McpToolAdapter
        LM Studio (text-only)  → McpKnowledgeSource → prepare_turn injection
```

### Config (summary)

```toml
[mcp]
enabled = true
default_run_mode = "manual"   # manual | allowlist | auto_review | run_all | deny_by_default

[[mcp.servers]]
id = "filesystem"
enabled = true
transport = "stdio"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/Users/me/projects"]
env = {}                      # secrets via keychain refs: "keychain:filesystem-token"
run_mode = "inherit"          # or override per server
network_policy = "deny_all"   # allow_all | allowlist | deny_all
tools = []                    # empty = all tools (subject to permission rules)
permissions_file = ""         # optional .desktopmax/mcp-permissions.toml

[mcp.permissions]
allow = ["filesystem:read_*"]
ask = ["filesystem:write_*"]
deny = ["*:delete_*"]
```

**Full permission model:** [MCP.md](MCP.md)

### Dual dispatch

| Provider | MCP tools | MCP resources/prompts |
|----------|-----------|------------------------|
| Anthropic, OpenAI-compatible with tools | Routed through `agent.rs` execute loop as dynamic tool defs | Injectable via prepare_turn optional |
| LM Studio (text-only) | Not in tool loop | `McpKnowledgeSource` implements `KnowledgeSource` — retrieve resources as `<external_knowledge>` |

`McpKnowledgeSource` mirrors `YrtKnowledgeSource` pattern in `crates/knowledge/src/`.

### UI — MCP server manager

| Element | Description |
|---------|-------------|
| Server list | Add / enable / disable / delete |
| Health dot | Green/yellow/red from last handshake |
| Env editor | Keychain-backed secret fields |
| Tool/resource inspector | Browse schemas, test invoke (with permission prompt) |
| Per-conversation tool allow-list | Override global rules for one chat |
| Permission rules editor | Visual allow/ask/deny with pattern helper |
| Audit log viewer | Recent MCP calls, decisions, outcomes |

### Tauri commands (planned)

```
mcp_list_servers / mcp_add_server / mcp_update_server / mcp_remove_server
mcp_server_health / mcp_list_tools / mcp_list_resources
mcp_test_tool
mcp_get_permissions / mcp_set_permissions
mcp_conversation_overrides_get / mcp_conversation_overrides_set
mcp_audit_log
mcp_respond_permission_prompt   # Allow Once / Always / Deny
```

### Security

- **Config hash re-approval**: changing server `command`/`args`/`env` invalidates "always allow" grants (MCPoison mitigation)
- **No plaintext secrets** in TOML — keychain refs only
- **Audit log** append-only
- **Deny rules hide tools** from model context (Claude Code behavior)

### Tests

- Mock stdio MCP server fixture
- Permission engine unit tests (deny > ask > allow precedence)
- Config change invalidates grants
- `#[ignore]` live test with `DESKTOPMAX_TEST_MCP_SERVER=...`

### Docs

[MCP.md](MCP.md) — permissions research + spec (required reading before implementation)

### Acceptance criteria

- [ ] Load MCP servers from config; stdio + HTTP transports
- [ ] Handshake lists tools/resources/prompts; health check works
- [ ] Permission prompts with Allow Once / Always Allow / Deny / Deny Always
- [ ] Allowlist auto-runs matching tools
- [ ] Per-conversation overrides respected
- [ ] Anthropic path: MCP tools in agent loop
- [ ] LM Studio path: MCP resources via knowledge injection
- [ ] Config change triggers re-approval
- [ ] Audit log records all invocations

---

## Phase 6 — Self-revising prompts

**Status: Planned**

### Goal

Automated prompt improvement from feedback-rated conversations, with human approval before promotion.

### Trait (in `crates/prompts_store` or `crates/core` — trait only in core if no persistence needed)

```rust
#[async_trait]
pub trait PromptOptimizer: Send + Sync {
    async fn optimize(
        &self,
        prompt: &PromptVersion,
        eval_set: &[EvalCase],
    ) -> Result<Vec<CandidatePrompt>>;
}
```

Implementations:

| Impl | Algorithm |
|------|-----------|
| `GepaOptimizer` (default) | GEPA-style reflective evolution: meta-LLM generates variants from failure analysis; Pareto archive; minibatch rollouts |
| `MiproOptimizer` | MIPROv2-style (behind feature flag) |
| `TextGradOptimizer` | TextGrad-style (behind feature flag) |

### Eval sets

Built from Phase 3 feedback:

- Thumbs-down messages → failure cases
- Thumbs-up + preference pairs → success/failure contrast
- `EvalCase { conversation_id, messages, expected_rating, labels }`

### Scoring

LLM-as-judge (Prometheus-style rubric):

- Dimensions: task completion, accuracy, tone, format adherence
- Output: `eval_score` 0.0–1.0 stored on `prompt_version`

### Workflow

```mermaid
sequenceDiagram
    User->>UI: Request prompt optimization
    UI->>PromptOptimizer: optimize(version, eval_set)
    PromptOptimizer->>LLM: Generate candidate variants
    PromptOptimizer->>LLM: Judge candidates on eval set
    PromptOptimizer-->>UI: Pareto front + diffs
    UI->>User: Show diff; require approval
    User->>UI: Approve candidate
    UI->>PromptStore: create version source=self_revision
    UI->>PromptStore: set current_version_id
```

Reuse memory-approval UX patterns (queue + approve/dismiss).

### Wiring

- Composition root only; uses `PromptStore`, `ConversationStore`, `FeedbackStore`, `LlmProvider`
- No new core dependencies

### Config

```toml
[prompts.optimization]
enabled = true
optimizer = "gepa"           # gepa | mipro | textgrad
eval_min_cases = 10
judge_model = ""             # empty = use active provider
require_human_approval = true
```

### Tests

- Mock optimizer returns candidates on fixture eval set
- Judge scores are persisted on version
- Approved candidate becomes `current_version_id`
- Unapproved candidates remain in history with `source=self_revision`

### Docs

`docs/PROMPT_OPTIMIZATION.md`

### Acceptance criteria

- [ ] Eval set builds from feedback data
- [ ] GEPA optimizer produces ≥3 candidates on fixture
- [ ] Judge assigns eval_score to each candidate
- [ ] UI shows diff + requires approval before promotion
- [ ] Promoted version used on next conversation turn

---

## Implementation order (recommended)

| Sprint | Phases | Rationale |
|--------|--------|-----------|
| 1 | 0 ✅ | Foundation |
| 2 | 1 | Makes persistence usable |
| 3 | 2 | Prompt library unlocks customization |
| 4 | 3 | Feedback enables optimization + exports |
| 5 | 4 ∥ 5 | Memory graph and MCP are independent |
| 6 | 6 | Requires prompts + feedback |

---

## Config.example.toml future sections

Phases 1–6 add:

```toml
[conversations]      # Phase 0 ✅
[prompts]            # Phase 2
[prompts.optimization]  # Phase 6
[feedback]           # Phase 3 (optional section for export defaults)
[mcp]                # Phase 5
[mcp.permissions]    # Phase 5
[memory]             # extended Phase 4
```

---

## Related documents

| Doc | Scope |
|-----|-------|
| [CONVERSATIONS.md](CONVERSATIONS.md) | Phase 0 (+ Phase 1 extensions) |
| [MEMORY.md](MEMORY.md) | Memory architecture (+ Phase 4 graph) |
| [KNOWLEDGE.md](KNOWLEDGE.md) | EKS adapters (+ Phase 5 McpKnowledgeSource) |
| [MCP.md](MCP.md) | Phase 5 permissions research + spec |
| [AGENTS.md](../AGENTS.md) | Agent coding rules |

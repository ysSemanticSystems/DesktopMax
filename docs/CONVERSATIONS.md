# Conversation persistence

DesktopMax stores chat history locally in SQLite so conversations survive app restarts, support branching (Phase 1), and full-text search.

## Database location

Default path: `~/.config/desktopmax/conversations.db`

Override with config or environment:

```toml
[conversations]
enabled = true
database_path = ""   # empty = default
```

```bash
export DESKTOPMAX_CONVERSATIONS_ENABLED=true
export DESKTOPMAX_CONVERSATIONS_DB=/path/to/conversations.db
```

## Schema

| Table | Purpose |
|-------|---------|
| `conversation` | Metadata: title, mode, pin/archive, retention |
| `message` | Tree-structured messages (`parent_id`, `active_child_id`) |
| `message_fts` | FTS5 index over message text |
| `message_embedding` | Semantic search vectors (384-dim stub embedder until Phase 4) |
| `crypto_meta` | ML-KEM-768 KEM ciphertext + public key (when encryption enabled) |

Messages store `content` as JSON blocks matching `desktopmax_core::messages::ContentBlock`.

## Architecture

- **`desktopmax-conversations`** — SQLite store, FTS, event bus
- **`desktopmax-core`** — no dependency on conversations (invariant)
- **`desktopmax-app`** — wires `ConversationRuntime` at composition root, same pattern as `MemoryRuntime::prepare_turn()`

Memory Postgres (`port 15433`) still holds extraction-oriented conversation copies. The SQLite store is the user-facing chat history.

## Event bus

`EventBus` emits on each turn:

- `TurnStarted { conversation_id, turn_id }`
- `MessagePersisted { conversation_id, message_id, role }`
- `TurnCompleted { conversation_id, turn_id }`

Subscribers can attach via `ConversationRuntime::events()` (Phase 1 UI hooks).

## Phase 1 — History & branching

### Branching

| Action | Store method | Behavior |
|--------|--------------|----------|
| Fork / edit past turn | `fork_message` | New sibling under same `parent_id`; parent's `active_child_id` updated |
| Switch branch | `set_active_branch(leaf_id)` | Rewrites ancestor `active_child_id` chain |
| List alternatives | `list_siblings(message_id)` | All messages sharing the same parent |

### Tags

`conversation_tag` table (migration `002_tags.sql`). Methods: `add_tag`, `remove_tag`, `list_tags`.

### Export formats

| Format | ID | Description |
|--------|-----|-------------|
| Markdown | `markdown` | Human-readable transcript |
| JSON | `json` | Full `ConversationWithPath` JSON |
| ChatML JSONL | `chatml_jsonl` | One JSON object per line for training export |

### Semantic search

`message_embedding` stores 384-dim vectors (BLOB). `EmbeddingProvider` trait is injected at app/cli composition root — conversations crate has no memory dependency. `semantic_search(query_embedding, limit)` ranks by cosine similarity.

When `encrypt_content = true`, FTS is disabled; use semantic search only.

### Encryption at rest (XChaCha20-Poly1305 + OS keychain)

**Threat model:** protects the SQLite file against exfiltration when the attacker does **not** have access to the user's OS keychain (or an unlocked user session). It does **not** protect against an attacker who already has keychain access on the same device — the ML-KEM seed and decapsulated content key never leave this machine, so post-quantum adversary models for wire attacks do not apply here.

**Load-bearing protections:**

1. **XChaCha20-Poly1305** AEAD for message JSON (`enc:v2:` prefix): unique random 24-byte nonce per message; **AAD binds ciphertext to `message.id`** so swapping rows fails authentication.
2. **OS keychain custody** of key material: service `desktopmax`, user `conversations-ml-kem768-seed`.

**ML-KEM-768 layer (retained, not removed):** on first encrypted connect a ML-KEM-768 keypair is generated; the 64-byte seed lives in the keychain; KEM ciphertext + public key persist in SQLite `crypto_meta` (migration `003_crypto_meta.sql`); HKDF-SHA256 derives the 256-bit content key from the decapsulated shared secret. In this single-device scheme that is **functionally equivalent** to storing a 32-byte symmetric key in the keychain directly — harmless key-wrapping, not a cross-device PQ boundary.

Legacy `enc:v1:` rows (no AAD) are transparently re-encrypted to `enc:v2:` on read or at connect.

When `encrypt_content = true`, **FTS is disabled**; use semantic search only. Existing plaintext messages are re-encrypted automatically when encryption is enabled; FTS rows for those messages are removed.

```toml
[conversations]
encrypt_content = true
```

```bash
export DESKTOPMAX_CONVERSATIONS_ENCRYPT=true
```

### Context budget

`get_context_budget` Tauri command returns stacked token counts (system, memory, knowledge, history). Segments include `is_estimate`: provider-reported usage from persisted messages when available; otherwise `estimate_tokens` (chars/4 heuristic). The UI prefixes `~` on estimated segments.

### Streaming controls

`stop_generation` sets `AppState.generation_cancel`; `Agent::stream_send` accepts optional cancel flag.

## Tauri commands

| Command | Description |
|---------|-------------|
| `conversation_list` | List conversations with tags (newest first) |
| `conversation_get` | Conversation + active-path messages |
| `conversation_create` | New conversation; clears in-memory session |
| `conversation_switch` | Load conversation into active session |
| `conversation_append_message` | Append a message on the active branch |
| `conversation_search` | FTS search across all messages |
| `conversation_update_meta` | Title, pin, archive |
| `conversation_set_active_branch` | Switch visible branch |
| `conversation_fork` | Create sibling message (fork/regenerate) |
| `conversation_regenerate` | Fork empty assistant sibling; optional model/provider override |
| `conversation_edit_turn` | Fork user-message sibling with new content |
| `conversation_message_siblings` | List siblings for per-message branch indicator |
| `conversation_export` | MD / JSON / ChatML JSONL |
| `conversation_add_tag` / `conversation_remove_tag` | Tag management |
| `conversation_semantic_search` | Embedding similarity search |
| `conversation_branches` | List fork points and sibling branches |
| `get_context_budget` | Prompt composition token breakdown |
| `stop_generation` | Cancel in-flight streaming |

## Active path

The visible transcript follows `active_child_id` links from the root message. Forking (Phase 1) creates sibling messages sharing the same `parent_id`; switching branches updates `active_child_id` on ancestors.

### In-chat regenerate, edit, and branch UI

- **Regenerate** (assistant messages): forks an empty assistant sibling via `conversation_regenerate`, then triggers a new generation. Options: same model/prompt, different model/provider, or different system prompt (Cmd/Ctrl-K switcher).
- **Edit past turn** (user messages): `conversation_edit_turn` forks a sibling user message with updated content and regenerates from that point.
- **Branch indicator**: messages with multiple siblings show `n/m` with prev/next arrows; `conversation_set_active_branch` switches the active path.

### Preference capture (Phase 3 groundwork)

When the user switches among assistant siblings (`conversation_set_active_branch`), DesktopMax records a **preference candidate** row in `preference_candidate` (migration `004_preference_candidate.sql`) and emits `PreferenceCandidateRecorded` on the `EventBus`. Payload: `{ conversation_id, parent_id, chosen_message_id, rejected_message_ids, timestamp }`. Phase 3's DPO exporter reads this table directly; the exporter is not implemented yet.

## Migrations

SQL migrations live in `crates/conversations/migrations/sqlite/`. Applied automatically on connect. Future Postgres support is behind the `postgres` feature flag (not enabled by default).

## Tests

```bash
cargo test -p desktopmax-conversations
```

- `round_trip_survives_restart` — create, append, reconnect, reload
- `fts_returns_past_message` — FTS5 finds indexed content

# DesktopMax — Cursor Agent Guide

This file defines how Cursor agents and subagents should work in this repository.

## Project snapshot

DesktopMax is a Rust workspace recreating Claude Desktop with vendored Anthropic prompts, hybrid long-term memory (Postgres + pgvector on **port 15433**), and pluggable LLM providers (Anthropic API, LM Studio).

```
crates/core           Agent engine, providers, prompts
crates/conversations  Local SQLite chat history, FTS, event bus
crates/prompts_store  Versioned prompt library, vendored import
crates/knowledge      External Knowledge Sources (EKS) adapters
crates/memory         Long-term memory, extraction, consolidation
crates/cli            desktopmax CLI
crates/app            Tauri desktop UI
docker/               Self-contained memory database
prompts/              Vendored system prompts
skills/               Bundled agent skills
```

## When to use subagents

| Subagent | Use when |
|----------|----------|
| **explore** | Finding code across crates, tracing memory flow, locating prompt paths |
| **shell** | Docker memory setup, `cargo build`, running `setup-memory.sh`, DB migrations |
| **generalPurpose** | Multi-step features touching core + memory + CLI + docs |
| **bugbot** | User asks for PR-style review of memory/consolidation changes |
| **security-review** | Changes to API key handling, Docker networking, SQL injection surfaces |

Do not spawn subagents for single-file edits when you already know the path.

## Memory system rules

1. **Never use port 6333 or 5433** for memory DB — default is **15433** (`docker/.env`).
2. Fact merges must preserve temporal lineage (`valid_from`, `valid_until`, `superseded_by`).
3. Ambiguous duplicates → `memory_resolution_questions`, not silent overwrite.
4. Read `docs/MEMORY.md` before changing extraction, retrieval, or consolidation.
5. After schema changes, update `docker/init/` and document migration in `docs/MEMORY.md`.

## Knowledge system rules

1. **Companions retrieve only** — never add LLM calls inside `desktopmax-knowledge` or companion services for generation.
2. **Ports**: memory Postgres **15433**; YRT Qdrant **16333**; YRT API **8787**. Never use **6333**.
3. **LM Studio path** — knowledge uses prompt injection (`prepare_turn`), not agent tool loops.
4. Read `docs/KNOWLEDGE.md` before adding new `KnowledgeSource` adapters.
5. `desktopmax-core` must not depend on `desktopmax-knowledge` — wire in CLI/app like memory.

## Conversation persistence rules

1. Chat history lives in **SQLite** at `~/.config/desktopmax/conversations.db` (not the memory Postgres DB).
2. **`desktopmax-core` must not depend on `desktopmax-conversations`** — wire in CLI/app at the composition root.
3. Memory Postgres `conversations` table is for extraction only; SQLite `conversation` is the user-facing history.
4. Read `docs/CONVERSATIONS.md` before changing schema, FTS, or branching.
5. Read `docs/FEEDBACK.md` before changing feedback capture, exporters, or analytics.
6. User-facing DB errors should mention the DB path and `DESKTOPMAX_CONVERSATIONS_DB`.

## MCP rules (Phase 5)

1. Read `docs/MCP.md` before implementing MCP client, permissions, or server manager UI.
2. Permission precedence: **deny > ask > allow**; persistent "Always allow" must survive restarts.
3. Config hash change invalidates approval grants (MCPoison mitigation).
4. `desktopmax-core` must not depend on `desktopmax-mcp` — wire at composition root.
5. LM Studio path uses `McpKnowledgeSource` (prompt injection); Anthropic path uses agent tool loop.

## Roadmap

Full phase plan (0–6): **`docs/ROADMAP.md`**. Each phase ships independently; do not start Phase N+1 until Phase N acceptance criteria pass.

## Common commands

```bash
./scripts/setup-memory.sh
cargo run -p desktopmax-cli -- memory status
cargo run -p desktopmax-cli -- memory consolidate
cargo run -p desktopmax-cli -- memory resolutions
cargo run -p desktopmax-cli -- memory resolve <uuid> merge_newer
cargo build -p desktopmax-core -p desktopmax-memory -p desktopmax-knowledge -p desktopmax-conversations -p desktopmax-cli
cargo test -p desktopmax-conversations
cargo run -p desktopmax-cli -- knowledge status
```

## Resolution option IDs

- `merge_longer` — keep more detailed fact
- `merge_newer` — keep newer `valid_from`
- `supersede_old` — bi-temporal supersede, keep history
- `keep_both` — distinct facts, dismiss question

## Coding standards

- Minimal diffs; match existing Rust patterns in each crate.
- Core must not depend on memory (avoid circular deps) — wire memory in CLI/app.
- **App Tauri commands** live in `crates/app/src/commands/` (one module per feature); `main.rs` holds state construction, runtime wiring, and `generate_handler!` only.
- User-facing errors should mention `DESKTOPMAX_MEMORY_URL` and port 15433 when DB connection fails.
- **Gitignore:** all runtime-data patterns (e.g. `/conversations/`, `/data/`) MUST be anchored to repo root (`/pattern/`). Unanchored patterns can shadow workspace crates — see commit 3d9e120 (808cb66 fresh-clone breakage).

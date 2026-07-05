# DesktopMax Memory Architecture

## Should persistence be a Docker vector database?

**A vector database alone is not the right primary store.** That is why Claude Desktop and most early agent memory feels shallow: they lean on embedding conversation chunks and retrieving similar text, without structured fact lifecycle, temporal validity, or contradiction handling.

Cutting-edge systems in 2026 use a **hybrid memory stack**:

| Layer | Role | DesktopMax |
|-------|------|------------|
| **Episodic** | Raw turns + summaries + embeddings | `messages`, `memory_episodes` |
| **Semantic** | Distilled facts (profile, goals, opinions) | `memory_facts` with categories |
| **Temporal** | When facts were true / superseded | `valid_from`, `valid_until`, `superseded_by` |
| **Entity** | People, projects, tools the user cares about | `memory_entities` + links |
| **Retrieval** | Hybrid ranking, not pure cosine similarity | FTS + vector + category + recency |

### What the field learned (2025–2026)

Research and production systems ([Mem0](https://mem0.ai/blog/mem0-the-token-efficient-memory-algorithm), [Zep/Graphiti](https://vectorize.io/articles/mem0-vs-zep), [agent memory surveys](https://blog.devgenius.io/ai-agent-memory-systems-in-2026-mem0-zep-hindsight-memvid-and-everything-in-between-compared-96e35b818da8)) converge on:

1. **Extract, don't just embed** — Run an extraction pass that pulls salient facts from each turn. Store compact statements, not 50k-token transcript dumps.
2. **Handle staleness** — When the user moves cities, changes jobs, or reverses an opinion, **supersede** the old fact instead of leaving contradictory vectors retrievable forever.
3. **Bi-temporal metadata** — Track *when something was said* and *when it was true in the user's world* (deadlines, project phases, "as of Q2").
4. **Hybrid retrieval** — Semantic similarity alone fails on proper nouns, dates, and "what did I decide last Tuesday?" Combine vectors, keyword/FTS, entity overlap, and category filters.
5. **Token budget** — Inject a small, curated memory block into the system prompt; don't stuff the context window with raw RAG chunks.

Pure vector DB (Qdrant-only, Chroma-only) is a **component**, not the architecture. DesktopMax uses **PostgreSQL + pgvector** so structured SQL and vectors live in one self-contained Docker service.

## DesktopMax memory categories

The extraction layer classifies each fact:

| Category | Examples |
|----------|----------|
| `profile` | Name, role, location, stack, constraints |
| `objective` | Goals, projects, deliverables, success criteria |
| `opinion` | Preferences, stances, "I hate X", "I prefer Y" |
| `temporal` | Deadlines, schedules, events, "as of DATE" |
| `preference` | UI/comm style, tools, workflows |
| `relationship` | People, teams, dependencies |
| `project` | Repo-specific context |
| `constraint` | Hard limits (budget, compliance, time) |

## Data flow

```
User message
    → persist to messages
    → agent responds
    → persist assistant message
    → background: MemoryExtractor (LLM) → facts + episodes
    → supersede conflicting facts

Next user message
    → MemoryRetriever (hybrid)
    → inject <user_memory> into system prompt
    → agent responds with continuity
```

## Docker self-containment

```bash
./scripts/setup-memory.sh
```

Creates `docker/.env`, starts `pgvector/pgvector:pg16`, runs init SQL, health-checks, and writes `[memory]` into `desktopmax.toml`. Idempotent: safe to re-run.

## Configuration

```toml
[memory]
enabled = true
database_url = "postgres://desktopmax:desktopmax@localhost:15433/desktopmax_memory"
extract_after_turn = true
inject_into_prompt = true
max_injected_facts = 24
max_injected_episodes = 6
embedding_dimensions = 384
```

Set `DESKTOPMAX_MEMORY_URL` to override the database URL.

## Edge cases covered

| Case | Behavior |
|------|----------|
| Docker not installed | Script exits with install instructions |
| Port 15433 in use | Set `MEMORY_DB_PORT` in `docker/.env` (avoid 5432, 5433, 6333) |
| Container already healthy | Skip recreate, verify schema |
| Stale / corrupt volume | Documented `docker compose down -v` reset |
| DB up but schema missing | Init SQL reapplied on fresh volume |
| Memory disabled | Agent runs in-memory only (current behavior) |
| Extraction LLM fails | Messages still saved; extraction retried next turn |
| No embeddings configured | FTS + structured facts still work |
| Contradicting facts | New fact supersedes old (`valid_until` set) |
| Cross-conversation recall | Scoped by `user_id` (default: local profile) |

## Consolidation & resolution

After extraction, `MemoryConsolidator` scans for duplicate facts:

- **Auto-merge** when similarity ≥ 0.92 (or same subject + ≥ 0.75)
- **Resolution question** when ambiguous — injected as `<memory_resolution_needed>` so the agent can ask naturally

```bash
cargo run -p desktopmax-cli -- memory consolidate
cargo run -p desktopmax-cli -- memory resolutions
cargo run -p desktopmax-cli -- memory resolve <question-uuid> merge_newer
```

Existing Docker volumes: `./scripts/migrate-memory.sh` applies `docker/init/*.sql`.

## Future extensions

- Graph edges table (Zep/Graphiti-style) for multi-hop queries
- Local ONNX embeddings via `fastembed` (no API cost)
- Memory consolidation job ("dream" pass) to merge duplicate facts
- User-visible memory inspector in the Tauri UI

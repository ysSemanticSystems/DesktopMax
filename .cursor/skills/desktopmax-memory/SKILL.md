---
name: desktopmax-memory
description: Work on DesktopMax hybrid memory — Postgres/pgvector, extraction, consolidation, resolution questions. Use when editing crates/memory, docker/init, memory CLI commands, or docs/MEMORY.md.
---

# DesktopMax memory skill

## Before coding

1. Read `docs/MEMORY.md` and `AGENTS.md`.
2. Confirm port **15433** in any URL you add or change.
3. Check whether change needs SQL in `docker/init/` (new migration file + `schema_migrations` version).

## Architecture (short)

- Extract facts after each turn (`extract.rs`).
- Consolidate duplicates (`consolidate.rs`) with temporal supersession.
- Queue `memory_resolution_questions` when auto-merge is unsafe.
- Inject `<user_memory>` + `<memory_resolution_needed>` in `runtime::prepare_turn`.

## Test checklist

```bash
./scripts/setup-memory.sh
cargo run -p desktopmax-cli -- memory status
cargo run -p desktopmax-cli -- memory consolidate
cargo run -p desktopmax-cli -- memory resolutions
```

## Resolution framework

When facts share category/subject but differ in text:

| Option ID | Behavior |
|-----------|----------|
| `merge_longer` | Canonical = longer `object_text` |
| `merge_newer` | Canonical = later `valid_from` |
| `supersede_old` | Old gets `valid_until`; both in history |
| `keep_both` | Dismiss question; no merge |

Never silently drop temporal history on merge — use `memory_fact_merges` audit + `superseded_by`.

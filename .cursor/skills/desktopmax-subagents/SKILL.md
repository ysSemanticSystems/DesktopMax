---
name: desktopmax-subagents
description: Route work to Cursor subagents for DesktopMax. Use when task spans multiple crates, needs Docker/shell, or broad codebase exploration.
---

# DesktopMax subagent routing

## Launch explore when

- Tracing memory flow across core → cli → memory crate
- Finding all references to a prompt, skill, or config key
- "How does X work?" without knowing the file path

## Launch shell when

- `./scripts/setup-memory.sh`, docker compose, port conflicts
- Full workspace `cargo build` / test runs
- Applying `docker/init/02-consolidation.sql` to existing DB

## Launch generalPurpose when

- Feature spans memory + UI + CLI (e.g. Tauri memory inspector)
- Large refactor with coordinated migrations

## Do not subagent when

- Single-file fix with known path
- Updating port 15433 strings in docs
- Adding one CLI subcommand

## Handoff template

```
Task: <what>
Crates: core | memory | cli | app
Port: 15433 for memory DB
Read first: AGENTS.md, docs/MEMORY.md
Verify: cargo build -p desktopmax-memory -p desktopmax-cli
```

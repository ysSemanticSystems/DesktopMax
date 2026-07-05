---
name: desktopmax-rust
description: Implement features in DesktopMax Rust workspace — core agent, providers, CLI, Tauri app. Use for crates/core, crates/cli, crates/app changes outside memory-specific logic.
---

# DesktopMax Rust development

## Workspace layout

| Crate | Responsibility |
|-------|----------------|
| `desktopmax-core` | Agent, providers, prompts, session, skills |
| `desktopmax-cli` | `desktopmax` binary, chat loop, memory commands |
| `desktopmax-app` | Tauri UI |
| `desktopmax-memory` | DB, extract, retrieve, consolidate (separate crate) |

## Provider wiring

- Anthropic: `crates/core/src/provider/anthropic.rs`
- LM Studio: `crates/core/src/provider/openai_compat.rs`
- Config: `config.example.toml`, env `DESKTOPMAX_ANTHROPIC_API_KEY`, `DESKTOPMAX_PROVIDER=lmstudio`

## Build

```bash
cargo build -p desktopmax-core -p desktopmax-cli
cargo build -p desktopmax-app   # needs Tauri deps
cargo run -p desktopmax-cli -- info
```

## Conventions

- Keep core free of memory crate dependency.
- Session fields: `memory_context`, `db_conversation_id`, `db_user_id`.
- Prompt injection via `PromptContext.memory_summary` in `session::build_prompt_context`.

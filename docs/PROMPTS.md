# Prompt library (Phase 2)

DesktopMax stores versioned system prompts in SQLite so you can fork vendored seeds, edit, rollback, and override per conversation.

## Database location

Default: `~/.config/desktopmax/prompts.db`

```toml
[prompts]
enabled = true
database_path = ""
auto_import_vendored = true
```

```bash
export DESKTOPMAX_PROMPTS_ENABLED=true
export DESKTOPMAX_PROMPTS_DB=/path/to/prompts.db
```

## Architecture

- **`desktopmax-prompts-store`** — SQLite store, FTS search, vendored import, variable substitution, diff
- **`desktopmax-core`** — no dependency on prompts_store; `Session.custom_system_prompt` cache only
- **`desktopmax-app`** — `PromptStoreRuntime::resolve_for_session()` at composition root; Tauri handlers live under `crates/app/src/commands/` (`chat`, `conversations`, `prompts`, `settings`, …); `main.rs` is wiring + `generate_handler!` only.

`PromptRegistry` still loads runtime bundles from `prompts/manifest.toml`. The prompt library is the **editorial source of truth** for user overrides.

## Schema

| Table | Purpose |
|-------|---------|
| `prompt` | Metadata: slug, title, namespace, vendored flag, current version |
| `prompt_version` | Immutable body snapshots with variables JSON and lineage |
| `prompt_tag` | Organization tags |
| `conversation_prompt_use` | Append-only log: each row is one application of a version to a conversation (`id`, `conversation_id`, `prompt_version_id`, `used_at`) |
| `prompt_fts` | FTS5 over title + current body |

## Vendored import

On first connect (when `auto_import_vendored = true`), modes from `prompts/manifest.toml` import as read-only slugs:

- `vendored/chat`
- `vendored/code`
- `vendored/cowork`

Import is idempotent — existing slugs are skipped.

**Fork-to-edit:** use `prompt_fork` on a vendored prompt to create an editable copy.

## Variables

Templates use `{{variable_name}}` placeholders. Version metadata:

```json
[
  {"type": "text", "name": "project_name", "default": ""},
  {"type": "enum", "name": "tone", "options": ["formal", "casual"], "default": "casual"}
]
```

Rendered body is stored in `prompt_version.body` after substitution (immutable snapshot).

## Per-conversation override

`conversation.system_prompt_version_id` links the active SQLite conversation to a prompt version. On switch/load, the app resolves the body into `Session.custom_system_prompt`, which `build_system_prompt()` prefers over the default mode bundle.

## Tauri commands

| Command | Description |
|---------|-------------|
| `prompt_list` | List prompts (newest first) |
| `prompt_get` | Prompt + current version by prompt id |
| `prompt_get_version` | Prompt + version by version id |
| `prompt_create` | New user prompt |
| `prompt_fork` | Fork vendored or user prompt |
| `prompt_version_create` | New version (edit) |
| `prompt_version_list` | Version history |
| `prompt_set_current_version` | Rollback |
| `prompt_search` | FTS search |
| `prompt_diff` | Line diff between versions |
| `conversation_set_system_prompt` | Apply/clear override on conversation |

## UI

- **⌘K / Ctrl+K** — prompt switcher (search, apply, clear)
- **Prompt chip** in chat header when a custom prompt is active
- **Editor modal** — fork vendored prompts, save versions, diff, rollback, apply

## Tests

```bash
cargo test -p desktopmax-prompts-store
```

- Vendored import idempotent (no duplicate slugs)
- Variable substitution round-trip
- Diff between versions
- Rollback updates `current_version_id`

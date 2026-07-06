# Feedback + training export (Phase 3)

DesktopMax captures structured feedback on messages and conversations, materializes DPO preference pairs from branch switching, and exports KTO / DPO / SFT JSONL datasets for fine-tuning.

## Storage

All tables live in **`conversations.db`** (same SQLite file as chat history):

| Table | Purpose |
|-------|---------|
| `feedback` | Thumbs, stars, taxonomy labels, comments (message or conversation scope) |
| `preference_candidate` | Raw branch-switch events (Phase 3 groundwork) |
| `preference_pair` | Normalized `{prompt, chosen, rejected}` rows for DPO export |

Migration: `crates/conversations/migrations/sqlite/005_feedback.sql`

## Feedback model

- **Message feedback** (`target_kind = message`): one row per message (upsert). Thumbs map to `rating` 5 (up) or 1 (down). Stars use 1–5. Labels JSON: `accuracy`, `helpfulness`, `tone`, `formatting`, `safety`, `hallucination`.
- **Conversation feedback** (`target_kind = conversation`): one row per conversation (upsert). Used for SFT export of full active-path transcripts with positive ratings.

Context fields (`model`, `provider`, `prompt_version_id`) are captured at submit time from the message row or active session.

## Preference pairs

When the user switches assistant branches (`conversation_set_active_branch`), DesktopMax:

1. Records a `preference_candidate` row (audit / raw capture)
2. Inserts one `preference_pair` per rejected sibling with `source = side_by_side`
3. Emits `PreferencePairCreated` on the `EventBus`

The `prompt` column stores the message chain from root through the parent turn (shared context for DPO).

## Export formats

| CLI format | JSONL shape | Source |
|------------|-------------|--------|
| `kto` | `{prompt, completion, label}` | Message feedback with rating 1 or 5 (or ≥4 / ≤2) |
| `dpo` | `{prompt, chosen, rejected}` | `preference_pair` table |
| `sft` | `{messages: [{role, content}, …]}` | Conversations with positive message or conversation rating |

```bash
cargo run -p desktopmax-cli -- export feedback --format kto --output train-kto.jsonl
cargo run -p desktopmax-cli -- export feedback --format dpo --output train-dpo.jsonl
cargo run -p desktopmax-cli -- export feedback --format sft --output train-sft.jsonl
```

Requires `[conversations] enabled = true` in config.

## Tauri commands

| Command | Description |
|---------|-------------|
| `feedback_submit` | Persist message or conversation feedback |
| `feedback_get_message` | Latest feedback for a message |
| `feedback_get_conversation` | Conversation-level rating |
| `feedback_analytics` | Win rates by model and prompt version |
| `feedback_export` | Return JSONL string (kto / dpo / sft) |

## UI

- **Assistant messages:** 👍/👎 thumbs, expandable panel (stars, label chips, comment)
- **Conversation header:** 5-star conversation rating bar
- **Settings → Feedback analytics:** aggregate win rates

## Events

```rust
FeedbackRecorded { feedback_id, conversation_id, message_id, rating }
PreferencePairCreated { pair_id, conversation_id, source }
PreferenceCandidateRecorded { ... }  // existing
```

## Tests

```bash
cargo test -p desktopmax-conversations feedback
```

- `feedback_and_export_fixtures` — KTO/DPO/SFT lines validate; analytics aggregation
- Unit tests in `crates/conversations/src/feedback.rs` for line validators

## Architecture

- **`desktopmax-conversations`** — schema, store, exporters, analytics (no LLM calls)
- **`desktopmax-app`** — Tauri commands in `commands/feedback.rs`, UI in `ui/js/feedback.js`
- **`desktopmax-cli`** — `export feedback` subcommand
- **`desktopmax-core`** — no feedback dependency

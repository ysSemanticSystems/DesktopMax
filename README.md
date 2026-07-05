# DesktopMax

A Rust-native desktop AI assistant with a Tauri UI, pluggable LLM backends, hybrid long-term memory, and external knowledge sources. Ships with vendored Anthropic-style system prompts, Claude Code agent coordination, and [taste-skill](https://github.com/Leonxlnx/taste-skill) design guidance.

Use your **Anthropic API key** or a **self-hosted LM Studio** instance. Same application, your choice of inference backend.

## What's inside

| Layer | Source | Purpose |
|-------|--------|---------|
| Chat mode | [claude-sonnet-4.6](https://github.com/asgeirtj/system_prompts_leaks/tree/main/Anthropic) | General Claude Desktop conversation |
| Code mode | Claude Code 2.1.172 + desktop variant | Software engineering agent with tools |
| Cowork mode | claude-cowork | File/task automation for non-dev workflows |
| Skills | Claude Code bundled skills + taste-skill | `/taste`, `/code-review`, `/debug`, etc. |
| Providers | Anthropic Messages API, LM Studio (OpenAI-compatible) | Cloud or local models |

Prompts are vendored under `prompts/` and `skills/` with manifests for composition and injection of runtime context (working directory, platform, model, date).

## Quick start

### 1. Configure

```bash
cp config.example.toml desktopmax.toml
# Or:
cargo run -p desktopmax-cli -- init
```

Set your provider in `desktopmax.toml`:

```toml
[provider]
type = "anthropic"   # or "lmstudio"

[anthropic]
api_key = ""         # or: export DESKTOPMAX_ANTHROPIC_API_KEY=sk-ant-...
model = "claude-sonnet-4-6"

[lmstudio]
base_url = "http://localhost:1234/v1"
model = ""           # auto-detect first loaded model
```

Environment overrides:

- `DESKTOPMAX_ANTHROPIC_API_KEY` / `ANTHROPIC_API_KEY`
- `DESKTOPMAX_PROVIDER=lmstudio`
- `DESKTOPMAX_LMSTUDIO_URL`
- `DESKTOPMAX_MODEL`
- `DESKTOPMAX_CONVERSATIONS_ENABLED` / `DESKTOPMAX_CONVERSATIONS_DB`

### 2. Desktop app (recommended)

**Development (fast iteration):**
```bash
cargo run -p desktopmax-app
```

**macOS application (double-click to open):**
```bash
./scripts/build-mac-app.sh          # builds DesktopMax.app, opens Finder
./scripts/build-mac-app.sh --install # copies to /Applications
```

On first launch, config is created at `~/.config/desktopmax/config.toml`. With **Knowledge** and **Memory** enabled, DesktopMax automatically starts the Docker memory stack and YoutubeRecordAndTranscribe (when `auto_start = true` and `DESKTOPMAX_YRT_HOME` points to your YRT clone).

The app is the primary interface:

- **Chat** — stream conversations in Chat, Code, or Cowork mode
- **Memory** — review suggested memories, approve or dismiss them, add your own, resolve conflicts
- **Settings** — connect Claude or a local LM Studio model, toggle memory, test your connection

Nothing is saved to long-term memory without your approval. A subtle badge (“2 memories to review”) appears while you chat; open the review panel anytime without interrupting the conversation.

**Conversation history** is persisted locally in SQLite (`~/.config/desktopmax/conversations.db`) by default. Every chat turn is saved automatically; use Tauri commands or Phase 1 history UI to browse past threads. See [docs/CONVERSATIONS.md](docs/CONVERSATIONS.md).

### 3. CLI (optional)

For scripting and diagnostics:

```bash
# Check connectivity
cargo run -p desktopmax-cli -- doctor

# List modes and skills
cargo run -p desktopmax-cli -- info

# Interactive chat (default mode: chat)
cargo run -p desktopmax-cli

# Code mode with LM Studio
DESKTOPMAX_PROVIDER=lmstudio cargo run -p desktopmax-cli -- --mode code

# Single message
cargo run -p desktopmax-cli -- chat -m "Explain this project"
```

## Modes

- **chat** — Full Claude Sonnet 4.6 desktop system prompt (tone, safety, product info)
- **code** — Claude Code harness with tool policies, sub-agents, todo discipline, and tool supplement prompts
- **cowork** — Cowork desktop agent for file automation workflows

## Skills

Invoke with slash commands in chat or code mode:

| Command | Skill |
|---------|-------|
| `/taste` | Anti-slop frontend design ([taste-skill](https://github.com/Leonxlnx/taste-skill)) |
| `/minimalist` | Editorial minimalist UI |
| `/soft` | Premium calm visual design |
| `/redesign` | Redesign audit workflow |
| `/code-review` | Claude Code code review |
| `/security-review` | Security review |
| `/debug` | Systematic debugging |

Project skills in `.cursor/skills/` are auto-discovered.

## Long-term memory

DesktopMax uses a **hybrid memory stack** (PostgreSQL + pgvector), not a vector-only database. See [docs/MEMORY.md](docs/MEMORY.md) for architecture and research notes.

```bash
# One-time Docker setup (PostgreSQL + pgvector on port 15433)
./scripts/setup-memory.sh

# Or via CLI
cargo run -p desktopmax-cli -- memory init
cargo run -p desktopmax-cli -- memory status
cargo run -p desktopmax-cli -- memory facts
```

Enable in **Settings → Memory** or in `desktopmax.toml`:

```toml
[memory]
enabled = true
require_approval = true   # default — facts queue for your review before saving
```

After each chat, DesktopMax suggests memories in the **Memory** tab (or the quick review drawer from Chat). Approve, edit, or dismiss each one. You can also add and remove memories manually.

**Consolidation** auto-merges obvious duplicates; ambiguous overlaps appear as simple multiple-choice questions in Memory.

Power users can also use the CLI:

```bash
cargo run -p desktopmax-cli -- memory consolidate
cargo run -p desktopmax-cli -- memory resolutions
cargo run -p desktopmax-cli -- memory resolve <question-id> merge_newer
```

## External Knowledge Sources

Connect **companion apps** that ingest domain data locally (retrieval only). DesktopMax searches them before each LLM turn and injects context into the system prompt. See [docs/KNOWLEDGE.md](docs/KNOWLEDGE.md).

First integration: **YoutubeRecordAndTranscribe (YRT)** at `http://127.0.0.1:8787` (vectors on Qdrant port **16333** — separate from memory DB on **15433**).

```toml
[knowledge]
enabled = true
auto_retrieve = true

[[knowledge.sources]]
id = "youtube-recordings"
type = "yrt"
base_url = "http://127.0.0.1:8787"
default_scope_id = "<yrt-project-uuid>"
```

- **Knowledge** tab — health, project picker, link to YRT admin UI
- **Chat** — scope badge + collapsible **Sources** citations
- **`/yt`** skill — list projects, set scope, force retrieval

```bash
cargo run -p desktopmax-cli -- knowledge status
```

## Cursor development

This repo includes Cursor-native guidance:

| Path | Purpose |
|------|---------|
| `AGENTS.md` | Subagent routing, memory rules, common commands |
| `.cursor/rules/` | Always-on + file-scoped rules (Rust, memory, Docker) |
| `.cursor/skills/` | `desktopmax-memory`, `desktopmax-rust`, `desktopmax-subagents` |

Skills are auto-discovered from `.cursor/skills/` when working in this project.

## Architecture

```
crates/
  core/           Agent loop, prompt registry, provider abstraction, skills
  conversations/  Local SQLite chat history (Phase 0+)
  memory/         Hybrid persistence (Postgres + pgvector), extraction, retrieval
  knowledge/      External Knowledge Source adapters (YRT, future companions)
  tools/    Filesystem and shell tool helpers
  cli/      Terminal interface
  app/      Tauri desktop shell
prompts/    Vendored Anthropic system prompts (manifest.toml)
skills/     Bundled agent skills (manifest.toml)
docker/     Self-contained memory database (docker compose)
scripts/    setup-memory.sh first-time initializer
docs/       Architecture docs (see below)
```

### Documentation

| Doc | Topic |
|-----|-------|
| [docs/ROADMAP.md](docs/ROADMAP.md) | **Master plan** — Phases 0–6 (implementation order, schemas, acceptance criteria) |
| [docs/MCP.md](docs/MCP.md) | MCP client + **permission system** spec (Cursor / Claude Desktop research) |
| [docs/CONVERSATIONS.md](docs/CONVERSATIONS.md) | Local chat persistence (Phase 0+) |
| [docs/MEMORY.md](docs/MEMORY.md) | Hybrid long-term memory |
| [docs/KNOWLEDGE.md](docs/KNOWLEDGE.md) | External knowledge sources (YRT, etc.) |

### Provider abstraction

Both backends implement `LlmProvider`:

- **Anthropic** — Native Messages API with streaming and tool_use blocks
- **LM Studio** — OpenAI-compatible `/v1/chat/completions` and `/v1/models`

Code mode sends tool definitions to Anthropic; LM Studio runs in text-only mode (tools execute locally when the model emits tool-like output in future iterations).

## Attribution

- System prompts from publicly documented sources via [asgeirtj/system_prompts_leaks](https://github.com/asgeirtj/system_prompts_leaks) (Anthropic section)
- Design skills from [Leonxlnx/taste-skill](https://github.com/Leonxlnx/taste-skill) (MIT)
- DesktopMax is an independent open-source project and is not affiliated with Anthropic

## License

MIT

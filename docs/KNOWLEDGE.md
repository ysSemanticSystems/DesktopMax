# External Knowledge Sources (EKS)

DesktopMax connects to **companion services** that ingest domain data locally and expose **retrieval over HTTP**. DesktopMax + LM Studio (or Anthropic) handle all LLM generation — companions never call an LLM.

## Architecture

```
Companion (YRT, future wikis, corpora)
    │  HTTP retrieval only
    ▼
desktopmax-knowledge crate
    │  KnowledgeSource trait + adapters
    │  KnowledgeRuntime::prepare_turn()
    ▼
Session.knowledge_context → PromptContext → system prompt
    ▼
LlmProvider (LM Studio / Anthropic)
```

### Prompt injection order

1. Base system prompt (chat / code / cowork mode)
2. `<user_memory>` block (if memory enabled)
3. `<external_knowledge>` block (if knowledge enabled)
4. `<env>` environment context

LM Studio does **not** receive tool definitions for knowledge retrieval. Retrieval runs **before** `provider.stream()`.

## Configuration

See `config.example.toml`:

```toml
[knowledge]
enabled = true
inject_into_prompt = true
max_chunks_per_source = 8
max_total_prompt_chars = 12000
auto_retrieve = true
show_citations_in_ui = true

[[knowledge.sources]]
id = "youtube-recordings"
type = "yrt"
enabled = true
display_name = "YouTube Recordings"
base_url = "http://127.0.0.1:8787"
default_scope_id = ""
health_check_on_startup = true
```

### Environment overrides

| Variable | Effect |
|----------|--------|
| `DESKTOPMAX_KNOWLEDGE_ENABLED` | `true` / `1` enables knowledge |
| `DESKTOPMAX_YRT_URL` | Sets `base_url` on YRT sources |
| `DESKTOPMAX_YRT_PROJECT` | Sets `default_scope_id` on YRT sources |
| `DESKTOPMAX_YRT_HOME` | Path to YRT repo — auto-start runs `$DESKTOPMAX_YRT_HOME/scripts/run.sh` |
| `DESKTOPMAX_YRT_START_SCRIPT` | Explicit path to YRT start script |

## Ports (do not mix)

| Service | Port | Purpose |
|---------|------|---------|
| DesktopMax memory | **15433** | Postgres + pgvector |
| YRT Qdrant | **16333** | YouTube/wiki vectors |
| YRT API | **8787** | HTTP retrieval + admin UI |
| LM Studio | **1234** | LLM inference |

Never use port **6333** in this project.

## Adding a new source type

1. Implement `KnowledgeSource` in `crates/knowledge/src/`
2. Register the type in `KnowledgeRegistry::from_config()` (`registry.rs`)
3. Add config fields to `KnowledgeSourceEntry` if needed
4. Document HTTP contract in this file

### Trait contract

```rust
trait KnowledgeSource {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    async fn health(&self) -> Result<SourceHealth>;
    async fn list_scopes(&self) -> Result<Vec<KnowledgeScope>>;
    async fn retrieve(&self, request: RetrieveRequest) -> Result<RetrieveResponse>;
}
```

`RetrieveResponse` must include:

- `chunks` — structured results
- `prompt_block` — XML block for injection
- `citations` — UI + CLI citation display

## YRT adapter (first integration)

| Endpoint | Use |
|----------|-----|
| `GET /api/health` | Health dot in UI |
| `GET /api/projects` | Scope picker |
| `GET /api/search?project_id=&q=&limit=` | Retrieval |

Slash command: `/yt` — see `skills/knowledge/youtube-knowledge.md`

## CLI

```bash
cargo run -p desktopmax-cli -- knowledge status
cargo run -p desktopmax-cli -- knowledge scopes --source youtube-recordings
```

## UI

**Knowledge** tab: source list, health, enable toggle, project picker, link to YRT admin.

**Chat**: scope badge in header; collapsible **Sources** under assistant messages.

## Tests

```bash
cargo test -p desktopmax-knowledge
YRT_INTEGRATION=1 cargo test -p desktopmax-knowledge -- --ignored
```

# YouTube Knowledge (`/yt`)

Query transcribed YouTube commentary and imported wiki data via **YoutubeRecordAndTranscribe (YRT)** — a local companion service at `http://127.0.0.1:8787`.

DesktopMax retrieves relevant chunks **before** each LLM call and injects them into the system prompt. LM Studio (or Anthropic) generates the answer; YRT never calls an LLM.

## Commands

| Command | Behavior |
|---------|----------|
| `/yt` | List YRT projects and show the active project |
| `/yt project <uuid\|name>` | Set the active project scope for this session |
| `/yt <question>` | Force retrieval for a question, then answer with citations |

When `[knowledge] auto_retrieve = true` (default), DesktopMax also searches YRT automatically on every chat turn if a project is selected.

## Setup

1. Run YRT locally (`http://127.0.0.1:8787`)
2. Enable knowledge in DesktopMax Settings or `desktopmax.toml`:

```toml
[knowledge]
enabled = true

[[knowledge.sources]]
id = "youtube-recordings"
type = "yrt"
enabled = true
base_url = "http://127.0.0.1:8787"
default_scope_id = "<your-project-uuid>"
```

3. Select a project in **Knowledge** tab or use `/yt project …`

## Citations

Answers should cite sources by **title** and **kind** (transcription / wiki). The UI shows a collapsible **Sources** panel under assistant messages when retrieval returned results.

## Notes

- YRT vectors live in Qdrant on port **16333** — separate from DesktopMax memory (Postgres **15433**)
- Use the **Manage pipeline →** link in Knowledge to open YRT's admin UI for ingest, transcribe, and batch jobs

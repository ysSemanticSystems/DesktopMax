# MCP Client + Permission System

This document specifies DesktopMax Phase 5: MCP client integration and a **granular permission system** designed to meet or exceed what users expect from Claude Desktop, Claude Code, and Cursor.

Read [ROADMAP.md](ROADMAP.md) for phase context. Implementation crate: `crates/mcp` (wraps `rmcp` 0.16).

---

## 1. Research synthesis

Modern AI desktop tools converged on a **layered permission model** — not a single "allow MCP" toggle. Below is what each major product does today and where users report friction.

### 1.1 Claude Code / Claude Desktop

**Sources:** [Claude Code permissions docs](https://code.claude.com/docs/en/permissions), [Managed MCP](https://code.claude.com/docs/en/managed-mcp), GitHub issues #10801, #24433.

| Mechanism | Behavior |
|-----------|----------|
| **Permission modes** | `default` (manual), `acceptEdits`, `plan`, `auto`, `dontAsk`, `bypassPermissions` |
| **Rule types** | `allow`, `ask`, `deny` — evaluated **deny → ask → allow** (first match wins; specificity does not override order) |
| **MCP rule syntax** | `mcp__servername`, `mcp__servername__toolname`, globs like `mcp__github__get_*` |
| **Deny hides tools** | Bare tool deny removes tool from model context entirely |
| **Server allowlist** | `allowedMcpServers` / `deniedMcpServers` in managed settings; optional `allowManagedMcpServersOnly` |
| **Tiered defaults** | Read-only tools (Read, Grep, Glob) auto-allowed; writes and Bash prompt |
| **Persistence** | Rules in `settings.json`; `/permissions` UI |
| **Known gaps** | Claude Desktop Cowork resets MCP approvals each session; VSCode extension historically ignored `bypassPermissions` for MCP; read-only MCP tools still prompt in Desktop |

**Lessons for DesktopMax:**

- Users expect **persistent "Always allow"** — session resets are a top friction point.
- **Read-only vs write** classification should drive default auto-allow behavior.
- **Deny must beat allow** globally, but deny-with-pattern should not hide entire server if only one tool is risky.
- **Managed vs user rules** matter for future enterprise — design hooks now, implement later.

### 1.2 Cursor

**Sources:** [Cursor MCP docs](https://cursor.com/docs/mcp), [permissions.json reference](https://cursor.com/docs/reference/permissions), [Auto-review run mode](https://forum.cursor.com/t/auto-review-run-mode/161922), enterprise MCP configuration docs.

| Mechanism | Behavior |
|-----------|----------|
| **Run modes** | Ask Every Time, **Auto-review**, Allowlist, Run Everything |
| **MCP allowlist** | `server:tool` patterns in Settings or `permissions.json`: `server:tool`, `server:*`, `*:tool`, `*:*` |
| **Auto-review pipeline** | 1) Allowlist match → run immediately 2) Sandbox if possible 3) LLM classifier with `autoRun.allow_instructions` / `block_instructions` |
| **Per-server controls** | Tool field (restrict to named tools), network policy: `allow_all`, `allowlist`, `deny_all`, `no_sandbox` |
| **Config precedence** | Team dashboard > `~/.cursor/permissions.json` > IDE settings; file overrides IDE for declared keys |
| **Hooks independence** | Hooks can **deny** but returning `allow` does **not** bypass MCP approval (separate paths) |
| **MCPoison mitigation** | Re-approval required when MCP server config (command/args) changes |

**Lessons for DesktopMax:**

- **Three-tier execution gate** (allowlist → sandbox → classifier) is the state of the art for "safe autonomy."
- **`permissions.json` at user + project scope** enables team workflows.
- **Per-server network policy** is expected for remote/HTTP MCP servers.
- **Hooks ≠ permissions** — keep audit and deny hooks separate from allowlist logic.

### 1.3 MCP protocol (baseline)

MCP servers expose:

| Capability | Permission surface |
|------------|-------------------|
| **Tools** | Invoked by model; highest risk |
| **Resources** | Read by URI; medium risk (data exfil) |
| **Prompts** | Template fetch; lower risk |
| **Sampling** | Server requests LLM completion from client — **high risk; disabled by default in DesktopMax** |

DesktopMax implements client role only (no MCP server hosting in Phase 5).

### 1.4 User expectations matrix

| Expectation | Claude Code | Cursor | DesktopMax target |
|-------------|-------------|--------|-------------------|
| Prompt before first tool use | ✅ | ✅ | ✅ |
| "Allow once" | ✅ | ✅ | ✅ |
| "Always allow" persists across sessions | ✅ CLI; ❌ Cowork | ✅ allowlist | ✅ **required** |
| Per-tool granularity | ✅ | ✅ | ✅ |
| Per-server granularity | ✅ | ✅ | ✅ |
| Per-conversation override | ❌ | partial | ✅ |
| Deny / block list | ✅ | ✅ (via classifier) | ✅ |
| Read-only auto-allow | ✅ built-in tools | via classifier | ✅ explicit risk class |
| Config change invalidates trust | partial | ✅ | ✅ |
| Audit log | ❌ | partial | ✅ |
| Offline / local-first | N/A | N/A | ✅ no cloud dependency |
| LM Studio text-only path | N/A | N/A | ✅ resource injection |

---

## 2. DesktopMax permission model

### 2.1 Design principles

1. **Deny > Ask > Allow** — same precedence as Claude Code; predictable and safe.
2. **Persistent grants** — "Always allow" survives app restart; stored in SQLite with config hash.
3. **Scope hierarchy** — more specific scopes override general ones **within the same effect tier**, but deny always wins.
4. **Separate surfaces** — tools, resources, and prompts have independent rule namespaces.
5. **Conversation overrides** — user can tighten or loosen (never below global deny) per chat.
6. **No silent bypass** — hooks and automation cannot grant allow; they may only deny or log.
7. **Local-first storage** — rules and grants in `~/.config/desktopmax/mcp.db`; optional project file.

### 2.2 Run modes (global default)

Set via `[mcp].default_run_mode` or UI Settings → MCP → Run Mode.

| Mode | ID | Description |
|------|-----|-------------|
| **Manual** | `manual` | Prompt for every call not explicitly allowed (default) |
| **Allowlist** | `allowlist` | Matching rules run immediately; everything else prompts |
| **Auto-review** | `auto_review` | Allowlist first, then optional sandbox, then local classifier (Phase 5b; stub in 5a) |
| **Run all** | `run_all` | Auto-run all except explicit `deny` and `ask` rules + circuit breakers |
| **Deny by default** | `deny_by_default` | Block unless explicitly allowed (Claude Code `dontAsk` analogue) |

Circuit breakers (always prompt, even in `run_all`):

- First use of server after config hash change
- Tools classified `risk: critical` (arbitrary shell, filesystem delete outside workspace)
- Sampling requests (disabled entirely unless explicit opt-in)

### 2.3 Effect types

| Effect | Model sees tool? | On invoke |
|--------|------------------|-----------|
| **allow** | Yes | Execute immediately |
| **ask** | Yes | Show permission prompt |
| **deny** | Configurable: hide or show-but-block | Block; return error to model |
| **allow_once** | Yes | Execute; grant expires at end of turn |
| **allow_session** | Yes | Execute; grant expires when conversation closes |

Prompt choices map to effects:

| User clicks | Stored as |
|-------------|-----------|
| Allow | `allow_once` (this invocation only) |
| Always allow | `allow` rule persisted + `mcp_approval_grant` row |
| Deny | Block; optional "Deny always" → `deny` rule |
| Deny always | `deny` rule persisted |

### 2.4 Rule pattern syntax

DesktopMax uses **`server:tool`** as canonical syntax (Cursor-compatible), with extensions:

```
# Basic
filesystem:read_file
filesystem:*                    # all tools on server
*:read_file                       # tool name on any server (discouraged; warn in UI)
*:*                               # all MCP (equivalent to run_all for MCP only)

# Claude Code compatibility (accepted at import, normalized internally)
mcp__filesystem__read_file  →  filesystem:read_file

# Resource URIs (resources namespace)
filesystem:resource://path/* 
*:resource://*.env              # deny reading .env resources anywhere

# Prompts namespace
docs:prompt:generate_summary

# Risk class shorthand (DesktopMax extension)
@read                             # any tool tagged read-only
@write                            # any tool tagged write
@network                          # HTTP egress from server
@exec                             # subprocess/shell tools
```

**Argument-aware rules** (Phase 5b):

```toml
[[mcp.permissions.ask]]
pattern = "filesystem:write_file"
when = { "path": { "prefix": "/Users/me/projects/" } }
```

JSON path matching on tool input; exact match on specified keys only.

### 2.5 Scope hierarchy

Rules are collected from sources in order; **deny from any scope applies globally**.

| Priority | Source | Path / store |
|----------|--------|--------------|
| 1 (highest) | Managed policy | Future: `managed-mcp.toml` (enterprise) |
| 2 | Global user rules | `~/.config/desktopmax/mcp-permissions.toml` + `mcp.db` |
| 3 | Project rules | `.desktopmax/mcp-permissions.toml` |
| 4 | Server default | `[[mcp.servers]].permissions` inline |
| 5 | Conversation override | `mcp_conversation_override` table |
| 6 (lowest) | Ephemeral grant | `allow_once` / prompt decision |

**Within ask vs allow only:** more specific pattern wins.

Specificity order: `server:tool` > `server:*` > `*:tool` > `*:*` > `@risk`

### 2.6 Risk classification

Each tool is tagged at discovery time (static heuristics + optional server manifest):

| Class | Default in `manual` mode | Examples |
|-------|--------------------------|----------|
| `read` | Auto-allow optional setting | read_file, list_dir, resource fetch |
| `write` | Ask | write_file, create_issue |
| `network` | Ask | fetch URL, API POST |
| `exec` | Ask | run_command, bash |
| `critical` | Always ask | delete_*, rm, format, deploy |

Config:

```toml
[mcp]
auto_allow_read = true   # auto-allow @read in manual mode (like Claude Code built-ins)
```

### 2.7 Server-level controls

Each `[[mcp.servers]]` entry:

```toml
[[mcp.servers]]
id = "github"
enabled = true
transport = "stdio"           # stdio | streamable_http
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env = { "GITHUB_TOKEN" = "keychain:github-mcp-token" }
run_mode = "inherit"          # or manual | allowlist | ...
network_policy = "allowlist"  # allow_all | allowlist | deny_all | no_sandbox
network_allowlist = ["api.github.com"]
tools = []                    # empty = all discovered tools
resources = ["*"]             # resource URI patterns allowed for injection
prompts = ["*"]
permissions = { allow = [], ask = [], deny = [] }
health_check_interval_secs = 60
```

**Config hash:** SHA-256 of `(transport, command, args, env keys, url)` — not env values. Hash change → invalidate `always allow` grants for that server.

### 2.8 Per-conversation overrides

Users can tighten MCP access for sensitive chats (e.g. work vs personal).

```toml
# Stored in mcp.db, edited via UI
conversation_id = "..."
server_id = "github"
effect = "deny"              # deny | ask | allow
pattern = "*"                # or specific tool
```

Rules:

- Conversation **deny** stacks with global deny
- Conversation **allow** cannot override global **deny**
- UI: "MCP tools for this chat" panel in conversation header

### 2.9 Permission prompt UI

When `ask` triggers:

```
┌─────────────────────────────────────────────────────────┐
│  MCP tool request                                       │
│  Server: filesystem                                     │
│  Tool:   write_file                                     │
│  ─────────────────────────────────────────────────────  │
│  path: "/Users/me/projects/app/src/main.rs"             │
│  content: "..."  [expand]                               │
│  ─────────────────────────────────────────────────────  │
│  Risk: write · Network: none                            │
│                                                         │
│  [Allow once]  [Always allow ▾]  [Deny]  [Deny always]  │
│                                                         │
│  ☐ Apply to all tools from this server this session     │
└─────────────────────────────────────────────────────────┘
```

Always allow submenu: "This tool only" | "All tools on this server" | "All @read tools"

Keyboard: Enter = Allow once, ⌘⏎ = Always allow (Claude Desktop convention)

### 2.10 Auto-review mode (Phase 5b)

Deferred implementation stub; architecture reserved:

```
invoke(tool_call)
  → if matches allowlist: execute
  → else if sandboxable (local stdio, no network): run in sandbox, audit result
  → else if classifier available: local LLM + [mcp.auto_review] instructions
  → else: permission prompt
```

Config:

```toml
[mcp.auto_review]
allow_instructions = [
  "Allow read-only MCP calls that inspect local project files.",
  "Allow idempotent GET-style API reads."
]
block_instructions = [
  "Block any tool that deletes files or sends POST to external URLs.",
  "Block npx-based servers not in the approved catalog."
]
classifier_model = ""   # empty = active provider; optional small local model later
```

**Important:** Classifier never overrides explicit `deny` rules.

### 2.11 Audit log

Append-only table `mcp_audit_log`:

| Column | Description |
|--------|-------------|
| `id` | UUID |
| `timestamp` | UTC |
| `conversation_id` | Optional |
| `server_id` | |
| `capability` | tool / resource / prompt |
| `name` | Tool or URI |
| `arguments_hash` | SHA-256 of args (not raw secrets) |
| `decision` | allowed / denied / prompted / error |
| `rule_matched` | Pattern that decided |
| `duration_ms` | |
| `error` | Optional |

UI: filterable log in MCP manager; export JSON for debugging.

Retention: configurable `mcp.audit_retention_days` (default 90).

---

## 3. Architecture

### 3.1 Crate layout

```
crates/mcp/
  src/
    lib.rs
    error.rs
    types.rs           # ServerConfig, ToolDef, ResourceDef, PromptDef
    client.rs          # rmcp wrapper, transport selection
    manager.rs         # McpManager: load, health, dispatch
    permissions/
      mod.rs
      engine.rs        # evaluate(pattern, context) -> Effect
      rules.rs         # load from TOML + DB
      grants.rs        # always-allow persistence + hash invalidation
      risk.rs          # classify tools
    knowledge.rs       # McpKnowledgeSource (KnowledgeSource impl)
    audit.rs
    events.rs          # McpToolInvoked, McpPermissionPrompted, ...
```

### 3.2 Dual dispatch

```mermaid
flowchart TD
    subgraph prepare [prepare_turn]
        K[KnowledgeRuntime]
        M[McpKnowledgeSource]
        K --> M
        M -->|resources as chunks| Session
    end

    subgraph agent [Agent loop - tool-capable providers]
        A[Agent::stream_send]
        A -->|tool_use| E[execute_tool]
        E -->|builtin| B[Read/Grep/Bash...]
        E -->|mcp:*| MCP[McpManager::invoke_tool]
        MCP --> PE[PermissionEngine]
    end

    Session --> A
    Session --> prepare
```

**LM Studio path:** `McpKnowledgeSource::retrieve()` fetches allowed resources only; tools never enter `CompletionRequest.tools`.

**Anthropic path:** MCP tools registered as dynamic `ToolDefinition` with namespaced names: `mcp__filesystem__read_file` (Claude-compatible) or `filesystem:read_file` (configurable).

Recommendation: **default Claude-compatible naming** for prompt portability; normalize in permission engine.

### 3.3 Integration with EventBus

Extend conversation events (or parallel MCP bus):

```rust
McpToolInvoked { server_id, tool_name, decision, conversation_id }
McpPermissionRequired { prompt_id, server_id, tool_name, arguments_preview }
McpPermissionResolved { prompt_id, user_choice }
McpServerHealthChanged { server_id, status }
```

Phase 3 feedback can tag MCP-related failures (`labels.mcp_error`).

### 3.4 Secrets

```toml
env = { "API_KEY" = "keychain:mcp-github-api-key" }
```

Resolution at server start via OS keychain; never persist resolved values. Log only key names.

---

## 4. Persistence schema (`mcp.db`)

SQLite at `~/.config/desktopmax/mcp.db`:

```sql
CREATE TABLE mcp_server_state (
    id TEXT PRIMARY KEY,
    config_hash TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    last_health TEXT,
    last_error TEXT,
    discovered_tools JSONB NOT NULL DEFAULT '[]',
    discovered_resources JSONB NOT NULL DEFAULT '[]',
    updated_at TEXT NOT NULL
);

CREATE TABLE mcp_permission_rule (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,          -- global | project | server | conversation
    scope_id TEXT,                -- conversation_id or server_id when scoped
    effect TEXT NOT NULL,         -- allow | ask | deny
    pattern TEXT NOT NULL,
    when_json TEXT,               -- optional argument conditions
    created_at TEXT NOT NULL,
    source TEXT NOT NULL          -- user | import | prompt_always_allow
);

CREATE TABLE mcp_approval_grant (
    id TEXT PRIMARY KEY,
    server_id TEXT NOT NULL,
    pattern TEXT NOT NULL,
    config_hash TEXT NOT NULL,    -- invalidates on server config change
    granted_at TEXT NOT NULL,
    grant_type TEXT NOT NULL      -- tool | server | risk_class
);

CREATE TABLE mcp_conversation_override (
    conversation_id TEXT NOT NULL,
    server_id TEXT NOT NULL,
    effect TEXT NOT NULL,
    pattern TEXT NOT NULL DEFAULT '*',
    PRIMARY KEY (conversation_id, server_id, pattern)
);

CREATE TABLE mcp_audit_log (
    id TEXT PRIMARY KEY,
    timestamp TEXT NOT NULL,
    conversation_id TEXT,
    server_id TEXT NOT NULL,
    capability TEXT NOT NULL,
    name TEXT NOT NULL,
    arguments_hash TEXT,
    decision TEXT NOT NULL,
    rule_matched TEXT,
    duration_ms INTEGER,
    error TEXT
);

CREATE TABLE mcp_permission_prompt (
    id TEXT PRIMARY KEY,
    conversation_id TEXT,
    server_id TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    arguments_json TEXT NOT NULL,
    status TEXT NOT NULL,         -- pending | resolved
    resolution TEXT,
    created_at TEXT NOT NULL
);
```

---

## 5. Configuration reference

### 5.1 Full example

```toml
[mcp]
enabled = true
default_run_mode = "manual"
auto_allow_read = true
audit_retention_days = 90

[mcp.permissions]
allow = [
  "filesystem:read_*",
  "@read",
]
ask = [
  "filesystem:write_*",
  "github:*",
]
deny = [
  "*:delete_*",
  "*:resource://*/.env",
  "*:resource://*/.ssh/*",
]

[[mcp.servers]]
id = "filesystem"
enabled = true
transport = "stdio"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-filesystem", "/Users/me/projects"]
run_mode = "inherit"
network_policy = "deny_all"

[[mcp.servers]]
id = "github"
enabled = false
transport = "stdio"
command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env = { "GITHUB_PERSONAL_ACCESS_TOKEN" = "keychain:github-pat" }
network_policy = "allowlist"
network_allowlist = ["api.github.com", "github.com"]

[[mcp.servers]]
id = "remote-docs"
enabled = false
transport = "streamable_http"
url = "http://127.0.0.1:3000/mcp"
network_policy = "allowlist"
network_allowlist = ["127.0.0.1:3000"]
```

### 5.2 Project overrides

`.desktopmax/mcp-permissions.toml`:

```toml
[mcp.permissions]
deny = ["*:write_*"]   # this repo: read-only MCP
allow = ["filesystem:read_*"]
```

Merged at project open; project rules cannot override user global deny.

### 5.3 Environment variables

| Variable | Effect |
|----------|--------|
| `DESKTOPMAX_MCP_ENABLED` | Enable/disable MCP |
| `DESKTOPMAX_MCP_DB` | Override `mcp.db` path |
| `DESKTOPMAX_MCP_RUN_MODE` | Override default run mode |
| `DESKTOPMAX_TEST_MCP_SERVER` | Live integration test server command |

---

## 6. UI specification — MCP Server Manager

Location: Settings → MCP (new tab) + conversation header chip when MCP active.

### 6.1 Server list view

| Column | Content |
|--------|---------|
| Status dot | healthy / degraded / offline |
| Name | `id` + display name |
| Transport | stdio / HTTP |
| Tools | count discovered |
| Run mode | inherited or override |
| Actions | Enable, Edit, Test, Logs |

**Add server wizard:**

1. Choose template (filesystem, github, postgres, custom) or paste JSON config
2. Set transport + command/URL
3. Configure env vars (keychain picker)
4. Set default permission posture (ask all / allow read / inherit global)
5. Test handshake → show discovered tools/resources

### 6.2 Tool inspector

- Search/filter tools
- Show JSON schema
- **Test invoke** button → runs through permission engine (will prompt if needed)
- Set per-tool effect override (allow/ask/deny) with one click
- Show risk class badge

### 6.3 Permission rules editor

- Three-column mental model: **Allow | Ask | Deny**
- Drag tools between columns
- Pattern editor with autocomplete
- Import from Claude Code `settings.json` / Cursor `permissions.json`
- Export current rules

### 6.4 Conversation MCP panel

- Enabled servers for this chat (subset of global)
- Override toggles: "Strict (read-only only)" | "Inherit global" | "Custom"
- Quick deny all MCP for this conversation

### 6.5 Audit log viewer

- Table with timestamp, server, tool, decision, duration
- Click row → expand arguments preview (redacted secrets)
- Filter by conversation, server, decision

---

## 7. Security considerations

| Threat | Mitigation |
|--------|------------|
| **MCPoison** ( malicious config change) | Config hash invalidates grants; re-prompt on change |
| **Credential exfil via env** | Keychain refs; audit log never stores secret values |
| **Over-privileged allowlist** | UI warns on `*:*`; require typed confirmation |
| **Resource URI leakage** | Resource rules separate from tools; `.env` deny defaults |
| **Sampling abuse** | Disabled by default; explicit opt-in with ask |
| **Remote MCP MITM** | TLS required for non-localhost HTTP; certificate pinning future work |
| **Prompt injection via tool results** | Same sanitization as knowledge chunks; length limits |

---

## 8. Implementation phases within Phase 5

| Sub-phase | Deliverable |
|-----------|-------------|
| **5a** | rmcp client, McpManager, stdio transport, manual + allowlist modes, permission prompt UI, audit log, Anthropic tool dispatch |
| **5b** | Streamable HTTP, auto_review classifier, argument-aware rules, project permissions file |
| **5c** | McpKnowledgeSource for LM Studio, resource injection, conversation overrides UI |
| **5d** | Import/export Claude/Cursor permission formats, enterprise managed policy hooks |

Each sub-phase compiles independently.

---

## 9. Test plan

### Unit tests

- Permission engine precedence (deny > ask > allow)
- Pattern matching: `server:*`, `*:tool`, `@read`
- Config hash change invalidates grants
- Conversation override cannot bypass global deny
- Risk classifier on fixture tool schemas

### Integration tests

- Mock stdio MCP server (in-repo fixture crate or script)
- Full flow: discover → prompt → allow once → deny always
- `#[ignore]` live: `DESKTOPMAX_TEST_MCP_SERVER=npx -y @modelcontextprotocol/server-everything`

### UI tests

- Manual: add server, invoke tool, verify prompt + audit entry
- Playwright (optional): permission modal buttons

---

## 10. Import compatibility

### From Cursor `permissions.json`

```json
{ "mcpAllowlist": ["filesystem:read_file", "github:*"] }
```

→ Converts to `mcp.permissions.allow` rules.

### From Claude Code `settings.json`

```json
{ "permissions": { "allow": ["mcp__github__*"], "deny": ["mcp__puppeteer__*"] } }
```

→ Normalizes `mcp__server__tool` → `server:tool`.

Import command: `desktopmax mcp import-permissions --from cursor|claude --path ...`

---

## 11. Open questions (resolve during 5a)

| Question | Proposal |
|----------|----------|
| Tool naming in API | Default `mcp__server__tool`; configurable alias `server:tool` |
| Sandbox for stdio MCP | Phase 5b; start with network_policy only for HTTP |
| Classifier without cloud | Use active local model via LM Studio; skip if unavailable → prompt |
| Multiple concurrent prompts | Queue prompts; show one modal at a time per conversation |

---

## 12. Related documents

- [ROADMAP.md](ROADMAP.md) — Phase 5 checklist
- [KNOWLEDGE.md](KNOWLEDGE.md) — `KnowledgeSource` trait for resource injection
- [AGENTS.md](../AGENTS.md) — core independence rule

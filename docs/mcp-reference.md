# Pineburst MCP Reference

Pineburst exposes a local Model Context Protocol (MCP) server over **Streamable HTTP** (`http://127.0.0.1:47831/mcp`) and a **stdio proxy** (`pine --mcp-stdio --agent <name>`), as well as an on-demand CLI bridge (`pine protocol`, `pine tools --json`, `pine call <tool>`).

## Dynamic Tool Tiering (18 Core + 11 Opt-in = 29 Tools)

To minimize agent context overhead, `tools/list` dynamically filters tools based on `.pineburst.json`:

- **18 Core Tools** are always exposed (Code/UI/Board, Standby Worker Pool, Worktree Landing, and Inline Review).
- **11 Opt-in Tools** are exposed only when their corresponding module is enabled in `.pineburst.json` or **Settings > Advanced Modules (Opt-in)**.

### Disabled Module Behavior

If an agent invokes an opt-in tool directly via `tools/call` while its module is disabled, Pineburst does **not** return an MCP protocol error. Instead, it returns a normal tool result containing structured JSON:

```json
{
  "status": "disabled",
  "module": "<module>",
  "hint": "Enable <module>.enabled in .pineburst.json or Settings > Advanced Modules."
}
```

---

## Core Tools (18 — Always Exposed)

### Code, UI & Shared Board (6)

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_open` | `path, start_line, end_line?, title?, note?, focus?` | Open a file and line range in the read-only Code Viewer with an optional title, inline note, and focus toggle. |
| `pine_burst` | `widget_id, scope, title, components?, ui_uri?, ui_html?, kind?` | Create or update a declarative Burst action widget or persisted Verification Lever (`kind: "lever"`) or MCP Apps `ui://` HTML view. |
| `pine_clear_burst` | `widget_id` | Remove an active Burst widget by `widget_id`. |
| `pine_run_lever` | `widget_id, button_id, inputs?, confirmed?` | Run a registered Verification Lever button command, streaming live output to Stream and returning `exit_code`, `passed`, `stdout`, `stderr`, and `duration_ms`. |
| `pine_board_post` | `content, to_agent?, related_path?` | Post a concise message to the shared Board (`@worker-id` mentions automatically dispatch the targeted Standby Worker). |
| `pine_board_read` | `since_id?, mention_only?` | Read shared Board messages after `since_id` or filter to messages mentioning the calling agent / `@all`. |

### Standby Worker Pool (6)

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_list_workers` | `include_disabled?` | List worker pool enabled state, `default_verify_cmd`, and configured Standby Workers. |
| `pine_register_worker` | `display_name, role, runner, id?, fruit_icon?, auto_worktree?, fallback_worker_id?, enabled?, tier?, verify_cmd?, max_verify_retries?, max_diff_lines?` | Register or update a CLI or OpenAI-compatible Standby Worker and persist it to `.pineburst.json`. |
| `pine_remove_worker` | `id` | Remove a Standby Worker from the live pool and `.pineburst.json`. |
| `pine_toggle_worker` | `enabled, id?` | Enable or disable a specific Standby Worker (`id`), or toggle the master Worker Pool switch when `id` is omitted. |
| `pine_dispatch_worker` | `worker_id, task, related_path?, wait_for_result?, verify_cmd?, acceptance_criteria?` | Dispatch a task to a Standby Worker with optional isolated worktree, verification gate, self-correction retries, and automatic quota fallback. |
| `pine_worker_status` | `job_id` | Inspect the status (`running`, `verifying`, `verified`, `done`, `failed`), changed files, diff stats, and output summary of a worker job. |

### Worktree Landing & Inline Review (6)

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_worktree_preflight` | `worktree_path, worker_id?, job_id?` | Inspect worktree changes, ahead commits, touched protected paths, diff stats, and merge conflicts without modifying files or branches. |
| `pine_worktree_land` | `worktree_path, mode, confirmed, worker_id?, job_id?, commit_message?, cleanup?, run_post_verify?, allow_dirty_target?, automerge?` | Land worker changes (`squash_merge`, `apply_patch`, or `push_pr`) after explicit user approval (`confirmed: true`). |
| `pine_worktree_discard` | `worktree_path, confirmed, worker_id?, job_id?, delete_branch?` | Discard a worker worktree (and optionally its temporary branch) after explicit user approval (`confirmed: true`). |
| `pine_ensure_branch` | `branch_name?, task?` | Ensure the workspace is on a feature branch (creates and switches from base branches when `git.auto_branch` is enabled or requested). |
| `pine_review_pull` | `status?, path?, job_id?` | Pull open (or all) inline review comments for the active workspace, optionally filtered by file `path` or `job_id`. |
| `pine_review_resolve` | `ids, note?` | Resolve inline review comments by ID after applying requested feedback. |

---

## Opt-in Tools (11 — Conditionally Exposed)

### Branch Symbol Graph (`hooks.enabled || librarian.enabled`) — 1 Tool

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_graph` | `path, symbol_name, depth?, include_docs?` | Inspect LSP / Tree-sitter call and reference relationships around a symbol and render the Branch graph canvas (optionally linking doc/research nodes). |

### Project Librarian & Research (`librarian.enabled`) — 6 Tools

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_catalog` | `query?, scope?, include_docs?, include_research?` | Query the live workspace catalog (files, markdown headers, links, symbols, `top_dirs`, architecture tags, and active research docs). |
| `pine_brief` | `task, focus_paths?, max_tokens?, summarize?` | Generate a token-budgeted context briefing with file/symbol pointers, excluded candidates, doc sections, research memory, and Architecture Guard warnings. |
| `pine_librarian_audit` | `target, scope?` | Audit broken doc links, stale research docs, debt hotspots, and folder tidy candidates, producing a `TidyPlan` when moves are proposed. |
| `pine_librarian_tidy` | `plan_id, dry_run?` | Phase 2 of folder tidying: preview a `TidyPlan` (`dry_run: true`) or execute approved moves inside an isolated worktree. |
| `pine_research_save` | `topic, findings, decision?, rejected_options?, related_paths?, related_deps?, tags?, sources?, expires_after_days?` | Save a structured research note with YAML frontmatter under `docs/research/`. |
| `pine_research_list` | `query?, status?, include_stale?` | List saved research notes with freshness/`[STALE]` indicators and optional query/status filtering. |

### Resource Gatekeeper (`gatekeeper.enabled`) — 3 Tools

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_claim` | `resource, mode, ttl_sec?, reason?` | Claim a `read`, `write`, or `exclusive` lease on a resource (`file:`, `dir:`, `port:`, `build:`, `gpu:`, `budget:`, `action:`) with conflict and concurrency checks. |
| `pine_release` | `lease_id?, resource?` | Release a specific lease or all leases held by the calling agent on a resource. |
| `pine_resources` | `prefix?` | List active Gatekeeper resource leases, optionally filtered by resource prefix. |

### Proactive Companion (`proactive.enabled`) — 1 Tool

| Tool | Key Arguments | Description |
| :--- | :--- | :--- |
| `pine_proactive_status` | *(none)* | Inspect Proactive Companion status, snooze state, muted triggers, hourly prompt count/limit, and recent prompts. |

---

## MCP Resources

| URI | MIME Type | Description |
| :--- | :--- | :--- |
| `pine://catalog` | `application/json` | Live snapshot of workspace files, headers, links, symbols, and architecture tags. |
| `pine://orchestration` | `text/markdown` | Dynamically synthesized 5-step multi-agent orchestration protocol reflecting live workers, levers, and policies. |
| `pine://orchestration/playbooks` | `text/markdown` | Configured task-type orchestration playbooks (`feature`, `bugfix`, `review`, `refactor`, etc.). |
| `ui://*` | `text/html;profile=mcp-app` | Sandboxed MCP Apps HTML UI resources registered by Burst widgets or presets. |

## MCP Prompt

| Name | Arguments | Description |
| :--- | :--- | :--- |
| `pine_orchestrate` | `task_type?, goal?` | Synthesizes Pineburst's 5-step orchestration instructions, Standby Worker roster, Verification Levers, and matching playbook guidance. |

## HTTP Pulse Hook

- **`POST /pulse`** (alias `POST /api/pulse`) on `http://127.0.0.1:47831`
  - Payload: `{ "agent_id": "...", "action": "read" | "edit", "path": "...", "start_line": 1, "end_line": 10, "cwd": "...", "agent_name": "..." }`
  - Updates live Pulse cursors, Trajectory history, per-file diffs, and (when `gatekeeper.enabled` and `soft_lock_warning` are true) posts concurrent-edit warnings on the Board.

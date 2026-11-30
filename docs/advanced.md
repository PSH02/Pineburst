# Advanced & Opt-in Modules

Pineburst keeps its **Core** experience focused on parallel git worktree execution, evidence-based verification gates, rate-limit fallback, and read-only Ask/diff review.

All back-office and live observation modules below **default to `enabled: false`** for new projects and can be enabled per-project either via **Settings > Advanced Modules (Opt-in)** in the UI or by editing `.pineburst.json` (which hot-reloads automatically).

See [`.pineburst.example.json`](../.pineburst.example.json) for a complete sample configuration, and [`docs/mcp-reference.md`](mcp-reference.md) for the corresponding opt-in MCP tools.

---

## 1. Project Librarian (`librarian`)

**Config key:** `librarian.enabled` (default: `false`)

Maintains a live workspace index of files, Markdown headers, internal links, Tree-sitter symbols, and architecture tags:

- **Live Catalog (`pine_catalog`)**: Filter workspace files, docs, symbols, and research notes by query or path scope.
- **Compressed Context Briefing (`pine_brief`)**: Packages 3–7 high-signal file/symbol pointers, `excluded_candidates`, related doc sections, active research memory, and Architecture Guard warnings within `default_brief_max_tokens` (default `2400`). Optionally auto-injected into worker prompts via `auto_inject_worker_brief`.
- **Workspace Hygiene Audit & 2-Phase Tidy (`pine_librarian_audit`, `pine_librarian_tidy`)**: Audits broken Markdown links, stale research notes, debt hotspots, and folder tidy candidates, generating a `TidyPlan`. Moves are previewed with `dry_run: true` and executed in an isolated worktree under `tidy_rules` (`max_moves_per_plan`, `require_worktree`, `require_verify_pass`, `require_approval`).

## 2. Research Memory (`research`, `docs/research`)

**Controlled by:** `librarian.enabled` + `research` config section

Stores structured investigation and architecture decision notes as Markdown with YAML frontmatter under `docs/research/YYYY-MM-DD-<slug>.md`:

- **`pine_research_save`**: Records `topic`, `findings`, `decision`, `rejected_options`, `related_paths`, `related_deps`, `tags`, `sources`, and expiration (`default_expires_after_days`, default `90`).
- **`pine_research_list`**: Searches saved notes and automatically flags **`[STALE]`** documents when their expiration window passes or when tracked dependencies in `Cargo.toml` / `package.json` change (`check_related_deps_staleness: true`).
- When `research.include_in_brief` is enabled, active research notes are included in `pine_brief` results.

## 3. Architecture Guard (`architecture_guard`)

**Config key:** `architecture_guard.enabled` (default: `false`)

Surfaces repository conventions inside `pine_brief` and diff checks without imposing noisy blocks on unconfigured repositories:

- `canonical`: Maps topics to canonical implementation paths so agents reuse existing patterns.
- `do_not_mimic`: Warns against legacy patterns to avoid copying, with `prefer_instead` guidance.
- `frozen_paths`: Marks sensitive or frozen paths with warnings in briefings.
- `forbidden_imports`: Checks prohibited module dependency edges (`from` -> `to`).
- `ratchet_diff_only` & `max_file_lines_on_growth` (default `500`): Enforces diff-only growth checks.

## 4. Resource Gatekeeper (`gatekeeper`)

**Config key:** `gatekeeper.enabled` (default: `false`)

Coordinates shared local resources and concurrent edits across multiple agents via hub-level leases and semaphores (`Active Leases` in Hub):

- **Resource Leases (`pine_claim`, `pine_release`, `pine_resources`)**: Supports `read`, `write`, and `exclusive` modes with TTL (`default_lease_ttl_sec: 300`) across prefixes like `file:`, `dir:`, `port:`, `build:`, `gpu:`, `budget:`, and `action:`. Returns `Granted` or `Denied` with holder and expiry info.
- **Concurrency Semaphores (`resource_limits`)**: Caps concurrent access to expensive local resources (e.g., `"build:cargo": { "max_concurrency": 1 }`).
- **Soft Lock Warnings (`soft_lock_warning: true`)**: When an agent edits a file via `/pulse` while another agent holds a conflicting write/exclusive lease, Pineburst posts a conflict warning on the shared Board.
- **Protected Paths (`protected_paths`)**: Highlights sensitive files (`.pineburst.json`, `src-tauri/Cargo.toml`, `package.json`) in Worktree Landing preflight summaries and excludes them from Librarian folder tidy moves.

## 5. Orchestration Skill Layer (`orchestration`)

**Config key:** `orchestration.enabled` (default: `false`)

Dynamically synthesizes Pineburst's 5-step multi-agent orchestration instructions from your live Standby Worker roster, Verification Levers, and policies:

- Exposed via MCP resources `pine://orchestration`, `pine://orchestration/playbooks`, and prompt `pine_orchestrate(task_type?, goal?)`.
- Supports per-task-type `playbooks` (`preferred_impl_tier`, `preferred_review_worker`, `require_doc_sync`, `prefer_minimal_diff`), `custom_rules`, `default_escalation_policy` (`"retry_then_escalate"`), and `external_skill_path`.

## 6. Proactive Companion (`proactive`)

**Config key:** `proactive.enabled` (default: `false`)

Observes local workflow signals and surfaces lightweight, dismissible suggestions in the UI (`prompt_language` defaults to `"en"`):

- **Triggers**: `thrashing` (repeated failures), `post_milestone` (large diff followed by idle pause), `hygiene_alert` (catalog/doc hygiene issues), and `welcome_back` (returning after `away_threshold_hours`).
- **Anti-Noise Guardrails**: `focus_guard_sec` (`45`), `max_per_hour` (`3`), `topic_cooldown_min` (`60`), UI **Snooze**, and per-trigger **Mute** controls. Inspect runtime state with `pine_proactive_status`.

## 7. Branch Symbol Graph & Realtime Pulse Hooks (`hooks`)

**Config key:** `hooks.enabled` (default: `false`)

- **Branch Symbol Graph (`pine_graph`)**: Uses LSP and Tree-sitter (Rust, TypeScript/JavaScript, Python) to map callers and callees around a symbol, optionally linking matching documentation and research nodes (`include_docs: true`), with a Timeline Scrubber in the **Graph** view. Exposed in MCP when `hooks.enabled || librarian.enabled`.
- **Realtime Pulse Hooks (`POST /pulse`)**: Captures `PreToolUse` / `PostToolUse` read and edit events from connected coding agents to drive live Pulse cursors in the Code Viewer, auto-follow (`hooks.auto_follow`), and the collapsible **Trajectory** timeline in the Hub sidebar.
- **Destructive Command Patterns (`hooks.destructive_patterns`)**: Extends Pineburst's built-in destructive command confirmation guard with custom project patterns.

### Always-On Client Hook & MCP Registration (`pine setup --mode full`)

By default, `pine setup --agent auto` installs only the on-demand `run-in-pine` skill (`skill-only` mode). Passing `--mode full` (or `--hooks`) registers the MCP server and Pulse hooks for supported coding agents:

| Agent | User Scope Paths | Project Scope Paths | Registration |
| :--- | :--- | :--- | :--- |
| `claude-code` | `~/.claude.json`, `~/.claude/settings.json` | `.mcp.json`, `.claude/settings.local.json` | `mcpServers.pineburst` + `PreToolUse`/`PostToolUse` `/pulse` hooks |
| `codex` | `~/.codex/config.toml` | `.codex/config.toml` | `[mcp_servers.pineburst]` |
| `cursor` | `~/.cursor/mcp.json` | `.cursor/mcp.json` | `mcpServers.pineburst` |
| `opencode` | `~/.config/opencode/opencode.json` | `opencode.json` | `mcp.pineburst` (`type: "local"`) |
| `antigravity` | `~/.gemini/antigravity/mcp_config.json` | `.gemini/antigravity/mcp_config.json` | `mcpServers.pineburst` |

Use `pine uninstall --agent auto` to cleanly remove Pineburst entries without touching other MCP servers or settings.

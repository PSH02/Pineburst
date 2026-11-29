# CLAUDE.md

Repository guide for Claude Code (and compatible coding agents) working in or installing **Pineburst** (`pine`).

## Installing Pineburst & Claude Code Integration

If the user asks in natural language to install Pineburst or connect Claude Code (MCP + `/pulse` hooks), follow [`skills/install-pineburst/SKILL.md`](skills/install-pineburst/SKILL.md).

- Default install: `./scripts/install.sh --agent claude-code` or `pine setup --agent claude-code`. This installs `run-in-pine` in `~/.claude/skills/`. Use `--scope project` for `.claude/skills/`.
- Always-on observation: `pine setup --agent claude-code --mode full` merges the MCP server and Pulse hooks into the Claude Code configuration.
- Run `pine doctor --json` to verify registration. A stopped Hub is normal in on-demand mode.

## Explicit Pineburst Runs

Use [run-in-pine](skills/run-in-pine/SKILL.md) when the user invokes `/run-in-pine` or explicitly requests Pineburst. Use `pine protocol --goal "<task>"` to start the Hub and read the protocol, `pine tools --json` to discover the schemas, and `pine call <tool> [json]` to run a tool. Use `--stdin` for large JSON and `--headless` when no window is wanted.

- `pine setup --agent <client> [--scope user|project] [--mode skill-only|full]`
- `pine doctor [--port 47831] [--json]`
- `pine uninstall --agent <client> [--scope user|project] [--dry-run] [--json]`
- `pine --headless [--workspace <dir>] [--port 47831]`
- `pine --mcp-stdio --agent <name> [--cwd <dir>] [--port 47831]`

## Project Layout

- `src-tauri/src/` — Tauri v2 + Rust Hub (`main.rs`, `lib.rs`, `setup.rs`, `hub.rs`, `mcp.rs`, `stdio_proxy.rs`, `models.rs`, `state.rs`, `config.rs`, `watcher.rs`, `worker_pool.rs`, `worktree.rs`, `ask.rs`, `librarian.rs`, `orchestration.rs`, `gatekeeper.rs`, `proactive.rs`, `stream.rs`, `branch/`)
- `src/` — React + TypeScript + Vite UI (`App.tsx`, `store/useHubStore.ts`, `components/`, `i18n/`, `lib/api.ts`, `types/pineburst.ts`, `utils/agentCopy.ts`)
- `pineburst-spec.md` — Detailed Korean specification
- `skills/install-pineburst/SKILL.md` — Install runbook skill

## Verification Commands

Before concluding any implementation change, run:

```bash
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration
pnpm tsc --noEmit
pnpm build
```

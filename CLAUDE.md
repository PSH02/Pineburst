# CLAUDE.md

Repository guide for Claude Code (and compatible coding agents) working in or installing **Pineburst** (`pine`).

## Installing Pineburst & Claude Code Integration

If the user asks in natural language to install Pineburst or connect Claude Code (MCP + `/pulse` hooks), follow [`skills/install-pineburst/SKILL.md`](skills/install-pineburst/SKILL.md).

Quick summary for Claude Code:
- Full install + user-scope registration: `./scripts/install.sh --agent claude-code`
- Or if `pine` is already installed: `pine setup --agent claude-code --hooks --json && pine doctor --json`
- User-scope files merged non-destructively: `~/.claude.json` (`mcpServers.pineburst`) and `~/.claude/settings.json` (`hooks.PreToolUse`, `hooks.PostToolUse`)
- Project-scope option (`--scope project`): `.mcp.json` and `.claude/settings.local.json`

## Exact CLI Commands

- `./scripts/install.sh` (`--agent`, `--scope`, `--no-hooks`, `--prefix`, `--debug`, `--skip-build`, `--skip-setup`, `--dry-run`)
- `pine setup --agent <auto|all|claude-code|codex|cursor|opencode|antigravity> [--scope user|project] [--hooks|--no-hooks] [--port 47831] [--dry-run] [--json]`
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

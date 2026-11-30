# AGENTS.md

Repository guide for AI coding agents working in or installing **Pineburst** (`pine`).

## Installing Pineburst from Natural Language

When a user asks to install Pineburst, build `pine`, or register its MCP server and `/pulse` hooks for their coding agent, read and follow:
- [`skills/install-pineburst/SKILL.md`](skills/install-pineburst/SKILL.md)

## Exact CLI Commands

- **One-command build & setup** (installs `Pineburst.app` to `/Applications` + `pine` CLI symlink on macOS):
  - `./scripts/install.sh` (flags: `--agent <auto|all|claude-code|codex|cursor|opencode|antigravity>`, `--scope <user|project>`, `--no-hooks`, `--prefix <dir>`, `--app-dir <dir>`, `--debug`, `--skip-build`, `--skip-setup`, `--dry-run`)
- **Windows source install**:
  - `.\scripts\install.ps1` (supports `-Prefix <dir>`, `-Agent <name>`, `-Scope <user|project>`, `-Mode <skill-only|full>`, `-NoHooks`, `-Debug`, `-SkipBuild`, `-SkipSetup`, `-DryRun`)
- **Configure MCP & Pulse hooks**:
  - `pine setup --agent auto --hooks` (supports `--scope user|project`, `--no-hooks`, `--port <47831>`, `--dry-run`, `--json`)
- **Diagnose installation**:
  - `pine doctor` (supports `--port <47831>`, `--json`)
- **Uninstall MCP & Pulse hooks cleanly**:
  - `pine uninstall --agent auto` (supports `--scope user|project`, `--dry-run`, `--json`)
- **Run modes**:
  - `pine` — launch Tauri desktop GUI + embedded local Hub (`127.0.0.1:47831`)
  - `pine --headless [--workspace <dir>] [--port <47831>]` — run Hub without GUI
  - `pine --mcp-stdio --agent <name> [--cwd <dir>] [--port <47831>]` — MCP stdio proxy (auto-starts GUI Hub if needed and forwards `X-Pineburst-Cwd`)

## Project Layout

- `src-tauri/src/` — Rust backend & Tauri v2 Hub:
  - `main.rs`, `lib.rs`, `setup.rs` (CLI & client config installer/doctor/uninstaller)
  - `hub.rs` (Axum HTTP/SSE/WebSocket server, `/mcp`, `/pulse`, `/health`, REST API)
  - `mcp.rs` (27 MCP tools (20 default), `pine://` resources, `pine_orchestrate` prompt)
  - `stdio_proxy.rs` (MCP stdio-to-HTTP proxy)
  - `models.rs`, `state.rs`, `config.rs` (`.pineburst.json` & `~/.pineburst/projects.json`)
  - `watcher.rs`, `worktree.rs`, `stream.rs`, `branch/` (LSP & Tree-sitter call/reference graph)
  - `worker_pool.rs`, `ask.rs` (Standby Worker Pool, Poteto Mode verification levers, read-only Ask)
  - `librarian.rs`, `orchestration.rs`, `gatekeeper.rs`, `retry.rs`, `decision.rs` (research, orchestration, automatic safety, rollback, verification proofs)
- `src/` — React + TypeScript + Vite frontend (`App.tsx`, `store/useHubStore.ts`, `components/`, `i18n/`, `lib/api.ts`, `types/pineburst.ts`, `utils/agentCopy.ts`)
- `scripts/install.sh` — Portable installer script
- `skills/install-pineburst/SKILL.md` — Deterministic agent installation skill
- `docs/pineburst-integrated-spec.md` — Full Korean architectural & feature specification
- `README.md` — Korean developer documentation

## Verification Commands

Run these checks after modifying code:

```bash
# Rust checks & tests
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration

# Frontend typecheck & build
pnpm tsc --noEmit
pnpm build
```

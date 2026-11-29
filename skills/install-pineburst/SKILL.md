---
name: install-pineburst
description: Install the Pineburst (pine) binary and register its MCP server and Pulse hooks for AI coding agents (Claude Code, Codex, Cursor, OpenCode, Antigravity) from a natural-language user request.
---

# Install Pineburst (`pine`)

Follow this deterministic runbook whenever a user asks in natural language to install Pineburst, build the `pine` CLI/workbench, or register Pineburst's MCP server and `/pulse` hooks for AI coding agents.

## 1. Preflight Checks

1. Verify you are in the Pineburst repository root (where `src-tauri/Cargo.toml` and `package.json` exist):
   ```bash
   git rev-parse --show-toplevel
   ls -la src-tauri/Cargo.toml package.json
   ```
   - If the user is running from outside the repository and asked you to install Pineburst, clone it first or ask where to clone it before proceeding.
2. Verify required build toolchains are available:
   ```bash
   rustc --version
   cargo --version
   node --version
   pnpm --version
   ```
   - If any toolchain is missing, report which tool is missing and stop instead of guessing.

## 2. Build & Install the `pine` Binary

Use the repository installer script with `--skip-setup` first so building/installing the binary and configuring agent clients remain cleanly observable steps:

```bash
./scripts/install.sh --skip-setup
```

- By default, this builds the frontend (`pnpm install` + `pnpm build`) and Rust release binary with `custom-protocol` to embed the frontend, then installs `pine` to `~/.local/bin/pine`.
- Optional flags for `./scripts/install.sh`:
  - `--prefix <dir>`: Install binary into a custom directory instead of `$HOME/.local/bin`.
  - `--debug`: Build debug binary instead of release.
  - `--dry-run`: Preview the full install plan without modifying files.
- Manual equivalent (if `./scripts/install.sh` cannot be used):
  ```bash
  pnpm install
  pnpm build
  cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol
  mkdir -p "$HOME/.local/bin"
  install -m 755 src-tauri/target/release/pine "$HOME/.local/bin/pine"
  ```

Ensure the binary is runnable (use `"$HOME/.local/bin/pine"` if `~/.local/bin` is not yet in `PATH`):

```bash
PINE_BIN="$(command -v pine || echo "$HOME/.local/bin/pine")"
"$PINE_BIN" --help
```

## 3. Configure MCP Server & Pulse Hooks Safely

Determine which agent(s) the user wants configured:
- Supported `--agent` values: `auto`, `all`, `claude-code`, `codex`, `cursor`, `opencode`, `antigravity`
- Supported `--scope` values: `user` (default, global user config) or `project` (current repository only)
- Hooks flag: `--hooks` (default enabled; pass `--no-hooks` if the user explicitly wants MCP only without `/pulse` hooks)

1. **Preview changes first** with `--dry-run --json` when modifying existing user configs:
   ```bash
   "$PINE_BIN" setup --agent auto --hooks --dry-run --json
   ```
   (Use `--scope project` if the user asked for project-local registration, or `--agent <client>` for a specific client.)

2. **Apply idempotent merge**:
   ```bash
   "$PINE_BIN" setup --agent auto --hooks --json
   ```
   `pine setup` performs atomic writes and preserves all existing unrelated MCP servers, hooks, and TOML sections:
   - `claude-code`:
     - User scope: `~/.claude.json` (`mcpServers.pineburst`) + `~/.claude/settings.json` (`hooks.PreToolUse` / `hooks.PostToolUse` -> `http://127.0.0.1:47831/pulse`)
     - Project scope: `.mcp.json` + `.claude/settings.local.json`
   - `codex`:
     - User scope: `~/.codex/config.toml` (`[mcp_servers.pineburst]`)
     - Project scope: `.codex/config.toml`
   - `cursor`:
     - User scope: `~/.cursor/mcp.json` (`mcpServers.pineburst`)
     - Project scope: `.cursor/mcp.json`
   - `opencode`:
     - User scope: `~/.config/opencode/opencode.json` (`mcp.pineburst`)
     - Project scope: `opencode.json`
   - `antigravity`:
     - User scope: `~/.gemini/antigravity/mcp_config.json` (`mcpServers.pineburst`)
     - Project scope: `.gemini/antigravity/mcp_config.json`

   If `--agent auto` is used and none of the client directories exist yet, `pine setup` defaults to configuring `claude-code` and `codex`.

## 4. Verify Installation (`pine doctor`)

Run the diagnostic check and inspect the JSON output:

```bash
"$PINE_BIN" doctor --json
```

Confirm:
1. `pine` binary is resolved and executable.
2. Target client config files show `pineburst` MCP registered (and Pulse hooks present for Claude Code when `--hooks` was enabled).
3. Check Hub health if already running (`http://127.0.0.1:47831/health`). Note that `pine --mcp-stdio` automatically starts the GUI Hub on demand if it is not yet running, or the user can launch `pine` / `pine --headless` directly.

In your final response to the user, report:
- Installed binary path (`~/.local/bin/pine` or custom `--prefix`)
- Exact config file paths modified
- `pine doctor` status summary
- Next step: restart/reload their AI coding agent if needed, or run `pine` (GUI) / `pine --headless` (daemon-only) to open the workbench.

## 5. Troubleshooting & Clean Removal

### `~/.local/bin` missing from `PATH`
If `command -v pine` returns nothing after installation, tell the user to add `~/.local/bin` to their shell profile (`~/.zshrc` or `~/.bashrc`):
```bash
export PATH="$HOME/.local/bin:$PATH"
```
Until they reload their shell, `pine setup` records the resolved binary path or you can invoke `"$HOME/.local/bin/pine"` directly.

### Hub Port `47831` Check
Pineburst's local Hub listens on `127.0.0.1:47831` by default:
```bash
curl -fsS http://127.0.0.1:47831/health
```
If port `47831` is occupied by another process, pass `--port <PORT>` to `pine setup`, `pine doctor`, and `pine --headless` / `pine`.

### Clean Uninstall
To remove only `pineburst` MCP entries and Pineburst `/pulse` hooks without touching other servers or settings:
```bash
"$PINE_BIN" uninstall --agent auto --json
```
- Add `--dry-run` to preview what would be removed.
- Add `--scope project` to clean project-scoped configs.
- Add `--agent all` to remove from all 5 supported clients.

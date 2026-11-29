---
name: install-pineburst
description: Install the Pineburst binary and on-demand run-in-pine skill, with optional MCP and Pulse hooks for AI coding agents (Claude Code, Codex, Cursor, OpenCode, Antigravity) from a natural-language user request.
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

## 3. Install the Agent Skill

Select the requested client and scope (`--agent auto|all|claude-code|codex|cursor|opencode|antigravity`, `--scope user|project`). The default mode installs only the `run-in-pine` skill.

```bash
"$PINE_BIN" setup --agent auto --dry-run --json
"$PINE_BIN" setup --agent auto --json
```

For explicitly requested always-on MCP and Pulse hooks, pass `--mode full` to both commands. `--no-hooks` skips the Pulse hooks in Full mode. The one-command install script also accepts `--mode skill-only|full`.

To migrate a previous Full installation to on-demand, use `pine uninstall` for the same clients and scope, then run the default setup command. Uninstall removes Pineburst's registration entries and skill, preserving other clients' settings and skills.

## 4. Verify and Use

```bash
"$PINE_BIN" doctor --json
"$PINE_BIN" protocol --goal "Review my changes"
"$PINE_BIN" tools --json
"$PINE_BIN" call pine_brief '{"task":"Review my changes"}'
```

Only run the protocol and tool commands when explicitly requested. The Hub may be on standby after installation. Report the binary path, changed files, and doctor results. Users invoke the skill with `/run-in-pine` or an explicit request to run in Pineburst.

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

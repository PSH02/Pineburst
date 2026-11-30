English | [한국어](README.ko.md)

# Pineburst (`pine`)

> *"A lightweight local workbench to run Claude Code, Codex, OpenCode, and local LLMs in parallel git worktrees — with automatic verification gates, blast-radius guards, and rate-limit fallback."*

```
  Dispatch (@worker-id) ──▶ Isolated Git Worktree (.pineburst-worktrees/<id>)
                                      │
                                      ▼
                            Verification Gate (verify_cmd + retries)
                                      │
                                      ▼
                    Board Highlights (Verified ✓ / Failed ✗ + Blast Radius)
                                      │
                                      ▼
                Inspect Diff & Steer / Teach ──▶ Land (Squash / Patch / PR)
```

---

## Core Features

### 1. Parallel Worktree Isolation
Run multiple CLI agents (`claude`, `codex`, `opencode`, `cursor`, `aider`) and local/remote models side by side without stepping on each other's files. Workers with `auto_worktree: true` execute in isolated `.pineburst-worktrees/<id>` branches and land cleanly via **Squash Merge**, **Apply Patch**, or **Push Branch & Open PR** after preflight conflict checks.

### 2. Evidence-Based Verification Gate
Every worker run can automatically execute a verification command (`verify_cmd` or pool `default_verify_cmd`) with optional self-correction retries (`max_verify_retries`). Results post to **Board** as `Verified ✓` / `Failed ✗` evidence cards alongside `git diff --shortstat` **Blast Radius Guard** warnings (`max_diff_lines`) and pinned **Verification Levers** (`kind: "lever"`).

### 3. Auto-Fallback Worker Pool
Register CLI agents and OpenAI-compatible HTTP endpoints (`Ollama`, `LM Studio`, `vLLM`) as **Standby Workers** at zero idle cost across `heavy`, `standard`, and `fast` tiers. On HTTP `429` or quota exhaustion, Pineburst marks the worker `Exhausted` and automatically delegates to `fallback_worker_id` (with cycle detection).

### 4. Read-Only Ask & Diff Review
Use **Ask** (`Cmd/Ctrl + K`) to query your codebase or selected lines in strict read-only mode (`--permission-mode plan` / `--sandbox read-only`) with zero edits or worktrees. Inspect per-worktree diffs, send selected code directly as Steer / Fix instructions, and copy structured context with **Copy for Agent** (`Cmd/Ctrl + Shift + C`).

---

## Installation

### 1. Download & Install (macOS)

Install via Homebrew Cask (once tap is configured) or download the latest `.dmg` from [GitHub Releases](https://github.com/PSH02/Pineburst/releases):

```bash
brew install --cask pineburst
```

> **macOS Gatekeeper Note (Pre-Notarization):** Until Apple Developer ID notarization is enabled, macOS may flag the downloaded app as unverified on first launch. After moving `Pineburst.app` to `/Applications`, clear the quarantine attribute:
> ```bash
> xattr -cr /Applications/Pineburst.app
> ```

### Windows

Download the latest `.msi` or `-setup.exe` from [GitHub Releases](https://github.com/PSH02/Pineburst/releases). Windows SmartScreen may warn because the installer is not code-signed yet; choose **More info → Run anyway**. After installation, open **Settings → Install 'pine' CLI** to copy `pine.exe` to `%USERPROFILE%\.local\bin` and add that folder to your user PATH.

### 2. Enable `pine` CLI & Configure Your Agent

No Rust or Node.js toolchain is needed to use the `pine` CLI from the desktop app bundle:

1. Open **Pineburst** and click **`Install 'pine' CLI`** in Settings. On macOS this symlinks `~/.local/bin/pine` to `/Applications/Pineburst.app/Contents/MacOS/pine`; on Windows it copies `pine.exe` into `%USERPROFILE%\.local\bin` and registers that folder on your user PATH.
2. Open any Git repository — Pineburst automatically probes local CLI agents (`claude`, `codex`, `opencode`, `cursor`, `aider`), local LLM servers (`Ollama`, `LM Studio`), and test commands (`Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`) for 1-click `.pineburst.json` onboarding.
3. Configure your coding agent from your terminal:

```bash
# Install on-demand skill (/run-in-pine) — recommended default
pine setup --agent auto

# Or register always-on MCP + Pulse hooks
pine setup --agent auto --mode full

# Verify binary, Hub health, and client configuration
pine doctor
```

<details>
<summary>3. Build from source (requires Rust, Node.js, and pnpm)</summary>

```bash
git clone https://github.com/PSH02/Pineburst.git
cd Pineburst

# macOS / Linux
./scripts/install.sh

# Windows (PowerShell)
.\scripts\install.ps1
```

`./scripts/install.sh` builds the frontend (`pnpm build`), builds the Tauri macOS bundle (`Pineburst.app`) or Linux binary (`pine`), symlinks `~/.local/bin/pine`, runs `pine setup`, and checks health with `pine doctor`. On Windows, `.\scripts\install.ps1` builds the release binary, copies `pine.exe` into `%USERPROFILE%\.local\bin`, updates the user PATH, and runs the same setup and doctor steps.

Common installer flags:
- `--agent <auto|all|claude-code|codex|cursor|opencode|antigravity>` (default: `auto`)
- `--scope <user|project>` (default: `user`)
- `--mode <skill-only|full>` (default: `skill-only`)
- `--no-hooks` — skip Pulse hooks in `full` mode
- `--prefix <dir>` — custom CLI symlink/binary directory (default: `$HOME/.local/bin`)
- `--app-dir <dir>` — custom macOS `.app` directory (default: `/Applications`)
- `--dry-run` — preview steps without modifying files

Cleanly remove Pineburst agent registrations anytime:

```bash
pine uninstall --agent auto
```

</details>

---

## Running Modes & Shortcuts

```bash
# Launch Tauri desktop workbench + local Hub (127.0.0.1:47831)
pine

# Run Hub without GUI
pine --headless --workspace . --port 47831

# MCP stdio proxy for stdio-only clients
pine --mcp-stdio --agent claude-code

# On-demand CLI calls
pine protocol --goal "Review auth changes"
pine tools --json
pine call pine_dispatch_worker '{"worker_id":"codex-reviewer","task":"Review diff"}'
```

| Shortcut | Action |
| :--- | :--- |
| `Cmd/Ctrl + P` | Open files at any time; type `@` for the current file outline |
| `Cmd/Ctrl + Shift + O` | Open the current file outline |
| `Alt + [` / `Alt + ]` | Navigate Branch graph history |
| `Cmd/Ctrl + K` | Open **Quick Ask** (attaches `@path:start-end` selection or active file) |
| `Cmd/Ctrl + Shift + C` | **Copy for Agent** (copies code selection, diff, or Stream output with `@path:line` context) |

---

## Documentation

- [Advanced & Opt-in Modules (`docs/advanced.md`)](docs/advanced.md) — Project Librarian, Research (`docs/research`), Architecture Guard, automatic build safety, orchestration, Branch Symbol Graph, and Realtime Pulse Hooks.
- [MCP Reference (`docs/mcp-reference.md`)](docs/mcp-reference.md) — All 27 MCP tools (20 Core vs. 7 Opt-in), disabled-module response format, `pine://` resources, and `pine_orchestrate` prompt.
- [Example Configuration (`.pineburst.example.json`)](.pineburst.example.json) — Sample `.pineburst.json` with workers, verification levers, and opt-in modules.
- [Contributing Guide (`CONTRIBUTING.md`)](CONTRIBUTING.md)
- [Security Policy (`SECURITY.md`)](SECURITY.md)
- [License (`LICENSE`)](LICENSE) — MIT

The current product scope and UI are specified in [the integrated specification](docs/pineburst-integrated-spec.md).

# Security Policy

## Security Architecture & Guardrails

Pineburst is designed as a **local-only** multi-agent workbench with explicit guardrails around secrets, network exposure, and shell execution:

1. **Localhost-Only Hub Binding (`127.0.0.1`)**
   - The embedded Axum Hub (REST, SSE, WebSocket, `/mcp`, `/pulse`) binds strictly to `127.0.0.1` (default port `47831`) and never exposes a public network listener.
   - Worktree mutations (`pine_worktree_land`, `pine_worktree_discard`) enforce local origin validation (`localhost` / `127.0.0.1` / `[::1]`) and require `confirmed: true`.

2. **No Plaintext Secrets (`api_key_env`)**
   - OpenAI-compatible workers store only the **environment variable name** in `.pineburst.json` (via `api_key_env`, e.g. `"OLLAMA_API_KEY"` or `"OPENAI_API_KEY"`), never raw API keys.
   - Pineburst resolves the secret from the process environment at request time and does not persist API keys to project config or registry files.

3. **Destructive Command Confirmation**
   - Shell commands executed via Verification Levers or Stream (`POST /api/run`) are scanned against built-in destructive command patterns (such as `rm -rf`, `git reset --hard`, `git clean -fd`, `git push --force`, `DROP TABLE`, `mkfs`, `dd`, `sudo`, `terraform destroy`) as well as project-configured `hooks.destructive_patterns`.
   - Matching commands or buttons marked `destructive: true` return `CONFIRMATION_REQUIRED` and require explicit user confirmation (`confirmed: true`) before execution.

4. **Strict Read-Only Ask Mode**
   - **Ask** runs responders in read-only mode (`claude` with `--permission-mode plan`, `codex` with `--sandbox read-only`) and never provisions worktrees or executes `verify_cmd`.

## Supported Versions

Security fixes are applied to the latest release on the default branch.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities.

Instead, report vulnerabilities privately via **GitHub Security Advisories** (`Security` tab -> `Report a vulnerability` on [PSH02/Pineburst](https://github.com/PSH02/Pineburst/security/advisories)) with:

- A clear description of the issue and potential impact
- Steps to reproduce or a minimal proof of concept
- Affected version / commit and OS

We will acknowledge receipt and work with you on verification and a fix before public disclosure.

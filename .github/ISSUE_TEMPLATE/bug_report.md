---
name: Bug report
about: Report a bug or unexpected behavior in Pineburst
title: "[Bug]: "
labels: bug
assignees: ""
---

## Describe the Bug
A clear and concise description of what went wrong.

## Steps to Reproduce
1. Launch Pineburst (`pine` / desktop app / `--headless`)
2. Action taken (e.g., dispatch worker, run verification lever, `pine setup`, etc.)
3. Observed error or unexpected behavior

## Expected Behavior
What you expected to happen instead.

## Environment
- **OS & Architecture**: (e.g., macOS 15 arm64 / x86_64)
- **Pineburst Version / Commit**: (e.g., `v0.1.0` or commit SHA)
- **Install Method**: (Homebrew Cask / GitHub Release / Source build)
- **Connected Agents / Workers**: (e.g., Claude Code, Codex, OpenCode, Ollama)

## Diagnostics
If relevant, paste sanitized output from:
```bash
pine doctor --json
```
*(Please remove any private file paths or tokens before submitting.)*

# Contributing to Pineburst

Thank you for your interest in contributing to Pineburst!

## Prerequisites

- **Rust toolchain** (`rustc` and `cargo`, stable)
- **Node.js** (v20+ / v22 recommended) and **pnpm** (v10)
- **Git** (worktree support)
- Platform Tauri prerequisites (Xcode Command Line Tools on macOS)

## Local Development Setup

```bash
git clone https://github.com/PSH02/Pineburst.git
cd Pineburst
pnpm install
pnpm tauri dev
```

For headless Hub development without launching the Tauri desktop window:

```bash
cargo run --manifest-path src-tauri/Cargo.toml -- --headless --workspace . --port 47831
```

## Verification & Test Commands

Run all checks below before opening a pull request:

```bash
# Rust checks and tests
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration

# Frontend typecheck and production bundle
pnpm tsc --noEmit
pnpm build
```

## Project Layout

- `src-tauri/src/` — Rust backend & Tauri v2 local Hub (`hub.rs`, `mcp.rs`, `models.rs`, `config.rs`, `setup.rs`, `worker_pool.rs`, `worktree.rs`, `ask.rs`, `stream.rs`, `librarian.rs`, `orchestration.rs`, `gatekeeper.rs`, `proactive.rs`, `branch/`)
- `src/` — React + TypeScript + Vite frontend (`App.tsx`, `components/`, `store/useHubStore.ts`, `i18n/locales/`, `lib/api.ts`, `types/pineburst.ts`)
- `skills/` — Agent skills (`install-pineburst`, `run-in-pine`)
- `docs/` — Architecture, advanced modules, and MCP reference documentation

## Pull Request Checklist

- [ ] Changes stay focused and preserve Core vs. Opt-in module boundaries (new back-office or noisy features should default to opt-in).
- [ ] All 5 verification commands above pass locally (`cargo check`, `cargo test --lib`, `cargo test --test integration`, `pnpm tsc --noEmit`, `pnpm build`).
- [ ] User-facing UI text is added to all locale files (`src/i18n/locales/{en,ko,ja,zh}.json`).
- [ ] Documentation (`README.md`, `README.ko.md`, `docs/advanced.md`, or `docs/mcp-reference.md`) is updated if CLI flags, config keys, or MCP tools changed.
- [ ] No local machine paths, credentials, or temporary `.pineburst.json` edits are committed.

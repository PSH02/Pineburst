#!/usr/bin/env bash
set -euo pipefail

OS_NAME="$(uname -s)"
PREFIX="${HOME}/.local/bin"
APP_DIR=""
AGENT="auto"
SCOPE="user"
MODE="skill-only"
NO_HOOKS=0
DEBUG_BUILD=0
SKIP_BUILD=0
SKIP_SETUP=0
DRY_RUN=0

usage() {
  cat <<'EOF'
Pineburst installer

Usage:
  ./scripts/install.sh [options]

Options:
  --prefix <dir>     Install directory for `pine` CLI symlink/binary (default: $HOME/.local/bin)
  --app-dir <dir>    macOS app bundle install directory (default: /Applications, fallback: $HOME/Applications)
  --agent <name>     auto | all | claude-code | codex | cursor | opencode | antigravity (default: auto)
  --scope <scope>    user | project (default: user)
  --mode <mode>      skill-only | full (default: skill-only)
  --no-hooks         Disable Claude Code Pulse hook installation
  --debug            Build debug bundle/binary instead of release
  --skip-build       Skip frontend and Rust builds (install existing target bundle/binary)
  --skip-setup       Skip running `pine setup` after installing
  --dry-run          Print the installation plan and exit 0 without modifying anything
  -h, --help         Show this help message
EOF
}

require_arg() {
  local flag="$1"
  local remaining="$2"
  if [[ "$remaining" -lt 2 ]]; then
    echo "Error: $flag requires an argument" >&2
    exit 1
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prefix)
      require_arg "$1" "$#"
      PREFIX="$2"
      shift 2
      ;;
    --app-dir)
      require_arg "$1" "$#"
      APP_DIR="$2"
      shift 2
      ;;
    --agent)
      require_arg "$1" "$#"
      AGENT="$2"
      shift 2
      ;;
    --scope)
      require_arg "$1" "$#"
      SCOPE="$2"
      shift 2
      ;;
    --mode)
      require_arg "$1" "$#"
      MODE="$2"
      shift 2
      ;;
    --no-hooks)
      NO_HOOKS=1
      shift
      ;;
    --debug)
      DEBUG_BUILD=1
      shift
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --skip-setup)
      SKIP_SETUP=1
      shift
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unknown option '$1'" >&2
      usage >&2
      exit 1
      ;;
  esac
done

case "$AGENT" in
  auto|all|claude-code|claude|cc|codex|cursor|opencode|antigravity|agy) ;;
  *)
    echo "Error: invalid --agent '$AGENT' (expected auto|all|claude-code|codex|cursor|opencode|antigravity)" >&2
    exit 1
    ;;
esac

case "$SCOPE" in
  user|project) ;;
  *)
    echo "Error: invalid --scope '$SCOPE' (expected user|project)" >&2
    exit 1
    ;;
esac

case "$MODE" in
  skill-only|full) ;;
  *)
    echo "Error: invalid mode '$MODE' (expected skill-only|full)" >&2
    exit 1
    ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

if [[ "$OS_NAME" == "Darwin" && -z "$APP_DIR" ]]; then
  if [[ -w "/Applications" ]]; then
    APP_DIR="/Applications"
  else
    APP_DIR="${HOME}/Applications"
  fi
fi

if [[ "$DEBUG_BUILD" -eq 1 ]]; then
  BUILD_PROFILE="debug"
  TAURI_BUILD_CMD="pnpm tauri build --debug --bundles app"
  CARGO_BUILD_CMD="cargo build --manifest-path src-tauri/Cargo.toml --features custom-protocol"
  SRC_APP="$REPO_ROOT/src-tauri/target/debug/bundle/macos/Pineburst.app"
  SRC_BIN="$REPO_ROOT/src-tauri/target/debug/pine"
else
  BUILD_PROFILE="release"
  TAURI_BUILD_CMD="pnpm tauri build --bundles app"
  CARGO_BUILD_CMD="cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol"
  SRC_APP="$REPO_ROOT/src-tauri/target/release/bundle/macos/Pineburst.app"
  SRC_BIN="$REPO_ROOT/src-tauri/target/release/pine"
fi

TARGET_APP="${APP_DIR}/Pineburst.app"
TARGET_BIN="$PREFIX/pine"

SETUP_ARGS=(setup --agent "$AGENT" --scope "$SCOPE" --mode "$MODE")
if [[ "$SCOPE" == "project" ]]; then
  SETUP_ARGS+=(--project-dir "$REPO_ROOT")
fi
if [[ "$NO_HOOKS" -eq 1 ]]; then
  SETUP_ARGS+=(--no-hooks)
fi

DOCTOR_ARGS=(doctor --scope "$SCOPE")
if [[ "$SCOPE" == "project" ]]; then
  DOCTOR_ARGS+=(--project-dir "$REPO_ROOT")
fi

check_tool() {
  local tool="$1"
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Error: required tool '$tool' not found in PATH" >&2
    exit 1
  fi
}

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] Pineburst install plan:"
  echo "  repo root:    $REPO_ROOT"
  echo "  os:           $OS_NAME"
  if [[ "$OS_NAME" == "Darwin" ]]; then
    echo "  app bundle:   $TARGET_APP"
    echo "  cli symlink:  $TARGET_BIN -> $TARGET_APP/Contents/MacOS/pine"
  else
    echo "  binary:       $TARGET_BIN"
  fi
  echo "  profile:      $BUILD_PROFILE"
  echo "  agent:        $AGENT"
  echo "  scope:        $SCOPE"
  echo "  mode:         $MODE"
  if [[ "$NO_HOOKS" -eq 1 || "$MODE" == "skill-only" ]]; then
    echo "  hooks:        disabled"
  else
    echo "  hooks:        enabled"
  fi
  if [[ "$SKIP_BUILD" -eq 1 ]]; then
    if [[ "$OS_NAME" == "Darwin" ]]; then
      echo "  step 1 (build): [skipped via --skip-build] expect $SRC_APP"
    else
      echo "  step 1 (build): [skipped via --skip-build] expect $SRC_BIN"
    fi
  else
    echo "  step 1 (tools): check cargo, rustc, node, pnpm"
    if [[ "$OS_NAME" == "Darwin" ]]; then
      echo "  step 2 (app):   (cd \"$REPO_ROOT\" && (pnpm install --frozen-lockfile || pnpm install) && $TAURI_BUILD_CMD)"
    else
      echo "  step 2 (web):   (cd \"$REPO_ROOT\" && (pnpm install --frozen-lockfile || pnpm install) && pnpm build)"
      echo "  step 3 (rust):  (cd \"$REPO_ROOT\" && $CARGO_BUILD_CMD)"
    fi
  fi
  if [[ "$OS_NAME" == "Darwin" ]]; then
    echo "  step 3 (app):   mkdir -p \"$APP_DIR\" && rm -rf \"$TARGET_APP\" && ditto \"$SRC_APP\" \"$TARGET_APP\""
    echo "  step 4 (cli):   mkdir -p \"$PREFIX\" && ln -sf \"$TARGET_APP/Contents/MacOS/pine\" \"$TARGET_BIN\""
  else
    echo "  step 4 (bin):   mkdir -p \"$PREFIX\" && install -m 755 \"$SRC_BIN\" \"$TARGET_BIN\""
  fi
  if [[ "$SKIP_SETUP" -eq 1 ]]; then
    echo "  step 5 (setup): [skipped via --skip-setup]"
  else
    echo "  step 5 (setup): \"$TARGET_BIN\" ${SETUP_ARGS[*]}"
  fi
  echo "  step 6 (check): \"$TARGET_BIN\" ${DOCTOR_ARGS[*]}"
  if [[ ":$PATH:" != *":$PREFIX:"* ]]; then
    echo "  note (PATH):    $PREFIX is not in PATH; add: export PATH=\"$PREFIX:\$PATH\""
  fi
  exit 0
fi

cd "$REPO_ROOT"

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "==> Checking build prerequisites (cargo, rustc, node, pnpm)..."
  check_tool cargo
  check_tool rustc
  check_tool node
  check_tool pnpm

  echo "==> Installing frontend dependencies..."
  pnpm install --frozen-lockfile || pnpm install

  if [[ "$OS_NAME" == "Darwin" ]]; then
    echo "==> Building Pineburst.app bundle ($BUILD_PROFILE)..."
    $TAURI_BUILD_CMD
  else
    echo "==> Building frontend..."
    pnpm build

    echo "==> Building Pineburst ($BUILD_PROFILE)..."
    $CARGO_BUILD_CMD
  fi
fi

if [[ "$OS_NAME" == "Darwin" ]]; then
  if [[ ! -d "$SRC_APP" ]]; then
    echo "Error: built app bundle not found at $SRC_APP" >&2
    exit 1
  fi

  echo "==> Installing Pineburst.app to $TARGET_APP..."
  mkdir -p "$APP_DIR"
  rm -rf "$TARGET_APP"
  ditto "$SRC_APP" "$TARGET_APP"

  echo "==> Linking pine CLI at $TARGET_BIN..."
  mkdir -p "$PREFIX"
  ln -sf "$TARGET_APP/Contents/MacOS/pine" "$TARGET_BIN"
else
  if [[ ! -f "$SRC_BIN" ]]; then
    echo "Error: built binary not found at $SRC_BIN" >&2
    exit 1
  fi

  echo "==> Installing pine to $TARGET_BIN..."
  mkdir -p "$PREFIX"
  install -m 755 "$SRC_BIN" "$TARGET_BIN"
fi

if [[ "$SKIP_SETUP" -eq 0 ]]; then
  echo "==> Configuring AI coding agent clients..."
  "$TARGET_BIN" "${SETUP_ARGS[@]}"
fi

echo "==> Running pine doctor..."
"$TARGET_BIN" "${DOCTOR_ARGS[@]}"

if [[ ":$PATH:" != *":$PREFIX:"* ]]; then
  echo ""
  echo "Reminder: '$PREFIX' is not currently in your PATH."
  echo "Add it to your shell profile (~/.zshrc or ~/.bashrc):"
  echo "  export PATH=\"$PREFIX:\$PATH\""
fi

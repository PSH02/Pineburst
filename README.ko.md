[English](README.md) | 한국어

# Pineburst (`pine`)

> *"A lightweight local workbench to run Claude Code, Codex, OpenCode, and local LLMs in parallel git worktrees — with automatic verification gates, blast-radius guards, and rate-limit fallback."*
>
> Claude Code, Codex, OpenCode 및 로컬 LLM을 병렬 git 워크트리에서 실행하고, 자동 검증 게이트·변경 반경(Blast Radius) 가드·할당량 폴백까지 단일 로컬 허브(`127.0.0.1:47831`)에서 제공하는 경량 워크벤치입니다.

```
  작업 위임 (@worker-id) ──▶ 격리된 Git 워크트리 (.pineburst-worktrees/<id>)
                                      │
                                      ▼
                            검증 게이트 (verify_cmd + 자동 재시도)
                                      │
                                      ▼
                    Board Highlights (Verified ✓ / Failed ✗ + Blast Radius)
                                      │
                                      ▼
                Diff 확인 · Steer / Teach ──▶ 워크트리 반영 (Squash / Patch / PR)
```

---

## 핵심 기능 (Core)

### 1. 병렬 워크트리 격리 (Parallel Worktree Isolation)
여러 CLI 에이전트(`claude`, `codex`, `opencode`, `cursor`, `aider`)와 로컬/원격 모델을 서로의 파일을 건드리지 않고 동시에 실행합니다. `auto_worktree: true`가 설정된 워커는 격리된 `.pineburst-worktrees/<id>` 브랜치에서 작업하며, 충돌 사전 점검 후 **Squash Merge**, **Apply Patch**, 또는 **Push Branch & Open PR**로 깔끔하게 반영합니다.

### 2. 증거 기반 검증 게이트 (Evidence-Based Verification Gate)
워커 작업 완료 시 지정된 검증 명령(`verify_cmd` 또는 풀 `default_verify_cmd`)을 자동 실행하고 실패 시 자가 수정 재시도(`max_verify_retries`)를 수행합니다. 결과는 **Board**에 `Verified ✓` / `Failed ✗` 증거 카드로 남으며, `max_diff_lines` 초과 시 **Blast Radius Guard** 경고를 표시하고 반복 검증 명령은 **Verification Levers**(`kind: "lever"`)로 영구 고정할 수 있습니다.

### 3. 자동 폴백 워커 풀 (Auto-Fallback Worker Pool)
CLI 에이전트와 OpenAI 호환 HTTP 엔드포인트(`Ollama`, `LM Studio`, `vLLM`)를 유휴 비용 없는 **Standby Workers**(`heavy` / `standard` / `fast` 티어)로 등록할 수 있습니다. HTTP `429` 또는 할당량 소진을 감지하면 `Exhausted` 상태로 전환하고 순환 참조 없이 `fallback_worker_id`로 자동 위임합니다.

### 4. 읽기 전용 Ask & Diff 리뷰 (Read-Only Ask & Diff Review)
**Ask**(`Cmd/Ctrl + K`)를 사용하면 파일 수정이나 워크트리 생성 없이 엄격한 읽기 전용 모드(`--permission-mode plan` / `--sandbox read-only`)로 코드나 선택 영역에 대해 질문할 수 있습니다. 워크트리별 Diff 확인, 선택 코드의 Steer / Fix 지시, **Copy for Agent**(`Cmd/Ctrl + Shift + C`)를 지원합니다.

---

## 설치 방법

### 1. 다운로드 및 설치 (macOS)

Homebrew Cask(탭 설정 후) 또는 [GitHub Releases](https://github.com/PSH02/Pineburst/releases)에서 최신 `.dmg`를 내려받아 설치합니다:

```bash
brew install --cask pineburst
```

> **macOS Gatekeeper 안내 (공증 전 단계):** Apple Developer ID 공증이 적용되기 전에는 첫 실행 시 macOS가 미확인 앱 경고를 표시할 수 있습니다. `Pineburst.app`을 `/Applications`로 옮긴 뒤 아래 명령으로 격리 속성을 해제하세요:
> ```bash
> xattr -cr /Applications/Pineburst.app
> ```

### Windows

[GitHub Releases](https://github.com/PSH02/Pineburst/releases)에서 최신 `.msi` 또는 `-setup.exe`를 내려받아 설치합니다. 아직 코드 서명이 없어 SmartScreen 경고가 뜰 수 있으니 **추가 정보 → 실행**을 선택하세요. 설치 후 **Settings → Install 'pine' CLI**를 누르면 `pine.exe`가 `%USERPROFILE%\.local\bin`으로 복사되고 사용자 PATH에 등록됩니다.

### 2. `pine` CLI 활성화 및 에이전트 연결

데스크톱 앱 번들 안에 CLI가 내장되어 있으므로 Rust나 Node.js 툴체인 없이 바로 `pine` CLI를 사용할 수 있습니다:

1. **Pineburst**를 열고 상단 헤더 또는 설정에서 **`Install 'pine' CLI`**를 클릭합니다. macOS에서는 `~/.local/bin/pine` -> `/Applications/Pineburst.app/Contents/MacOS/pine` 심볼릭 링크를 만들고, Windows에서는 `pine.exe`를 `%USERPROFILE%\.local\bin`에 복사한 뒤 사용자 PATH에 등록합니다.
2. 아무 Git 저장소나 열면 Pineburst가 로컬 CLI 에이전트(`claude`, `codex`, `opencode`, `cursor`, `aider`), 로컬 LLM 서버(`Ollama`, `LM Studio`), 기본 테스트 명령(`Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod`)을 자동 탐지해 원클릭 `.pineburst.json` 구성을 제안합니다.
3. 터미널에서 코딩 에이전트를 연결합니다:

```bash
# 온디맨드 스킬(/run-in-pine) 설치 — 권장 기본값
pine setup --agent auto

# 또는 상시 MCP + Pulse 훅 등록
pine setup --agent auto --mode full

# 바이너리, 허브 상태 및 클라이언트 등록 진단
pine doctor
```

<details>
<summary>3. 소스에서 빌드하기 (Rust, Node.js, pnpm 필요)</summary>

```bash
git clone https://github.com/PSH02/Pineburst.git
cd Pineburst

# macOS / Linux
./scripts/install.sh

# Windows (PowerShell)
.\scripts\install.ps1
```

`./scripts/install.sh`는 프론트엔드 빌드(`pnpm build`), Tauri macOS 번들(`Pineburst.app`) 또는 Linux 바이너리(`pine`) 빌드, `~/.local/bin/pine` 링크, `pine setup`, `pine doctor` 검증을 한 번에 수행합니다. Windows에서는 `.\scripts\install.ps1`이 릴리스 바이너리를 빌드해 `%USERPROFILE%\.local\bin`에 복사하고 사용자 PATH를 갱신한 뒤 같은 setup/doctor 단계를 실행합니다.

주요 옵션:
- `--agent <auto|all|claude-code|codex|cursor|opencode|antigravity>` (기본값: `auto`)
- `--scope <user|project>` (기본값: `user`)
- `--mode <skill-only|full>` (기본값: `skill-only`)
- `--no-hooks` — `full` 모드에서 Pulse 훅 등록 생략
- `--prefix <dir>` — CLI 링크/바이너리 설치 경로 (기본값: `$HOME/.local/bin`)
- `--app-dir <dir>` — macOS `.app` 설치 경로 (기본값: `/Applications`)
- `--dry-run` — 실제 변경 없이 실행 계획만 미리 보기

에이전트 설정에서 Pineburst 항목만 깔끔하게 제거하려면:

```bash
pine uninstall --agent auto
```

</details>

---

## 실행 모드 및 단축키

```bash
# Tauri 데스크톱 워크벤치 + 로컬 허브(127.0.0.1:47831) 실행
pine

# GUI 없이 헤드리스 허브만 실행
pine --headless --workspace . --port 47831

# stdio 전용 클라이언트용 MCP 프록시 실행
pine --mcp-stdio --agent claude-code

# 온디맨드 CLI 호출
pine protocol --goal "인증 변경 사항 리뷰"
pine tools --json
pine call pine_dispatch_worker '{"worker_id":"codex-reviewer","task":"Diff 리뷰"}'
```

| 단축키 | 동작 |
| :--- | :--- |
| `Cmd/Ctrl + K` | **Quick Ask** 열기 (선택 영역 `@path:start-end` 또는 활성 파일 컨텍스트 자동 첨부) |
| `Cmd/Ctrl + Shift + C` | **Copy for Agent** 실행 (코드 선택 영역, Diff 또는 Stream 출력을 `@path:line` 구조화 형식으로 복사) |

---

## 문서

- [고급 및 선택 활성화(Opt-in) 모듈 (`docs/advanced.md`)](docs/advanced.md) — Project Librarian, Research (`docs/research`), Architecture Guard, 자동 빌드 안전장치, 오케스트레이션, Branch 심볼 그래프, 실시간 Pulse 훅.
- [MCP 도구 · 리소스 · 프롬프트 레퍼런스 (`docs/mcp-reference.md`)](docs/mcp-reference.md) — 전체 29종 MCP 도구(Core 18종 vs Opt-in 11종), 비활성 모듈 응답 형식, `pine://` 및 `ui://` 리소스, `pine_orchestrate` 프롬프트.
- [설정 예시 (`.pineburst.example.json`)](.pineburst.example.json) — 워커, 검증 레버, Opt-in 모듈을 포함한 전체 `.pineburst.json` 예시.
- [기여 가이드 (`CONTRIBUTING.md`)](CONTRIBUTING.md)
- [보안 정책 (`SECURITY.md`)](SECURITY.md)
- [라이선스 (`LICENSE`)](LICENSE) — MIT

현재 제품 범위와 UI는 [통합 명세](docs/pineburst-integrated-spec.md)를 따릅니다.

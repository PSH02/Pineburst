# Pineburst 오픈소스화 및 제품 구조 재정렬 명세서

## 1. 배경 및 목적

Pineburst는 다중 AI 코딩 에이전트(Claude Code, Codex, Cursor, OpenCode, Ollama 등)를 로컬에서 조율·관측·검증하는 Tauri v2 기반 워크벤치다. 개인 실전 도구로서 6단계에 걸쳐 강력한 기능을 축적했지만, **오픈소스(OSS) 공개 관점**에서는 다음 4가지 진입 장벽이 존재한다.

1. **포지셔닝 분산과 개념 과부하**: `Pulse` 커서 관측, `Branch` 심볼 그래프, `Poteto Mode`, `Project Librarian`, `Research`, `Gatekeeper`, `Proactive Companion`, MCP 도구 23종이 동등한 비중으로 노출되어 첫 방문자가 15초 안에 핵심 가치를 파악하기 어렵다.
2. **동기식 관전 중심 UX vs. 비동기 리뷰 트렌드**: 최근 AI 코딩 워크플로우는 백그라운드 병렬 실행 후 결과(Diff·테스트 통과 증거·변경 반경)를 비동기적으로 검토·승인하는 방향으로 이동 중이다. 실시간 커서 추적과 타임라인 리플레이가 전면에 서면 인지 부하가 커진다.
3. **기본값 과적재**: 현재 `PineburstConfig::default()`에서 `librarian`, `gatekeeper`, `orchestration`, `proactive`가 모두 기본 활성화(`enabled: true`)되어 있고 `proactive.prompt_language` 기본값이 `"ko"`로 고정되어 있어, 제작자 개인 워크플로우가 모든 사용자에게 강제된다.
4. **설치·온보딩 장벽**: `.github/workflows/release.yml`에 macOS 릴리스 빌드가 이미 구성되어 있음에도 `README.md`가 국문 단일 문서이며 소스 빌드(`./scripts/install.sh` — Rust + Node.js + pnpm 요구)를 최상단 설치 경로로 안내하고 있다.

본 명세서는 Pineburst를 **"멀티 에이전트 병렬 워크트리 검증·리뷰 워크벤치(Core)"**로 선명하게 재정렬하고, 기존 백오피스·관측 기능은 **Opt-in 모듈**로 분리하며, **제로 빌드 설치와 Zero-Config 첫 실행 경험**을 갖추기 위한 구체적인 변경 사항을 정의한다.

---

## 2. Core vs. Opt-in 아키텍처 경계

기존 구현을 삭제하지 않고, **기본 활성(Core)**과 **기본 비활성(Opt-in / Advanced)**으로 명확히 분리한다.

| 영역 | Core (기본 활성 · 전면 배치) | Opt-in / Advanced (기본 비활성 · 선택 활성화) |
| :--- | :--- | :--- |
| **핵심 가치** | 벤더 중립 멀티 에이전트 병렬 워크트리 + Diff + 증거 기반 검증 + 할당량 폴백 | 6단계 백오피스(문서 색인·리서치 만료·리소스 락·프로액티브 제안) |
| **UI 슬롯/뷰** | Hub(에이전트·워커), Code/Diff View, Board(Highlights 기본), Stream, Verification Levers, Ask(읽기 전용) | Branch(심볼 그래프), Pulse 실시간 커서, Trajectory 타임라인 리플레이, Active Leases, Proactive 배너 |
| **자동화·가드** | `verify_cmd` 완료 게이트, `max_verify_retries`, `Blast Radius Warning`(`max_diff_lines`), `429` 자동 폴백 | `Librarian`(`pine_catalog`/`audit`/`tidy`), `Research`(`docs/research`), `Architecture Guard`, `Gatekeeper`, `Proactive Companion` |
| **에이전트 연동** | `skill-only` 온디맨드 + Core MCP 도구(검증·위임·보드·코드 열기) | Opt-in 모듈 활성화 시에만 노출되는 확장 MCP 도구 |

---

## 3. 백엔드(Rust) 기본값 및 MCP 도구 티어링 명세

### 3.1 `PineburstConfig` 기본값 전환 (`src-tauri/src/models.rs`)

신규 프로젝트(`.pineburst.json` 미존재 또는 해당 섹션 생략)에서는 Core 기능만 활성화되도록 `Default` 및 `serde(default)` 함수를 변경한다.

| 설정 필드 | 현재 기본값 | 변경 기본값 | 비고 |
| :--- | :--- | :--- | :--- |
| `worker_pool.enabled` | `true` | **`true`** (유지) | Core 워커 풀 |
| `hooks.enabled` | `false` | **`false`** (유지) | 실시간 Pulse 훅은 Opt-in |
| `librarian.enabled` | `true` | **`false`** | Opt-in 전환 |
| `architecture_guard.enabled` | `true` | **`false`** | 규칙 미설정 시 노이즈 방지, Opt-in 전환 |
| `gatekeeper.enabled` | `true` | **`false`** | 다중 에이전트 공유 리소스 세마포어 필요 시 Opt-in |
| `orchestration.enabled` | `true` | **`false`** | Opt-in 전환 |
| `proactive.enabled` | `true` | **`false`** | Opt-in 전환 |
| `proactive.prompt_language` | `"ko"` | **`"en"`** | 글로벌 오픈소스 기본 로케일 |

- **하위 호환성 원칙**: 기존 프로젝트의 `.pineburst.json`에 명시적으로 `"enabled": true`가 기록되어 있으면 기존과 동일하게 활성화된다.

### 3.2 MCP 도구 동적 노출 (`src-tauri/src/mcp.rs`)

에이전트 컨텍스트 오염과 지시 준수 비용을 줄이기 위해 `tools/list` 응답을 현재 프로젝트 설정에 따라 필터링한다.

1. **Core 도구 (항상 노출 — 12종)**
   - 코드·검증·보드: `pine_open`, `pine_burst`, `pine_clear_burst`, `pine_run_lever`, `pine_board_post`, `pine_board_read`
   - 워커 풀: `pine_list_workers`, `pine_register_worker`, `pine_remove_worker`, `pine_toggle_worker`, `pine_dispatch_worker`, `pine_worker_status`
2. **Opt-in 도구 (해당 모듈 `enabled == true`일 때만 노출 — 11종)**
   - `Branch` / `Librarian` 활성화 시: `pine_graph`, `pine_catalog`, `pine_brief`, `pine_librarian_audit`, `pine_librarian_tidy`, `pine_research_save`, `pine_research_list`
   - `Gatekeeper` 활성화 시: `pine_claim`, `pine_release`, `pine_resources`
   - `Proactive` 활성화 시: `pine_proactive_status`
3. **비활성 모듈 도구 직접 호출 시 동작**
   - 비활성 상태에서 해당 도구가 직접 호출되면 에러를 던지지 않고 `{ "status": "disabled", "module": "<name>", "hint": "Enable <name>.enabled in .pineburst.json or Settings > Advanced Modules." }` 구조화 응답을 반환한다.

---

## 4. 프론트엔드(React / TypeScript) 슬림화 명세

### 4.1 검증·리뷰 인박스 중심 기본 화면 (`src/App.tsx`, `src/components/BoardFeed.tsx`)
- **Board 기본 탭**: `Highlights`(Evidence 카드 `Verified ✓` / `Failed ✗`, Diff 요약, `Blast Radius Warning`, `View Diff`, `Re-run Verify`, `Land Worktree`)를 기본 뷰로 고정하고, 내부 시스템 이벤트(`All`)는 보조 탭으로 유지한다.
- **조건부 UI 렌더링**:
  - `HubSidebar.tsx`: `gatekeeper.enabled === false`일 때 `Active Leases` 섹션을 숨긴다. `hooks.enabled === false`이고 수신된 Pulse 이벤트가 없을 때 `Trajectory` 타임라인 영역을 접어둔다.
  - `CodeViewer.tsx` / `BranchCanvas.tsx`: 중앙 패널 기본 탭은 항상 `Code / Diff View`로 유지하며, `Branch` 심볼 그래프 탭은 설정의 `Advanced Modules`에서 활성화하거나 `pine_graph` 호출 시에만 노출한다(또는 보조 아이콘 버튼으로 축소).
  - `Proactive` 제안 배너 및 툴바 상태 표시: `proactive.enabled === false`일 때 렌더링하지 않는다.

### 4.2 Settings > Advanced Modules 토글 패널 (`src/components/PresetModal.tsx` 또는 신규 `SettingsModal`)
- 설정 모달에 **`Advanced Modules (Opt-in)`** 탭을 추가하여 `.pineburst.json`을 직접 편집하지 않고도 아래 모듈을 원클릭으로 켜고 끌 수 있게 한다.
  - `Project Librarian & Research` (`librarian.enabled`)
  - `Architecture Guard` (`architecture_guard.enabled`)
  - `Resource Gatekeeper (Leases & Semaphores)` (`gatekeeper.enabled`)
  - `Proactive Companion` (`proactive.enabled`)
  - `Orchestration Skill Layer` (`orchestration.enabled`)
  - `Realtime Pulse Hooks & Branch Graph` (`hooks.enabled`)
- 토글 변경 시 기존 `update_workspace_config` API를 호출해 `.pineburst.json`에 저장하고 핫 리로드한다.

### 4.3 용어 보편화 (`src/i18n/locales/{en,ko,ja,zh}.json`)
- 내부 코드명이나 제작자 고유 표현(`Poteto Mode` 등)은 UI 라벨 및 기본 문서에서 보편적 엔지니어링 용어(`Verification Gate`, `Verification Levers`, `Blast Radius Guard`, `Auto-Fallback`)로 통일한다.

---

## 5. Zero-Config 첫 실행 경험 (First-Run Experience)

`.pineburst.json`이 없는 일반 Git 저장소에서 앱을 처음 열었을 때, 설정 파일을 한 줄도 작성하지 않고 1분 안에 첫 검증을 완료할 수 있어야 한다.

### 5.1 로컬 에이전트 자동 탐지 (`src-tauri/src/setup.rs`, `src-tauri/src/hub.rs`)
- 신규 API `GET /api/onboarding/detect` (및 Tauri 커맨드 `detect_environment`) 추가:
  - `PATH`에서 실행 가능한 CLI 에이전트 탐색: `claude`, `codex`, `opencode`, `cursor`, `aider`
  - 로컬 OpenAI 호환 서버 헬스체크(타임아웃 300ms): Ollama (`127.0.0.1:11434`), LM Studio (`127.0.0.1:1234`)
  - 워크스페이스 루트 파일 기반 기본 검증 명령(`suggested_verify_cmd`) 자동 추론:
    - `Cargo.toml` → `cargo test`
    - `package.json` (`scripts.test` 존재 시) → `pnpm test` / `npm test` (락파일 기준)
    - `pyproject.toml` / `pytest.ini` → `pytest`
    - `go.mod` → `go test ./...`
- 프론트엔드 빈 상태(등록된 워커 0개 && 레버 0개)에서 탐지된 항목을 체크박스 카드로 보여주고 **`Enable Selected (1-Click)`** 버튼 클릭 시 `.pineburst.json`을 자동 생성한다.

### 5.2 프로젝트 자동 등록 및 안전한 기본 워크스페이스
- 기존 `Zero-Config Project Auto-Registration`을 유지하되, 최초 실행 시 스탠바이 폴더(`~/.pineburst/standby`)에 머물러 있을 경우 명확한 **`Open Git Repository`** 버튼과 드래그 앤 드롭 영역을 중앙에 표시한다.

---

## 6. 제로 빌드 배포 및 설치 파이프라인

오픈소스 사용자가 Rust/Node 툴체인 없이 즉시 설치하고 CLI(`pine`)까지 사용할 수 있도록 배포 경로를 정비한다.

### 6.1 프리빌드 배포 우선화 (`.github/workflows/release.yml`)
- **현재 상태**: `v*` 태그 푸시 시 `macos-latest`에서 `aarch64-apple-darwin`, `x86_64-apple-darwin` Tauri 번들 빌드 완료.
- **추가 작업**:
  1. **Homebrew Cask 자동 업데이트** (`homebrew-tap` 저장소 연동): `release.yml` 완료 후 `brew install --cask pineburst`로 macOS 사용자가 원커맨드 설치·업데이트할 수 있게 구성한다.
  2. **크로스 플랫폼 매트릭스 확장 (Phase 2)**: `ubuntu-22.04`(`.AppImage`, `.deb`) 및 `windows-latest`(`.msi`, `.exe`) 타깃을 릴리스 워크플로우에 추가한다.
  3. **macOS 서명/공증 가이드**: Apple Developer ID 공증 전 단계에서는 Gatekeeper 우회 안내(`xattr -cr /Applications/Pineburst.app`)를 릴리스 노트에 명확히 기재한다.

### 6.2 앱 내장 CLI PATH 설치 (`Install 'pine' CLI`)
- Tauri 앱 번들(`.app/Contents/MacOS/pine`)이 이미 GUI·헤드리스 허브·`--mcp-stdio`·`setup`·`doctor`를 모두 포함한 단일 바이너리이므로, 소스 빌드 없이 CLI를 활성화하는 기능을 추가한다.
- **백엔드 (`src-tauri/src/setup.rs`)**: `install_cli_symlink()` 커맨드 구현 — 현재 실행 파일(`std::env::current_exe()`)을 `~/.local/bin/pine`(또는 `/usr/local/bin/pine`)에 심볼릭 링크하고, `PATH` 미포함 시 셸 설정 안내 문구를 반환한다.
- **프론트엔드**: 상단 헤더/설정 모달에 **`Install 'pine' CLI`** 버튼과 설치 상태 배지를 제공한다.

---

## 7. 오픈소스 문서 개편 및 저장소 위생 정리

### 7.1 문서 재구성
1. **`README.md` (영문 기본)**
   - **원라이너**: *"A lightweight local workbench to run Claude Code, Codex, OpenCode, and local LLMs in parallel git worktrees — with automatic verification gates, blast-radius guards, and rate-limit fallback."*
   - **상단 미디어**: 15초 내 핵심 흐름(워커 병렬 실행 → `Verified ✓` Evidence 카드 → Diff 확인 & Worktree 랜딩)을 보여주는 GIF 또는 스크린샷 1장.
   - **설치 섹션 순서**: (1) Homebrew Cask / GitHub Releases 다운로드 → (2) 앱 내 `Install 'pine' CLI` & `pine setup` → (3) 소스 빌드(`./scripts/install.sh`, 맨 하단 또는 접기 처리).
   - **기능 소개**: Core 4가지(Parallel Worktree Isolation, Evidence-Based Verification Gate, Auto-Fallback Worker Pool, Read-Only Ask & Diff Review)만 간결하게 설명.
2. **`README.ko.md` (국문 번역본)**: 기존 국문 README를 새 영문 README 구조에 맞춰 재작성하고 상단에 언어 전환 링크(`English | 한국어`) 배치.
3. **`docs/advanced.md` (신규)**: `Librarian`, `Research(docs/research)`, `Architecture Guard`, `Gatekeeper`, `Proactive Companion`, `Branch` 심볼 그래프, `Pulse` 훅 상세 가이드 이동.
4. **`docs/mcp-reference.md` (신규)**: 23종 MCP 도구·리소스·프롬프트 레퍼런스 테이블 이동.

### 7.2 오픈소스 표준 파일 및 저장소 위생 체크리스트
- **`LICENSE`**: 오픈소스 라이선스 추가 (권장: MIT 또는 Apache-2.0).
- **`CONTRIBUTING.md`**: 로컬 개발 환경(`pnpm install && pnpm tauri dev`), 테스트 커맨드, PR 체크리스트 안내.
- **`SECURITY.md`**: 로컬 허브(`127.0.0.1`) 바인딩 정책, `api_key_env` 평문 미저장 원칙, 파괴적 명령 확인 정책, 취약점 제보 경로 명시.
- **`.github/ISSUE_TEMPLATE/`**: 버그 리포트 / 기능 제안 템플릿 추가.
- **루트 `.pineburst.json` 정리**: 현재 저장소 루트의 `.pineburst.json`에 남아 있는 로컬 임시 경로(`/var/folders/.../runner`)를 제거하고, 깔끔한 공개용 예시 설정 또는 `.pineburst.example.json`으로 분리(`.pineburst.json`은 프로젝트 실제 검증 레버만 최소 유지).

---

## 8. 단계별 구현 로드맵 및 검증 계획

### Phase 1: Core/Opt-in 분리 및 기본값 전환
- [ ] `src-tauri/src/models.rs`: 백오피스 5종 기본값 `false` 전환 및 `proactive.prompt_language` 기본값 `"en"` 변경.
- [ ] `src-tauri/src/mcp.rs`: 설정 기반 Core/Opt-in MCP 도구 동적 노출 구현.
- [ ] `src/App.tsx`, `HubSidebar.tsx`, `BoardFeed.tsx`, `PresetModal.tsx`: 비활성 모듈 UI 숨김 및 `Advanced Modules` 토글 추가.
- [ ] 기존 단위 테스트 업데이트 (`src-tauri/src/config.rs`의 `phase6_config_defaults_and_project_registry_roundtrip` 등).

### Phase 2: Zero-Config 온보딩 & CLI PATH 설치
- [ ] `src-tauri/src/setup.rs`, `hub.rs`: `detect_environment` 및 `install_cli_symlink` 구현.
- [ ] 프론트엔드 첫 실행 온보딩 카드(로컬 CLI/Ollama 탐지 + 기본 검증 명령 제안 + 1클릭 생성) 구현.

### Phase 3: 문서 개편 · 배포 · 저장소 위생 정리
- [ ] 영문 `README.md` 작성, `README.ko.md`·`docs/advanced.md`·`docs/mcp-reference.md` 분리.
- [ ] `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, 이슈 템플릿 추가 및 루트 `.pineburst.json` 임시 경로 제거.
- [ ] `homebrew-tap` Cask 배포 연동 및 첫 공개 프리릴리스(`v0.x.0`) 검증.

### 최종 검증 커맨드
각 Phase 완료 후 아래 검증을 모두 통과해야 한다.

```bash
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration
pnpm tsc --noEmit
pnpm build
```

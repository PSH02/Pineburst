# Pineburst (`pine`)

> 무거운 IDE 없이 여러 AI 코딩 에이전트의 탐색·수정·검증·협업을 실시간으로 관측하고 제어하는 **Tauri v2 기반 경량 멀티 에이전트 워크벤치**

Pineburst는 Claude Code, Codex, Cursor, OpenCode, Antigravity 같은 AI 코딩 에이전트들이 코드를 읽고 수정하는 흐름을 실시간으로 시각화하고, 온디맨드 워커 위임·증거 기반 검증·리소스 조율·읽기 전용 Q&A까지 단일 바이너리(`pine`) 로컬 허브(`127.0.0.1:47831`)에서 통합 제공하는 워크벤치입니다.

---

## 핵심 특징

### 1. 4개 고정 슬롯 레이아웃
자유 배치 캔버스의 혼잡함 대신 목적별 4개 고정 슬롯으로 구성됩니다.
- **Hub (좌측)**: `Active Agents`(연결된 에이전트·상태·`git worktree` 브랜치 배지·Follow/Pin)와 `Standby Workers`(온디맨드 워커 풀·티어·마스터/개별 토글·`Reset`), `Active Leases`(리소스 점유 현황 및 해제), 최근 활동 궤적(**Trajectory**)·열어본 파일 히스토리를 한눈에 관리합니다.
- **Code View & Branch (중앙)**: CodeMirror 6 기반 읽기 전용 코드 뷰어(Pulse 커서, 인라인 노트, 워크트리/에이전트별 독립 Diff, 선택 영역 미니 툴바)와 LSP·Tree-sitter 기반 **Branch** 심볼 참조·호출 그래프(하단 Timeline Scrubber 리플레이 및 `Docs & Research` 노드 연동)를 탭 전환으로 제공합니다.
- **Burst (우측)**: 상단 영구 고정 **`Verification Levers`** (`kind: "lever"`, `.pineburst.json` 저장)와 에이전트·전역 **`Actions`** 선언적 UI 위젯, MCP Apps(`ui://`) 샌드박스 HTML 뷰를 렌더링합니다.
- **Stream (하단)**: 실행 중인 빌드·테스트 명령, Verification Lever, 온디맨드 워커 및 완료 게이트(`Verifying`) 로그를 실행 단위 탭으로 실시간 스트리밍하며, 파괴적 명령 실행 전에는 확인 모달을 띄웁니다.

### 2. 협업 · Q&A · 온디맨드 워커 풀
- **Board**: 에이전트·사용자·워커가 협업 상태와 결과를 주고받는 append-only 공유 피드입니다. `@워커ID` 멘션으로 워커를 즉시 호출할 수 있으며, `Verified ✓` / `Failed ✗` Evidence 카드·`Blast Radius Warning`·`View Diff`·`Re-run Verify`·원클릭 복구(`Reset` / `Retry with...`)를 제공합니다.
- **Ask (엄격한 읽기 전용 Q&A)**: `auto_worktree`와 `verify_cmd`를 절대 실행하지 않고(`claude` → `--permission-mode plan`, `codex` → `--sandbox read-only`) 코드나 선택한 라인에 대한 질문에 스트리밍으로 답변합니다. Q&A 히스토리는 `<workspace_root>/.pineburst/qa-history.json`에 저장되어 검색·고정(`Pin`)·에이전트용 복사를 지원합니다.
- **Standby Worker Pool**: CLI 에이전트(`claude`, `codex`, `opencode` 등) 및 OpenAI 호환 HTTP API(`Ollama`, `LM Studio`, `vLLM` 등)를 유휴 비용 없이 대기 상태로 등록하고, `pine_dispatch_worker` 또는 Board `@워커ID` 멘션 시에만 기동합니다. HTTP `429`/할당량 초과 감지 시 `Exhausted` 전환 및 `fallback_worker_id` 자동 위임(순환 참조 차단)을 지원합니다.

### 3. Poteto Mode 5대 엔지니어링 철학
1. **`Prove It Works` (증거 기반 완료 게이트)**: 워커 작업 완료 시 `verify_cmd`를 자동 실행하고 종료 코드·로그를 `Verified ✓` / `Failed ✗` 증거로 남깁니다.
2. **`Build the Lever` (재사용 가능한 검증 레버)**: 반복 검증 명령을 `kind: "lever"` Burst 위젯으로 `.pineburst.json`에 영구 고정하고 `pine_run_lever`로 재실행합니다.
3. **`Tiered Delegation` (티어별 위임)**: 워커를 `heavy` / `standard` / `fast` 티어로 구분해 작업 난이도와 비용에 맞게 위임합니다.
4. **`Minimal Blast Radius` (최소 변경 반경)**: `git diff --shortstat` 기반 변경 라인 수가 `max_diff_lines`를 초과하면 `Blast Radius Warning` 배너를 표시합니다.
5. **`Encode Lessons in Structure` (구조화된 규율 내재화)**: `acceptance_criteria`, `max_verify_retries`(자가 수정 재시도), `default_verify_cmd`를 스키마와 UI 흐름에 내재화합니다.

### 4. 6단계 백오피스 (Librarian · Gatekeeper · Orchestration · Proactive)
- **Project Librarian**: 워크스페이스 문서·심볼·링크 카탈로그 색인(`pine_catalog`), 깨진 링크·부채 핫스팟 감사 및 2단계 정리 계획(`pine_librarian_audit`, `pine_librarian_tidy`).
- **Research (`docs/research`)**: 의사결정 리서치 문서 저장·조회 및 만료일/`Cargo.toml`·`package.json` 의존성 변경 시 **`[STALE]`** 자동 판정(`pine_research_save`, `pine_research_list`).
- **Context Briefing**: 토큰 예산 내에서 핵심 포인터(3–7개), 제외 후보(`excluded_candidates`), 관련 문서·리서치, 아키텍처 가드 경고를 압축 제공하는 `pine_brief`.
- **Architecture Guard**: 정본(`canonical`) 참조 유도, 모방 금지(`do_not_mimic`) 경고, 동결 경로(`frozen_paths`), 금지 임포트(`forbidden_imports`) 및 Diff-only 래칫 검사(`lever:arch-guard`).
- **Resource Gatekeeper**: `file:` / `dir:` / `port:` / `build:` / `gpu:` / `budget:` / `action:` 리소스에 대한 `Read` / `Write` / `Exclusive` 리스 조율(`pine_claim`, `pine_release`, `pine_resources`), 2단계 `Reconsider` 자가 점검, Soft Lock 경고 및 보호 경로 승인 게이트(`Approve` / `Approve Once` / `Deny`).
- **Orchestration Skill Layer**: 라이브 워커·레버·정책·플레이북을 동적 합성하는 `pine://orchestration`, `pine://orchestration/playbooks`, `pine_orchestrate` 프롬프트.
- **Proactive Companion**: 반복 실패(`thrashing`), 마일스톤 후 리뷰(`post_milestone`), 위생 경고(`hygiene_alert`), 복귀 브리핑(`welcome_back`)을 Focus Guard·쿨다운·시간당 제한·`Snooze`·트리거 뮤트로 방해 없이 제안합니다.

### 5. UX · 멀티 프로젝트 · i18n
- **Zero-Config Project Auto-Registration**: 에이전트가 MCP 또는 `/pulse`로 연결되면 CWD/Worktree를 자동 감지해 `~/.pineburst/projects.json`에 등록·병합하며, 헤더 **Project Switcher**로 프로젝트 전환·고정·숨김을 제어합니다.
- **Agent-Friendly Copy**: UI 언어와 무관하게 `@path:line`, `branch:`, `Command:`, `Exit Code:` 등 에이전트 파싱 최적화 영문 포맷으로 복사하고 하단 `Copied for Agent` 토스트를 표시합니다.
- **4개 언어 i18n**: `English (en)`, `한국어 (ko)`, `中文 (zh)`, `日本語 (ja)` 자동 감지 및 실시간 전환을 지원합니다.
- **Warm Charcoal / Warm Cream 테마 & 표정 있는 과일 아바타**: 다크/라이트 테마와 함께 8종 과일 아바타(`orange`, `peach`, `lemon`, `cherry`, `apple`, `grape`, `strawberry`, `blueberry`)가 `standby`·`running`·`verifying`·`verified`·`exhausted` 상태에 따라 표정과 애니메이션을 바꿉니다.

---

## 에이전트에게 자연어로 설치 시키기 (Quick Start)

가장 빠른 설치 방법은 사용 중인 AI 코딩 에이전트(Claude Code, Codex, Cursor, OpenCode, Antigravity)에게 아래 프롬프트를 그대로 붙여넣는 것입니다. 에이전트가 [`skills/install-pineburst/SKILL.md`](skills/install-pineburst/SKILL.md) 또는 `./scripts/install.sh` + `pine setup` + `pine doctor`를 자동으로 실행합니다.

### 한국어 프롬프트
```text
이 저장소에서 Pineburst를 설치해 줘(저장소가 없다면 먼저 Pineburst를 클론해 줘). skills/install-pineburst/SKILL.md를 읽거나 ./scripts/install.sh --agent auto를 실행해 내 코딩 에이전트에 run-in-pine 스킬을 설치하고, pine doctor로 정상 동작을 검증해 줘.
```

### English Prompt
```text
Install Pineburst in this repository (or clone Pineburst first if needed): read skills/install-pineburst/SKILL.md or run ./scripts/install.sh --agent auto, install the run-in-pine skill for my coding agent, and verify everything passes with pine doctor.
```

> 앱 내 상단 **Presets & Hooks** 모달의 `Hooks & MCP` 탭에서도 이 자연어 프롬프트와 CLI 명령을 원클릭으로 복사할 수 있습니다.

---

## 원커맨드 & CLI 설치 · 진단 · 제거 · 실행

### 사전 요구사항
- Rust 툴체인 (`rustc`, `cargo`)
- Node.js & `pnpm`

### 1. 원커맨드 설치 스크립트 (`./scripts/install.sh`)
프론트엔드 빌드(`pnpm build`), Rust 릴리스 바이너리(`pine`) 빌드·설치(`~/.local/bin/pine`), `run-in-pine` 스킬 설치와 `pine doctor` 진단을 수행합니다.

```bash
./scripts/install.sh
```

주요 옵션:
- `--agent <auto|all|claude-code|codex|cursor|opencode|antigravity>`: 설정 대상 에이전트 지정 (기본값: `auto`)
- `--scope <user|project>`: 전역 사용자 설정(`user`, 기본값) 또는 현재 프로젝트 로컬 설정(`project`) 선택
- `--mode skill-only|full`: 온디맨드 스킬(기본값) 또는 상시 MCP와 Pulse 훅
- `--no-hooks`: Full 모드에서 Pulse 훅 등록 생략
- `--prefix <dir>`: 바이너리 설치 경로 지정 (기본값: `$HOME/.local/bin`)
- `--debug`: 릴리스 대신 디버그 바이너리 빌드
- `--skip-build`: 빌드 생략 후 기존 바이너리로 설치/설정 진행
- `--skip-setup`: 바이너리만 빌드·설치하고 `pine setup`은 건너뛰기
- `--dry-run`: 실제 변경 없이 실행 계획만 미리 보기

### 2. CLI 설정 · 진단 · 제거 (`pine setup` / `pine doctor` / `pine uninstall`)
바이너리가 설치된 뒤 언제든 클라이언트별 설정을 안전하게 병합·진단·제거할 수 있습니다(기존 다른 MCP 서버나 훅·TOML 섹션은 보존됩니다).

```bash
# 기본 온디맨드 스킬 설치
pine setup --agent auto

# 상시 MCP + Pulse 훅 + 스킬 설치
pine setup --agent auto --mode full

# 변경 예정 파일 미리 보기 (JSON)
pine setup --agent claude-code --scope project --dry-run --json

# 설치 상태, 바이너리 경로, 허브 헬스, 클라이언트 등록 현황 진단
pine doctor

# Pineburst 스킬, MCP 및 Pulse 훅 제거
pine uninstall --agent auto
```

기존 Full 설치를 온디맨드로 전환하려면 같은 범위에서 먼저 `pine uninstall --agent auto`를 실행하고 `pine setup --agent auto`로 스킬을 다시 설치합니다. `pine doctor`의 Hub standby 표시는 정상입니다.

Full 모드의 클라이언트별 등록 경로:
| 에이전트 | User Scope 설정 경로 | Project Scope 설정 경로 | 등록 방식 |
| :--- | :--- | :--- | :--- |
| `claude-code` | `~/.claude.json`, `~/.claude/settings.json` | `.mcp.json`, `.claude/settings.local.json` | `mcpServers.pineburst` + `PreToolUse`/`PostToolUse` `/pulse` 훅 |
| `codex` | `~/.codex/config.toml` | `.codex/config.toml` | `[mcp_servers.pineburst]` |
| `cursor` | `~/.cursor/mcp.json` | `.cursor/mcp.json` | `mcpServers.pineburst` |
| `opencode` | `~/.config/opencode/opencode.json` | `opencode.json` | `mcp.pineburst` (`type: "local"`) |
| `antigravity` | `~/.gemini/antigravity/mcp_config.json` | `.gemini/antigravity/mcp_config.json` | `mcpServers.pineburst` |

### 3. 온디맨드 실행

에이전트에게 `/run-in-pine` 또는 “pine에서 실행해 줘”라고 요청합니다. CLI도 같은 Hub를 필요할 때 시작합니다. 창 없이 실행하려면 각 명령에 `--headless`를 붙입니다.

```bash
pine protocol --goal "변경 영향 확인" --task-type feature
pine tools --json
pine call pine_brief '{"task":"변경 영향 확인"}'
pine call pine_review_pull '{"status":"open"}'
```

긴 JSON 인자는 `pine call <tool> --stdin`으로 전달합니다. Board의 Highlights에는 의사결정과 작업 결과가, All에는 내부 이벤트까지 표시됩니다. 작업 카드에서 코드와 로그를 함께 열 수 있습니다.

### 4. 실행 및 개발 모드
```bash
# 데스크톱 워크벤치(Tauri GUI + 로컬 허브) 실행
pine

# GUI 없이 로컬 허브 데몬만 헤드리스 실행 (기본 포트 47831)
pine --headless --workspace . --port 47831

# stdio 전용 MCP 에이전트용 프록시 실행 (허브 미기동 시 자동 기동)
pine --mcp-stdio --agent claude-code

# 개발 모드로 실행
pnpm install && pnpm tauri dev
```

---

## MCP 도구 · 리소스 · 프롬프트 레퍼런스

기본 Streamable HTTP 엔드포인트는 `http://127.0.0.1:47831/mcp`이며, `stdio` 클라이언트는 `pine --mcp-stdio --agent <name>`으로 연결합니다.

### MCP 도구 (23종)

#### 코드 · 그래프 · 동적 UI · 보드
| 도구명 | 주요 인자 | 설명 |
| :--- | :--- | :--- |
| `pine_open` | `path, start_line, end_line?, title?, note?, focus?` | 코드 뷰어에 파일/라인 범위 하이라이트 및 인라인 노트 표시 |
| `pine_branch` | `path, symbol_name, depth?, include_docs?` | 심볼 참조·호출 그래프 생성 (`include_docs` 시 문서/리서치 노드 포함) |
| `pine_burst` | `widget_id, scope, title, components?, ui_uri?, ui_html?, kind?` | Burst 패널에 액션 위젯 또는 영구 고정 레버(`kind: "lever"`) 생성·갱신 |
| `pine_clear_burst` | `widget_id` | 지정한 Burst 위젯 제거 |
| `pine_run_lever` | `widget_id, button_id, inputs?, confirmed?` | 등록된 Verification Lever 버튼을 직접 실행하고 Stream 로그·증거 반환 |
| `pine_board_post` | `content, to_agent?, related_path?` | 공유 Board에 메시지 작성 (`@워커ID` 멘션 시 온디맨드 워커 자동 디스패치) |
| `pine_board_read` | `since_id?, mention_only?` | `since_id` 이후 Board 메시지 또는 호출 에이전트 멘션 메시지 조회 |

#### Standby Worker Pool
| 도구명 | 주요 인자 | 설명 |
| :--- | :--- | :--- |
| `pine_list_workers` | `include_disabled?` | 마스터 스위치, `default_verify_cmd`, 등록된 대기 워커 목록 조회 |
| `pine_register_worker` | `id, display_name, role, runner, fruit_icon?, auto_worktree?, fallback_worker_id?, enabled?, tier?, verify_cmd?, max_verify_retries?, max_diff_lines?` | CLI 또는 OpenAI 호환 대기 워커 등록/갱신 후 `.pineburst.json` 저장 |
| `pine_remove_worker` | `id` | 워커 풀 및 `.pineburst.json`에서 워커 제거 |
| `pine_toggle_worker` | `enabled, id?` | 개별 워커(`id` 지정) 또는 워커 풀 마스터 스위치(`id` 생략) 토글 |
| `pine_dispatch_worker` | `worker_id, task, related_path?, wait_for_result?, verify_cmd?, acceptance_criteria?` | 워커 비동기/동기 실행, 완료 검증 게이트 및 폴백 위임 처리 |
| `pine_worker_status` | `job_id` | 워커 작업 상태(`running`/`verifying`/`verified`/`done`/`failed`), 검증 결과, Diff 통계 조회 |

#### Librarian · Research · Gatekeeper · Proactive
| 도구명 | 주요 인자 | 설명 |
| :--- | :--- | :--- |
| `pine_catalog` | `query?, scope?, include_docs?, include_research?` | 워크스페이스 파일·헤더·링크·심볼·아키텍처 태그 카탈로그 조회 |
| `pine_brief` | `task, focus_paths?, max_tokens?, summarize?` | 작업 맥락에 압축된 포인터·제외 후보·문서·리서치·아키텍처 가드 브리핑 생성 |
| `pine_librarian_audit` | `target, scope?` | 문서 링크·리서치 만료·폴더 정리·부채 핫스팟 감사 및 `TidyPlan` 생성 |
| `pine_librarian_tidy` | `plan_id, dry_run?` | 감사로 생성된 `TidyPlan` 미리 보기(`dry_run`) 또는 승인 후 워크트리 정리 실행 |
| `pine_research_save` | `topic, findings, decision?, rejected_options?, related_paths?, related_deps?, tags?, sources?, expires_after_days?` | `docs/research/YYYY-MM-DD-<slug>.md` 표준 리서치 문서 저장 |
| `pine_research_list` | `query?, status?, include_stale?` | 리서치 문서 목록·검색 및 만료(`[STALE]`) 여부 조회 |
| `pine_claim` | `resource, mode, ttl_sec?, reason?, justification?` | `read`/`write`/`exclusive` 리소스 리스 획득 (`frozen`/`do_not_mimic` 2단계 `Reconsider` 및 승인 게이트 지원) |
| `pine_release` | `lease_id?, resource?` | 보유 중인 리소스 리스 해제 |
| `pine_resources` | `prefix?, include_pending?` | 활성 리소스 리스 및 승인 대기 목록 조회 |
| `pine_proactive_status` | *(인자 없음)* | Proactive Companion 활성 여부, Snooze, 뮤트 트리거, 시간당 제한 상태 조회 |

### MCP 리소스 · 프롬프트 · Pulse 훅
- **Resources**:
  - `pine://catalog` (`application/json`): 프로젝트 카탈로그 스냅샷
  - `pine://orchestration` (`text/markdown`): 현재 워커·레버·정책이 반영된 5단계 오케스트레이션 프로토콜
  - `pine://orchestration/playbooks` (`text/markdown`): 설정된 작업 유형별 플레이북
  - `ui://*` (`text/html;profile=mcp-app`): Burst 위젯/프리셋의 MCP Apps HTML UI
- **Prompt**:
  - `pine_orchestrate(task_type?, goal?)`: 5단계 멀티 에이전트 오케스트레이션 지침 및 활성 플레이북 생성
- **HTTP Hook**:
  - `POST /pulse` (또는 `/api/pulse`): `{ agent_id, action: "read" | "edit", path, start_line, end_line?, cwd?, agent_name? }` 전송 시 실시간 Pulse 커서, Trajectory, 워크트리 Diff 및 Soft Lock 경고를 갱신합니다.

---

## `.pineburst.json` 설정 예시

프로젝트 루트의 `.pineburst.json` 파일 변경 시 `notify` 감시기가 자동으로 핫 리로드합니다. (`api_key_env`에는 평문 키가 아닌 환경변수 이름만 기록합니다.)

```json
{
  "presets": [
    {
      "id": "lever:rust-check",
      "name": "Rust Check",
      "scope": "global",
      "title": "Rust Verification Lever",
      "kind": "lever",
      "components": [
        {
          "type": "button",
          "id": "run-tests",
          "label": "Run Cargo Test",
          "command": "cargo test --manifest-path src-tauri/Cargo.toml --lib"
        }
      ]
    }
  ],
  "worker_pool": {
    "enabled": true,
    "default_verify_cmd": "cargo test --manifest-path src-tauri/Cargo.toml --lib",
    "workers": [
      {
        "id": "codex-reviewer",
        "display_name": "Codex Reviewer",
        "role": "보안 및 엣지케이스 리뷰어",
        "tier": "heavy",
        "fruit_icon": "blueberry",
        "enabled": true,
        "auto_worktree": true,
        "fallback_worker_id": "local-qwen",
        "verify_cmd": "cargo check --manifest-path src-tauri/Cargo.toml --all-targets",
        "max_verify_retries": 2,
        "max_diff_lines": 300,
        "runner": {
          "type": "cli",
          "command": "codex",
          "args": ["exec", "--cwd", "{{cwd}}", "{{prompt}}"]
        }
      },
      {
        "id": "local-qwen",
        "display_name": "Local Qwen 2.5",
        "role": "로컬 고속 Q&A 및 폴백 워커",
        "tier": "fast",
        "fruit_icon": "lemon",
        "enabled": true,
        "auto_worktree": false,
        "runner": {
          "type": "openai_compatible",
          "base_url": "http://127.0.0.1:11434/v1",
          "model": "qwen2.5-coder:14b",
          "api_key_env": "OLLAMA_API_KEY"
        }
      }
    ]
  },
  "librarian": {
    "enabled": true,
    "doc_roots": ["docs", "README.md", "ARCHITECTURE.md"],
    "default_brief_max_tokens": 2400,
    "auto_inject_worker_brief": true
  },
  "research": {
    "root": "docs/research",
    "default_expires_after_days": 90,
    "check_related_deps_staleness": true
  },
  "architecture_guard": {
    "enabled": true,
    "ratchet_diff_only": true,
    "reconsider_max_diff_lines": 40,
    "max_file_lines_on_growth": 500
  },
  "gatekeeper": {
    "enabled": true,
    "default_lease_ttl_sec": 300,
    "soft_lock_warning": true,
    "protected_paths": [".pineburst.json", "src-tauri/Cargo.toml", "package.json"]
  },
  "orchestration": {
    "enabled": true,
    "auto_inject_hint_in_brief": true,
    "default_escalation_policy": "retry_then_escalate"
  },
  "proactive": {
    "enabled": true,
    "prompt_language": "ko",
    "focus_guard_sec": 45,
    "max_per_hour": 3,
    "topic_cooldown_min": 20
  }
}
```

---

## 주요 단축키

| 단축키 | 동작 |
| :--- | :--- |
| `Cmd/Ctrl + K` | **Quick Ask** 열기 (코드 선택 영역이 있으면 `@path:start-end` 컨텍스트 자동 첨부, 없으면 현재 활성 파일 첨부) |
| `Cmd/Ctrl + Shift + C` | **Agent-Friendly Copy** 실행 (활성 코드 선택 영역, 파일 발췌, 또는 Stream 로그를 `@path:line` / 구조화 헤더 형식으로 복사) |
| `Cmd/Ctrl + C` (모드 토글) | 헤더의 **`Copy for Agent`** 토글 버튼이 켜져 있을 때 Code View / Stream 선택 복사를 자동으로 에이전트용 포맷으로 가로채기 (토글로 켜기/끄기 전환) |

---

## 관련 문서

- [Pineburst 전체 기능 명세서 (`pineburst-spec.md`)](pineburst-spec.md)
- [에이전트 설치 스킬 (`skills/install-pineburst/SKILL.md`)](skills/install-pineburst/SKILL.md)
- [코딩 에이전트 가이드 (`AGENTS.md`)](AGENTS.md)
- [Claude Code 가이드 (`CLAUDE.md`)](CLAUDE.md)

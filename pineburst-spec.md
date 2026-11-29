# Pineburst 기능 명세서

## 1. 개요 및 아키텍처

**Pineburst**(CLI: `pine`)는 무거운 IDE 없이 여러 AI 코딩 에이전트(클로드 코드, 코덱스 등)의 탐색·수정 현황을 실시간으로 관측하고, 필요한 코드·심볼 그래프·실행 UI만 즉석에서 띄워 쓰는 Tauri v2 기반 경량 워크벤치입니다.

- **단일 바이너리 허브**: Tauri 앱의 Rust 백엔드가 로컬 허브 데몬(`127.0.0.1`)을 내장해 MCP 서버, `/pulse` 훅 수신, 명령 실행, 파일 감시를 중앙에서 처리합니다.
- **이중 MCP 연결**: Streamable HTTP(`/mcp`)를 기본 지원하며, `stdio`만 지원하는 에이전트는 `pine --mcp-stdio --agent <name>` 프록시 모드로 연결합니다. 허브가 꺼져 있으면 프록시가 GUI 앱을 자동 기동합니다.
- **세션 격리 및 설정**: MCP `clientInfo`, 작업 경로(CWD), `--agent` 태그로 에이전트별 상태를 격리하며, 프로젝트별 위젯 프리셋과 훅 설정은 `.pineburst.json`에 저장합니다.
- **Git Worktree 인식 및 분리**: 세션 CWD의 `git worktree`(`branch_name`, `worktree_path`, `is_worktree`)를 자동 감지해 **Hub** 에이전트 배지로 표시하고, 서로 다른 워크트리에서 동일 파일을 수정할 때도 워크트리/에이전트별 독립 Diff를 유지합니다.
- **Standby Worker Pool (온디맨드 워커 풀)**: CLI 에이전트(`claude`, `codex`, `opencode` 등)와 OpenAI 호환 HTTP API(`Ollama`, `LM Studio`, `vLLM` 등)를 유휴 비용 없이 대기 상태로 등록하고, 메인 에이전트의 MCP 호출이나 **Board** `@워커ID` 멘션 시에만 기동합니다.
- **Poteto Mode 5대 엔지니어링 철학**: 작업 위임·검증·구조화를 관통하는 5가지 원칙을 워크벤치 핵심 동작에 내장합니다.
  1. **`Prove It Works` (증거 기반 완료 게이트)**: 워커 작업 완료 전 `verify_cmd`를 자동 실행하고 종료 코드·출력 로그를 증거(`Verified ✓` / `Failed ✗`)로 남깁니다.
  2. **`Build the Lever` (재사용 가능한 검증 레버)**: 반복 검증 명령을 `kind: "lever"` Burst 위젯으로 `.pineburst.json`에 영구 고정하고 `pine_run_lever`로 에이전트도 직접 재실행합니다.
  3. **`Tiered Delegation` (티어별 위임)**: 워커를 `heavy` / `standard` / `fast` 티어로 구분해 작업 난이도와 비용에 맞는 워커를 선택·위임합니다.
  4. **`Minimal Blast Radius` (최소 변경 반경)**: `git diff --shortstat`로 수정 규모를 측정하고 `max_diff_lines` 임계치 초과 시 `Blast Radius Warning`을 표시합니다.
  5. **`Encode Lessons in Structure` (구조화된 규율 내재화)**: 검증 기준(`acceptance_criteria`), 재시도 루프(`max_verify_retries`), 프로젝트 기본 검증 명령(`default_verify_cmd`)을 스키마와 UI 흐름에 구조화합니다.
- **브랜드 아이덴티티 및 아바타**: 파인애플(Pineapple) 메인 로고·파비콘·앱 아이콘을 중심으로 구성하며, 각 에이전트 세션에는 8종 고유 과일 SVG 아바타(`orange`, `peach`, `lemon`, `cherry`, `apple`, `grape`, `strawberry`, `blueberry`)와 동기화된 파스텔 톤 색상을 일관되게 부여합니다.

### MCP 클라이언트 설정 예시

```json
{
  "mcpServers": {
    "pineburst": {
      "command": "pine",
      "args": ["--mcp-stdio", "--agent", "claude-code"]
    }
  }
}
```

## 2. 핵심 기능 명세

| 모듈 | 역할 | 구현 방식 및 동작 규칙 |
| :--- | :--- | :--- |
| **Hub** | 다중 에이전트 & 워커 관리 | `Active Agents`(실시간 연결 에이전트)와 `Standby Workers`(온디맨드 워커 풀) 구분 표시, 과일 SVG 아바타(8종)·파스텔 색상·러너(`CLI`/`API`)·티어 배지(`Heavy`/`Standard`/`Fast`)·상태 배지(`Standby`/`Running`/`Verifying`/`Disabled`/`Exhausted`), `git worktree` 브랜치 배지, 마스터/개별 토글, 클릭 시 최근 활동 궤적(Trajectory) 확인 및 Follow/Pin 전환 |
| **Board** | 공유 메시지 보드 | 에이전트·사용자·워커가 협업 상태와 결과를 주고받는 append-only 메시지 로그(`{ id, timestamp, from_agent, to_agent?, content, related_path?, metadata? }`), `@워커ID` 멘션 자동 디스패치 연동, 구조화된 Evidence 카드(`Verified ✓` / `Failed ✗`, Diff 통계, `Blast Radius Warning`, `View Diff`, `Re-run Verify`), `related_path` 클릭 시 **Code View** 즉시 점프 및 워커 비활성/토큰 소진 알림의 원클릭 `Reset` / `Retry with...` 복구 UI 제공 |
| **Pulse** | 실시간 읽기·수정 추적 | 에이전트 훅(`PreToolUse`/`PostToolUse`)으로 읽기·수정 라인을 실시간 수신해 과일 아바타·파스텔 색상 커서 표시 및 시계열 **Trajectory** 기록, `notify` 파일 감시로 워크트리별 독립 Diff 하이라이트 보완 |
| **Branch** | 심볼 참조·호출 캔버스 & 리플레이 | 로컬 LSP(`references`, `callHierarchy`) 및 Tree-sitter로 연결 관계 추출, Dagre/ELK 자동 레이아웃 적용, 기본 깊이 1~2단계 제한, 노드 클릭 시 코드 뷰어 점프, 하단 **Timeline Scrubber**를 통한 다중 에이전트 탐색·수정 리플레이 |
| **Burst** | 슬롯 기반 동적 UI 패널 | 에이전트가 현재 맥락에 맞는 빌드·테스트 버튼 및 입력 폼을 선언적 JSON(기본) 또는 MCP Apps(`ui://`) 샌드박스로 렌더링, 상단 `Verification Levers` 섹션(`kind: "lever"`, `.pineburst.json` 영구 고정)과 일반 `Action` 위젯 분리 표시 |
| **Stream** | 명령·워커 실행 및 로그 드로어 | Burst 버튼/레버 실행, 온디맨드 워커 디스패치 및 완료 게이트(`Verifying`) 검증 명령 실행 시 `tokio::process` / HTTP SSE 스트리밍 출력을 실시간 표시, 파괴적 셸 명령 실행 전 확인 창 필수 |
| **Worker Pool** | 온디맨드 대기 워커 풀 | CLI(`claude`, `codex`, `opencode` 등) 및 OpenAI 호환 API(`Ollama`, `LM Studio`, `vLLM` 등) 워커를 유휴 비용 없이 대기시키고 MCP 호출 또는 `Board` `@워커ID` 멘션 시에만 기동, 티어(`heavy`/`standard`/`fast`) 위임·완료 검증 게이트·자가 수정 재시도(`max_verify_retries`)·`git diff --shortstat` 범위 측정·이중 토글·할당량 소진 감지·`fallback_worker_id` 자동 위임 지원 |

## 3. MCP 도구 및 훅 인터페이스

- **`pine_open(path, start_line, end_line, title?, note?, focus?)`**: 메인 코드 뷰어에 지정한 파일과 라인 범위를 열고 하이라이트, 인라인 설명, **Trajectory**(`open`) 이벤트를 기록합니다.
- **`pine_branch(path, symbol_name, depth?)`**: 특정 함수나 클래스를 중심으로 **Branch** 심볼 그래프 캔버스를 열어 참조·호출 관계를 시각화합니다.
- **`pine_burst(widget_id, scope, title, components, kind?)`**: 우측 **Burst** 패널에 버튼, 체크박스, 입력 폼 등을 생성·갱신합니다. `scope`는 `agent`(세션 격리)와 `global`(공통 툴바)을 지원하며, `kind`(`"action"` 기본 | `"lever"`)가 `"lever"`이면 `.pineburst.json`의 `presets`에 영구 고정(`lever:<widget_id>`)되어 재기동·핫 리로드 후에도 자동 복원됩니다.
- **`pine_run_lever(widget_id, button_id, inputs?)`**: 등록된 **Verification Lever**(`Burst` 위젯 또는 `.pineburst.json` 레버 프리셋)의 버튼을 에이전트가 직접 실행하고, `inputs` 치환 및 파괴적 명령 확인 검사를 거쳐 **Stream**에 실시간 기록한 뒤 `passed`, `exit_code`, `stdout`, `stderr`, `run_id`, `duration_ms`를 증거로 반환합니다.
- **`pine_clear_burst(widget_id)`**: 작업이 끝난 동적 위젯을 제거합니다.
- **`pine_board_post(to_agent?, content, related_path?)`**: 공유 메시지 **Board**에 새 메시지를 추가(append-only)합니다. 특정 에이전트(`to_agent`) 지정 또는 `@all` 멘션 및 관련 파일 경로(`related_path`) 첨부를 지원하며, 등록된 워커를 `@워커ID` 또는 `to_agent`로 호출하면 해당 워커의 온디맨드 비동기 디스패치를 자동 트리거합니다(`from_agent == "system"` 시스템 알림은 무한 루프 방지를 위해 자동 디스패치에서 제외).
- **`pine_board_read(since_id?, mention_only?)`**: 지정한 `since_id` 이후의 보드 메시지를 조회합니다. `mention_only`가 참이면 호출 에이전트를 수신자(`to_agent`) 또는 본문 `@멘션`/`@all`로 호출한 메시지만 필터링합니다.
- **`POST /pulse`**: 에이전트 훅이 `{ agent_id, action: "read" | "edit", path, start_line, end_line, cwd? }`를 전송해 토큰 소모 없이 실시간 **Pulse** 커서, **Trajectory** 시계열 로그, 워크트리 기반 Diff를 갱신합니다.

### Standby Worker Pool MCP 도구 6종

메인 에이전트가 대기 워커 풀을 조회·등록·제어·호출하기 위한 MCP 도구입니다.

- **`pine_list_workers(include_disabled?)`**: 현재 워커 풀의 마스터 스위치 상태(`enabled`), 기본 검증 명령(`default_verify_cmd`), 그리고 등록된 워커 목록(`id`, `display_name`, `role`, `tier`, `status`, `verify_cmd`, `max_verify_retries`, `max_diff_lines`, `runner` 요약 등)을 조회합니다. `include_disabled`가 거짓(기본)이면 비활성 워커는 제외하고 반환합니다.
- **`pine_register_worker(id, display_name, role, runner, fruit_icon?, auto_worktree?, fallback_worker_id?, enabled?, tier?, verify_cmd?, max_verify_retries?, max_diff_lines?)`**: 새 대기 워커를 등록(또는 기존 `id` 갱신)하고 `.pineburst.json`에 즉시 저장한 뒤 **Hub** 워커 목록을 동기화합니다.
- **`pine_remove_worker(id)`**: 지정한 `id`의 워커를 워커 풀과 `.pineburst.json`에서 제거합니다.
- **`pine_toggle_worker(id?, enabled)`**: `id`를 지정하면 해당 워커의 개별 `enabled` 토글을 변경하고, `id`를 생략하면 워커 풀 전체의 마스터 스위치(`worker_pool.enabled`)를 변경한 뒤 `.pineburst.json`에 저장합니다.
- **`pine_dispatch_worker(worker_id, task, related_path?, wait_for_result?, verify_cmd?, acceptance_criteria?)`**: 지정한 워커에게 `task`(및 선택적 `related_path`, `verify_cmd`, `acceptance_criteria`)를 비동기 디스패치합니다. `wait_for_result`가 거짓(기본)이면 즉시 `job_id`와 `running` 상태를 반환하고, 참이면 실행 및 완료 검증 게이트 완료(또는 폴백 위임 완료)까지 대기한 뒤 최종 결과 요약, `changed_files`, `verified`, `diff_stat`, `verify_cmd`, `verify_output`, `verify_attempts`를 반환합니다. 대상 워커나 마스터 스위치가 비활성/소진 상태일 때는 폴백 규칙(6.3절)에 따라 위임하거나 `{ status: "disabled" | "exhausted", reason, available_workers }`를 반환합니다.
- **`pine_worker_status(job_id)`**: 비동기로 실행 중이거나 완료된 워커 작업(`WorkerJob`)의 상태(`running` | `verifying` | `verified` | `done` | `failed`), 위임 여부(`delegated_to`), 검증 결과(`verified`, `verify_attempts`, `verify_output`, `verify_stream_id`), 변경 규모(`diff_stat`), 스트림 요약 및 `changed_files`를 조회합니다.

## 4. UI 슬롯 레이아웃 규칙

자유 배치 캔버스의 혼잡함을 피하기 위해 화면을 4개의 고정 슬롯으로 구성하며, 상단 헤더·파비콘·앱 아이콘에는 **파인애플(Pineapple)** 메인 로고를 일관되게 사용합니다.

- **좌측 (Hub)**: 상단에 **Active Agents**(연결된 에이전트 카드: 과일 SVG 아바타 + 파스텔 색상 + 상태 배지 `Reading` / `Editing` / `Idle` + `git worktree` 브랜치 배지)와 **Standby Workers**(마스터 스위치 토글 + `default_verify_cmd` 표시/설정 + `+ 워커 추가` 버튼 + 워커 카드: 과일 아이콘, `CLI`/`API` 러너 배지, `Heavy`/`Standard`/`Fast` 티어 배지, 상태 배지 `Standby`/`Running`/`Verifying`/`Disabled`/`Exhausted`, 개별 `enabled` 토글, 편집/연결 테스트/할당량 소진 경고 및 `Reset` 버튼)를 구분해 표시합니다. 하단에는 선택한 에이전트의 최근 활동 궤적 히스토리, 최근 열어본 코드 히스토리, 그리고 실시간 **Board** 메시지 피드(구조화된 Evidence 카드 `Verified ✓` / `Failed ✗`, Diff 요약, `Blast Radius Warning`, `View Diff`, `Re-run Verify`, `related_path` 클릭 시 **Code View** 점프 및 워커 복구 액션 `Reset` / `Retry with...` 포함)를 표시합니다.
- **중앙 (Code View & Branch)**: 읽기 전용 코드 뷰어(과일 아바타가 포함된 Pulse 커서, 인라인 노트 및 에이전트/워크트리별 독립 Diff 표시)와 **Branch** 심볼 캔버스(하단 타임라인 스크러버를 통한 다중 에이전트 탐색·수정 리플레이 포함)를 탭 전환 또는 좌우 분할로 제공합니다.
- **우측 (Burst)**: 상단에 영구 고정된 **`Verification Levers`** 섹션(`kind: "lever"`, 고정 핀 표시 및 재실행 버튼)을 분리해 배치하고, 그 아래에 세션·전역 **`Action`** 위젯을 표시합니다. 활성 위젯과 레버가 모두 없을 때는 접어둘 수 있습니다.
- **하단 (Stream)**: 실행 중인 빌드·테스트 명령, Verification Lever 실행, 온디맨드 워커 및 완료 게이트 `Verify` 단계의 실시간 표준 출력·HTTP SSE 스트리밍 로그 및 성공/실패 결과를 실행 단위 탭으로 분리해 보여줍니다.

### 에이전트 과일 아바타 & 파스텔 팔레트 규칙

모든 UI 슬롯과 코드 뷰어 데코레이션은 에이전트 ID(또는 워커에 명시된 `fruit_icon` 오버라이드, 미지정 시 워커 ID)의 DJB2 해시 인덱스로 결정되는 8종의 과일 SVG 아바타와 파스텔 톤 색상을 일관되게 공유합니다.

- `orange` (`#FFB36B`) · `peach` (`#FF9EBB`) · `lemon` (`#FFE066`) · `cherry` (`#FF7A8A`) · `apple` (`#FF8A80`) · `grape` (`#C49BFF`) · `strawberry` (`#FF8FA3`) · `blueberry` (`#7EC8FF`)

## 5. 기술 스택 및 구현 로드맵

- **백엔드**: Tauri v2, Rust (`axum`, `rmcp`, `tokio`, `dashmap`, `notify`, `reqwest`)
- **프론트엔드**: React (TypeScript), CodeMirror 6 (읽기 전용), React Flow + Dagre/ELK

1. **1단계 (Hub + 코드 뷰어)**: Tauri v2에 `axum`·`rmcp` 허브와 `pine --mcp-stdio` 프록시를 구현하고, `pine_open`과 **Hub**의 Follow/Pin 모드를 완성합니다.
2. **2단계 (Pulse + Burst + Stream)**: `POST /pulse` 훅 수신 및 `notify` Diff 추적, 선언적 JSON 기반 **Burst** 렌더러, **Stream** 명령 실행기를 추가합니다.
3. **3단계 (Branch + 협업 확장)**: 로컬 LSP·Tree-sitter 연동을 통해 **Branch** 심볼 그래프 캔버스를 구현하고, `.pineburst.json` 프리셋 저장과 MCP Apps(`ui://`) 샌드박스 확장에 더해 공유 **Board**, **Trajectory** 타임라인 리플레이, `git worktree` 분리 Diff, 파인애플 로고·과일 아바타 아이덴티티를 통합합니다.
4. **4단계 (Standby Worker Pool)**: CLI·OpenAI 호환 온디맨드 워커 풀, `.pineburst.json` 핫 리로드, 6종 워커 MCP 도구, `Board` `@워커ID` 자동 디스패치, 토큰 소진 감지 및 `fallback_worker_id` 자동 위임, **Hub** 워커 제어 및 설정 모달 UI를 통합합니다.
5. **5단계 (Poteto Mode — 증거 기반 검증 & 레버)**: 5대 엔지니어링 철학을 반영해 워커 티어(`heavy`/`standard`/`fast`) 위임, `Running -> Verifying` 증거 기반 완료 게이트 및 자가 수정 재시도(`max_verify_retries`), `git diff --shortstat` 기반 `Blast Radius Warning`, **Board** 구조화된 Evidence 카드(`Verified ✓`/`Failed ✗`, `View Diff`, `Re-run Verify`), **Burst** `Verification Levers` 영구 고정 및 `pine_run_lever` MCP 도구를 통합합니다.
6. **6단계 (Librarian · Gatekeeper · Ask · UX/i18n · 멀티 프로젝트)**: **Project Librarian**(카탈로그·감사·정리 계획), **Research**(`docs/research` 유효기간 및 의존성 만료 감지), **Context Briefing**, **Architecture Guard**, **Resource Gatekeeper**(리스·재검토·승인 게이트), **MCP Orchestration Skill Layer**, **Proactive Prompt Companion**, 읽기 전용 **Ask** Q&A, **Agent-Friendly Copy UX**, **Warm Theme & 표정 과일 아바타**, **4개 언어 i18n**, **Zero-Config Project Auto-Registration**을 통합합니다.

## 6. Standby Worker Pool & Poteto Mode 상세 명세

### 6.1 개요 및 상태 모델

- **온디맨드 무비용 대기**: `claude`, `codex`, `opencode` 같은 CLI 에이전트와 `Ollama`, `LM Studio`, `vLLM` 등 OpenAI 호환 HTTP API 엔드포인트를 워커 풀에 등록해 두어도 상시 프로세스나 상주 API 폴링을 유지하지 않아 유휴 비용이 발생하지 않습니다. 워커는 메인 에이전트의 `pine_dispatch_worker` MCP 호출이나 **Board** 메시지의 `@워커ID` 멘션/`to_agent` 지정 시에만 기동합니다.
- **티어별 위임(`WorkerTier`)**: 각 워커는 `heavy`(고난도 아키텍처·복잡한 리팩토링), `standard`(기본 구현·리뷰, 기본값), `fast`(단순 수정·빠른 점검) 중 하나의 `tier`를 가지며, **Hub** 워커 카드와 **Board** Evidence 카드에 티어 배지로 표시됩니다.
- **이중 토글 제어**:
  - **마스터 스위치(`worker_pool.enabled`)**: 워커 풀 전체의 활성/비활성 여부를 일괄 제어합니다. 꺼지면 모든 신규 디스패치가 차단되지만 개별 워커의 `enabled` 설정값 자체는 보존됩니다.
  - **개별 워커 토글(`workers[].enabled`)**: 워커 단위로 사용 가능 여부를 켜고 끕니다.
- **5가지 워커 상태(`WorkerStatus`)**:
  - `Standby`: 마스터 스위치와 개별 `enabled`가 모두 켜져 있으며 호출을 기다리는 정상 대기 상태입니다.
  - `Running`: `tokio::spawn`으로 작업(`WorkerJob`)이 현재 실행 중인 상태입니다.
  - `Verifying`: 워커 작업 완료 후 증거 기반 완료 게이트(`verify_cmd` / `default_verify_cmd`)가 **Stream**을 통해 검증 명령을 실행 중인 상태입니다.
  - `Disabled`: 마스터 스위치 또는 개별 `enabled`가 꺼져 있어 디스패치할 수 없는 상태입니다.
  - `Exhausted`: 실행 중 HTTP `429` / `insufficient_quota` 또는 CLI stderr 할당량 초과가 감지되어 추가 자동 호출이 차단된 상태입니다.

### 6.2 설정 스키마 (`.pineburst.json`) 및 보안·핫 리로드 규칙

프로젝트 루트의 `.pineburst.json`에 `worker_pool` 및 `presets` 섹션을 저장하며, 신규 필드가 생략된 기존 설정과도 `#[serde(default)]`로 100% 하위 호환됩니다(기본값: `enabled: true`, `default_verify_cmd: null`, `workers: []`, `tier: "standard"`, `max_verify_retries: 0`, `presets[].kind: "action"`).

```json
{
  "presets": [
    {
      "id": "lever:rust-check",
      "title": "Rust Verification Lever",
      "scope": "global",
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
        "role": "보안·엣지케이스 코드 리뷰어",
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
          "args": ["exec", "--cwd", "{{cwd}}", "{{prompt}}"],
          "cwd": null
        }
      },
      {
        "id": "local-qwen",
        "display_name": "Local Qwen 2.5",
        "role": "오프라인 폴백 리뷰어",
        "tier": "fast",
        "fruit_icon": "lemon",
        "enabled": true,
        "auto_worktree": false,
        "fallback_worker_id": null,
        "verify_cmd": null,
        "max_verify_retries": 0,
        "max_diff_lines": 150,
        "runner": {
          "type": "openai_compatible",
          "base_url": "http://127.0.0.1:11434/v1",
          "model": "qwen2.5-coder:14b",
          "api_key_env": "OLLAMA_API_KEY",
          "system_prompt": "You are a concise code review assistant."
        }
      }
    ]
  }
}
```

- **확장 필드 정의**:
  - `worker_pool.default_verify_cmd`: 워커별 `verify_cmd`나 디스패치 인자 `verify_cmd`가 없을 때 적용되는 프로젝트 기본 검증 명령입니다.
  - `workers[].tier`: `"heavy"` | `"standard"`(기본값) | `"fast"` 중 하나를 지정합니다.
  - `workers[].verify_cmd`: 해당 워커 완료 후 자동 실행할 셸 검증 명령입니다.
  - `workers[].max_verify_retries`: 검증 실패 시 stderr/stdout 오류를 포함한 자가 수정 프롬프트로 워커를 재실행할 최대 횟수(기본 `0`)입니다.
  - `workers[].max_diff_lines`: 변경 총 라인 수(`insertions + deletions`) 상한입니다. 초과 시 차단하지는 않고 **Board** Evidence 카드에 `Blast Radius Warning` 경고를 표시합니다.
  - `presets[].kind`: `"lever"` | `"action"`(기본값)을 구분합니다. `pine_burst(..., kind: "lever")`로 생성·갱신한 위젯은 `.pineburst.json`의 `presets`에 `lever:<widget_id>` 형태로 자동 저장되며, 앱 기동 및 핫 리로드 시 **Burst** 상단 `Verification Levers` 섹션으로 자동 하이드레이션됩니다.
- **러너 타입(`runner.type`)**:
  - `cli`: `command`, `args[]`, 선택적 `cwd`를 지정합니다. 실행 시 `args` 내 플레이스홀더를 치환하며, `{{prompt}}`는 전달된 `task`(및 `acceptance_criteria`/관련 컨텍스트), `{{file}}`은 `related_path`(없으면 빈 문자열), `{{cwd}}`는 실제 실행 작업 디렉터리(자동 워크트리 경로 또는 프로젝트 루트)로 치환됩니다.
  - `openai_compatible`: `base_url`, `model`, 선택적 `api_key_env`, 선택적 `system_prompt`를 지정합니다. `{base_url}/chat/completions`에 `stream: true` 요청을 보내며 SSE(`data:`) 델타를 파싱합니다(비스트리밍 JSON 응답 폴백 포함).
- **보안 규칙(`api_key_env`)**: `.pineburst.json`에는 API 키 평문을 절대 저장하지 않고 환경변수 이름(`api_key_env`, 예: `OPENAI_API_KEY`)만 기록합니다. 백엔드는 요청 또는 연결 테스트 시점에만 `std::env::var`로 키를 메모리에서 읽고, 상태 스냅샷·로그·**Board**·**Stream**·프론트엔드 응답으로 실제 비밀 값을 노출하지 않습니다.
- **핫 리로드 및 워크트리 감시 제외**: `notify` 파일 감시기가 워크스페이스 루트의 `.pineburst.json` 생성·수정을 감지하면 설정을 다시 로드해 워커 풀 상태와 `kind: "lever"` 위젯을 동기화하고 `WorkerPoolUpdated` 이벤트를 브로드캐스트합니다(실행 중인 `Running`·`Verifying`·`Exhausted` 상태는 유지하며 변경이 없을 때는 재기록하지 않아 루프를 방지합니다). 또한 자동 생성 워크트리 디렉터리(`.pineburst-worktrees`)는 루트 파일 감시기의 `IGNORED_DIRS`에 포함해 중복 감시 루프를 방지하고 개별 워크트리 감시기로 분리 추적합니다.

### 6.3 비활성·토큰 소진 대응 및 폴백 규칙

1. **비활성(`Disabled`) 응답 규칙**:
   - 마스터 스위치가 꺼져 있거나 대상 워커가 `Disabled` 상태이고 유효한 폴백 워커가 없으면 실행을 건너뛰고 `{ status: "disabled", reason, available_workers }`를 반환합니다.
   - 동시에 **Board**에 `from_agent: "system"`으로 비활성 알림 메시지와 구조화된 `metadata`(`kind: "worker_disabled"`, `worker_id`, `task`, `related_path`, `available_workers`)를 게시합니다.
2. **토큰·할당량 소진(`Exhausted`) 자동 감지**:
   - `openai_compatible` 러너가 HTTP `429` 상태 코드나 응답 본문의 `insufficient_quota`, `rate_limit_exceeded`, `quota exceeded`, `credit balance is too low` 등을 반환하거나, `cli` 러너의 `stderr`/`stdout`에서 할당량 초과·레이트 리밋 패턴이 감지되면 즉시 해당 워커를 `Exhausted` 상태로 전환하고 `last_error`를 기록합니다.
   - **Hub**의 해당 워커 카드에는 즉시 경고 배지가 표시됩니다.
3. **`fallback_worker_id` 자동 위임 및 순환 방지**:
   - 대상 워커가 `Disabled` 또는 `Exhausted` 상태이거나 실행 도중 `Exhausted`로 전환되면, `fallback_worker_id` 체인을 따라 대기 중인(`Standby`, 활성 상태) 대체 워커를 탐색합니다.
   - 탐색 시 방문한 워커 ID 집합(`HashSet`)으로 순환 참조(`A -> B -> A`)를 차단합니다.
   - 유효한 폴백 워커를 찾으면 응답 및 작업 객체에 `delegated_to`를 기록하고 **Board**에 위임 알림(`metadata.kind = "worker_delegated"`)을 남긴 뒤 대체 워커로 자동 실행합니다.
4. **폴백 불가 시 복구 UI**:
   - 체인 끝에 사용 가능한 폴백 워커가 없으면 `{ status: "exhausted" | "disabled", reason, available_workers }`를 반환하고 **Board**에 복구용 시스템 알림(`metadata.kind = "worker_exhausted" | "worker_disabled"`)을 게시합니다.
   - **Board** 피드와 **Hub** 워커 카드에는 원클릭 **`Reset`**(할당량 소진 플래그 초기화 -> `Standby` 복귀) 및 **`Retry with...`**(현재 `available_workers` 중 다른 대기 워커를 선택해 동일 `task`·`related_path`로 즉시 재실행) 복구 액션을 제공합니다.

### 6.4 비동기 실행 흐름 및 워커 관리 UI

1. **디스패치 및 `auto_worktree` 격리**: `pine_dispatch_worker` 호출 또는 **Board** `@워커ID` 멘션이 수신되면, `auto_worktree: true`인 워커는 Git 저장소일 때 `.pineburst-worktrees/<worker_id>` 경로(브랜치 `pineburst/<worker_id>`)에 독립 `git worktree`를 생성·재사용하고 파일 감시기에 등록합니다(비-Git 폴더에서는 워크스페이스 루트로 안전하게 폴백). `acceptance_criteria`가 전달되면 워커 실행 프롬프트에 완료 기준을 명확히 포함합니다.
2. **`tokio::spawn` 비동기 실행 및 `Stream` 스트리밍**: 백엔드는 `WorkerJob`과 `StreamRun`을 생성한 뒤 워커 상태를 `Running`으로 변경하고 `tokio::spawn` 태스크에서 CLI 출력 또는 HTTP SSE 토큰을 `Stream` 드로어로 실시간 스트리밍합니다.
3. **완료 게이트 연계 및 `Standby` 복귀**: 워커 실행이 정상 종료되면 6.5절의 증거 기반 완료 게이트(`Verifying` 검증 및 `DiffStat` 측정)를 거쳐 `WorkerJob` 상태(`Verified` | `Done` | `Failed`)를 확정한 뒤, 워커를 다시 `Standby`로 복귀시키고(소진되지 않은 활성 워커인 경우) 구조화된 Evidence 카드와 `related_path`를 **Board**에 포스팅해 호출자(`@requested_by`)에게 보고합니다.
4. **워커 설정 모달 및 연결 테스트**: **Hub**의 `+ 워커 추가` 또는 워커 카드 편집 버튼으로 여는 설정 모달은 `CLI` 탭과 `OpenAI Compatible` 탭에 더해 **티어(`Heavy` / `Standard` / `Fast`)**, **검증 명령(`verify_cmd`)**, **자가 수정 최대 재시도(`max_verify_retries`)**, **최대 변경 라인 상한(`max_diff_lines`)** 입력 필드를 제공하며, 저장 시 `.pineburst.json`에 즉시 반영됩니다. 또한 **연결 테스트** 버튼으로 CLI 실행 파일 존재 여부(`--version` 응답 및 지연 시간) 또는 HTTP `{base_url}/models` 응답 및 `api_key_env` 설정 여부를 사전 검증할 수 있습니다.

### 6.5 증거 기반 완료 게이트 (Evidence-Based Completion Gate) 및 Verification Levers

1. **검증 명령 해석 및 `Running` -> `Verifying` 전이**:
   - 실행할 검증 명령은 `요청 verify_cmd` -> `워커 verify_cmd` -> `worker_pool.default_verify_cmd` 순(공백 문자열 제외)으로 결정합니다.
   - 유효한 검증 명령이 없으면 기존 하위 호환을 위해 검증 단계를 건너뛰고 `WorkerJobStatus::Done`(`verified: false`)으로 완료합니다.
   - 유효한 검증 명령이 있으면 워커와 작업 상태를 `Verifying`으로 전환(`WorkerPoolUpdated` / `WorkerJobUpdated` 브로드캐스트)하고, 워커의 실행 디렉터리(`worktree_path` 또는 프로젝트 루트)에서 `sh -c <cmd>`를 실행해 **Stream**(`Verify · <display_name> (#<attempt>)`)으로 실시간 스트리밍합니다.
2. **실패 시 자가 수정 재시도(`max_verify_retries`)**:
   - 검증 명령이 `0`이 아닌 종료 코드로 실패하고 남은 재시도 횟수가 있으면(`retry_count < max_verify_retries`), 워커 상태를 다시 `Running`으로 되돌린 뒤 원래 `task`, `acceptance_criteria`, 실패한 `verify_cmd`, 종료 코드, `stderr`/`stdout` 말미 로그를 결합한 자가 수정 프롬프트로 워커를 재실행(할당량 소진 감지 포함)하고 검증을 다시 수행합니다.
   - 최종 검증이 통과하면 `verified: true`, `WorkerJobStatus::Verified`로, 재시도 소진 후에도 실패하면 `verified: false`, `WorkerJobStatus::Failed`로 마감합니다.
3. **변경 반경 측정(`DiffStat`) 및 `Blast Radius Warning`**:
   - 검증 전후 작업 디렉터리에서 `git diff HEAD --shortstat`(폴백 `git diff --shortstat`)을 실행해 `files_changed`, `insertions`, `deletions`, `total_lines = insertions + deletions`를 계산합니다.
   - 워커의 `max_diff_lines`가 설정되어 있고 `total_lines > max_diff_lines`이면 `blast_radius_warning: true`를 기록해 리뷰어와 메인 에이전트가 과도한 변경 범위를 즉시 식별할 수 있게 합니다.
4. **Board Evidence 카드 및 수동 재검증**:
   - 작업 완료 시 **Board**에 `metadata.kind = "worker_evidence"`인 구조화된 메시지를 게시합니다(`worker_id`, `job_id`, `tier`, `verified`, `verify_ran`, `verify_cmd`, `verify_exit_code`, `verify_attempts`, `verify_output`, `verify_stream_id`, `worktree_path`, `branch_name`, `diff_stat`, `changed_files`).
   - **Board** UI는 이를 전용 Evidence 카드로 렌더링해 **`Verified ✓`** / **`Failed ✗`** 상태, 티어 배지, Diff 요약(`+insertions / -deletions`, 변경 파일 수), 초과 시 **`Blast Radius Warning`** 배너, 변경 파일 목록, **`View Diff`**(워크트리/파일 Diff 뷰어 이동) 및 **`Re-run Verify`**(`POST /api/workers/{id}/verify` 호출로 최신 상태 재검증 후 새 Evidence 카드 게시) 버튼을 제공합니다.
5. **Verification Levers 영구 고정 및 에이전트 실행 (`pine_run_lever`)**:
   - `pine_burst(..., kind: "lever")`로 등록된 위젯은 `.pineburst.json`의 `presets`에 영구 저장되며 **Burst** 패널 상단 **`Verification Levers`** 섹션에 고정 표시됩니다.
   - 메인 에이전트와 워커는 `pine_run_lever(widget_id, button_id, inputs?)`(REST `POST /api/levers/run`)를 호출해 등록된 레버 버튼을 직접 실행할 수 있으며, 파괴적 명령 확인 규칙(`CONFIRMATION_REQUIRED`)을 동일하게 준수하고 **Stream** 실시간 로그와 함께 `passed`, `exit_code`, `stdout`, `stderr`, `run_id`, `duration_ms`를 반환받습니다.

## 7. 워크벤치 UX · i18n · Ask · 멀티 프로젝트 상세 명세

### 7.1 Agent-Friendly Copy UX

- **에이전트 파싱 최적화 포맷(`src/utils/agentCopy.ts`)**: UI 표시 언어(`en`/`ko`/`zh`/`ja`)와 무관하게 클립보드 출력의 구조 헤더와 상태 태그는 항상 일관된 영문 규격(`@path:line`, `branch:`, `Command:`, `Exit Code:`, `Verified ✓`, `Failed ✗`)을 유지해 코딩 에이전트가 즉시 파싱할 수 있게 합니다.
  - **Code / Diff**: `@path:start-end (branch: ..., worktree: ...)` 헤더와 언어별 코드 펜스 / `diff` 펜스 블록 생성.
  - **Branch Node**: `Symbol`, `Defined: @path:line`, `Callers`, `Callees` 요약 생성.
  - **Stream**: `Command:`, `CWD:`, `Status:`, `Exit Code:` 및 로그 코드 펜스 생성.
  - **Board / Proactive / Ask**: 일반 메시지, `worker_evidence`, `proactive_prompt`, `QaEntry`(`Question`, `Responder`, `Context: @path:start-end`, `Answer`) 각각을 구조화 포맷으로 직렬화.
- **하단 알약 토스트(`CopyToast.tsx`) & 기본 복사 설정**: 복사 성공 시 화면 하단 중앙에 `Copied for Agent · <target>` 알약 토스트(`.pine-toast-enter`)를 표시하며, `localStorage["pineburst-agent-copy-default"]`로 **Agent-Friendly Copy** 기본 활성화 여부를 전환합니다.

### 7.2 Expressive Fruit Avatars & Warm Charcoal/Cream 테마

- **따뜻한 색감 팔레트 & CJK 타이포그래피(`src/index.css`)**:
  - `[data-theme="dark"]`는 **Warm Charcoal**(`--pb-bg: #111010`, `--pb-surface: #181716`, `--pb-elevated: #201E1D`, `--pb-text: #F5F2ED`), `[data-theme="light"]`는 **Warm Cream**(`--pb-bg: #FAF8F5`, `--pb-surface: #F3EFE9`, `--pb-elevated: #FFFFFF`, `--pb-text: #1D1A17`) 토큰을 사용하며, `--pb-font-sans`에 `"Pretendard Variable", "Pretendard", "Inter", ..., "Noto Sans KR", "PingFang SC", "Hiragino Sans", "Yu Gothic", sans-serif` CJK 폴백을 적용합니다.
- **표정 있는 미니멀 눈 과일 아바타(`src/components/FruitIcons.tsx`)**:
  - `FruitExpression`(`"neutral" | "standby" | "running" | "verifying" | "verified" | "exhausted"`)과 `statusToFruitExpression` 매퍼를 제공하며, `16px–24px` 크기에서도 선명하도록 입(mouth) 없이 미니멀한 눈(eyes)과 GPU 친화적 `transform`/`opacity` 애니메이션(`.pine-eye-blink`, `.pine-avatar-bounce`, `.pine-zzz`, `.pine-verify-ring`)만 사용합니다.
  - `standby`는 감은 눈과 떠다니는 `zZz`, `running`은 깜빡이는 점 눈과 미세 바운스, `verifying`은 집중한 눈과 펄스 링·스파클, `verified`는 웃는 눈(`^ ^`), `exhausted`는 지친 `× ×` 눈과 땀방울을 표시합니다. 빈 상태(Empty State)용 `PineappleMascot`도 함께 제공합니다.

### 7.3 Read-Only Ask & Project Q&A History

- **엄격한 읽기 전용 분석(`src-tauri/src/ask.rs`)**: **Ask**는 `auto_worktree`와 `verify_cmd`를 절대 실행하지 않고 파일 수정·쓰기 명령을 금지한 프롬프트/시스템 지시와 CLI 읽기 전용 플래그(`claude` -> `--permission-mode plan`, `codex` -> `--sandbox read-only`)를 적용해 질문에 답변합니다.
- **대상 워커 자동 선택 & 스트리밍**: `worker_id` 미지정 시 활성·비소진 상태의 `Fast` -> `Standard` -> 기타 대기 워커 순으로 자동 선택하며, `AskStarted` / `AskChunk` / `AskFinished` 이벤트로 답변을 실시간 스트리밍합니다.
- **영구 Q&A 히스토리**: 질문·응답·선택 컨텍스트(`QaContext`: `path`, `start_line..end_line`, `branch`, `snippet`)·고정 여부(`pinned`)를 `<workspace_root>/.pineburst/qa-history.json`에 원자적으로 저장하며, 검색·고정(`Pin`/`Unpin`)·삭제·에이전트용 복사를 지원합니다.

### 7.4 4개 언어 i18n (`src/i18n/`)

- **지원 언어 및 자동 감지**: `LocaleCode`(`"en" | "ko" | "zh" | "ja"`), `LOCALE_LABELS`(`English`, `한국어`, `中文`, `日本語`)를 제공하며, `navigator.languages`/`navigator.language` 기반 OS 로케일 자동 감지 및 `localStorage["pineburst-locale"]` 저장을 지원합니다.
- **타입 안전성 및 네임스페이스**: `en.json`에서 도출한 엄격한 점(.) 경로 타입(`TranslationKey`)과 `{{var}}` 보간을 `useTranslation()`으로 제공하며, `common`, `hub`, `code`, `branch`, `burst`, `board`, `stream`, `ask`, `copy`, `settings`, `empty`, `gatekeeper`, `proactive`, `projects` 네임스페이스를 4개 로케일 간 100% 키 동일성으로 유지합니다. 브랜드·슬롯명(`Pineburst`, `Hub`, `Branch`, `Burst`, `Board`, `Stream`, `Ask`)은 원문 식별성을 유지합니다.

### 7.5 Zero-Config Project Auto-Registration

- **전역 프로젝트 레지스트리(`~/.pineburst/projects.json`)**: `PINEBURST_PROJECTS_FILE` 환경변수로 재정의 가능하며, MCP `clientInfo`/CWD 또는 `/pulse` 요청 시 `normalize_project_root`가 유효한 프로젝트 루트를 자동 등록하고 `ProjectRegistryUpdated` 이벤트를 브로드캐스트합니다.
- **Worktree 통합 및 경로 필터링**: `/tmp`, `/private/tmp`, `/var`, `/private/var`, `$HOME` 루트 자체 및 미존재 경로는 제외(`PINEBURST_ALLOW_TMP_PROJECTS=1` 예외)하고, 하위 `.pineburst.json`이 있으면 독립 루트로 인식하며, 그렇지 않은 `git worktree` / `.pineburst-worktrees/*`는 `git rev-parse --git-common-dir` / `--show-toplevel`로 상위 메인 저장소에 병합합니다.
- **헤더 Project Switcher & 스마트 자동 포커스**: 활성 에이전트가 모두 `idle`일 때만 다른 프로젝트 유입 시 자동 포커스 전환을 수행하며, 상단 헤더의 **Project Switcher**와 `/api/projects/*` API(`listProjects`, `switchProject`, `pinProject`, `hideProject`)로 프로젝트 전환·고정(`Pin`/`Unpin`)·숨김(`Hide`)을 제어합니다.

## 8. 6단계 확장 명세 (Librarian · Gatekeeper · Orchestration · Proactive)

- **Project Librarian & Context Briefing**:
  - `LibrarianConfig`(`doc_roots`, `ignore_patterns`, `default_brief_max_tokens`, `auto_inject_worker_brief`, `tidy_rules`) 기반으로 워크스페이스 문서·심볼·링크 카탈로그(`CatalogSnapshot`)를 색인하고, 깨진 링크·부채 핫스팟·정리 계획(`TidyPlan`, `max_moves_per_plan`, 워크트리/검증 필수 규칙)을 생성하는 감사 리포트(`AuditReport`)를 제공합니다.
  - 작업 맥락에 맞는 코드 포인터(`BriefPointer`), 문서 섹션, 리서치 요약, 아키텍처 가드, 제외 후보 목록을 담은 `BriefingPackage`를 생성해 워커 디스패치 시 자동 주입하거나 조회할 수 있습니다.
- **Research (`docs/research`)**:
  - `ResearchConfig`(`root: "docs/research"`, `default_expires_after_days: 90`, `check_related_deps_staleness`, `include_in_brief`)로 의사결정 리서치 문서를 관리하며, 만료일 경과 및 연관 의존성·파일 변경 시 `is_stale`과 `stale_reason`을 자동 판정하고 `Branch` 그래프의 `includeDocs` 옵션과 연동합니다.
- **Architecture Guard**:
  - `ArchitectureGuardConfig`(`ratchet_diff_only`, `reconsider_max_diff_lines`, `canonical`, `do_not_mimic`, `frozen_paths`, `forbidden_imports`, `max_file_lines_on_growth`)에 따라 정본(`canonical`) 참조 유도, 모방 금지(`do_not_mimic`) 패턴 경고, 동결 경로(`frozen_paths`) 및 금지 임포트(`forbidden_imports`) 위반 검사(`ArchGuardReport`)를 수행합니다.
- **Resource Gatekeeper**:
  - `GatekeeperConfig`(`default_lease_ttl_sec`, `soft_lock_warning`, `protected_paths`, `require_approval_for`, `resource_limits`)를 기반으로 다중 에이전트 간 `Read` / `Write` / `Exclusive` 리소스 리스(`ResourceLease`)를 조율하고, 아키텍처 가드·대규모 Diff 시 `Reconsider` 권고, 보호 경로(`.pineburst.json`, `Cargo.toml`, `package.json`)·`folder_tidy`·`git_push` 작업에 대한 `PendingApproval`(`Approve` / `ApproveOnce` / `Deny`) 인간 승인 게이트를 제공합니다.
- **MCP Orchestration Skill Layer**:
  - `OrchestrationConfig`(`auto_inject_hint_in_brief`, `default_escalation_policy: "retry_then_escalate"`, `external_skill_path`, `custom_rules`, `playbooks`)를 통해 작업 유형별 선호 워커 티어·리뷰어·문서 동기화·최소 Diff 플레이북과 오케스트레이션 스킬 가이드를 제공합니다.
- **Proactive Prompt Companion**:
  - `ProactiveConfig`(`prompt_language`, `focus_guard_sec`, `max_per_hour`, `topic_cooldown_min`, `max_prompt_chars`)와 4종 트리거(`thrashing`, `post_milestone`, `hygiene_alert`, `welcome_back`)를 통해 반복 실패·마일스톤 완료·위생 경고·장기 부재 복귀 시점에 과도한 방해 없이(포커스 가드·시간당 제한·쿨다운·일시 중지 `Snooze`/트리거 뮤트) 짧은 후속 프롬프트를 제안하고 클립보드 복사 및 **Board** 전송을 지원합니다.

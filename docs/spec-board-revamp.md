# 보드(Board) 버그 수정, 활성화 및 그래프 버튼 상시 노출 명세서

## 1. 배경 및 목적

현재 Pineburst의 멀티에이전트 협업 보드(`.pineburst/board.json`, `BoardFeed.tsx`)와 상단 중앙 툴바의 그래프(`Branch`/`Split`) 전환 UI에는 다음과 같은 기능적·구조적 한계가 있다.

1. **보드 기본 동작 버그**:
   - 사용자가 보드에 메시지를 작성하면 `"user"`가 `state.agents`에 가짜 에이전트로 등록된다.
   - macOS WebKit/Tauri 환경에서 한글(IME) 조합 중 `Enter` 입력 시 조기 전송 또는 중복 입력이 발생할 수 있다.
   - 점(`.`)이 포함된 에이전트/워커 ID(`@claude-3.5-sonnet` 등)의 멘션 하이라이팅과 필터 경계 검사가 백엔드 규칙과 불일치한다.
   - 워크스페이스 전환 시 `seenBoardId`가 초기화되지 않아 미읽음 배지(dot)가 정상 동작하지 않는다.
   - `@멘션`으로 워커 디스패치가 실패해도 보드에 아무 피드백이 남지 않는다.
2. **보드 콘텐츠 부족(저활성 문제)**:
   - 현재 자동 보드 카드는 Standby Worker 실행(`worker_evidence`)과 오케스트레이션 종료 시점 위주로만 발행된다.
   - 외부 코딩 에이전트(Claude Code, Codex, Cursor 등)가 `pine_run_lever`, `pine_review_resolve`, `pine_open(note)`, `pine_ensure_branch` 등을 수행하거나 파일을 편집해도 보드에 기록되지 않아, 워커 풀을 쓰지 않는 세션에서는 보드가 비어 있게 된다.
   - 사용자가 보드에서 외부 에이전트를 `@멘션`해도 에이전트가 `pine_board_read`를 자발적으로 호출하지 않으면 멘션 사실을 알 수 없어 양방향 대화가 이어지지 않는다.
3. **그래프 버튼 조건부 숨김 문제**:
   - `App.tsx`의 `branchFeatureEnabled` 조건(`isWorkbenchMode && (hooks || librarian || semantic_graph || activeBranch)`)과 `useHubStore.ts`의 강제 `"code"` 리셋 때문에, 기본 Clean 모드나 고급 모듈 미활성화 상태에서는 그래프(`Branch`/`Split`) 버튼 자체가 보이지 않는다.

본 명세서는 **발견된 보드 버그 5건 + 스토어/검증 보완**, **(1) 주요 에이전트 액션의 자동 보드 피드화**, **(2) MCP 응답 내 미확인 보드 멘션 힌트 주입**, 그리고 **(3) 그래프 버튼 상시 노출**의 상세 설계를 정의한다.

---

## 2. 변경 범위 요약

| 구분 | 항목 | 대상 파일 | 요약 |
| --- | --- | --- | --- |
| **버그 수정** | `"user"` 에이전트 오염 방지 | `src-tauri/src/state.rs` | `sender_id == "user"` 분기 처리 (`upsert_agent` 미호출) |
| **버그 수정** | IME 조합 중 `Enter` 전송 방지 | `src/components/BoardFeed.tsx` | `e.nativeEvent.isComposing` 가드 추가 |
| **버그 수정** | `.` 포함 멘션 하이라이트/필터 정합성 | `src/components/BoardFeed.tsx` | 백엔드(`contains_mention`)와 동일한 경계·`.` 파싱 규칙 적용 |
| **버그 수정** | 워크스페이스 전환 시 `seenBoardId` 리셋 | `src/components/HubSidebar.tsx`, `src/App.tsx` | `workspaceRoot` 변경 시 미읽음 기준 ID 초기화 |
| **버그 수정** | `@멘션` 워커 디스패치 실패 피드백 | `src-tauri/src/worker_pool.rs` | 실패 시 `kind: "worker_dispatch_failed"` 시스템 카드 발행 |
| **안정화** | 빈 메시지 검증 & 프론트 500건 상한 | `hub.rs`, `lib.rs`, `mcp.rs`, `useHubStore.ts` | 공백 `content` 거부, 프론트 `board` 배열 500건 캡 |
| **기능 1** | 주요 에이전트 액션 자동 보드 피드화 | `mcp.rs`, `worker_pool.rs`, `lib.rs`, `state.rs` | Lever 결과, 리뷰 해결, 코드 노트, 브랜치 전환, 편집 세션 요약 자동 발행 |
| **기능 2** | MCP 응답 미확인 보드 멘션 힌트 주입 | `state.rs`, `mcp.rs`, `skills/run-in-pine/SKILL.md` | 에이전트별 읽음 커서 추적 + MCP 응답에 `unread_board_mentions` 자동 첨부 |
| **UI 정비** | 하이라이트 필터·전용 카드·스마트 스크롤 | `BoardFeed.tsx`, `src/i18n/locales/*.json` | 누락 `kind` 하이라이트 반영, 신규 카드 렌더링, 바닥 근처일 때만 자동 스크롤 |
| **UI 정비** | 그래프(Branch/Split) 버튼 상시 노출 | `src/App.tsx`, `src/store/useHubStore.ts` | Clean/Workbench 모드 및 모듈 설정과 무관하게 그래프 전환 버튼·캔버스 상시 노출 |

---

## 3. 데이터 모델 및 상태 관리 변경

### 3.1 `src-tauri/src/state.rs`

1. **에이전트별 보드 읽음 커서 추가**
   - `HubState`에 `pub board_read_cursors: DashMap<String, u64>` 필드를 추가한다. (영속화 불필요, 세션 단위 메모리 상태)
   - `switch_workspace` 호출 시 `self.board_read_cursors.clear();`로 초기화한다.
   - `read_board_messages`에서 `reader_agent_id`가 전달된 경우, 반환 대상 메시지 중 최대 `id`(또는 현재 보드 최신 `id`)로 `board_read_cursors`를 갱신하는 전용 메서드 `mark_board_read(&self, agent_id: &str, last_id: u64)`를 제공한다.

2. **미확인 보드 멘션 조회 메서드 추가**
   ```rust
   pub fn unread_board_mentions(&self, agent_id: &str, limit: usize) -> Vec<BoardMessage>
   ```
   - `last_seen = self.board_read_cursors.get(agent_id).map(|v| *v).unwrap_or(0)`
   - 조건:
     - `msg.id > last_seen`
     - `!msg.from_agent.eq_ignore_ascii_case(agent_id)` (본인 글 제외)
     - `msg.from_agent != "system"` (시스템 알림으로 인한 불필요한 루프 방지)
     - `to_agent`가 `agent_id` 또는 `"all"`이거나, `contains_mention(&msg.content, agent_id)` / `contains_mention(&msg.content, "all")`이 참인 메시지
   - 최신 `limit`건(기본 5건)을 오름차순으로 반환한다.

3. **자동 피드 중복 억제(디바운스) 상태**
   - `HubState`에 `pub(crate) board_auto_dedupe: DashMap<String, chrono::DateTime<Utc>>` 추가 (`switch_workspace` 시 `clear()`).
   - 동일 키(`code_note:{agent}:{path}:{line}` 등)에 대해 일정 시간(30~60초) 내 중복 자동 포스트를 억제한다.

4. **`"user"` 발신자 분리 (`post_board_message_with_meta`)**
   - `sender_id == "user"` 분기를 `sender_id == "system"` 바로 다음에 추가한다:
     ```rust
     } else if sender_id.eq_ignore_ascii_case("user") {
         (
             "user".to_string(),
             Some("User".to_string()),
             Some("#94A3B8".to_string()),
             None,
         )
     ```
   - `"user"`는 `self.upsert_agent(...)`를 호출하지 않으므로 Active Agents 목록을 오염시키지 않는다.

5. **빈 메시지 검증**
   - `hub.rs::handle_post_board`: `req.content.trim().is_empty()`이면 `400 Bad Request` (`api_error`) 반환.
   - `lib.rs::post_board_message`: 반환 타입을 `Result<BoardMessage, String>`으로 변경하고 공백 메시지 시 `Err("Board message content cannot be empty".into())` 반환.
   - `mcp.rs::pine_board_post`: 공백 메시지 시 `CallToolResult::error(...)` 반환.

---

## 4. 백엔드(Rust) 상세 변경 명세

### 4.1 `@멘션` 워커 디스패치 실패 피드백 (`src-tauri/src/worker_pool.rs`)
- `dispatch_board_mentions` 내 비동기 태스크에서 `dispatch_worker_inner`가 `Err(err)`를 반환하면 `tracing::warn!` 기록과 함께 다음 시스템 카드를 보드에 발행한다:
  - `from_agent`: `"system"`
  - `to_agent`: `Some(msg.from_agent.clone())` (단, `"user"`인 경우 `None`)
  - `content`: `format!("Failed to dispatch @{worker_id}: {err}")`
  - `metadata`:
    ```json
    {
      "kind": "worker_dispatch_failed",
      "worker_id": "<worker_id>",
      "reason": "<err>",
      "source_message_id": 123
    }
    ```
- `from_agent == "system"`이므로 `dispatch_board_mentions`가 재귀 호출되지 않는다.

### 4.2 기능 1 — 주요 에이전트 액션 자동 보드 피드화

외부 에이전트가 별도로 `pine_board_post`를 호출하지 않아도 핵심 마일스톤이 보드에 간결하게 기록되도록 아래 5개 지점에 자동 발행을 추가한다. 모든 자동 포스트는 스팸 방지를 위해 **결과 중심 1~2줄**로 제한한다.

| # | 트리거 지점 | 발행 조건 | `metadata.kind` | 표시 내용 (1~2줄) |
| --- | --- | --- | --- | --- |
| 1 | `worker_pool.rs::run_lever` | 모든 레버 실행 완료 시 (MCP/REST/UI 공통, 단 오케스트레이션 내부 호출은 중복 방지 옵션 허용) | `"lever_result"` | `[pass/fail] Lever <widget_id> (<duration_ms>ms)` + 실패 시 마지막 에러 1줄 |
| 2 | `mcp.rs::pine_review_resolve` | 1건 이상 리뷰 해결 성공 시 | `"review_resolved"` | `Resolved N review comment(s)` + 대상 파일 경로, resolution note 요약 |
| 3 | `mcp.rs::pine_open` | `params.note`가 공백 제외 1자 이상일 때만 (단순 열람 제외, 30초 중복 억제) | `"code_note"` | `<title>: <note>` + `related_path` + `start_line..end_line` |
| 4 | `mcp.rs::pine_ensure_branch` | `result.created || result.switched`일 때만 | `"branch_switched"` | `Switched to branch <branch> (from <base_branch>)` |
| 5 | `lib.rs::pulse_idle_decay_loop` | 에이전트가 `Editing → Idle`로 전환되고 최근 60초 내 편집 파일이 1개 이상 있을 때 (60초 디바운스) | `"agent_activity_summary"` | `Edited N file(s): <top 3 files>` + worktree/branch 메타 |

- **설정 토글 (선택적 제어)**:
  - `PineburstConfig`에 `board.auto_post_events: bool` (기본값 `true`)를 추가해 원하지 않는 사용자가 `.pineburst.json`에서 끌 수 있도록 한다. 기존 `.pineburst.json`은 `#[serde(default)]`로 하위 호환된다.

### 4.3 기능 2 — MCP 응답 내 미확인 보드 멘션 힌트 주입 (`src-tauri/src/mcp.rs`)

1. **커서 갱신 (`pine_board_read`)**
   - `pine_board_read` 실행 후 반환된 메시지의 최대 `id`(없으면 현재 보드의 마지막 `id`)로 `self.state.mark_board_read(&agent.id, max_id)`를 호출한다.

2. **응답 힌트 주입 (`ServerHandler::call_tool`)**
   - `request.name`이 `"pine_board_read"` 또는 `"pine_board_post"`가 아닌 정상 응답(`is_error != Some(true)`)에 대해:
     1. 호출 에이전트 ID를 헤더/세션에서 추출한다 (`ensure_agent_session` 없이 읽기 전용 해석 또는 기존 세션 ID 사용).
     2. `self.state.unread_board_mentions(&agent_id, 5)`를 조회한다.
     3. 결과가 비어 있지 않으면 응답의 첫 번째 JSON `ContentBlock`을 파싱해 최상위 객체에 다음 필드를 병합한다:
        ```json
        {
          "unread_board_mentions": [
            {
              "id": 42,
              "from": "user",
              "content": "@claude-code 인증 미들웨어 쪽 에러 확인해줘",
              "related_path": "src/auth.rs"
            }
          ],
          "board_hint": "You have unread @mentions on the Pineburst Board. Call pine_board_read to acknowledge and pine_board_post to reply."
        }
        ```
     4. 첫 번째 블록이 JSON 객체가 아닌 경우 별도 `ContentBlock::json(...)` 블록으로 덧붙인다.
   - **주의**: 힌트 주입 자체는 `board_read_cursors`를 갱신하지 않되, 같은 멘션이 연속 호출마다 과도하게 토큰을 쓰지 않도록 `content`를 최대 160자로 자르고 최대 5건으로 제한한다. 에이전트가 `pine_board_read`를 호출하는 순간 커서가 갱신되어 힌트가 사라진다.

3. **에이전트 지침 보강**
   - `mcp.rs::get_info()` instructions와 `skills/run-in-pine/SKILL.md`:
     - 비사소한 작업 착수 시 1줄 계획, 의사결정 필요 시 질문, 완료 시 결과+검증 상태를 `pine_board_post`로 공유하도록 명시.
     - 도구 응답에 `unread_board_mentions`가 포함되면 작업을 이어가기 전에 확인하고 필요 시 `pine_board_post`로 응답하도록 명시.

---

## 5. 프론트엔드(React / TypeScript) 상세 변경 명세

### 5.1 `src/components/BoardFeed.tsx`

1. **IME 조합 가드 (`handleKeyDown`)**
   - `if (e.nativeEvent.isComposing || e.keyCode === 229) return;`을 `handleKeyDown` 최상단에 추가해 한글/일본어/중국어 입력 중 `Enter`·`Arrow`·`Tab` 오동작을 방지한다.

2. **멘션 파싱·하이라이팅·필터 정합성**
   - 공통 정규식: `/(^|[^\w-])@([A-Za-z0-9_.-]+)/g` (토큰 끝의 후행 `.`은 문장 마침표로 분리해 제외).
   - `messageHasMention(msg, targetAgentId)`:
     - 단순 `includes("@" + needle)` 대신 토큰 단위 완전 일치(`token.toLowerCase() === needle || token.toLowerCase() === "all"`)로 검사해 `@claude` 필터가 `@claude-code`를 오탐하지 않게 한다.
   - `renderHighlightedContent`:
     - `@claude-3.5-sonnet`, `@opencode-deepseek-v4.1-flash-high` 등 `.` 포함 ID 전체를 하나의 배지로 하이라이트하고, 문장 끝 마침표(`@helper.`)는 일반 텍스트로 남긴다.

3. **`HIGHLIGHT_KINDS` 확장 및 카드 렌더링**
   - `HIGHLIGHT_KINDS`에 다음 `kind`를 추가한다:
     - 기존 누락: `"lease_conflict"`, `"orchestration_run"`, `"orchestration_approved"`, `"adversarial_gate"`, `"race_completed"`
     - 신규 추가: `"worker_dispatch_failed"`, `"lever_result"`, `"review_resolved"`, `"code_note"`, `"branch_switched"`, `"agent_activity_summary"`
   - 경량 전용 카드 컴포넌트/블록 추가:
     - `lever_result`: 통과(녹색)/실패(적색) 배지 + 레버명 + 실행 시간(`duration_ms`) + 스트림 로그 열기 버튼(`onOpenStream`)
     - `review_resolved`: 해결 건수 배지 + 대상 파일 클릭 이동
     - `worker_dispatch_failed`: 경고 배지 + 실패 사유 표시
     - `adversarial_gate` / `race_completed` / `orchestration_run`: 상태 배지 + 요약 메트릭(점수/통과 서브태스크/DecisionCard 연동)

4. **조건부 스마트 자동 스크롤**
   - 스크롤 컨테이너 `scrollContainerRef`를 추가하고, 새 메시지 도착 시 `scrollHeight - scrollTop - clientHeight < 64`일 때만 하단으로 스크롤한다. 사용자가 과거 메시지를 읽고 있을 때는 현재 스크롤 위치를 유지한다.

5. **하드코딩 라벨 i18n 정리**
   - `"To: broadcast"`, `"related path (optional)"`, `"Approve in Worktree"`, `"Dismiss"`, `"Copy & Open"`, `"Dispatch to..."`, `"just now"` 등 하드코딩 영문 문자열을 `src/i18n/locales/{en,ko,ja,zh}.json`의 `board.*` 키로 이전한다.

### 5.2 `src/components/HubSidebar.tsx` & `src/App.tsx`
- `HubSidebarProps`에 `workspaceRoot?: string`을 추가(또는 `App.tsx`에서 `state.workspaceRoot` 전달).
- `useEffect`로 `workspaceRoot`가 변경될 때 `seenBoardId`를 `0`(이미 보드 탭이 열려 있으면 `latestBoardId`)으로 초기화해 워크스페이스 전환 후 미읽음 배지 누락 버그를 해결한다.

### 5.3 `src/store/useHubStore.ts`
- `board_posted`, `board_message_updated`, `postBoard`에서 보드 배열을 갱신할 때 `.slice(-500)`으로 캡핑해 백엔드 `MAX_BOARD_MESSAGES`와 일관성을 유지한다.
- **그래프 모드 강제 초기화 제거**:
  - `config_updated` 이벤트 핸들러(`useHubStore.ts:887-901`)에서 `branchAllowed` 기반의 `centerMode` 강제 `"code"` 리셋 로직을 제거한다.
  - `setUiMode`(`useHubStore.ts:1660`)에서 Clean 모드 전환 시 `centerMode`를 `"code"`로 되돌리는 조건을 제거해, 사용자가 선택한 `branch`/`split` 뷰를 유지한다.

### 5.4 그래프(Branch/Split) 버튼 상시 노출 (`src/App.tsx`)
- 기존 `branchFeatureEnabled` 조건(`App.tsx:321-328`: `isWorkbenchMode && (hooks || librarian || semantic_graph || activeBranch)`) 때문에 기본 Clean 모드나 고급 모듈 미활성화 상태에서 그래프 버튼 자체가 숨겨지던 제약을 제거한다.
- 다음 4곳에서 `branchFeatureEnabled` 가드를 제거해 **항상 노출·동작**하도록 변경한다:
  1. 중앙 툴바의 `Code | Branch | Split` 세그먼트 토글 (`App.tsx:917-933`)
  2. 우측 툴바의 심볼 검색 입력창 및 그래프(Branch) 실행 버튼 (`App.tsx:996-1047`)
  3. `CodeViewer`의 `onGraphSymbol` 핸들러 전달 (`App.tsx:1122-1149`)
  4. `<BranchCanvas />` 렌더링 영역 (`App.tsx:1154-1182`)
- `activeBranch`가 아직 없는 상태에서 사용자가 그래프 버튼을 눌러 `branch`/`split` 뷰에 진입하면 `BranchCanvas`의 기존 빈 상태/심볼 안내 UI가 자연스럽게 표시된다.

---

## 6. 테스트 및 검증 계획

### 6.1 백엔드 단위·통합 테스트
- `src-tauri/src/state.rs`:
  - `user_board_post_does_not_register_user_as_agent`: `"user"` 발신 메시지가 `state.agents`에 추가되지 않음을 검증.
  - `unread_board_mentions_respects_cursor_and_excludes_self_and_system`: 커서 전/후 미확인 멘션 필터링 및 `switch_workspace` 시 커서 초기화 검증.
- `src-tauri/src/worker_pool.rs`:
  - `board_mention_dispatch_failure_posts_system_feedback`: 실행 중이거나 존재하지 않는 셀렉터 디스패치 실패 시 `worker_dispatch_failed` 시스템 카드 발행 검증.
  - `run_lever_auto_posts_lever_result_card`: 레버 실행 후 `lever_result` 카드 자동 발행 검증.
- `src-tauri/src/hub.rs` / `src-tauri/src/mcp.rs`:
  - `empty_board_post_rejected_on_rest_and_mcp`: 공백 `content` 거부 검증.
  - `mcp_tool_response_injects_unread_board_mentions_until_read`: 보드에 `@agent` 멘션 후 다른 MCP 툴 호출 시 `unread_board_mentions`가 포함되고, `pine_board_read` 호출 후 다음 툴 호출에서는 사라짐을 검증.
  - `mcp_auto_board_posts_for_note_review_and_branch`: `pine_open(note)`, `pine_review_resolve`, `pine_ensure_branch`의 자동 보드 포스트 및 중복 억제 검증.

### 6.2 프론트엔드 검증
- `BoardFeed.tsx`:
  - 한글 입력 중 `Enter` 조기 전송 없음(macOS WebKit/Tauri 수동 확인).
  - `@claude-3.5-sonnet` 멘션 하이라이트 및 `@claude` 필터 시 `@claude-code` 미포함 확인.
  - 워크스페이스 A → B 전환 후 B에 새 메시지 수신 시 미읽음 dot 표시 확인.
  - 과거 메시지 스크롤 위치에서 새 메시지 수신 시 스크롤 점프 없음 확인.
- `App.tsx` / `useHubStore.ts` (그래프 버튼 상시 노출):
  - 기본 Clean 모드 및 `hooks`/`librarian`/`semantic_graph`가 모두 꺼진 상태에서도 `Code | Branch | Split` 버튼과 우측 심볼 그래프 버튼이 표시되고 클릭 시 `BranchCanvas`가 열리는지 확인.
  - `branch`/`split` 뷰 상태에서 설정 저장(`config_updated`)이나 Clean ↔ Workbench 전환 시 `code` 뷰로 강제 이탈하지 않는지 확인.

### 6.3 최종 검증 커맨드
```bash
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration
pnpm tsc --noEmit
pnpm build
```

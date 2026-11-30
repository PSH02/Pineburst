# Pineburst 통합 명세

이 문서는 이전 루트 아키텍처 스펙과 Board/Gatekeeper/OSS 구현 메모를 대체한다.

## 제품의 두 축

1. **오케스트레이션**: 재현 → 최소 수정 → 실패 가설의 클린 롤백 → 독립 검증 → 사용자 결정. 격리된 Named Workers, Coordinator, Verifier의 실행 증거와 중간 Steer를 Board에 남긴다.
2. **코드 구조 이해**: Semantic Tree(L3 → L2 → L1) ↔ Branch(심볼) ↔ Code(원문/Diff) ↔ Ask(How/Why/Teach)를 연결한다. 재사용할 해설은 `docs/research`에 저장한다.

## 단일 작업 공간

- 38px 통합 헤더: 로고·최근 폴더, Code/Graph/Split, Hub 상태 점, 테마·설정.
- 272px Hub: Agents, Board, Ask. 실행 중 멤버를 위에 표시하고 유휴 워커는 `Standby ($0)`로 접는다.
- 나머지는 코드·그래프 캔버스다. 별도 Burst 컬럼, Clean/Workbench 모드, Seatbelt 단계 바는 없다.
- 검증 레버는 메인 상단의 한 줄 커맨드 바로, Race는 Board의 오케스트레이션 영역으로 모은다.
- 설정은 CLI 링크·`pine setup --agent auto --hooks`, Librarian/Semantic/Architecture Guard 토글, 언어(en/ko), 테마, 복사 기본값에 집중한다.
- 워커 설정은 자동 감지 목록, 역할, 모델 티어, 폴백, 검증 명령을 제공한다. 기존 runner 설정은 저장 시 보존한다.
- 워크스페이스는 최근 폴더 10개와 경로 열기로 관리한다. pin/hide와 프로젝트별 에이전트 배지는 제공하지 않는다.

## 실행 규율

`orchestration.reset_worktree_on_retry` 기본값은 `true`, `thrashing_failure_threshold` 기본값은 `3`이다.

- 자동 재시도·상위 티어 전환 전에 실패 Diff와 검증 로그를 확보한다.
- 클린 롤백은 같은 저장소의 `.pineburst-worktrees` 아래 링크 워크트리에서만 허용한다. 본 작업 폴더에는 적용하지 않는다.
- 워커가 만든 커밋과 미추적 파일도 베이스로 되돌린다. 다음 시도에는 실패 가설과 로그를 전달한다.
- 연속 실패 한도에 도달하면 `awaiting_approval`로 멈춘다. 사용자는 상위 티어 에스컬레이션, Steer 후 재시도, 취소 중 선택한다. 실패 검증을 Approve로 우회할 수 없다.
- 자동 fast 강등과 가상의 비용 절감 보고서는 없다. 실제 할당 티어, 경과 시간, `estimated_cost_usd`만 표시한다.
- 실행 중 `steer`는 `target_subtask_id`와 `instruction`을 받는다. Board에 시각과 지시를 남기고 다음 워커 턴의 최우선 문맥으로 소비한다.
- 조직도 띠는 Coordinator → Workers → Verifier와 Parked 워커 수를 표시한다. 모델을 사용하지 않는 내장 코디네이터는 `engine`으로 표시한다.

## 검증과 Race

검증 항목은 `must_fix`, `consider`, `dismissed`로 분류한다. 기존 항목은 `must_fix`로 해석한다. `dismissed`에는 이유가 있어야 한다.

- DecisionCard는 필수 수정·검토 제안을 펼쳐서, 오탐을 건수와 함께 접어서 보여준다.
- 승자 선택의 `absorb_from_losers` 기본값은 false다. 활성화하면 패자 Diff와 새 테스트를 읽어 승자에 없는 유용한 아이디어를 한 번 보강한다.
- 보강 검증이 실패하면 패자 워크트리를 유지하고 Land 준비를 완료하지 않는다.
- Land와 Discard는 기존 명시적 승인 경계를 유지한다. PR 모드는 DecisionSummary를 기본 PR 본문으로 사용한다.
- 자동 실행 안전장치는 검증/빌드 동시 실행 제한과 `protected_paths` 경고다. 수동 범용 리스는 노출하지 않는다.

## 네 뷰의 탐색

### Branch

심볼 더블클릭 또는 Trace here로 재중심화한다. 최대 30개 탐색 이력을 유지하며 뒤/앞 버튼과 Alt+[/]로 이동한다. 선택 노드와 직접 연결된 노드·엣지만 강조하고 빈 공간을 누르면 복원한다. 문서와 연구 노트는 심볼 재중심화에서 제외한다.

### Semantic Tree

`/`로 label·summary·evidence 경로/심볼을 검색하고 최대 10개 결과를 표시한다. 선택 시 상위 L2를 펼치고 해당 위치로 이동한다. Diff overlay에는 Impacted Only 필터가 있고 영향받은 L2는 자동으로 펼친다. 실행 중 Live Swarm은 모든 서브태스크 워크트리의 변경을 합산한다. Inspector의 Ask는 summary와 evidence를 Ask 문맥으로 전달한다.

시맨틱 요약기는 `semantic_graph.worker_id` 하나를 사용한다. 미지정 시 사용 가능한 fast, standard 순으로 선택한다.

### Code

Cmd/Ctrl+P는 항상 Quick Open을 연다. `@`와 Cmd/Ctrl+Shift+O는 현재 파일 Outline을 연다. CodeMirror 폴딩, L3 › L2 › L1 브레드크럼, 변경 파일 앞/뒤 탐색을 지원한다. 선택 툴바는 Ask·복사·Graph·Steer/Fix를 제공한다. 인라인 피드백은 별도 리뷰 DB 대신 워커 지시/Board 대화로 연결한다.

### Ask

How(실행 흐름), Why(설계 의도와 트레이드오프), Teach(변경 해설) 모드가 질문 지침에 포함된다. DecisionCard의 Teach me this diff는 변경 문맥을 연결한다. 답변의 고유 `@path:line` 참조가 두 개 이상이면 순차 탐색 바를 보여준다. Follow up은 이전 질문과 최대 1,200자의 답변을 이어 붙인다. 완료한 답변은 Save Note로 `docs/research/YYYY-MM-DD-<slug>.md`에 저장하고 카탈로그/Brief/includeDocs 탐색에 재사용한다.

## 제거 범위와 호환성

Speculative Inbox, Proactive Companion, Taste Compiler, 범용 MCP App/폼/프리셋, Librarian Tidy/Audit, Cost Savings Report, 독립 PR Receipt 설정, 리뷰 큐를 제거한다.

제거된 설정 키(`speculative`, `proactive`, `taste_compiler`, `pr_receipt`, `cost_router`, `hooks.auto_follow`, 과거 폼 프리셋, 시맨틱 tier_routing/l2_worker_id)는 serde의 알 수 없는 필드 무시 동작으로 파싱 오류 없이 넘어간다. 커서 추적의 유일한 제어는 Hub의 Follow/Pin이다. 검증 커맨드 정의는 `levers`에 저장한다.

MCP에서는 관련 도구와 모든 `ui://` 리소스를 제거한다. 현재 구현의 전체 도구는 27개이며 기본 설정에는 20개, 선택적 코드 카탈로그·시맨틱 도구가 7개다. 실제 목록은 `docs/mcp-reference.md`를 따른다.

## 시각·동작 규칙

Borderless Tonal Layering: 배경 명도와 여백으로 구획하고 과한 중첩 테두리·알약 배지를 줄인다. 떠 있는 UI에만 blur와 미세한 상단 하이라이트를 둔다. 코드 13px/1.65 행간과 16px 상단 여백, 얇은 Diff 거터, 그래프 비네팅·좌측 액센트 노드·부드러운 디밍을 사용한다. 전환은 `cubic-bezier(0.22, 1, 0.36, 1)`과 약 200ms로 통일하고 `prefers-reduced-motion`에서는 애니메이션을 끈다. 앱 로고는 유지하고 멤버 표시는 컬러 점으로 단순화한다.

## 완료 검증

```sh
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration
pnpm tsc --noEmit
pnpm build
```

별도로 구형 설정 호환성, 워크트리 롤백 경계, 연속 실패 중단, Steer 전달, 트리아지와 Race 보강 실패 시 패자 보존을 검증한다. 실제 UI는 다크/라이트, Quick Open/Outline, 4개 뷰 간 점프, Live Swarm의 표시를 확인한다.

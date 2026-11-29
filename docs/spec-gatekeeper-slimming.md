# Gatekeeper 슬림화 및 Reconsider 규칙 제거 명세서

## 1. 배경 및 목적

현재 Pineburst의 `gatekeeper` 모듈은 성격이 다른 두 가지 책임을 한데 묶고 있다.

1. **권한·승인 게이트 및 2단계 Reconsider**: `protected_paths`·`action:git_push` 수정/실행 시 사용자 승인을 요구하고, `do_not_mimic`·`frozen_paths` 수정 시 2단계 사유 제출(`Reconsider`)과 `reconsider_max_diff_lines`(기본 40줄) 상한을 안내한다.
2. **허브 레벨 멀티에이전트 조율**: 여러 에이전트·워커가 공유하는 로컬 리소스 동시성 제한(`build:cargo`, `gpu:*`, `budget:*` 세마포어)과 동일 워킹트리 동시 편집 감지(`file:` 리스 + `soft_lock_warning`).

Claude Code, Codex, Cursor 등 각 코딩 에이전트는 이미 자체 파일 수정·명령 실행 승인 게이트키퍼와 샌드박스를 보유하고 있다. 따라서 (1)은 실제 파일시스템을 막지 못하는 협력 방식이면서 이중 승인 피로와 과도한 보수적 제약(특히 `orchestration.rs`에서 일반 파일까지 40줄 제한으로 오독되는 문제)만 유발한다.

본 명세서는 **승인 게이트와 2단계 Reconsider를 제거**하고, **로컬 허브만이 수행할 수 있는 리소스 세마포어와 동시 편집 경고만 남기는 슬림화**를 정의한다.

---

## 2. 변경 범위 요약 (유지 vs. 제거)

| 영역 | 기능 | 결정 | 비고 |
| --- | --- | --- | --- |
| **Gatekeeper** | 공유 리소스 세마포어 (`resource_limits`) | **유지** | `build:cargo`, `gpu:*`, `budget:*` 동시성 제어 |
| **Gatekeeper** | 에이전트 간 리스 충돌 검사 & TTL (`file:`, `dir:`, `port:` 등) | **유지** | `Granted` / `Denied` 2가지 상태로 단순화 |
| **Gatekeeper** | Pulse 기반 동시 편집 경고 (`check_soft_lock_on_pulse`) | **유지** | 타 에이전트가 쓰기 리스를 잡은 파일 편집 시 보드 경고 |
| **Gatekeeper** | `protected_paths` / `git_push` 승인 게이트 | **제거** | 각 에이전트 자체 게이트키퍼에 위임 |
| **Gatekeeper** | 2단계 Reconsider (`do_not_mimic`/`frozen_paths`, `justification`) | **제거** | `pine_brief` 경고 + `lever:arch-guard` 사후 검증으로 대체 |
| **Worktree** | 랜딩 프리플라이트 `protected_paths` 표시 (`worktree.rs`) | **유지** | 차단 게이트가 아닌 UI 경고 정보로 유지 |
| **Librarian** | 2단계 폴더 정리(`TidyPlan`) 승인 체크 | **유지 (분리)** | Gatekeeper 의존 제거, `librarian.tidy_rules` 자체 설정으로 전환 |
| **Architecture Guard** | `reconsider_max_diff_lines` (기본 40줄) | **제거** | `orchestration.rs`·`librarian.rs`·`proactive.rs` 참조 정리 |

---

## 3. 데이터 모델 및 설정 스키마 변경

### 3.1 `.pineburst.json` 하위 호환성 원칙
- Rust `serde::Deserialize` 기본 동작(미지 필드 무시, `deny_unknown_fields` 미사용)을 유지해 기존 `.pineburst.json`에 `require_approval_for`나 `reconsider_max_diff_lines`가 남아 있더라도 파싱 오류 없이 로드되도록 보장한다.
- 새로 저장되는 `.pineburst.json`에서는 제거된 필드를 출력하지 않는다.

### 3.2 `src-tauri/src/models.rs`

1. **`GatekeeperConfig`**
   - 제거: `require_approval_for: Vec<String>` 및 `default_require_approval_for()`
   - 유지: `enabled`, `default_lease_ttl_sec`, `soft_lock_warning`, `protected_paths` (Worktree 랜딩 프리플라이트 경고 및 Tidy 제외 경로 용도), `resource_limits`
2. **`ArchitectureGuardConfig`**
   - 제거: `reconsider_max_diff_lines: u32` 및 `default_reconsider_max_diff()`
   - 유지: `enabled`, `ratchet_diff_only`, `canonical`, `do_not_mimic`, `frozen_paths`, `forbidden_imports`, `max_file_lines_on_growth`
3. **`TidyRulesConfig`**
   - 추가: `#[serde(default = "default_true")] pub require_approval: bool` (`librarian.rs`가 Gatekeeper 없이 자체적으로 2단계 Tidy 승인 여부를 판단)
4. **리스·클레임 모델 슬림화**
   - `ClaimStatus`: `Granted`, `Denied`만 유지 (`GrantedWithConstraints`, `Reconsider`, `PendingApproval` 제거)
   - `ClaimRequest`: `justification` 필드 제거
   - `ClaimResponse`: `prefer_instead`, `reconsider_prompts`, `approval_id` 필드 제거
   - `ResourceLease`: `constrained`, `max_diff_lines` 필드 제거
   - 타입 삭제: `PendingApproval`, `ApprovalDecision`
5. **상태 스냅샷 & 이벤트**
   - `HubStateSnapshot`: `pending_approvals` 필드 제거
   - `HubEvent`: `ApprovalsUpdated(Vec<PendingApproval>)` 배리언트 제거

### 3.3 `src-tauri/src/state.rs`
- `HubState`에서 `pending_approvals`, `approved_once`, `reconsider_history` 필드 및 초기화·스냅샷 직렬화 코드 제거.

---

## 4. 백엔드(Rust) 모듈별 변경 명세

### 4.1 `src-tauri/src/gatekeeper.rs`
- **제거할 함수/구조체**:
  - `list_pending_approvals`, `approval_key_once`, `approval_key_agent`, `is_resource_approved`, `detect_approval_action_kind`, `resolve_approval`
  - `ReconsiderMatch`, `detect_reconsider_match`
- **`claim_resource` 단순화**:
  - `gatekeeper.enabled == false`: 즉시 `ClaimStatus::Granted`로 리스 발급.
  - `gatekeeper.enabled == true`:
    1. 타 에이전트 활성 리스와의 충돌 검사 (`leases_conflict`) → 충돌 시 `ClaimStatus::Denied` (`held_by`, `expires_in_sec`, `reason` 반환)
    2. 동시성 세마포어 검사 (`try_acquire_semaphore`) → 상한 초과 시 `ClaimStatus::Denied`
    3. 동일 에이전트의 기존 리스 갱신 후 `ClaimStatus::Granted` 반환
- **유지할 함수**:
  - `normalize_resource`, `extract_resource_path`, `path_matches_pattern`, `list_resources`, `reap_expired_leases`, `extend_agent_leases`, `try_acquire_semaphore`, `claim_resource`, `release_resource`, `check_soft_lock_on_pulse`

### 4.2 `src-tauri/src/orchestration.rs`
- **5단계 프로토콜 문구 수정 (`render_orchestration_skill`)**:
  - 기존 2단계 `Claim & Reconsider`를 **`Coordinate`**로 변경:
    - 공유 리소스(`build:*`, `gpu:*`)나 동일 워킹트리 공유 파일 편집 시에만 `pine_claim`을 사용하도록 안내.
    - `reconsider_max_diff_lines` 및 "40줄 초과 시 멈추고 범위를 줄이라"는 문구 완전 제거.
  - `format_policies_section`:
    - `reconsider_max_diff_lines` 출력 제거.
    - `Gatekeeper` 섹션에서 `Protected paths (approval gated)`, `Actions requiring approval` 제거하고, `enabled`, `default_lease_ttl_sec`, `soft_lock_warning`, 설정된 `resource_limits`만 표시.
- **5줄 요약 힌트 수정 (`render_hint`)**:
  - `reconsider_diff>40 lines` 제거.
  - `4. Guard: max_growth={} lines, escalation={}` 형태로 단순화 (`do_not_mimic`/`frozen_paths`가 실제로 설정된 경우에만 개수 또는 존재 여부를 덧붙임).

### 4.3 `src-tauri/src/librarian.rs`
- **`build_briefing` (`arch_guard` JSON)**:
  - `"reconsider_max_diff_lines"` 및 중복·오해 유발 별칭 `"max_diff_lines"` 제거.
  - `active_context.leases`에서 `constrained` 필드 제거.
- **`execute_tidy_plan`**:
  - 기존 `cfg.gatekeeper.require_approval_for.iter().any(|r| r == "folder_tidy")` 체크를 `cfg.librarian.tidy_rules.require_approval` 체크로 교체.
- **`audit_project`**:
  - `cfg.gatekeeper.protected_paths` 제외 로직은 그대로 유지하여 설정된 보호 파일이 Tidy 이동 대상에 포함되지 않도록 함.

### 4.4 `src-tauri/src/proactive.rs`
- **`record_edit_and_check_hygiene`**:
  - `reconsider_max_diff_lines` 비교 제거.
  - `mimic_match.is_some() || frozen_match`인 파일을 실제로 편집(`diff_lines > 0`)했을 때 또는 `current_lines > arch_cfg.max_file_lines_on_growth`일 때 위생 경고(`HygieneAlert`)를 띄우도록 단순화.
- **`check_welcome_back`**:
  - `state.pending_approvals` 카운트 항목 제거.

### 4.5 `src-tauri/src/worker_pool.rs`
- **`start_worker_with_leases`**:
  - `claim_resource` 실패 처리에서 `ClaimStatus::PendingApproval` (`CONFIRMATION_REQUIRED`) 및 `ClaimStatus::Reconsider` (`RECONSIDER`) 분기 제거.
  - `ClaimStatus::Denied` 사유(타 에이전트 락 또는 세마포어 초과)만 에러로 반환.
  - 세마포어 리스 생성 시 제거된 `constrained`, `max_diff_lines` 필드 삭제.

### 4.6 `src-tauri/src/mcp.rs`, `src-tauri/src/hub.rs`, `src-tauri/src/lib.rs`
- **`mcp.rs`**:
  - `PineClaimParams`: `justification` 제거, 도구 설명을 *"Claim a resource lease (file, dir, port, build, gpu, budget) for cross-agent conflict and concurrency coordination."*로 수정.
  - `PineResourcesParams`: `include_pending` 제거. `pine_resources` 응답에서 `pending_approvals` 제거.
  - `get_info()` instructions 문구에서 `reconsider gates` 언급 제거.
- **`hub.rs`**:
  - `/api/approvals/{approval_id}/resolve` 라우트 및 `handle_resolve_approval` 핸들러 제거.
- **`lib.rs`**:
  - `resolve_approval` Tauri 커맨드 제거.

### 4.7 `src-tauri/src/worktree.rs`
- 변경 최소화: `gatekeeper.protected_paths`와 `gatekeeper::path_matches_pattern`를 이용한 `protected_files_touched` 프리플라이트 계산 로직은 **그대로 유지**.

---

## 5. 프론트엔드(React / TypeScript) 변경 명세

1. **`src/types/pineburst.ts`**
   - `ArchitectureGuardConfig`: `reconsider_max_diff_lines` 제거.
   - `GatekeeperConfig`: `require_approval_for` 제거.
   - `ClaimStatus`: `"granted" | "denied"`로 축소.
   - `ClaimRequest`, `ClaimResponse`, `ResourceLease`에서 제거된 필드 삭제.
   - `PendingApproval`, `ApprovalDecision` 타입 및 `HubStateSnapshot.pending_approvals`, `HubEvent`의 `approvals_updated` 제거.
2. **`src/lib/api.ts` & `src/store/useHubStore.ts`**
   - `resolveApproval` API 호출 함수 및 스토어 액션, `pendingApprovals` 상태, `approvals_updated` 이벤트 핸들러 제거.
3. **`src/App.tsx` & `src/components/HubSidebar.tsx`**
   - `pendingApprovals`, `onResolveApproval` props 전달 제거.
4. **`src/components/BoardFeed.tsx`**
   - `approval_request` 카드(`ApprovalRequestMetadata`, `parseApprovalRequest`, `resolvedApprovals`, `pendingApprovalIds`) 및 렌더링 블록 제거.
   - `reconsider_audit` 카드(`ReconsiderAuditMetadata`, `parseReconsiderAudit`) 및 렌더링 블록 제거.
   - `lease_conflict` (Soft Lock 경고) 카드와 `tidy_plan` 카드는 그대로 유지.
5. **`src/i18n/locales/{ko,en,ja,zh}.json`**
   - `gatekeeper.reconsiderNotice` 및 승인 전용 미사용 번역 키 정리.

---

## 6. 테스트 및 검증 계획

### 6.1 수정·제거할 기존 테스트
- `src-tauri/src/gatekeeper.rs`:
  - 제거: `reconsider_two_step_protocol_and_audit_card`, `pending_approval_and_approve_once_flow`
  - 유지: `conflict_denied_and_read_sharing`, `soft_lock_warning_emits_board_card_and_extends_leases`, `semaphore_limit_and_ttl_expiry_reaper`
  - 추가: `protected_path_claim_grants_without_approval` (보호 경로를 claim해도 승인 대기로 막히지 않음을 검증), `legacy_config_with_removed_fields_deserializes_cleanly` (구 `.pineburst.json` 호환성 검증)
- `src-tauri/src/config.rs`:
  - `reconsider_max_diff_lines` 단언 제거, 구 필드(`require_approval_for`, `reconsider_max_diff_lines`)가 포함된 JSON 파싱 성공 테스트 추가.
- `src-tauri/src/orchestration.rs`:
  - `render_skill_includes_protocol_workers_levers_policies_and_custom_rules`에서 `Claim & Reconsider` → `Coordinate` 및 `reconsider_max_diff_lines` 미노출 검증.
- `src-tauri/src/hub.rs` / `src-tauri/tests/integration.rs`:
  - 제거된 `/api/approvals/{approval_id}/resolve` 또는 `pending_approvals` 단언 정리.

### 6.2 최종 검증 커맨드
구현 완료 후 아래 5개 검증을 모두 통과해야 한다.

```bash
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo test --manifest-path src-tauri/Cargo.toml --test integration
pnpm tsc --noEmit
pnpm build
```

# 모델 프리셋과 작업 인스턴스 워커 설계

작성일: 2026-11-30
상태: 검토 대기

## 1. 의도

지금은 같은 모델(`opencode-go/deepseek-v4.1-flash#high` 등)을 워커마다 러너 정보까지 통째로 복사해야 한다. 리뷰어용, 구현용, 패스트 티어용으로 워커를 늘릴수록 `.pineburst.json`이 같은 명령으로 중복되고, 모델을 바꿀 때 여러 곳을 고쳐야 한다.

목표는 **모델은 한 번 등록하고, 워커는 필요할 때 만든다**로 바꾸는 것이다. 다만 Pineburst의 Board, 작업 이력, 검증 게이트, 워크트리, 폴백은 전부 워커 id에 묶여 있다. 그래서 "설정에서 워커를 지우고 매번 즉석에서 만든다"가 아니라, **영속 프로필**과 **작업 범위 임시 인스턴스**를 분리한다.

- 모델 프리셋: 러너(CLI/HTTP), 모델 이름, 기본 티어, 모델 패밀리.
- 워커 프로필: 이름 붙은 대기 워커. 모델 프리셋을 참조하고 역할·검증·폴백·워크트리 정책을 가진다.
- 작업 인스턴스: 디스패치/레이스 시점에 모델 프리셋으로 만드는 일회성 워커. 설정에 저장하지 않고, 작업이 끝나면 TTL 뒤 정리한다.

## 2. 현재 구조

- `PineburstConfig.worker_pool.workers: Vec<WorkerConfig>`가 영속 설정이다. `WorkerConfig`에 `runner: WorkerRunnerConfig`가 직접 들어 있다.
- 런타임은 `HubState.workers: DashMap<String, WorkerView>`다. `WorkerView`는 설정 필드에 `status`, `active_job_id`, `last_stream_id`, `total_runs`를 더한 값이다.
- `register_worker`는 id가 비어 있으면 role/display_name으로 `base`, `base-2` 식의 고유 id를 만든다. 같은 id면 기존 항목을 덮어쓴다.
- `dispatch_worker`는 `worker_id` 또는 `auto`/`fast`/`standard`/`heavy`/`reviewer`/`breaker` 셀렉터로 대기 워커를 고른다. 워커 하나는 동시에 작업 하나만 가진다.
- `state.worker_jobs`는 `WorkerJob`을 보관하고 `.pineburst/worker-jobs.json`에 최대 200개를 저장한다. `WorkerJob.worker_id`가 워커를 가리킨다.
- 폴백은 `fallback_worker_id` 체인으로 동작하고 순환을 감지한다. 429/쿼터 소진 시 `Exhausted`로 바꾸고 폴백을 찾는다.
- 시멘틱 그래프 요약기는 `worker_id` 또는 fast/standard 티어로 워커 하나를 고른다. 요약은 작업(job)을 만들지 않고 `invoke_once`로 러너를 직접 호출한다.
- 설정은 워크스페이스별 `.pineburst.json` 하나다. 전역 파일은 `~/.pineburst/projects.json`(프로젝트 목록)과 `hub.json`(포트)뿐이다. 이 설계에서 `~/.pineburst/models.json`을 추가한다.

## 3. 목표

1. 모델 프리셋을 한 번 등록하고 여러 워커 프로필이 참조하게 한다.
2. 디스패치와 레이스에서 모델 프리셋으로 임시 작업 인스턴스를 만들 수 있게 한다.
3. 임시 인스턴스도 Board, 상태, 스트림, 검증, 워크트리, 작업 이력에서 정상 동작하게 한다.
4. 기존 `.pineburst.json`(인라인 러너를 가진 워커)을 그대로 읽는다.
5. 임시 인스턴스 수와 수명을 상한으로 묶어 비용 폭주를 막는다.
6. 시멘틱 그래프 온디맨드 요약이 프로필 없이 모델 프리셋을 직접 쓸 수 있게 한다.

## 4. 비목표

- 부하 기반 오토스케일링. 인스턴스는 요청이 있을 때만 만든다.
- 클라우드 모델 카탈로그/자동 탐색.
- 오케스트레이션 플레이북, 검증 게이트, 워크트리 랜딩 규칙 변경.
- 기존 인라인 워커를 모델 프리셋으로 자동 변환하는 마이그레이션.
- 워크스페이스별로 완전히 독립된 모델 카탈로그. 전역 레지스트리를 기본으로 하고, 워크스페이스 설정은 오버라이드만 한다.

## 5. 안티골

- 임시 인스턴스가 설정 파일에 저장되면 안 된다. Hub를 재시작하면 사라져야 한다.
- 임시 인스턴스가 폴백 체인이나 `auto` 셀렉터에 섞이면 안 된다.
- 인스턴스가 정리된 뒤에도 작업 이력에서 모델과 표시 이름을 잃으면 안 된다.
- 임시 인스턴스가 무제한으로 생성되면 안 된다.
- 이름 있는 프로필의 동작(검증/폴백/워크트리)을 조용히 바꾸면 안 된다.

## 6. 제약

- `.pineburst.json`은 사용자가 직접 편집한다. 새 필드는 모두 선택 사항이어야 한다.
- MCP 도구 스키마는 공개 API다. 기존 필드를 깨지 않고 추가만 한다.
- `WorkerView`는 프론트엔드 타입(`src/types/pineburst.ts`)과 1:1이므로 필드 추가 시 타입도 같이 바꾼다.
- Windows에서 프로세스/워크트리 정리 동작이 같아야 한다.
- 모델 id는 워커 id에 들어가므로 `[a-z0-9][a-z0-9_-]*`만 허용한다.

## 7. 설계

### 7.1 데이터 모델

`WorkerPoolConfig`에 모델 프리셋과 임시 인스턴스 정책을 추가한다.

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPreset {
    pub id: String,                       // "deepseek-high"
    pub display_name: String,
    pub runner: WorkerRunnerConfig,       // CLI 또는 OpenAI-compatible
    #[serde(default)]
    pub default_tier: WorkerTier,         // 기본 Standard
    #[serde(default)]
    pub model_family: Option<String>,     // 비우면 기존 추론 로직 사용
    #[serde(default)]
    pub verify_cmd: Option<String>,       // 프로필/요청에 없을 때 쓰는 기본 검증 명령
    #[serde(default)]
    pub max_verify_retries: u32,          // 기본 0
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EphemeralPolicy {
    #[serde(default = "default_ephemeral_ttl")]
    pub ttl_secs: u64,                    // 900
    #[serde(default = "default_max_ephemeral")]
    pub max_instances: usize,             // 6
    #[serde(default = "default_max_per_model")]
    pub max_per_model: usize,             // 3
}

pub struct WorkerPoolConfig {
    pub enabled: bool,
    pub default_verify_cmd: Option<String>,
    #[serde(default)]
    pub models: Vec<ModelPreset>,
    pub workers: Vec<WorkerConfig>,
    #[serde(default)]
    pub ephemeral: EphemeralPolicy,
}
```

#### 모델 저장 위치와 병합

모델 프리셋은 **전역 레지스트리**에 둔다. 경로는 `~/.pineburst/models.json`이고, 테스트/격리를 위해 `PINEBURST_MODELS_FILE` 환경 변수로 덮어쓸 수 있다(기존 `PINEBURST_PROJECTS_FILE`와 같은 방식).

```json
{
  "models": [
    {
      "id": "deepseek-high",
      "display_name": "DeepSeek 4.1 Flash (High)",
      "runner": { "type": "cli", "command": "opencode", "args": ["run", "-m", "opencode-go/deepseek-v4.1-flash#high", "{{prompt}}"] },
      "default_tier": "standard",
      "model_family": "deepseek",
      "verify_cmd": "cargo test",
      "enabled": true
    }
  ]
}
```

`.pineburst.json`의 `worker_pool.models`는 **워크스페이스 로컬 추가/오버라이드**로 남긴다. 저장소 전용 엔드포인트나 실험 모델을 전역 파일을 건드리지 않고 쓸 수 있다.

병합 규칙:

1. 전역 모델을 먼저 읽고, 같은 id의 워크스페이스 모델이 있으면 워크스페이스가 이긴다.
2. 같은 스코프 안에서 id가 중복되면 뒤 항목이 이기지 않고 설정 오류로 처리한다(경고 후 첫 항목 유지).
3. 삭제는 정의된 스코프에서만 한다. 전역 모델을 지워도 워크스페이스 오버라이드가 있으면 그 프로젝트에서는 계속 보인다.
4. 런타임 스냅샷은 병합 결과를 `ModelView { preset, source: Global | Workspace }`로 내보낸다. UI는 이 `source`로 편집/삭제 대상을 정한다.
5. 전역 모델 삭제 전에 현재 워크스페이스와 `~/.pineburst/projects.json`에 등록된 프로젝트의 `.pineburst.json`을 읽어 `model_id` 참조를 확인한다(§7.11). 프로젝트 경로를 읽을 수 없으면 경고만 남기고 계속한다.

`WorkerConfig`는 러너를 직접 갖거나 모델을 참조한다. 둘 다 있거나 둘 다 없으면 잘못된 설정이다.

```rust
pub struct WorkerConfig {
    // ... 기존 필드 유지
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub runner: Option<WorkerRunnerConfig>, // 기존 JSON은 그대로 파싱됨
}
```

내부 해석 결과는 항상 구체 러너를 가진다.

```rust
pub(crate) struct ResolvedWorker {
    pub profile: WorkerConfig,
    pub runner: WorkerRunnerConfig,
    pub model_id: Option<String>,
}
```

해석 규칙:

1. `model_id`가 있으면 모델 프리셋을 찾아 러너/티어/패밀리를 가져온다.
2. `model_id`가 없고 `runner`가 있으면 기존처럼 인라인 러너를 쓴다.
3. 둘 다 있으면 설정 오류다. v1은 인라인 `runner`를 무시하고 경고만 남기지 말고 **명시적으로 거부**한다.
4. 둘 다 없으면 설정 오류다.
5. `tier`는 워커 값이 우선이고, 비어 있으면 프리셋의 `default_tier`를 쓴다.
6. `model_family`도 워커 값이 우선이고, 없으면 프리셋 값을 쓴다.
7. `verify_cmd`는 워커 값 > 프리셋 값 > `worker_pool.default_verify_cmd` 순서다. `max_verify_retries`도 워커 값이 0이면 프리셋 값을 쓴다.
8. `enabled: false`인 모델은 피커와 목록에서 숨긴다. 그 모델로 새 작업/인스턴스를 만들려 하면 "model disabled"로 거부한다. 이미 실행 중인 인스턴스는 끝까지 간다. 이때 참조 프로필의 설정 자체는 바꾸지 않는다.

`build_worker_view`는 `&[ModelPreset]`을 받아 `Result<WorkerView, String>`을 돌려준다. `state::new`, `sync_workers_from_config`, `register_worker`가 모두 이 함수를 거친다. 로드 중 잘못된 워커는 건너뛰고 `tracing::warn!`을 남긴다. `pine doctor`는 건너뛴 워커 수와 이유를 출력한다. 모델 삭제는 참조 프로필이 있으면 거부하므로(§7.11), 정상 경로에서는 끊긴 참조가 생기지 않는다. 손으로 편집한 설정만 이 경고 경로를 탄다.

### 7.2 런타임 뷰와 작업 기록

`WorkerView`에 출처와 모델을 추가한다.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerOrigin {
    Configured,
    Ephemeral,
}

pub struct WorkerView {
    // ... 기존 필드
    #[serde(default)]
    pub origin: WorkerOrigin,       // 기본 Configured (하위 호환)
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>, // Ephemeral만 사용
}
```

`WorkerJob`에는 인스턴스가 사라진 뒤에도 이력을 그릴 수 있도록 표시 정보를 복사한다.

```rust
pub struct WorkerJob {
    // ... 기존 필드
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub worker_display_name: Option<String>,
}
```

`WorkerPoolSnapshot`에 `models: Vec<ModelPreset>`를 추가한다. `workers`에는 설정 프로필과 살아 있는 임시 인스턴스가 모두 들어가고, `origin`으로 구분한다.

### 7.3 임시 인스턴스 id와 수명주기

id 형식은 `ephemeral:{model_id}:{8 hex}`다. 예: `ephemeral:deepseek-high:4f2a9c1d`.

- 생성: `dispatch_worker` 요청에 `model_id`가 있거나, `race_dispatch`에 `model_ids`가 있으면 모델별로 인스턴스를 만든다.
- 등록: `state.workers`에 `origin: Ephemeral`, `status: Standby`, `expires_at = now + ttl`로 넣는다. 설정에는 저장하지 않는다.
- 실행: 기존 `run_worker_job` 경로를 그대로 탄다. `WorkerView`가 구체 러너를 들고 있으므로 실행 코드는 바뀌지 않는다.
- 종료 후: `active_job_id`를 지우고 `status: Standby`로 돌린다. `expires_at`을 `now + ttl`로 연장한다.
- 정리: 스냅샷 생성 시와 디스패치 시에 sweep한다. 아래 조건을 모두 만족하는 인스턴스만 제거한다.
  - `origin == Ephemeral`
  - `active_job_id.is_none()`
  - `expires_at < now`
  - 연결된 작업이 `Running`, `Verifying`, `awaiting_approval`, `ready_to_land`이 아님
  - 진행 중인 레이스의 후보가 아님(§7.6)
- **TTL 만료 시 워크트리까지 자동 폐기한다.** 순서는 (1) 그 인스턴스가 만든 워크트리/브랜치를 기존 worktree discard 경로로 폐기하고, (2) 성공하면 `state.workers`에서 인스턴스를 제거한다. discard가 실패하면 인스턴스와 워크트리를 남기고 `last_error`에 기록한 뒤 다음 sweep에서 재시도한다.
- 폐기 제외: `active_job_id`가 있음, 작업이 `Running`/`Verifying`/`awaiting_approval`/`ready_to_land`, 진행 중인 레이스의 후보, 디스패치 요청에 `keep_worktree: true`가 있음.
- 랜딩 창은 TTL(기본 900초)이다. 그 안에 랜딩하지 않은 변경은 사라질 수 있다. UI는 만료 카운트다운과 "keep" 버튼을 보여준다.
- `ready_to_land`/`awaiting_approval` 상태는 TTL 카운트다운을 멈추고 사용자 결정을 기다린다. 이 상태에서도 강제 정리 API로 폐기할 수 있다.
- `DispatchWorkerRequest`에 `keep_worktree: Option<bool>`(기본 false)을 추가한다. 작업 단위로 자동 폐기를 끌 수 있다.
- 강제 정리: `cleanup_ephemeral_instance(force: true)` Tauri command와 `pine_cleanup_worker` MCP 도구를 둔다. `active_job_id`가 있거나 레이스 후보면 거부하고, `force`여도 실행 중 작업은 건드리지 않는다. 워크트리 폐기도 같은 discard 경로를 쓴다.
- Hub 재시작: 임시 인스턴스는 저장되지 않으므로 사라진다. 작업 이력은 `WorkerJob.model_id`/`worker_display_name`으로 계속 읽을 수 있다. 없는 워커 id를 참조하는 과거 작업은 UI에서 "expired instance"로 표시한다.
- `sync_workers_from_config`는 `origin == Configured` 항목만 `retain` 대상으로 삼는다. 임시 인스턴스를 설정 동기화가 지우면 안 된다.

### 7.4 디스패치 API

`DispatchWorkerRequest`에 필드를 추가한다.

```rust
pub struct DispatchWorkerRequest {
    pub worker_id: String,                 // 기존
    #[serde(default)]
    pub model_id: Option<String>,          // 새 필드
    #[serde(default)]
    pub keep_worktree: Option<bool>,       // TTL 자동 폐기 opt-out
    // ... 기존 task/verify_cmd/force_worktree/max_diff_lines
}
```

규칙:

- `model_id`가 있으면 `worker_id`는 비어 있거나 `auto`여야 한다. 다른 값이면 400 오류다.
- `model_id`가 없으면 기존 동작 그대로다.
- 임시 인스턴스는 프로필을 참조하지 않는다. `verify_cmd`는 요청 > 모델 프리셋 > `worker_pool.default_verify_cmd` 순서로 정하고, `max_verify_retries`도 같은 순서다. `max_diff_lines`와 `acceptance_criteria`는 요청 값만 쓴다.
- `auto_worktree`는 임시 인스턴스에서 기본 `true`다. 요청의 `force_worktree: false`로만 작업 폴더 직접 수정을 허용한다. git HEAD가 없는 저장소에서는 기존처럼 workspace로 폴백한다.
- 응답의 `worker_id`는 생성된 인스턴스 id다. `DispatchWorkerResponse`에 `model_id`와 `ephemeral: bool`을 추가한다.
- v1은 항상 새 인스턴스를 만든다. 재사용(`reuse`)은 2단계로 미룬다.

MCP:

- `pine_dispatch_worker`에 `model_id` 추가.
- `pine_register_model`, `pine_list_models`, `pine_remove_model` 도구 추가.
- `pine_register_worker`의 `runner`를 선택 사항으로 바꾸고 `model_id`를 추가한다. 기존 호출(runner 포함)은 그대로 동작한다.
- `pine_cleanup_worker` 도구 추가(임시 인스턴스 강제 정리).
- `pine_list_workers`는 기본적으로 `origin == Configured`만 반환하고, `include_ephemeral: true`일 때만 인스턴스를 포함한다.
- `pine_worker_status`는 인스턴스가 살아 있는 동안 기존과 동일하게 동작한다.

Tauri command/HTTP:

- `register_model`, `remove_model`, `list_models` 추가. `register_model`/`remove_model`은 `scope: global|workspace`(기본 global)를 받는다. `list_models`는 병합 결과와 `source`를 반환한다.
- `register_worker`가 `model_id`를 받고 `runner`는 선택 사항이 된다.
- `cleanup_ephemeral_instance` 추가.
- `dispatch_worker` 요청 타입 확장.
- `GET /api/workers`에 `include_ephemeral` 쿼리 추가.

### 7.5 폴백과 자동 선택

- `find_fallback_worker`는 `origin == Configured`만 후보로 본다. 임시 인스턴스는 폴백 대상이 아니다.
- 설정 검증에서 `fallback_worker_id`가 `ephemeral:`로 시작하면 거부한다.
- **암묵적 선택은 전부 Configured만 본다.** `auto`/`fast`/`standard`/`heavy`/`reviewer`/`breaker` 셀렉터, `worker_ids`가 빈 레이스의 자동 선택, `select_breaker_worker`와 `adversarial_gate.breaker_worker_id` 해석, `list_available_workers`, 오케스트레이션 프롬프트에 넣는 워커 목록, 시멘틱 요약기의 기본 해석이 여기 해당한다. 임시 인스턴스는 명시적으로 그 인스턴스 id나 `model_id`를 넘겼을 때만 선택된다.
- 명시적 `worker_ids`에 `ephemeral:` id를 넣는 것은 허용한다. 사용자가 특정 인스턴스를 콕 집은 경우다.
- 임시 인스턴스의 쿼터 소진은 v1에서 폴백 없이 작업 실패로 끝난다. 호출자가 다른 `model_id`로 재시도한다. 모델 프리셋 단위 폴백(`fallback_model_id`)은 2단계다.
- `Exhausted` 상태는 인스턴스에도 적용한다. 살아 있는 동안 `pine_worker_status`에 보인다.

### 7.6 레이스

`RaceDispatchRequest`에 `model_ids: Vec<String>`을 추가한다.

- `worker_ids`와 `model_ids`가 둘 다 비어 있으면 기존 자동 선택을 유지한다(Configured 워커에서 family 중복을 피해 최대 3개).
- 둘 다 비어 있지 않으면 오류다.
- `model_ids`가 있으면 각 모델마다 임시 인스턴스를 하나씩 만든다. 같은 모델을 두 번 넣는 것은 허용하되 최대 레이서 수(3)를 넘기면 오류다.
- `model_ids` 레이스는 시작 전에 각 후보의 `verify_cmd`를 해석한다(요청 > 프리셋 > pool default). 하나라도 없으면 "레이스에는 검증 명령이 필요합니다"로 디스패치 전에 거부한다. `select_race_winner`가 `verified`를 요구하기 때문이다.
- 레이스에 참여한 인스턴스는 승자 선택/랜딩이 끝날 때까지 sweep에서 제외한다. 판정 기준은 "해당 인스턴스가 현재 레이스의 후보이거나, 그 작업이 `awaiting_approval`/`ready_to_land`임"이다. 워크트리 존재 여부는 sweep 조건이 아니다.
- `RaceSelectWinnerRequest.worker_id`는 인스턴스 id를 그대로 받는다. 레이스 후보는 선택 전까지 정리되지 않으므로 v1에서 추가 조회 키는 두지 않는다.

### 7.7 시멘틱 그래프

`SemanticGraphConfig`에 `model_id: Option<String>`을 추가한다.

해석 순서:

1. `worker_id`가 설정 프로필을 가리키면 그대로 쓴다.
2. `worker_id`가 없고 `model_id`가 있으면 프리셋으로 일회성 `WorkerView`를 만든다. 이 뷰는 `state.workers`에 등록하지 않는다. 요약기는 job을 만들지 않고 러너만 호출하므로 수명주기가 필요 없다.
3. 둘 다 없으면 기존처럼 fast/standard **Configured 프로필**을 고른다. 임시 인스턴스는 후보가 아니다.

온디맨드 동작은 이미 구현된 `summarize: true` + `focus_node_id`/`node_ids` 경로를 그대로 쓴다. 기본 빌드는 정적(문서 주석 + 심볼 이름)이고 LLM을 호출하지 않는다.

### 7.8 UI

- Settings → Workers에 Models 섹션을 둔다. 목록, 추가/편집/삭제, "Test" 버튼, 전역/로컬 배지와 스코프 선택. Test는 프리셋으로 임시 뷰를 만들어 기존 `test_worker` 로직을 재사용한다. 이때 `state.workers`에 등록하지 않는다.
- 워커 편집기에서 "Model preset"과 "Inline runner" 중 하나를 고른다. 프리셋을 고르면 러너 입력은 숨기고 `model_id`만 저장한다.
- 사이드바/스냅샷은 `origin`으로 두 그룹을 나눈다. Configured는 기존처럼, Ephemeral은 모델 이름 아래 "instance" 배지와 남은 TTL을 표시한다.
- 디스패치 UI에 "Run with model" 선택을 추가한다. 선택하면 `model_id`로 디스패치한다.
- 모델 삭제는 참조 중인 프로필이 있으면 목록을 보여주고 **항상 거부**한다. 사용자가 프로필을 다른 모델로 바꾸거나 삭제한 뒤에만 지울 수 있다. 강제 삭제 플래그는 두지 않는다. 끊긴 참조를 UI에서 고칠 수 없는 유령 항목으로 남기지 않기 위해서다.
- 모델의 `enabled` 토글로 새 작업만 막을 수 있다. 참조 프로필은 그대로 두되 디스패치 시 "model disabled"로 거부한다.
- 온보딩은 v1에서 기존처럼 인라인 러너 워커를 만든다. "모델 프리셋으로 저장"은 2단계다.

### 7.9 설정 예시

전역 모델은 §7.1의 `~/.pineburst/models.json` 예시를 따른다. 아래는 워크스페이스 `.pineburst.json`의 프로필 예시다. `models`는 로컬 오버라이드가 필요할 때만 넣는다.

```json
"worker_pool": {
  "enabled": true,
  "default_verify_cmd": "cargo test",
  "ephemeral": { "ttl_secs": 900, "max_instances": 8, "max_per_model": 3 },
  "models": [
    {
      "id": "deepseek-high",
      "display_name": "DeepSeek 4.1 Flash (High)",
      "default_tier": "standard",
      "model_family": "deepseek",
      "verify_cmd": "cargo test",
      "runner": {
        "type": "cli",
        "command": "opencode",
        "args": ["run", "-m", "opencode-go/deepseek-v4.1-flash#high", "{{prompt}}"]
      }
    }
  ],
  "workers": [
    {
      "id": "deepseek-reviewer",
      "display_name": "DeepSeek Reviewer",
      "role": "Reviewer",
      "model_id": "deepseek-high",
      "tier": "standard",
      "verify_cmd": "cargo test"
    }
  ]
}
```

기존 형식은 그대로 유효하다.

```json
"workers": [
  {
    "id": "opencode-deepseek",
    "display_name": "OpenCode DeepSeek",
    "role": "Coding",
    "runner": { "type": "cli", "command": "opencode", "args": ["run", "-m", "...", "{{prompt}}"] }
  }
]
```

### 7.10 동시성과 비용 상한

- `max_instances`(전역 8), `max_per_model`(모델당 3)을 넘으면 디스패치를 거부하고 현재 인스턴스 목록을 응답에 넣는다.
- **에이전트 프로세스 동시 실행의 실제 상한은 `max_instances`다.** 현재 `build_concurrency`/빌드 슬롯은 검증 셸과 `run_command`만 잡고 에이전트 러너 실행은 잡지 않는다. 이 스펙은 그 동작을 바꾸지 않는다. 그래서 기본값을 6(전역)/3(모델당)으로 두어 레이스 3개와 일반 작업이 공존할 여지를 남긴다.
- 임시 인스턴스 실행에 별도 세마포어를 추가하지 않는다. 필요하면 2단계에서 모든 워커 작업에 공통 잡 세마포어를 도입한다.
- 인스턴스 생성/정리 이벤트를 `HubEvent::WorkerPoolUpdated`로 내보낸다. 새 이벤트 종류는 만들지 않는다.
- 추정 비용은 기존 `estimate_tier_cost_usd`를 그대로 쓴다. 인스턴스도 티어를 가지므로 레이스 스코어카드가 그대로 동작한다.

### 7.11 오류 처리

- 알 수 없는 `model_id`: 디스패치 거부, 사용 가능한 모델 id 목록 포함.
- `model_id`와 `worker_id` 동시 지정(둘 다 비어 있지 않음): 거부.
- 중복 모델 id 등록: 기존 항목 덮어쓰기 대신 거부한다. 명시적 수정 API를 쓴다.
- 참조 중인 모델 삭제: 거부하고 참조 프로필 목록을 반환한다. 강제 삭제 없음. 전역 모델이면 현재 워크스페이스와 `~/.pineburst/projects.json`에 등록된 프로젝트의 `.pineburst.json`을 읽어 `model_id` 참조를 확인한다. 읽을 수 없는 프로젝트는 경고만 남긴다. 사용자가 프로필을 재배치/삭제하거나 모델을 `enabled: false`로 바꾼 뒤 다시 시도한다.
- `model_id`가 가리키는 모델이 없음(손으로 편집한 설정): 해당 프로필을 건너뛰고 경고, `pine doctor`에 표시.
- 잘못된 워커 설정(둘 다/둘 다 없음): 로드 시 건너뛰고 경고, `register_worker`는 오류.
- 인스턴스 상한 초과: 거부 + 현재 인스턴스 목록.
- TTL 만료 후 상태 조회: 작업 이력은 남고, 워커 뷰는 "expired"로 응답한다.

## 8. 테스트

단위:

- 기존 인라인 러너 설정이 그대로 파싱되고 해석된다.
- `model_id` 워커가 프리셋 러너/티어/패밀리를 상속한다.
- 둘 다/둘 다 없음 설정이 거부된다.
- 모델 id 형식 검증.
- `ephemeral:` 폴백 참조가 거부된다.
- 전역 모델과 워크스페이스 오버라이드가 id 기준으로 병합되고, 워크스페이스가 이긴다.
- 전역 모델 삭제가 현재/등록된 프로젝트의 참조를 찾아 거부한다.
- sweep이 실행 중 작업과 레이스 후보 인스턴스를 남긴다.
- TTL 만료 시 워크트리가 자동 폐기되고, `keep_worktree: true` 작업은 남는다.
- discard 실패 시 인스턴스와 워크트리를 유지하고 다음 sweep에서 재시도한다.
- `auto`, 폴백, 레이스 자동 선택, breaker 선택, `list_available_workers`, 시멘틱 기본 해석이 임시 인스턴스를 고르지 않는다.
- 작업 이력이 인스턴스 정리 후에도 `model_id`/표시 이름을 유지한다.
- `model_ids` 레이스가 검증 명령 없이 시작되면 거부된다.
- `enabled: false` 모델로 디스패치하면 거부되고 기존 인스턴스는 계속 실행된다.
- `worker_ids`/`model_ids`가 둘 다 빈 레이스는 기존 자동 선택을 유지한다.

통합:

- `model_id` 디스패치가 인스턴스를 만들고, `echo` 워커로 작업을 끝내고, TTL 뒤 스냅샷에서 사라진다.
- `model_ids` 레이스가 N개 인스턴스를 만들고 스코어카드를 반환한다.
- 인스턴스 상한 초과가 거부된다.
- Hub 재시작 후 인스턴스는 없고 과거 작업은 남는다.
- 시멘틱 그래프가 `model_id` 프리셋으로 온디맨드 요약한다(모의 HTTP 서버).

프론트엔드:

- `pnpm tsc --noEmit`.
- 모델/프로필/인스턴스 그룹 렌더링 스모크.

## 9. 구현 단계

1. **모델 프리셋과 해석**: `models.rs` 타입, `WorkerConfig.runner` 옵션화, `ResolvedWorker`, `build_worker_view` 시그니처, 설정 로드/검증, 테스트.
2. **프로필 참조**: `register_worker` 검증, `sync_workers_from_config`, `state::new`, `pine doctor` 경고, 예시 설정.
3. **임시 인스턴스**: id 생성, `state.workers` 등록, sweep, 디스패치 `model_id`, 상한, 작업 이력 필드, 테스트.
4. **레이스**: `model_ids`, 인스턴스 pinning, 스코어카드, 테스트.
5. **시멘틱 그래프**: `SemanticGraphConfig.model_id`, 해석 순서, 테스트.
6. **UI/API**: Tauri command, HTTP 라우트, MCP 도구, Models 탭, 디스패치 선택, 타입.
7. **문서**: `README`, `docs/advanced.md`, `.pineburst.example.json`.

## 10. 빌더에게 맡기는 결정

- Models 탭의 정확한 레이아웃과 문구.
- sweep을 스냅샷 시에만 할지, 별도 주기 작업을 둘지.
- 기본 상한/TTL의 미세 조정(현재 6/3/900초).
- 인스턴스 재사용(`reuse`)을 v1에 넣을지 여부. 기본은 항상 새 인스턴스.
- 임시 인스턴스 표시 이름 형식(모델명 + 짧은 id).
- `pine doctor`의 경고 문구와 종료 코드.

## 11. 확정된 결정

- **모델 프리셋은 전역** `~/.pineburst/models.json`에 둔다. `.pineburst.json`의 `models`는 워크스페이스 오버라이드다.
- **TTL 만료 시 워크트리 자동 폐기.** `keep_worktree: true`로 작업 단위 opt-out이 가능하고, discard 실패 시 다음 sweep에서 재시도한다.
- 레이스 승자 선택은 후보 pinning으로 TTL 전에 끝낸다.
- 임시 인스턴스는 Board에서 TTL 동안만 보인다.

나머지는 이 문서에서 결정했다.

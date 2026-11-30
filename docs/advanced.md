# Pineburst 핵심 기능 설정

현재 제품의 동작과 범위는 [통합 명세](pineburst-integrated-spec.md)를 따른다.

- `orchestration`: 실행 규칙, playbooks, 상위 티어 에스컬레이션, 클린 롤백과 연속 실패 한도.
- `architecture_guard`: canonical / do_not_mimic / forbidden_imports 규칙.
- `librarian` / `research`: 코드 카탈로그, Brief, docs/research 노트.
- `semantic_graph.worker_id`: 온디맨드 요약에 사용할 읽기 전용 워커. 기본 빌드는 문서 주석과 심볼 이름만으로 라벨을 만들고 LLM을 호출하지 않는다. `pine_semantic_graph`에 `summarize: true`와 `focus_node_id`(또는 `node_ids`)를 주면 해당 경로만 요약한다. 미지정 시 fast/standard 워커를 자동 선택한다.
- `worker_pool.models`: 전역 `~/.pineburst/models.json`의 모델 프리셋과 워크스페이스 오버라이드. `model_id`로 프로필이 참조한다.
- `worker_pool.ephemeral`: 모델 디스패치로 만드는 임시 인스턴스의 TTL(기본 900초), 전역/모델당 상한(기본 6/3). TTL 만료 시 워크트리까지 폐기하며 `keep_worktree`로 작업 단위 예외를 둔다.
- `gatekeeper.protected_paths`: 사전 경고할 경로. `build_concurrency`는 프로세스 시작 시 검증 동시 실행 슬롯 수를 정하며 기본값은 1이다. 수동 리스 API는 없다.
- `levers`: 버튼형 검증 커맨드 정의.

CLI 링크·에이전트 연결·핵심 토글·en/ko·테마·복사 기본값은 Settings에서, 자동 감지 워커의 역할·티어·폴백·검증 명령은 Workers에서 설정한다. 에이전트 커서 추적은 Hub의 Follow/Pin 하나로 제어한다.

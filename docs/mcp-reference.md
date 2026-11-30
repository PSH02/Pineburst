# MCP reference

Pineburst는 오케스트레이션과 코드 구조 이해를 위한 31개 도구를 제공한다. 기본 24개, 선택 기능 7개다.

| 도구 | 활성화 |
|---|---|
| `pine_open` | 기본 |
| `pine_graph` | hooks 또는 Librarian |
| `pine_semantic_graph` | Semantic Graph |
| `pine_semantic_graph_save_labels` | Semantic Graph |
| `pine_board_post` | 기본 |
| `pine_board_read` | 기본 |
| `pine_list_workers` | 기본 |
| `pine_list_models` | 기본 |
| `pine_register_model` | 기본 |
| `pine_remove_model` | 기본 |
| `pine_cleanup_worker` | 기본 |
| `pine_register_worker` | 기본 |
| `pine_remove_worker` | 기본 |
| `pine_toggle_worker` | 기본 |
| `pine_dispatch_worker` | 기본 |
| `pine_worktree_preflight` | 기본 |
| `pine_worktree_land` | 기본 |
| `pine_worktree_discard` | 기본 |
| `pine_worker_status` | 기본 |
| `pine_run_lever` | 기본 |
| `pine_catalog` | Librarian |
| `pine_brief` | Librarian |
| `pine_research_save` | Librarian |
| `pine_research_list` | Librarian |
| `pine_ensure_branch` | 기본 |
| `pine_race_dispatch` | 기본 |
| `pine_adversarial_verify` | 기본 |
| `pine_decision_card` | 기본 |
| `pine_orchestrate_run` | 기본 |
| `pine_orchestrate_status` | 기본 |
| `pine_orchestrate_resume` | 기본 |

## 실행과 중간 개입

`pine_orchestrate_run`으로 실행하고 `pine_orchestrate_status`로 확인한다. `pine_orchestrate_resume`은 approve/retry/escalate/cancel 및 실행 중 steer를 지원한다. steer에는 `run_id`, `target_subtask_id`, `instruction`이 필요하다. 실패 한도에 도달하면 awaiting_approval에서 멈추고 검증 실패를 approve로 우회하지 않는다. Land/Discard는 기존 confirmed:true 승인 경계를 따른다.

## 문맥과 리소스

리소스는 `pine://catalog`, `pine://orchestration`, `pine://orchestration/playbooks`이다. `ui://` HTML 리소스와 범용 위젯 도구는 제공하지 않는다. 선택 기능을 끈 도구는 목록에서 제외되며 직접 호출하면 기존 disabled 모듈 응답을 돌려준다.

설치는 `pine setup --agent auto --hooks`, 점검은 `pine doctor`를 사용한다. 검증 커맨드 레버는 `.pineburst.json`의 `levers`에 정의하고 `pine_run_lever`로 실행한다. 설정과 전체 동작은 [통합 명세](pineburst-integrated-spec.md)를 따른다.

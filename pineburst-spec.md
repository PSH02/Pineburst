# Pineburst 기능 명세서

## 1. 개요 및 아키텍처

**Pineburst**(CLI: `pine`)는 무거운 IDE 없이 여러 AI 코딩 에이전트(클로드 코드, 코덱스 등)의 탐색·수정 현황을 실시간으로 관측하고, 필요한 코드·심볼 그래프·실행 UI만 즉석에서 띄워 쓰는 Tauri v2 기반 경량 워크벤치입니다.

- **단일 바이너리 허브**: Tauri 앱의 Rust 백엔드가 로컬 허브 데몬(`127.0.0.1`)을 내장해 MCP 서버, `/pulse` 훅 수신, 명령 실행, 파일 감시를 중앙에서 처리합니다.
- **이중 MCP 연결**: Streamable HTTP(`/mcp`)를 기본 지원하며, `stdio`만 지원하는 에이전트는 `pine --mcp-stdio --agent <name>` 프록시 모드로 연결합니다. 허브가 꺼져 있으면 프록시가 GUI 앱을 자동 기동합니다.
- **세션 격리 및 설정**: MCP `clientInfo`, 작업 경로(CWD), `--agent` 태그로 에이전트별 상태를 격리하며, 프로젝트별 위젯 프리셋과 훅 설정은 `.pineburst.json`에 저장합니다.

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
| **Hub** | 다중 에이전트 세션 관리 | 클로드 코드·코덱스 등 동시 연결, 에이전트별 색상 배지 부여, Follow(자동 추적) / Pin(화면 고정) 모드 전환 |
| **Pulse** | 실시간 읽기·수정 추적 | 에이전트 훅(`PreToolUse`/`PostToolUse`)으로 읽기·수정 라인을 실시간 수신해 색상 커서 표시, `notify` 파일 감시로 Diff 하이라이트 보완 |
| **Branch** | 심볼 참조·호출 캔버스 | 로컬 LSP(`references`, `callHierarchy`) 및 Tree-sitter로 연결 관계 추출, Dagre/ELK 자동 레이아웃 적용, 기본 깊이 1~2단계 제한 및 노드 클릭 시 코드 뷰어 점프 |
| **Burst** | 슬롯 기반 동적 UI 패널 | 에이전트가 현재 맥락에 맞는 빌드·테스트 버튼 및 입력 폼을 선언적 JSON(기본) 또는 MCP Apps(`ui://`) 샌드박스로 렌더링, `.pineburst.json` 프리셋 저장 지원 |
| **Stream** | 명령 실행 및 로그 드로어 | Burst 버튼 클릭 시 `tokio::process`로 셸 명령 실행 및 표준 출력 스트리밍, 파괴적 명령 실행 전 확인 창 필수 |

## 3. MCP 도구 및 훅 인터페이스

- **`pine_open(path, start_line, end_line, title?, note?, focus?)`**: 메인 코드 뷰어에 지정한 파일과 라인 범위를 열고 하이라이트 및 인라인 설명을 표시합니다.
- **`pine_branch(path, symbol_name, depth?)`**: 특정 함수나 클래스를 중심으로 **Branch** 심볼 그래프 캔버스를 열어 참조·호출 관계를 시각화합니다.
- **`pine_burst(widget_id, scope, title, components)`**: 우측 **Burst** 패널에 버튼, 체크박스, 입력 폼 등을 생성·갱신합니다. `scope`는 `agent`(세션 격리)와 `global`(공통 툴바)을 지원합니다.
- **`pine_clear_burst(widget_id)`**: 작업이 끝난 동적 위젯을 제거합니다.
- **`POST /pulse`**: 에이전트 훅이 `{ agent_id, action: "read" | "edit", path, start_line, end_line }`를 전송해 토큰 소모 없이 실시간 **Pulse** 커서를 갱신합니다.

## 4. UI 슬롯 레이아웃 규칙

자유 배치 캔버스의 혼잡함을 피하기 위해 화면을 4개의 고정 슬롯으로 구성합니다.

- **좌측 (Hub)**: 연결된 에이전트 탭, 실시간 상태 배지(`Reading` / `Editing` / `Idle`), 최근 열어본 코드 히스토리를 표시합니다.
- **중앙 (Code View & Branch)**: 읽기 전용 코드 뷰어(Pulse 커서 및 Diff 표시)와 **Branch** 심볼 캔버스를 탭 전환 또는 좌우 분할로 제공합니다.
- **우측 (Burst)**: 에이전트가 생성한 동적 컨트롤 위젯을 표시하며, 활성 위젯이 없을 때는 접어둘 수 있습니다.
- **하단 (Stream)**: 실행 중인 빌드·테스트 명령의 실시간 로그와 성공/실패 결과를 명령별 탭으로 분리해 보여줍니다.

## 5. 기술 스택 및 구현 로드맵

- **백엔드**: Tauri v2, Rust (`axum`, `rmcp`, `tokio`, `dashmap`, `notify`)
- **프론트엔드**: React (TypeScript), CodeMirror 6 (읽기 전용), React Flow + Dagre/ELK

1. **1단계 (Hub + 코드 뷰어)**: Tauri v2에 `axum`·`rmcp` 허브와 `pine --mcp-stdio` 프록시를 구현하고, `pine_open`과 **Hub**의 Follow/Pin 모드를 완성합니다.
2. **2단계 (Pulse + Burst + Stream)**: `POST /pulse` 훅 수신 및 `notify` Diff 추적, 선언적 JSON 기반 **Burst** 렌더러, **Stream** 명령 실행기를 추가합니다.
3. **3단계 (Branch + 확장)**: 로컬 LSP·Tree-sitter 연동을 통해 **Branch** 심볼 그래프 캔버스를 구현하고, `.pineburst.json` 프리셋 저장과 MCP Apps(`ui://`) 샌드박스 확장을 마무리합니다.

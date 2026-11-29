use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures::StreamExt;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command as TokioCommand;
use uuid::Uuid;

struct TestEnv {
    root: PathBuf,
    hub_file: PathBuf,
}

impl TestEnv {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("pineburst-int-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create temp workspace");
        let hub_file = root.join(".test-hub.json");
        Self { root, hub_file }
    }

    fn write_file(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&path, content).expect("write test file");
        path
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct ChildGuard {
    child: Child,
}

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self { child }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn pine_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pine")
}

async fn spawn_headless_hub(env: &TestEnv) -> (ChildGuard, u16, reqwest::Client) {
    spawn_headless_hub_with_opts(env, &env.root, None, false).await
}

async fn spawn_headless_hub_isolated(
    env: &TestEnv,
    workspace: &Path,
    projects_file: &Path,
    allow_tmp: bool,
) -> (ChildGuard, u16, reqwest::Client) {
    spawn_headless_hub_with_opts(env, workspace, Some(projects_file), allow_tmp).await
}

async fn spawn_headless_hub_with_opts(
    env: &TestEnv,
    workspace: &Path,
    projects_file: Option<&Path>,
    allow_tmp: bool,
) -> (ChildGuard, u16, reqwest::Client) {
    let port = free_port();
    let mut cmd = Command::new(pine_bin());
    cmd.arg("--headless")
        .arg("--port")
        .arg(port.to_string())
        .arg("--workspace")
        .arg(workspace)
        .env("PINEBURST_NO_AUTOLAUNCH", "1")
        .env("PINEBURST_HUB_FILE", &env.hub_file);
    if let Some(pf) = projects_file {
        cmd.env("PINEBURST_PROJECTS_FILE", pf);
    }
    if allow_tmp {
        cmd.env("PINEBURST_ALLOW_TMP_PROJECTS", "1");
    } else {
        cmd.env_remove("PINEBURST_ALLOW_TMP_PROJECTS");
    }
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pine --headless");

    let guard = ChildGuard::new(child);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("build reqwest client");

    let health_url = format!("http://127.0.0.1:{port}/health");
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Ok(resp) = client.get(&health_url).send().await {
            if resp.status().is_success() {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for pine --headless on port {port}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    (guard, port, client)
}

fn parse_sse_first_json(body: &str) -> Value {
    for block in body.split("\n\n") {
        let mut data_lines = Vec::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("data:") {
                let trimmed = rest.strip_prefix(' ').unwrap_or(rest);
                if !trimmed.is_empty() {
                    data_lines.push(trimmed);
                }
            }
        }
        if !data_lines.is_empty() {
            let joined = data_lines.join("\n");
            return serde_json::from_str(&joined).expect("valid JSON in SSE data");
        }
    }
    serde_json::from_str(body).expect("valid JSON body")
}

async fn mcp_post(
    client: &reqwest::Client,
    url: &str,
    agent: &str,
    cwd: &Path,
    session_id: Option<&str>,
    payload: Value,
) -> (reqwest::StatusCode, Option<String>, Option<Value>) {
    let mut req = client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .header("X-Pineburst-Agent", agent)
        .header("X-Pineburst-Cwd", cwd.to_string_lossy().as_ref())
        .json(&payload);
    if let Some(sid) = session_id {
        req = req.header("Mcp-Session-Id", sid);
    }

    let resp = req.send().await.expect("send MCP POST");
    let status = resp.status();
    let sid = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let is_sse = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("text/event-stream"));
    let text = resp.text().await.expect("read MCP response body");
    let json_body = if text.trim().is_empty() {
        None
    } else if is_sse {
        Some(parse_sse_first_json(&text))
    } else {
        Some(serde_json::from_str(&text).expect("parse MCP JSON response"))
    };
    (status, sid, json_body)
}

async fn open_sse_stream(
    client: &reqwest::Client,
    base: &str,
) -> tokio::sync::mpsc::UnboundedReceiver<Value> {
    let sse_client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("build SSE client");
    let resp = sse_client
        .get(format!("{base}/api/events"))
        .header(ACCEPT, "text/event-stream")
        .send()
        .await
        .expect("connect /api/events");
    assert!(resp.status().is_success(), "/api/events must return 200");

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut data_lines: Vec<String> = Vec::new();
        while let Some(chunk_res) = stream.next().await {
            let Ok(bytes) = chunk_res else { break };
            buf.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(pos) = buf.find('\n') {
                let mut line = buf[..pos].to_string();
                buf.drain(..=pos);
                if line.ends_with('\r') {
                    line.pop();
                }
                if line.is_empty() {
                    if !data_lines.is_empty() {
                        let raw = data_lines.join("\n");
                        data_lines.clear();
                        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                            let _ = tx.send(val);
                        }
                    }
                } else if let Some(rest) = line.strip_prefix("data:") {
                    let trimmed = rest.strip_prefix(' ').unwrap_or(rest);
                    if !trimmed.is_empty() {
                        data_lines.push(trimmed.to_string());
                    }
                }
            }
        }
    });
    // Allow subscription registration on server side before triggering mutations
    tokio::time::sleep(Duration::from_millis(80)).await;
    let _ = client;
    rx
}

async fn collect_sse_until<F>(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Value>,
    timeout_dur: Duration,
    mut done: F,
) -> Vec<Value>
where
    F: FnMut(&[Value]) -> bool,
{
    let mut events = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout_dur;
    while !done(&events) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(ev)) => events.push(ev),
            Ok(None) | Err(_) => break,
        }
    }
    events
}

#[tokio::test]
async fn headless_health_pulse_sse_and_snapshot() {
    let env = TestEnv::new("health_pulse");
    env.write_file(
        "src/main.rs",
        "fn main() {\n    let x = 1;\n    let y = x + 2;\n    println!(\"{y}\");\n}\n",
    );

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");

    // 1. GET /health
    let health: Value = client
        .get(format!("{base}/health"))
        .send()
        .await
        .expect("GET /health")
        .json()
        .await
        .expect("parse health json");
    assert_eq!(health["ok"], true);
    assert_eq!(health["port"], port);

    // 2. Subscribe to /api/events SSE stream
    let mut sse_rx = open_sse_stream(&client, &base).await;

    // 3. POST /pulse with action = read
    let read_pulse: Value = client
        .post(format!("{base}/pulse"))
        .json(&json!({
            "agent_id": "claude-code",
            "agent_name": "claude-code",
            "action": "read",
            "path": "src/main.rs",
            "start_line": 1,
            "end_line": 3
        }))
        .send()
        .await
        .expect("POST /pulse read")
        .json()
        .await
        .expect("parse pulse response");
    assert_eq!(read_pulse["agent_id"], "claude-code");
    assert_eq!(read_pulse["action"], "read");

    let snap_read: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .expect("GET /api/snapshot")
        .json()
        .await
        .expect("parse snapshot");
    let agents = snap_read["agents"].as_array().expect("agents array");
    let claude = agents
        .iter()
        .find(|a| a["id"] == "claude-code")
        .expect("claude-code session in snapshot");
    assert_eq!(claude["status"], "reading");
    assert_eq!(claude["active_file"], "src/main.rs");
    let pulses = snap_read["pulses"].as_array().expect("pulses array");
    assert!(pulses
        .iter()
        .any(|p| p["agent_id"] == "claude-code" && p["action"] == "read" && p["start_line"] == 1));

    // 4. POST /pulse with action = edit
    let edit_pulse: Value = client
        .post(format!("{base}/pulse"))
        .json(&json!({
            "agent_id": "claude-code",
            "action": "edit",
            "path": "src/main.rs",
            "start_line": 2,
            "end_line": 4
        }))
        .send()
        .await
        .expect("POST /pulse edit")
        .json()
        .await
        .expect("parse pulse edit response");
    assert_eq!(edit_pulse["action"], "edit");

    let snap_edit: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .expect("GET /api/snapshot")
        .json()
        .await
        .expect("parse snapshot");
    let claude_edit = snap_edit["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "claude-code")
        .unwrap();
    assert_eq!(claude_edit["status"], "editing");
    assert!(snap_edit["pulses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["agent_id"] == "claude-code" && p["action"] == "edit" && p["start_line"] == 2));

    // Verify SSE emitted both reading and editing agent/pulse events
    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(5), |evs| {
        let has_read = evs
            .iter()
            .any(|e| e["type"] == "pulse_updated" && e["payload"]["action"] == "read");
        let has_edit = evs
            .iter()
            .any(|e| e["type"] == "pulse_updated" && e["payload"]["action"] == "edit");
        let has_reading_agent = evs
            .iter()
            .any(|e| e["type"] == "agent_updated" && e["payload"]["status"] == "reading");
        let has_editing_agent = evs
            .iter()
            .any(|e| e["type"] == "agent_updated" && e["payload"]["status"] == "editing");
        has_read && has_edit && has_reading_agent && has_editing_agent
    })
    .await;

    assert!(
        events
            .iter()
            .any(|e| e["type"] == "agent_updated" && e["payload"]["status"] == "reading"),
        "expected SSE agent_updated reading in {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "agent_updated" && e["payload"]["status"] == "editing"),
        "expected SSE agent_updated editing in {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "pulse_updated" && e["payload"]["action"] == "edit"),
        "expected SSE pulse_updated edit in {events:?}"
    );
}

#[tokio::test]
async fn headless_streamable_http_mcp_tools_branch_and_ui_resources() {
    let env = TestEnv::new("mcp_http");
    // Disable local LSP auto-detect by pointing .rs/.ts to nonexistent commands so branch tests
    // deterministically exercise the real Tree-sitter extractor against our fixture files.
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "lsp": {
                "rs": { "command": "pineburst-nonexistent-lsp", "args": [] },
                "ts": { "command": "pineburst-nonexistent-lsp", "args": [] }
            }
        }))
        .unwrap(),
    );
    env.write_file(
        "src/lib.rs",
        r#"mod helper;
use helper::{callee_fn, ConfigStruct};

pub fn caller_fn(cfg: &ConfigStruct) -> i32 {
    target_fn(cfg)
}

pub fn target_fn(cfg: &ConfigStruct) -> i32 {
    callee_fn(cfg.limit)
}
"#,
    );
    env.write_file(
        "src/helper.rs",
        r#"pub struct ConfigStruct {
    pub limit: i32,
}

pub fn callee_fn(x: i32) -> i32 {
    leaf_fn(x) + 1
}

pub fn leaf_fn(x: i32) -> i32 {
    x * 2
}
"#,
    );
    env.write_file(
        "src/app.ts",
        r#"export interface AppConfig {
    retries: number;
}

export function helperStep(cfg: AppConfig): number {
    return cfg.retries + 1;
}

export function runApp(cfg: AppConfig): number {
    return helperStep(cfg);
}

export function mainEntry(): number {
    return runApp({ retries: 2 });
}
"#,
    );

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    // Initialize MCP Streamable HTTP session
    let (st, sid, init_res) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let sid = sid.expect("Mcp-Session-Id header");
    assert!(init_res.expect("init result")["result"]["capabilities"]["tools"].is_object());

    let (st, _, _) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::ACCEPTED);

    // 1. pine_open
    let (st, _, open_res) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_open",
                "arguments": {
                    "path": "src/lib.rs",
                    "start_line": 4,
                    "end_line": 6,
                    "title": "Caller function",
                    "note": "Invokes target_fn"
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_ne!(open_res.unwrap()["result"]["isError"], true);

    let snap: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snap["active_location"]["path"], "src/lib.rs");
    assert_eq!(snap["active_location"]["title"], "Caller function");
    assert!(snap["notes"]["src/lib.rs"].as_array().unwrap().len() == 1);

    // 2. pine_branch (Rust depth 1 vs depth > 2 clamping)
    let (st, _, branch_d1) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "pine_branch",
                "arguments": {
                    "path": "src/lib.rs",
                    "symbol_name": "target_fn",
                    "depth": 1
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let d1_text = branch_d1.unwrap()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let d1_json: Value = serde_json::from_str(&d1_text).unwrap();
    assert_eq!(d1_json["ok"], true);
    assert_eq!(d1_json["depth"], 1);
    let d1_labels: Vec<&str> = d1_json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["label"].as_str())
        .collect();
    assert!(d1_labels.contains(&"target_fn"));
    assert!(d1_labels.contains(&"caller_fn"));
    assert!(d1_labels.contains(&"callee_fn"));
    assert!(!d1_labels.contains(&"leaf_fn"), "depth 1 must not reach leaf_fn");
    assert!(!d1_json["edges"].as_array().unwrap().is_empty());

    // Depth 5 should clamp to 2 and include leaf_fn
    let (st, _, branch_d5) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "pine_branch",
                "arguments": {
                    "path": "src/lib.rs",
                    "symbol_name": "target_fn",
                    "depth": 5
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let d5_text = branch_d5.unwrap()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let d5_json: Value = serde_json::from_str(&d5_text).unwrap();
    assert_eq!(d5_json["depth"], 2, "depth > 2 must clamp to 2");
    let d5_labels: Vec<&str> = d5_json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["label"].as_str())
        .collect();
    assert!(d5_labels.contains(&"leaf_fn"), "depth 2 should include leaf_fn");

    // TypeScript fixture pine_branch
    let (st, _, branch_ts) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "pine_branch",
                "arguments": {
                    "path": "src/app.ts",
                    "symbol_name": "runApp",
                    "depth": 1
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let ts_text = branch_ts.unwrap()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let ts_json: Value = serde_json::from_str(&ts_text).unwrap();
    let ts_labels: Vec<&str> = ts_json["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["label"].as_str())
        .collect();
    assert!(ts_labels.contains(&"runApp"));
    assert!(ts_labels.contains(&"helperStep"));
    assert!(ts_labels.contains(&"mainEntry"));
    assert!(!ts_json["edges"].as_array().unwrap().is_empty());

    // 3. pine_burst + ui:// resource listing & reading
    let (st, _, burst_res) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "pine_burst",
                "arguments": {
                    "widget_id": "inspector",
                    "scope": "agent",
                    "title": "Inspector Panel",
                    "components": [
                        { "type": "input", "id": "target", "label": "Target", "default_value": "debug" },
                        { "type": "button", "id": "run", "label": "Run", "command": "echo {{target}}" }
                    ],
                    "ui_uri": "ui://pineburst/inspector",
                    "ui_html": "<!doctype html><html><body>Inspector App</body></html>"
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_ne!(burst_res.unwrap()["result"]["isError"], true);

    let (st, _, res_list) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "resources/list",
            "params": {}
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let resources = res_list.unwrap()["result"]["resources"]
        .as_array()
        .unwrap()
        .clone();
    assert!(resources
        .iter()
        .any(|r| r["uri"] == "ui://pineburst/inspector" && r["mimeType"] == "text/html;profile=mcp-app"));

    let (st, _, res_read) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "resources/read",
            "params": { "uri": "ui://pineburst/inspector" }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let read_contents = &res_read.unwrap()["result"]["contents"][0];
    assert_eq!(
        read_contents["text"],
        "<!doctype html><html><body>Inspector App</body></html>"
    );

    // 4. pine_clear_burst
    let (st, _, clear_res) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "pine_clear_burst",
                "arguments": { "widget_id": "inspector" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let clear_text = clear_res.unwrap()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    let clear_json: Value = serde_json::from_str(&clear_text).unwrap();
    assert_eq!(clear_json["removed"], true);

    let snap_after: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snap_after["widgets"].as_array().unwrap().is_empty());
}

async fn drive_stdio_agent(
    agent: &str,
    port: u16,
    workspace: &Path,
    hub_file: &Path,
    requests: Vec<Value>,
) -> Vec<Value> {
    let mut child = TokioCommand::new(pine_bin())
        .arg("--mcp-stdio")
        .arg("--agent")
        .arg(agent)
        .arg("--port")
        .arg(port.to_string())
        .arg("--cwd")
        .arg(workspace)
        .env("PINEBURST_NO_AUTOLAUNCH", "1")
        .env("PINEBURST_HUB_FILE", hub_file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pine --mcp-stdio");

    let mut stdin = child.stdin.take().expect("stdio stdin");
    let stdout = child.stdout.take().expect("stdio stdout");

    let expected_ids: Vec<i64> = requests
        .iter()
        .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
        .collect();

    let mut reader = BufReader::new(stdout).lines();

    for req in requests {
        let is_init = req.get("method").and_then(|v| v.as_str()) == Some("initialize");
        let line = serde_json::to_string(&req).unwrap();
        stdin.write_all(line.as_bytes()).await.unwrap();
        stdin.write_all(b"\n").await.unwrap();
        stdin.flush().await.unwrap();

        // Wait for initialize response before sending notifications/initialized
        if is_init {
            let init_line = tokio::time::timeout(Duration::from_secs(10), reader.next_line())
                .await
                .expect("timeout reading initialize response")
                .expect("read stdout")
                .expect("stdout EOF during initialize");
            let val: Value = serde_json::from_str(&init_line)
                .expect("stdout during --mcp-stdio must be valid JSON-RPC");
            assert_eq!(val["jsonrpc"], "2.0");
            assert_eq!(val["id"], req["id"]);
        }
    }

    // Collect remaining expected responses while stdin is open, verifying every stdout line is valid JSON-RPC
    let mut responses = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    // Count how many non-init IDs remain
    let remaining_expected = expected_ids.len().saturating_sub(1);
    while responses.len() < remaining_expected {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            panic!(
                "agent {agent} timed out waiting for {} JSON-RPC responses (got {:?})",
                remaining_expected, responses
            );
        }
        match tokio::time::timeout(rem, reader.next_line()).await {
            Ok(Ok(Some(line))) => {
                if line.trim().is_empty() {
                    continue;
                }
                let val: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
                    panic!("stdout line for {agent} is not valid JSON ({e}): {line:?}")
                });
                assert_eq!(
                    val["jsonrpc"], "2.0",
                    "stdout line must be JSON-RPC 2.0: {line}"
                );
                if val.get("id").is_some() {
                    responses.push(val);
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(e)) => panic!("stdout read error for {agent}: {e}"),
            Err(_) => panic!("timeout reading stdout for {agent}"),
        }
    }

    // Close stdin and drain any remaining stdout lines to ensure zero log pollution on shutdown
    drop(stdin);
    while let Ok(Ok(Some(line))) =
        tokio::time::timeout(Duration::from_secs(2), reader.next_line()).await
    {
        if line.trim().is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
            panic!("trailing stdout line for {agent} is not valid JSON ({e}): {line:?}")
        });
        assert_eq!(val["jsonrpc"], "2.0");
    }

    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("wait for stdio proxy exit")
        .expect("wait status");
    assert!(
        status.success(),
        "pine --mcp-stdio ({agent}) exited with non-zero status: {status}"
    );

    responses
}

#[tokio::test]
async fn concurrent_mcp_stdio_subprocesses_isolation_and_clean_stdout() {
    let env = TestEnv::new("mcp_stdio");
    env.write_file(
        "src/alpha.rs",
        "pub fn alpha() {\n    println!(\"alpha\");\n}\n",
    );
    env.write_file(
        "src/beta.rs",
        "pub fn beta() {\n    println!(\"beta\");\n}\n",
    );

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");

    let claude_reqs = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claude-code-cli", "version": "1.0.0" }
            }
        }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_open",
                "arguments": {
                    "path": "src/alpha.rs",
                    "start_line": 1,
                    "end_line": 3,
                    "title": "Alpha"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "pine_burst",
                "arguments": {
                    "widget_id": "runner",
                    "scope": "agent",
                    "title": "Claude Runner",
                    "components": [{ "type": "badge", "id": "b1", "label": "claude" }]
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "pine_burst",
                "arguments": {
                    "widget_id": "shared-bar",
                    "scope": "global",
                    "title": "Global Toolbar",
                    "components": [{ "type": "button", "id": "ok", "label": "Ping", "command": "echo pong" }]
                }
            }
        }),
    ];

    let codex_reqs = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "codex-cli", "version": "1.0.0" }
            }
        }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_open",
                "arguments": {
                    "path": "src/beta.rs",
                    "start_line": 1,
                    "end_line": 3,
                    "title": "Beta"
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "pine_burst",
                "arguments": {
                    "widget_id": "runner",
                    "scope": "agent",
                    "title": "Codex Runner",
                    "components": [{ "type": "badge", "id": "b1", "label": "codex" }]
                }
            }
        }),
    ];

    let (claude_resps, codex_resps) = tokio::join!(
        drive_stdio_agent("claude-code", port, &env.root, &env.hub_file, claude_reqs),
        drive_stdio_agent("codex", port, &env.root, &env.hub_file, codex_reqs),
    );

    assert_eq!(claude_resps.len(), 3);
    assert_eq!(codex_resps.len(), 2);
    for r in claude_resps.iter().chain(codex_resps.iter()) {
        assert!(r.get("error").is_none(), "unexpected JSON-RPC error: {r}");
    }

    let snap: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .expect("GET /api/snapshot")
        .json()
        .await
        .expect("parse snapshot");

    let agents = snap["agents"].as_array().unwrap();
    let claude = agents
        .iter()
        .find(|a| a["id"] == "claude-code")
        .expect("claude-code agent session");
    let codex = agents
        .iter()
        .find(|a| a["id"] == "codex")
        .expect("codex agent session");
    assert_ne!(
        claude["color"], codex["color"],
        "claude-code and codex must have distinct colors"
    );

    let widgets = snap["widgets"].as_array().unwrap();
    let claude_widget = widgets
        .iter()
        .find(|w| w["widget_id"] == "claude-code::runner")
        .expect("claude-code::runner isolated widget");
    assert_eq!(claude_widget["scope"], "agent");
    assert_eq!(claude_widget["agent_id"], "claude-code");
    assert_eq!(claude_widget["title"], "Claude Runner");

    let codex_widget = widgets
        .iter()
        .find(|w| w["widget_id"] == "codex::runner")
        .expect("codex::runner isolated widget");
    assert_eq!(codex_widget["scope"], "agent");
    assert_eq!(codex_widget["agent_id"], "codex");
    assert_eq!(codex_widget["title"], "Codex Runner");

    let global_widget = widgets
        .iter()
        .find(|w| w["widget_id"] == "shared-bar")
        .expect("global shared-bar widget");
    assert_eq!(global_widget["scope"], "global");
    assert!(global_widget["agent_id"].is_null());
}

#[tokio::test]
async fn notify_watcher_and_diff_engine_on_disk_modification() {
    let env = TestEnv::new("watcher_diff");
    let watched_path = env.write_file("watched.rs", "line1\nline2\nline3\nline4\n");

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");

    // Open/read watched.rs so baseline is captured
    let initial: Value = client
        .get(format!("{base}/api/file?path=watched.rs"))
        .send()
        .await
        .expect("GET /api/file initial")
        .json()
        .await
        .expect("parse file payload");
    assert_eq!(initial["diffs"].as_array().unwrap().len(), 0);

    // Give FSEvents/kqueue watcher a brief moment to settle, then subscribe to SSE
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut sse_rx = open_sse_stream(&client, &base).await;

    // Modify file on disk to produce Modified (line 2), Deleted (line 3), and Added (line 4/5)
    fs::write(&watched_path, "line1\nline2_modified\nline4\nline5_added\n")
        .expect("modify watched.rs on disk");

    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(10), |evs| {
        evs.iter().any(|e| {
            e["type"] == "file_diff_updated" && e["payload"]["path"] == "watched.rs"
        })
    })
    .await;

    assert!(
        events
            .iter()
            .any(|e| e["type"] == "file_diff_updated" && e["payload"]["path"] == "watched.rs"),
        "expected file_diff_updated SSE event for watched.rs, got {events:?}"
    );

    let updated: Value = client
        .get(format!("{base}/api/file?path=watched.rs"))
        .send()
        .await
        .expect("GET /api/file updated")
        .json()
        .await
        .expect("parse updated file payload");
    let diffs = updated["diffs"].as_array().expect("diffs array");
    let kinds: Vec<&str> = diffs
        .iter()
        .filter_map(|d| d["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"modified"), "expected modified diff in {diffs:?}");
    assert!(kinds.contains(&"deleted"), "expected deleted diff in {diffs:?}");
    assert!(kinds.contains(&"added"), "expected added diff in {diffs:?}");
}

#[tokio::test]
async fn run_command_streaming_destructive_gating_and_presets() {
    let env = TestEnv::new("run_presets");
    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");

    // 1. Normal command streams stream_started, stream_chunk, stream_finished with exit code 0
    let mut sse_rx = open_sse_stream(&client, &base).await;

    let run_resp = client
        .post(format!("{base}/api/run"))
        .json(&json!({
            "label": "Echo check",
            "command": "echo hello-pineburst"
        }))
        .send()
        .await
        .expect("POST /api/run normal");
    assert_eq!(run_resp.status(), reqwest::StatusCode::OK);
    let run_json: Value = run_resp.json().await.unwrap();
    let run_id = run_json["run_id"].as_str().unwrap().to_string();

    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(5), |evs| {
        let has_start = evs
            .iter()
            .any(|e| e["type"] == "stream_started" && e["payload"]["run_id"] == run_id);
        let has_chunk = evs.iter().any(|e| {
            e["type"] == "stream_chunk"
                && e["payload"]["run_id"] == run_id
                && e["payload"]["line"]
                    .as_str()
                    .is_some_and(|l| l.contains("hello-pineburst"))
        });
        let has_finish = evs.iter().any(|e| {
            e["type"] == "stream_finished"
                && e["payload"]["run_id"] == run_id
                && e["payload"]["exit_code"] == 0
        });
        has_start && has_chunk && has_finish
    })
    .await;

    assert!(
        events
            .iter()
            .any(|e| e["type"] == "stream_started" && e["payload"]["run_id"] == run_id),
        "missing stream_started in {events:?}"
    );
    assert!(
        events.iter().any(|e| {
            e["type"] == "stream_chunk"
                && e["payload"]["run_id"] == run_id
                && e["payload"]["line"]
                    .as_str()
                    .is_some_and(|l| l.contains("hello-pineburst"))
        }),
        "missing stream_chunk hello-pineburst in {events:?}"
    );
    assert!(
        events.iter().any(|e| {
            e["type"] == "stream_finished"
                && e["payload"]["run_id"] == run_id
                && e["payload"]["status"] == "success"
                && e["payload"]["exit_code"] == 0
        }),
        "missing stream_finished exit_code 0 in {events:?}"
    );

    // 2. Destructive commands without confirmed: true must return 409 and MUST NOT spawn
    let marker_a = env.root.join("must_not_spawn_pattern.txt");
    let cmd_a = format!("touch {} && rm -rf /tmp/nonexistent-test", marker_a.display());
    let resp_a = client
        .post(format!("{base}/api/run"))
        .json(&json!({ "command": cmd_a }))
        .send()
        .await
        .expect("POST /api/run destructive pattern");
    assert_eq!(resp_a.status(), reqwest::StatusCode::CONFLICT);
    let err_a: Value = resp_a.json().await.unwrap();
    assert_eq!(err_a["requires_confirmation"], true);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !marker_a.exists(),
        "destructive pattern command must not have spawned"
    );

    let marker_b = env.root.join("must_not_spawn_flag.txt");
    let cmd_b = format!("touch {}", marker_b.display());
    let resp_b = client
        .post(format!("{base}/api/run"))
        .json(&json!({
            "command": cmd_b,
            "destructive": true,
            "confirmed": false
        }))
        .send()
        .await
        .expect("POST /api/run destructive flag");
    assert_eq!(resp_b.status(), reqwest::StatusCode::CONFLICT);
    let err_b: Value = resp_b.json().await.unwrap();
    assert_eq!(err_b["requires_confirmation"], true);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !marker_b.exists(),
        "destructive=true command without confirmed=true must not have spawned"
    );

    // 3. Preset save / apply / delete writes and updates .pineburst.json cleanly
    let cfg_path = env.root.join(".pineburst.json");
    let save_resp = client
        .post(format!("{base}/api/presets"))
        .json(&json!({
            "name": "Build & Test",
            "widget": {
                "widget_id": "preset-src",
                "scope": "global",
                "agent_id": null,
                "agent_name": null,
                "title": "Build & Test",
                "components": [
                    { "type": "button", "id": "test", "label": "Echo", "command": "echo preset-ok" }
                ],
                "ui_uri": null,
                "ui_html": null,
                "updated_at": chrono::Utc::now()
            }
        }))
        .send()
        .await
        .expect("POST /api/presets");
    assert_eq!(save_resp.status(), reqwest::StatusCode::OK);
    let saved_cfg: Value = save_resp.json().await.unwrap();
    let preset_id = saved_cfg["presets"][0]["id"]
        .as_str()
        .expect("saved preset id")
        .to_string();

    assert!(cfg_path.exists(), ".pineburst.json must be written on preset save");
    let disk_after_save: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert_eq!(disk_after_save["presets"].as_array().unwrap().len(), 1);
    assert_eq!(disk_after_save["presets"][0]["name"], "Build & Test");

    // Apply preset -> creates active widget in HubState
    let apply_resp = client
        .post(format!("{base}/api/presets/{preset_id}/apply"))
        .send()
        .await
        .expect("POST /api/presets/{id}/apply");
    assert_eq!(apply_resp.status(), reqwest::StatusCode::OK);
    let applied_widget: Value = apply_resp.json().await.unwrap();
    assert_eq!(applied_widget["widget_id"], format!("preset:{preset_id}"));

    let snap: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snap["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["widget_id"] == format!("preset:{preset_id}")));

    // Delete preset -> updates .pineburst.json cleanly
    let del_resp = client
        .delete(format!("{base}/api/presets/{preset_id}"))
        .send()
        .await
        .expect("DELETE /api/presets/{id}");
    assert_eq!(del_resp.status(), reqwest::StatusCode::OK);
    let after_del_cfg: Value = del_resp.json().await.unwrap();
    assert!(after_del_cfg["presets"].as_array().unwrap().is_empty());

    let disk_after_del: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
    assert!(disk_after_del["presets"].as_array().unwrap().is_empty());
}

fn run_git(cwd: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run git command");
    assert!(
        out.status.success(),
        "git {:?} in {} failed: {}",
        args,
        cwd.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
async fn shared_board_mcp_rest_mentions_normalization_and_sse() {
    let env = TestEnv::new("board_collab");
    let lib_abs = env.write_file("src/lib.rs", "pub fn shared() -> i32 { 1 }\n");

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    let mut sse_rx = open_sse_stream(&client, &base).await;

    // Initialize claude-code and codex MCP sessions
    let (st, sid_claude_opt, _) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let sid_claude = sid_claude_opt.expect("claude session id");
    let (st, _, _) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid_claude),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::ACCEPTED);

    let (st, sid_codex_opt, _) = mcp_post(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "codex", "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let sid_codex = sid_codex_opt.expect("codex session id");
    let (st, _, _) = mcp_post(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        Some(&sid_codex),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::ACCEPTED);

    // 1. claude-code posts via MCP with @codex and an absolute related_path
    let (st, _, post1) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid_claude),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_board_post",
                "arguments": {
                    "content": "Hey @codex please review this file",
                    "related_path": lib_abs.to_string_lossy()
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let p1_val: Value = serde_json::from_str(
        post1.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(p1_val["ok"], true);
    assert_eq!(p1_val["message"]["id"], 1);
    assert_eq!(p1_val["message"]["related_path"], "src/lib.rs");
    assert!(!p1_val["message"]["from_agent_avatar"].as_str().unwrap().is_empty());

    // 2. claude-code posts via MCP with to_agent="codex" and "./src/lib.rs"
    let (st, _, post2) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid_claude),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "pine_board_post",
                "arguments": {
                    "to_agent": "codex",
                    "content": "Direct follow-up without body mention",
                    "related_path": "./src/lib.rs"
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let p2_val: Value = serde_json::from_str(
        post2.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(p2_val["message"]["id"], 2);
    assert_eq!(p2_val["message"]["related_path"], "src/lib.rs");

    // 3. claude-code broadcasts @all via MCP
    let (st, _, _) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid_claude),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "pine_board_post",
                "arguments": {
                    "content": "Heads up @all, baseline is ready"
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);

    // 4. gemini posts to claude-code via REST POST /api/board
    let rest_post: Value = client
        .post(format!("{base}/api/board"))
        .json(&json!({
            "from_agent": "gemini",
            "to_agent": "claude-code",
            "content": "Looks good @claude-code",
            "related_path": "src/lib.rs"
        }))
        .send()
        .await
        .expect("POST /api/board")
        .json()
        .await
        .expect("parse POST /api/board");
    assert_eq!(rest_post["id"], 4);
    assert_eq!(rest_post["from_agent"], "gemini");
    assert_eq!(rest_post["related_path"], "src/lib.rs");

    // Verify codex pine_board_read (mention_only=true, no since_id -> ids 1, 2, 3)
    let (st, _, codex_read_all) = mcp_post(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        Some(&sid_codex),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_board_read",
                "arguments": { "mention_only": true }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let cra_val: Value = serde_json::from_str(
        codex_read_all.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let cra_ids: Vec<u64> = cra_val["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_u64().unwrap())
        .collect();
    assert_eq!(cra_ids, vec![1, 2, 3]);

    // Verify codex pine_board_read with since_id=1 and mention_only=true -> ids 2, 3
    let (st, _, codex_read_since) = mcp_post(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        Some(&sid_codex),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "pine_board_read",
                "arguments": { "since_id": 1, "mention_only": true }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let crs_val: Value = serde_json::from_str(
        codex_read_since.unwrap()["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let crs_ids: Vec<u64> = crs_val["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_u64().unwrap())
        .collect();
    assert_eq!(crs_ids, vec![2, 3]);

    // Verify REST GET /api/board filtering
    let rest_all: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rest_all.len(), 4);

    let rest_claude_mentions: Vec<Value> = client
        .get(format!("{base}/api/board?agent_id=claude-code&mention_only=true&since_id=2"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rcm_ids: Vec<u64> = rest_claude_mentions
        .iter()
        .map(|m| m["id"].as_u64().unwrap())
        .collect();
    assert_eq!(rcm_ids, vec![3, 4]);

    // Verify SSE emitted board_posted events for all 4 messages
    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(5), |evs| {
        let board_ids: Vec<u64> = evs
            .iter()
            .filter(|e| e["type"] == "board_posted")
            .filter_map(|e| e["payload"]["id"].as_u64())
            .collect();
        [1, 2, 3, 4].iter().all(|id| board_ids.contains(id))
    })
    .await;
    let board_events: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "board_posted")
        .collect();
    assert_eq!(board_events.len(), 4, "expected 4 board_posted SSE events: {events:?}");
}

#[tokio::test]
async fn activity_trajectory_chronological_filtering_and_sse() {
    let env = TestEnv::new("trajectory");
    env.write_file(
        "src/alpha.rs",
        "pub fn alpha_one() {}\npub fn alpha_two() {}\npub fn alpha_three() {}\n",
    );
    env.write_file(
        "src/beta.rs",
        "pub fn beta_one() {}\npub fn beta_two() {}\npub fn beta_three() {}\n",
    );

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    let mut sse_rx = open_sse_stream(&client, &base).await;

    // 1. POST /pulse (read)
    let r_pulse = client
        .post(format!("{base}/pulse"))
        .json(&json!({
            "agent_id": "claude-code",
            "action": "read",
            "path": "src/alpha.rs",
            "start_line": 1,
            "end_line": 2
        }))
        .send()
        .await
        .expect("POST /pulse read");
    assert_eq!(r_pulse.status(), reqwest::StatusCode::OK);

    // 2. POST /pulse (edit)
    let e_pulse = client
        .post(format!("{base}/pulse"))
        .json(&json!({
            "agent_id": "codex",
            "action": "edit",
            "path": "src/beta.rs",
            "start_line": 2,
            "end_line": 3
        }))
        .send()
        .await
        .expect("POST /pulse edit");
    assert_eq!(e_pulse.status(), reqwest::StatusCode::OK);

    // 3. pine_open via MCP
    let (st, sid_opt, _) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claude-code", "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    let sid = sid_opt.unwrap();
    let _ = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;

    let (st, _, open_res) = mcp_post(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        Some(&sid),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "pine_open",
                "arguments": {
                    "path": "src/alpha.rs",
                    "start_line": 2,
                    "end_line": 3,
                    "title": "Inspect alpha_two"
                }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert_ne!(open_res.unwrap()["result"]["isError"], true);

    // Verify GET /api/trajectory chronological order
    let all_traj: Vec<Value> = client
        .get(format!("{base}/api/trajectory"))
        .send()
        .await
        .expect("GET /api/trajectory")
        .json()
        .await
        .unwrap();
    assert_eq!(all_traj.len(), 3);
    assert_eq!(all_traj[0]["id"], 1);
    assert_eq!(all_traj[0]["agent_id"], "claude-code");
    assert_eq!(all_traj[0]["kind"], "read");
    assert_eq!(all_traj[0]["path"], "src/alpha.rs");
    assert_eq!(all_traj[1]["id"], 2);
    assert_eq!(all_traj[1]["agent_id"], "codex");
    assert_eq!(all_traj[1]["kind"], "edit");
    assert_eq!(all_traj[1]["path"], "src/beta.rs");
    assert_eq!(all_traj[2]["id"], 3);
    assert_eq!(all_traj[2]["agent_id"], "claude-code");
    assert_eq!(all_traj[2]["kind"], "open");
    assert_eq!(all_traj[2]["title"], "Inspect alpha_two");

    // Verify ?agent_id= filtering
    let claude_traj: Vec<Value> = client
        .get(format!("{base}/api/trajectory?agent_id=claude-code"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(claude_traj.len(), 2);
    assert_eq!(claude_traj[0]["kind"], "read");
    assert_eq!(claude_traj[1]["kind"], "open");

    let codex_traj: Vec<Value> = client
        .get(format!("{base}/api/trajectory?agent_id=codex"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(codex_traj.len(), 1);
    assert_eq!(codex_traj[0]["kind"], "edit");

    // Verify SSE trajectory_recorded events
    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(5), |evs| {
        let kinds: Vec<&str> = evs
            .iter()
            .filter(|e| e["type"] == "trajectory_recorded")
            .filter_map(|e| e["payload"]["kind"].as_str())
            .collect();
        kinds.contains(&"read") && kinds.contains(&"edit") && kinds.contains(&"open")
    })
    .await;
    let traj_events: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "trajectory_recorded")
        .collect();
    assert_eq!(traj_events.len(), 3, "expected 3 trajectory_recorded SSE events: {events:?}");
}

#[tokio::test]
async fn git_worktree_awareness_and_per_worktree_diff_isolation() {
    let base_env = TestEnv::new("git_worktrees");
    let main_repo = base_env.root.join("main-repo");
    let wt_alpha = base_env.root.join("wt-alpha");
    let wt_beta = base_env.root.join("wt-beta");
    fs::create_dir_all(main_repo.join("src")).expect("create main repo src");

    run_git(&main_repo, &["init", "-b", "main"]);
    run_git(&main_repo, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&main_repo, &["config", "user.name", "Pineburst Test"]);
    fs::write(
        main_repo.join("src/lib.rs"),
        "pub fn value() -> i32 {\n    1\n}\n",
    )
    .expect("write initial src/lib.rs");
    run_git(&main_repo, &["add", "src/lib.rs"]);
    run_git(&main_repo, &["commit", "-m", "initial commit"]);

    run_git(
        &main_repo,
        &["worktree", "add", "-b", "feat/alpha", wt_alpha.to_str().unwrap()],
    );
    run_git(
        &main_repo,
        &["worktree", "add", "-b", "feat/beta", wt_beta.to_str().unwrap()],
    );

    // Edit the SAME relative path differently in wt-alpha and wt-beta
    fs::write(
        wt_alpha.join("src/lib.rs"),
        "pub fn value() -> i32 {\n    101\n}\n// alpha extra line\n",
    )
    .expect("modify wt-alpha src/lib.rs");
    fs::write(
        wt_beta.join("src/lib.rs"),
        "// beta header line\npub fn value() -> i32 {\n    202\n}\n",
    )
    .expect("modify wt-beta src/lib.rs");

    // Spawn headless hub pointing at main_repo
    let port = free_port();
    let child = Command::new(pine_bin())
        .arg("--headless")
        .arg("--port")
        .arg(port.to_string())
        .arg("--workspace")
        .arg(&main_repo)
        .env("PINEBURST_NO_AUTOLAUNCH", "1")
        .env("PINEBURST_HUB_FILE", &base_env.hub_file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pine --headless");
    let _guard = ChildGuard::new(child);

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let base_url = format!("http://127.0.0.1:{port}");
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if let Ok(resp) = client.get(format!("{base_url}/health")).send().await {
            if resp.status().is_success() {
                break;
            }
        }
        assert!(Instant::now() < deadline, "hub health timeout");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let wt_alpha_canon = wt_alpha.canonicalize().unwrap();
    let wt_beta_canon = wt_beta.canonicalize().unwrap();

    // Send POST /pulse from agent-alpha (cwd=wt-alpha) and agent-beta (cwd=wt-beta)
    let p_alpha: Value = client
        .post(format!("{base_url}/pulse"))
        .json(&json!({
            "agent_id": "agent-alpha",
            "cwd": wt_alpha_canon.to_string_lossy(),
            "action": "edit",
            "path": "src/lib.rs",
            "start_line": 2
        }))
        .send()
        .await
        .expect("pulse alpha")
        .json()
        .await
        .unwrap();
    assert_eq!(p_alpha["branch_name"], "feat/alpha");

    let p_beta: Value = client
        .post(format!("{base_url}/pulse"))
        .json(&json!({
            "agent_id": "agent-beta",
            "cwd": wt_beta_canon.to_string_lossy(),
            "action": "edit",
            "path": "src/lib.rs",
            "start_line": 3
        }))
        .send()
        .await
        .expect("pulse beta")
        .json()
        .await
        .unwrap();
    assert_eq!(p_beta["branch_name"], "feat/beta");

    // Verify /api/snapshot reports distinct branch_name, worktree_path, is_worktree=true, avatar
    let snap: Value = client
        .get(format!("{base_url}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let agents = snap["agents"].as_array().unwrap();
    let alpha_agent = agents.iter().find(|a| a["id"] == "agent-alpha").unwrap();
    let beta_agent = agents.iter().find(|a| a["id"] == "agent-beta").unwrap();

    assert_eq!(alpha_agent["branch_name"], "feat/alpha");
    assert_eq!(
        alpha_agent["worktree_path"],
        wt_alpha_canon.to_string_lossy().as_ref()
    );
    assert_eq!(alpha_agent["is_worktree"], true);
    assert!(!alpha_agent["avatar"].as_str().unwrap().is_empty());

    assert_eq!(beta_agent["branch_name"], "feat/beta");
    assert_eq!(
        beta_agent["worktree_path"],
        wt_beta_canon.to_string_lossy().as_ref()
    );
    assert_eq!(beta_agent["is_worktree"], true);
    assert!(!beta_agent["avatar"].as_str().unwrap().is_empty());

    // Verify isolated file content & LineDiffs per agent without collision
    let file_alpha: Value = client
        .get(format!("{base_url}/api/file?path=src/lib.rs&agent_id=agent-alpha"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(file_alpha["content"].as_str().unwrap().contains("101"));
    assert!(file_alpha["content"].as_str().unwrap().contains("alpha extra line"));
    assert!(!file_alpha["content"].as_str().unwrap().contains("202"));
    assert_eq!(file_alpha["branch_name"], "feat/alpha");
    let alpha_diffs = file_alpha["diffs"].as_array().unwrap();
    assert!(
        alpha_diffs.iter().any(|d| d["line"] == 2 && d["kind"] == "modified"),
        "expected line 2 modified in wt-alpha diffs: {alpha_diffs:?}"
    );
    assert!(
        alpha_diffs.iter().any(|d| d["line"] == 4 && d["kind"] == "added"),
        "expected line 4 added in wt-alpha diffs: {alpha_diffs:?}"
    );

    let file_beta: Value = client
        .get(format!("{base_url}/api/file?path=src/lib.rs&agent_id=agent-beta"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(file_beta["content"].as_str().unwrap().contains("202"));
    assert!(file_beta["content"].as_str().unwrap().contains("beta header line"));
    assert!(!file_beta["content"].as_str().unwrap().contains("101"));
    assert_eq!(file_beta["branch_name"], "feat/beta");
    let beta_diffs = file_beta["diffs"].as_array().unwrap();
    assert!(
        beta_diffs.iter().any(|d| d["line"] == 1 && d["kind"] == "added"),
        "expected line 1 added in wt-beta diffs: {beta_diffs:?}"
    );
    assert!(
        beta_diffs.iter().any(|d| d["line"] == 3 && d["kind"] == "modified"),
        "expected line 3 modified in wt-beta diffs: {beta_diffs:?}"
    );

    // Main workspace remains untouched with zero diffs
    let file_main: Value = client
        .get(format!("{base_url}/api/file?path=src/lib.rs"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(file_main["content"].as_str().unwrap().contains("    1\n"));
    assert!(file_main["diffs"].as_array().unwrap().is_empty());
}

async fn init_mcp_session(
    client: &reqwest::Client,
    mcp_url: &str,
    agent: &str,
    cwd: &Path,
) -> String {
    let (st, sid_opt, init_res) = mcp_post(
        client,
        mcp_url,
        agent,
        cwd,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": agent, "version": "1.0.0" }
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    assert!(init_res.expect("init result")["result"]["capabilities"]["tools"].is_object());
    let sid = sid_opt.expect("Mcp-Session-Id header");
    let (st, _, _) = mcp_post(
        client,
        mcp_url,
        agent,
        cwd,
        Some(&sid),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::ACCEPTED);
    sid
}

async fn call_mcp_tool(
    client: &reqwest::Client,
    mcp_url: &str,
    agent: &str,
    cwd: &Path,
    sid: &str,
    id: i64,
    name: &str,
    arguments: Value,
) -> Value {
    let (st, _, resp_opt) = mcp_post(
        client,
        mcp_url,
        agent,
        cwd,
        Some(sid),
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK, "MCP tool {name} HTTP status");
    let resp = resp_opt.expect("MCP tool response JSON");
    assert_ne!(
        resp["result"]["isError"], true,
        "MCP tool {name} returned error: {resp}"
    );
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("MCP tool text content");
    serde_json::from_str(text).expect("parse MCP tool JSON content")
}

async fn spawn_mock_openai_server() -> (u16, tokio::task::JoinHandle<()>) {
    use axum::{
        Json as AxumJson, Router,
        body::Body,
        http::{StatusCode, header},
        response::Response,
        routing::post,
    };

    async fn chat_completions(AxumJson(body): AxumJson<Value>) -> Response {
        let model = body["model"].as_str().unwrap_or("");
        if model == "quota-fail-model" {
            let err_json = serde_json::to_string(&json!({
                "error": {
                    "code": "insufficient_quota",
                    "message": "You exceeded your current quota, please check your plan and billing details."
                }
            }))
            .unwrap();
            return Response::builder()
                .status(StatusCode::TOO_MANY_REQUESTS)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(err_json))
                .unwrap();
        }

        let user_msg = body["messages"]
            .as_array()
            .and_then(|msgs| msgs.last())
            .and_then(|m| m["content"].as_str())
            .unwrap_or("ok");

        let chunk_1 = if model == "ok-fallback-model" {
            "Fallback ".to_string()
        } else {
            "OpenAI ".to_string()
        };
        let chunk_2 = if model == "ok-fallback-model" {
            "succeeded!".to_string()
        } else {
            format!("echo: {user_msg}")
        };

        let sse_payload = format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({ "choices": [{ "delta": { "content": chunk_1 } }] }),
            json!({ "choices": [{ "delta": { "content": chunk_2 } }] }),
        );
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from(sse_payload))
            .unwrap()
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock OpenAI listener");
    let port = listener.local_addr().expect("mock OpenAI addr").port();
    let app = Router::new().route("/v1/chat/completions", post(chat_completions));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (port, handle)
}

#[tokio::test]
async fn worker_pool_mcp_tools_persistence_hot_reload_and_dispatch() {
    let env = TestEnv::new("worker_pool_mcp");
    let (oai_port, oai_handle) = spawn_mock_openai_server().await;
    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;
    let mut sse_rx = open_sse_stream(&client, &base).await;

    // 1. Register both a CLI worker and an OpenAI-compatible worker via pine_register_worker
    let reg_cli = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "cli-echo",
            "display_name": "CLI Echo",
            "role": "Shell Runner",
            "fruit_icon": "orange",
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", "sleep 0.25; echo \"cli-ok:{{prompt}}\"; echo \"file={{file}}\""]
            }
        }),
    )
    .await;
    assert_eq!(reg_cli["ok"], true);
    assert_eq!(reg_cli["worker"]["id"], "cli-echo");
    assert_eq!(reg_cli["worker"]["status"], "standby");

    let reg_oai = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_register_worker",
        json!({
            "id": "oai-helper",
            "display_name": "OAI Helper",
            "role": "API Reviewer",
            "fruit_icon": "peach",
            "runner": {
                "type": "openai_compatible",
                "base_url": format!("http://127.0.0.1:{oai_port}/v1"),
                "model": "mock-gpt",
                "system_prompt": "Be brief"
            }
        }),
    )
    .await;
    assert_eq!(reg_oai["ok"], true);
    assert_eq!(reg_oai["worker"]["id"], "oai-helper");
    assert_eq!(reg_oai["worker"]["status"], "standby");

    // Verify saved to .pineburst.json on disk
    let config_path = env.root.join(".pineburst.json");
    let cfg_raw = fs::read_to_string(&config_path).expect("read .pineburst.json");
    let mut cfg_json: Value = serde_json::from_str(&cfg_raw).expect("parse .pineburst.json");
    let disk_workers = cfg_json["worker_pool"]["workers"].as_array().unwrap();
    assert_eq!(disk_workers.len(), 2);
    assert!(disk_workers.iter().any(|w| w["id"] == "cli-echo"));
    assert!(disk_workers.iter().any(|w| w["id"] == "oai-helper"));

    // 2. Modify .pineburst.json directly on disk and verify notify hot-reloads the worker pool
    tokio::time::sleep(Duration::from_millis(300)).await;
    cfg_json["worker_pool"]["workers"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "hot-reloaded-worker",
            "display_name": "Hot Reloaded",
            "role": "Watcher Check",
            "fruit_icon": "lemon",
            "enabled": true,
            "auto_worktree": false,
            "runner": {
                "type": "cli",
                "command": "/bin/echo",
                "args": ["hot-reload-ok"]
            }
        }));
    fs::write(&config_path, serde_json::to_string_pretty(&cfg_json).unwrap())
        .expect("update .pineburst.json on disk");

    let hot_events = collect_sse_until(&mut sse_rx, Duration::from_secs(10), |evs| {
        evs.iter().any(|e| {
            e["type"] == "worker_pool_updated"
                && e["payload"]["workers"]
                    .as_array()
                    .is_some_and(|ws| ws.iter().any(|w| w["id"] == "hot-reloaded-worker"))
        })
    })
    .await;
    assert!(
        hot_events.iter().any(|e| {
            e["type"] == "worker_pool_updated"
                && e["payload"]["workers"]
                    .as_array()
                    .is_some_and(|ws| ws.iter().any(|w| w["id"] == "hot-reloaded-worker"))
        }),
        "expected notify hot-reload worker_pool_updated event, got {hot_events:?}"
    );

    // 3. pine_list_workers(include_disabled) + pine_toggle_worker (individual & master switch)
    let toggle_single = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine_toggle_worker",
        json!({ "id": "hot-reloaded-worker", "enabled": false }),
    )
    .await;
    assert_eq!(toggle_single["ok"], true);

    let list_enabled_only = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        5,
        "pine_list_workers",
        json!({ "include_disabled": false }),
    )
    .await;
    assert_eq!(list_enabled_only["pool_enabled"], true);
    let enabled_ids: Vec<&str> = list_enabled_only["workers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["id"].as_str())
        .collect();
    assert_eq!(enabled_ids.len(), 2);
    assert!(!enabled_ids.contains(&"hot-reloaded-worker"));

    let list_all = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        6,
        "pine_list_workers",
        json!({ "include_disabled": true }),
    )
    .await;
    assert_eq!(list_all["count"], 3);

    // Toggle master switch off then back on
    let master_off = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        7,
        "pine_toggle_worker",
        json!({ "enabled": false }),
    )
    .await;
    assert_eq!(master_off["worker_pool"]["enabled"], false);
    assert!(master_off["worker_pool"]["workers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|w| w["status"] == "disabled"));

    let master_on = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        8,
        "pine_toggle_worker",
        json!({ "enabled": true }),
    )
    .await;
    assert_eq!(master_on["worker_pool"]["enabled"], true);

    // 4. pine_dispatch_worker with wait_for_result: true (OpenAI Compatible worker)
    let sync_dispatch = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        9,
        "pine_dispatch_worker",
        json!({
            "worker_id": "oai-helper",
            "task": "Review sync path",
            "related_path": "src/lib.rs",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(sync_dispatch["ok"], true);
    assert_eq!(sync_dispatch["status"], "done");
    let oai_stream_id = sync_dispatch["stream_run_id"]
        .as_str()
        .expect("stream_run_id")
        .to_string();
    assert!(
        sync_dispatch["summary"]
            .as_str()
            .unwrap()
            .contains("OpenAI echo:"),
        "unexpected summary: {sync_dispatch}"
    );

    // 5. pine_dispatch_worker with wait_for_result: false + pine_worker_status(job_id) (CLI worker)
    let async_dispatch = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        10,
        "pine_dispatch_worker",
        json!({
            "worker_id": "cli-echo",
            "task": "Run async echo",
            "related_path": "src/main.rs",
            "wait_for_result": false
        }),
    )
    .await;
    assert_eq!(async_dispatch["ok"], true);
    assert_eq!(async_dispatch["status"], "running");
    let job_id = async_dispatch["job_id"]
        .as_str()
        .expect("async job_id")
        .to_string();
    let cli_stream_id = async_dispatch["stream_run_id"]
        .as_str()
        .expect("cli stream_run_id")
        .to_string();

    let mut final_job = Value::Null;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let status_res = call_mcp_tool(
            &client,
            &mcp_url,
            "claude-code",
            &env.root,
            &sid,
            11,
            "pine_worker_status",
            json!({ "job_id": job_id }),
        )
        .await;
        if status_res["job"]["status"] == "done" {
            final_job = status_res["job"].clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert_eq!(final_job["status"], "done", "job did not finish in time");
    assert!(final_job["summary"]
        .as_str()
        .unwrap()
        .contains("cli-ok:Run async echo"));

    // Verify Stream chunks, Board completion messages, and workers returned to Standby
    let snap: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let streams = snap["streams"].as_array().unwrap();
    let oai_stream = streams
        .iter()
        .find(|s| s["run_id"] == oai_stream_id)
        .expect("oai stream in snapshot");
    assert_eq!(oai_stream["status"], "success");
    assert!(!oai_stream["chunks"].as_array().unwrap().is_empty());

    let cli_stream = streams
        .iter()
        .find(|s| s["run_id"] == cli_stream_id)
        .expect("cli stream in snapshot");
    assert_eq!(cli_stream["status"], "success");
    assert!(cli_stream["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["line"].as_str().unwrap().contains("cli-ok:Run async echo")));

    let board = snap["board"].as_array().unwrap();
    assert!(board.iter().any(|m| {
        m["from_agent"] == "oai-helper"
            && m["content"].as_str().unwrap().contains("[done]")
            && m["content"].as_str().unwrap().chars().count() <= 280
            && m["metadata"]["stream_run_id"] == sync_dispatch["stream_run_id"]
    }));
    assert!(board.iter().any(|m| {
        m["from_agent"] == "cli-echo"
            && m["content"].as_str().unwrap().contains("[done]")
            && m["metadata"]["stream_run_id"] == cli_stream_id
    }));

    let workers_after = snap["worker_pool"]["workers"].as_array().unwrap();
    for wid in ["cli-echo", "oai-helper"] {
        let w = workers_after.iter().find(|w| w["id"] == wid).unwrap();
        assert_eq!(w["status"], "standby");
        assert_eq!(w["total_runs"], 1);
    }

    // 6. pine_remove_worker
    let remove_res = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        12,
        "pine_remove_worker",
        json!({ "id": "hot-reloaded-worker" }),
    )
    .await;
    assert_eq!(remove_res["ok"], true);
    assert_eq!(remove_res["removed"], true);

    let list_final = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        13,
        "pine_list_workers",
        json!({ "include_disabled": true }),
    )
    .await;
    assert_eq!(list_final["count"], 2);
    let disk_after: Value =
        serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(disk_after["worker_pool"]["workers"].as_array().unwrap().len(), 2);

    oai_handle.abort();
}

#[tokio::test]
async fn standby_worker_board_mention_auto_dispatch_no_loop() {
    let env = TestEnv::new("worker_board_dispatch");
    env.write_file("src/main.rs", "fn main() {}\n");

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;
    let mut sse_rx = open_sse_stream(&client, &base).await;

    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "echo-worker",
            "display_name": "Echo Worker",
            "role": "Auto Mention Responder",
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", "echo \"handled:{{prompt}}\""]
            }
        }),
    )
    .await;

    // Post on Board mentioning @echo-worker via pine_board_post
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_board_post",
        json!({
            "content": "Please inspect this @echo-worker",
            "related_path": "src/main.rs"
        }),
    )
    .await;

    let events = collect_sse_until(&mut sse_rx, Duration::from_secs(10), |evs| {
        let has_stream_finish = evs
            .iter()
            .any(|e| e["type"] == "stream_finished" && e["payload"]["status"] == "success");
        let has_worker_reply = evs.iter().any(|e| {
            e["type"] == "board_message_updated"
                && e["payload"]["from_agent"] == "echo-worker"
                && e["payload"]["content"]
                    .as_str()
                    .is_some_and(|c| c.contains("[done]"))
        });
        has_stream_finish && has_worker_reply
    })
    .await;

    assert!(
        events
            .iter()
            .any(|e| e["type"] == "stream_chunk"
                && e["payload"]["line"]
                    .as_str()
                    .is_some_and(|l| l.contains("handled:Please inspect this @echo-worker"))),
        "expected streamed output chunk from @echo-worker in {events:?}"
    );
    assert!(
        events.iter().any(|e| {
            e["type"] == "board_message_updated"
                && e["payload"]["from_agent"] == "echo-worker"
                && e["payload"]["to_agent"] == "claude-code"
                && e["payload"]["content"]
                    .as_str()
                    .is_some_and(|c| c.contains("@claude-code [done]") && c.contains("handled:"))
        }),
        "expected board completion reply from echo-worker in {events:?}"
    );

    // Ensure no re-trigger / infinite loop occurs after completion
    tokio::time::sleep(Duration::from_millis(400)).await;
    let snap: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snap["board"].as_array().unwrap().len(), 2);
    assert_eq!(snap["worker_pool"]["jobs"].as_array().unwrap().len(), 1);
    let worker = snap["worker_pool"]["workers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == "echo-worker")
        .unwrap();
    assert_eq!(worker["status"], "standby");
    assert_eq!(worker["total_runs"], 1);
}

#[tokio::test]
async fn standby_worker_quota_exhaustion_fallback_and_disabled_recovery() {
    let env = TestEnv::new("worker_quota_fallback");
    let (oai_port, oai_handle) = spawn_mock_openai_server().await;
    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");

    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    // Worker B: healthy mock OpenAI SSE fallback worker
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "worker-b",
            "display_name": "Worker B",
            "role": "Healthy Fallback",
            "fruit_icon": "peach",
            "runner": {
                "type": "openai_compatible",
                "base_url": format!("http://127.0.0.1:{oai_port}/v1"),
                "model": "ok-fallback-model"
            }
        }),
    )
    .await;

    // Worker A: returns HTTP 429 insufficient_quota, configured with fallback_worker_id = "worker-b"
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_register_worker",
        json!({
            "id": "worker-a",
            "display_name": "Worker A",
            "role": "Primary Quota Worker",
            "fruit_icon": "orange",
            "fallback_worker_id": "worker-b",
            "runner": {
                "type": "openai_compatible",
                "base_url": format!("http://127.0.0.1:{oai_port}/v1"),
                "model": "quota-fail-model"
            }
        }),
    )
    .await;

    // Disabled worker with NO fallback
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine_register_worker",
        json!({
            "id": "worker-disabled",
            "display_name": "Disabled Worker",
            "role": "Paused Runner",
            "enabled": false,
            "runner": {
                "type": "cli",
                "command": "/bin/echo",
                "args": ["should-not-run"]
            }
        }),
    )
    .await;

    // CLI worker that emits quota error on stderr with NO fallback
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        5,
        "pine_register_worker",
        json!({
            "id": "worker-cli-quota",
            "display_name": "CLI Quota Worker",
            "role": "CLI Quota Test",
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", "echo 'Error: insufficient_quota on CLI' >&2; exit 1"]
            }
        }),
    )
    .await;

    // 1. Dispatch Worker A -> 429 -> Exhausted -> auto-delegate to Worker B -> completes
    let dispatch_a = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        6,
        "pine_dispatch_worker",
        json!({
            "worker_id": "worker-a",
            "task": "Fix auth bug",
            "related_path": "src/auth.rs",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(dispatch_a["ok"], true);
    assert_eq!(dispatch_a["status"], "done");
    assert_eq!(dispatch_a["delegated_to"], "worker-b");
    assert!(dispatch_a["summary"]
        .as_str()
        .unwrap()
        .contains("Fallback succeeded!"));

    let list_after_a = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        7,
        "pine_list_workers",
        json!({ "include_disabled": true }),
    )
    .await;
    let workers_arr = list_after_a["workers"].as_array().unwrap();
    let wa = workers_arr.iter().find(|w| w["id"] == "worker-a").unwrap();
    let wb = workers_arr.iter().find(|w| w["id"] == "worker-b").unwrap();
    assert_eq!(wa["status"], "exhausted");
    assert_eq!(wb["status"], "standby");

    let board_after_a: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(board_after_a.iter().any(|m| {
        m["from_agent"] == "system"
            && m["metadata"]["kind"] == "worker_delegated"
            && m["metadata"]["worker_id"] == "worker-a"
            && m["metadata"]["delegated_to"] == "worker-b"
    }));
    assert!(board_after_a.iter().any(|m| {
        m["from_agent"] == "worker-b"
            && m["content"].as_str().unwrap().contains("[done]")
            && m["content"].as_str().unwrap().contains("Fallback succeeded!")
    }));

    // 2. Dispatch disabled worker with NO fallback -> returns disabled + available_workers + system alert
    let dispatch_disabled = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        8,
        "pine_dispatch_worker",
        json!({
            "worker_id": "worker-disabled",
            "task": "Run paused task",
            "related_path": "src/lib.rs",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(dispatch_disabled["ok"], true);
    assert_eq!(dispatch_disabled["status"], "disabled");
    let avail = dispatch_disabled["available_workers"].as_array().unwrap();
    assert!(avail.iter().any(|w| w["id"] == "worker-b"));
    assert!(!avail.iter().any(|w| w["id"] == "worker-a"));
    assert!(!avail.iter().any(|w| w["id"] == "worker-disabled"));

    let board_after_disabled: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(board_after_disabled.iter().any(|m| {
        m["from_agent"] == "system"
            && m["metadata"]["kind"] == "worker_disabled"
            && m["metadata"]["worker_id"] == "worker-disabled"
            && m["metadata"]["available_workers"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|w| w["id"] == "worker-b"))
    }));

    // 3. Dispatch CLI quota worker with NO fallback -> stderr quota detection -> exhausted + Board alert
    let dispatch_cli_quota = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        9,
        "pine_dispatch_worker",
        json!({
            "worker_id": "worker-cli-quota",
            "task": "Trigger CLI quota",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(dispatch_cli_quota["ok"], true);
    assert_eq!(dispatch_cli_quota["status"], "exhausted");
    assert!(dispatch_cli_quota["available_workers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["id"] == "worker-b"));

    let board_after_cli_quota: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(board_after_cli_quota.iter().any(|m| {
        m["from_agent"] == "system"
            && m["metadata"]["kind"] == "worker_exhausted"
            && m["metadata"]["worker_id"] == "worker-cli-quota"
    }));

    // 4. Reset exhausted worker via HTTP POST /api/workers/{id}/reset
    let reset_resp: Value = client
        .post(format!("{base}/api/workers/worker-a/reset"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reset_resp["id"], "worker-a");
    assert_eq!(reset_resp["status"], "standby");

    oai_handle.abort();
}

#[tokio::test]
async fn poteto_tiered_delegation_list_workers_metadata() {
    let env = TestEnv::new("poteto_tiers");
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "worker_pool": {
                "enabled": true,
                "default_verify_cmd": "echo default-verify-ok",
                "workers": []
            }
        }))
        .unwrap(),
    );

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    for (idx, (id, name, tier, verify_cmd, retries, max_diff)) in [
        ("arch-heavy", "Arch Heavy", "heavy", Some("cargo test --quiet"), 2u32, Some(300u32)),
        ("coder-std", "Coder Standard", "standard", Some("pnpm tsc --noEmit"), 1u32, Some(150u32)),
        ("docs-fast", "Docs Fast", "fast", None, 0u32, Some(40u32)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = json!({
            "id": id,
            "display_name": name,
            "role": format!("{tier} worker"),
            "tier": tier,
            "max_verify_retries": retries,
            "max_diff_lines": max_diff,
            "runner": {
                "type": "cli",
                "command": "/bin/echo",
                "args": ["ok"]
            }
        });
        if let Some(cmd) = verify_cmd {
            args.as_object_mut()
                .unwrap()
                .insert("verify_cmd".to_string(), Value::String(cmd.to_string()));
        }
        let reg = call_mcp_tool(
            &client,
            &mcp_url,
            "claude-code",
            &env.root,
            &sid,
            (idx + 2) as i64,
            "pine_register_worker",
            args,
        )
        .await;
        assert_eq!(reg["ok"], true);
        assert_eq!(reg["worker"]["tier"], tier);
    }

    let list = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        10,
        "pine_list_workers",
        json!({ "include_disabled": true }),
    )
    .await;
    assert_eq!(list["ok"], true);
    assert_eq!(list["default_verify_cmd"], "echo default-verify-ok");
    assert_eq!(list["count"], 3);

    let workers = list["workers"].as_array().expect("workers array");
    let heavy = workers.iter().find(|w| w["id"] == "arch-heavy").unwrap();
    assert_eq!(heavy["tier"], "heavy");
    assert_eq!(heavy["verify_cmd"], "cargo test --quiet");
    assert_eq!(heavy["max_verify_retries"], 2);
    assert_eq!(heavy["max_diff_lines"], 300);

    let standard = workers.iter().find(|w| w["id"] == "coder-std").unwrap();
    assert_eq!(standard["tier"], "standard");
    assert_eq!(standard["verify_cmd"], "pnpm tsc --noEmit");
    assert_eq!(standard["max_verify_retries"], 1);
    assert_eq!(standard["max_diff_lines"], 150);

    let fast = workers.iter().find(|w| w["id"] == "docs-fast").unwrap();
    assert_eq!(fast["tier"], "fast");
    assert!(fast["verify_cmd"].is_null());
    assert_eq!(fast["max_verify_retries"], 0);
    assert_eq!(fast["max_diff_lines"], 40);
}

#[tokio::test]
async fn poteto_evidence_gate_self_correction_retry_and_exhaustion() {
    let env = TestEnv::new("poteto_evidence_gate");
    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    // 1. Worker that fails verify on attempt 1, reads stderr in retry prompt, and fixes on attempt 2
    let worker_script = r#"
if printf '%s' "$1" | grep -q 'missing target.ok'; then
  echo "creating target.ok on retry"
  echo "ready" > target.ok
else
  echo "attempt 1 skipped target.ok"
fi
"#;
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "retry-fixer",
            "display_name": "Retry Fixer",
            "role": "Self-Correcting Worker",
            "tier": "standard",
            "verify_cmd": "test -f target.ok || (echo 'missing target.ok' >&2; exit 1)",
            "max_verify_retries": 2,
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", worker_script, "sh", "{{prompt}}"]
            }
        }),
    )
    .await;

    let disp_ok = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_dispatch_worker",
        json!({
            "worker_id": "retry-fixer",
            "task": "Ensure target.ok exists",
            "acceptance_criteria": "target.ok file must exist on disk",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(disp_ok["ok"], true);
    assert_eq!(disp_ok["status"], "verified");
    assert_eq!(disp_ok["verified"], true);
    assert_eq!(disp_ok["verify_attempts"], 2);
    assert!(env.root.join("target.ok").exists());

    let board_after_ok: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ok_card = board_after_ok
        .iter()
        .find(|m| {
            m["from_agent"] == "retry-fixer"
                && m["metadata"]["kind"] == "worker_evidence"
                && m["metadata"]["verified"] == true
        })
        .expect("verified worker_evidence card on Board");
    assert_eq!(ok_card["metadata"]["verify_attempts"], 2);
    assert_eq!(ok_card["metadata"]["verify_ran"], true);
    assert!(ok_card["content"]
        .as_str()
        .unwrap()
        .contains("Verified ✓"));

    // 2. Worker that exhausts retries -> status: "failed", verified: false, Board card verified: false
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine_register_worker",
        json!({
            "id": "exhaust-fixer",
            "display_name": "Exhaust Fixer",
            "role": "Failing Verify Worker",
            "tier": "fast",
            "verify_cmd": "echo 'always failing verify' >&2; exit 1",
            "max_verify_retries": 1,
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", "echo 'did work'"]
            }
        }),
    )
    .await;

    let disp_fail = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        5,
        "pine_dispatch_worker",
        json!({
            "worker_id": "exhaust-fixer",
            "task": "Try impossible task",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(disp_fail["ok"], true);
    assert_eq!(disp_fail["status"], "failed");
    assert_eq!(disp_fail["verified"], false);
    assert_eq!(disp_fail["verify_attempts"], 2);

    let board_after_fail: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let fail_card = board_after_fail
        .iter()
        .find(|m| {
            m["from_agent"] == "exhaust-fixer"
                && m["metadata"]["kind"] == "worker_evidence"
                && m["metadata"]["verified"] == false
        })
        .expect("failed worker_evidence card on Board");
    assert_eq!(fail_card["metadata"]["verify_attempts"], 2);
    assert!(fail_card["content"]
        .as_str()
        .unwrap()
        .contains("Failed ✗"));
}

#[tokio::test]
async fn poteto_minimal_blast_radius_diff_stat_warning() {
    let env = TestEnv::new("poteto_blast_radius");
    run_git(&env.root, &["init", "-b", "main"]);
    run_git(&env.root, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&env.root, &["config", "user.name", "Pineburst Test"]);
    env.write_file("src/sample.txt", "line1\nline2\n");
    run_git(&env.root, &["add", "src/sample.txt"]);
    run_git(&env.root, &["commit", "-m", "initial commit"]);

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    let append_script = r#"
for i in $(seq 1 12); do
  echo "added_line_$i" >> src/sample.txt
done
echo "modified src/sample.txt"
"#;
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "blast-worker",
            "display_name": "Blast Worker",
            "role": "Large Diff Worker",
            "tier": "standard",
            "verify_cmd": "grep -q added_line_12 src/sample.txt",
            "max_diff_lines": 5,
            "runner": {
                "type": "cli",
                "command": "/bin/sh",
                "args": ["-c", append_script]
            }
        }),
    )
    .await;

    let disp = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_dispatch_worker",
        json!({
            "worker_id": "blast-worker",
            "task": "Append 12 lines to src/sample.txt",
            "related_path": "src/sample.txt",
            "wait_for_result": true
        }),
    )
    .await;
    assert_eq!(disp["ok"], true);
    assert_eq!(disp["status"], "verified");
    assert_eq!(disp["verified"], true);

    let stat = &disp["diff_stat"];
    assert_eq!(stat["files_changed"], 1);
    assert_eq!(stat["insertions"], 12);
    assert_eq!(stat["deletions"], 0);
    assert_eq!(stat["total_lines"], 12);
    assert_eq!(stat["max_diff_lines"], 5);
    assert_eq!(stat["blast_radius_warning"], true);
}

#[tokio::test]
async fn poteto_build_the_lever_persist_hydrate_and_run() {
    let env = TestEnv::new("poteto_lever");
    let (hub1, port1, client1) = spawn_headless_hub(&env).await;
    let base1 = format!("http://127.0.0.1:{port1}");
    let mcp_url1 = format!("{base1}/mcp");
    let sid1 = init_mcp_session(&client1, &mcp_url1, "claude-code", &env.root).await;

    // 1. Register lever via pine_burst(kind: "lever")
    let burst_res = call_mcp_tool(
        &client1,
        &mcp_url1,
        "claude-code",
        &env.root,
        &sid1,
        2,
        "pine_burst",
        json!({
            "widget_id": "smoke-lever",
            "scope": "global",
            "kind": "lever",
            "title": "Smoke Verification Lever",
            "components": [
                {
                    "type": "button",
                    "id": "run-check",
                    "label": "Run Smoke",
                    "command": "echo lever-passed-{{target}}"
                }
            ]
        }),
    )
    .await;
    assert_eq!(burst_res["ok"], true);
    assert_eq!(burst_res["kind"], "lever");
    assert_eq!(burst_res["widget_id"], "smoke-lever");

    // 2. Verify .pineburst.json persists lever:<widget_id>
    let cfg_raw = fs::read_to_string(env.root.join(".pineburst.json")).expect("read .pineburst.json");
    let cfg_json: Value = serde_json::from_str(&cfg_raw).expect("parse .pineburst.json");
    let presets = cfg_json["presets"].as_array().expect("presets array");
    let lever_preset = presets
        .iter()
        .find(|p| p["id"] == "lever:smoke-lever")
        .expect("lever:smoke-lever persisted in .pineburst.json");
    assert_eq!(lever_preset["kind"], "lever");

    // 3. Restart hub and verify lever hydrates from .pineburst.json
    drop(hub1);
    let (_hub2, port2, client2) = spawn_headless_hub(&env).await;
    let base2 = format!("http://127.0.0.1:{port2}");
    let mcp_url2 = format!("{base2}/mcp");

    let snap_restarted: Value = client2
        .get(format!("{base2}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let hydrated_widget = snap_restarted["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["widget_id"] == "smoke-lever" && w["kind"] == "lever")
        .expect("lever widget hydrated on hub restart");
    assert_eq!(hydrated_widget["title"], "Smoke Verification Lever");

    // 4. Execute lever via pine_run_lever and verify response + Stream record
    let sid2 = init_mcp_session(&client2, &mcp_url2, "claude-code", &env.root).await;
    let run_res = call_mcp_tool(
        &client2,
        &mcp_url2,
        "claude-code",
        &env.root,
        &sid2,
        3,
        "pine_run_lever",
        json!({
            "widget_id": "smoke-lever",
            "button_id": "run-check",
            "inputs": { "target": "green" }
        }),
    )
    .await;
    assert_eq!(run_res["ok"], true);
    assert_eq!(run_res["passed"], true);
    assert_eq!(run_res["exit_code"], 0);
    assert!(run_res["stdout"].as_str().unwrap().contains("lever-passed-green"));
    let run_id = run_res["run_id"].as_str().expect("run_id").to_string();

    let snap_after_run: Value = client2
        .get(format!("{base2}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let stream_rec = snap_after_run["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["run_id"] == run_id)
        .expect("lever run recorded in Stream");
    assert_eq!(stream_rec["status"], "success");
    assert!(stream_rec["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["line"].as_str().unwrap().contains("lever-passed-green")));
}

async fn mcp_read_resource(
    client: &reqwest::Client,
    mcp_url: &str,
    agent: &str,
    cwd: &Path,
    sid: &str,
    id: i64,
    uri: &str,
) -> Value {
    let (st, _, resp) = mcp_post(
        client,
        mcp_url,
        agent,
        cwd,
        Some(sid),
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "resources/read",
            "params": { "uri": uri }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    resp.expect("resources/read JSON")
}

async fn mcp_get_prompt(
    client: &reqwest::Client,
    mcp_url: &str,
    agent: &str,
    cwd: &Path,
    sid: &str,
    id: i64,
    name: &str,
    arguments: Value,
) -> Value {
    let (st, _, resp) = mcp_post(
        client,
        mcp_url,
        agent,
        cwd,
        Some(sid),
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "prompts/get",
            "params": {
                "name": name,
                "arguments": arguments
            }
        }),
    )
    .await;
    assert_eq!(st, reqwest::StatusCode::OK);
    resp.expect("prompts/get JSON")
}

#[tokio::test]
async fn phase6_readonly_ask_history_and_workspace_switch() {
    let env = TestEnv::new("phase6_ask");
    let ws1 = env.root.join("ws1");
    let ws2 = env.root.join("ws2");
    let projects_file = env.root.join("projects.json");
    fs::create_dir_all(&ws1).unwrap();
    fs::create_dir_all(&ws2).unwrap();

    run_git(&ws1, &["init", "-b", "main"]);
    run_git(&ws1, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&ws1, &["config", "user.name", "Pineburst Test"]);
    fs::create_dir_all(ws1.join("src")).unwrap();
    fs::write(
        ws1.join("src/auth.rs"),
        "pub fn verify_token(tok: &str) -> bool {\n    tok.starts_with(\"pb_\")\n}\n",
    )
    .unwrap();
    run_git(&ws1, &["add", "."]);
    run_git(&ws1, &["commit", "-m", "init ws1"]);

    // Executable script named `claude` so apply_readonly_cli_flags injects `--permission-mode plan`
    let bin_dir = env.root.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let claude_script = bin_dir.join("claude");
    fs::write(
        &claude_script,
        "#!/bin/sh\nprintf 'READONLY_ARGS:%s\nSee @src/auth.rs:2\n' \"$*\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&claude_script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&claude_script, perms).unwrap();
    }

    // Pre-populate ws2 with distinct Q&A history and config
    fs::create_dir_all(ws2.join(".pineburst")).unwrap();
    fs::write(
        ws2.join(".pineburst/qa-history.json"),
        serde_json::to_string_pretty(&json!([{
            "id": "qa-ws2-only",
            "created_at": "2026-11-29T10:00:00Z",
            "project_path": ws2.to_string_lossy(),
            "question": "What does ws2 do?",
            "answer": "WS2 handles billing at @src/billing.rs:5",
            "responder": "ws2-worker",
            "responder_name": "WS2 Worker",
            "responder_avatar": "peach",
            "responder_color": "#FFB88C",
            "context": null,
            "pinned": true,
            "status": "done",
            "error": null
        }]))
        .unwrap(),
    )
    .unwrap();

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &ws1, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &ws1).await;

    // Register a CLI worker with auto_worktree: true AND failing verify_cmd to prove Ask skips both
    call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &ws1,
        &sid,
        2,
        "pine_register_worker",
        json!({
            "id": "ask-claude",
            "display_name": "Ask Claude",
            "role": "Fast Read-Only Analyst",
            "tier": "fast",
            "auto_worktree": true,
            "verify_cmd": "echo must-not-run >&2; exit 1",
            "max_verify_retries": 2,
            "runner": {
                "type": "cli",
                "command": claude_script.to_string_lossy(),
                "args": ["-p", "{{prompt}}"]
            }
        }),
    )
    .await;

    let mut sse_rx = open_sse_stream(&client, &base).await;

    let ask_resp: Value = client
        .post(format!("{base}/api/ask"))
        .json(&json!({
            "question": "How does verify_token validate tokens?",
            "context": {
                "path": "src/auth.rs",
                "start_line": 1,
                "end_line": 3,
                "branch": "main",
                "snippet": "pub fn verify_token(tok: &str) -> bool {\n    tok.starts_with(\"pb_\")\n}"
            },
            "language": "en"
        }))
        .send()
        .await
        .expect("POST /api/ask")
        .json()
        .await
        .expect("parse Ask QaEntry");

    let entry_id = ask_resp["id"].as_str().expect("QaEntry id").to_string();
    assert_eq!(ask_resp["status"], "done");
    assert_eq!(ask_resp["responder"], "ask-claude");
    let answer = ask_resp["answer"].as_str().expect("answer string");
    assert!(
        answer.contains("--permission-mode plan"),
        "expected --permission-mode plan injection in answer: {answer}"
    );
    assert!(
        answer.contains("Analyze strictly in read-only mode"),
        "expected read-only prompt instruction in answer: {answer}"
    );
    assert!(answer.contains("@src/auth.rs:2"));

    // Verify no worktrees created and no worker_jobs executed
    assert!(
        !ws1.join(".pineburst-worktrees").exists(),
        "Ask must skip worktree creation"
    );
    let snap_after_ask: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snap_after_ask["worker_pool"]["jobs"]
        .as_array()
        .unwrap()
        .is_empty());

    // Verify SSE ask_started, ask_chunk, ask_finished
    let ask_events = collect_sse_until(&mut sse_rx, Duration::from_secs(5), |evs| {
        let started = evs
            .iter()
            .any(|e| e["type"] == "ask_started" && e["payload"]["id"] == entry_id);
        let chunk = evs
            .iter()
            .any(|e| e["type"] == "ask_chunk" && e["payload"]["id"] == entry_id);
        let finished = evs.iter().any(|e| {
            e["type"] == "ask_finished"
                && e["payload"]["id"] == entry_id
                && e["payload"]["status"] == "done"
        });
        started && chunk && finished
    })
    .await;
    assert!(ask_events.len() >= 3);

    // Verify .pineburst/qa-history.json persisted on disk
    let qa_disk_path = ws1.join(".pineburst/qa-history.json");
    assert!(qa_disk_path.is_file(), ".pineburst/qa-history.json must exist");
    let disk_entries: Vec<Value> =
        serde_json::from_str(&fs::read_to_string(&qa_disk_path).unwrap()).unwrap();
    assert_eq!(disk_entries.len(), 1);
    assert_eq!(disk_entries[0]["id"], entry_id);

    // Search history via GET /api/ask/history?q=...
    let found_hist: Vec<Value> = client
        .get(format!("{base}/api/ask/history?q=verify_token"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(found_hist.len(), 1);
    assert_eq!(found_hist[0]["id"], entry_id);

    let empty_hist: Vec<Value> = client
        .get(format!("{base}/api/ask/history?q=definitely_not_present_999"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(empty_hist.is_empty());

    // Pin entry
    let pinned: Value = client
        .post(format!("{base}/api/ask/{entry_id}/pin"))
        .json(&json!({ "pinned": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pinned["pinned"], true);

    // Switch workspace -> reloads distinct Q&A history from ws2
    let sw2_resp: Value = client
        .post(format!("{base}/api/workspace/switch"))
        .json(&json!({ "workspace_root": ws2.to_string_lossy() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        PathBuf::from(sw2_resp["workspace_root"].as_str().unwrap()),
        ws2.canonicalize().unwrap()
    );

    let ws2_hist: Vec<Value> = client
        .get(format!("{base}/api/ask/history"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ws2_hist.len(), 1);
    assert_eq!(ws2_hist[0]["id"], "qa-ws2-only");

    // Switch back to ws1 -> reloads ws1's pinned Q&A history, then DELETE /api/ask/{id}
    let _sw1_resp: Value = client
        .post(format!("{base}/api/workspace/switch"))
        .json(&json!({ "workspace_root": ws1.to_string_lossy() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let ws1_hist: Vec<Value> = client
        .get(format!("{base}/api/ask/history"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ws1_hist.len(), 1);
    assert_eq!(ws1_hist[0]["id"], entry_id);
    assert_eq!(ws1_hist[0]["pinned"], true);

    let deleted: bool = client
        .delete(format!("{base}/api/ask/{entry_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(deleted);

    let after_del: Vec<Value> = client
        .get(format!("{base}/api/ask/history"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(after_del.is_empty());
}

#[tokio::test]
async fn phase6_zero_config_project_registration_worktree_merge_and_switch() {
    // 1. Verify /tmp & $HOME are excluded when PINEBURST_ALLOW_TMP_PROJECTS is unset
    let excl_env = TestEnv::new("phase6_proj_excl");
    let excl_projects_file = excl_env.root.join("projects-excl.json");
    assert_eq!(
        pineburst_lib::worktree::normalize_project_root_with_opts(Path::new("/tmp"), false),
        None
    );
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let hp = PathBuf::from(home);
        assert_eq!(
            pineburst_lib::worktree::normalize_project_root_with_opts(&hp, false),
            None
        );
        assert_eq!(
            pineburst_lib::worktree::normalize_project_root_with_opts(&hp, true),
            None
        );
    }

    {
        let (_hub_excl, port_excl, client_excl) = spawn_headless_hub_isolated(
            &excl_env,
            &excl_env.root,
            &excl_projects_file,
            false,
        )
        .await;
        let reg_excl: Value = client_excl
            .get(format!("http://127.0.0.1:{port_excl}/api/projects"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            reg_excl["projects"].as_array().unwrap().is_empty(),
            "/tmp workspace must be excluded when PINEBURST_ALLOW_TMP_PROJECTS is unset: {reg_excl:?}"
        );
    }

    // 2. End-to-end auto-registration via pine --mcp-stdio, worktree merge, pin/hide, and switch
    let env = TestEnv::new("phase6_projects");
    let ws_init = env.root.join("init_ws");
    let repo_a = env.root.join("repo_a");
    let repo_a_wt = env.root.join("repo_a_wt");
    let repo_b = env.root.join("repo_b");
    let projects_file = env.root.join("projects.json");
    fs::create_dir_all(&ws_init).unwrap();
    fs::create_dir_all(&repo_a).unwrap();
    fs::create_dir_all(&repo_b).unwrap();

    // repo_a with linked worktree + .pineburst.json + qa-history.json
    run_git(&repo_a, &["init", "-b", "main"]);
    run_git(&repo_a, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&repo_a, &["config", "user.name", "Pineburst Test"]);
    fs::write(repo_a.join("lib.rs"), "pub fn alpha() {}\n").unwrap();
    fs::write(
        repo_a.join(".pineburst.json"),
        serde_json::to_string_pretty(&json!({
            "worker_pool": {
                "enabled": true,
                "workers": [{
                    "id": "worker-alpha",
                    "display_name": "Worker Alpha",
                    "role": "Analyst",
                    "tier": "fast",
                    "enabled": true,
                    "runner": { "type": "cli", "command": "echo", "args": ["alpha"] }
                }]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::create_dir_all(repo_a.join(".pineburst")).unwrap();
    fs::write(
        repo_a.join(".pineburst/qa-history.json"),
        serde_json::to_string_pretty(&json!([{
            "id": "qa-repo-a",
            "created_at": "2026-11-29T10:00:00Z",
            "project_path": repo_a.to_string_lossy(),
            "question": "Repo A question?",
            "answer": "Repo A answer.",
            "responder": "worker-alpha",
            "context": null,
            "pinned": false,
            "status": "done",
            "error": null
        }]))
        .unwrap(),
    )
    .unwrap();
    run_git(&repo_a, &["add", "."]);
    run_git(&repo_a, &["commit", "-m", "init repo_a"]);
    run_git(
        &repo_a,
        &["worktree", "add", "-b", "feat/wt", repo_a_wt.to_str().unwrap()],
    );

    // repo_b with its own git repo
    run_git(&repo_b, &["init", "-b", "main"]);
    run_git(&repo_b, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&repo_b, &["config", "user.name", "Pineburst Test"]);
    fs::write(repo_b.join("app.ts"), "export const beta = 1;\n").unwrap();
    run_git(&repo_b, &["add", "."]);
    run_git(&repo_b, &["commit", "-m", "init repo_b"]);

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &ws_init, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");

    let init_and_list = |agent: &str| {
        vec![
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": { "name": agent, "version": "1.0.0" }
                }
            }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "pine_board_read", "arguments": {} }
            }),
        ]
    };

    // Connect pine --mcp-stdio from repo_a, repo_a_wt (worktree!), and repo_b
    let _ = drive_stdio_agent("claude-code", port, &repo_a, &env.hub_file, init_and_list("claude-code")).await;
    let _ = drive_stdio_agent("codex", port, &repo_a_wt, &env.hub_file, init_and_list("codex")).await;
    let _ = drive_stdio_agent("gemini", port, &repo_b, &env.hub_file, init_and_list("gemini")).await;

    let projects_snap: Value = client
        .get(format!("{base}/api/projects"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let projects = projects_snap["projects"].as_array().expect("projects array");

    let repo_a_canon = repo_a.canonicalize().unwrap().to_string_lossy().to_string();
    let repo_a_wt_canon = repo_a_wt.canonicalize().unwrap().to_string_lossy().to_string();
    let repo_b_canon = repo_b.canonicalize().unwrap().to_string_lossy().to_string();

    let matching_a: Vec<&Value> = projects
        .iter()
        .filter(|p| p["root_path"] == repo_a_canon)
        .collect();
    assert_eq!(
        matching_a.len(),
        1,
        "linked git worktree must merge into parent main repo without duplication: {projects:?}"
    );
    assert!(
        !projects.iter().any(|p| p["root_path"] == repo_a_wt_canon),
        "worktree path must not appear as separate project entry"
    );

    let proj_a_id = matching_a[0]["id"].as_str().unwrap().to_string();
    let badges_a: Vec<&str> = matching_a[0]["active_agents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["id"].as_str())
        .collect();
    assert!(badges_a.contains(&"claude-code"), "missing claude-code badge: {badges_a:?}");
    assert!(badges_a.contains(&"codex"), "missing codex badge from worktree: {badges_a:?}");

    let proj_b = projects
        .iter()
        .find(|p| p["root_path"] == repo_b_canon)
        .expect("repo_b must be registered");
    let proj_b_id = proj_b["id"].as_str().unwrap().to_string();

    // Pin repo_a
    let pinned_snap: Value = client
        .post(format!("{base}/api/projects/{proj_a_id}/pin"))
        .json(&json!({ "pinned": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        pinned_snap["projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == proj_a_id && p["pinned"] == true)
    );

    // Hide repo_b and verify reconnecting pine --mcp-stdio from repo_b does NOT re-register it
    let hidden_snap: Value = client
        .post(format!("{base}/api/projects/{proj_b_id}/hide"))
        .json(&json!({ "hidden": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        !hidden_snap["projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == proj_b_id)
    );

    let _ = drive_stdio_agent("gemini", port, &repo_b, &env.hub_file, init_and_list("gemini")).await;
    let after_reconnect: Value = client
        .get(format!("{base}/api/projects"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        !after_reconnect["projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["root_path"] == repo_b_canon),
        "hidden project must block re-registration"
    );

    // Switch project via POST /api/projects/switch -> hot-swaps workspace_root, config, workers, qa_history
    let switched: Value = client
        .post(format!("{base}/api/projects/switch"))
        .json(&json!({ "project_id": proj_a_id }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(switched["workspace_root"], repo_a_canon);
    assert!(
        switched["worker_pool"]["workers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["id"] == "worker-alpha")
    );
    assert!(
        switched["config"]["worker_pool"]["workers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["id"] == "worker-alpha")
    );
    let qa_hist: Vec<Value> = client
        .get(format!("{base}/api/ask/history"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(qa_hist.len(), 1);
    assert_eq!(qa_hist[0]["id"], "qa-repo-a");
}

#[tokio::test]
async fn phase6_librarian_catalog_briefing_and_research_staleness() {
    let env = TestEnv::new("phase6_librarian");
    let projects_file = env.root.join("projects.json");
    env.write_file(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\naxum = \"0.8.4\"\n",
    );
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "architecture_guard": {
                "enabled": true,
                "canonical": [
                    { "topic": "hub", "path": "src/hub.rs", "note": "Canonical HTTP & MCP hub" }
                ],
                "do_not_mimic": [
                    { "pattern": "src/legacy/*", "reason": "Legacy shim", "prefer_instead": "src/hub.rs" }
                ]
            }
        }))
        .unwrap(),
    );
    env.write_file(
        "src/hub.rs",
        "pub fn new_router() { route_helper(); }\npub fn route_helper() {}\n",
    );
    env.write_file("src/legacy/old_hub.rs", "pub fn old_router() {}\n");
    for idx in 0..8 {
        env.write_file(
            &format!("src/extra_{idx}.rs"),
            &format!("pub fn extra_fn_{idx}() {{}}\n"),
        );
    }
    env.write_file(
        "docs/ARCH.md",
        "# Hub Architecture\n\nUse `new_router` in [hub](../src/hub.rs).\n",
    );
    env.write_file(
        "docs/research/2020-01-01-expired-note.md",
        "---\ntopic: \"Expired Note\"\nstatus: active\nresearched_at: 2020-01-01\nexpires_after_days: 30\n---\n\n## Decision\nOld decision\n",
    );

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &env.root, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    // 1. pine_catalog + pine://catalog resource
    let cat_tool = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_catalog",
        json!({ "include_docs": true, "include_research": true }),
    )
    .await;
    assert_eq!(cat_tool["ok"], true);
    let top_dirs: Vec<&str> = cat_tool["top_dirs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(top_dirs.contains(&"src"));
    assert!(top_dirs.contains(&"docs"));
    let hub_entry = cat_tool["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == "src/hub.rs")
        .expect("src/hub.rs in catalog");
    assert_eq!(hub_entry["arch_status"], "canonical");

    let cat_res = mcp_read_resource(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine://catalog",
    )
    .await;
    let cat_res_txt = cat_res["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(cat_res_txt.contains("src/hub.rs"));

    // 2. pine_research_save + pine_research_list + [STALE] detection (dep mismatch & expiry)
    let saved_fresh = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine_research_save",
        json!({
            "topic": "Axum Freshness",
            "findings": "Axum 0.8 works well",
            "decision": "Use axum 0.8",
            "related_paths": ["src/hub.rs"],
            "related_deps": ["axum@0.8"]
        }),
    )
    .await;
    assert_eq!(saved_fresh["ok"], true);
    assert_eq!(saved_fresh["doc"]["is_stale"], false);

    let saved_stale = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        5,
        "pine_research_save",
        json!({
            "topic": "Old Axum Decision",
            "findings": "Assumed axum 0.7",
            "decision": "Downgrade to 0.7",
            "related_deps": ["axum@0.7"]
        }),
    )
    .await;
    assert_eq!(saved_stale["ok"], true);
    assert_eq!(saved_stale["doc"]["is_stale"], true);
    assert!(saved_stale["doc"]["summary"]
        .as_str()
        .unwrap()
        .contains("[STALE"));

    let res_list = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        6,
        "pine_research_list",
        json!({ "include_stale": true }),
    )
    .await;
    let docs = res_list["docs"].as_array().unwrap();
    assert!(
        docs.iter().any(|d| d["topic"] == "Old Axum Decision" && d["is_stale"] == true),
        "dep mismatch research must be marked [STALE]"
    );
    assert!(
        docs.iter().any(|d| {
            d["topic"] == "Expired Note"
                && d["is_stale"] == true
                && d["stale_reason"].as_str().is_some_and(|r| r.contains("expired"))
        }),
        "expired research note must be marked [STALE]"
    );

    // 3. pine_brief returning pointers, excluded_candidates, top_dirs, [DO NOT MIMIC — LEGACY], canonical_refs, and briefing_issued Board card
    let brief_res = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        7,
        "pine_brief",
        json!({
            "task": "Refactor hub routing",
            "focus_paths": ["src/legacy/old_hub.rs"],
            "max_tokens": 2400
        }),
    )
    .await;
    assert_eq!(brief_res["ok"], true);
    let briefing = &brief_res["briefing"];
    let pointers = briefing["pointers"].as_array().unwrap();
    assert!(!pointers.is_empty() && pointers.len() <= 7);
    assert!(!briefing["excluded_candidates"].as_array().unwrap().is_empty());
    assert!(!briefing["top_dirs"].as_array().unwrap().is_empty());
    assert!(briefing["legacy_warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| {
            let s = w.as_str().unwrap_or("");
            s.contains("[DO NOT MIMIC — LEGACY]") && s.contains("src/hub.rs")
        }));
    assert!(briefing["canonical_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["path"] == "src/hub.rs"));

    let board: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        board.iter().any(|m| m["metadata"]["kind"] == "briefing_issued"),
        "expected briefing_issued card on Board"
    );
}

#[tokio::test]
async fn phase6_arch_guard_and_librarian_tidy() {
    let env = TestEnv::new("phase6_arch_tidy");
    let projects_file = env.root.join("projects.json");
    run_git(&env.root, &["init", "-b", "main"]);
    run_git(&env.root, &["config", "user.email", "test@pineburst.dev"]);
    run_git(&env.root, &["config", "user.name", "Pineburst Test"]);

    let big_lines: String = (0..12)
        .map(|i| format!("pub fn f_{i}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n");
    env.write_file(
        "README.md",
        "# Demo\n\nSee [notes](NOTES.md) and [missing](docs/MISSING.md).\n",
    );
    env.write_file("NOTES.md", "orphan note\n");
    env.write_file("scratch.tmp", "temp\n");
    env.write_file("src/ui/view.rs", "pub fn render() {}\n");
    env.write_file("src/legacy/old.rs", "pub fn old() {}\n");
    env.write_file("src/big.rs", &format!("{big_lines}\n"));
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "worker_pool": {
                "enabled": true,
                "default_verify_cmd": "true"
            },
            "architecture_guard": {
                "enabled": true,
                "ratchet_diff_only": true,
                "max_file_lines_on_growth": 10,
                "forbidden_imports": [
                    { "from": "src/ui/*", "to": "crate::db" }
                ],
                "do_not_mimic": [
                    { "pattern": "src/legacy/*", "reason": "Legacy", "prefer_instead": "src/core.rs" }
                ]
            }
        }))
        .unwrap(),
    );
    run_git(&env.root, &["add", "."]);
    run_git(&env.root, &["commit", "-m", "baseline"]);

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &env.root, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    // 1. Clean diff -> lever:arch-guard passes even though src/big.rs is 12 lines (> 10)
    let clean_guard = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine_run_lever",
        json!({ "widget_id": "lever:arch-guard", "button_id": "run" }),
    )
    .await;
    assert_eq!(clean_guard["passed"], true);
    assert_eq!(clean_guard["exit_code"], 0);

    // 2. Introduce forbidden import + growth on src/big.rs -> lever:arch-guard fails
    env.write_file("src/ui/view.rs", "use crate::db::pool;\npub fn render() {}\n");
    env.write_file("src/big.rs", &format!("{big_lines}\npub fn grew() {{}}\n"));

    let dirty_guard = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_run_lever",
        json!({ "widget_id": "lever:arch-guard", "button_id": "run" }),
    )
    .await;
    assert_eq!(dirty_guard["passed"], false);
    let stderr = dirty_guard["stderr"].as_str().unwrap();
    assert!(stderr.contains("forbidden_import"), "stderr: {stderr}");
    assert!(stderr.contains("max_file_lines_on_growth"), "stderr: {stderr}");

    // 3. pine_librarian_audit produces TidyPlan + tidy_plan Board card
    let audit = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine_librarian_audit",
        json!({ "target": "all" }),
    )
    .await;
    assert_eq!(audit["ok"], true);
    let report = &audit["report"];
    assert!(!report["broken_links"].as_array().unwrap().is_empty());
    let plan = &report["tidy_plan"];
    assert!(plan.is_object(), "expected TidyPlan in audit report");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    assert_eq!(plan["status"], "proposed");
    assert!(plan["moves"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["from"] == "NOTES.md" && m["to"] == "docs/notes/NOTES.md"));

    let board: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(board.iter().any(|m| {
        m["metadata"]["kind"] == "tidy_plan" && m["metadata"]["plan_id"] == plan_id
    }));

    // 4. pine_librarian_tidy dry_run -> proposed, approve -> execute in worktree
    let dry_res = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        5,
        "pine_librarian_tidy",
        json!({ "plan_id": plan_id, "dry_run": true }),
    )
    .await;
    assert_eq!(dry_res["plan"]["status"], "proposed");

    let approved: Value = client
        .post(format!("{base}/api/tidy/{plan_id}/approve"))
        .json(&json!({ "approved": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(approved["status"], "approved");

    let exec_res = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        6,
        "pine_librarian_tidy",
        json!({ "plan_id": plan_id, "dry_run": false }),
    )
    .await;
    assert_eq!(exec_res["plan"]["status"], "executed");
    assert!(env
        .root
        .join(".pineburst-worktrees/librarian-tidy/docs/notes/NOTES.md")
        .is_file());
}

#[tokio::test]
async fn phase6_gatekeeper_leases_reconsider_approval_and_soft_lock() {
    let env = TestEnv::new("phase6_gatekeeper");
    let projects_file = env.root.join("projects.json");
    env.write_file("src/app.rs", "pub fn app() {}\n");
    env.write_file("src/legacy/old.rs", "pub fn old() {}\n");
    env.write_file("src-tauri/Cargo.toml", "[package]\nname = \"x\"\n");
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "architecture_guard": {
                "enabled": true,
                "reconsider_max_diff_lines": 20,
                "canonical": [
                    { "topic": "core", "path": "src/core.rs" }
                ],
                "do_not_mimic": [
                    { "pattern": "src/legacy/*", "reason": "Legacy shim frozen", "prefer_instead": "src/core.rs" }
                ]
            },
            "gatekeeper": {
                "enabled": true,
                "soft_lock_warning": true,
                "protected_paths": ["src-tauri/Cargo.toml"]
            }
        }))
        .unwrap(),
    );

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &env.root, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid_claude = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;
    let sid_codex = init_mcp_session(&client, &mcp_url, "codex", &env.root).await;

    // 1. claude-code claims file:src/app.rs -> granted
    let claim1 = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid_claude,
        2,
        "pine_claim",
        json!({ "resource": "file:src/app.rs", "mode": "write", "reason": "refactor app" }),
    )
    .await;
    assert_eq!(claim1["status"], "granted");
    let lease_id = claim1["lease"]["lease_id"].as_str().unwrap().to_string();

    // 2. codex claims same resource -> denied
    let claim_denied = call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        2,
        "pine_claim",
        json!({ "resource": "file:src/app.rs", "mode": "write" }),
    )
    .await;
    assert_eq!(claim_denied["status"], "denied");
    assert_eq!(claim_denied["held_by"], "claude-code");

    // 3. pine_resources lists active lease
    let resources = call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        3,
        "pine_resources",
        json!({ "prefix": "file:" }),
    )
    .await;
    assert_eq!(resources["count"], 1);
    assert_eq!(resources["leases"][0]["lease_id"], lease_id);

    // 4. Soft Lock: codex edits src/app.rs via POST /pulse while claude-code holds lease -> lease_conflict Board warning
    let pulse_resp = client
        .post(format!("{base}/pulse"))
        .json(&json!({
            "agent_id": "codex",
            "action": "edit",
            "path": "src/app.rs",
            "start_line": 1
        }))
        .send()
        .await
        .unwrap();
    assert!(pulse_resp.status().is_success());

    let board1: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        board1.iter().any(|m| {
            m["metadata"]["kind"] == "lease_conflict"
                && m["metadata"]["held_by"] == "claude-code"
                && m["metadata"]["pulsing_agent_id"] == "codex"
        }),
        "expected lease_conflict soft lock warning on Board"
    );

    // 5. claude-code releases lease via pine_release
    let released = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid_claude,
        3,
        "pine_release",
        json!({ "lease_id": lease_id }),
    )
    .await;
    assert_eq!(released["released"], 1);

    // 6. Reconsider protocol on do_not_mimic path: first call -> reconsider; second call with justification -> granted_with_constraints + reconsider_audit card
    let rec1 = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid_claude,
        4,
        "pine_claim",
        json!({ "resource": "file:src/legacy/old.rs", "mode": "write" }),
    )
    .await;
    assert_eq!(rec1["status"], "reconsider");
    assert_eq!(rec1["prefer_instead"], "src/core.rs");

    let rec2 = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid_claude,
        5,
        "pine_claim",
        json!({
            "resource": "file:src/legacy/old.rs",
            "mode": "write",
            "justification": "Minimal 4-line forwarding shim"
        }),
    )
    .await;
    assert_eq!(rec2["status"], "granted_with_constraints");
    assert_eq!(rec2["lease"]["constrained"], true);

    let board2: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(board2
        .iter()
        .any(|m| m["metadata"]["kind"] == "reconsider_audit"));

    // 7. Protected path -> pending_approval -> /api/approvals/{id}/resolve (approve_once)
    let prot1 = call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        4,
        "pine_claim",
        json!({
            "resource": "file:src-tauri/Cargo.toml",
            "mode": "write",
            "reason": "bump dependency"
        }),
    )
    .await;
    assert_eq!(prot1["status"], "pending_approval");
    let approval_id = prot1["approval_id"].as_str().unwrap().to_string();

    let resolved: Value = client
        .post(format!("{base}/api/approvals/{approval_id}/resolve"))
        .json(&json!({ "decision": "approve_once" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resolved["status"], "approved_once");

    let prot2 = call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        5,
        "pine_claim",
        json!({
            "resource": "file:src-tauri/Cargo.toml",
            "mode": "write",
            "reason": "bump dependency"
        }),
    )
    .await;
    assert_eq!(prot2["status"], "granted");
    let prot_lease_id = prot2["lease"]["lease_id"].as_str().unwrap().to_string();
    call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        6,
        "pine_release",
        json!({ "lease_id": prot_lease_id }),
    )
    .await;

    // Next claim requires approval again since approve_once was consumed
    let prot3 = call_mcp_tool(
        &client,
        &mcp_url,
        "codex",
        &env.root,
        &sid_codex,
        7,
        "pine_claim",
        json!({ "resource": "file:src-tauri/Cargo.toml", "mode": "write" }),
    )
    .await;
    assert_eq!(prot3["status"], "pending_approval");
}

#[tokio::test]
async fn phase6_mcp_orchestration_and_proactive_thrashing() {
    let env = TestEnv::new("phase6_orch_proactive");
    let projects_file = env.root.join("projects.json");
    env.write_file(
        ".pineburst.json",
        &serde_json::to_string_pretty(&json!({
            "orchestration": {
                "enabled": true,
                "playbooks": {
                    "feature": {
                        "preferred_impl_tier": "standard",
                        "preferred_review_worker": "reviewer",
                        "require_doc_sync": true,
                        "prefer_minimal_diff": true
                    }
                }
            },
            "proactive": {
                "enabled": true,
                "max_per_hour": 6,
                "topic_cooldown_min": 30,
                "triggers": {
                    "thrashing": {
                        "enabled": true,
                        "failure_threshold": 3,
                        "window_min": 10
                    }
                }
            },
            "presets": [
                {
                    "id": "lever:fail-check",
                    "name": "Fail Check",
                    "scope": "global",
                    "title": "Failing Lever",
                    "kind": "lever",
                    "components": [
                        {
                            "type": "button",
                            "id": "boom",
                            "label": "Run Failing Check",
                            "command": "echo simulated_failure >&2; exit 1"
                        }
                    ]
                }
            ]
        }))
        .unwrap(),
    );

    let (_hub, port, client) =
        spawn_headless_hub_isolated(&env, &env.root, &projects_file, true).await;
    let base = format!("http://127.0.0.1:{port}");
    let mcp_url = format!("{base}/mcp");
    let sid = init_mcp_session(&client, &mcp_url, "claude-code", &env.root).await;

    // 1. Read pine://orchestration and pine://orchestration/playbooks, call prompts/get pine_orchestrate
    let orch = mcp_read_resource(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        2,
        "pine://orchestration",
    )
    .await;
    let orch_text = orch["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(orch_text.contains("Pineburst Orchestration Protocol"));
    assert!(orch_text.contains("5-Step Protocol"));

    let prompt_res = mcp_get_prompt(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        3,
        "pine_orchestrate",
        json!({ "task_type": "feature", "goal": "Verify orchestration pipeline" }),
    )
    .await;
    let prompt_text = prompt_res["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(prompt_text.contains("Verify orchestration pipeline"));

    let playbooks = mcp_read_resource(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        4,
        "pine://orchestration/playbooks",
    )
    .await;
    let pb_text = playbooks["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(pb_text.contains("feature"));
    assert!(pb_text.contains("[ACTIVE]"));

    // 2. Trigger 3 stream failures -> thrashing emits proactive_prompt Board card
    for call_id in 5..=7 {
        let run_res = call_mcp_tool(
            &client,
            &mcp_url,
            "claude-code",
            &env.root,
            &sid,
            call_id,
            "pine_run_lever",
            json!({ "widget_id": "fail-check", "button_id": "boom" }),
        )
        .await;
        assert_eq!(run_res["passed"], false);
    }

    let board: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let prompt_card = board
        .iter()
        .find(|m| m["metadata"]["kind"] == "proactive_prompt")
        .expect("thrashing must create proactive_prompt Board card");
    assert_eq!(prompt_card["metadata"]["trigger_id"], "thrashing");

    // 3. Proactive endpoints + pine_proactive_status MCP tool
    let snoozed: Value = client
        .post(format!("{base}/api/proactive/snooze"))
        .json(&json!({ "minutes": 60 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snoozed["snoozed_until"].is_string());

    let muted: Value = client
        .post(format!("{base}/api/proactive/mute"))
        .json(&json!({ "trigger_id": "thrashing", "muted": true }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(muted["muted_triggers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "thrashing"));

    let toggled: Value = client
        .post(format!("{base}/api/proactive/toggle"))
        .json(&json!({ "enabled": false }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(toggled["enabled"], false);

    let mcp_status = call_mcp_tool(
        &client,
        &mcp_url,
        "claude-code",
        &env.root,
        &sid,
        8,
        "pine_proactive_status",
        json!({}),
    )
    .await;
    assert_eq!(mcp_status["ok"], true);
    assert_eq!(mcp_status["status"]["enabled"], false);
    assert!(mcp_status["status"]["hourly_count"].as_u64().unwrap() >= 1);
    assert!(mcp_status["status"]["snoozed_until"].is_string());
    assert!(mcp_status["status"]["muted_triggers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "thrashing"));
}

#[test]
fn cli_setup_idempotency_doctor_and_uninstall_preserve_existing_configs() {
    let env = TestEnv::new("cli_setup_e2e");
    let home = env.root.join("home");
    let binary_arg = "/usr/local/bin/pine";

    let write_home_file = |rel: &str, content: &str| -> PathBuf {
        let p = home.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&p, content).expect("write fixture file");
        p
    };

    // 1. Pre-populate temp $HOME with existing unrelated MCP servers & Claude Code hooks
    let claude_mcp_path = write_home_file(
        ".claude.json",
        &serde_json::to_string_pretty(&json!({
            "theme": "dark",
            "mcpServers": {
                "other-server": {
                    "command": "npx",
                    "args": ["-y", "other-claude-mcp"]
                }
            }
        }))
        .unwrap(),
    );
    let claude_hooks_path = write_home_file(
        ".claude/settings.json",
        &serde_json::to_string_pretty(&json!({
            "permissions": {
                "allow": ["Bash(git status)"]
            },
            "hooks": {
                "PreToolUse": [
                    {
                        "matcher": "Bash",
                        "hooks": [
                            { "type": "command", "command": "echo unrelated-pre-hook" }
                        ]
                    }
                ],
                "PostToolUse": [
                    {
                        "matcher": "Edit",
                        "hooks": [
                            { "type": "command", "command": "echo unrelated-post-hook" }
                        ]
                    }
                ]
            }
        }))
        .unwrap(),
    );
    let codex_path = write_home_file(
        ".codex/config.toml",
        "model = \"o3\"\n\n[mcp_servers.other-server]\ncommand = \"other-codex-mcp\"\nargs = [\"--stdio\"]\n",
    );
    let cursor_path = write_home_file(
        ".cursor/mcp.json",
        &serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "other-server": {
                    "command": "other-cursor-mcp",
                    "args": ["--flag"]
                }
            }
        }))
        .unwrap(),
    );
    let opencode_path = write_home_file(
        ".config/opencode/opencode.json",
        &serde_json::to_string_pretty(&json!({
            "$schema": "https://opencode.ai/config.json",
            "mcp": {
                "other-server": {
                    "type": "local",
                    "command": ["other-opencode-mcp"],
                    "enabled": true
                }
            }
        }))
        .unwrap(),
    );
    let antigravity_path = write_home_file(
        ".gemini/antigravity/mcp_config.json",
        &serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "other-server": {
                    "command": "other-agy-mcp",
                    "args": []
                }
            }
        }))
        .unwrap(),
    );

    let run_pine = |args: &[&str]| -> Value {
        let out = Command::new(pine_bin())
            .args(args)
            .env("HOME", &home)
            .output()
            .expect("execute pine binary");
        assert!(
            out.status.success(),
            "pine {:?} failed with status {:?}\nstdout: {}\nstderr: {}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "invalid JSON from pine {:?}: {e}\nstdout: {}",
                args,
                String::from_utf8_lossy(&out.stdout)
            )
        })
    };

    let home_str = home.to_str().expect("utf-8 temp home path");

    // 2. Run `pine setup --agent all --hooks --home <temp_home> --binary /usr/local/bin/pine --json`
    let setup1 = run_pine(&[
        "setup",
        "--agent",
        "all",
        "--hooks",
        "--home",
        home_str,
        "--binary",
        binary_arg,
        "--json",
    ]);
    assert_eq!(setup1["ok"], true);
    assert_eq!(setup1["hooks"], true);
    assert_eq!(setup1["binary"], binary_arg);
    assert_eq!(setup1["selected_clients"].as_array().unwrap().len(), 5);

    // Verify all 5 clients have pineburst configured AND pre-existing entries remain intact
    let claude_mcp: Value =
        serde_json::from_str(&fs::read_to_string(&claude_mcp_path).unwrap()).unwrap();
    assert_eq!(claude_mcp["theme"], "dark");
    assert_eq!(claude_mcp["mcpServers"]["other-server"]["command"], "npx");
    assert_eq!(
        claude_mcp["mcpServers"]["pineburst"]["command"],
        binary_arg
    );
    assert_eq!(
        claude_mcp["mcpServers"]["pineburst"]["args"],
        json!(["--mcp-stdio", "--agent", "claude-code"])
    );

    let count_hooks = |arr: &Vec<Value>, substr: &str| -> usize {
        arr.iter()
            .filter(|entry| {
                entry["hooks"]
                    .as_array()
                    .is_some_and(|inner| {
                        inner.iter().any(|h| {
                            h["command"]
                                .as_str()
                                .is_some_and(|c| c.contains(substr))
                        })
                    })
            })
            .count()
    };

    let claude_hooks: Value =
        serde_json::from_str(&fs::read_to_string(&claude_hooks_path).unwrap()).unwrap();
    assert_eq!(claude_hooks["permissions"]["allow"], json!(["Bash(git status)"]));
    let pre1 = claude_hooks["hooks"]["PreToolUse"].as_array().unwrap();
    let post1 = claude_hooks["hooks"]["PostToolUse"].as_array().unwrap();
    assert_eq!(count_hooks(pre1, "unrelated-pre-hook"), 1);
    assert_eq!(count_hooks(pre1, "/pulse"), 1);
    assert_eq!(count_hooks(post1, "unrelated-post-hook"), 1);
    assert_eq!(count_hooks(post1, "/pulse"), 1);

    let codex_raw1 = fs::read_to_string(&codex_path).unwrap();
    assert!(codex_raw1.contains("model = \"o3\""));
    assert_eq!(codex_raw1.matches("[mcp_servers.other-server]").count(), 1);
    assert!(codex_raw1.contains("command = \"other-codex-mcp\""));
    assert_eq!(codex_raw1.matches("[mcp_servers.pineburst]").count(), 1);
    assert!(codex_raw1.contains("command = \"/usr/local/bin/pine\""));
    assert!(codex_raw1.contains("args = [\"--mcp-stdio\", \"--agent\", \"codex\"]"));

    let cursor_mcp: Value =
        serde_json::from_str(&fs::read_to_string(&cursor_path).unwrap()).unwrap();
    assert_eq!(
        cursor_mcp["mcpServers"]["other-server"]["command"],
        "other-cursor-mcp"
    );
    assert_eq!(
        cursor_mcp["mcpServers"]["pineburst"]["command"],
        binary_arg
    );
    assert_eq!(
        cursor_mcp["mcpServers"]["pineburst"]["args"],
        json!(["--mcp-stdio", "--agent", "cursor"])
    );

    let opencode_mcp: Value =
        serde_json::from_str(&fs::read_to_string(&opencode_path).unwrap()).unwrap();
    assert_eq!(
        opencode_mcp["$schema"],
        "https://opencode.ai/config.json"
    );
    assert_eq!(
        opencode_mcp["mcp"]["other-server"]["command"],
        json!(["other-opencode-mcp"])
    );
    assert_eq!(
        opencode_mcp["mcp"]["pineburst"]["command"],
        json!([binary_arg, "--mcp-stdio", "--agent", "opencode"])
    );
    assert_eq!(opencode_mcp["mcp"]["pineburst"]["enabled"], true);

    let agy_mcp: Value =
        serde_json::from_str(&fs::read_to_string(&antigravity_path).unwrap()).unwrap();
    assert_eq!(
        agy_mcp["mcpServers"]["other-server"]["command"],
        "other-agy-mcp"
    );
    assert_eq!(agy_mcp["mcpServers"]["pineburst"]["command"], binary_arg);
    assert_eq!(
        agy_mcp["mcpServers"]["pineburst"]["args"],
        json!(["--mcp-stdio", "--agent", "antigravity"])
    );

    // 3. Re-run `pine setup --agent all --hooks ...` -> verify idempotency
    let setup2 = run_pine(&[
        "setup", "--agent", "all", "--mode", "full", "--home", home_str, "--binary", binary_arg,
        "--json",
    ]);
    assert_eq!(setup2["ok"], true);
    assert_eq!(setup2["mode"], "full");
    assert!(setup2["changes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["action"] == "unchanged"));

    let claude_hooks2: Value =
        serde_json::from_str(&fs::read_to_string(&claude_hooks_path).unwrap()).unwrap();
    let pre2 = claude_hooks2["hooks"]["PreToolUse"].as_array().unwrap();
    let post2 = claude_hooks2["hooks"]["PostToolUse"].as_array().unwrap();
    assert_eq!(count_hooks(pre2, "/pulse"), 1, "PreToolUse Pineburst hook must not duplicate");
    assert_eq!(count_hooks(post2, "/pulse"), 1, "PostToolUse Pineburst hook must not duplicate");
    assert_eq!(count_hooks(pre2, "unrelated-pre-hook"), 1);
    assert_eq!(count_hooks(post2, "unrelated-post-hook"), 1);

    let codex_raw2 = fs::read_to_string(&codex_path).unwrap();
    assert_eq!(
        codex_raw2.matches("[mcp_servers.pineburst]").count(),
        1,
        "Codex [mcp_servers.pineburst] section must not duplicate"
    );
    assert_eq!(codex_raw2, codex_raw1);

    // 4. Run `pine doctor --home <temp_home> --json`
    let doctor = run_pine(&["doctor", "--home", home_str, "--json"]);
    let doctor_clients = doctor["clients"].as_array().unwrap();
    assert_eq!(doctor_clients.len(), 5);
    for expected_client in ["claude-code", "codex", "cursor", "open-code", "antigravity"] {
        let entry = doctor_clients
            .iter()
            .find(|c| c["client"] == expected_client)
            .unwrap_or_else(|| panic!("missing {expected_client} in doctor output"));
        assert_eq!(entry["skill_up_to_date"], true);
        assert_eq!(entry["mcp_file_exists"], true);
        assert_eq!(entry["mcp_configured"], true);
        assert_eq!(entry["mcp_command"], binary_arg);
        assert!(entry["error"].is_null());
        if expected_client == "claude-code" {
            assert_eq!(entry["hooks_file_exists"], true);
            assert_eq!(entry["pre_tool_use_hook"], true);
            assert_eq!(entry["post_tool_use_hook"], true);
        }
    }

    // 5. Run `pine uninstall --agent all --home <temp_home> --json`
    let uninstall = run_pine(&["uninstall", "--agent", "all", "--home", home_str, "--json"]);
    assert_eq!(uninstall["ok"], true);
    assert!(uninstall["changes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["action"] == "removed"));

    // Verify pineburst MCP + Pulse hooks removed while other-server & unrelated hooks remain intact
    let claude_mcp_after: Value =
        serde_json::from_str(&fs::read_to_string(&claude_mcp_path).unwrap()).unwrap();
    assert!(claude_mcp_after["mcpServers"].get("pineburst").is_none());
    assert_eq!(
        claude_mcp_after["mcpServers"]["other-server"]["command"],
        "npx"
    );
    assert_eq!(claude_mcp_after["theme"], "dark");

    let claude_hooks_after: Value =
        serde_json::from_str(&fs::read_to_string(&claude_hooks_path).unwrap()).unwrap();
    assert_eq!(
        claude_hooks_after["permissions"]["allow"],
        json!(["Bash(git status)"])
    );
    let pre_after = claude_hooks_after["hooks"]["PreToolUse"].as_array().unwrap();
    let post_after = claude_hooks_after["hooks"]["PostToolUse"].as_array().unwrap();
    assert_eq!(count_hooks(pre_after, "/pulse"), 0);
    assert_eq!(count_hooks(post_after, "/pulse"), 0);
    assert_eq!(count_hooks(pre_after, "unrelated-pre-hook"), 1);
    assert_eq!(count_hooks(post_after, "unrelated-post-hook"), 1);

    let codex_after = fs::read_to_string(&codex_path).unwrap();
    assert!(!codex_after.contains("pineburst"));
    assert_eq!(codex_after.matches("[mcp_servers.other-server]").count(), 1);
    assert!(codex_after.contains("model = \"o3\""));

    let cursor_after: Value =
        serde_json::from_str(&fs::read_to_string(&cursor_path).unwrap()).unwrap();
    assert!(cursor_after["mcpServers"].get("pineburst").is_none());
    assert_eq!(
        cursor_after["mcpServers"]["other-server"]["command"],
        "other-cursor-mcp"
    );

    let opencode_after: Value =
        serde_json::from_str(&fs::read_to_string(&opencode_path).unwrap()).unwrap();
    assert!(opencode_after["mcp"].get("pineburst").is_none());
    assert_eq!(
        opencode_after["mcp"]["other-server"]["command"],
        json!(["other-opencode-mcp"])
    );

    let agy_after: Value =
        serde_json::from_str(&fs::read_to_string(&antigravity_path).unwrap()).unwrap();
    assert!(agy_after["mcpServers"].get("pineburst").is_none());
    assert_eq!(
        agy_after["mcpServers"]["other-server"]["command"],
        "other-agy-mcp"
    );
}

#[tokio::test]
async fn worktree_landing_http_and_mcp_require_authorized_mutations() {
    use std::sync::Arc;

    use axum::{
        body::{to_bytes, Body},
        http::{HeaderMap, Request, StatusCode},
        Router,
    };
    use pineburst_lib::{
        hub::build_router, state::HubState, worker_pool::sync_workers_from_config,
    };
    use tower::ServiceExt;

    async fn send(
        router: &Router,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, HeaderMap, Value) {
        let mut request = Request::builder()
            .uri(path)
            .header("Host", "localhost")
            .header("Accept", "application/json, text/event-stream");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = if let Some(body) = body {
            request
                .method("POST")
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
        } else {
            request.body(Body::empty())
        }
        .unwrap();
        let (parts, body) = router.clone().oneshot(request).await.unwrap().into_parts();
        let body = to_bytes(body, 1024 * 1024).await.unwrap();
        let parsed = if body.is_empty() {
            Value::Null
        } else {
            parse_sse_first_json(std::str::from_utf8(&body).unwrap())
        };
        (parts.status, parts.headers, parsed)
    }

    let env = TestEnv::new("worktree-landing");
    run_git(&env.root, &["init", "-b", "main"]);
    run_git(&env.root, &["config", "user.email", "test@example.com"]);
    run_git(&env.root, &["config", "user.name", "Test"]);
    env.write_file("tracked.txt", "base\n");
    run_git(&env.root, &["add", "."]);
    run_git(&env.root, &["commit", "-m", "base"]);
    let source = env.root.join(".pineburst-worktrees/worker");
    run_git(
        &env.root,
        &[
            "worktree",
            "add",
            "-b",
            "pineburst/worker",
            source.to_str().unwrap(),
        ],
    );
    env.write_file(".pineburst-worktrees/worker/tracked.txt", "worker\n");
    let config = serde_json::from_value(json!({
        "worker_pool": {
            "workers": [{
                "id": "worker", "display_name": "Worker", "role": "Tester", "auto_worktree": true,
                "runner": { "type": "cli", "command": "true" }
            }]
        }
    }))
    .unwrap();
    let state = Arc::new(HubState::new(env.root.clone(), 0, config));
    sync_workers_from_config(&state);
    let router = build_router(state.clone());

    let request = json!({ "worktree_path": source });
    let (status, _, preview) = send(
        &router,
        "/api/worktrees/preflight",
        Some(request.clone()),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["target_branch"], "main");
    assert_eq!(preview["changed_files"], json!(["tracked.txt"]));
    assert_eq!(preview["can_land_squash"], true);
    assert_eq!(
        fs::read_to_string(env.root.join("tracked.txt")).unwrap(),
        "base\n"
    );
    for busy in [
        pineburst_lib::models::WorkerStatus::Running,
        pineburst_lib::models::WorkerStatus::Verifying,
    ] {
        state.workers.get_mut("worker").unwrap().status = busy;
        let (status, _, _) = send(
            &router,
            "/api/worktrees/discard",
            Some(request.clone()),
            &[],
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(source.is_dir());
    }
    state.workers.get_mut("worker").unwrap().status = pineburst_lib::models::WorkerStatus::Standby;

    let (status, headers, _) = send(
        &router,
        "/mcp",
        Some(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26", "capabilities": {},
                "clientInfo": { "name": "landing-test", "version": "1.0.0" }
            }
        })),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session = [(
        "mcp-session-id",
        headers["mcp-session-id"].to_str().unwrap(),
    )];
    let (status, _, _) = send(
        &router,
        "/mcp",
        Some(json!({
            "jsonrpc": "2.0", "method": "notifications/initialized"
        })),
        &session,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    for (id, name, args, expected_error) in [
        (11, "pine_worktree_preflight", request.clone(), false),
        (
            12,
            "pine_worktree_land",
            json!({ "worktree_path": source, "mode": "apply_patch" }),
            true,
        ),
        (
            13,
            "pine_worktree_discard",
            json!({ "worktree_path": source, "confirmed": false }),
            true,
        ),
    ] {
        let (status, _, reply) = send(
            &router,
            "/mcp",
            Some(json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": { "name": name, "arguments": args },
            })),
            &session,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let result = &reply["result"];
        let message = result["content"][0]["text"].as_str().unwrap();
        if expected_error {
            assert_eq!(result["isError"], true, "{reply}");
            assert!(message.contains("confirmed"));
        } else {
            assert_ne!(result["isError"], true, "{reply}");
            assert_eq!(serde_json::from_str::<Value>(message).unwrap(), preview);
        }
        assert!(source.is_dir());
    }

    let (status, _, _) = send(
        &router,
        "/api/worktrees/discard",
        Some(request),
        &[("Origin", "https://example.invalid")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, response) = send(
        &router,
        "/api/worktrees/land",
        Some(json!({ "worktree_path": source, "mode": "apply_patch" })),
        &[("Origin", "http://localhost:1420")],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["status"], "landed");
    assert_eq!(response["cleaned_up"], true);
    assert!(!source.exists());
    assert_eq!(
        fs::read_to_string(env.root.join("tracked.txt")).unwrap(),
        "worker\n"
    );
    run_git(&env.root, &["diff", "--cached", "--exit-code"]);

    let second = env.root.join(".pineburst-worktrees/second");
    run_git(
        &env.root,
        &[
            "worktree",
            "add",
            "-b",
            "pineburst/second",
            second.to_str().unwrap(),
        ],
    );
    let (status, _, discarded) = send(
        &router,
        "/mcp",
        Some(json!({
            "jsonrpc": "2.0", "id": 14, "method": "tools/call",
            "params": {
                "name": "pine_worktree_discard",
                "arguments": { "worktree_path": second, "confirmed": true }
            },
        })),
        &session,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(discarded["result"]["isError"], true, "{discarded}");
    assert_eq!(discarded["result"]["content"][0]["text"], "\"discarded\"");
    assert!(!second.exists());
    let (status, _, board) = send(&router, "/api/board", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<_> = board
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|msg| msg["metadata"]["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"worktree_landed"));
    assert!(kinds.contains(&"worktree_discarded"));
}

#[tokio::test]
async fn on_demand_cli_discovers_tools_calls_and_forwards_project_identity() {
    let env = TestEnv::new("on-demand");
    env.write_file("src/example.txt", "example\n");
    let projects = env.root.join(".projects-test.json");
    let (_hub, port, client) = spawn_headless_hub_isolated(&env, &env.root, &projects, true).await;

    let invoke = |args: &[&str]| {
        let mut command = Command::new(pine_bin());
        command
            .args(args)
            .arg("--port")
            .arg(port.to_string())
            .arg("--cwd")
            .arg(&env.root)
            .arg("--agent")
            .arg("on-demand-test")
            .env("PINEBURST_NO_AUTOLAUNCH", "1");
        command
    };
    let protocol = invoke(&[
        "protocol",
        "--goal",
        "Check this project",
        "--task-type",
        "feature",
    ])
    .output()
    .unwrap();
    assert!(
        protocol.status.success(),
        "{}",
        String::from_utf8_lossy(&protocol.stderr)
    );
    assert!(String::from_utf8_lossy(&protocol.stdout).contains("Check this project"));

    let tools = invoke(&["tools", "--json"]).output().unwrap();
    assert!(
        tools.status.success(),
        "{}",
        String::from_utf8_lossy(&tools.stderr)
    );
    let schemas: Vec<Value> = serde_json::from_slice(&tools.stdout).unwrap();
    assert!(schemas
        .iter()
        .any(|tool| tool["name"] == "pine_catalog" && tool["inputSchema"].is_object()));

    let catalog = invoke(&["call", "pine_catalog", "{}", "--raw"])
        .output()
        .unwrap();
    assert!(
        catalog.status.success(),
        "{}",
        String::from_utf8_lossy(&catalog.stderr)
    );
    assert!(serde_json::from_slice::<Value>(&catalog.stdout).unwrap()["content"].is_array());

    let error = invoke(&[
        "call",
        "pine_worktree_discard",
        r#"{"worktree_path":"unapproved"}"#,
    ])
    .output()
    .unwrap();
    assert_eq!(error.status.code(), Some(1));
    assert!(!error.stderr.is_empty());

    use std::io::Write;
    let mut post = invoke(&["call", "pine_board_post", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    post.stdin
        .take()
        .unwrap()
        .write_all(br#"{"content":"Test from standard input"}"#)
        .unwrap();
    let post = post.wait_with_output().unwrap();
    assert!(
        post.status.success(),
        "{}",
        String::from_utf8_lossy(&post.stderr)
    );

    let snapshot: Value = client
        .get(format!("http://127.0.0.1:{port}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let agent = snapshot["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["id"] == "on-demand-test")
        .unwrap();
    assert_eq!(
        Path::new(agent["cwd"].as_str().unwrap()),
        env.root.canonicalize().unwrap()
    );
    assert!(snapshot["board"].as_array().unwrap().iter().any(|message| {
        message["from_agent"] == "on-demand-test"
            && message["content"] == "Test from standard input"
    }));
}

#[tokio::test]
async fn inline_reviews_persist_across_restart_and_resolve_via_cli() {
    let env = TestEnv::new("review-queue");
    env.write_file("sample.txt", "first line\nsecond line\n");
    let (hub, port, client) = spawn_headless_hub(&env).await;
    let review: Value = client
        .post(format!("http://127.0.0.1:{port}/api/reviews"))
        .json(&json!({
            "path": "sample.txt", "start_line": 2, "end_line": 2,
            "snippet": "second line", "comment": "Clarify this line."
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(review["status"], "open");
    let id = review["id"].as_str().unwrap();
    assert!(env.root.join(".pineburst/reviews.json").is_file());
    drop(hub);

    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let invoke = |name: &str, args: Value| {
        let output = Command::new(pine_bin())
            .args(["call", name, &args.to_string()])
            .arg("--port")
            .arg(port.to_string())
            .arg("--cwd")
            .arg(&env.root)
            .args(["--agent", "review-agent"])
            .env("PINEBURST_NO_AUTOLAUNCH", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let pulled = invoke("pine_review_pull", json!({"path":"sample.txt"}));
    assert_eq!(pulled[0]["id"], id);
    assert_eq!(pulled[0]["snippet"], "second line");
    let resolved = invoke(
        "pine_review_resolve",
        json!({"ids":[id], "note":"Clarified"}),
    );
    assert_eq!(resolved[0]["resolved_by"], "review-agent");
    assert_eq!(invoke("pine_review_pull", json!({})), json!([]));

    let base = format!("http://127.0.0.1:{port}/api/reviews");
    let all: Value = client
        .get(format!("{base}?status=all"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(all[0]["resolution_note"], "Clarified");
    assert!(client
        .delete(format!("{base}/{id}"))
        .send()
        .await
        .unwrap()
        .json::<bool>()
        .await
        .unwrap());
}

#[test]
fn default_setup_installs_only_skills_and_doctor_is_healthy_on_standby() {
    let env = TestEnv::new("skill-only");
    let home = env.root.join("home");
    let unrelated = env.write_file(
        "home/.codex/skills/other/SKILL.md",
        "---\nname: other\n---\n",
    );
    let existing = env.write_file("home/.claude/settings.json", r#"{"model":"existing"}"#);
    let invoke = |args: &[&str]| {
        let output = Command::new(pine_bin())
            .args(args)
            .arg("--home")
            .arg(&home)
            .arg("--json")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let setup = invoke(&["setup", "--agent", "all"]);
    assert_eq!(setup["mode"], "skill-only");
    let changes = setup["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 5);
    assert!(changes
        .iter()
        .all(|change| change["kind"] == "skill" && change["action"] == "created"));
    for directory in [
        ".claude",
        ".codex",
        ".cursor",
        ".config/opencode",
        ".agents",
    ] {
        assert!(home
            .join(directory)
            .join("skills/run-in-pine/SKILL.md")
            .is_file());
    }
    for config in [
        ".claude.json",
        ".codex/config.toml",
        ".cursor/mcp.json",
        ".config/opencode/opencode.json",
        ".gemini/antigravity/mcp_config.json",
    ] {
        assert!(!home.join(config).exists());
    }
    assert_eq!(
        fs::read_to_string(&existing).unwrap(),
        r#"{"model":"existing"}"#
    );
    let report = invoke(&["doctor", "--port", &free_port().to_string()]);
    assert_eq!(report["ok"], true);
    assert_eq!(report["hub"]["reachable"], false);
    assert!(report["clients"]
        .as_array()
        .unwrap()
        .iter()
        .all(|client| client["skill_up_to_date"] == true));

    let _ = invoke(&["uninstall", "--agent", "all"]);
    assert!(unrelated.is_file());
    assert!(!home.join(".codex/skills/run-in-pine").exists());
    assert_eq!(
        fs::read_to_string(existing).unwrap(),
        r#"{"model":"existing"}"#
    );
}

#[tokio::test]
async fn worker_card_updates_in_place_and_releases_auto_claim_even_on_cancel() {
    let env = TestEnv::new("worker-card");
    env.write_file("sample.txt", "base\n");
    let (_hub, port, client) = spawn_headless_hub(&env).await;
    let base = format!("http://127.0.0.1:{port}");
    let create_worker = |id, script| {
        client.post(format!("{base}/api/workers")).json(&json!({
            "id": id, "display_name": id, "role": "test",
            "runner": { "type": "cli", "command": "sh", "args": ["-c", script] }
        }))
    };
    create_worker(
        "evidence",
        "printf '%02000d\\n\\nShort conclusion\\nSecond line\\nThird line\\nFourth line\\n' 0",
    )
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap();
    let mut events = open_sse_stream(&client, &base).await;
    let job: Value = client
        .post(format!("{base}/api/workers/dispatch"))
        .json(&json!({
            "worker_id": "evidence", "task": "Run report", "related_path": "sample.txt",
            "verify_cmd": "printf verified", "wait_for_result": true,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(job["status"], "verified");
    assert!(job["summary"].as_str().unwrap().chars().count() >= 1500);
    let board: Vec<Value> = client
        .get(format!("{base}/api/board"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        board
            .iter()
            .filter(|message| message["metadata"]["kind"] == "worker_evidence")
            .count(),
        1
    );
    let card = board
        .iter()
        .find(|message| message["metadata"]["job_id"] == job["job_id"])
        .unwrap();
    assert_eq!(card["metadata"]["stream_run_id"], job["stream_run_id"]);
    let updates = collect_sse_until(&mut events, Duration::from_secs(4), |events| {
        events.iter().any(|event| {
            event["type"] == "board_message_updated"
                && event["payload"]["id"] == card["id"]
                && event["payload"]["metadata"]["status"] == "verified"
        })
    }).await;
    for phase in ["running", "verifying", "verified"] {
        assert!(updates.iter().any(|event| {
            event["payload"]["id"] == card["id"]
                && event["payload"]["metadata"]["status"] == phase
        }), "Missing Board phase {phase}");
    }

    let summary = card["content"].as_str().unwrap();
    assert!(summary.contains("Short conclusion"));
    assert!(summary.chars().count() <= 280 && summary.lines().count() <= 3);
    let snapshot: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snapshot["leases"], json!([]));
    assert_eq!(
        snapshot["worker_pool"]["jobs"][0]["board_message_id"],
        card["id"]
    );

    create_worker("cancellable", "sleep 40")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let job: Value = client
        .post(format!("{base}/api/workers/dispatch"))
        .json(&json!({
            "worker_id": "cancellable", "task": "Wait for cancellation",
            "related_path": "sample.txt", "wait_for_result": false,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let snapshot: Value = client
        .get(format!("{base}/api/snapshot"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(snapshot["leases"].as_array().unwrap().iter().any(|lease| {
        lease["resource"] == "file:sample.txt" && lease["agent_id"] == "cancellable"
    }));
    let run_id = job["stream_run_id"].as_str().unwrap();
    client
        .post(format!("{base}/api/stream/{run_id}/cancel"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let snapshot: Value = client
            .get(format!("{base}/api/snapshot"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if snapshot["leases"] == json!([]) {
            assert!(snapshot["worker_pool"]["jobs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["job_id"] == job["job_id"] && entry["status"] == "failed"));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "cancelled worker leaked its file lease"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

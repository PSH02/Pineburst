use std::io::Read;
use std::path::PathBuf;

use clap::Args;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE};
use serde_json::{json, Map, Value};

use crate::stdio_proxy::{
    build_base_headers, ensure_hub_running, resolve_effective_cwd, resolve_hub_port,
    HEADER_MCP_SESSION_ID,
};

const PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, Clone, Args)]
pub struct ConnectionArgs {
    /// Agent identity shown in Pineburst (inferred from PINEBURST_AGENT / TERM_PROGRAM if omitted)
    #[arg(long)]
    pub agent: Option<String>,
    /// Project directory (defaults to the current directory)
    #[arg(long)]
    pub cwd: Option<PathBuf>,
    /// Override the discovered Hub port
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
    pub port: Option<u16>,
    /// Start a headless Hub when no Hub is running
    #[arg(long)]
    pub headless: bool,
}

fn infer_cli_agent_name(explicit: Option<&str>) -> String {
    if let Some(a) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return a.to_string();
    }
    if let Ok(env_agent) = std::env::var("PINEBURST_AGENT") {
        let t = env_agent.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    if std::env::var_os("ANTIGRAVITY_AGENT").is_some()
        || std::env::var("TERM_PROGRAM")
            .ok()
            .is_some_and(|v| v.to_ascii_lowercase().contains("antigravity"))
    {
        return "antigravity".to_string();
    }
    if std::env::var_os("CLAUDECODE").is_some() || std::env::var_os("CLAUDE_CODE").is_some() {
        return "claude-code".to_string();
    }
    if std::env::var_os("OPENCODE").is_some() {
        return "opencode".to_string();
    }
    if std::env::var_os("CODEX_CLI").is_some() {
        return "codex".to_string();
    }
    if let Ok(tp) = std::env::var("TERM_PROGRAM") {
        let lower = tp.to_ascii_lowercase();
        if lower.contains("cursor") {
            return "cursor".to_string();
        }
    }
    "agent".to_string()
}

#[derive(Debug, Clone, Args)]
pub struct CallArgs {
    /// MCP tool name
    pub tool: String,
    /// JSON object (defaults to {})
    pub args: Option<String>,
    /// Read JSON from standard input
    #[arg(long, conflicts_with = "args")]
    pub stdin: bool,
    /// Print the MCP result as JSON
    #[arg(long)]
    pub raw: bool,
    #[command(flatten)]
    pub connection: ConnectionArgs,
}

#[derive(Debug, Clone, Args)]
pub struct RunArgs {
    /// Goal for the Core orchestration engine
    pub goal: String,
    /// Playbook key (feature, bugfix, refactor, review, or a custom key); inferred when omitted
    #[arg(long)]
    pub playbook: Option<String>,
    /// Execution mode: single | parallel_subtasks | race
    #[arg(long, value_parser = ["single", "parallel_subtasks", "race"])]
    pub mode: Option<String>,
    /// Focus path(s) to orient on and lease (repeatable)
    #[arg(long = "focus")]
    pub focus_paths: Vec<String>,
    /// Verification command run after each worker attempt
    #[arg(long)]
    pub verify_cmd: Option<String>,
    /// Wait until the run stops (ready_to_land / awaiting_approval / failed)
    #[arg(long)]
    pub wait: bool,
    /// Print the full run JSON
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub connection: ConnectionArgs,
}

/// Build `pine_orchestrate_run` arguments from CLI flags.
pub fn run_arguments(args: &RunArgs) -> Map<String, Value> {
    let mut arguments = Map::new();
    arguments.insert("goal".into(), json!(args.goal));
    if let Some(p) = args.playbook.as_deref().filter(|p| !p.trim().is_empty()) {
        arguments.insert("task_type".into(), json!(p));
    }
    if let Some(m) = args.mode.as_deref() {
        arguments.insert("mode".into(), json!(m));
    }
    if !args.focus_paths.is_empty() {
        arguments.insert("focus_paths".into(), json!(args.focus_paths));
    }
    if let Some(v) = args.verify_cmd.as_deref() {
        arguments.insert("verify_cmd".into(), json!(v));
    }
    arguments.insert("wait_for_result".into(), json!(args.wait));
    arguments
}

#[derive(Debug, Clone, Args)]
pub struct ProtocolArgs {
    #[arg(long)]
    pub task_type: Option<String>,
    #[arg(long)]
    pub goal: Option<String>,
    #[command(flatten)]
    pub connection: ConnectionArgs,
}

#[derive(Debug, Clone, Args)]
pub struct ToolsArgs {
    /// Print tool descriptions and argument schemas as JSON
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub connection: ConnectionArgs,
}

struct Session {
    client: reqwest::Client,
    url: String,
    headers: HeaderMap,
    id: u32,
}

impl Session {
    async fn connect(args: ConnectionArgs) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(string_error)?;
        let cwd = resolve_effective_cwd(args.cwd);
        let port = resolve_hub_port(&client, args.port).await;
        ensure_hub_running(&client, port, cwd.as_ref(), args.headless).await?;
        let resolved_agent = infer_cli_agent_name(args.agent.as_deref());
        let mut headers = build_base_headers(
            &resolved_agent,
            cwd.as_ref().map(|p| p.to_string_lossy()).as_deref(),
            None,
        );
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        );
        let mut session = Self {
            client,
            headers,
            url: format!("http://127.0.0.1:{port}/mcp"),
            id: 0,
        };
        if let Err(error) = session.initialize().await {
            return session.finish(Err(error)).await;
        }
        Ok(session)
    }

    async fn initialize(&mut self) -> Result<(), String> {
        let result = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "pine-cli", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        let version = result["protocolVersion"]
            .as_str()
            .unwrap_or(PROTOCOL_VERSION);
        self.headers.insert(
            "mcp-protocol-version",
            HeaderValue::from_str(version).map_err(string_error)?,
        );
        self.post(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(())
    }

    async fn post(&self, message: Value) -> Result<reqwest::Response, String> {
        let response = self
            .client
            .post(&self.url)
            .headers(self.headers.clone())
            .json(&message)
            .send()
            .await
            .map_err(string_error)?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        Err(format!(
            "Pineburst returned HTTP {status}: {}",
            response.text().await.unwrap_or_default()
        ))
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        let response = self
            .post(json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}))
            .await?;
        if let Some(session_id) = response.headers().get(HEADER_MCP_SESSION_ID) {
            self.headers
                .insert(HEADER_MCP_SESSION_ID, session_id.clone());
        }
        let result = read_response(response, self.id).await?;
        if let Some(error) = result.get("error") {
            return Err(format!("{method}: {error}"));
        }
        result
            .get("result")
            .cloned()
            .ok_or_else(|| format!("{method}: missing MCP result"))
    }

    async fn finish<T>(self, result: Result<T, String>) -> Result<T, String> {
        if self.headers.contains_key(HEADER_MCP_SESSION_ID) {
            let close = self
                .client
                .delete(&self.url)
                .headers(self.headers)
                .timeout(std::time::Duration::from_secs(3))
                .send()
                .await;
            if let Err(error) = close.and_then(reqwest::Response::error_for_status) {
                tracing::warn!(%error, "Could not close Pineburst MCP session");
            }
        }
        result
    }
}

fn string_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn read_response(mut response: reqwest::Response, id: u32) -> Result<Value, String> {
    let sse = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    if !sse {
        return response.json().await.map_err(string_error);
    }

    let mut buffer = Vec::new();
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(string_error)? {
        buffer.extend_from_slice(&chunk);
        while let Some(end) = buffer.iter().position(|&byte| byte == b'\n') {
            let line = buffer.drain(..=end).collect::<Vec<_>>();
            let line = line.strip_suffix(b"\r\n").unwrap_or(&line[..end]);
            if let Some(value) = line.strip_prefix(b"data:") {
                data.extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
                data.push(b'\n');
            } else if line.is_empty() && !data.is_empty() {
                if data.iter().all(u8::is_ascii_whitespace) {
                    data.clear();
                    continue;
                }
                let value = serde_json::from_slice::<Value>(&data).map_err(string_error)?;
                data.clear();
                if value["id"] == id {
                    return Ok(value);
                }
            }
        }
    }
    Err("Pineburst closed the stream before replying".into())
}

fn text_blocks(result: &Value, key: &str) -> String {
    result[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| {
            if key == "messages" {
                block["content"]["text"].as_str()
            } else {
                block["text"].as_str()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub async fn call(args: CallArgs) -> Result<(), String> {
    let raw_args = if args.stdin {
        let mut input = String::new();
        std::io::stdin()
            .read_to_string(&mut input)
            .map_err(string_error)?;
        input
    } else {
        args.args.unwrap_or_else(|| "{}".into())
    };
    let arguments: Map<String, Value> = serde_json::from_str(&raw_args)
        .map_err(|e| format!("Expected a JSON object for tool arguments: {e}"))?;
    let mut session = Session::connect(args.connection).await?;
    let result = session
        .request(
            "tools/call",
            json!({"name": args.tool, "arguments": arguments}),
        )
        .await;
    let result = session.finish(result).await?;
    let text = text_blocks(&result, "content");
    if result["isError"] == true {
        return Err(if text.is_empty() {
            result.to_string()
        } else {
            text
        });
    }
    if args.raw {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).map_err(string_error)?
        );
    } else if !text.is_empty() {
        println!("{text}");
    }
    Ok(())
}

pub async fn run(args: RunArgs) -> Result<(), String> {
    let arguments = run_arguments(&args);
    let json_out = args.json;
    let mut session = Session::connect(args.connection).await?;
    let result = session
        .request(
            "tools/call",
            json!({"name": "pine_orchestrate_run", "arguments": arguments}),
        )
        .await;
    let result = session.finish(result).await?;
    let text = text_blocks(&result, "content");
    if result["isError"] == true {
        return Err(if text.is_empty() { result.to_string() } else { text });
    }
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if json_out || payload.is_null() {
        println!("{text}");
        return Ok(());
    }
    let run = &payload["run"];
    println!(
        "run {}  phase={}  playbook={}  mode={}",
        run["run_id"].as_str().unwrap_or("?"),
        run["phase"].as_str().unwrap_or("?"),
        run["playbook"].as_str().unwrap_or("?"),
        run["mode"].as_str().unwrap_or("?"),
    );
    for st in run["subtasks"].as_array().into_iter().flatten() {
        println!(
            "  - [{}] {} ({})",
            st["status"].as_str().unwrap_or("?"),
            st["task"].as_str().unwrap_or("").lines().next().unwrap_or(""),
            st["worker_id"].as_str().unwrap_or("-"),
        );
    }
    for w in run["warnings"].as_array().into_iter().flatten() {
        println!("  ! {}", w.as_str().unwrap_or(""));
    }
    if let Some(handoff) = run["agent_handoff"].as_str() {
        println!("\n{handoff}");
    }
    if let Some(next) = payload["next"].as_str() {
        println!("next: {next}");
    }
    Ok(())
}

pub async fn protocol(args: ProtocolArgs) -> Result<(), String> {
    let mut arguments = Map::new();
    if let Some(task_type) = args.task_type {
        arguments.insert("task_type".into(), json!(task_type));
    }
    if let Some(goal) = args.goal {
        arguments.insert("goal".into(), json!(goal));
    }
    let mut session = Session::connect(args.connection).await?;
    let result = session
        .request(
            "prompts/get",
            json!({"name": "pine_orchestrate", "arguments": arguments}),
        )
        .await;
    let result = session.finish(result).await?;
    println!("{}", text_blocks(&result, "messages"));
    Ok(())
}

pub async fn tools(args: ToolsArgs) -> Result<(), String> {
    let mut session = Session::connect(args.connection).await?;
    let result = async {
        let mut tools = Vec::new();
        let mut params = json!({});
        loop {
            let page = session.request("tools/list", params).await?;
            let list = page["tools"]
                .as_array()
                .ok_or("Pineburst did not return a tool list")?;
            tools.extend(
                list.iter()
                    .filter(|tool| {
                        tool["name"]
                            .as_str()
                            .is_some_and(|name| name.starts_with("pine_"))
                    })
                    .cloned(),
            );
            let Some(cursor) = page["nextCursor"].as_str() else {
                break;
            };
            params = json!({"cursor": cursor});
        }
        Ok(tools)
    }
    .await;
    let tools = session.finish(result).await?;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&tools).map_err(string_error)?
        );
    } else {
        for tool in tools {
            println!(
                "{}\t{}",
                tool["name"].as_str().unwrap_or_default(),
                tool["description"].as_str().unwrap_or_default()
            );
        }
    }
    Ok(())
}

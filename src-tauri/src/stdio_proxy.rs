use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;

use crate::config;
use crate::hub::DEFAULT_HUB_PORT;

pub(crate) const HEADER_MCP_SESSION_ID: &str = "mcp-session-id";
const HEADER_AGENT: &str = "x-pineburst-agent";
const HEADER_CWD: &str = "X-Pineburst-Cwd";
const AUTOLAUNCH_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn resolve_effective_cwd(cwd: Option<PathBuf>) -> Option<PathBuf> {
    let raw = match cwd {
        Some(p) if p.is_relative() => std::env::current_dir()
            .map(|cur| cur.join(&p))
            .unwrap_or(p),
        Some(p) => p,
        None => std::env::current_dir().ok()?,
    };
    Some(raw.canonicalize().unwrap_or(raw))
}

#[derive(Clone)]
struct ProxyContext {
    client: reqwest::Client,
    mcp_url: String,
    agent_id: String,
    cwd: Option<String>,
    session_id: Arc<RwLock<Option<String>>>,
    stdout: Arc<Mutex<tokio::io::Stdout>>,
    sse_task: Arc<Mutex<Option<JoinHandle<()>>>>,
}

async fn check_health(client: &reqwest::Client, port: u16) -> bool {
    let url = format!("http://127.0.0.1:{port}/health");
    match client
        .get(url)
        .timeout(Duration::from_millis(800))
        .send()
        .await
    {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

fn autolaunch_disabled() -> bool {
    matches!(
        std::env::var("PINEBURST_NO_AUTOLAUNCH")
            .ok()
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("1" | "true" | "yes")
    )
}

pub(crate) async fn resolve_hub_port(client: &reqwest::Client, explicit_port: Option<u16>) -> u16 {
    if let Some(port) = explicit_port {
        return port;
    }
    if let Some(info) = config::read_hub_discovery() {
        if check_health(client, info.port).await {
            return info.port;
        }
    }
    DEFAULT_HUB_PORT
}

pub(crate) async fn ensure_hub_running(
    client: &reqwest::Client,
    port: u16,
    cwd: Option<&PathBuf>,
    headless: bool,
) -> Result<(), String> {
    if check_health(client, port).await {
        return Ok(());
    }

    if autolaunch_disabled() {
        return Err(format!(
            "Pineburst hub is not reachable at http://127.0.0.1:{port}/health and PINEBURST_NO_AUTOLAUNCH is set"
        ));
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("failed to locate current executable for autolaunch: {e}"))?;

    tracing::info!(port, headless, exe = %exe.display(), "Starting Pineburst Hub");

    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--port").arg(port.to_string());
    if headless {
        cmd.arg("--headless");
    }
    if let Some(dir) = cwd {
        cmd.arg("--workspace").arg(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.spawn()
        .map_err(|e| format!("failed to autolaunch Pineburst ({}): {e}", exe.display()))?;

    let deadline = Instant::now() + AUTOLAUNCH_TIMEOUT;
    while Instant::now() < deadline {
        if check_health(client, port).await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    Err(format!(
        "Timed out waiting {}s for Pineburst hub on http://127.0.0.1:{port}/health",
        AUTOLAUNCH_TIMEOUT.as_secs()
    ))
}

async fn write_jsonrpc_line(stdout: &Arc<Mutex<tokio::io::Stdout>>, raw_json: &str) {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return;
    }
    let line = match serde_json::from_str::<Value>(trimmed) {
        Ok(val) => match serde_json::to_string(&val) {
            Ok(compact) => compact,
            Err(err) => {
                tracing::warn!(error = %err, "Failed to serialize JSON-RPC message");
                return;
            }
        },
        Err(err) => {
            tracing::warn!(error = %err, payload = trimmed, "Ignoring non-JSON SSE payload");
            return;
        }
    };

    let mut out = stdout.lock().await;
    if let Err(err) = out.write_all(line.as_bytes()).await {
        tracing::error!(error = %err, "Failed to write JSON-RPC line to stdout");
        return;
    }
    if let Err(err) = out.write_all(b"\n").await {
        tracing::error!(error = %err, "Failed to write newline to stdout");
        return;
    }
    let _ = out.flush().await;
}

async fn write_jsonrpc_error(
    stdout: &Arc<Mutex<tokio::io::Stdout>>,
    id: Value,
    message: String,
) {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": -32000,
            "message": message,
        }
    });
    if let Ok(serialized) = serde_json::to_string(&payload) {
        write_jsonrpc_line(stdout, &serialized).await;
    }
}

async fn forward_sse_response(
    mut resp: reqwest::Response,
    stdout: Arc<Mutex<tokio::io::Stdout>>,
) {
    let mut line_buf = String::new();
    let mut data_lines: Vec<String> = Vec::new();

    loop {
        match resp.chunk().await {
            Ok(Some(bytes)) => {
                let chunk = String::from_utf8_lossy(&bytes);
                line_buf.push_str(&chunk);
                while let Some(pos) = line_buf.find('\n') {
                    let mut line = line_buf[..pos].to_string();
                    line_buf.drain(..=pos);
                    if line.ends_with('\r') {
                        line.pop();
                    }
                    if line.is_empty() {
                        if !data_lines.is_empty() {
                            let event_data = data_lines.join("\n");
                            data_lines.clear();
                            if !event_data.trim().is_empty() {
                                write_jsonrpc_line(&stdout, &event_data).await;
                            }
                        }
                    } else if let Some(rest) = line.strip_prefix("data:") {
                        let data = rest.strip_prefix(' ').unwrap_or(rest);
                        data_lines.push(data.to_string());
                    }
                }
            }
            Ok(None) => {
                if !line_buf.is_empty() {
                    let line = line_buf.trim_end_matches('\r');
                    if let Some(rest) = line.strip_prefix("data:") {
                        let data = rest.strip_prefix(' ').unwrap_or(rest);
                        data_lines.push(data.to_string());
                    }
                }
                if !data_lines.is_empty() {
                    let event_data = data_lines.join("\n");
                    if !event_data.trim().is_empty() {
                        write_jsonrpc_line(&stdout, &event_data).await;
                    }
                }
                break;
            }
            Err(err) => {
                tracing::debug!(error = %err, "SSE stream ended with read error");
                break;
            }
        }
    }
}

pub(crate) fn build_base_headers(
    agent_id: &str,
    cwd: Option<&str>,
    session_id: Option<&str>,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(agent_id) {
        headers.insert(HEADER_AGENT, v);
    }
    if let Some(cwd) = cwd {
        if let Ok(v) = HeaderValue::from_str(cwd) {
            headers.insert(HEADER_CWD, v);
        }
    }
    if let Some(sid) = session_id {
        if let Ok(v) = HeaderValue::from_str(sid) {
            headers.insert(HEADER_MCP_SESSION_ID, v);
        }
    }
    headers
}

async fn maybe_start_standalone_sse(ctx: &ProxyContext, session_id: String) {
    let mut guard = ctx.sse_task.lock().await;
    if guard.is_some() {
        return;
    }

    let client = ctx.client.clone();
    let url = ctx.mcp_url.clone();
    let agent_id = ctx.agent_id.clone();
    let cwd = ctx.cwd.clone();
    let stdout = ctx.stdout.clone();

    let handle = tokio::spawn(async move {
        let mut headers = build_base_headers(&agent_id, cwd.as_deref(), Some(&session_id));
        headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));

        match client.get(&url).headers(headers).send().await {
            Ok(resp) if resp.status().is_success() => {
                forward_sse_response(resp, stdout).await;
            }
            Ok(resp) => {
                tracing::debug!(status = %resp.status(), "Standalone GET SSE stream closed");
            }
            Err(err) => {
                tracing::debug!(error = %err, "Standalone GET SSE connection error");
            }
        }
    });

    *guard = Some(handle);
}

async fn forward_message(ctx: ProxyContext, raw_line: String, req_id: Option<Value>) {
    let sid = ctx.session_id.read().await.clone();
    let mut headers = build_base_headers(&ctx.agent_id, ctx.cwd.as_deref(), sid.as_deref());
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/event-stream"),
    );

    let resp = match ctx
        .client
        .post(&ctx.mcp_url)
        .headers(headers)
        .body(raw_line)
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            let msg = format!("Failed to reach Pineburst MCP hub: {err}");
            tracing::error!("{msg}");
            if let Some(id) = req_id {
                write_jsonrpc_error(&ctx.stdout, id, msg).await;
            }
            return;
        }
    };

    if let Some(new_sid) = resp
        .headers()
        .get(HEADER_MCP_SESSION_ID)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
    {
        let mut guard = ctx.session_id.write().await;
        let is_new = guard.as_deref() != Some(new_sid.as_str());
        *guard = Some(new_sid.clone());
        drop(guard);
        if is_new {
            maybe_start_standalone_sse(&ctx, new_sid).await;
        }
    }

    let status = resp.status();
    if status == reqwest::StatusCode::ACCEPTED || status == reqwest::StatusCode::NO_CONTENT {
        return;
    }

    if !status.is_success() {
        let body_text = resp.text().await.unwrap_or_default();
        tracing::warn!(status = %status, body = %body_text, "Hub MCP endpoint returned HTTP error");
        if let Some(id) = req_id {
            if let Ok(val) = serde_json::from_str::<Value>(&body_text) {
                if val.get("jsonrpc").is_some() {
                    write_jsonrpc_line(&ctx.stdout, &body_text).await;
                    return;
                }
            }
            write_jsonrpc_error(
                &ctx.stdout,
                id,
                format!("Pineburst MCP HTTP {status}: {body_text}"),
            )
            .await;
        }
        return;
    }

    let is_sse = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/event-stream"));

    if is_sse {
        forward_sse_response(resp, ctx.stdout).await;
    } else {
        match resp.text().await {
            Ok(body) => {
                let trimmed = body.trim();
                if !trimmed.is_empty() {
                    write_jsonrpc_line(&ctx.stdout, trimmed).await;
                }
            }
            Err(err) => {
                tracing::error!(error = %err, "Failed to read JSON response body from hub");
                if let Some(id) = req_id {
                    write_jsonrpc_error(&ctx.stdout, id, format!("Read response error: {err}"))
                        .await;
                }
            }
        }
    }
}

pub async fn run_stdio_proxy(
    agent_id: String,
    cwd: Option<PathBuf>,
    explicit_port: Option<u16>,
) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| format!("failed to construct HTTP client: {e}"))?;

    let effective_cwd = resolve_effective_cwd(cwd);
    let port = resolve_hub_port(&client, explicit_port).await;
    ensure_hub_running(&client, port, effective_cwd.as_ref(), false).await?;

    let cwd_str = effective_cwd.map(|p| p.to_string_lossy().to_string());
    let mcp_url = format!("http://127.0.0.1:{port}/mcp");

    tracing::info!(
        agent = %agent_id,
        port,
        cwd = ?cwd_str,
        "Pineburst stdio proxy connected to {mcp_url}"
    );

    let ctx = ProxyContext {
        client,
        mcp_url,
        agent_id,
        cwd: cwd_str,
        session_id: Arc::new(RwLock::new(None)),
        stdout: Arc::new(Mutex::new(tokio::io::stdout())),
        sse_task: Arc::new(Mutex::new(None)),
    };

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut in_flight: Vec<JoinHandle<()>> = Vec::new();

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| format!("stdin read error: {e}"))?
    {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!(error = %err, "Ignoring invalid JSON line on stdin");
                continue;
            }
        };

        let method = parsed.get("method").and_then(|v| v.as_str());
        let req_id = parsed.get("id").cloned();
        let must_sequence = matches!(
            method,
            Some("initialize" | "notifications/initialized")
        );

        let ctx_clone = ctx.clone();
        let line_owned = trimmed.to_string();

        if must_sequence {
            forward_message(ctx_clone, line_owned, req_id).await;
        } else {
            in_flight.retain(|h| !h.is_finished());
            in_flight.push(tokio::spawn(async move {
                forward_message(ctx_clone, line_owned, req_id).await;
            }));
        }
    }

    for handle in in_flight {
        let _ = handle.await;
    }

    if let Some(handle) = ctx.sse_task.lock().await.take() {
        handle.abort();
    }

    if let Some(sid) = ctx.session_id.read().await.clone() {
        let headers = build_base_headers(&ctx.agent_id, ctx.cwd.as_deref(), Some(&sid));
        let _ = ctx
            .client
            .delete(&ctx.mcp_url)
            .headers(headers)
            .timeout(Duration::from_millis(500))
            .send()
            .await;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_effective_cwd_and_headers_always_include_cwd() {
        let cur = std::env::current_dir().expect("current_dir");
        let resolved_none = resolve_effective_cwd(None).expect("resolved current_dir");
        assert_eq!(resolved_none, cur.canonicalize().unwrap_or(cur));

        let cwd_str = resolved_none.to_string_lossy().to_string();
        let headers = build_base_headers("claude-code", Some(&cwd_str), Some("sid-1"));
        assert_eq!(
            headers.get(HEADER_CWD).and_then(|v| v.to_str().ok()),
            Some(cwd_str.as_str())
        );
        assert_eq!(
            headers.get(HEADER_AGENT).and_then(|v| v.to_str().ok()),
            Some("claude-code")
        );
        assert_eq!(
            headers.get(HEADER_MCP_SESSION_ID).and_then(|v| v.to_str().ok()),
            Some("sid-1")
        );
    }
}

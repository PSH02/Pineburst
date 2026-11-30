use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::StreamExt;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

use crate::models::{
    AskRequest, HubEvent, QaEntry, QaStatus, WorkerRunnerConfig, WorkerStatus, WorkerTier,
    WorkerView,
};
use crate::state::HubState;

const QA_HISTORY_DIR: &str = ".pineburst";
const QA_HISTORY_FILE: &str = "qa-history.json";
const MAX_QA_HISTORY_LEN: usize = 500;

pub fn qa_history_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(QA_HISTORY_DIR).join(QA_HISTORY_FILE)
}

pub fn load_qa_history(workspace_root: &Path) -> Vec<QaEntry> {
    let path = qa_history_path(workspace_root);
    match std::fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<Vec<QaEntry>>(&raw) {
            Ok(entries) => entries,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to parse .pineburst/qa-history.json; using empty history"
                );
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

pub fn save_qa_history(workspace_root: &Path, entries: &[QaEntry]) -> Result<(), String> {
    let dir = workspace_root.join(QA_HISTORY_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    let path = qa_history_path(workspace_root);
    let json = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
    let tmp_path = dir.join(format!("{QA_HISTORY_FILE}.tmp.{}", Uuid::new_v4()));
    std::fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp_path, &path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    Ok(())
}

pub fn list_qa_history(state: &HubState, query: Option<&str>) -> Vec<QaEntry> {
    let needle = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let history = state.qa_history.read().expect("qa_history lock poisoned");
    match needle {
        Some(q) => history
            .iter()
            .filter(|entry| {
                entry.question.to_ascii_lowercase().contains(&q)
                    || entry.answer.to_ascii_lowercase().contains(&q)
                    || entry.responder.to_ascii_lowercase().contains(&q)
                    || entry
                        .responder_name
                        .as_deref()
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
                    || entry.context.as_ref().is_some_and(|ctx| {
                        ctx.path.to_ascii_lowercase().contains(&q)
                            || ctx
                                .branch
                                .as_deref()
                                .is_some_and(|b| b.to_ascii_lowercase().contains(&q))
                    })
            })
            .cloned()
            .collect(),
        None => history.clone(),
    }
}

pub fn pin_qa_entry(state: &HubState, id: &str, pinned: bool) -> Result<QaEntry, String> {
    let (updated, snapshot_entries) = {
        let mut history = state.qa_history.write().expect("qa_history lock poisoned");
        let target = history
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("QA entry not found: {id}"))?;
        target.pinned = pinned;
        (target.clone(), history.clone())
    };
    save_qa_history(&state.workspace_root(), &snapshot_entries)?;
    Ok(updated)
}

pub fn delete_qa_entry(state: &HubState, id: &str) -> Result<bool, String> {
    let (removed, snapshot_entries) = {
        let mut history = state.qa_history.write().expect("qa_history lock poisoned");
        let before = history.len();
        history.retain(|e| e.id != id);
        let removed = history.len() != before;
        (removed, if removed { Some(history.clone()) } else { None })
    };
    if let Some(entries) = snapshot_entries {
        save_qa_history(&state.workspace_root(), &entries)?;
        state.emit(HubEvent::AskDeleted { id: id.to_string() });
    }
    Ok(removed)
}

fn is_worker_usable(w: &WorkerView) -> bool {
    w.enabled && w.status != WorkerStatus::Disabled && w.status != WorkerStatus::Exhausted
}

pub fn select_ask_worker(
    state: &HubState,
    requested_worker_id: Option<&str>,
) -> Result<WorkerView, String> {
    if let Some(req_id) = requested_worker_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let worker = state
            .workers
            .get(req_id)
            .map(|e| e.value().clone())
            .ok_or_else(|| format!("Worker not found: {req_id}"))?;
        if is_worker_usable(&worker) {
            return Ok(worker);
        }
        let mut visited = HashSet::new();
        if let Some(fallback) = crate::worker_pool::find_fallback_worker(state, req_id, &mut visited)
        {
            return Ok(fallback);
        }
        return Err(format!(
            "Worker '{req_id}' is {:?} and no enabled non-exhausted fallback worker is available",
            worker.status
        ));
    }

    let snap = state.worker_pool_snapshot();
    let usable: Vec<WorkerView> = snap
        .workers
        .into_iter()
        .filter(is_worker_usable)
        .collect();

    if let Some(fast) = usable.iter().find(|w| w.tier == WorkerTier::Fast) {
        return Ok(fast.clone());
    }
    if let Some(standard) = usable.iter().find(|w| w.tier == WorkerTier::Standard) {
        return Ok(standard.clone());
    }
    if let Some(any_worker) = usable.into_iter().next() {
        return Ok(any_worker);
    }

    Err(
        "No enabled, non-exhausted worker available for Ask. Configure or enable a worker in Standby Workers."
            .to_string(),
    )
}

pub fn apply_readonly_cli_flags(command: &str, mut args: Vec<String>) -> Vec<String> {
    let bin_name = Path::new(command)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(command)
        .to_ascii_lowercase();

    if bin_name == "claude" || bin_name == "claude.exe" {
        let has_perm = args
            .iter()
            .any(|a| a == "--permission-mode" || a.starts_with("--permission-mode="));
        if !has_perm {
            args.push("--permission-mode".to_string());
            args.push("plan".to_string());
        }
    } else if bin_name == "codex" || bin_name == "codex.exe" {
        let has_sandbox = args
            .iter()
            .any(|a| a == "--sandbox" || a.starts_with("--sandbox="));
        if !has_sandbox {
            args.push("--sandbox".to_string());
            args.push("read-only".to_string());
        }
    }

    args
}

fn language_instruction_name(lang: Option<&str>) -> &'static str {
    let code = lang
        .map(str::trim)
        .unwrap_or("en")
        .to_ascii_lowercase();
    if code.starts_with("ko") {
        "Korean (한국어)"
    } else if code.starts_with("zh") {
        "Simplified Chinese (简体中文)"
    } else if code.starts_with("ja") {
        "Japanese (日本語)"
    } else {
        "English"
    }
}

pub fn build_readonly_ask_prompts(req: &AskRequest) -> (String, String) {
    let lang_name = language_instruction_name(req.language.as_deref());
    let system_instruction = format!(
        "Analyze strictly in read-only mode. Do NOT edit files or run mutating/write commands. Cite file paths as @path:line. Respond in {lang_name}."
    );

    let mut sections = Vec::new();
    if let Some(ref ctx) = req.context {
        let mut ctx_header = format!("Context: @{}:{}-{}", ctx.path, ctx.start_line, ctx.end_line);
        if let Some(ref branch) = ctx.branch {
            let b = branch.trim();
            if !b.is_empty() {
                ctx_header.push_str(&format!(" (branch: {b})"));
            }
        }
        sections.push(ctx_header);
        if let Some(ref snippet) = ctx.snippet {
            if !snippet.trim().is_empty() {
                sections.push(format!("```\n{}\n```", snippet.trim_end()));
            }
        }
    }
    sections.push(format!("Question:\n{}", req.question.trim()));

    (system_instruction, sections.join("\n\n"))
}

struct AskRunOutcome {
    success: bool,
    answer: String,
    error: Option<String>,
}

async fn execute_readonly_cli_ask(
    state: &HubState,
    entry_id: &str,
    command: &str,
    args: &[String],
    cwd: Option<&str>,
    full_prompt: &str,
    related_file: Option<&str>,
) -> AskRunOutcome {
    let effective_cwd = cwd
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|c| state.resolve_path(c))
        .unwrap_or_else(|| state.workspace_root());
    let cwd_str = effective_cwd.to_string_lossy().to_string();

    let substituted =
        crate::worker_pool::substitute_cli_args(args, full_prompt, related_file, &cwd_str);
    let final_args = apply_readonly_cli_flags(command, substituted);

    let mut cmd = Command::new(command);
    cmd.args(&final_args)
        .current_dir(&effective_cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            return AskRunOutcome {
                success: false,
                answer: String::new(),
                error: Some(format!("failed to spawn '{command}': {err}")),
            };
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut out_reader = stdout.map(|s| BufReader::new(s).lines());
    let mut err_reader = stderr.map(|s| BufReader::new(s).lines());

    let mut stdout_lines = Vec::new();
    let mut stderr_lines = Vec::new();

    loop {
        match (out_reader.as_mut(), err_reader.as_mut()) {
            (Some(or), Some(er)) => {
                tokio::select! {
                    res = or.next_line() => match res {
                        Ok(Some(line)) => {
                            let chunk = format!("{line}\n");
                            state.emit(HubEvent::AskChunk {
                                id: entry_id.to_string(),
                                chunk,
                            });
                            stdout_lines.push(line);
                        }
                        _ => { out_reader = None; }
                    },
                    res = er.next_line() => match res {
                        Ok(Some(line)) => {
                            stderr_lines.push(line);
                        }
                        _ => { err_reader = None; }
                    }
                }
            }
            (Some(or), None) => match or.next_line().await {
                Ok(Some(line)) => {
                    let chunk = format!("{line}\n");
                    state.emit(HubEvent::AskChunk {
                        id: entry_id.to_string(),
                        chunk,
                    });
                    stdout_lines.push(line);
                }
                _ => {
                    out_reader = None;
                }
            },
            (None, Some(er)) => match er.next_line().await {
                Ok(Some(line)) => {
                    stderr_lines.push(line);
                }
                _ => {
                    err_reader = None;
                }
            },
            (None, None) => break,
        }
    }

    match child.wait().await {
        Ok(status) => {
            let answer = stdout_lines.join("\n").trim().to_string();
            if status.success() {
                AskRunOutcome {
                    success: true,
                    answer,
                    error: None,
                }
            } else {
                let stderr_joined = stderr_lines.join("\n").trim().to_string();
                let err_msg = if stderr_joined.is_empty() {
                    format!("Process exited with code {}", status.code().unwrap_or(-1))
                } else {
                    stderr_joined
                };
                AskRunOutcome {
                    success: false,
                    answer,
                    error: Some(err_msg),
                }
            }
        }
        Err(err) => AskRunOutcome {
            success: false,
            answer: stdout_lines.join("\n").trim().to_string(),
            error: Some(format!("failed waiting for process: {err}")),
        },
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_readonly_openai_ask(
    state: &HubState,
    entry_id: &str,
    base_url: &str,
    model: &str,
    api_key_env: Option<&str>,
    worker_system_prompt: Option<&str>,
    readonly_system_instruction: &str,
    user_prompt: &str,
) -> AskRunOutcome {
    let api_key = match api_key_env.map(str::trim).filter(|s| !s.is_empty()) {
        Some(env_name) => match std::env::var(env_name) {
            Ok(v) if !v.trim().is_empty() => Some(v),
            _ => {
                return AskRunOutcome {
                    success: false,
                    answer: String::new(),
                    error: Some(format!("Environment variable '{env_name}' is not set")),
                };
            }
        },
        None => None,
    };

    let combined_system = match worker_system_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sys) => format!("{readonly_system_instruction}\n\n{sys}"),
        None => readonly_system_instruction.to_string(),
    };

    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let messages = vec![
        json!({ "role": "system", "content": combined_system }),
        json!({ "role": "user", "content": user_prompt }),
    ];

    let client = match reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(120))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return AskRunOutcome {
                success: false,
                answer: String::new(),
                error: Some(format!("failed to build HTTP client: {err}")),
            };
        }
    };

    let mut req = client.post(&url).json(&json!({
        "model": model,
        "messages": messages,
        "stream": true,
    }));
    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(err) => {
            return AskRunOutcome {
                success: false,
                answer: String::new(),
                error: Some(format!("HTTP request to {url} failed: {err}")),
            };
        }
    };

    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        let body = resp.text().await.unwrap_or_default();
        let err_msg = if body.trim().is_empty() {
            format!("HTTP {code} from {url}")
        } else {
            format!("HTTP {code}: {}", body.trim())
        };
        return AskRunOutcome {
            success: false,
            answer: String::new(),
            error: Some(err_msg),
        };
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if content_type.contains("application/json") && !content_type.contains("text/event-stream") {
        let body = resp.text().await.unwrap_or_default();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(err_obj) = val.get("error") {
                return AskRunOutcome {
                    success: false,
                    answer: String::new(),
                    error: Some(err_obj.to_string()),
                };
            }
            if let Some(content) = val["choices"][0]["message"]["content"].as_str() {
                if !content.is_empty() {
                    state.emit(HubEvent::AskChunk {
                        id: entry_id.to_string(),
                        chunk: content.to_string(),
                    });
                }
                return AskRunOutcome {
                    success: true,
                    answer: content.trim().to_string(),
                    error: None,
                };
            }
        }
        return AskRunOutcome {
            success: false,
            answer: body,
            error: Some("unexpected JSON response from OpenAI-compatible endpoint".to_string()),
        };
    }

    let mut byte_stream = resp.bytes_stream();
    let mut sse_buf = String::new();
    let mut full_output = String::new();
    let mut sse_error: Option<String> = None;

    while let Some(chunk_res) = byte_stream.next().await {
        let bytes = match chunk_res {
            Ok(b) => b,
            Err(err) => {
                sse_error = Some(format!("SSE stream read error: {err}"));
                break;
            }
        };
        sse_buf.push_str(&String::from_utf8_lossy(&bytes));

        while let Some(nl_pos) = sse_buf.find('\n') {
            let raw_line = sse_buf[..nl_pos].trim_end_matches('\r').to_string();
            sse_buf.drain(..=nl_pos);

            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with(':') {
                continue;
            }
            if let Some(data_raw) = trimmed.strip_prefix("data:") {
                let data = data_raw.trim();
                if data == "[DONE]" {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(data) {
                    if let Some(err_obj) = val.get("error") {
                        let msg = err_obj
                            .get("message")
                            .and_then(|m| m.as_str())
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| err_obj.to_string());
                        sse_error = Some(msg);
                        break;
                    }
                    if let Some(delta) = val["choices"][0]["delta"]["content"].as_str() {
                        if !delta.is_empty() {
                            full_output.push_str(delta);
                            state.emit(HubEvent::AskChunk {
                                id: entry_id.to_string(),
                                chunk: delta.to_string(),
                            });
                        }
                    } else if let Some(msg_content) =
                        val["choices"][0]["message"]["content"].as_str()
                    {
                        if !msg_content.is_empty() {
                            full_output.push_str(msg_content);
                            state.emit(HubEvent::AskChunk {
                                id: entry_id.to_string(),
                                chunk: msg_content.to_string(),
                            });
                        }
                    }
                }
            }
        }
        if sse_error.is_some() {
            break;
        }
    }

    if let Some(err_msg) = sse_error {
        AskRunOutcome {
            success: false,
            answer: full_output.trim().to_string(),
            error: Some(err_msg),
        }
    } else {
        AskRunOutcome {
            success: true,
            answer: full_output.trim().to_string(),
            error: None,
        }
    }
}

pub async fn run_ask(state: Arc<HubState>, req: AskRequest) -> Result<QaEntry, String> {
    let question_trimmed = req.question.trim().to_string();
    if question_trimmed.is_empty() {
        return Err("Question cannot be empty".to_string());
    }

    let worker = select_ask_worker(&state, req.worker_id.as_deref())?;
    let (system_instruction, user_prompt) = build_readonly_ask_prompts(&req);
    let full_cli_prompt = format!("{system_instruction}\n\n{user_prompt}");
    let related_file = req.context.as_ref().map(|c| c.path.as_str());

    let entry_id = Uuid::new_v4().to_string();
    let workspace_root = state.workspace_root();
    let initial_entry = QaEntry {
        id: entry_id.clone(),
        created_at: Utc::now(),
        project_path: workspace_root.to_string_lossy().to_string(),
        question: question_trimmed,
        answer: String::new(),
        responder: worker.id.clone(),
        responder_name: Some(worker.display_name.clone()),
        responder_avatar: Some(worker.avatar.clone()),
        responder_color: Some(worker.color.clone()),
        context: req.context.clone(),
        pinned: false,
        status: QaStatus::Streaming,
        error: None,
    };

    {
        let mut history = state.qa_history.write().expect("qa_history lock poisoned");
        history.insert(0, initial_entry.clone());
        if history.len() > MAX_QA_HISTORY_LEN {
            history.truncate(MAX_QA_HISTORY_LEN);
        }
    }
    state.emit(HubEvent::AskStarted(initial_entry.clone()));

    let outcome = match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, cwd } => {
            execute_readonly_cli_ask(
                &state,
                &entry_id,
                command,
                args,
                cwd.as_deref(),
                &full_cli_prompt,
                related_file,
            )
            .await
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            system_prompt,
        } => {
            execute_readonly_openai_ask(
                &state,
                &entry_id,
                base_url,
                model,
                api_key_env.as_deref(),
                system_prompt.as_deref(),
                &system_instruction,
                &user_prompt,
            )
            .await
        }
    };

    let (final_entry, snapshot_entries) = {
        let mut history = state.qa_history.write().expect("qa_history lock poisoned");
        let updated = if let Some(existing) = history.iter_mut().find(|e| e.id == entry_id) {
            existing.answer = outcome.answer;
            existing.status = if outcome.success {
                QaStatus::Done
            } else {
                QaStatus::Failed
            };
            existing.error = outcome.error;
            existing.clone()
        } else {
            let mut fallback = initial_entry;
            fallback.answer = outcome.answer;
            fallback.status = if outcome.success {
                QaStatus::Done
            } else {
                QaStatus::Failed
            };
            fallback.error = outcome.error;
            history.insert(0, fallback.clone());
            fallback
        };
        (updated, history.clone())
    };

    save_qa_history(&workspace_root, &snapshot_entries)?;
    state.emit(HubEvent::AskFinished(final_entry.clone()));
    Ok(final_entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PineburstConfig, QaContext, WorkerConfig, WorkerPoolConfig};
    use axum::{Router, http::StatusCode, response::IntoResponse, routing::post};

    fn make_cli_worker(id: &str, tier: WorkerTier, cmd: &str, args: Vec<&str>) -> WorkerConfig {
        WorkerConfig {
            id: id.to_string(),
            display_name: format!("Worker {id}"),
            role: "Analyst".to_string(),
            fruit_icon: Some("peach".to_string()),
            enabled: true,
            auto_worktree: true,
            fallback_worker_id: None,
            tier: Some(tier),
            model_family: None,
            verify_cmd: Some("exit 1".to_string()),
            max_verify_retries: 2,
            max_diff_lines: None,
            model_id: None,
            runner: Some(WorkerRunnerConfig::Cli {
                command: cmd.to_string(),
                args: args.into_iter().map(ToOwned::to_owned).collect(),
                cwd: None,
            }),
        }
    }

    #[test]
    fn readonly_cli_flag_injection() {
        let claude_injected = apply_readonly_cli_flags(
            "/usr/local/bin/claude",
            vec!["-p".to_string(), "explain".to_string()],
        );
        assert_eq!(
            claude_injected,
            vec!["-p", "explain", "--permission-mode", "plan"]
        );

        let claude_existing = apply_readonly_cli_flags(
            "claude",
            vec![
                "--permission-mode".to_string(),
                "plan".to_string(),
                "-p".to_string(),
                "x".to_string(),
            ],
        );
        assert_eq!(claude_existing, vec!["--permission-mode", "plan", "-p", "x"]);

        let codex_injected = apply_readonly_cli_flags(
            "codex",
            vec!["exec".to_string(), "explain".to_string()],
        );
        assert_eq!(
            codex_injected,
            vec!["exec", "explain", "--sandbox", "read-only"]
        );

        let codex_existing = apply_readonly_cli_flags(
            "codex",
            vec!["--sandbox=read-only".to_string(), "explain".to_string()],
        );
        assert_eq!(codex_existing, vec!["--sandbox=read-only", "explain"]);

        let other = apply_readonly_cli_flags("sh", vec!["-c".to_string(), "echo hi".to_string()]);
        assert_eq!(other, vec!["-c", "echo hi"]);
    }

    #[test]
    fn qa_history_persistence_search_pin_delete() {
        let dir = std::env::temp_dir().join(format!("pineburst-ask-persist-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let e1 = QaEntry {
            id: "qa-1".to_string(),
            created_at: Utc::now(),
            project_path: dir.to_string_lossy().to_string(),
            question: "How does auth work?".to_string(),
            answer: "Token check in @src/auth.rs:12".to_string(),
            responder: "fast-ask".to_string(),
            responder_name: Some("Fast Ask".to_string()),
            responder_avatar: Some("lemon".to_string()),
            responder_color: Some("#FFE066".to_string()),
            context: Some(QaContext {
                path: "src/auth.rs".to_string(),
                start_line: 10,
                end_line: 20,
                branch: Some("main".to_string()),
                snippet: None,
            }),
            pinned: false,
            status: QaStatus::Done,
            error: None,
        };
        let e2 = QaEntry {
            id: "qa-2".to_string(),
            created_at: Utc::now(),
            project_path: dir.to_string_lossy().to_string(),
            question: "Where is router?".to_string(),
            answer: "Defined in @src/hub.rs:120".to_string(),
            responder: "std".to_string(),
            responder_name: Some("Standard".to_string()),
            responder_avatar: None,
            responder_color: None,
            context: None,
            pinned: false,
            status: QaStatus::Done,
            error: None,
        };

        save_qa_history(&dir, &[e1.clone(), e2.clone()]).unwrap();
        let loaded = load_qa_history(&dir);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, "qa-1");

        let state = HubState::new(dir.clone(), 0, PineburstConfig::default());
        let all = list_qa_history(&state, None);
        assert_eq!(all.len(), 2);

        let filtered = list_qa_history(&state, Some("AUTH.RS"));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "qa-1");

        let pinned = pin_qa_entry(&state, "qa-1", true).unwrap();
        assert!(pinned.pinned);
        assert!(load_qa_history(&dir)[0].pinned);

        let mut rx = state.subscribe();
        assert!(delete_qa_entry(&state, "qa-1").unwrap());
        assert!(!delete_qa_entry(&state, "qa-1").unwrap());
        assert_eq!(load_qa_history(&dir).len(), 1);
        let evt = rx.try_recv().unwrap();
        assert!(matches!(evt, HubEvent::AskDeleted { id } if id == "qa-1"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_ask_cli_readonly_no_worktree_no_verify() {
        let dir = std::env::temp_dir().join(format!("pineburst-ask-cli-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let git_ok = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?} failed");
        };
        git_ok(&["init", "-b", "main"]);
        git_ok(&["config", "user.email", "test@example.com"]);
        git_ok(&["config", "user.name", "Test"]);
        std::fs::write(dir.join("lib.rs"), "pub fn hi() {}\n").unwrap();
        git_ok(&["add", "lib.rs"]);
        git_ok(&["commit", "-m", "init"]);

        // Heavy worker vs Fast worker: auto-select should pick Fast worker!
        let heavy = make_cli_worker("heavy-w", WorkerTier::Heavy, "sh", vec!["-c", "echo heavy"]);
        let fast = make_cli_worker(
            "fast-w",
            WorkerTier::Fast,
            "sh",
            vec!["-c", "printf 'FILE=%s\n%s\n' \"{{file}}\" \"{{prompt}}\"", "sh"],
        );

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: Some("exit 1".to_string()),
                workers: vec![heavy, fast],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));
        let mut rx = state.subscribe();

        let entry = run_ask(
            state.clone(),
            AskRequest {
                question: "Explain hi()".to_string(),
                worker_id: None,
                context: Some(QaContext {
                    path: "lib.rs".to_string(),
                    start_line: 1,
                    end_line: 1,
                    branch: Some("main".to_string()),
                    snippet: Some("pub fn hi() {}".to_string()),
                }),
                language: Some("ko".to_string()),
            },
        )
        .await
        .expect("run_ask should succeed");

        assert_eq!(entry.responder, "fast-w");
        assert_eq!(entry.status, QaStatus::Done);
        assert!(entry.error.is_none());
        assert!(entry.answer.contains("FILE=lib.rs"));
        assert!(entry.answer.contains("strictly in read-only mode"));
        assert!(entry.answer.contains("Korean"));
        assert!(entry.answer.contains("Explain hi()"));

        // Must NEVER create worktrees or run verify_cmd
        assert!(!dir.join(".pineburst-worktrees").exists());
        assert!(state.worker_jobs.is_empty());

        // Persisted to disk
        let disk = load_qa_history(&dir);
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].id, entry.id);

        // Events emitted: AskStarted, AskChunk+, AskFinished
        let mut saw_started = false;
        let mut saw_chunk = false;
        let mut saw_finished = false;
        while let Ok(evt) = rx.try_recv() {
            match evt {
                HubEvent::AskStarted(e) if e.id == entry.id => saw_started = true,
                HubEvent::AskChunk { id, .. } if id == entry.id => saw_chunk = true,
                HubEvent::AskFinished(e) if e.id == entry.id && e.status == QaStatus::Done => {
                    saw_finished = true
                }
                _ => {}
            }
        }
        assert!(saw_started && saw_chunk && saw_finished);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_ask_openai_sse_streaming() {
        let dir = std::env::temp_dir().join(format!("pineburst-ask-sse-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                let sse_body = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Read-only \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"answer.\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                (
                    StatusCode::OK,
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    sse_body,
                )
                    .into_response()
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let api_worker = WorkerConfig {
            id: "qa-api".to_string(),
            display_name: "QA API".to_string(),
            role: "Advisor".to_string(),
            fruit_icon: Some("blueberry".to_string()),
            enabled: true,
            auto_worktree: true,
            fallback_worker_id: None,
            tier: Some(WorkerTier::Standard),
            model_family: None,
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            model_id: None,
            runner: Some(WorkerRunnerConfig::OpenaiCompatible {
                base_url: format!("http://127.0.0.1:{port}/v1"),
                model: "test-model".to_string(),
                api_key_env: None,
                system_prompt: None,
            }),
        };

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![api_worker],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));
        let entry = run_ask(
            state,
            AskRequest {
                question: "What is this?".to_string(),
                worker_id: Some("qa-api".to_string()),
                context: None,
                language: Some("en".to_string()),
            },
        )
        .await
        .unwrap();

        assert_eq!(entry.status, QaStatus::Done);
        assert_eq!(entry.answer, "Read-only answer.");

        server.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::Utc;
use dashmap::DashMap;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{oneshot, watch};
use uuid::Uuid;

use crate::models::{RunCommandRequest, StreamChunk, StreamRun, StreamSource, StreamStatus};
use crate::state::HubState;

const CONFIRMATION_REQUIRED_ERR: &str =
    "CONFIRMATION_REQUIRED: This command is destructive and requires explicit confirmation.";

const DEFAULT_DESTRUCTIVE_PATTERNS: &[&str] = &[
    "rm -rf",
    "rm -fr",
    "git reset --hard",
    "git clean -fd",
    "git push --force",
    "git push -f",
    "drop table",
    "drop database",
    "truncate table",
    "mkfs",
    "dd if=",
    ":(){",
    "chmod -r 777",
    "sudo ",
];

struct ActiveStreamHandle {
    cancel_tx: oneshot::Sender<()>,
    done_rx: watch::Receiver<bool>,
}

static ACTIVE_STREAMS: OnceLock<DashMap<String, ActiveStreamHandle>> = OnceLock::new();

fn active_streams() -> &'static DashMap<String, ActiveStreamHandle> {
    ACTIVE_STREAMS.get_or_init(DashMap::new)
}

pub fn interpolate_command(
    template: &str,
    inputs: Option<&HashMap<String, serde_json::Value>>,
) -> String {
    let Some(inputs) = inputs else {
        return template.to_string();
    };
    if inputs.is_empty() {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let key = after_open[..end].trim();
            if let Some(val) = inputs.get(key) {
                match val {
                    serde_json::Value::String(s) => out.push_str(s),
                    serde_json::Value::Bool(b) => out.push_str(&b.to_string()),
                    serde_json::Value::Number(n) => out.push_str(&n.to_string()),
                    serde_json::Value::Null => {}
                    other => out.push_str(&other.to_string()),
                }
            } else {
                out.push_str(&rest[start..start + 2 + end + 2]);
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn normalize_ws_lower(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_ws = false;
        }
    }
    out
}

pub fn matches_destructive_pattern(command: &str, custom_patterns: &[String]) -> bool {
    let lower = command.to_lowercase();
    let normalized = normalize_ws_lower(command);

    for pat in DEFAULT_DESTRUCTIVE_PATTERNS {
        if lower.contains(pat) || normalized.contains(pat) {
            return true;
        }
    }

    for pat in custom_patterns {
        let trimmed = pat.trim();
        if trimmed.is_empty() {
            continue;
        }
        let pat_lower = trimmed.to_lowercase();
        let pat_norm = normalize_ws_lower(trimmed);
        if lower.contains(&pat_lower) || normalized.contains(&pat_norm) {
            return true;
        }
    }

    false
}

pub fn is_destructive_request(
    state: &HubState,
    raw_command: &str,
    interpolated_command: &str,
    flagged_destructive: Option<bool>,
) -> bool {
    if flagged_destructive.unwrap_or(false) {
        return true;
    }
    let custom_patterns = state
        .config
        .read()
        .expect("config lock poisoned")
        .hooks
        .destructive_patterns
        .clone();

    matches_destructive_pattern(raw_command, &custom_patterns)
        || matches_destructive_pattern(interpolated_command, &custom_patterns)
}

pub async fn run_command(
    state: Arc<HubState>,
    req: RunCommandRequest,
) -> Result<StreamRun, String> {
    let interpolated = interpolate_command(&req.command, req.inputs.as_ref());

    if is_destructive_request(&state, &req.command, &interpolated, req.destructive)
        && !req.confirmed.unwrap_or(false)
    {
        return Err(CONFIRMATION_REQUIRED_ERR.to_string());
    }

    let working_dir = match req.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cwd) => state.resolve_path(cwd),
        None => state.workspace_root(),
    };

    let build_slot = state
        .build_slots
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;
    let (shell, shell_args) = crate::worker_pool::shell_command();
    let mut cmd = Command::new(shell);
    cmd.args(shell_args)
        .arg(&interpolated)
        .current_dir(&working_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|err| {
        format!(
            "failed to spawn command in {}: {err}",
            working_dir.display()
        )
    })?;

    let run_id = Uuid::new_v4().to_string();
    let run = StreamRun {
        run_id: run_id.clone(),
        widget_id: req.widget_id,
        label: req.label.unwrap_or_else(|| interpolated.clone()),
        command: interpolated,
        cwd: Some(working_dir.to_string_lossy().to_string()),
        status: StreamStatus::Running,
        exit_code: None,
        started_at: Utc::now(),
        finished_at: None,
        chunks: Vec::new(),
    };

    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    let (done_tx, done_rx) = watch::channel(false);
    active_streams().insert(run_id.clone(), ActiveStreamHandle { cancel_tx, done_rx });

    state.start_stream(run.clone());

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let task_state = state.clone();
    let task_run_id = run_id.clone();

    tokio::spawn(async move {
        let _build_slot = build_slot;
        let out_state = task_state.clone();
        let out_run_id = task_run_id.clone();
        let stdout_task = tokio::spawn(async move {
            if let Some(out) = stdout {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    out_state.append_stream_chunk(StreamChunk {
                        run_id: out_run_id.clone(),
                        stream: StreamSource::Stdout,
                        line,
                        timestamp: Utc::now(),
                    });
                }
            }
        });

        let err_state = task_state.clone();
        let err_run_id = task_run_id.clone();
        let stderr_task = tokio::spawn(async move {
            if let Some(err) = stderr {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    err_state.append_stream_chunk(StreamChunk {
                        run_id: err_run_id.clone(),
                        stream: StreamSource::Stderr,
                        line,
                        timestamp: Utc::now(),
                    });
                }
            }
        });

        let (status, exit_code) = tokio::select! {
            wait_res = child.wait() => {
                let _ = stdout_task.await;
                let _ = stderr_task.await;
                match wait_res {
                    Ok(exit_status) => {
                        let code = exit_status.code();
                        let st = if exit_status.success() {
                            StreamStatus::Success
                        } else {
                            StreamStatus::Failed
                        };
                        (st, code)
                    }
                    Err(err) => {
                        task_state.append_stream_chunk(StreamChunk {
                            run_id: task_run_id.clone(),
                            stream: StreamSource::System,
                            line: format!("process wait error: {err}"),
                            timestamp: Utc::now(),
                        });
                        (StreamStatus::Failed, None)
                    }
                }
            }
            _ = &mut cancel_rx => {
                #[cfg(unix)]
                if let Some(pid) = child.id() {
                    let _ = std::process::Command::new("kill")
                        .args(["-KILL", &format!("-{pid}")])
                        .output();
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = tokio::time::timeout(Duration::from_millis(500), stdout_task).await;
                let _ = tokio::time::timeout(Duration::from_millis(500), stderr_task).await;
                task_state.append_stream_chunk(StreamChunk {
                    run_id: task_run_id.clone(),
                    stream: StreamSource::System,
                    line: "Command cancelled by user.".to_string(),
                    timestamp: Utc::now(),
                });
                (StreamStatus::Cancelled, None)
            }
        };

        active_streams().remove(&task_run_id);
        task_state.finish_stream(&task_run_id, status, exit_code);
        let _ = done_tx.send(true);
    });

    Ok(run)
}

pub async fn cancel_stream(state: Arc<HubState>, run_id: &str) -> Result<(), String> {
    if let Some((_, mut handle)) = active_streams().remove(run_id) {
        let _ = handle.cancel_tx.send(());
        let wait_result = tokio::time::timeout(
            Duration::from_secs(2),
            handle.done_rx.wait_for(|&done| done),
        )
        .await;
        if wait_result.is_err() {
            state.finish_stream(run_id, StreamStatus::Cancelled, None);
        }
        return Ok(());
    }

    if let Some(run) = state.streams.get(run_id) {
        if run.status == StreamStatus::Running {
            drop(run);
            state.finish_stream(run_id, StreamStatus::Cancelled, None);
        }
        Ok(())
    } else {
        Err(format!("stream run not found: {run_id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{HooksConfig, HubEvent, PineburstConfig};
    use std::path::PathBuf;

    fn test_state() -> Arc<HubState> {
        Arc::new(HubState::new(
            std::env::temp_dir(),
            0,
            PineburstConfig::default(),
        ))
    }

    #[test]
    fn test_interpolate_command() {
        let mut inputs = HashMap::new();
        inputs.insert("target".to_string(), serde_json::json!("pineburst"));
        inputs.insert("verbose".to_string(), serde_json::json!(true));
        inputs.insert("jobs".to_string(), serde_json::json!(4));

        let cmd = interpolate_command(
            "cargo test -p {{target}} --jobs {{ jobs }} --verbose={{verbose}} {{unknown}}",
            Some(&inputs),
        );
        assert_eq!(
            cmd,
            "cargo test -p pineburst --jobs 4 --verbose=true {{unknown}}"
        );
    }

    #[test]
    fn test_destructive_pattern_detection() {
        let custom = vec!["terraform destroy".to_string()];
        assert!(matches_destructive_pattern("rm -rf /tmp/foo", &custom));
        assert!(matches_destructive_pattern("rm  -FR ./build", &custom));
        assert!(matches_destructive_pattern(
            "git reset --hard HEAD~1",
            &custom
        ));
        assert!(matches_destructive_pattern("git clean -fd", &custom));
        assert!(matches_destructive_pattern(
            "git push --force origin main",
            &custom
        ));
        assert!(matches_destructive_pattern("git push -f", &custom));
        assert!(matches_destructive_pattern("DROP TABLE users;", &custom));
        assert!(matches_destructive_pattern("drop database prod;", &custom));
        assert!(matches_destructive_pattern("TRUNCATE TABLE logs;", &custom));
        assert!(matches_destructive_pattern("mkfs.ext4 /dev/sda1", &custom));
        assert!(matches_destructive_pattern(
            "dd if=/dev/zero of=/dev/sda",
            &custom
        ));
        assert!(matches_destructive_pattern(":(){ :|:& };:", &custom));
        assert!(matches_destructive_pattern(
            "chmod -R 777 /var/www",
            &custom
        ));
        assert!(matches_destructive_pattern("sudo apt update", &custom));
        assert!(matches_destructive_pattern(
            "terraform destroy -auto-approve",
            &custom
        ));

        assert!(!matches_destructive_pattern("cargo test --lib", &custom));
        assert!(!matches_destructive_pattern("git status", &custom));
    }

    #[tokio::test]
    async fn test_confirmation_blocking_for_destructive_commands() {
        let state = Arc::new(HubState::new(
            PathBuf::from("/tmp"),
            0,
            PineburstConfig {
                hooks: HooksConfig {
                    destructive_patterns: vec!["nuke-db".to_string()],
                    ..Default::default()
                },
                ..Default::default()
            },
        ));

        // Flagged destructive without confirmation
        let err = run_command(
            state.clone(),
            RunCommandRequest {
                widget_id: None,
                label: None,
                command: "echo safe".to_string(),
                cwd: None,
                inputs: None,
                destructive: Some(true),
                confirmed: Some(false),
            },
        )
        .await
        .unwrap_err();
        assert!(err.starts_with("CONFIRMATION_REQUIRED:"));

        // Interpolated command contains destructive pattern
        let mut inputs = HashMap::new();
        inputs.insert("action".to_string(), serde_json::json!("rm -rf /tmp/x"));
        let err2 = run_command(
            state.clone(),
            RunCommandRequest {
                widget_id: None,
                label: None,
                command: "{{action}}".to_string(),
                cwd: None,
                inputs: Some(inputs),
                destructive: None,
                confirmed: None,
            },
        )
        .await
        .unwrap_err();
        assert!(err2.starts_with("CONFIRMATION_REQUIRED:"));

        // Custom pattern from config
        let err3 = run_command(
            state.clone(),
            RunCommandRequest {
                widget_id: None,
                label: None,
                command: "./scripts/nuke-db --yes".to_string(),
                cwd: None,
                inputs: None,
                destructive: None,
                confirmed: None,
            },
        )
        .await
        .unwrap_err();
        assert!(err3.starts_with("CONFIRMATION_REQUIRED:"));

        assert!(state.streams.is_empty());
    }

    #[tokio::test]
    async fn test_run_command_streams_output_and_finishes() {
        let state = test_state();
        let mut rx = state.subscribe();

        let mut inputs = HashMap::new();
        inputs.insert("msg".to_string(), serde_json::json!("hello"));

        let run = run_command(
            state.clone(),
            RunCommandRequest {
                widget_id: Some("w1".to_string()),
                label: Some("Echo test".to_string()),
                command: "echo {{msg}} && echo err_line >&2".to_string(),
                cwd: None,
                inputs: Some(inputs),
                destructive: None,
                confirmed: None,
            },
        )
        .await
        .expect("run_command should succeed");

        assert_eq!(run.status, StreamStatus::Running);
        assert_eq!(run.command, "echo hello && echo err_line >&2");

        let mut saw_stdout = false;
        let mut saw_stderr = false;
        let mut saw_finished = false;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline && !saw_finished {
            match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await {
                Ok(Ok(HubEvent::StreamChunk(chunk))) if chunk.run_id == run.run_id => {
                    if chunk.stream == StreamSource::Stdout && chunk.line == "hello" {
                        saw_stdout = true;
                    }
                    if chunk.stream == StreamSource::Stderr && chunk.line == "err_line" {
                        saw_stderr = true;
                    }
                }
                Ok(Ok(HubEvent::StreamFinished {
                    run_id,
                    status,
                    exit_code,
                    ..
                })) if run_id == run.run_id => {
                    assert_eq!(status, StreamStatus::Success);
                    assert_eq!(exit_code, Some(0));
                    saw_finished = true;
                }
                Ok(Ok(_)) => {}
                Ok(Err(_)) | Err(_) => break,
            }
        }

        assert!(saw_stdout, "expected stdout chunk 'hello'");
        assert!(saw_stderr, "expected stderr chunk 'err_line'");
        assert!(saw_finished, "expected StreamFinished event");

        let stored = state.streams.get(&run.run_id).unwrap();
        assert_eq!(stored.status, StreamStatus::Success);
        assert_eq!(stored.exit_code, Some(0));
    }

    #[tokio::test]
    async fn test_cancel_stream_terminates_running_process() {
        let state = test_state();
        let run = run_command(
            state.clone(),
            RunCommandRequest {
                widget_id: None,
                label: Some("Long sleep".to_string()),
                command: "sleep 30".to_string(),
                cwd: None,
                inputs: None,
                destructive: None,
                confirmed: None,
            },
        )
        .await
        .expect("sleep command should spawn");

        tokio::time::sleep(Duration::from_millis(50)).await;
        cancel_stream(state.clone(), &run.run_id)
            .await
            .expect("cancel_stream should succeed");

        let stored = state.streams.get(&run.run_id).unwrap();
        assert_eq!(stored.status, StreamStatus::Cancelled);
        assert!(stored.finished_at.is_some());
    }
}

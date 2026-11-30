//! Phase 2 — summarizer worker resolution + strictly read-only batch execution.
//!
//! Resolution chain: explicit `semantic_graph.worker_id` → fast tier (OpenAI-compatible HTTP
//! first, then CLI) → standard tier → heuristic. Quota/429 failures follow the worker's
//! `fallback_worker_id` chain. Workers never get a worktree, never run verify gates, and CLI
//! workers run inside an empty scratch directory with read-only flags so they cannot touch the
//! workspace; all code context is passed in the prompt.

use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use tokio::process::Command;

use crate::models::{
    SemanticGraphConfig, SemanticLevel, WorkerRunnerConfig, WorkerStatus, WorkerTier, WorkerView,
};
use crate::state::HubState;

use super::heuristic::{BANNED_LABEL_PATTERNS, LABEL_MAX_CHARS};

const CLI_TIMEOUT_SECS: u64 = 180;
const HTTP_TIMEOUT_SECS: u64 = 120;
const MAX_FALLBACK_HOPS: usize = 4;

#[derive(Debug, Clone)]
pub struct SummaryItem {
    pub id: String,
    pub level: SemanticLevel,
    pub heuristic_label: String,
    pub previous: Option<(String, String)>,
    /// Signatures + snippet (L1) or child labels/summaries (L2/L3).
    pub context: String,
}

#[derive(Debug, Clone)]
pub struct EdgeItem {
    pub id: String,
    pub source_label: String,
    pub target_label: String,
    pub calls: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NodeOutput {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default = "default_meaning_changed")]
    pub meaning_changed: bool,
}

fn default_meaning_changed() -> bool {
    true
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct EdgeOutput {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BatchOutput {
    #[serde(default)]
    pub nodes: Vec<NodeOutput>,
    #[serde(default)]
    pub edges: Vec<EdgeOutput>,
}

#[derive(Debug, Clone)]
pub struct Resolution {
    pub l1: Option<WorkerView>,
    pub upper: Option<WorkerView>,
}

fn usable(w: &WorkerView) -> bool {
    w.enabled && w.status != WorkerStatus::Disabled && w.status != WorkerStatus::Exhausted
}

fn is_http(w: &WorkerView) -> bool {
    matches!(w.runner, WorkerRunnerConfig::OpenaiCompatible { .. })
}

fn explicit_worker(state: &HubState, id: Option<&str>) -> Option<WorkerView> {
    let id = id.map(str::trim).filter(|s| !s.is_empty())?;
    let w = state.workers.get(id).map(|e| e.value().clone())?;
    if usable(&w) {
        return Some(w);
    }
    let mut visited = HashSet::new();
    crate::worker_pool::find_fallback_worker(state, id, &mut visited)
}

/// Use one read-only summarizer for every semantic level.
pub fn resolve(state: &HubState, cfg: &SemanticGraphConfig) -> Resolution {
    let snap = state.worker_pool_snapshot();
    let pool: Vec<WorkerView> = if snap.enabled {
        snap.workers.into_iter().filter(usable).collect()
    } else {
        Vec::new()
    };
    let by_tier = |tier: WorkerTier| -> Option<WorkerView> {
        pool.iter()
            .filter(|w| w.tier == tier)
            .find(|w| is_http(w))
            .or_else(|| pool.iter().find(|w| w.tier == tier))
            .cloned()
    };

    let model_worker = cfg
        .model_id
        .as_deref()
        .and_then(|id| crate::worker_pool::model_preset_view_by_id(state, id));
    let primary = explicit_worker(state, cfg.worker_id.as_deref())
        .or(model_worker)
        .or_else(|| by_tier(WorkerTier::Fast))
        .or_else(|| by_tier(WorkerTier::Standard));

    Resolution {
        l1: primary.clone(),
        upper: primary,
    }
}

fn language_name(lang: &str) -> &'static str {
    let l = lang.trim().to_ascii_lowercase();
    if l.starts_with("ko") {
        "Korean (한국어)"
    } else if l.starts_with("ja") {
        "Japanese (日本語)"
    } else if l.starts_with("zh") {
        "Simplified Chinese (简体中文)"
    } else {
        "English"
    }
}

pub const SYSTEM_PROMPT: &str = "You are a strictly read-only code summarizer for the Pineburst Semantic Tree Graph. Never modify, create, or delete files and never run commands. All code context you need is in the prompt. Respond with a single JSON object only.";

pub fn build_prompt(
    level: SemanticLevel,
    lang: &str,
    items: &[SummaryItem],
    edges: &[EdgeItem],
) -> String {
    let level_desc = match level {
        SemanticLevel::L1 => {
            "L1 behavior units (an entry/public symbol plus the private helpers only it calls)"
        }
        SemanticLevel::L2 => "L2 feature blocks (call-dense groups of L1 behavior units)",
        SemanticLevel::L3 => "L3 areas/domains (top-level subsystems grouping L2 feature blocks)",
    };
    let banned = BANNED_LABEL_PATTERNS
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = format!(
        "Name and summarize the following {level_desc}.\n\n\
Rules:\n\
- Write every label and summary in {lang_name}.\n\
- label: verb+object phrase, at most {LABEL_MAX_CHARS} characters (e.g. \"할당량 소진 시 대체 워커 탐색\" style, but shorter).\n\
- A label MUST reveal at least one of: the input, the state change, or the output. Name the concrete behavior.\n\
- Never use vague labels such as {banned}.\n\
- summary: 1-2 sentences describing the role and its inputs/outputs.\n\
- When an item has `previous`, compare behavior: set \"meaning_changed\": false if it is only a refactor or bug fix with the same behavior (you may then repeat the previous label/summary); otherwise true.\n\
- edges: give each listed edge a short verb phrase describing the caller's intent (e.g. \"429 감지 시 폴백 위임\").\n\n\
Return exactly: {{\"nodes\":[{{\"id\":\"...\",\"label\":\"...\",\"summary\":\"...\",\"meaning_changed\":true}}],\"edges\":[{{\"id\":\"...\",\"label\":\"...\"}}]}}\n\n",
        lang_name = language_name(lang),
    );
    out.push_str("Items:\n");
    for item in items {
        out.push_str(&format!("### id: {}\n", item.id));
        out.push_str(&format!("heuristic_label: {}\n", item.heuristic_label));
        if let Some((pl, ps)) = &item.previous {
            out.push_str(&format!("previous: {{label: {pl:?}, summary: {ps:?}}}\n"));
        }
        out.push_str(&item.context);
        if !item.context.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    if !edges.is_empty() {
        out.push_str("Edges:\n");
        for e in edges {
            out.push_str(&format!(
                "- id: {} | {} -> {} | underlying calls: {}\n",
                e.id,
                e.source_label,
                e.target_label,
                e.calls.join(", ")
            ));
        }
    }
    out
}

/// Extract the first parseable JSON object from model output (tolerates prose and code fences).
pub fn parse_batch_output(text: &str) -> Option<BatchOutput> {
    let trimmed = text.trim();
    if let Ok(v) = serde_json::from_str::<BatchOutput>(trimmed) {
        return Some(v);
    }
    let bytes: Vec<(usize, char)> = trimmed.char_indices().collect();
    for (start_idx, &(start, c)) in bytes.iter().enumerate() {
        if c != '{' {
            continue;
        }
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escaped = false;
        for &(pos, ch) in &bytes[start_idx..] {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
                continue;
            }
            match ch {
                '"' => in_str = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let candidate = &trimmed[start..pos + ch.len_utf8()];
                        if let Ok(v) = serde_json::from_str::<BatchOutput>(candidate) {
                            if !v.nodes.is_empty() || !v.edges.is_empty() {
                                return Some(v);
                            }
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    None
}

async fn invoke_once(worker: &WorkerView, prompt: &str) -> Result<String, String> {
    match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            // Empty scratch cwd: the agent has nothing to edit, and no worktree is created.
            let scratch =
                std::env::temp_dir().join(format!("pineburst-semantic-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&scratch).map_err(|e| format!("scratch dir: {e}"))?;
            let cwd_str = scratch.to_string_lossy().to_string();
            let full_prompt = format!("{SYSTEM_PROMPT}\n\n{prompt}");
            let mut resolved =
                crate::worker_pool::substitute_cli_args(args, &full_prompt, None, &cwd_str);
            if !args.iter().any(|a| a.contains("{{prompt}}")) {
                resolved.push(full_prompt.clone());
            }
            let resolved = crate::ask::apply_readonly_cli_flags(command, resolved);
            let mut cmd = Command::new(command);
            cmd.args(&resolved)
                .current_dir(&scratch)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let result =
                tokio::time::timeout(Duration::from_secs(CLI_TIMEOUT_SECS), cmd.output()).await;
            let _ = std::fs::remove_dir_all(&scratch);
            let out = result
                .map_err(|_| format!("Summarizer '{}' timed out", worker.id))?
                .map_err(|e| format!("Failed to launch summarizer '{}': {e}", worker.id))?;
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.status.success() && !stdout.trim().is_empty() {
                Ok(stdout)
            } else {
                Err(format!(
                    "Summarizer '{}' exited with {:?}: {}",
                    worker.id,
                    out.status.code(),
                    if stderr.trim().is_empty() {
                        stdout.trim()
                    } else {
                        stderr.trim()
                    }
                ))
            }
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            ..
        } => {
            let api_key = api_key_env
                .as_deref()
                .and_then(|env| std::env::var(env).ok());
            let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
                .build()
                .map_err(|e| e.to_string())?;
            let send = |json_mode: bool| {
                let mut body = json!({
                    "model": model,
                    "messages": [
                        {"role": "system", "content": SYSTEM_PROMPT},
                        {"role": "user", "content": prompt}
                    ],
                    "stream": false,
                    "temperature": 0.2
                });
                if json_mode {
                    body["response_format"] = json!({"type": "json_object"});
                }
                let mut req = client.post(&url).json(&body);
                if let Some(k) = &api_key {
                    req = req.bearer_auth(k);
                }
                req.send()
            };
            let mut resp = send(true)
                .await
                .map_err(|e| format!("Summarizer request failed: {e}"))?;
            if resp.status() == reqwest::StatusCode::BAD_REQUEST {
                // Some OpenAI-compatible servers reject response_format; retry without it.
                resp = send(false)
                    .await
                    .map_err(|e| format!("Summarizer request failed: {e}"))?;
            }
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(format!(
                    "Summarizer HTTP {}: {}",
                    status.as_u16(),
                    body.trim()
                ));
            }
            let parsed: serde_json::Value =
                serde_json::from_str(&body).map_err(|e| format!("Invalid summarizer JSON: {e}"))?;
            Ok(parsed["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string())
        }
    }
}

fn is_quota(err: &str) -> bool {
    err.contains("HTTP 429") || crate::worker_pool::is_quota_error_text(err)
}

/// Run one batch on `worker`, following the fallback chain on quota exhaustion.
/// Returns the parsed output and the id of the worker that produced it.
pub async fn run_batch(
    state: &HubState,
    worker: &WorkerView,
    prompt: &str,
) -> Result<(BatchOutput, String), String> {
    let mut current = worker.clone();
    let mut visited: HashSet<String> = HashSet::new();
    let mut last_err = String::new();
    for _ in 0..MAX_FALLBACK_HOPS {
        match invoke_once(&current, prompt).await {
            Ok(text) => {
                return parse_batch_output(&text)
                    .map(|out| (out, current.id.clone()))
                    .ok_or_else(|| {
                        format!("Summarizer '{}' returned no parseable JSON", current.id)
                    });
            }
            Err(err) if is_quota(&err) => {
                last_err = err;
                match crate::worker_pool::find_fallback_worker(state, &current.id, &mut visited) {
                    Some(next) => current = next,
                    None => break,
                }
            }
            Err(err) => return Err(err),
        }
    }
    Err(if last_err.is_empty() {
        "Summarizer fallback chain exhausted".to_string()
    } else {
        last_err
    })
}

/// True when a CLI worker binary resolves on this host or the worker is HTTP-based.
pub fn worker_runnable(worker: &WorkerView, workspace_root: &Path) -> bool {
    match &worker.runner {
        WorkerRunnerConfig::OpenaiCompatible { .. } => true,
        WorkerRunnerConfig::Cli { command, .. } => {
            let p = Path::new(command);
            if p.is_absolute() || command.contains('/') {
                return p.exists() || workspace_root.join(p).exists();
            }
            std::env::var_os("PATH")
                .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(command).is_file()))
                .unwrap_or(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_embedded_in_prose() {
        let text = "Sure! Here you go:\n```json\n{\"nodes\":[{\"id\":\"sem:l1:a\",\"label\":\"설정 로드\",\"summary\":\"s\",\"meaning_changed\":false}],\"edges\":[]}\n```";
        let out = parse_batch_output(text).expect("parse");
        assert_eq!(out.nodes.len(), 1);
        assert!(!out.nodes[0].meaning_changed);
        assert!(parse_batch_output("no json here").is_none());
    }

    #[test]
    fn prompt_includes_rules_and_previous() {
        let items = vec![SummaryItem {
            id: "sem:l1:x".into(),
            level: SemanticLevel::L1,
            heuristic_label: "x 생성".into(),
            previous: Some(("이전 라벨".into(), "이전 요약".into())),
            context: "signature: fn x()".into(),
        }];
        let p = build_prompt(SemanticLevel::L1, "ko", &items, &[]);
        assert!(p.contains("Korean"));
        assert!(p.contains("meaning_changed"));
        assert!(p.contains("이전 라벨"));
        assert!(p.contains("기타 처리"));
    }
}

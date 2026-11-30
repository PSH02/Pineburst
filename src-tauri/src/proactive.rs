use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use dashmap::DashMap;
use serde_json::json;
use tokio::process::Command;
use uuid::Uuid;

use crate::gatekeeper::path_matches_pattern;
use crate::models::{
    AgentStatus, HubEvent, ProactivePromptRecord, ProactiveStatus, ProactiveTriggerId,
    WorkerRunnerConfig, WorkerStatus, WorkerTier, WorkerView,
};
use crate::state::HubState;

const MAX_RECENT_PROMPTS: usize = 20;
const MAX_PROMPT_LINES: usize = 10;
const FAST_WORKER_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone)]
struct PendingHygiene {
    target: String,
    headline: String,
    prompt_text: String,
    related_paths: Vec<String>,
    canonical_hint: Option<String>,
}

struct DetectorState {
    weak: Weak<HubState>,
    failures: HashMap<String, Vec<(DateTime<Utc>, String)>>,
    last_edit_at: Option<DateTime<Utc>>,
    edited_files_diff_lines: HashMap<String, u32>,
    total_diff_lines_since_milestone: u32,
    last_failure_summary: Option<(String, String, DateTime<Utc>)>,
    pending_hygiene: Option<PendingHygiene>,
}

impl DetectorState {
    fn new(weak: Weak<HubState>) -> Self {
        Self {
            weak,
            failures: HashMap::new(),
            last_edit_at: None,
            edited_files_diff_lines: HashMap::new(),
            total_diff_lines_since_milestone: 0,
            last_failure_summary: None,
            pending_hygiene: None,
        }
    }
}

static DETECTOR_REGISTRY: OnceLock<DashMap<usize, Arc<Mutex<DetectorState>>>> = OnceLock::new();

fn detector_registry() -> &'static DashMap<usize, Arc<Mutex<DetectorState>>> {
    DETECTOR_REGISTRY.get_or_init(DashMap::new)
}

fn detector_for(state: &Arc<HubState>) -> Arc<Mutex<DetectorState>> {
    let reg = detector_registry();
    let key = Arc::as_ptr(state) as usize;
    reg.retain(|_, v| {
        v.try_lock()
            .map(|guard| guard.weak.strong_count() > 0)
            .unwrap_or(true)
    });
    if let Some(existing) = reg.get(&key) {
        let valid = existing
            .try_lock()
            .map(|g| g.weak.strong_count() > 0)
            .unwrap_or(true);
        if valid {
            return existing.value().clone();
        }
    }
    let fresh = Arc::new(Mutex::new(DetectorState::new(Arc::downgrade(state))));
    reg.insert(key, fresh.clone());
    fresh
}

fn trigger_id_slug(trigger_id: ProactiveTriggerId) -> &'static str {
    match trigger_id {
        ProactiveTriggerId::Thrashing => "thrashing",
        ProactiveTriggerId::PostMilestone => "post_milestone",
        ProactiveTriggerId::HygieneAlert => "hygiene_alert",
        ProactiveTriggerId::WelcomeBack => "welcome_back",
    }
}

fn topic_key(trigger_id: ProactiveTriggerId, target: &str) -> String {
    format!("{}:{}", trigger_id_slug(trigger_id), target.trim())
}

fn clean_rel_path(state: &HubState, raw: &str) -> String {
    let norm = state.normalize_path(raw.trim()).replace('\\', "/");
    norm.strip_prefix("./").unwrap_or(&norm).to_string()
}

fn clamp_prompt(text: &str, max_chars: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .take(MAX_PROMPT_LINES)
        .collect();
    let joined = lines.join("\n");
    if max_chars == 0 || joined.chars().count() <= max_chars {
        return joined;
    }
    let limit = max_chars.saturating_sub(3);
    let mut out: String = joined.chars().take(limit).collect();
    out.push_str("...");
    out
}

fn tail_error_snippet(err_tail: &str, max_chars: usize) -> String {
    let non_empty: Vec<&str> = err_tail
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = if non_empty.len() > 3 {
        non_empty[non_empty.len() - 3..].join(" | ")
    } else {
        non_empty.join(" | ")
    };
    if tail.chars().count() <= max_chars {
        tail
    } else {
        let skip = tail.chars().count().saturating_sub(max_chars);
        let suffix: String = tail.chars().skip(skip).collect();
        format!("...{suffix}")
    }
}

pub fn can_emit_trigger(
    state: &Arc<HubState>,
    trigger_id: ProactiveTriggerId,
    target: &str,
) -> bool {
    can_emit_trigger_at(state, trigger_id, target, Utc::now())
}

fn can_emit_trigger_at(
    state: &Arc<HubState>,
    trigger_id: ProactiveTriggerId,
    target: &str,
    now: DateTime<Utc>,
) -> bool {
    let cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .proactive
        .clone();

    if !cfg.enabled {
        return false;
    }

    let trigger_enabled = match trigger_id {
        ProactiveTriggerId::Thrashing => cfg.triggers.thrashing.enabled,
        ProactiveTriggerId::PostMilestone => cfg.triggers.post_milestone.enabled,
        ProactiveTriggerId::HygieneAlert => cfg.triggers.hygiene_alert.enabled,
        ProactiveTriggerId::WelcomeBack => cfg.triggers.welcome_back.enabled,
    };
    if !trigger_enabled {
        return false;
    }

    let (snoozed_until, muted, hourly_count, last_topic_at, runtime_last_activity) = {
        let runtime = state
            .proactive_runtime
            .read()
            .expect("proactive_runtime lock poisoned");
        let cutoff = now - ChronoDuration::hours(1);
        let hourly = runtime
            .prompt_timestamps
            .iter()
            .filter(|ts| **ts >= cutoff)
            .count();
        let key = topic_key(trigger_id, target);
        (
            runtime.snoozed_until,
            runtime.muted_triggers.contains(&trigger_id),
            hourly,
            runtime.topic_last_prompted.get(&key).copied(),
            runtime.last_user_activity_at,
        )
    };

    // 3) Snooze & Mute
    if snoozed_until.is_some_and(|until| until > now) {
        return false;
    }
    if muted {
        return false;
    }

    // 2) Cooldown & Hourly Budget
    if hourly_count >= cfg.max_per_hour as usize {
        return false;
    }
    if let Some(last_at) = last_topic_at {
        if (now - last_at) < ChronoDuration::minutes(cfg.topic_cooldown_min as i64) {
            return false;
        }
    }

    // 1) Focus Guard (explicit thrashing failure bypasses Focus Guard)
    if trigger_id != ProactiveTriggerId::Thrashing {
        if state
            .agents
            .iter()
            .any(|a| a.value().status == AgentStatus::Editing)
        {
            return false;
        }
        let det_arc = detector_for(state);
        let det_last_edit = det_arc
            .lock()
            .expect("detector lock poisoned")
            .last_edit_at;
        let last_edit = det_last_edit.or(runtime_last_activity);
        if let Some(t) = last_edit {
            if (now - t).num_seconds() < cfg.focus_guard_sec as i64 {
                return false;
            }
        }
    }

    true
}

fn select_fast_worker(state: &HubState, preferred_id: &str) -> Option<WorkerView> {
    let pool_enabled = *state
        .worker_pool_enabled
        .read()
        .expect("worker_pool_enabled lock poisoned");
    if !pool_enabled {
        return None;
    }
    if !preferred_id.trim().is_empty() {
        if let Some(w) = state.workers.get(preferred_id.trim()) {
            let v = w.value();
            if v.enabled && v.status == WorkerStatus::Standby && v.tier == WorkerTier::Fast {
                return Some(v.clone());
            }
        }
    }
    state
        .workers
        .iter()
        .map(|e| e.value().clone())
        .find(|w| w.enabled && w.status == WorkerStatus::Standby && w.tier == WorkerTier::Fast)
}

pub fn evaluate_worker_response_for_silence(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first_line = trimmed.lines().next().unwrap_or("").trim();
    if trimmed.eq_ignore_ascii_case("SILENT") || first_line.eq_ignore_ascii_case("SILENT") {
        return None;
    }
    Some(trimmed.to_string())
}

async fn maybe_refine_with_fast_worker(
    state: &HubState,
    worker: &WorkerView,
    trigger_id: ProactiveTriggerId,
    draft_prompt: &str,
    facts: &str,
    prompt_language: &str,
    max_chars: usize,
) -> Option<String> {
    let sys_prompt = format!(
        "You are Pineburst's quiet Proactive Companion. Output ONLY a concise, copy-ready prompt (<= {max_chars} chars, <= 8 lines, language: {prompt_language}) grounded strictly in the provided facts, OR output exactly SILENT if no prompt is truly helpful."
    );
    let user_prompt = format!(
        "Trigger: {}\nFacts:\n{}\n\nDraft prompt:\n{}\n\nRefine concisely or respond with SILENT.",
        trigger_id_slug(trigger_id),
        facts,
        draft_prompt
    );

    let raw_output: Option<String> = match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, cwd } => {
            let cmd_trimmed = command.trim();
            if cmd_trimmed.is_empty() {
                return Some(draft_prompt.to_string());
            }
            let effective_cwd = cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|c| state.resolve_path(c))
                .unwrap_or_else(|| state.workspace_root());
            let cwd_str = effective_cwd.to_string_lossy().to_string();
            let final_args = if args.is_empty() {
                vec![user_prompt.clone()]
            } else {
                crate::worker_pool::substitute_cli_args(args, &user_prompt, None, &cwd_str)
            };

            let fut = Command::new(cmd_trimmed)
                .args(&final_args)
                .current_dir(&effective_cwd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .output();

            match tokio::time::timeout(Duration::from_secs(FAST_WORKER_TIMEOUT_SECS), fut).await {
                Ok(Ok(out)) if out.status.success() => {
                    Some(String::from_utf8_lossy(&out.stdout).to_string())
                }
                _ => return Some(draft_prompt.to_string()),
            }
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            ..
        } => {
            let api_key = match api_key_env.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(env_name) => match std::env::var(env_name) {
                    Ok(v) if !v.trim().is_empty() => Some(v),
                    _ => return Some(draft_prompt.to_string()),
                },
                None => None,
            };
            let client = match reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(FAST_WORKER_TIMEOUT_SECS))
                .build()
            {
                Ok(c) => c,
                Err(_) => return Some(draft_prompt.to_string()),
            };
            let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
            let mut req = client.post(&url).json(&json!({
                "model": model,
                "messages": [
                    { "role": "system", "content": sys_prompt },
                    { "role": "user", "content": user_prompt }
                ],
                "stream": false
            }));
            if let Some(k) = api_key {
                req = req.bearer_auth(k);
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp.text().await.unwrap_or_default();
                    serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| {
                            v["choices"][0]["message"]["content"]
                                .as_str()
                                .map(ToOwned::to_owned)
                        })
                }
                _ => return Some(draft_prompt.to_string()),
            }
        }
    };

    match raw_output {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(draft_prompt.to_string())
            } else {
                evaluate_worker_response_for_silence(trimmed)
                    .map(|refined| clamp_prompt(&refined, max_chars))
            }
        }
        None => Some(draft_prompt.to_string()),
    }
}

async fn emit_proactive_prompt(
    state: &Arc<HubState>,
    trigger_id: ProactiveTriggerId,
    target: &str,
    headline: String,
    draft_prompt: String,
    facts: String,
    related_paths: Vec<String>,
) -> Option<ProactivePromptRecord> {
    let now = Utc::now();
    if !can_emit_trigger_at(state, trigger_id, target, now) {
        return None;
    }

    let cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .proactive
        .clone();

    let clamped_draft = clamp_prompt(&draft_prompt, cfg.max_prompt_chars);
    let final_prompt = if let Some(worker) = select_fast_worker(state, &cfg.worker_id) {
        match maybe_refine_with_fast_worker(
            state,
            &worker,
            trigger_id,
            &clamped_draft,
            &facts,
            &cfg.prompt_language,
            cfg.max_prompt_chars,
        )
        .await
        {
            Some(refined) => clamp_prompt(&refined, cfg.max_prompt_chars),
            None => return None, // SILENT escape hatch triggered
        }
    } else {
        clamped_draft
    };

    if final_prompt.trim().is_empty() {
        return None;
    }

    let record = ProactivePromptRecord {
        id: Uuid::new_v4().to_string(),
        trigger_id,
        headline: headline.clone(),
        prompt_text: final_prompt.clone(),
        related_paths: related_paths.clone(),
        created_at: now,
    };

    {
        let mut runtime = state
            .proactive_runtime
            .write()
            .expect("proactive_runtime lock poisoned");
        let cutoff = now - ChronoDuration::hours(1);
        runtime.prompt_timestamps.retain(|ts| *ts >= cutoff);
        runtime.prompt_timestamps.push(now);
        runtime
            .topic_last_prompted
            .insert(topic_key(trigger_id, target), now);
        runtime.recent_prompts.insert(0, record.clone());
        if runtime.recent_prompts.len() > MAX_RECENT_PROMPTS {
            runtime.recent_prompts.truncate(MAX_RECENT_PROMPTS);
        }
    }

    let first_path = related_paths.first().cloned();
    state.post_board_message_with_meta(
        "system",
        None,
        format!("{headline}\n\n{final_prompt}"),
        first_path,
        Some(json!({
            "kind": "proactive_prompt",
            "prompt_id": record.id,
            "trigger_id": trigger_id,
            "headline": headline,
            "prompt_text": final_prompt,
            "related_paths": related_paths,
        })),
    );

    state.emit(HubEvent::ProactiveStatusUpdated(state.proactive_status()));
    Some(record)
}

pub async fn record_stream_failure_and_maybe_propose(
    state: Arc<HubState>,
    target: &str,
    err_tail: &str,
) -> Option<ProactivePromptRecord> {
    let now = Utc::now();
    let clean_target = {
        let t = target.trim();
        if t.is_empty() {
            "command".to_string()
        } else {
            t.to_string()
        }
    };

    let (thrashing_cfg, lang) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (
            cfg.proactive.triggers.thrashing.clone(),
            cfg.proactive.prompt_language.clone(),
        )
    };

    let (count, recent_tail) = {
        let det_arc = detector_for(&state);
        let mut det = det_arc.lock().expect("detector lock poisoned");
        let window = ChronoDuration::minutes(thrashing_cfg.window_min as i64);
        let failure_count = {
            let list = det.failures.entry(clean_target.clone()).or_default();
            list.retain(|(ts, _)| now - *ts <= window);
            list.push((now, err_tail.to_string()));
            list.len()
        };
        det.last_failure_summary = Some((clean_target.clone(), err_tail.to_string(), now));
        (failure_count, tail_error_snippet(err_tail, 150))
    };

    // Engine 4: Trigger speculative background shadow fix on test/build failure when enabled
    {
        let spec_cfg = state
            .config
            .read()
            .expect("config lock poisoned")
            .speculative
            .clone();
        if spec_cfg.enabled
            && spec_cfg
                .triggers
                .iter()
                .any(|t| t == "test_failure" || (count >= thrashing_cfg.failure_threshold as usize && t == "thrashing"))
        {
            let st = state.clone();
            let title = format!("Fix failure in {clean_target}");
            let task = format!(
                "Investigate and fix the recent failure in `{clean_target}`:\n{recent_tail}"
            );
            let source_ref = format!("failure:{clean_target}");
            spawn_speculative_execution(
                st,
                crate::models::TriggerSpeculativeRequest {
                    trigger: crate::models::SpeculativeTriggerKind::TestFailure,
                    title,
                    task,
                    source_ref: Some(source_ref),
                    related_path: None,
                    verify_cmd: None,
                },
            );
        }
    }

    if thrashing_cfg.failure_threshold == 0 || count < thrashing_cfg.failure_threshold as usize {
        return None;
    }

    let is_ko = lang.eq_ignore_ascii_case("ko");
    let headline = if is_ko {
        format!(
            "`{clean_target}` 연속 실패 ({count}회 / {}분)",
            thrashing_cfg.window_min
        )
    } else {
        format!(
            "Repeated failures on `{clean_target}` ({count}x in {}m)",
            thrashing_cfg.window_min
        )
    };

    let draft_prompt = if is_ko {
        format!(
            "`{clean_target}`가 {}분 내 {count}회 실패했습니다.\n마지막 오류: {recent_tail}\n같은 수정을 반복하기 전에 읽기 전용 Ask로 근본 원인을 진단하거나 테스트 범위를 좁혀 보세요.",
            thrashing_cfg.window_min
        )
    } else {
        format!(
            "`{clean_target}` failed {count} times within {}m.\nLast error: {recent_tail}\nPause and diagnose the root cause read-only before retrying the same edit.",
            thrashing_cfg.window_min
        )
    };

    let facts = format!(
        "target={clean_target}, failures={count}, window_min={}, err_tail={recent_tail}",
        thrashing_cfg.window_min
    );

    let related_paths = if clean_target.contains('/') || clean_target.contains('.') {
        vec![clean_rel_path(&state, &clean_target)]
    } else {
        Vec::new()
    };

    emit_proactive_prompt(
        &state,
        ProactiveTriggerId::Thrashing,
        &clean_target,
        headline,
        draft_prompt,
        facts,
        related_paths,
    )
    .await
}

fn find_stale_research(state: &HubState, now: DateTime<Utc>) -> Option<(String, String)> {
    let research_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .research
        .clone();
    let root_dir = state.resolve_path(&research_cfg.root);
    let entries = std::fs::read_dir(&root_dir).ok()?;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("md") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut status_val: Option<String> = None;
        let mut researched_at: Option<NaiveDate> = None;
        let mut expires_days = research_cfg.default_expires_after_days;

        for line in content.lines().take(30) {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("status:") {
                status_val = Some(rest.trim().trim_matches('"').to_ascii_lowercase());
            } else if let Some(rest) = trimmed.strip_prefix("researched_at:") {
                let raw_date = rest.trim().trim_matches('"');
                researched_at = NaiveDate::parse_from_str(raw_date, "%Y-%m-%d").ok();
            } else if let Some(rest) = trimmed.strip_prefix("expires_after_days:") {
                if let Ok(days) = rest.trim().parse::<u32>() {
                    expires_days = days;
                }
            }
        }

        if matches!(status_val.as_deref(), Some("superseded") | Some("archived")) {
            continue;
        }

        if let Some(date) = researched_at {
            let age_days = (now.date_naive() - date).num_days();
            if age_days > i64::from(expires_days) {
                let rel = clean_rel_path(&state, &path.to_string_lossy());
                return Some((
                    rel,
                    format!("researched_at {} ({}d > {}d)", date, age_days, expires_days),
                ));
            }
        }
    }
    None
}

fn file_line_count(path: &Path) -> Option<u32> {
    let content = std::fs::read_to_string(path).ok()?;
    Some(content.lines().count() as u32)
}

pub async fn record_edit_and_check_hygiene(
    state: Arc<HubState>,
    path: &str,
    diff_lines: u32,
) -> Option<ProactivePromptRecord> {
    let now = Utc::now();
    let norm_path = clean_rel_path(&state, path);

    {
        let det_arc = detector_for(&state);
        let mut det = det_arc.lock().expect("detector lock poisoned");
        det.last_edit_at = Some(now);
        *det.edited_files_diff_lines
            .entry(norm_path.clone())
            .or_insert(0) += diff_lines;
        det.total_diff_lines_since_milestone =
            det.total_diff_lines_since_milestone.saturating_add(diff_lines);
    }
    {
        let mut runtime = state
            .proactive_runtime
            .write()
            .expect("proactive_runtime lock poisoned");
        runtime.last_user_activity_at = Some(now);
    }

    let (arch_cfg, lang) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (cfg.architecture_guard.clone(), cfg.proactive.prompt_language.clone())
    };
    let is_ko = lang.eq_ignore_ascii_case("ko");

    let mut finding: Option<PendingHygiene> = None;

    let abs_path = state.resolve_path(&norm_path);
    let current_lines = file_line_count(&abs_path).unwrap_or(0);

    if arch_cfg.enabled {
        let mimic_match = arch_cfg
            .do_not_mimic
            .iter()
            .find(|r| path_matches_pattern(&norm_path, &r.pattern));
        let frozen_match = arch_cfg
            .frozen_paths
            .iter()
            .any(|p| path_matches_pattern(&norm_path, p));

        let grows_past_threshold =
            diff_lines > 0 || current_lines > arch_cfg.max_file_lines_on_growth;

        if (mimic_match.is_some() || frozen_match) && grows_past_threshold {
            let prefer = mimic_match
                .map(|m| m.prefer_instead.clone())
                .or_else(|| arch_cfg.canonical.first().map(|c| c.path.clone()));
            let canonical_hint = prefer.as_deref().unwrap_or("canonical module");
            let headline = if is_ko {
                format!("아키텍처 위생 경고: `{norm_path}` 비대화")
            } else {
                format!("Architecture hygiene alert: `{norm_path}` growth")
            };
            let prompt_text = if is_ko {
                format!(
                    "`{norm_path}`({current_lines}줄, +{diff_lines}줄)가 보호/비모방 임계치를 넘었습니다.\n대신 `{canonical_hint}`에 로직을 두고 여기는 얇은 어댑터로 분리할지 검토해 주세요."
                )
            } else {
                format!(
                    "`{norm_path}` ({current_lines} lines, +{diff_lines} diff) grew past threshold.\nConsider moving new logic to `{canonical_hint}` and keeping only a thin adapter here."
                )
            };
            finding = Some(PendingHygiene {
                target: norm_path.clone(),
                headline,
                prompt_text,
                related_paths: vec![norm_path.clone()],
                canonical_hint: prefer,
            });
        } else if diff_lines > 0 && current_lines > arch_cfg.max_file_lines_on_growth {
            let headline = if is_ko {
                format!("파일 크기 경고: `{norm_path}` ({current_lines}줄)")
            } else {
                format!("File growth alert: `{norm_path}` ({current_lines} lines)")
            };
            let prompt_text = if is_ko {
                format!(
                    "`{norm_path}`가 {current_lines}줄(상한 {}줄)을 초과했습니다. 책임 단위로 모듈 분리를 검토해 주세요.",
                    arch_cfg.max_file_lines_on_growth
                )
            } else {
                format!(
                    "`{norm_path}` reached {current_lines} lines (limit {}). Consider splitting responsibilities into a focused module.",
                    arch_cfg.max_file_lines_on_growth
                )
            };
            finding = Some(PendingHygiene {
                target: norm_path.clone(),
                headline,
                prompt_text,
                related_paths: vec![norm_path.clone()],
                canonical_hint: None,
            });
        }
    }

    if finding.is_none() {
        if let Some((research_path, reason)) = find_stale_research(&state, now) {
            let headline = if is_ko {
                format!("오래된 리서치 문서 감지: `{research_path}`")
            } else {
                format!("Stale research detected: `{research_path}`")
            };
            let prompt_text = if is_ko {
                format!(
                    "`{research_path}` ({reason})가 만료되었습니다. 현재 코드/의존성 기준으로 갱신하거나 superseded로 표시해 주세요."
                )
            } else {
                format!(
                    "`{research_path}` ({reason}) is stale. Refresh it against current code/deps or mark it superseded."
                )
            };
            finding = Some(PendingHygiene {
                target: research_path.clone(),
                headline,
                prompt_text,
                related_paths: vec![research_path],
                canonical_hint: None,
            });
        }
    }

    let pending = finding?;
    let facts = format!(
        "path={}, diff_lines={}, file_lines={}, canonical={}",
        pending.target,
        diff_lines,
        current_lines,
        pending.canonical_hint.as_deref().unwrap_or("none")
    );

    if can_emit_trigger_at(&state, ProactiveTriggerId::HygieneAlert, &pending.target, now) {
        emit_proactive_prompt(
            &state,
            ProactiveTriggerId::HygieneAlert,
            &pending.target,
            pending.headline,
            pending.prompt_text,
            facts,
            pending.related_paths,
        )
        .await
    } else {
        let det_arc = detector_for(&state);
        det_arc.lock().expect("detector lock poisoned").pending_hygiene = Some(pending);
        None
    }
}

pub async fn check_post_milestone_on_idle(state: Arc<HubState>) -> Option<ProactivePromptRecord> {
    let now = Utc::now();

    // Never emit milestone or hygiene prompts while an agent is actively editing
    if state
        .agents
        .iter()
        .any(|a| a.value().status == AgentStatus::Editing)
    {
        return None;
    }

    let (pm_cfg, lang) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (
            cfg.proactive.triggers.post_milestone.clone(),
            cfg.proactive.prompt_language.clone(),
        )
    };
    let is_ko = lang.eq_ignore_ascii_case("ko");

    let (total_diff, edited_paths, last_activity, pending_hygiene) = {
        let det_arc = detector_for(&state);
        let det = det_arc.lock().expect("detector lock poisoned");
        let state_diffs_total: u32 = state.diffs.iter().map(|e| e.value().len() as u32).sum();
        let total = det.total_diff_lines_since_milestone.max(state_diffs_total);
        let mut paths: Vec<(String, u32)> = det
            .edited_files_diff_lines
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        if paths.is_empty() {
            paths = state
                .diffs
                .iter()
                .map(|e| (e.key().clone(), e.value().len() as u32))
                .collect();
        }
        paths.sort_by(|a, b| b.1.cmp(&a.1));
        let top_paths: Vec<String> = paths.into_iter().take(5).map(|(p, _)| p).collect();

        let max_agent_seen = state.agents.iter().map(|a| a.value().last_seen).max();
        let runtime_last = state
            .proactive_runtime
            .read()
            .expect("proactive_runtime lock poisoned")
            .last_user_activity_at;
        let last_act = det.last_edit_at.or(runtime_last).or(max_agent_seen);
        (total, top_paths, last_act, det.pending_hygiene.clone())
    };

    if total_diff >= pm_cfg.min_diff_lines {
        let idle_ok = last_activity
            .is_some_and(|t| (now - t).num_seconds() >= pm_cfg.idle_after_sec as i64);
        if idle_ok {
            let target = if edited_paths.is_empty() {
                "workspace".to_string()
            } else {
                edited_paths.join(",")
            };
            if can_emit_trigger_at(&state, ProactiveTriggerId::PostMilestone, &target, now) {
                let paths_str = if edited_paths.is_empty() {
                    "workspace".to_string()
                } else {
                    edited_paths.join(", ")
                };
                let headline = if is_ko {
                    format!("마일스톤 리뷰 제안 ({total_diff}줄 변경)")
                } else {
                    format!("Post-milestone review ({total_diff} diff lines)")
                };
                let draft_prompt = if is_ko {
                    format!(
                        "{total_diff}줄 변경 후 유휴 상태입니다 ({paths_str}).\n검증 레버(테스트/타입체크) 실행과 아키텍처 가드·문서 동기화 점검을 진행할까요?"
                    )
                } else {
                    format!(
                        "Workspace is idle after {total_diff} changed lines ({paths_str}).\nRun verification levers and check architecture guard / doc sync?"
                    )
                };
                let facts = format!("diff_lines={total_diff}, files={paths_str}");
                let emitted = emit_proactive_prompt(
                    &state,
                    ProactiveTriggerId::PostMilestone,
                    &target,
                    headline,
                    draft_prompt,
                    facts,
                    edited_paths,
                )
                .await;
                if emitted.is_some() {
                    let det_arc = detector_for(&state);
                    let mut det = det_arc.lock().expect("detector lock poisoned");
                    det.total_diff_lines_since_milestone = 0;
                    det.edited_files_diff_lines.clear();
                    return emitted;
                }
            }
        }
    }

    if let Some(pending) = pending_hygiene {
        if can_emit_trigger_at(&state, ProactiveTriggerId::HygieneAlert, &pending.target, now) {
            let facts = format!(
                "path={}, canonical={}",
                pending.target,
                pending.canonical_hint.as_deref().unwrap_or("none")
            );
            let emitted = emit_proactive_prompt(
                &state,
                ProactiveTriggerId::HygieneAlert,
                &pending.target,
                pending.headline,
                pending.prompt_text,
                facts,
                pending.related_paths,
            )
            .await;
            if emitted.is_some() {
                let det_arc = detector_for(&state);
                det_arc.lock().expect("detector lock poisoned").pending_hygiene = None;
                return emitted;
            }
        }
    }

    None
}

pub async fn check_welcome_back(state: Arc<HubState>) -> Option<ProactivePromptRecord> {
    let now = Utc::now();
    let (wb_cfg, lang) = {
        let cfg = state.config.read().expect("config lock poisoned");
        (
            cfg.proactive.triggers.welcome_back.clone(),
            cfg.proactive.prompt_language.clone(),
        )
    };
    let is_ko = lang.eq_ignore_ascii_case("ko");

    let last_activity = {
        let runtime_last = state
            .proactive_runtime
            .read()
            .expect("proactive_runtime lock poisoned")
            .last_user_activity_at;
        let det_last = detector_for(&state)
            .lock()
            .expect("detector lock poisoned")
            .last_edit_at;
        let agent_last = state.agents.iter().map(|a| a.value().last_seen).max();
        runtime_last.or(det_last).or(agent_last)
    };

    let away_ok = last_activity
        .is_some_and(|t| (now - t) >= ChronoDuration::hours(wb_cfg.away_threshold_hours as i64));
    if !away_ok {
        return None;
    }

    let mut summary_items: Vec<String> = Vec::new();
    let mut related_paths: Vec<String> = Vec::new();

    let wt_count = state
        .worktree_diffs
        .iter()
        .filter(|e| !e.value().is_empty())
        .count();
    if wt_count > 0 {
        summary_items.push(if is_ko {
            format!("미완료 worktree 변경 {wt_count}개")
        } else {
            format!("{wt_count} unfinished worktree(s)")
        });
    }

    let diff_files: Vec<String> = state.diffs.iter().map(|e| e.key().clone()).collect();
    if !diff_files.is_empty() {
        summary_items.push(if is_ko {
            format!("작업 중 파일 {}개", diff_files.len())
        } else {
            format!("{} modified file(s)", diff_files.len())
        });
        related_paths.extend(diff_files.into_iter().take(4));
    }

    let last_failure = {
        let det_fail = detector_for(&state)
            .lock()
            .expect("detector lock poisoned")
            .last_failure_summary
            .clone();
        det_fail.map(|(t, e, _)| (t, tail_error_snippet(&e, 90)))
    };
    if let Some((fail_target, fail_err)) = last_failure {
        summary_items.push(if is_ko {
            format!("최근 실패 `{fail_target}`: {fail_err}")
        } else {
            format!("Last failure `{fail_target}`: {fail_err}")
        });
    }

    // Silence-by-Default: if nothing unfinished or pending, stay silent!
    if summary_items.is_empty() {
        return None;
    }

    let headline = if is_ko {
        "다시 오신 것을 환영합니다 — 미완료 작업 요약".to_string()
    } else {
        "Welcome back — unfinished work summary".to_string()
    };
    let joined = summary_items.join("\n- ");
    let draft_prompt = if is_ko {
        format!("이전 세션에서 남은 항목:\n- {joined}\n어느 항목부터 이어서 진행할까요?")
    } else {
        format!("Leftover items from your last session:\n- {joined}\nWhich item would you like to resume first?")
    };
    let facts = summary_items.join("; ");

    let emitted = emit_proactive_prompt(
        &state,
        ProactiveTriggerId::WelcomeBack,
        "workspace",
        headline,
        draft_prompt,
        facts,
        related_paths,
    )
    .await;

    if emitted.is_some() {
        state
            .proactive_runtime
            .write()
            .expect("proactive_runtime lock poisoned")
            .last_user_activity_at = Some(now);
    }
    emitted
}

pub fn toggle_proactive(state: &HubState, enabled: bool) -> ProactiveStatus {
    let mut cfg = state.config.read().expect("config lock poisoned").clone();
    cfg.proactive.enabled = enabled;
    let ws = state.workspace_root();
    if ws.exists() {
        let _ = crate::config::save_config(&ws, &cfg);
    }
    state.set_config(cfg);
    let st = state.proactive_status();
    state.emit(HubEvent::ProactiveStatusUpdated(st.clone()));
    st
}

pub fn snooze_proactive(state: &HubState, minutes: u64) -> ProactiveStatus {
    {
        let mut runtime = state
            .proactive_runtime
            .write()
            .expect("proactive_runtime lock poisoned");
        runtime.snoozed_until = if minutes == 0 {
            None
        } else {
            Some(Utc::now() + ChronoDuration::minutes(minutes as i64))
        };
    }
    let st = state.proactive_status();
    state.emit(HubEvent::ProactiveStatusUpdated(st.clone()));
    st
}

pub fn mute_trigger(
    state: &HubState,
    trigger_id: ProactiveTriggerId,
    muted: bool,
) -> ProactiveStatus {
    {
        let mut runtime = state
            .proactive_runtime
            .write()
            .expect("proactive_runtime lock poisoned");
        if muted {
            if !runtime.muted_triggers.contains(&trigger_id) {
                runtime.muted_triggers.push(trigger_id);
            }
        } else {
            runtime.muted_triggers.retain(|t| *t != trigger_id);
        }
    }
    let st = state.proactive_status();
    state.emit(HubEvent::ProactiveStatusUpdated(st.clone()));
    st
}

pub fn status(state: &HubState) -> ProactiveStatus {
    state.proactive_status()
}

// ============================================================================
// Engine 4: Speculative Background Execution (Shadow Worktree Pre-Execution)
// ============================================================================

fn speculative_trigger_name(trigger: crate::models::SpeculativeTriggerKind) -> &'static str {
    match trigger {
        crate::models::SpeculativeTriggerKind::TestFailure => "test_failure",
        crate::models::SpeculativeTriggerKind::TodoPine => "todo_pine",
        crate::models::SpeculativeTriggerKind::AssignedIssue => "assigned_issue",
        crate::models::SpeculativeTriggerKind::Thrashing => "thrashing",
    }
}

fn select_speculative_worker(
    state: &HubState,
    allowed_tiers: &[crate::models::WorkerTier],
) -> Option<WorkerView> {
    let tiers = if allowed_tiers.is_empty() {
        vec![crate::models::WorkerTier::Fast]
    } else {
        allowed_tiers.to_vec()
    };
    state
        .workers
        .iter()
        .map(|e| e.value().clone())
        .filter(|w| {
            w.enabled
                && w.status == WorkerStatus::Standby
                && tiers.contains(&w.tier)
        })
        .min_by_key(|w| match w.tier {
            crate::models::WorkerTier::Fast => 0,
            crate::models::WorkerTier::Standard => 1,
            crate::models::WorkerTier::Heavy => 2,
        })
}

fn create_shadow_worktree(root: &Path, spec_id: &str) -> Result<(PathBuf, String), String> {
    let wt_dir = root.join(".pineburst-worktrees").join(format!("spec-{spec_id}"));
    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let branch = format!("pine/spec-{spec_id}");
    let out = std::process::Command::new("git")
        .args([
            "worktree",
            "add",
            "-b",
            &branch,
            &wt_dir.to_string_lossy(),
        ])
        .current_dir(root)
        .output()
        .map_err(|e| format!("failed to spawn git worktree add: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git worktree add failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok((wt_dir, branch))
}

fn silent_cleanup_shadow_worktree(root: &Path, wt_dir: &Path, branch: Option<&str>) {
    let _ = std::process::Command::new("git")
        .args(["worktree", "remove", "--force", &wt_dir.to_string_lossy()])
        .current_dir(root)
        .output();
    let _ = std::process::Command::new("git")
        .args(["worktree", "prune"])
        .current_dir(root)
        .output();
    if let Some(br) = branch {
        let _ = std::process::Command::new("git")
            .args(["branch", "-D", br])
            .current_dir(root)
            .output();
    }
}

pub fn spawn_speculative_execution(
    state: Arc<HubState>,
    req: crate::models::TriggerSpeculativeRequest,
) {
    let fut: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
        Box::pin(async move {
            let _ = trigger_speculative_execution(state, req).await;
        });
    tokio::spawn(fut);
}

pub async fn trigger_speculative_execution(
    state: Arc<HubState>,
    req: crate::models::TriggerSpeculativeRequest,
) -> Result<Option<crate::models::SpeculativeItem>, String> {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    if !cfg.speculative.enabled {
        return Ok(None);
    }
    let trigger_key = speculative_trigger_name(req.trigger);
    if !cfg.speculative.triggers.is_empty()
        && !cfg
            .speculative
            .triggers
            .iter()
            .any(|t| t.eq_ignore_ascii_case(trigger_key))
    {
        return Ok(None);
    }

    let Some(worker) = select_speculative_worker(&state, &cfg.speculative.allowed_tiers) else {
        return Ok(None);
    };

    let estimated_cost = crate::worker_pool::estimate_tier_cost_usd(worker.tier);
    let lease = crate::gatekeeper::try_acquire_budget_lease(
        &state,
        &worker.id,
        estimated_cost,
        300,
        &format!("speculative:{trigger_key}"),
    )?;

    let spec_id = Uuid::new_v4().to_string()[..8].to_string();
    let root = state.workspace_root();
    let (wt_dir, branch_name) = match create_shadow_worktree(&root, &spec_id) {
        Ok(pair) => pair,
        Err(err) => {
            crate::gatekeeper::release_resource(&state, Some(&lease.lease_id), None, None);
            return Err(err);
        }
    };

    let wt_str = wt_dir.to_string_lossy().to_string();
    let now = Utc::now();
    let mut item = crate::models::SpeculativeItem {
        id: format!("spec-{spec_id}"),
        trigger: req.trigger,
        title: req.title.clone(),
        summary: "Executing in isolated shadow worktree…".to_string(),
        source_ref: req.source_ref.clone(),
        worktree_path: wt_str.clone(),
        branch_name: Some(branch_name.clone()),
        worker_id: worker.id.clone(),
        job_id: None,
        status: crate::models::SpeculativeStatus::Running,
        verified: false,
        battle_tested: false,
        estimated_cost_usd: estimated_cost,
        decision_summary: None,
        created_at: now,
        updated_at: now,
    };

    let verify_cmd = req
        .verify_cmd
        .clone()
        .or_else(|| worker.verify_cmd.clone())
        .or_else(|| cfg.worker_pool.default_verify_cmd.clone());

    // Execute worker inside the shadow worktree (never touches main working tree)
    let prompt = format!(
        "[Speculative Shadow Run · {}]\nWork ONLY inside the shadow worktree `{}`.\nTask: {}",
        trigger_key, wt_str, req.task
    );

    let run_ok = match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            let resolved_args = crate::worker_pool::substitute_cli_args(
                args,
                &prompt,
                req.related_path.as_deref(),
                &wt_str,
            );
            tokio::time::timeout(
                Duration::from_secs(180),
                tokio::process::Command::new(command)
                    .args(&resolved_args)
                    .current_dir(&wt_dir)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .output(),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .is_some_and(|o| o.status.success())
        }
        WorkerRunnerConfig::OpenaiCompatible { .. } => false,
    };

    state.record_speculative_spend(estimated_cost);

    let verify_passed = if run_ok {
        if let Some(ref cmd_str) = verify_cmd {
            tokio::time::timeout(
                Duration::from_secs(180),
                tokio::process::Command::new("sh")
                    .args(["-c", cmd_str])
                    .current_dir(&wt_dir)
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .output(),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .is_some_and(|o| o.status.success())
        } else {
            true
        }
    } else {
        false
    };

    let mut battle_tested = false;
    if verify_passed && cfg.adversarial_gate.enabled {
        if let Ok(adv) = crate::worker_pool::run_adversarial_gate(
            state.clone(),
            crate::models::AdversarialVerifyRequest {
                worktree_path: wt_str.clone(),
                builder_worker_id: Some(worker.id.clone()),
                breaker_worker_id: None,
                job_id: None,
                max_rounds: Some(1),
                force: Some(false),
            },
        )
        .await
        {
            battle_tested = adv.survived || adv.status == "skipped";
        }
    } else if verify_passed {
        battle_tested = true;
    }

    crate::gatekeeper::release_resource(&state, Some(&lease.lease_id), None, None);

    // Anti-noise guardrail: silently discard speculative runs that fail verify or breaker!
    if !run_ok || !verify_passed || !battle_tested {
        silent_cleanup_shadow_worktree(&root, &wt_dir, Some(&branch_name));
        return Ok(None);
    }

    let decision = crate::reviews::build_decision_summary(
        &state,
        &crate::models::DecisionCardRequest {
            worktree_path: Some(wt_str.clone()),
            job_id: None,
            worker_id: Some(worker.id.clone()),
        },
    )
    .ok();

    item.status = crate::models::SpeculativeStatus::Ready;
    item.verified = verify_passed;
    item.battle_tested = battle_tested;
    item.summary = decision
        .as_ref()
        .map(|d| d.headline.clone())
        .unwrap_or_else(|| format!("Ready speculative fix for {}", req.title));
    item.decision_summary = decision;
    item.updated_at = Utc::now();

    state.upsert_speculative_item(item.clone());
    state.post_board_message_with_meta(
        "system",
        None,
        format!("Ready Inbox · Speculative fix prepared: {}", item.title),
        req.related_path,
        Some(json!({
            "kind": "speculative_ready",
            "item": item,
        })),
    );

    Ok(Some(item))
}

pub fn discard_speculative_item(state: &HubState, id: &str) -> Result<bool, String> {
    let Some(item) = state.remove_speculative_item(id) else {
        return Ok(false);
    };
    let root = state.workspace_root();
    silent_cleanup_shadow_worktree(
        &root,
        Path::new(&item.worktree_path),
        item.branch_name.as_deref(),
    );
    Ok(true)
}

/// Detect `TODO(pine): <task>` comments in a saved file and spawn a shadow speculative run.
pub fn scan_file_for_todo_pine(state: Arc<HubState>, abs_path: &Path, norm_path: &str) {
    let cfg = state.config.read().expect("config lock poisoned").speculative.clone();
    if !cfg.enabled || !cfg.triggers.iter().any(|t| t == "todo_pine") {
        return;
    }
    let Ok(content) = std::fs::read_to_string(abs_path) else {
        return;
    };
    let Some((line_no, task_text)) = content.lines().enumerate().find_map(|(idx, line)| {
        let pos = line.find("TODO(pine):")?;
        let rest = line[pos + "TODO(pine):".len()..].trim();
        (!rest.is_empty()).then(|| (idx + 1, rest.to_string()))
    }) else {
        return;
    };

    let source_ref = format!("{norm_path}:{line_no}");
    if state
        .list_speculative_inbox()
        .iter()
        .any(|i| i.source_ref.as_deref() == Some(source_ref.as_str()))
    {
        return;
    }

    let rel = norm_path.to_string();
    tokio::spawn(async move {
        let _ = trigger_speculative_execution(
            state,
            crate::models::TriggerSpeculativeRequest {
                trigger: crate::models::SpeculativeTriggerKind::TodoPine,
                title: format!("TODO(pine) in {rel}:{line_no}"),
                task: format!("Resolve TODO(pine) at {rel}:{line_no}: {task_text}"),
                source_ref: Some(source_ref),
                related_path: Some(rel),
                verify_cmd: None,
            },
        )
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PineburstConfig, WorkerConfig};

    fn make_state(mut cfg: PineburstConfig) -> Arc<HubState> {
        cfg.proactive.enabled = true;
        let tmp = std::env::temp_dir().join(format!("pineburst-proactive-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        Arc::new(HubState::new(tmp, 0, cfg))
    }

    #[tokio::test]
    async fn focus_guard_blocks_while_editing_but_allows_thrashing() {
        let mut cfg = PineburstConfig::default();
        cfg.proactive.focus_guard_sec = 45;
        let state = make_state(cfg);

        state.upsert_agent(
            "claude".to_string(),
            Some("Claude".to_string()),
            None,
            None,
            AgentStatus::Editing,
            Some("src/lib.rs".to_string()),
            Some(10),
        );

        // Non-thrashing triggers blocked while an agent is Editing
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::PostMilestone, "src/lib.rs"));
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::HygieneAlert, "src/lib.rs"));

        // Thrashing bypasses Focus Guard!
        assert!(can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cargo test"));

        // Even after agent becomes Idle, recent edit within focus_guard_sec still blocks non-thrashing
        state.upsert_agent(
            "claude".to_string(),
            None,
            None,
            None,
            AgentStatus::Idle,
            None,
            None,
        );
        let _ = record_edit_and_check_hygiene(state.clone(), "src/lib.rs", 5).await;
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::PostMilestone, "src/lib.rs"));

        // Backdate last_edit_at beyond focus_guard_sec -> Focus Guard opens
        {
            let det_arc = detector_for(&state);
            det_arc.lock().unwrap().last_edit_at =
                Some(Utc::now() - ChronoDuration::seconds(60));
        }
        state
            .proactive_runtime
            .write()
            .unwrap()
            .last_user_activity_at = Some(Utc::now() - ChronoDuration::seconds(60));
        assert!(can_emit_trigger(&state, ProactiveTriggerId::PostMilestone, "src/lib.rs"));

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }

    #[tokio::test]
    async fn thrashing_fires_on_three_failures_and_posts_board_card() {
        let mut cfg = PineburstConfig::default();
        cfg.proactive.triggers.thrashing.failure_threshold = 3;
        cfg.proactive.triggers.thrashing.window_min = 10;
        let state = make_state(cfg);

        assert!(
            record_stream_failure_and_maybe_propose(state.clone(), "cargo test", "error[E0308]")
                .await
                .is_none()
        );
        assert!(
            record_stream_failure_and_maybe_propose(state.clone(), "cargo test", "error[E0308]")
                .await
                .is_none()
        );
        let third =
            record_stream_failure_and_maybe_propose(state.clone(), "cargo test", "error[E0308]: mismatched types")
                .await
                .expect("3rd failure must fire thrashing prompt");
        assert_eq!(third.trigger_id, ProactiveTriggerId::Thrashing);
        assert!(third.prompt_text.len() <= 350);

        let board = state.board.read().unwrap();
        let card = board
            .iter()
            .find(|m| {
                m.metadata
                    .as_ref()
                    .and_then(|v| v.get("kind"))
                    .and_then(|k| k.as_str())
                    == Some("proactive_prompt")
            })
            .expect("proactive_prompt board card expected");
        assert_eq!(card.metadata.as_ref().unwrap()["trigger_id"], json!("thrashing"));
        assert_eq!(card.metadata.as_ref().unwrap()["headline"], json!(third.headline));

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }

    #[tokio::test]
    async fn topic_cooldown_and_hourly_budget_cap() {
        let mut cfg = PineburstConfig::default();
        cfg.proactive.max_per_hour = 2;
        cfg.proactive.topic_cooldown_min = 60;
        let state = make_state(cfg);

        // Fire #1 on target A -> allowed
        for _ in 0..3 {
            let _ = record_stream_failure_and_maybe_propose(state.clone(), "target_a", "err").await;
        }
        assert_eq!(status(&state).hourly_count, 1);

        // Same topic within cooldown -> blocked
        let dup = record_stream_failure_and_maybe_propose(state.clone(), "target_a", "err").await;
        assert!(dup.is_none());
        assert_eq!(status(&state).hourly_count, 1);

        // Different topic B -> allowed (hits max_per_hour = 2)
        for _ in 0..3 {
            let _ = record_stream_failure_and_maybe_propose(state.clone(), "target_b", "err").await;
        }
        assert_eq!(status(&state).hourly_count, 2);

        // Topic C -> blocked by hourly budget cap (2 >= 2)
        for _ in 0..3 {
            let res = record_stream_failure_and_maybe_propose(state.clone(), "target_c", "err").await;
            assert!(res.is_none());
        }
        assert_eq!(status(&state).hourly_count, 2);

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }

    #[tokio::test]
    async fn snooze_mute_and_toggle_guardrails() {
        let state = make_state(PineburstConfig::default());

        assert!(can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));

        // Snooze blocks
        let st_snoozed = snooze_proactive(&state, 30);
        assert!(st_snoozed.snoozed_until.is_some());
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));

        // Clear snooze
        snooze_proactive(&state, 0);
        assert!(can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));

        // Mute specific trigger blocks only that trigger
        mute_trigger(&state, ProactiveTriggerId::Thrashing, true);
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));
        assert!(can_emit_trigger(&state, ProactiveTriggerId::WelcomeBack, "workspace"));

        // Unmute and toggle off
        mute_trigger(&state, ProactiveTriggerId::Thrashing, false);
        assert!(can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));

        toggle_proactive(&state, false);
        assert!(!status(&state).enabled);
        assert!(!can_emit_trigger(&state, ProactiveTriggerId::Thrashing, "cmd"));

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }

    #[tokio::test]
    async fn silent_escape_hatch_suppresses_prompt_emission() {
        // Unit check on parser
        assert!(evaluate_worker_response_for_silence("SILENT").is_none());
        assert!(evaluate_worker_response_for_silence("  silent \nreason").is_none());
        assert_eq!(
            evaluate_worker_response_for_silence("Check tests").as_deref(),
            Some("Check tests")
        );

        // End-to-end with a fast CLI worker outputting "SILENT"
        let mut cfg = PineburstConfig::default();
        cfg.proactive.worker_id = "quiet-fast".to_string();
        cfg.worker_pool.workers.push(WorkerConfig {
            id: "quiet-fast".to_string(),
            display_name: "Quiet Fast".to_string(),
            role: "Proactive".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: WorkerTier::Fast,
            model_family: None,
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            runner: WorkerRunnerConfig::Cli {
                command: "echo".to_string(),
                args: vec!["SILENT".to_string()],
                cwd: None,
            },
        });
        let state = make_state(cfg);

        for _ in 0..3 {
            let res =
                record_stream_failure_and_maybe_propose(state.clone(), "cargo check", "warning")
                    .await;
            assert!(res.is_none());
        }
        assert!(state.board.read().unwrap().is_empty());
        assert_eq!(status(&state).hourly_count, 0);

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }

    #[tokio::test]
    async fn post_milestone_and_welcome_back_detectors() {
        let mut cfg = PineburstConfig::default();
        cfg.proactive.focus_guard_sec = 30;
        cfg.proactive.triggers.post_milestone.min_diff_lines = 40;
        cfg.proactive.triggers.post_milestone.idle_after_sec = 60;
        cfg.proactive.triggers.welcome_back.away_threshold_hours = 4;
        let state = make_state(cfg);

        // Record edit of 50 lines
        let _ = record_edit_and_check_hygiene(state.clone(), "src/hub.rs", 50).await;
        // Too soon -> post_milestone doesn't fire yet
        assert!(check_post_milestone_on_idle(state.clone()).await.is_none());

        // Simulate 120s idle
        {
            let det_arc = detector_for(&state);
            det_arc.lock().unwrap().last_edit_at =
                Some(Utc::now() - ChronoDuration::seconds(120));
        }
        state
            .proactive_runtime
            .write()
            .unwrap()
            .last_user_activity_at = Some(Utc::now() - ChronoDuration::seconds(120));

        let pm = check_post_milestone_on_idle(state.clone())
            .await
            .expect("post_milestone should fire once idle >= idle_after_sec");
        assert_eq!(pm.trigger_id, ProactiveTriggerId::PostMilestone);

        // Welcome back: requires away >= 4h AND unfinished items
        state
            .proactive_runtime
            .write()
            .unwrap()
            .last_user_activity_at = Some(Utc::now() - ChronoDuration::hours(5));
        state.set_file_diffs(
            "src/hub.rs".to_string(),
            vec![crate::models::LineDiff {
                line: 1,
                kind: crate::models::LineDiffKind::Modified,
                old_text: None,
            }],
        );
        let wb = check_welcome_back(state.clone())
            .await
            .expect("welcome_back should fire with unfinished diffs after 5h");
        assert_eq!(wb.trigger_id, ProactiveTriggerId::WelcomeBack);

        let _ = std::fs::remove_dir_all(state.workspace_root());
    }
}

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Utc};
use futures::StreamExt;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::config;
use crate::models::{
    AdversarialFinding, AdversarialGateResult, AdversarialVerifyRequest, AvailableWorkerInfo,
    BoardMessage, BurstComponent, DecisionCardRequest, DecisionSeverity, DiffStat,
    DispatchWorkerRequest, DispatchWorkerResponse, EphemeralPolicy, HubEvent, ModelPreset,
    ModelScope, ModelSource, ModelView, RaceCandidateScore, RaceDispatchRequest,
    RaceSelectWinnerRequest, RaceSession, RaceSessionStatus, RerunVerifyRequest, RunLeverRequest,
    RunLeverResponse, StreamChunk, StreamRun, StreamSource, StreamStatus, WorkerConfig, WorkerJob,
    WorkerJobStatus, WorkerOrigin, WorkerPoolSnapshot, WorkerRunnerConfig, WorkerStatus,
    WorkerTestResult, WorkerTier, WorkerView, WorktreeDiscardRequest, WorktreeLandMode,
    WorktreeLandRequest,
};
use crate::state::HubState;

/// Shell used to execute verify commands and stream runs on this platform.
pub(crate) fn shell_command() -> (&'static str, &'static [&'static str]) {
    if cfg!(windows) {
        ("cmd", &["/C"])
    } else {
        ("sh", &["-c"])
    }
}

const WORKER_CANCELLED: &str = "Worker command cancelled by user.";
const MAX_BOARD_SUMMARY_CHARS: usize = 280;
const MAX_BOARD_SUMMARY_LINES: usize = 3;

const QUOTA_PATTERNS: &[&str] = &[
    "insufficient_quota",
    "rate_limit_exceeded",
    "quota exceeded",
    "exceeded your current quota",
    "credit balance is too low",
    "rate limit",
];

fn spawn_bg<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(fut);
    } else {
        tauri::async_runtime::spawn(fut);
    }
}

pub fn infer_model_family(
    explicit_family: Option<&str>,
    worker_id: &str,
    runner: &WorkerRunnerConfig,
) -> String {
    if let Some(fam) = explicit_family.map(str::trim).filter(|s| !s.is_empty()) {
        return fam.to_ascii_lowercase();
    }
    let probe = match runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            format!("{worker_id} {command} {}", args.join(" ")).to_ascii_lowercase()
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url, model, ..
        } => format!("{worker_id} {base_url} {model}").to_ascii_lowercase(),
    };
    if probe.contains("claude")
        || probe.contains("anthropic")
        || probe.contains("sonnet")
        || probe.contains("opus")
        || probe.contains("haiku")
    {
        "anthropic".to_string()
    } else if probe.contains("codex")
        || probe.contains("openai")
        || probe.contains("gpt-")
        || probe.contains("o1")
        || probe.contains("o3")
        || probe.contains("o4")
    {
        "openai".to_string()
    } else if probe.contains("gemini") || probe.contains("google") {
        "google".to_string()
    } else if probe.contains("deepseek") {
        "deepseek".to_string()
    } else if probe.contains("qwen")
        || probe.contains("ollama")
        || probe.contains("llama")
        || probe.contains("local")
        || probe.contains("11434")
    {
        "local".to_string()
    } else {
        format!("custom:{}", worker_id.to_ascii_lowercase())
    }
}

pub fn estimate_tier_cost_usd(tier: WorkerTier) -> f64 {
    match tier {
        WorkerTier::Heavy => 0.18,
        WorkerTier::Standard => 0.05,
        WorkerTier::Fast => 0.008,
    }
}

/// Merge the global model registry with the workspace-local overrides.
/// A workspace model with the same id replaces the global one.
pub fn merged_models(pool: &crate::models::WorkerPoolConfig) -> Vec<ModelView> {
    merge_model_views(config::load_global_models(), &pool.models)
}

pub(crate) fn merge_model_views(
    global: Vec<ModelPreset>,
    workspace: &[ModelPreset],
) -> Vec<ModelView> {
    let mut merged: std::collections::BTreeMap<String, ModelView> =
        std::collections::BTreeMap::new();

    for preset in global {
        if merged.contains_key(&preset.id) {
            tracing::warn!(model_id = %preset.id, "duplicate global model id; keeping the first entry");
            continue;
        }
        merged.insert(
            preset.id.clone(),
            ModelView {
                preset,
                source: ModelSource::Global,
            },
        );
    }

    for preset in workspace {
        if merged
            .get(&preset.id)
            .is_some_and(|existing| existing.source == ModelSource::Workspace)
        {
            tracing::warn!(model_id = %preset.id, "duplicate workspace model id; keeping the first entry");
            continue;
        }
        merged.insert(
            preset.id.clone(),
            ModelView {
                preset: preset.clone(),
                source: ModelSource::Workspace,
            },
        );
    }

    merged.into_values().collect()
}

pub(crate) struct ResolvedWorker {
    pub runner: WorkerRunnerConfig,
    pub model_id: Option<String>,
    pub tier: WorkerTier,
    pub model_family: Option<String>,
    pub verify_cmd: Option<String>,
    pub max_verify_retries: u32,
    pub model_enabled: bool,
}

pub(crate) fn resolve_worker_config(
    cfg: &WorkerConfig,
    models: &[ModelView],
) -> Result<ResolvedWorker, String> {
    let model_id = cfg
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());

    match (model_id, cfg.runner.as_ref()) {
        (Some(id), Some(_)) => Err(format!(
            "worker '{}' sets both model_id '{}' and an inline runner",
            cfg.id, id
        )),
        (Some(id), None) => {
            let model = models
                .iter()
                .find(|m| m.preset.id == id)
                .ok_or_else(|| {
                    format!("worker '{}' references unknown model '{}'", cfg.id, id)
                })?;
            Ok(ResolvedWorker {
                runner: model.preset.runner.clone(),
                model_id: Some(id.to_string()),
                tier: cfg.tier.unwrap_or(model.preset.default_tier),
                model_family: cfg
                    .model_family
                    .clone()
                    .or_else(|| model.preset.model_family.clone()),
                verify_cmd: cfg
                    .verify_cmd
                    .clone()
                    .or_else(|| model.preset.verify_cmd.clone()),
                max_verify_retries: if cfg.max_verify_retries > 0 {
                    cfg.max_verify_retries
                } else {
                    model.preset.max_verify_retries
                },
                model_enabled: model.preset.enabled,
            })
        }
        (None, Some(runner)) => Ok(ResolvedWorker {
            runner: runner.clone(),
            model_id: None,
            tier: cfg.tier.unwrap_or_default(),
            model_family: cfg.model_family.clone(),
            verify_cmd: cfg.verify_cmd.clone(),
            max_verify_retries: cfg.max_verify_retries,
            model_enabled: true,
        }),
        (None, None) => Err(format!(
            "worker '{}' needs either model_id or an inline runner",
            cfg.id
        )),
    }
}

pub fn build_worker_view(
    cfg: &WorkerConfig,
    models: &[ModelView],
    pool_enabled: bool,
    existing: Option<&WorkerView>,
) -> Result<WorkerView, String> {
    let resolved = resolve_worker_config(cfg, models)?;

    let avatar = cfg
        .fruit_icon
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| HubState::avatar_for_agent(&cfg.id));

    let status = if !pool_enabled || !cfg.enabled || !resolved.model_enabled {
        match existing.map(|e| e.status) {
            Some(WorkerStatus::Running) => WorkerStatus::Running,
            Some(WorkerStatus::Verifying) => WorkerStatus::Verifying,
            _ => WorkerStatus::Disabled,
        }
    } else {
        match existing.map(|e| e.status) {
            Some(WorkerStatus::Running) => WorkerStatus::Running,
            Some(WorkerStatus::Verifying) => WorkerStatus::Verifying,
            Some(WorkerStatus::Exhausted) => WorkerStatus::Exhausted,
            _ => WorkerStatus::Standby,
        }
    };

    let inferred_family =
        infer_model_family(resolved.model_family.as_deref(), &cfg.id, &resolved.runner);

    Ok(WorkerView {
        id: cfg.id.clone(),
        display_name: cfg.display_name.clone(),
        role: cfg.role.clone(),
        fruit_icon: cfg.fruit_icon.clone(),
        enabled: cfg.enabled,
        auto_worktree: cfg.auto_worktree,
        fallback_worker_id: cfg.fallback_worker_id.clone(),
        tier: resolved.tier,
        model_family: Some(inferred_family),
        verify_cmd: resolved.verify_cmd,
        max_verify_retries: resolved.max_verify_retries,
        max_diff_lines: cfg.max_diff_lines,
        runner: resolved.runner,
        status,
        color: HubState::color_for_agent(&cfg.id),
        avatar,
        active_job_id: existing.and_then(|e| e.active_job_id.clone()),
        last_error: existing.and_then(|e| e.last_error.clone()),
        last_run_at: existing.and_then(|e| e.last_run_at),
        last_stream_id: existing.and_then(|e| e.last_stream_id.clone()),
        total_runs: existing.map_or(0, |e| e.total_runs),
        origin: WorkerOrigin::Configured,
        model_id: resolved.model_id,
        expires_at: None,
        keep_worktree: false,
    })
}

pub fn sync_workers_from_config(state: &HubState) {
    let pool_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .worker_pool
        .clone();
    let models = merged_models(&pool_cfg);
    *state.models.write().expect("models lock poisoned") = models.clone();

    *state
        .worker_pool_enabled
        .write()
        .expect("worker_pool_enabled lock poisoned") = pool_cfg.enabled;

    let configured_ids: HashSet<String> = pool_cfg.workers.iter().map(|w| w.id.clone()).collect();
    state
        .workers
        .retain(|id, worker| worker.origin == WorkerOrigin::Configured && configured_ids.contains(id));

    for cfg in &pool_cfg.workers {
        let existing = state.workers.get(&cfg.id).map(|e| e.value().clone());
        match build_worker_view(cfg, &models, pool_cfg.enabled, existing.as_ref()) {
            Ok(view) => {
                state.workers.insert(cfg.id.clone(), view);
            }
            Err(err) => {
                tracing::warn!(worker_id = %cfg.id, error = %err, "skipping invalid worker configuration");
            }
        }
    }

    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
}

pub fn list_workers(state: &HubState, include_disabled: bool) -> (bool, Vec<WorkerView>) {
    let snap = state.worker_pool_snapshot();
    if include_disabled {
        (snap.enabled, snap.workers)
    } else {
        let active = snap
            .workers
            .into_iter()
            .filter(|w| w.enabled && w.status != WorkerStatus::Disabled)
            .collect();
        (snap.enabled, active)
    }
}

fn derive_task_worker_id(role: &str, display_name: &str, existing_ids: &[String]) -> String {
    const STOP_WORDS: &[&str] = &[
        "and", "the", "for", "with", "to", "of", "in", "on", "a", "an", "or",
    ];
    let source = if role.trim().is_empty() {
        display_name
    } else {
        role
    };
    let words: Vec<String> = source
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| !w.is_empty() && !STOP_WORDS.contains(&w.as_str()))
        .take(3)
        .collect();
    let base = if words.is_empty() {
        let fallback: Vec<String> = display_name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .map(|w| w.to_ascii_lowercase())
            .filter(|w| !w.is_empty())
            .take(3)
            .collect();
        if fallback.is_empty() {
            "worker".to_string()
        } else {
            fallback.join("-")
        }
    } else {
        words.join("-")
    };
    if !existing_ids.iter().any(|id| id == &base) {
        return base;
    }
    for idx in 2..=999 {
        let candidate = format!("{base}-{idx}");
        if !existing_ids.iter().any(|id| id == &candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", Uuid::new_v4().simple())
}

pub fn register_worker(state: &HubState, mut cfg: WorkerConfig) -> Result<WorkerView, String> {
    let mut full_cfg = state.config.read().expect("config lock poisoned").clone();
    let trimmed_id = cfg.id.trim().to_string();
    let resolved_id = if trimmed_id.is_empty() {
        let existing_ids: Vec<String> = full_cfg
            .worker_pool
            .workers
            .iter()
            .map(|w| w.id.clone())
            .collect();
        derive_task_worker_id(&cfg.role, &cfg.display_name, &existing_ids)
    } else {
        trimmed_id
    };
    cfg.id = resolved_id.clone();
    if cfg.display_name.trim().is_empty() {
        cfg.display_name = resolved_id.clone();
    }
    if cfg.role.trim().is_empty() {
        cfg.role = "Worker".to_string();
    }
    if let Some(ref mut fb) = cfg.fallback_worker_id {
        let trimmed = fb.trim().to_string();
        if trimmed.is_empty() {
            cfg.fallback_worker_id = None;
        } else {
            *fb = trimmed;
        }
    }
    if let Some(ref mut vc) = cfg.verify_cmd {
        let trimmed = vc.trim().to_string();
        if trimmed.is_empty() {
            cfg.verify_cmd = None;
        } else {
            *vc = trimmed;
        }
    }
    if cfg
        .fallback_worker_id
        .as_deref()
        .is_some_and(|id| id.starts_with("ephemeral:"))
    {
        return Err("fallback_worker_id cannot reference an ephemeral worker".to_string());
    }
    let models = merged_models(&full_cfg.worker_pool);
    resolve_worker_config(&cfg, &models)?;

    if let Some(existing) = full_cfg
        .worker_pool
        .workers
        .iter_mut()
        .find(|w| w.id == cfg.id)
    {
        *existing = cfg;
    } else {
        full_cfg.worker_pool.workers.push(cfg);
    }

    config::save_config(&state.workspace_root(), &full_cfg)?;
    state.set_config(full_cfg);
    sync_workers_from_config(state);

    state
        .workers
        .get(&resolved_id)
        .map(|e| e.value().clone())
        .ok_or_else(|| format!("worker not found after registration: {resolved_id}"))
}

pub fn remove_worker(state: &HubState, id: &str) -> Result<bool, String> {
    let mut full_cfg = state.config.read().expect("config lock poisoned").clone();
    let before = full_cfg.worker_pool.workers.len();
    full_cfg.worker_pool.workers.retain(|w| w.id != id);
    let removed = full_cfg.worker_pool.workers.len() != before;
    if removed {
        config::save_config(&state.workspace_root(), &full_cfg)?;
        state.set_config(full_cfg);
        sync_workers_from_config(state);
    }
    Ok(removed)
}

pub fn list_models(state: &HubState) -> Vec<ModelView> {
    state
        .models
        .read()
        .expect("models lock poisoned")
        .clone()
}

fn validate_model_preset(model: &ModelPreset) -> Result<(), String> {
    let id = model.id.trim();
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return Err("model id cannot be empty".to_string());
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit())
        || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(format!(
            "invalid model id '{id}': use lowercase letters, digits, '-' or '_'"
        ));
    }
    if model.display_name.trim().is_empty() {
        return Err("model display_name cannot be empty".to_string());
    }
    match &model.runner {
        WorkerRunnerConfig::Cli { command, .. } if command.trim().is_empty() => {
            Err("CLI model runner needs a command".to_string())
        }
        WorkerRunnerConfig::OpenaiCompatible { base_url, model, .. }
            if base_url.trim().is_empty() || model.trim().is_empty() =>
        {
            Err("OpenAI-compatible runner needs base_url and model".to_string())
        }
        _ => Ok(()),
    }
}

fn upsert_model(models: &mut Vec<ModelPreset>, model: ModelPreset) {
    if let Some(existing) = models.iter_mut().find(|m| m.id == model.id) {
        *existing = model;
    } else {
        models.push(model);
    }
}

pub fn save_model(
    state: &HubState,
    scope: ModelScope,
    model: &ModelPreset,
) -> Result<ModelView, String> {
    let mut model = model.clone();
    model.id = model.id.trim().to_ascii_lowercase();
    model.display_name = model.display_name.trim().to_string();
    if let Some(family) = &model.model_family {
        model.model_family = Some(family.trim().to_ascii_lowercase()).filter(|f| !f.is_empty());
    }
    validate_model_preset(&model)?;

    match scope {
        ModelScope::Global => {
            let mut models = config::load_global_models();
            upsert_model(&mut models, model.clone());
            config::save_global_models(&models)?;
        }
        ModelScope::Workspace => {
            let mut cfg = state.config.read().expect("config lock poisoned").clone();
            upsert_model(&mut cfg.worker_pool.models, model.clone());
            config::save_config(&state.workspace_root(), &cfg)?;
            state.set_config(cfg);
        }
    }
    sync_workers_from_config(state);

    Ok(ModelView {
        preset: model,
        source: match scope {
            ModelScope::Global => ModelSource::Global,
            ModelScope::Workspace => ModelSource::Workspace,
        },
    })
}

fn model_references_in_config(cfg: &crate::models::PineburstConfig, model_id: &str) -> Vec<String> {
    cfg.worker_pool
        .workers
        .iter()
        .filter(|worker| worker.model_id.as_deref() == Some(model_id))
        .map(|worker| format!("{} ({})", worker.id, worker.display_name))
        .collect()
}

pub fn remove_model(state: &HubState, scope: ModelScope, id: &str) -> Result<bool, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("model id cannot be empty".to_string());
    }

    let mut references: Vec<String> = {
        let cfg = state.config.read().expect("config lock poisoned").clone();
        model_references_in_config(&cfg, id)
    };
    if scope == ModelScope::Global {
        for project in config::load_project_registry().projects {
            let root = std::path::PathBuf::from(&project.root_path);
            if root.join(config::CONFIG_FILE_NAME).is_file() {
                let cfg = config::load_config(&root);
                for reference in model_references_in_config(&cfg, id) {
                    references.push(format!("{}:{}", project.name, reference));
                }
            }
        }
    }
    references.sort();
    references.dedup();
    if !references.is_empty() {
        return Err(format!(
            "model '{id}' is still referenced by: {}",
            references.join(", ")
        ));
    }

    let removed = match scope {
        ModelScope::Global => {
            let mut models = config::load_global_models();
            let before = models.len();
            models.retain(|model| model.id != id);
            let removed = models.len() != before;
            if removed {
                config::save_global_models(&models)?;
            }
            removed
        }
        ModelScope::Workspace => {
            let mut cfg = state.config.read().expect("config lock poisoned").clone();
            let before = cfg.worker_pool.models.len();
            cfg.worker_pool.models.retain(|model| model.id != id);
            let removed = cfg.worker_pool.models.len() != before;
            if removed {
                config::save_config(&state.workspace_root(), &cfg)?;
                state.set_config(cfg);
            }
            removed
        }
    };

    if removed {
        sync_workers_from_config(state);
    }
    Ok(removed)
}

pub fn toggle_worker(
    state: &HubState,
    id: Option<&str>,
    enabled: bool,
) -> Result<WorkerPoolSnapshot, String> {
    let mut full_cfg = state.config.read().expect("config lock poisoned").clone();
    match id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(worker_id) => {
            let target = full_cfg
                .worker_pool
                .workers
                .iter_mut()
                .find(|w| w.id == worker_id)
                .ok_or_else(|| format!("worker not found: {worker_id}"))?;
            target.enabled = enabled;
        }
        None => {
            full_cfg.worker_pool.enabled = enabled;
        }
    }

    config::save_config(&state.workspace_root(), &full_cfg)?;
    state.set_config(full_cfg);
    sync_workers_from_config(state);
    Ok(state.worker_pool_snapshot())
}

pub fn reset_worker(state: &HubState, id: &str) -> Result<WorkerView, String> {
    let pool_enabled = *state
        .worker_pool_enabled
        .read()
        .expect("worker_pool_enabled lock poisoned");

    let updated = {
        let mut entry = state
            .workers
            .get_mut(id)
            .ok_or_else(|| format!("worker not found: {id}"))?;
        entry.last_error = None;
        if entry.status != WorkerStatus::Running {
            entry.status = if pool_enabled && entry.enabled {
                WorkerStatus::Standby
            } else {
                WorkerStatus::Disabled
            };
        }
        entry.clone()
    };

    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
    Ok(updated)
}

pub async fn test_worker(state: &HubState, id: &str) -> Result<WorkerTestResult, String> {
    let worker = state
        .workers
        .get(id)
        .map(|e| e.value().clone())
        .ok_or_else(|| format!("worker not found: {id}"))?;

    match &worker.runner {
        WorkerRunnerConfig::Cli { command, cwd, .. } => {
            let cmd_trimmed = command.trim();
            if cmd_trimmed.is_empty() {
                return Ok(WorkerTestResult {
                    worker_id: worker.id,
                    ok: false,
                    message: "CLI command is empty".to_string(),
                    latency_ms: Some(0),
                    http_status: None,
                });
            }

            let effective_cwd = cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|c| state.resolve_path(c))
                .unwrap_or_else(|| state.workspace_root());

            let started = Instant::now();
            let resolved_bin = resolve_cli_executable(cmd_trimmed, &effective_cwd).await;
            let version_check = tokio::time::timeout(
                Duration::from_secs(2),
                Command::new(cmd_trimmed)
                    .arg("--version")
                    .current_dir(&effective_cwd)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output(),
            )
            .await;

            let latency_ms = Some(started.elapsed().as_millis() as u64);

            match version_check {
                Ok(Ok(output)) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    let first_line = stdout.lines().next().unwrap_or("ok");
                    let msg = if first_line.is_empty() {
                        resolved_bin.unwrap_or_else(|| format!("Executable '{cmd_trimmed}' ready"))
                    } else {
                        first_line.to_string()
                    };
                    Ok(WorkerTestResult {
                        worker_id: worker.id,
                        ok: true,
                        message: msg,
                        latency_ms,
                        http_status: None,
                    })
                }
                Ok(Ok(_)) => {
                    if let Some(path_msg) = resolved_bin {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: true,
                            message: format!("Executable found: {path_msg}"),
                            latency_ms,
                            http_status: None,
                        })
                    } else {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!(
                                "Command '{cmd_trimmed}' exited with non-zero status on --version"
                            ),
                            latency_ms,
                            http_status: None,
                        })
                    }
                }
                Ok(Err(err)) => {
                    if let Some(path_msg) = resolved_bin {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: true,
                            message: format!("Executable found: {path_msg}"),
                            latency_ms,
                            http_status: None,
                        })
                    } else {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!("Executable '{cmd_trimmed}' not available: {err}"),
                            latency_ms,
                            http_status: None,
                        })
                    }
                }
                Err(_) => {
                    if let Some(path_msg) = resolved_bin {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: true,
                            message: format!("Executable found ({path_msg}); --version timed out"),
                            latency_ms,
                            http_status: None,
                        })
                    } else {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!(
                                "Command '{cmd_trimmed}' --version timed out after 2s"
                            ),
                            latency_ms,
                            http_status: None,
                        })
                    }
                }
            }
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            ..
        } => {
            let api_key = match api_key_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(env_name) => match std::env::var(env_name) {
                    Ok(val) if !val.trim().is_empty() => Some(val),
                    _ => {
                        return Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!("Environment variable '{env_name}' is not set"),
                            latency_ms: Some(0),
                            http_status: None,
                        });
                    }
                },
                None => None,
            };

            let url = format!("{}/models", base_url.trim_end_matches('/'));
            let client = reqwest::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(4))
                .build()
                .map_err(|e| format!("failed to build HTTP client: {e}"))?;

            let mut req = client.get(&url);
            if let Some(key) = api_key {
                req = req.bearer_auth(key);
            }

            let started = Instant::now();
            match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let latency_ms = Some(started.elapsed().as_millis() as u64);
                    if resp.status().is_success() {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: true,
                            message: format!("Connected to {url} (model: {model})"),
                            latency_ms,
                            http_status: Some(status),
                        })
                    } else if status == 401 || status == 403 {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!("Authentication rejected by {url} (HTTP {status})"),
                            latency_ms,
                            http_status: Some(status),
                        })
                    } else {
                        Ok(WorkerTestResult {
                            worker_id: worker.id,
                            ok: false,
                            message: format!("Endpoint {url} returned HTTP {status}"),
                            latency_ms,
                            http_status: Some(status),
                        })
                    }
                }
                Err(err) => Ok(WorkerTestResult {
                    worker_id: worker.id,
                    ok: false,
                    message: format!("Failed to reach {url}: {err}"),
                    latency_ms: Some(started.elapsed().as_millis() as u64),
                    http_status: None,
                }),
            }
        }
    }
}

async fn resolve_cli_executable(cmd: &str, cwd: &Path) -> Option<String> {
    let p = Path::new(cmd);
    if cmd.contains('/') || cmd.contains('\\') {
        let candidate = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
        return None;
    }

    let which_cmd = if cfg!(windows) { "where" } else { "which" };
    if let Ok(Ok(out)) = tokio::time::timeout(
        Duration::from_secs(2),
        Command::new(which_cmd).arg(cmd).output(),
    )
    .await
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Some(first) = text.lines().next() {
                if !first.is_empty() {
                    return Some(first.to_string());
                }
            }
        }
    }
    None
}

pub fn substitute_cli_args(
    args: &[String],
    prompt: &str,
    file: Option<&str>,
    cwd: &str,
) -> Vec<String> {
    substitute_cli_args_with_brief(args, prompt, file, cwd, None)
}

pub fn substitute_cli_args_with_brief(
    args: &[String],
    prompt: &str,
    file: Option<&str>,
    cwd: &str,
    brief: Option<&str>,
) -> Vec<String> {
    let file_val = file.unwrap_or("");
    let brief_val = brief.unwrap_or("");
    args.iter()
        .map(|arg| {
            arg.replace("{{prompt}}", prompt)
                .replace("{{file}}", file_val)
                .replace("{{cwd}}", cwd)
                .replace("{{brief}}", brief_val)
        })
        .collect()
}

fn cli_args_use_brief_placeholder(worker: &WorkerView) -> bool {
    match &worker.runner {
        WorkerRunnerConfig::Cli { args, .. } => args.iter().any(|a| a.contains("{{brief}}")),
        WorkerRunnerConfig::OpenaiCompatible { .. } => false,
    }
}

fn has_substantive_brief_context(pkg: &crate::models::BriefingPackage) -> bool {
    !pkg.pointers.is_empty()
        || !pkg.doc_sections.is_empty()
        || !pkg.research.is_empty()
        || !pkg.legacy_warnings.is_empty()
        || !pkg.canonical_refs.is_empty()
        || !pkg.semantic_context.is_empty()
}

fn format_compressed_brief(pkg: &crate::models::BriefingPackage) -> String {
    let mut parts = Vec::new();
    // Semantic Map goes first: high-level L2/L1 summaries save exploration tokens.
    if let Some(map) = crate::branch::semantic::format_brief_entries(&pkg.semantic_context) {
        parts.push(map);
    }
    if !pkg.pointers.is_empty() {
        let ptrs: Vec<String> = pkg
            .pointers
            .iter()
            .take(8)
            .map(|p| {
                let sym = p
                    .symbol_name
                    .as_deref()
                    .map(|s| format!(" ({s})"))
                    .unwrap_or_default();
                format!(
                    "- {}:{}-{}{}: {}",
                    p.path, p.start_line, p.end_line, sym, p.reason
                )
            })
            .collect();
        parts.push(format!("Pointers:\n{}", ptrs.join("\n")));
    }
    if !pkg.research.is_empty() {
        let res: Vec<String> = pkg
            .research
            .iter()
            .take(4)
            .map(|r| {
                let stale = if r.is_stale { " [STALE]" } else { "" };
                let dec = r.decision.as_deref().unwrap_or("");
                format!("- {}{stale}: {dec}", r.topic)
            })
            .collect();
        parts.push(format!("Research:\n{}", res.join("\n")));
    }
    if !pkg.legacy_warnings.is_empty() {
        parts.push(format!(
            "Legacy Warnings:\n- {}",
            pkg.legacy_warnings.join("\n- ")
        ));
    }
    if !pkg.canonical_refs.is_empty() {
        let refs: Vec<String> = pkg
            .canonical_refs
            .iter()
            .map(|c| format!("- {}: {}", c.topic, c.path))
            .collect();
        parts.push(format!("Canonical Refs:\n{}", refs.join("\n")));
    }
    if !pkg.excluded_candidates.is_empty() {
        parts.push(format!(
            "Excluded Candidates: {}",
            pkg.excluded_candidates
                .iter()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(ref hint) = pkg.orchestration_hint {
        if !hint.trim().is_empty() {
            parts.push(format!("Orchestration Hint:\n{}", hint.trim()));
        }
    }
    parts.join("\n\n")
}

pub fn is_quota_error_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    QUOTA_PATTERNS.iter().any(|pat| lower.contains(pat))
}

pub fn is_quota_error(http_status: Option<u16>, text: &str) -> bool {
    http_status == Some(429) || is_quota_error_text(text)
}

pub fn list_available_workers(state: &HubState) -> Vec<AvailableWorkerInfo> {
    let snap = state.worker_pool_snapshot();
    if !snap.enabled {
        return Vec::new();
    }
    snap.workers
        .into_iter()
        .filter(|w| {
            w.enabled && w.status != WorkerStatus::Disabled && w.status != WorkerStatus::Exhausted
        })
        .map(|w| AvailableWorkerInfo {
            id: w.id,
            display_name: w.display_name,
            role: w.role,
            fruit_icon: w.fruit_icon,
            status: w.status,
        })
        .collect()
}

pub fn find_fallback_worker(
    state: &HubState,
    start_worker_id: &str,
    visited: &mut HashSet<String>,
) -> Option<WorkerView> {
    visited.insert(start_worker_id.to_string());
    let mut current_id = start_worker_id.to_string();
    loop {
        let next_id = state
            .workers
            .get(&current_id)
            .and_then(|w| w.fallback_worker_id.clone())?;
        let trimmed = next_id.trim().to_string();
        if trimmed.is_empty() || !visited.insert(trimmed.clone()) {
            return None;
        }
        let candidate = state.workers.get(&trimmed).map(|e| e.value().clone())?;
        if candidate.enabled
            && candidate.status != WorkerStatus::Disabled
            && candidate.status != WorkerStatus::Exhausted
        {
            return Some(candidate);
        }
        current_id = trimmed;
    }
}

pub(crate) fn sanitize_worktree_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "worker".to_string()
    } else {
        cleaned
    }
}

fn prepare_worker_worktree(
    state: &HubState,
    worker: &WorkerView,
    isolation_key: Option<&str>,
) -> (PathBuf, Option<String>, Option<String>) {
    let fallback_cwd = match &worker.runner {
        WorkerRunnerConfig::Cli {
            cwd: Some(custom), ..
        } if !custom.trim().is_empty() => state.resolve_path(custom.trim()),
        _ => state.workspace_root(),
    };

    if !worker.auto_worktree {
        return (fallback_cwd, None, None);
    }

    let ws = state.workspace_root();
    let is_git_with_head = std::process::Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(&ws)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    if !is_git_with_head {
        return (fallback_cwd, None, None);
    }

    let safe_id = sanitize_worktree_segment(&format!(
        "{}{}",
        worker.id,
        isolation_key.map(|k| format!("-{k}")).unwrap_or_default()
    ));
    let wt_base = ws.join(".pineburst-worktrees");
    let wt_dir = wt_base.join(&safe_id);
    let branch_name = format!("pineburst/{safe_id}");

    if wt_dir.exists() && wt_dir.join(".git").exists() {
        let canon = wt_dir.canonicalize().unwrap_or(wt_dir);
        crate::watcher::ensure_watching_worktree(state, &canon);
        let detected = crate::worktree::detect_worktree(&canon);
        return (
            canon.clone(),
            Some(canon.to_string_lossy().to_string()),
            detected.branch_name.or(Some(branch_name)),
        );
    }

    if let Err(err) = std::fs::create_dir_all(&wt_base) {
        tracing::warn!(error = %err, "Failed to create .pineburst-worktrees directory");
        return (fallback_cwd, None, None);
    }

    let wt_str = wt_dir.to_string_lossy().to_string();
    let add_b = std::process::Command::new("git")
        .args(["worktree", "add", "-B", &branch_name, &wt_str])
        .current_dir(&ws)
        .output();

    let created = match add_b {
        Ok(out) if out.status.success() => true,
        _ => std::process::Command::new("git")
            .args(["worktree", "add", &wt_str, &branch_name])
            .current_dir(&ws)
            .output()
            .is_ok_and(|out| out.status.success()),
    };

    if created && wt_dir.exists() {
        let canon = wt_dir.canonicalize().unwrap_or(wt_dir);
        crate::watcher::ensure_watching_worktree(state, &canon);
        let detected = crate::worktree::detect_worktree(&canon);
        (
            canon.clone(),
            Some(canon.to_string_lossy().to_string()),
            detected.branch_name.or(Some(branch_name)),
        )
    } else {
        tracing::warn!(worker_id = %worker.id, "Failed to provision git worktree; falling back to workspace root");
        (fallback_cwd, None, None)
    }
}

fn collect_changed_files(cwd: &Path) -> Vec<String> {
    let Ok(output) = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(cwd)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut files = Vec::new();
    for line in text.lines() {
        if line.len() < 4 {
            continue;
        }
        let path_part = line[3..].trim();
        let clean = path_part
            .rsplit(" -> ")
            .next()
            .unwrap_or(path_part)
            .trim_matches('"')
            .to_string();
        if !clean.is_empty() && !files.contains(&clean) {
            files.push(clean);
        }
    }
    files
}

struct RunnerOutcome {
    success: bool,
    exit_code: Option<i32>,
    output: String,
    error: Option<String>,
    quota_hit: bool,
    quota_reason: Option<String>,
}

// Each worker command owns a process group, so cancelling it also stops its children.
struct WorkerProcessGroup(Option<u32>);

impl Drop for WorkerProcessGroup {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &format!("-{pid}")])
                .output();
        }
    }
}

async fn wait_for_cancellation(state: &HubState, run_id: &str) {
    use tokio::sync::broadcast::error::RecvError;
    let mut events = state.subscribe();
    loop {
        if state
            .streams
            .get(run_id)
            .is_some_and(|run| run.status == StreamStatus::Cancelled)
        {
            return;
        }
        loop {
            match events.recv().await {
                Ok(HubEvent::StreamFinished {
                    run_id: finished_id,
                    status: StreamStatus::Cancelled,
                    ..
                }) if finished_id == run_id => return,
                Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => std::future::pending::<()>().await,
                _ => {}
            }
        }
    }
}

async fn execute_cli_runner(
    state: &HubState,
    run_id: &str,
    command: &str,
    args: &[String],
    effective_cwd: &Path,
    task: &str,
    related_path: Option<&str>,
    brief: Option<&str>,
) -> RunnerOutcome {
    let cwd_str = effective_cwd.to_string_lossy().to_string();
    let final_args = substitute_cli_args_with_brief(args, task, related_path, &cwd_str, brief);

    let mut cmd = Command::new(command);
    cmd.args(&final_args)
        .current_dir(effective_cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(b) = brief.filter(|s| !s.trim().is_empty()) {
        cmd.env("PINEBURST_BRIEF", b);
    }

    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let msg = format!("failed to spawn '{command}': {err}");
            state.append_stream_chunk(StreamChunk {
                run_id: run_id.to_string(),
                stream: StreamSource::System,
                line: msg.clone(),
                timestamp: Utc::now(),
            });
            let quota_hit = is_quota_error_text(&msg);
            return RunnerOutcome {
                success: false,
                exit_code: None,
                output: String::new(),
                error: Some(msg.clone()),
                quota_hit,
                quota_reason: if quota_hit { Some(msg) } else { None },
            };
        }
    };

    let mut group = WorkerProcessGroup(child.id());
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let mut stdout_lines = Vec::new();
    let mut stderr_lines = Vec::new();

    let mut out_reader = stdout.map(|s| BufReader::new(s).lines());
    let mut err_reader = stderr.map(|s| BufReader::new(s).lines());

    loop {
        match (out_reader.as_mut(), err_reader.as_mut()) {
            (Some(or), Some(er)) => {
                tokio::select! {
                    res = or.next_line() => match res {
                        Ok(Some(line)) => {
                            state.append_stream_chunk(StreamChunk {
                                run_id: run_id.to_string(),
                                stream: StreamSource::Stdout,
                                line: line.clone(),
                                timestamp: Utc::now(),
                            });
                            stdout_lines.push(line);
                        }
                        _ => { out_reader = None; }
                    },
                    res = er.next_line() => match res {
                        Ok(Some(line)) => {
                            state.append_stream_chunk(StreamChunk {
                                run_id: run_id.to_string(),
                                stream: StreamSource::Stderr,
                                line: line.clone(),
                                timestamp: Utc::now(),
                            });
                            stderr_lines.push(line);
                        }
                        _ => { err_reader = None; }
                    }
                }
            }
            (Some(or), None) => match or.next_line().await {
                Ok(Some(line)) => {
                    state.append_stream_chunk(StreamChunk {
                        run_id: run_id.to_string(),
                        stream: StreamSource::Stdout,
                        line: line.clone(),
                        timestamp: Utc::now(),
                    });
                    stdout_lines.push(line);
                }
                _ => {
                    out_reader = None;
                }
            },
            (None, Some(er)) => match er.next_line().await {
                Ok(Some(line)) => {
                    state.append_stream_chunk(StreamChunk {
                        run_id: run_id.to_string(),
                        stream: StreamSource::Stderr,
                        line: line.clone(),
                        timestamp: Utc::now(),
                    });
                    stderr_lines.push(line);
                }
                _ => {
                    err_reader = None;
                }
            },
            (None, None) => break,
        }
    }

    let status = child.wait().await;
    if status.is_ok() {
        group.0 = None;
    }
    match status {
        Ok(status) => {
            let exit_code = status.code();
            let stdout_joined = stdout_lines.join("\n");
            let stderr_joined = stderr_lines.join("\n");
            let combined_err = if !stderr_joined.is_empty() {
                stderr_joined.clone()
            } else {
                stdout_joined.clone()
            };

            let quota_hit = is_quota_error_text(&stderr_joined)
                || (!status.success() && is_quota_error_text(&stdout_joined));

            if quota_hit {
                let reason = combined_err
                    .lines()
                    .find(|l| is_quota_error_text(l))
                    .unwrap_or("Worker quota or rate limit exceeded")
                    .to_string();
                RunnerOutcome {
                    success: false,
                    exit_code,
                    output: stdout_joined,
                    error: Some(reason.clone()),
                    quota_hit: true,
                    quota_reason: Some(reason),
                }
            } else if status.success() {
                RunnerOutcome {
                    success: true,
                    exit_code,
                    output: stdout_joined,
                    error: None,
                    quota_hit: false,
                    quota_reason: None,
                }
            } else {
                let err_msg = if stderr_joined.trim().is_empty() {
                    format!("Process exited with code {}", exit_code.unwrap_or(-1))
                } else {
                    stderr_joined
                };
                RunnerOutcome {
                    success: false,
                    exit_code,
                    output: stdout_joined,
                    error: Some(err_msg),
                    quota_hit: false,
                    quota_reason: None,
                }
            }
        }
        Err(err) => RunnerOutcome {
            success: false,
            exit_code: None,
            output: stdout_lines.join("\n"),
            error: Some(format!("failed waiting for process: {err}")),
            quota_hit: false,
            quota_reason: None,
        },
    }
}

fn flush_line_buffer(state: &HubState, run_id: &str, line_buf: &mut String, force: bool) {
    while let Some(pos) = line_buf.find('\n') {
        let line = line_buf[..pos].trim_end_matches('\r').to_string();
        line_buf.drain(..=pos);
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.to_string(),
            stream: StreamSource::Stdout,
            line,
            timestamp: Utc::now(),
        });
    }
    if force && !line_buf.is_empty() {
        let rem = std::mem::take(line_buf);
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.to_string(),
            stream: StreamSource::Stdout,
            line: rem,
            timestamp: Utc::now(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_openai_runner(
    state: &HubState,
    run_id: &str,
    base_url: &str,
    model: &str,
    api_key_env: Option<&str>,
    system_prompt: Option<&str>,
    task: &str,
    related_path: Option<&str>,
    brief: Option<&str>,
) -> RunnerOutcome {
    let api_key = match api_key_env.map(str::trim).filter(|s| !s.is_empty()) {
        Some(env_name) => match std::env::var(env_name) {
            Ok(v) if !v.trim().is_empty() => Some(v),
            _ => {
                let msg = format!("Environment variable '{env_name}' is not set");
                state.append_stream_chunk(StreamChunk {
                    run_id: run_id.to_string(),
                    stream: StreamSource::System,
                    line: msg.clone(),
                    timestamp: Utc::now(),
                });
                return RunnerOutcome {
                    success: false,
                    exit_code: None,
                    output: String::new(),
                    error: Some(msg),
                    quota_hit: false,
                    quota_reason: None,
                };
            }
        },
        None => None,
    };

    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let user_prompt = match related_path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(path) => format!("Related file: {path}\n\n{task}"),
        None => task.to_string(),
    };

    let mut messages = Vec::new();
    let sys_combined = match (
        system_prompt.map(str::trim).filter(|s| !s.is_empty()),
        brief.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(sys), Some(b)) => Some(format!("{sys}\n\n[Pineburst Context Brief]\n{b}")),
        (Some(sys), None) => Some(sys.to_string()),
        (None, Some(b)) => Some(format!("[Pineburst Context Brief]\n{b}")),
        (None, None) => None,
    };
    if let Some(sys) = sys_combined {
        messages.push(json!({ "role": "system", "content": sys }));
    }
    messages.push(json!({ "role": "user", "content": user_prompt }));

    let client = match reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(120))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return RunnerOutcome {
                success: false,
                exit_code: None,
                output: String::new(),
                error: Some(format!("failed to build HTTP client: {err}")),
                quota_hit: false,
                quota_reason: None,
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
            let msg = format!("HTTP request to {url} failed: {err}");
            state.append_stream_chunk(StreamChunk {
                run_id: run_id.to_string(),
                stream: StreamSource::Stderr,
                line: msg.clone(),
                timestamp: Utc::now(),
            });
            return RunnerOutcome {
                success: false,
                exit_code: None,
                output: String::new(),
                error: Some(msg),
                quota_hit: false,
                quota_reason: None,
            };
        }
    };

    let status = resp.status();
    let status_u16 = status.as_u16();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let err_msg = if body.trim().is_empty() {
            format!("HTTP {status_u16} from {url}")
        } else {
            format!("HTTP {status_u16}: {}", body.trim())
        };
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.to_string(),
            stream: StreamSource::Stderr,
            line: err_msg.clone(),
            timestamp: Utc::now(),
        });
        let quota_hit = is_quota_error(Some(status_u16), &body);
        return RunnerOutcome {
            success: false,
            exit_code: Some(status_u16 as i32),
            output: String::new(),
            error: Some(err_msg.clone()),
            quota_hit,
            quota_reason: if quota_hit { Some(err_msg) } else { None },
        };
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Non-streaming JSON fallback if server ignored `stream: true`
    if content_type.contains("application/json") && !content_type.contains("text/event-stream") {
        let body = resp.text().await.unwrap_or_default();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(err_obj) = val.get("error") {
                let err_str = err_obj.to_string();
                let quota_hit = is_quota_error_text(&err_str);
                state.append_stream_chunk(StreamChunk {
                    run_id: run_id.to_string(),
                    stream: StreamSource::Stderr,
                    line: err_str.clone(),
                    timestamp: Utc::now(),
                });
                return RunnerOutcome {
                    success: false,
                    exit_code: None,
                    output: String::new(),
                    error: Some(err_str.clone()),
                    quota_hit,
                    quota_reason: if quota_hit { Some(err_str) } else { None },
                };
            }
            if let Some(content) = val["choices"][0]["message"]["content"].as_str() {
                let mut buf = content.to_string();
                flush_line_buffer(state, run_id, &mut buf, true);
                return RunnerOutcome {
                    success: true,
                    exit_code: Some(0),
                    output: content.to_string(),
                    error: None,
                    quota_hit: false,
                    quota_reason: None,
                };
            }
        }
        return RunnerOutcome {
            success: false,
            exit_code: None,
            output: body.clone(),
            error: Some("unexpected JSON response from OpenAI-compatible endpoint".to_string()),
            quota_hit: is_quota_error_text(&body),
            quota_reason: if is_quota_error_text(&body) {
                Some(body)
            } else {
                None
            },
        };
    }

    let mut byte_stream = resp.bytes_stream();
    let mut sse_buf = String::new();
    let mut line_buf = String::new();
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
                        full_output.push_str(delta);
                        line_buf.push_str(delta);
                        flush_line_buffer(state, run_id, &mut line_buf, false);
                    } else if let Some(msg_content) =
                        val["choices"][0]["message"]["content"].as_str()
                    {
                        full_output.push_str(msg_content);
                        line_buf.push_str(msg_content);
                        flush_line_buffer(state, run_id, &mut line_buf, false);
                    }
                }
            }
        }
        if sse_error.is_some() {
            break;
        }
    }

    flush_line_buffer(state, run_id, &mut line_buf, true);

    if let Some(err_msg) = sse_error {
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.to_string(),
            stream: StreamSource::Stderr,
            line: err_msg.clone(),
            timestamp: Utc::now(),
        });
        let quota_hit = is_quota_error_text(&err_msg);
        return RunnerOutcome {
            success: false,
            exit_code: None,
            output: full_output,
            error: Some(err_msg.clone()),
            quota_hit,
            quota_reason: if quota_hit { Some(err_msg) } else { None },
        };
    }

    RunnerOutcome {
        success: true,
        exit_code: Some(0),
        output: full_output,
        error: None,
        quota_hit: false,
        quota_reason: None,
    }
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub fn resolve_effective_verify_cmd(
    state: &HubState,
    req_verify_cmd: Option<&str>,
    worker_verify_cmd: Option<&str>,
) -> Option<String> {
    if let Some(cmd) = non_empty_trimmed(req_verify_cmd) {
        return Some(cmd);
    }
    if let Some(cmd) = non_empty_trimmed(worker_verify_cmd) {
        return Some(cmd);
    }
    let default_cmd = state
        .config
        .read()
        .expect("config lock poisoned")
        .worker_pool
        .default_verify_cmd
        .clone();
    non_empty_trimmed(default_cmd.as_deref())
}

fn build_worker_task_prompt(task: &str, acceptance_criteria: Option<&str>) -> String {
    match non_empty_trimmed(acceptance_criteria) {
        Some(ac) => format!("{task}\n\nAcceptance Criteria:\n{ac}"),
        None => task.to_string(),
    }
}

fn tail_text(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else {
        let skipped: String = trimmed.chars().skip(count - max_chars).collect();
        format!("...{skipped}")
    }
}

fn format_verify_output(stdout: &str, stderr: &str) -> Option<String> {
    let out_t = stdout.trim();
    let err_t = stderr.trim();
    let combined = match (out_t.is_empty(), err_t.is_empty()) {
        (true, true) => return None,
        (false, true) => out_t.to_string(),
        (true, false) => err_t.to_string(),
        (false, false) => format!("{out_t}\n--- stderr ---\n{err_t}"),
    };
    Some(tail_text(&combined, 2000))
}

fn build_self_correction_prompt(
    task: &str,
    acceptance_criteria: Option<&str>,
    verify_cmd: &str,
    exit_code: Option<i32>,
    verify_output: Option<&str>,
) -> String {
    let base = build_worker_task_prompt(task, acceptance_criteria);
    let code_str = exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let output_block = verify_output
        .map(|s| tail_text(s, 1500))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(no output captured)".to_string());
    format!(
        "{base}\n\nPrevious attempt failed verification.\nVerification command: {verify_cmd}\nExit code: {code_str}\nOutput:\n{output_block}\n\nPlease fix the issue and satisfy all acceptance criteria."
    )
}

pub fn parse_git_shortstat(output: &str, max_diff_lines: Option<u32>) -> DiffStat {
    let mut files_changed = 0u32;
    let mut insertions = 0u32;
    let mut deletions = 0u32;

    for segment in output.trim().split(',') {
        let seg = segment.trim();
        if seg.is_empty() {
            continue;
        }
        let Some(num_str) = seg.split_whitespace().next() else {
            continue;
        };
        let Ok(num) = num_str.parse::<u32>() else {
            continue;
        };
        let lower = seg.to_ascii_lowercase();
        if lower.contains("file") {
            files_changed = num;
        } else if lower.contains("insertion") {
            insertions = num;
        } else if lower.contains("deletion") {
            deletions = num;
        }
    }

    let total_lines = insertions.saturating_add(deletions);
    let blast_radius_warning = max_diff_lines.is_some_and(|m| total_lines > m);
    DiffStat {
        files_changed,
        insertions,
        deletions,
        total_lines,
        blast_radius_warning,
        max_diff_lines,
    }
}

pub fn compute_diff_stat(cwd: &Path, max_diff_lines: Option<u32>) -> DiffStat {
    let head_out = std::process::Command::new("git")
        .args(["diff", "HEAD", "--shortstat"])
        .current_dir(cwd)
        .output();

    if let Ok(out) = head_out {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            return parse_git_shortstat(&text, max_diff_lines);
        }
    }

    let fallback_out = std::process::Command::new("git")
        .args(["diff", "--shortstat"])
        .current_dir(cwd)
        .output();

    if let Ok(out) = fallback_out {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            return parse_git_shortstat(&text, max_diff_lines);
        }
    }

    parse_git_shortstat("", max_diff_lines)
}

pub(crate) struct ShellRunResult {
    run_id: String,
    exit_code: Option<i32>,
    pub(crate) passed: bool,
    stdout: String,
    stderr: String,
    duration_ms: u64,
}

async fn run_streaming_shell_command(
    state: &HubState,
    widget_id: Option<String>,
    label: String,
    command: String,
    cwd: &Path,
) -> Result<ShellRunResult, String> {
    let run_id = Uuid::new_v4().to_string();
    let verifying_worker = widget_id
        .as_deref()
        .and_then(|id| id.strip_prefix("verify::"))
        .map(str::to_owned);
    let run = StreamRun {
        run_id: run_id.clone(),
        widget_id,
        label,
        command: command.clone(),
        cwd: Some(cwd.to_string_lossy().to_string()),
        status: StreamStatus::Running,
        exit_code: None,
        started_at: Utc::now(),
        finished_at: None,
        chunks: Vec::new(),
    };
    state.start_stream(run);

    // Publish the verification stream before waiting for a build slot, so cancellation
    // can stop both queued and running commands without waiting for the command to finish.
    if let Some(worker_id) = verifying_worker {
        let job_id = state.workers.get_mut(&worker_id).and_then(|mut worker| {
            worker.last_stream_id = Some(run_id.clone());
            worker.active_job_id.clone()
        });
        let cancelled = job_id
            .and_then(|id| {
                state.worker_jobs.get_mut(&id).map(|mut job| {
                    job.verify_stream_id = Some(run_id.clone());
                    state.emit(HubEvent::WorkerJobUpdated(job.clone()));
                    job.requested_by
                        .as_deref()
                        .and_then(|id| id.strip_prefix("orchestrator:"))
                        .is_some_and(|id| state.orchestration_cancelled.contains_key(id))
                })
            })
            .unwrap_or(false);
        if cancelled {
            state.finish_stream(&run_id, StreamStatus::Cancelled, None);
        }
    }
    let _build_slot = tokio::select! {
        biased;
        _ = wait_for_cancellation(state, &run_id) => return Ok(ShellRunResult {
            run_id, exit_code: None, passed: false, stdout: String::new(),
            stderr: WORKER_CANCELLED.into(), duration_ms: 0,
        }),
        slot = state.build_slots.clone().acquire_owned() => slot.map_err(|e|e.to_string())?,
    };

    run_shell_in_stream(state, run_id, command, cwd).await
}

pub(crate) async fn run_shell_in_stream(
    state: &HubState,
    run_id: String,
    command: String,
    cwd: &Path,
) -> Result<ShellRunResult, String> {
    tokio::select! {
        biased;
        _ = wait_for_cancellation(state, &run_id) => Ok(ShellRunResult {
            run_id, exit_code: None, passed: false, stdout: String::new(),
            stderr: WORKER_CANCELLED.into(), duration_ms: 0,
        }),
        result = run_shell_process(state, run_id.clone(), command, cwd) => result,
    }
}

async fn run_shell_process(
    state: &HubState,
    run_id: String,
    command: String,
    cwd: &Path,
) -> Result<ShellRunResult, String> {
    let started = Instant::now();
    let (shell, shell_args) = shell_command();
    let mut cmd = Command::new(shell);
    cmd.args(shell_args)
        .arg(&command)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let msg = format!("failed to spawn shell command in {}: {err}", cwd.display());
            state.append_stream_chunk(StreamChunk {
                run_id: run_id.clone(),
                stream: StreamSource::System,
                line: msg.clone(),
                timestamp: Utc::now(),
            });
            state.finish_stream(&run_id, StreamStatus::Failed, None);
            return Err(msg);
        }
    };

    let mut group = WorkerProcessGroup(child.id());
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut stdout_lines = Vec::new();
    let mut stderr_lines = Vec::new();
    let mut out_reader = stdout.map(|s| BufReader::new(s).lines());
    let mut err_reader = stderr.map(|s| BufReader::new(s).lines());

    loop {
        match (out_reader.as_mut(), err_reader.as_mut()) {
            (Some(or), Some(er)) => {
                tokio::select! {
                    res = or.next_line() => match res {
                        Ok(Some(line)) => {
                            state.append_stream_chunk(StreamChunk {
                                run_id: run_id.clone(),
                                stream: StreamSource::Stdout,
                                line: line.clone(),
                                timestamp: Utc::now(),
                            });
                            stdout_lines.push(line);
                        }
                        _ => { out_reader = None; }
                    },
                    res = er.next_line() => match res {
                        Ok(Some(line)) => {
                            state.append_stream_chunk(StreamChunk {
                                run_id: run_id.clone(),
                                stream: StreamSource::Stderr,
                                line: line.clone(),
                                timestamp: Utc::now(),
                            });
                            stderr_lines.push(line);
                        }
                        _ => { err_reader = None; }
                    }
                }
            }
            (Some(or), None) => match or.next_line().await {
                Ok(Some(line)) => {
                    state.append_stream_chunk(StreamChunk {
                        run_id: run_id.clone(),
                        stream: StreamSource::Stdout,
                        line: line.clone(),
                        timestamp: Utc::now(),
                    });
                    stdout_lines.push(line);
                }
                _ => {
                    out_reader = None;
                }
            },
            (None, Some(er)) => match er.next_line().await {
                Ok(Some(line)) => {
                    state.append_stream_chunk(StreamChunk {
                        run_id: run_id.clone(),
                        stream: StreamSource::Stderr,
                        line: line.clone(),
                        timestamp: Utc::now(),
                    });
                    stderr_lines.push(line);
                }
                _ => {
                    err_reader = None;
                }
            },
            (None, None) => break,
        }
    }

    let duration_ms = started.elapsed().as_millis() as u64;
    let status = child.wait().await;
    if status.is_ok() {
        group.0 = None;
    }
    match status {
        Ok(status) => {
            let exit_code = status.code();
            let passed = status.success();
            let stream_status = if passed {
                StreamStatus::Success
            } else {
                StreamStatus::Failed
            };
            state.finish_stream(&run_id, stream_status, exit_code);
            Ok(ShellRunResult {
                run_id,
                exit_code,
                passed,
                stdout: stdout_lines.join("\n"),
                stderr: stderr_lines.join("\n"),
                duration_ms,
            })
        }
        Err(err) => {
            let msg = format!("failed waiting for shell command: {err}");
            state.append_stream_chunk(StreamChunk {
                run_id: run_id.clone(),
                stream: StreamSource::System,
                line: msg.clone(),
                timestamp: Utc::now(),
            });
            state.finish_stream(&run_id, StreamStatus::Failed, None);
            Ok(ShellRunResult {
                run_id,
                exit_code: None,
                passed: false,
                stdout: stdout_lines.join("\n"),
                stderr: msg,
                duration_ms,
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_worker_attempt(
    state: &HubState,
    worker: &WorkerView,
    stream_id: &str,
    cwd: &Path,
    prompt: &str,
    related_path: Option<&str>,
    brief: Option<&str>,
) -> RunnerOutcome {
    tokio::select! {
        biased;
        _ = wait_for_cancellation(state, stream_id) => RunnerOutcome {
            success: false, exit_code: None, output: String::new(),
            error: Some(WORKER_CANCELLED.into()), quota_hit: false, quota_reason: None,
        },
        outcome = async { match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            execute_cli_runner(
                state,
                stream_id,
                command,
                args,
                cwd,
                prompt,
                related_path,
                brief,
            )
            .await
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            system_prompt,
        } => {
            execute_openai_runner(
                state,
                stream_id,
                base_url,
                model,
                api_key_env.as_deref(),
                system_prompt.as_deref(),
                prompt,
                related_path,
                brief,
            )
            .await
        }
        }} => outcome,
    }
}

fn create_worker_stream_run(
    state: &HubState,
    worker: &WorkerView,
    cwd: &Path,
    label_suffix: Option<&str>,
) -> String {
    let stream_run_id = Uuid::new_v4().to_string();
    let command_label = match &worker.runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            if args.is_empty() {
                command.clone()
            } else {
                format!("{command} {}", args.join(" "))
            }
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url, model, ..
        } => format!("openai://{model} ({base_url})"),
    };
    let label = match label_suffix {
        Some(suffix) => format!("{} ({}) · {suffix}", worker.display_name, worker.role),
        None => format!("{} ({})", worker.display_name, worker.role),
    };
    let run = StreamRun {
        run_id: stream_run_id.clone(),
        widget_id: Some(format!("worker::{}", worker.id)),
        label,
        command: command_label,
        cwd: Some(cwd.to_string_lossy().to_string()),
        status: StreamStatus::Running,
        exit_code: None,
        started_at: Utc::now(),
        finished_at: None,
        chunks: Vec::new(),
    };
    state.start_stream(run);
    stream_run_id
}

#[allow(clippy::too_many_arguments)]
fn build_evidence_metadata(
    worker: &WorkerView,
    job: &WorkerJob,
    verify_ran: bool,
    verify_exit_code: Option<i32>,
) -> serde_json::Value {
    json!({
        "kind": "worker_evidence",
        "worker_id": worker.id,
        "job_id": job.job_id,
        "status": job.status,
        "land_status": job.land_status,
        "stream_run_id": job.stream_run_id,
        "tier": worker.tier,
        "verified": job.verified,
        "verify_ran": verify_ran,
        "verify_cmd": job.verify_cmd,
        "verify_exit_code": verify_exit_code,
        "verify_attempts": job.verify_attempts,
        "verify_output": job.verify_output,
        "verify_stream_id": job.verify_stream_id,
        "worktree_path": job.worktree_path,
        "branch_name": job.branch_name,
        "diff_stat": job.diff_stat,
        "changed_files": job.changed_files,
        "battle_tested": job.battle_tested,
        "adversarial_result": job.adversarial_result,
        "decision_summary": job.decision_summary,
        "estimated_cost_usd": job.estimated_cost_usd,
        "model_family": worker.model_family,
        "race_id": job.race_id,
    })
}

fn summarize_output(output: &str, error: Option<&str>, success: bool) -> String {
    let trimmed = output.trim();
    if !trimmed.is_empty() {
        const MAX_SUMMARY_CHARS: usize = 1500;
        if trimmed.chars().count() > MAX_SUMMARY_CHARS {
            let truncated: String = trimmed.chars().take(MAX_SUMMARY_CHARS).collect();
            format!("{truncated}...")
        } else {
            trimmed.to_string()
        }
    } else if let Some(err) = error {
        err.trim().to_string()
    } else if success {
        "Task completed.".to_string()
    } else {
        "Task failed.".to_string()
    }
}

fn truncate_board_summary(summary: &str) -> String {
    let mut chars = summary.chars();
    let mut clipped: String = chars.by_ref().take(MAX_BOARD_SUMMARY_CHARS).collect();
    if chars.next().is_some() {
        clipped.pop();
        clipped.push('…');
    }
    clipped
}

fn strip_terminal_controls(text: &str) -> String {
    let mut clean = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            if !ch.is_control() || ch == '\n' || ch == '\t' {
                clean.push(ch);
            }
            continue;
        }
        match chars.next() {
            Some('[') => {
                chars.by_ref().find(|ch| ('@'..='~').contains(ch));
            }
            Some(']') => {
                while let Some(ch) = chars.next() {
                    if ch == '\x07' || (ch == '\x1b' && chars.next() == Some('\\')) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    clean
}

fn summarize_for_board(output: &str, error: Option<&str>, success: bool) -> String {
    let text = strip_terminal_controls(if success {
        output
    } else {
        error.filter(|s| !s.trim().is_empty()).unwrap_or(output)
    });
    let mut paragraphs = Vec::new();
    let mut paragraph = Vec::new();
    let mut fenced = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if line.is_empty() {
            if !paragraph.is_empty() {
                paragraphs.push(std::mem::take(&mut paragraph));
            }
        } else {
            paragraph.push(line);
        }
    }
    if !paragraph.is_empty() {
        paragraphs.push(paragraph);
    }
    let lines = if !success && error.is_none() {
        paragraphs
            .last()
            .and_then(|p| p.last())
            .map_or_else(Vec::new, |&last| {
                let last_error = paragraphs.iter().flat_map(|p| p.iter()).rev().find(|line| {
                    let lower = line.to_ascii_lowercase();
                    ["error", "fatal", "failed", "panic"]
                        .iter()
                        .any(|word| lower.contains(word))
                });
                vec![last_error.copied().unwrap_or(last)]
            })
    } else {
        paragraphs.pop().unwrap_or_default()
    };
    if lines.is_empty() {
        return if success {
            "Task completed."
        } else {
            "Task failed."
        }
        .into();
    }
    truncate_board_summary(
        &lines
            .into_iter()
            .take(MAX_BOARD_SUMMARY_LINES)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn update_worker_card(
    state: &HubState,
    worker: &WorkerView,
    job: &mut WorkerJob,
    content: &str,
    verify_ran: bool,
    exit_code: Option<i32>,
) {
    let prefix = job
        .requested_by
        .as_deref()
        .filter(|id| !id.trim().is_empty() && *id != "user")
        .map_or_else(String::new, |id| format!("@{id} "));
    let body = truncate_board_summary(&format!("{prefix}{content}"));
    let metadata = build_evidence_metadata(worker, job, verify_ran, exit_code);
    if job
        .board_message_id
        .is_some_and(|id| state.update_board_message_by_id(id, body.clone(), metadata.clone()))
    {
        return;
    }
    let path = job
        .related_path
        .clone()
        .or_else(|| job.changed_files.first().cloned());
    let message = state.post_board_message_with_meta(
        &worker.id,
        job.requested_by.clone(),
        body,
        path,
        Some(metadata),
    );
    job.board_message_id = Some(message.id);
}

pub(crate) fn update_landing_card(
    state: &HubState,
    id: Option<&str>,
    message: &str,
    landing: serde_json::Value,
) -> bool {
    let Some(job) = id
        .and_then(|id| state.worker_jobs.get(id))
        .map(|entry| entry.value().clone())
    else {
        return false;
    };
    let Some(card_id) = job.board_message_id else {
        return false;
    };
    let Some(card) = state
        .board
        .read()
        .unwrap()
        .iter()
        .find(|card| card.id == card_id)
        .cloned()
    else {
        return false;
    };
    let mut metadata = card
        .metadata
        .unwrap_or_else(|| json!({"kind": "worker_evidence"}));
    metadata["land_status"] = json!(job.land_status);
    metadata["landing"] = landing;
    state.update_board_message_by_id(card_id, truncate_board_summary(message), metadata)
}

fn requested_run_cancelled(state: &HubState, req: &DispatchWorkerRequest) -> bool {
    req.requested_by
        .as_deref()
        .and_then(|id| id.strip_prefix("orchestrator:"))
        .is_some_and(|id| state.orchestration_cancelled.contains_key(id))
}

fn start_worker_job(
    state: &HubState,
    worker: &WorkerView,
    req: &DispatchWorkerRequest,
    delegated_from: Option<String>,
    job_id: String,
) -> Result<(WorkerJob, String, PathBuf), String> {
    let isolation_key = req
        .requested_by
        .as_deref()
        .filter(|r| r.starts_with("orchestrator:"))
        .and_then(|id| {
            state
                .orchestration_runs
                .get(id.trim_start_matches("orchestrator:"))
        })
        .and_then(|r| {
            r.subtasks
                .iter()
                .find(|s| {
                    s.worker_id.as_deref() == Some(&worker.id)
                        && s.status == crate::models::OrchestrationSubtaskStatus::Running
                })
                .map(|s| s.subtask_id.clone())
        })
        .or_else(|| {
            req.requested_by
                .as_deref()
                .and_then(|id| id.strip_prefix("race:"))
                .map(ToOwned::to_owned)
        });
    let (effective_cwd, worktree_path, branch_name) =
        prepare_worker_worktree(state, worker, isolation_key.as_deref());
    if worker.auto_worktree && worktree_path.is_none() {
        return Err(
            "Could not provision isolated worker worktree; refusing to edit the main checkout"
                .into(),
        );
    }
    if requested_run_cancelled(state, req) {
        return Err("orchestration cancelled".into());
    }
    crate::retry::record_base(state, &effective_cwd);
    if let Some(path) = &worktree_path {
        state.worktree_land_status.remove(Path::new(path));
    }
    let stream_run_id = create_worker_stream_run(state, worker, &effective_cwd, None);
    let effective_verify_cmd = resolve_effective_verify_cmd(
        state,
        req.verify_cmd.as_deref(),
        worker.verify_cmd.as_deref(),
    );

    let now = Utc::now();
    let mut job = WorkerJob {
        board_message_id: None,
        land_status: None,
        job_id: job_id.clone(),
        worker_id: worker.id.clone(),
        model_id: worker.model_id.clone(),
        worker_display_name: Some(worker.display_name.clone()),
        requested_by: req.requested_by.clone(),
        delegated_from,
        task: req.task.clone(),
        related_path: req.related_path.clone(),
        status: WorkerJobStatus::Running,
        stream_run_id: Some(stream_run_id.clone()),
        worktree_path,
        branch_name,
        summary: None,
        error: None,
        changed_files: Vec::new(),
        verified: false,
        verify_cmd: effective_verify_cmd,
        acceptance_criteria: non_empty_trimmed(req.acceptance_criteria.as_deref()),
        verify_attempts: 0,
        verify_output: None,
        verify_stream_id: None,
        diff_stat: None,
        battle_tested: false,
        adversarial_result: None,
        decision_summary: None,
        estimated_cost_usd: Some(estimate_tier_cost_usd(worker.tier)),
        routed_tier: Some(worker.tier),
        race_id: None,
        started_at: now,
        finished_at: None,
    };
    let summary = summarize_for_board(&job.task, None, true);
    update_worker_card(
        state,
        worker,
        &mut job,
        &format!("Running · {summary}"),
        false,
        None,
    );
    state.worker_jobs.insert(job_id.clone(), job.clone());
    state.save_worker_jobs();

    if let (Some(req_by), Some(rel_path)) = (
        req.requested_by
            .as_deref()
            .filter(|s| !s.trim().is_empty() && *s != "user"),
        req.related_path.as_deref().filter(|s| !s.trim().is_empty()),
    ) {
        state.record_agent_activity(
            req_by,
            crate::models::AgentStatus::Editing,
            crate::models::TrajectoryKind::Open,
            rel_path,
            1,
            1,
            Some(format!("Dispatch → {}", worker.id)),
            job.worktree_path.as_deref(),
        );
    }

    if let Some(mut entry) = state.workers.get_mut(&worker.id) {
        entry.status = WorkerStatus::Running;
        entry.active_job_id = Some(job_id);
        entry.last_stream_id = Some(stream_run_id.clone());
        entry.last_run_at = Some(now);
        entry.total_runs += 1;
    }

    state.emit(HubEvent::WorkerJobUpdated(job.clone()));
    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));

    Ok((job, stream_run_id, effective_cwd))
}

fn set_worker_finished_status(state: &HubState, worker_id: &str, error: Option<String>) {
    let pool_now_enabled = *state
        .worker_pool_enabled
        .read()
        .expect("worker_pool_enabled lock poisoned");
    if let Some(mut entry) = state.workers.get_mut(worker_id) {
        entry.active_job_id = None;
        if entry.status != WorkerStatus::Exhausted {
            entry.status = if pool_now_enabled && entry.enabled {
                WorkerStatus::Standby
            } else {
                WorkerStatus::Disabled
            };
        }
        if entry.origin == WorkerOrigin::Ephemeral {
            let ttl = state
                .config
                .read()
                .expect("config lock poisoned")
                .worker_pool
                .ephemeral
                .ttl_secs;
            entry.expires_at = Some(Utc::now() + ChronoDuration::seconds(ttl as i64));
        }
        entry.last_error = error;
    }
}

enum VerifyLoopResult {
    QuotaHit {
        outcome: RunnerOutcome,
        stream_id: String,
    },
    Finished {
        outcome: RunnerOutcome,
        stream_id: String,
        verify_passed: bool,
        verify_exit_code: Option<i32>,
        verify_attempts: u32,
        verify_output: Option<String>,
        verify_stream_id: String,
    },
}

#[allow(clippy::too_many_arguments)]
async fn run_verify_and_retry_loop(
    state: &Arc<HubState>,
    worker: &WorkerView,
    job: &mut WorkerJob,
    mut stream_id: String,
    cwd: &Path,
    req: &DispatchWorkerRequest,
    verify_cmd: &str,
    mut latest_outcome: RunnerOutcome,
    brief: Option<&str>,
) -> VerifyLoopResult {
    let mut retry_count = 0u32;
    let mut verify_attempts = 0u32;

    loop {
        if requested_run_cancelled(state, req) {
            return VerifyLoopResult::Finished {
                outcome: latest_outcome,
                stream_id: stream_id.clone(),
                verify_passed: false,
                verify_exit_code: None,
                verify_attempts,
                verify_output: Some("orchestration cancelled".into()),
                verify_stream_id: stream_id,
            };
        }

        if let Some(mut entry) = state.workers.get_mut(&worker.id) {
            entry.status = WorkerStatus::Verifying;
        }
        job.status = WorkerJobStatus::Verifying;
        job.verify_cmd = Some(verify_cmd.to_string());
        update_worker_card(state, worker, job, "Verifying…", false, None);
        state.worker_jobs.insert(job.job_id.clone(), job.clone());
        state.save_worker_jobs();
        state.emit(HubEvent::WorkerJobUpdated(job.clone()));
        state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));

        verify_attempts += 1;
        let verify_label = format!("Verify · {} (#{verify_attempts})", worker.display_name);
        let verify_res = run_streaming_shell_command(
            state,
            Some(format!("verify::{}", worker.id)),
            verify_label,
            verify_cmd.to_string(),
            cwd,
        )
        .await;

        let (verify_stream_id, verify_passed, verify_exit_code, verify_output) = match verify_res {
            Ok(res) => {
                let out = format_verify_output(&res.stdout, &res.stderr);
                (res.run_id, res.passed, res.exit_code, out)
            }
            Err(err) => {
                let fallback_id = Uuid::new_v4().to_string();
                (fallback_id, false, None, Some(err))
            }
        };

        job.verify_attempts = verify_attempts;
        job.verify_stream_id = Some(verify_stream_id.clone());
        job.verify_output = verify_output.clone();
        if let Some(mut entry) = state.workers.get_mut(&worker.id) {
            entry.last_stream_id = Some(verify_stream_id.clone());
        }
        state.worker_jobs.insert(job.job_id.clone(), job.clone());
        state.emit(HubEvent::WorkerJobUpdated(job.clone()));

        if verify_passed {
            return VerifyLoopResult::Finished {
                outcome: latest_outcome,
                stream_id,
                verify_passed: true,
                verify_exit_code,
                verify_attempts,
                verify_output,
                verify_stream_id,
            };
        }

        let err_tail = verify_output
            .as_deref()
            .unwrap_or("Verification command failed");

        let cancelled = state
            .streams
            .get(&verify_stream_id)
            .is_some_and(|stream| stream.status == StreamStatus::Cancelled);
        let orchestration_job = req
            .requested_by
            .as_deref()
            .is_some_and(|id| id.starts_with("orchestrator:"));
        let threshold = crate::orchestration::remaining_failure_budget(state, &worker.id);
        if cancelled
            || retry_count >= worker.max_verify_retries
            || (orchestration_job && verify_attempts >= threshold)
        {
            return VerifyLoopResult::Finished {
                outcome: latest_outcome,
                stream_id,
                verify_passed: false,
                verify_exit_code,
                verify_attempts,
                verify_output,
                verify_stream_id,
            };
        }

        retry_count += 1;
        let mut retry_prompt = build_self_correction_prompt(
            &req.task,
            req.acceptance_criteria.as_deref(),
            verify_cmd,
            verify_exit_code,
            verify_output.as_deref(),
        );

        if orchestration_job
            && state
                .config
                .read()
                .unwrap()
                .orchestration
                .reset_worktree_on_retry
        {
            match crate::retry::reset_failed_attempt(state, cwd) {
                Ok(diff) => retry_prompt.push_str(&format!(
                    "\n[Failed hypothesis — worktree reset to base]\n{diff}"
                )),
                Err(err) => {
                    return VerifyLoopResult::Finished {
                        outcome: latest_outcome,
                        stream_id,
                        verify_passed: false,
                        verify_exit_code,
                        verify_attempts,
                        verify_output: Some(format!("{err_tail}\nClean rollback failed: {err}")),
                        verify_stream_id,
                    }
                }
            }
        }
        let steer = crate::orchestration::take_worker_instructions(state, &worker.id);
        if !steer.is_empty() {
            retry_prompt = format!("[Highest priority user steering]\n{steer}\n\n{retry_prompt}");
        }
        stream_id =
            create_worker_stream_run(state, worker, cwd, Some(&format!("Retry #{retry_count}")));
        state.worker_jobs.insert(job.job_id.clone(), job.clone());

        if let Some(mut entry) = state.workers.get_mut(&worker.id) {
            entry.status = WorkerStatus::Running;
            entry.last_stream_id = Some(stream_id.clone());
            entry.total_runs += 1;
        }
        state.emit(HubEvent::WorkerJobUpdated(job.clone()));
        state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));

        let retry_outcome = execute_worker_attempt(
            state,
            worker,
            &stream_id,
            cwd,
            &retry_prompt,
            req.related_path.as_deref(),
            brief,
        )
        .await;

        if retry_outcome.quota_hit {
            return VerifyLoopResult::QuotaHit {
                outcome: retry_outcome,
                stream_id,
            };
        }

        let retry_stream_status = if retry_outcome.success {
            StreamStatus::Success
        } else {
            StreamStatus::Failed
        };
        state.finish_stream(&stream_id, retry_stream_status, retry_outcome.exit_code);
        latest_outcome = retry_outcome;

        if !latest_outcome.success {
            return VerifyLoopResult::Finished {
                outcome: latest_outcome,
                stream_id,
                verify_passed: false,
                verify_exit_code,
                verify_attempts,
                verify_output,
                verify_stream_id,
            };
        }
    }
}

type StartedWorker = (WorkerJob, String, PathBuf);

fn start_worker_isolated(
    state: &Arc<HubState>,
    worker: &WorkerView,
    request: &DispatchWorkerRequest,
    delegated_from: Option<String>,
) -> Result<StartedWorker, String> {
    let _operations = state.worktree_operations.lock().unwrap();
    if state.workers.get(&worker.id).is_some_and(|worker| {
        matches!(
            worker.status,
            WorkerStatus::Running | WorkerStatus::Verifying
        )
    }) {
        return Err(format!("Worker '{}' is already running", worker.id));
    }
    let id = Uuid::new_v4().to_string();
    if let Some(path) = request.related_path.as_deref() {
        if let Some(warning) = crate::gatekeeper::protected_path_warning(state, path) {
            state.post_board_message(
                "system",
                Some(worker.id.clone()),
                warning,
                Some(path.to_string()),
            );
        }
    }
    start_worker_job(state, worker, request, delegated_from, id)
}

fn ephemeral_policy(state: &HubState) -> EphemeralPolicy {
    state
        .config
        .read()
        .expect("config lock poisoned")
        .worker_pool
        .ephemeral
        .clone()
}

fn latest_job_for_worker(state: &HubState, worker_id: &str) -> Option<WorkerJob> {
    state
        .worker_jobs
        .iter()
        .filter(|entry| entry.value().worker_id == worker_id)
        .map(|entry| entry.value().clone())
        .max_by_key(|job| job.started_at)
}

fn ephemeral_pinned(state: &HubState, worker_id: &str) -> bool {
    let active_job = state.worker_jobs.iter().any(|entry| {
        let job = entry.value();
        job.worker_id == worker_id
            && matches!(
                job.status,
                WorkerJobStatus::Running | WorkerJobStatus::Verifying
            )
    });
    if active_job {
        return true;
    }
    state.races.iter().any(|entry| {
        let race = entry.value();
        race.status == RaceSessionStatus::Running
            && race
                .candidates
                .iter()
                .any(|candidate| candidate.worker_id == worker_id)
    })
}

/// Build a transient view for a model preset. The view is never registered in
/// `state.workers`; semantic summarization uses it to invoke the runner directly.
pub fn model_preset_view(preset: &ModelPreset) -> WorkerView {
    let id = format!("model:{}", preset.id);
    let family = infer_model_family(preset.model_family.as_deref(), &id, &preset.runner);
    WorkerView {
        id: id.clone(),
        display_name: preset.display_name.clone(),
        role: "Model".to_string(),
        fruit_icon: None,
        enabled: preset.enabled,
        auto_worktree: false,
        fallback_worker_id: None,
        tier: preset.default_tier,
        model_family: Some(family),
        verify_cmd: preset.verify_cmd.clone(),
        max_verify_retries: preset.max_verify_retries,
        max_diff_lines: None,
        runner: preset.runner.clone(),
        status: if preset.enabled {
            WorkerStatus::Standby
        } else {
            WorkerStatus::Disabled
        },
        color: HubState::color_for_agent(&id),
        avatar: HubState::avatar_for_agent(&id),
        active_job_id: None,
        last_error: None,
        last_run_at: None,
        last_stream_id: None,
        total_runs: 0,
        origin: WorkerOrigin::Ephemeral,
        model_id: Some(preset.id.clone()),
        expires_at: None,
        keep_worktree: false,
    }
}

pub fn model_preset_view_by_id(state: &HubState, model_id: &str) -> Option<WorkerView> {
    let preset = state
        .models
        .read()
        .ok()?
        .iter()
        .find(|entry| entry.preset.id == model_id && entry.preset.enabled)
        .map(|entry| entry.preset.clone())?;
    Some(model_preset_view(&preset))
}

fn create_ephemeral_worker(
    state: &HubState,
    model_id: &str,
    keep_worktree: bool,
    auto_worktree: bool,
) -> Result<WorkerView, String> {
    let model = {
        let models = state.models.read().expect("models lock poisoned");
        models
            .iter()
            .find(|entry| entry.preset.id == model_id)
            .map(|entry| entry.preset.clone())
    }
    .ok_or_else(|| format!("unknown model: {model_id}"))?;
    if !model.enabled {
        return Err(format!("model '{model_id}' is disabled"));
    }

    let policy = ephemeral_policy(state);
    let ephemeral: Vec<WorkerView> = state
        .workers
        .iter()
        .filter(|entry| entry.value().origin == WorkerOrigin::Ephemeral)
        .map(|entry| entry.value().clone())
        .collect();
    if ephemeral.len() >= policy.max_instances {
        return Err(format!(
            "ephemeral instance limit reached ({}/{}); wait for an instance to expire or clean one up",
            ephemeral.len(),
            policy.max_instances
        ));
    }
    let per_model = ephemeral
        .iter()
        .filter(|worker| worker.model_id.as_deref() == Some(model_id))
        .count();
    if per_model >= policy.max_per_model {
        return Err(format!(
            "ephemeral instance limit for model '{model_id}' reached ({}/{})",
            per_model, policy.max_per_model
        ));
    }

    let git_ready = std::process::Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(state.workspace_root())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    let auto_worktree = auto_worktree && git_ready;

    let short = &Uuid::new_v4().simple().to_string()[..8];
    let id = format!("ephemeral:{model_id}:{short}");
    let mut view = model_preset_view(&model);
    view.id = id.clone();
    view.display_name = format!("{} · {}", model.display_name, short);
    view.role = "Ephemeral".to_string();
    view.auto_worktree = auto_worktree;
    view.color = HubState::color_for_agent(&id);
    view.avatar = HubState::avatar_for_agent(&id);
    view.expires_at = Some(Utc::now() + ChronoDuration::seconds(policy.ttl_secs as i64));
    view.keep_worktree = keep_worktree;
    state.workers.insert(id.clone(), view.clone());
    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
    Ok(view)
}

async fn discard_ephemeral_worktree(
    state: &Arc<HubState>,
    worker: &WorkerView,
) -> Result<(), String> {
    if worker.keep_worktree {
        return Ok(());
    }
    let Some(job) = latest_job_for_worker(state, &worker.id) else {
        return Ok(());
    };
    let Some(path) = job.worktree_path.clone() else {
        return Ok(());
    };
    crate::worktree::discard_worktree(
        state.clone(),
        WorktreeDiscardRequest {
            worktree_path: path,
            worker_id: Some(worker.id.clone()),
            job_id: Some(job.job_id),
            delete_branch: Some(true),
        },
    )
    .await
    .map(|_| ())
    .map_err(|err| err.to_string())
}

/// Remove expired ephemeral instances. Worktrees are discarded unless the job
/// opted out with `keep_worktree`. Active jobs and race candidates are pinned.
pub async fn sweep_ephemeral_workers(state: Arc<HubState>) {
    let now = Utc::now();
    let expired: Vec<String> = state
        .workers
        .iter()
        .filter(|entry| entry.value().origin == WorkerOrigin::Ephemeral)
        .filter(|entry| entry.value().active_job_id.is_none())
        .filter(|entry| entry.value().expires_at.is_some_and(|expires| expires <= now))
        .map(|entry| entry.key().clone())
        .collect();
    if expired.is_empty() {
        return;
    }

    let mut removed = false;
    for id in expired {
        if ephemeral_pinned(&state, &id) {
            continue;
        }
        let Some(worker) = state.workers.get(&id).map(|entry| entry.value().clone()) else {
            continue;
        };
        if let Err(err) = discard_ephemeral_worktree(&state, &worker).await {
            if let Some(mut entry) = state.workers.get_mut(&id) {
                entry.last_error = Some(format!("ephemeral cleanup failed: {err}"));
            }
            continue;
        }
        state.workers.remove(&id);
        removed = true;
    }
    if removed {
        state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
    }
}

pub async fn cleanup_ephemeral_instance(
    state: Arc<HubState>,
    worker_id: &str,
    force: bool,
) -> Result<bool, String> {
    let worker = state
        .workers
        .get(worker_id)
        .map(|entry| entry.value().clone())
        .ok_or_else(|| format!("worker not found: {worker_id}"))?;
    if worker.origin != WorkerOrigin::Ephemeral {
        return Err(format!("'{worker_id}' is not an ephemeral worker"));
    }
    if worker.active_job_id.is_some() {
        return Err(format!("worker '{worker_id}' is still running"));
    }
    if !force && ephemeral_pinned(&state, worker_id) {
        return Err(format!("worker '{worker_id}' is pinned by an active race"));
    }
    discard_ephemeral_worktree(&state, &worker).await?;
    state.workers.remove(worker_id);
    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));
    Ok(true)
}

/// Resolve a worker selector: exact ID (case-insensitive), `"auto"` / empty,
/// tier (`"fast"`, `"standard"`, `"heavy"`), or role (`"reviewer"`, `"breaker"`).
pub fn resolve_target_worker(
    state: &HubState,
    raw_worker_id: &str,
    _task: &str,
) -> Result<WorkerView, String> {
    let key = raw_worker_id.trim();
    if !key.is_empty() {
        if let Some(exact) = state.workers.get(key) {
            return Ok(exact.value().clone());
        }
        if let Some(ci) = state
            .workers
            .iter()
            .find(|e| e.key().eq_ignore_ascii_case(key))
        {
            return Ok(ci.value().clone());
        }
    }

    let selector = key.to_ascii_lowercase();
    let is_selector = selector.is_empty()
        || matches!(
            selector.as_str(),
            "auto" | "fast" | "standard" | "heavy" | "reviewer" | "breaker"
        );
    if !is_selector {
        return Err(format!("unknown worker: {raw_worker_id}"));
    }

    let all_workers: Vec<WorkerView> = state
        .workers
        .iter()
        .filter(|entry| entry.value().origin == WorkerOrigin::Configured)
        .map(|e| e.value().clone())
        .collect();
    if all_workers.is_empty() {
        return Err("No configured workers are registered in the Worker Pool".to_string());
    }

    let standby: Vec<WorkerView> = all_workers
        .iter()
        .filter(|w| w.enabled && w.status == WorkerStatus::Standby)
        .cloned()
        .collect();
    let pool = if !standby.is_empty() {
        standby
    } else {
        all_workers
            .iter()
            .filter(|w| {
                w.enabled
                    && w.status != WorkerStatus::Disabled
                    && w.status != WorkerStatus::Exhausted
            })
            .cloned()
            .collect()
    };
    if pool.is_empty() {
        return Err(format!(
            "No standby worker available for selector '{}'",
            if key.is_empty() { "auto" } else { key }
        ));
    }

    match selector.as_str() {
        "fast" => {
            let pick = pool
                .iter()
                .find(|w| w.tier == WorkerTier::Fast)
                .or_else(|| pool.iter().find(|w| w.tier == WorkerTier::Standard))
                .or_else(|| pool.first())
                .cloned()
                .unwrap();
            Ok(pick)
        }
        "standard" => {
            let pick = pool
                .iter()
                .find(|w| w.tier == WorkerTier::Standard)
                .or_else(|| pool.iter().find(|w| w.tier == WorkerTier::Fast))
                .or_else(|| pool.first())
                .cloned()
                .unwrap();
            Ok(pick)
        }
        "heavy" => {
            let pick = pool
                .iter()
                .find(|w| w.tier == WorkerTier::Heavy)
                .or_else(|| pool.iter().find(|w| w.tier == WorkerTier::Standard))
                .or_else(|| pool.first())
                .cloned()
                .unwrap();
            Ok(pick)
        }
        "reviewer" | "breaker" => {
            let preferred_id = state
                .config
                .read()
                .expect("config lock poisoned")
                .adversarial_gate
                .breaker_worker_id
                .clone();
            let pick = pool
                .iter()
                .find(|w| w.id.eq_ignore_ascii_case(&preferred_id))
                .or_else(|| {
                    pool.iter().find(|w| {
                        let hay = format!("{} {}", w.id, w.role).to_ascii_lowercase();
                        hay.contains("review")
                            || hay.contains("break")
                            || hay.contains("audit")
                            || hay.contains("qa")
                    })
                })
                .or_else(|| pool.first())
                .cloned()
                .unwrap();
            Ok(pick)
        }
        _ => {
            let pick = pool
                .iter()
                .find(|w| w.tier == WorkerTier::Standard)
                .or_else(|| pool.iter().find(|w| w.tier == WorkerTier::Fast))
                .or_else(|| pool.iter().find(|w| w.tier == WorkerTier::Heavy))
                .or_else(|| pool.first())
                .cloned()
                .unwrap();
            Ok(pick)
        }
    }
}

pub fn tier_selector(tier: WorkerTier) -> &'static str {
    match tier {
        WorkerTier::Fast => "fast",
        WorkerTier::Standard => "standard",
        WorkerTier::Heavy => "heavy",
    }
}

/// Apply per-dispatch playbook overrides to the (cloned) worker view used for this job.
pub fn apply_dispatch_overrides(
    worker: &mut WorkerView,
    force_worktree: bool,
    max_diff_lines: Option<u32>,
) {
    if force_worktree {
        worker.auto_worktree = true;
    }
    if let Some(limit) = max_diff_lines {
        worker.max_diff_lines = Some(worker.max_diff_lines.map_or(limit, |cur| cur.min(limit)));
    }
}

pub async fn dispatch_worker(
    state: Arc<HubState>,
    req: DispatchWorkerRequest,
) -> Result<DispatchWorkerResponse, String> {
    dispatch_worker_inner(state, req, false).await
}

async fn dispatch_worker_inner(
    state: Arc<HubState>,
    mut req: DispatchWorkerRequest,
    from_board_mention: bool,
) -> Result<DispatchWorkerResponse, String> {
    // Playbook-aware "auto" routing: the active orchestration playbook decides the tier,
    // and can force worktree isolation and a tighter blast-radius limit.
    let selector_is_auto = {
        let key = req.worker_id.trim();
        key.is_empty() || key.eq_ignore_ascii_case("auto")
    };
    let active_playbook = if selector_is_auto {
        crate::orchestration::active_playbook_config(&state).map(|(_, pb)| pb)
    } else {
        None
    };
    let routed_selector = match active_playbook
        .as_ref()
        .and_then(|pb| pb.preferred_impl_tier)
    {
        Some(tier) => tier_selector(tier).to_string(),
        None => req.worker_id.clone(),
    };
    let force_worktree = req
        .force_worktree
        .or_else(|| active_playbook.as_ref().and_then(|pb| pb.force_worktree))
        .unwrap_or(false);
    let max_diff_override = req
        .max_diff_lines
        .or_else(|| active_playbook.as_ref().and_then(|pb| pb.max_diff_lines));

    let model_selector = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    let mut target = if let Some(model_id) = model_selector {
        if !selector_is_auto && !req.worker_id.trim().is_empty() {
            return Err(
                "pass model_id with an empty worker_id or 'auto', not both".to_string(),
            );
        }
        sweep_ephemeral_workers(state.clone()).await;
        let auto_worktree = req.force_worktree.unwrap_or(true)
            || active_playbook
                .as_ref()
                .and_then(|pb| pb.force_worktree)
                .unwrap_or(false);
        create_ephemeral_worker(
            &state,
            &model_id,
            req.keep_worktree.unwrap_or(false),
            auto_worktree,
        )?
    } else {
        resolve_target_worker(&state, &routed_selector, &req.task)?
    };
    if target.origin == WorkerOrigin::Ephemeral {
        if let Some(limit) = max_diff_override {
            target.max_diff_lines =
                Some(target.max_diff_lines.map_or(limit, |current| current.min(limit)));
        }
    } else {
        apply_dispatch_overrides(&mut target, force_worktree, max_diff_override);
    }
    req.worker_id = target.id.clone();
    req.model_id = target.model_id.clone();
    let response_model_id = target.model_id.clone();
    let response_ephemeral = target.origin == WorkerOrigin::Ephemeral;

    let pool_enabled = *state
        .worker_pool_enabled
        .read()
        .expect("worker_pool_enabled lock poisoned");

    if !pool_enabled {
        let reason = "Worker pool master switch is disabled".to_string();
        state.post_board_message_with_meta(
            "system",
            None,
            format!(
                "Worker '{}' was requested, but the Worker Pool master switch is disabled.",
                req.worker_id
            ),
            req.related_path.clone(),
            Some(json!({
                "kind": "worker_disabled",
                "worker_id": req.worker_id,
                "reason": reason,
                "task": req.task,
                "related_path": req.related_path,
                "available_workers": [],
            })),
        );
        return Ok(DispatchWorkerResponse {
            status: "disabled".to_string(),
            worker_id: req.worker_id,
            model_id: response_model_id,
            ephemeral: response_ephemeral,
            job_id: None,
            stream_run_id: None,
            delegated_to: None,
            summary: None,
            reason: Some(reason),
            changed_files: Vec::new(),
            available_workers: Vec::new(),
            verified: None,
            diff_stat: None,
            verify_cmd: None,
            verify_output: None,
            verify_attempts: None,
        });
    }

    let mut tried_workers = HashSet::new();
    let mut initial_delegated_to: Option<String> = None;

    let active_worker = if !target.enabled
        || target.status == WorkerStatus::Disabled
        || target.status == WorkerStatus::Exhausted
    {
        if let Some(mut fb) = find_fallback_worker(&state, &target.id, &mut tried_workers) {
            apply_dispatch_overrides(&mut fb, force_worktree, max_diff_override);
            let status_word = if target.status == WorkerStatus::Exhausted {
                "exhausted"
            } else {
                "disabled"
            };
            initial_delegated_to = Some(fb.id.clone());
            state.post_board_message_with_meta(
                "system",
                Some(fb.id.clone()),
                format!(
                    "Worker '{}' is {status_word}; delegating task to @{} ({}).",
                    target.id, fb.id, fb.display_name
                ),
                req.related_path.clone(),
                Some(json!({
                    "kind": "worker_delegated",
                    "worker_id": target.id,
                    "delegated_to": fb.id,
                    "task": req.task,
                    "related_path": req.related_path,
                })),
            );
            fb
        } else {
            let avail = list_available_workers(&state);
            let is_exhausted = target.status == WorkerStatus::Exhausted;
            let status_str = if is_exhausted {
                "exhausted"
            } else {
                "disabled"
            };
            let kind_str = if is_exhausted {
                "worker_exhausted"
            } else {
                "worker_disabled"
            };
            let reason = if is_exhausted {
                target
                    .last_error
                    .clone()
                    .unwrap_or_else(|| format!("Worker '{}' is exhausted", target.id))
            } else {
                format!("Worker '{}' is disabled", target.id)
            };
            state.post_board_message_with_meta(
                "system",
                None,
                format!(
                    "Worker '{}' is {status_str} and has no eligible fallback. {}",
                    target.id, reason
                ),
                req.related_path.clone(),
                Some(json!({
                    "kind": kind_str,
                    "worker_id": target.id,
                    "reason": reason,
                    "task": req.task,
                    "related_path": req.related_path,
                    "available_workers": avail,
                })),
            );
            return Ok(DispatchWorkerResponse {
                status: status_str.to_string(),
                worker_id: req.worker_id,
                model_id: response_model_id,
                ephemeral: response_ephemeral,
                job_id: None,
                stream_run_id: None,
                delegated_to: None,
                summary: None,
                reason: Some(reason),
                changed_files: Vec::new(),
                available_workers: avail,
                verified: None,
                diff_stat: None,
                verify_cmd: None,
                verify_output: None,
                verify_attempts: None,
            });
        }
    } else {
        tried_workers.insert(target.id.clone());
        target
    };

    let wait_for_result = req.wait_for_result.unwrap_or(false);
    let (first_job, first_stream_id, first_cwd) = start_worker_isolated(
        &state,
        &active_worker,
        &req,
        initial_delegated_to.as_ref().map(|_| req.worker_id.clone()),
    )?;
    let first_job_id = first_job.job_id.clone();
    let first_stream_id_ret = first_stream_id.clone();

    let (result_tx, result_rx) = oneshot::channel::<DispatchWorkerResponse>();
    let bg_state = state.clone();
    let bg_req = req.clone();
    let bg_delegated_to = initial_delegated_to.clone();

    spawn_bg(async move {
        let mut current_worker = active_worker;
        let mut current_job = first_job;
        let mut current_stream_id = first_stream_id;
        let mut current_cwd = first_cwd;
        let mut current_delegated_to = bg_delegated_to;

        let base_prompt =
            build_worker_task_prompt(&bg_req.task, bg_req.acceptance_criteria.as_deref());
        let (lib_enabled, auto_inject_brief) = {
            let cfg = bg_state.config.read().expect("config lock poisoned");
            (
                cfg.librarian.enabled,
                cfg.librarian.auto_inject_worker_brief,
            )
        };
        let uses_brief_placeholder = cli_args_use_brief_placeholder(&current_worker);
        let should_build_brief =
            (lib_enabled && auto_inject_brief && !from_board_mention) || uses_brief_placeholder;

        let (initial_prompt, brief_text) = if should_build_brief {
            let focus_paths: Vec<String> = bg_req
                .related_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|p| vec![p.to_string()])
                .unwrap_or_default();
            let pkg = crate::librarian::build_briefing(
                bg_state.clone(),
                &bg_req.task,
                &focus_paths,
                None,
                false,
            )
            .await;
            let formatted = format_compressed_brief(&pkg);
            let prompt_with_brief = if !uses_brief_placeholder
                && matches!(current_worker.runner, WorkerRunnerConfig::Cli { .. })
                && has_substantive_brief_context(&pkg)
                && !formatted.is_empty()
            {
                format!("{base_prompt}\n\n[Pineburst Context Brief]\n{formatted}")
            } else {
                base_prompt
            };
            (
                prompt_with_brief,
                if formatted.is_empty() {
                    None
                } else {
                    Some(formatted)
                },
            )
        } else {
            (base_prompt, None)
        };

        let final_response = loop {
            let steer =
                crate::orchestration::take_worker_instructions(&bg_state, &current_worker.id);
            let turn_prompt = if steer.is_empty() {
                initial_prompt.clone()
            } else {
                format!("[Highest priority user steering]\n{steer}\n\n{initial_prompt}")
            };
            let mut outcome = if requested_run_cancelled(&bg_state, &bg_req) {
                RunnerOutcome {
                    success: false,
                    exit_code: None,
                    output: String::new(),
                    error: Some("orchestration cancelled".into()),
                    quota_hit: false,
                    quota_reason: None,
                }
            } else {
                execute_worker_attempt(
                    &bg_state,
                    &current_worker,
                    &current_stream_id,
                    &current_cwd,
                    &turn_prompt,
                    bg_req.related_path.as_deref(),
                    brief_text.as_deref(),
                )
                .await
            };

            let steering =
                crate::orchestration::take_worker_instructions(&bg_state, &current_worker.id);
            if outcome.success && !steering.is_empty() {
                outcome = execute_worker_attempt(&bg_state,&current_worker,&current_stream_id,&current_cwd,&format!("[Highest priority user steering]\n{steering}\nContinue the current task and verify the change."),bg_req.related_path.as_deref(),brief_text.as_deref()).await;
            }

            let mut quota_outcome: Option<RunnerOutcome> = None;

            let (
                final_outcome,
                verify_ran,
                verify_passed,
                verify_exit_code,
                verify_attempts,
                verify_output,
                verify_stream_id,
            ) = if outcome.quota_hit {
                quota_outcome = Some(outcome);
                (
                    RunnerOutcome {
                        success: false,
                        exit_code: None,
                        output: String::new(),
                        error: None,
                        quota_hit: true,
                        quota_reason: None,
                    },
                    false,
                    false,
                    None,
                    0,
                    None,
                    None,
                )
            } else {
                let stream_status = if outcome.success {
                    StreamStatus::Success
                } else {
                    StreamStatus::Failed
                };
                bg_state.finish_stream(&current_stream_id, stream_status, outcome.exit_code);

                let effective_verify_cmd = resolve_effective_verify_cmd(
                    &bg_state,
                    bg_req.verify_cmd.as_deref(),
                    current_worker.verify_cmd.as_deref(),
                );

                if outcome.success {
                    if let Some(ref vcmd) = effective_verify_cmd {
                        match run_verify_and_retry_loop(
                            &bg_state,
                            &current_worker,
                            &mut current_job,
                            current_stream_id.clone(),
                            &current_cwd,
                            &bg_req,
                            vcmd,
                            outcome,
                            brief_text.as_deref(),
                        )
                        .await
                        {
                            VerifyLoopResult::QuotaHit {
                                outcome: q,
                                stream_id: q_stream_id,
                            } => {
                                current_stream_id = q_stream_id;
                                quota_outcome = Some(q);
                                (
                                    RunnerOutcome {
                                        success: false,
                                        exit_code: None,
                                        output: String::new(),
                                        error: None,
                                        quota_hit: true,
                                        quota_reason: None,
                                    },
                                    false,
                                    false,
                                    None,
                                    0,
                                    None,
                                    None,
                                )
                            }
                            VerifyLoopResult::Finished {
                                outcome: final_out,
                                stream_id: final_sid,
                                verify_passed,
                                verify_exit_code,
                                verify_attempts,
                                verify_output,
                                verify_stream_id,
                            } => {
                                current_stream_id = final_sid;
                                (
                                    final_out,
                                    true,
                                    verify_passed,
                                    verify_exit_code,
                                    verify_attempts,
                                    verify_output,
                                    Some(verify_stream_id),
                                )
                            }
                        }
                    } else {
                        (outcome, false, false, None, 0, None, None)
                    }
                } else {
                    (outcome, false, false, None, 0, None, None)
                }
            };

            if let Some(q_outcome) = quota_outcome {
                let reason = q_outcome
                    .quota_reason
                    .clone()
                    .unwrap_or_else(|| "Quota or rate limit exceeded".to_string());

                if let Some(mut entry) = bg_state.workers.get_mut(&current_worker.id) {
                    entry.status = WorkerStatus::Exhausted;
                    entry.last_error = Some(reason.clone());
                    entry.active_job_id = None;
                }
                bg_state.finish_stream(
                    &current_stream_id,
                    StreamStatus::Failed,
                    q_outcome.exit_code,
                );

                current_job.status = WorkerJobStatus::Failed;
                current_job.error = Some(reason.clone());
                current_job.finished_at = Some(Utc::now());
                let message = summarize_for_board("", Some(&reason), false);
                update_worker_card(
                    &bg_state,
                    &current_worker,
                    &mut current_job,
                    &format!("[failed] {message}"),
                    false,
                    q_outcome.exit_code,
                );
                bg_state
                    .worker_jobs
                    .insert(current_job.job_id.clone(), current_job.clone());
                bg_state.save_worker_jobs();
                bg_state.emit(HubEvent::WorkerJobUpdated(current_job.clone()));
                bg_state.emit(HubEvent::WorkerPoolUpdated(bg_state.worker_pool_snapshot()));

                if let Some(mut fb) =
                    find_fallback_worker(&bg_state, &current_worker.id, &mut tried_workers)
                {
                    apply_dispatch_overrides(&mut fb, force_worktree, max_diff_override);
                    let prev_id = current_worker.id.clone();
                    let (next_job, next_stream_id, next_cwd) =
                        match start_worker_isolated(&bg_state, &fb, &bg_req, Some(prev_id.clone()))
                        {
                            Ok(started) => started,
                            Err(sem_err) => {
                                let avail = list_available_workers(&bg_state);
                                break DispatchWorkerResponse {
                                    status: "exhausted".to_string(),
                                    worker_id: bg_req.worker_id.clone(),
                                    model_id: current_worker.model_id.clone(),
                                    ephemeral: current_worker.origin == WorkerOrigin::Ephemeral,
                                    job_id: Some(current_job.job_id.clone()),
                                    stream_run_id: Some(current_stream_id.clone()),
                                    delegated_to: current_delegated_to.clone(),
                                    summary: None,
                                    reason: Some(format!("{reason} (fallback blocked: {sem_err})")),
                                    changed_files: Vec::new(),
                                    available_workers: avail,
                                    verified: None,
                                    diff_stat: None,
                                    verify_cmd: current_job.verify_cmd.clone(),
                                    verify_output: current_job.verify_output.clone(),
                                    verify_attempts: Some(current_job.verify_attempts),
                                };
                            }
                        };
                    current_delegated_to = Some(fb.id.clone());
                    bg_state.post_board_message_with_meta(
                        "system",
                        Some(fb.id.clone()),
                        format!(
                            "Worker '{}' hit quota/rate limit ({reason}); delegating task to @{} ({}).",
                            prev_id, fb.id, fb.display_name
                        ),
                        bg_req.related_path.clone(),
                        Some(json!({
                            "kind": "worker_delegated",
                            "worker_id": prev_id,
                            "delegated_to": fb.id,
                            "reason": reason,
                            "task": bg_req.task,
                            "related_path": bg_req.related_path,
                        })),
                    );
                    current_worker = fb;
                    current_job = next_job;
                    current_stream_id = next_stream_id;
                    current_cwd = next_cwd;
                    continue;
                } else {
                    let avail = list_available_workers(&bg_state);
                    bg_state.post_board_message_with_meta(
                        "system",
                        None,
                        format!(
                            "Worker '{}' exhausted ({reason}) and no fallback is available.",
                            current_worker.id
                        ),
                        bg_req.related_path.clone(),
                        Some(json!({
                            "kind": "worker_exhausted",
                            "worker_id": current_worker.id,
                            "reason": reason,
                            "task": bg_req.task,
                            "related_path": bg_req.related_path,
                            "available_workers": avail,
                        })),
                    );
                    break DispatchWorkerResponse {
                        status: "exhausted".to_string(),
                        worker_id: bg_req.worker_id.clone(),
                        model_id: current_worker.model_id.clone(),
                        ephemeral: current_worker.origin == WorkerOrigin::Ephemeral,
                        job_id: Some(current_job.job_id.clone()),
                        stream_run_id: Some(current_stream_id.clone()),
                        delegated_to: current_delegated_to.clone(),
                        summary: None,
                        reason: Some(reason),
                        changed_files: Vec::new(),
                        available_workers: avail,
                        verified: None,
                        diff_stat: None,
                        verify_cmd: current_job.verify_cmd.clone(),
                        verify_output: current_job.verify_output.clone(),
                        verify_attempts: Some(current_job.verify_attempts),
                    };
                }
            }

            let changed_files = collect_changed_files(&current_cwd);
            let diff_stat = compute_diff_stat(&current_cwd, current_worker.max_diff_lines);

            let overall_success = final_outcome.success && (!verify_ran || verify_passed);
            let summary = summarize_output(
                &final_outcome.output,
                final_outcome.error.as_deref(),
                overall_success,
            );
            let job_error = if overall_success {
                None
            } else if verify_ran && !verify_passed {
                verify_output
                    .clone()
                    .or_else(|| final_outcome.error.clone())
                    .or_else(|| Some("Verification command failed".to_string()))
            } else {
                final_outcome.error.clone()
            };

            current_job.status = if verify_ran {
                if verify_passed {
                    WorkerJobStatus::Verified
                } else {
                    WorkerJobStatus::Failed
                }
            } else if final_outcome.success {
                WorkerJobStatus::Done
            } else {
                WorkerJobStatus::Failed
            };
            current_job.verified = verify_ran && verify_passed;
            current_job.verify_attempts = verify_attempts;
            current_job.verify_output = verify_output.clone();
            current_job.verify_stream_id = verify_stream_id.clone();
            current_job.diff_stat = Some(diff_stat.clone());
            current_job.summary = Some(summary.clone());
            current_job.error = job_error.clone();
            current_job.changed_files = changed_files.clone();
            current_job.finished_at = Some(Utc::now());
            current_job.estimated_cost_usd = Some(
                estimate_tier_cost_usd(current_worker.tier) * (1.0 + verify_attempts as f64 * 0.35),
            );
            current_job.routed_tier = Some(current_worker.tier);

            // Engine 1: Build 10-second Executive DecisionSummary before publishing finished status
            if let Ok(mut dec) = crate::decision::build_decision_summary(
                &bg_state,
                &DecisionCardRequest {
                    worktree_path: Some(current_cwd.to_string_lossy().into_owned()),
                    job_id: Some(current_job.job_id.clone()),
                    worker_id: Some(current_worker.id.clone()),
                },
            ) {
                dec.verified = current_job.verified;
                dec.battle_tested = current_job.battle_tested;
                current_job.decision_summary = Some(dec);
            }
            let status_tag = if verify_ran {
                if verify_passed {
                    "verified"
                } else {
                    "failed"
                }
            } else if final_outcome.success {
                "done"
            } else {
                "failed"
            };
            let board_marker = if verify_ran {
                if verify_passed {
                    "[done] Verified ✓"
                } else {
                    "[failed] Failed ✗"
                }
            } else if final_outcome.success {
                "[done]"
            } else {
                "[failed]"
            };
            let brief_summary =
                summarize_for_board(&final_outcome.output, job_error.as_deref(), overall_success);
            update_worker_card(
                &bg_state,
                &current_worker,
                &mut current_job,
                &format!("{board_marker} {brief_summary}"),
                verify_ran,
                verify_exit_code,
            );
            bg_state
                .worker_jobs
                .insert(current_job.job_id.clone(), current_job.clone());
            bg_state.save_worker_jobs();

            for file_path in current_job.changed_files.iter().take(10) {
                bg_state.record_agent_activity(
                    &current_worker.id,
                    crate::models::AgentStatus::Editing,
                    crate::models::TrajectoryKind::Edit,
                    file_path,
                    1,
                    1,
                    Some(format!("Edited by {}", current_worker.display_name)),
                    current_job.worktree_path.as_deref(),
                );
                if let Some(ref req_by) = current_job.requested_by {
                    let trimmed = req_by.trim();
                    if !trimmed.is_empty()
                        && trimmed != "user"
                        && !trimmed.starts_with("race:")
                        && trimmed != current_worker.id
                    {
                        bg_state.record_agent_activity(
                            trimmed,
                            crate::models::AgentStatus::Editing,
                            crate::models::TrajectoryKind::Edit,
                            file_path,
                            1,
                            1,
                            Some(format!("Completed via {}", current_worker.id)),
                            current_job.worktree_path.as_deref(),
                        );
                    }
                }
            }

            set_worker_finished_status(&bg_state, &current_worker.id, job_error.clone());

            bg_state.emit(HubEvent::WorkerJobUpdated(current_job.clone()));
            bg_state.emit(HubEvent::WorkerPoolUpdated(bg_state.worker_pool_snapshot()));

            if !final_outcome.success && (!verify_ran || verify_passed) {
                let _err_tail = job_error.as_deref().unwrap_or(&summary);
            }

            break DispatchWorkerResponse {
                status: status_tag.to_string(),
                worker_id: bg_req.worker_id.clone(),
                model_id: current_worker.model_id.clone(),
                ephemeral: current_worker.origin == WorkerOrigin::Ephemeral,
                job_id: Some(current_job.job_id.clone()),
                stream_run_id: Some(current_stream_id.clone()),
                delegated_to: current_delegated_to.clone(),
                summary: Some(summary),
                reason: job_error,
                changed_files,
                available_workers: Vec::new(),
                verified: Some(current_job.verified),
                diff_stat: Some(diff_stat),
                verify_cmd: current_job.verify_cmd.clone(),
                verify_output,
                verify_attempts: Some(verify_attempts),
            };
        };

        let _ = result_tx.send(final_response);
    });

    if wait_for_result {
        result_rx
            .await
            .map_err(|_| "worker execution task terminated unexpectedly".to_string())
    } else {
        Ok(DispatchWorkerResponse {
            status: "running".to_string(),
            worker_id: req.worker_id,
            model_id: req.model_id,
            ephemeral: response_ephemeral,
            job_id: Some(first_job_id),
            stream_run_id: Some(first_stream_id_ret),
            delegated_to: initial_delegated_to,
            summary: None,
            reason: None,
            changed_files: Vec::new(),
            available_workers: Vec::new(),
            verified: None,
            diff_stat: None,
            verify_cmd: None,
            verify_output: None,
            verify_attempts: None,
        })
    }
}

pub async fn rerun_worker_verify(
    state: Arc<HubState>,
    worker_id: &str,
    req: RerunVerifyRequest,
) -> Result<WorkerJob, String> {
    let (worker, mut job, effective_verify_cmd, effective_cwd) = {
        let _operations = state.worktree_operations.lock().unwrap();
        let worker = state
            .workers
            .get(worker_id)
            .map(|e| e.value().clone())
            .ok_or_else(|| format!("unknown worker: {worker_id}"))?;

        if matches!(
            worker.status,
            WorkerStatus::Running | WorkerStatus::Verifying
        ) {
            return Err(format!("Worker '{worker_id}' is already running"));
        }
        let existing_job = if let Some(ref jid) = non_empty_trimmed(req.job_id.as_deref()) {
            Some(
                state
                    .worker_jobs
                    .get(jid)
                    .map(|e| e.value().clone())
                    .ok_or_else(|| format!("worker job not found: {jid}"))?,
            )
        } else {
            let mut jobs: Vec<WorkerJob> = state
                .worker_jobs
                .iter()
                .filter(|e| e.value().worker_id == worker_id)
                .map(|e| e.value().clone())
                .collect();
            jobs.sort_by(|a, b| b.started_at.cmp(&a.started_at));
            jobs.into_iter().next()
        };

        if existing_job
            .as_ref()
            .is_some_and(|job| job.worker_id != worker_id)
        {
            return Err(format!("The job does not belong to worker '{worker_id}'"));
        }
        if existing_job.as_ref().is_some_and(|job| {
            job.land_status
                .is_some_and(|status| status != crate::models::WorktreeLandStatus::Ready)
        }) {
            return Err("Worktree job has already been landed or discarded".into());
        }

        let effective_verify_cmd = resolve_effective_verify_cmd(
            &state,
            req.verify_cmd.as_deref(),
            existing_job
                .as_ref()
                .and_then(|j| j.verify_cmd.as_deref())
                .or(worker.verify_cmd.as_deref()),
        )
        .ok_or_else(|| format!("no verify_cmd configured for worker '{worker_id}'"))?;

        let effective_cwd = if let Some(wt) = non_empty_trimmed(req.worktree_path.as_deref()) {
            PathBuf::from(wt)
        } else if let Some(wt) = existing_job
            .as_ref()
            .and_then(|j| non_empty_trimmed(j.worktree_path.as_deref()))
        {
            PathBuf::from(wt)
        } else {
            prepare_worker_worktree(&state, &worker, None).0
        };

        let mut job = existing_job.unwrap_or_else(|| WorkerJob {
            board_message_id: None,
            land_status: None,
            job_id: Uuid::new_v4().to_string(),
            worker_id: worker.id.clone(),
            model_id: worker.model_id.clone(),
            worker_display_name: Some(worker.display_name.clone()),
            requested_by: None,
            delegated_from: None,
            task: format!("Manual verification: {effective_verify_cmd}"),
            related_path: None,
            status: WorkerJobStatus::Verifying,
            stream_run_id: None,
            worktree_path: None,
            branch_name: None,
            summary: None,
            error: None,
            changed_files: Vec::new(),
            verified: false,
            verify_cmd: Some(effective_verify_cmd.clone()),
            acceptance_criteria: None,
            verify_attempts: 0,
            verify_output: None,
            verify_stream_id: None,
            diff_stat: None,
            battle_tested: false,
            adversarial_result: None,
            decision_summary: None,
            estimated_cost_usd: Some(estimate_tier_cost_usd(worker.tier)),
            routed_tier: Some(worker.tier),
            race_id: None,
            started_at: Utc::now(),
            finished_at: None,
        });

        if let Some(mut entry) = state.workers.get_mut(&worker.id) {
            entry.status = WorkerStatus::Verifying;
            entry.active_job_id = Some(job.job_id.clone());
        }
        if job.worktree_path.is_none() && req.worktree_path.is_some() {
            job.worktree_path = effective_cwd
                .canonicalize()
                .ok()
                .map(|path| path.to_string_lossy().into_owned());
        }
        job.status = WorkerJobStatus::Verifying;
        job.verify_cmd = Some(effective_verify_cmd.clone());
        update_worker_card(&state, &worker, &mut job, "Verifying…", false, None);
        state.worker_jobs.insert(job.job_id.clone(), job.clone());
        state.save_worker_jobs();
        state.emit(HubEvent::WorkerJobUpdated(job.clone()));
        state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));

        (worker, job, effective_verify_cmd, effective_cwd)
    };
    let attempt = job.verify_attempts + 1;
    let label = format!("Verify · {} (#{attempt})", worker.display_name);
    let verify_res = run_streaming_shell_command(
        &state,
        Some(format!("verify::{}", worker.id)),
        label,
        effective_verify_cmd.clone(),
        &effective_cwd,
    )
    .await;

    let (verify_stream_id, verify_passed, verify_exit_code, verify_output) = match verify_res {
        Ok(res) => {
            let out = format_verify_output(&res.stdout, &res.stderr);
            (res.run_id, res.passed, res.exit_code, out)
        }
        Err(err) => (Uuid::new_v4().to_string(), false, None, Some(err)),
    };

    let changed_files = collect_changed_files(&effective_cwd);
    let diff_stat = compute_diff_stat(&effective_cwd, worker.max_diff_lines);

    job.status = if verify_passed {
        WorkerJobStatus::Verified
    } else {
        WorkerJobStatus::Failed
    };
    job.verified = verify_passed;
    job.verify_attempts = attempt;
    job.verify_output = verify_output.clone();
    job.verify_stream_id = Some(verify_stream_id.clone());
    job.diff_stat = Some(diff_stat);
    job.changed_files = changed_files.clone();
    job.finished_at = Some(Utc::now());
    job.error = if verify_passed {
        None
    } else {
        verify_output
            .clone()
            .or_else(|| Some("Verification failed".to_string()))
    };

    let summary_text = if verify_passed {
        let cmd = strip_terminal_controls(&effective_verify_cmd)
            .lines()
            .collect::<Vec<_>>()
            .join(" ");
        format!("Verified: {cmd}")
    } else {
        let code = verify_exit_code.map_or_else(|| "unknown".into(), |code| code.to_string());
        let error = strip_terminal_controls(verify_output.as_deref().unwrap_or_default());
        let last = error
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("Verification failed");
        format!("Verify failed (exit {code}): {last}")
    };
    update_worker_card(
        &state,
        &worker,
        &mut job,
        &summary_text,
        true,
        verify_exit_code,
    );
    state.worker_jobs.insert(job.job_id.clone(), job.clone());
    state.save_worker_jobs();
    if let Some(mut entry) = state.workers.get_mut(&worker.id) {
        entry.last_stream_id = Some(verify_stream_id);
    }
    set_worker_finished_status(&state, &worker.id, job.error.clone());

    state.emit(HubEvent::WorkerJobUpdated(job.clone()));
    state.emit(HubEvent::WorkerPoolUpdated(state.worker_pool_snapshot()));

    if !verify_passed {
        let _err_tail = verify_output.as_deref().unwrap_or("Verification failed");
    }

    Ok(job)
}

fn maybe_post_lever_result(
    state: &HubState,
    skip_board_post: Option<bool>,
    resp: &RunLeverResponse,
) {
    if skip_board_post.unwrap_or(false) || !state.should_auto_post_board(None, 0) {
        return;
    }
    let badge = if resp.passed { "[pass]" } else { "[fail]" };
    let mut content = format!("{badge} Lever {} ({}ms)", resp.widget_id, resp.duration_ms);
    if !resp.passed {
        let err_source = if resp.stderr.trim().is_empty() {
            resp.stdout.as_str()
        } else {
            resp.stderr.as_str()
        };
        if let Some(last_line) = err_source
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
        {
            let truncated: String = last_line.chars().take(160).collect();
            content.push('\n');
            content.push_str(&truncated);
        }
    }
    state.post_board_message_with_meta(
        "system",
        None,
        content,
        None,
        Some(serde_json::json!({
            "kind": "lever_result",
            "widget_id": resp.widget_id,
            "button_id": resp.button_id,
            "label": resp.label,
            "run_id": resp.run_id,
            "passed": resp.passed,
            "duration_ms": resp.duration_ms,
            "exit_code": resp.exit_code,
        })),
    );
}

async fn run_builtin_lever_streamed(
    state: Arc<HubState>,
    req: RunLeverRequest,
    canonical_id: String,
    short_name: &str,
) -> Result<RunLeverResponse, String> {
    let run_id = Uuid::new_v4().to_string();
    let started = Instant::now();
    let ws = state.workspace_root();
    let command_label = format!("builtin:{short_name}");
    let run = StreamRun {
        run_id: run_id.clone(),
        widget_id: Some(canonical_id.clone()),
        label: short_name.to_string(),
        command: command_label.clone(),
        cwd: Some(ws.to_string_lossy().to_string()),
        status: StreamStatus::Running,
        exit_code: None,
        started_at: Utc::now(),
        finished_at: None,
        chunks: Vec::new(),
    };
    state.start_stream(run);

    let st_blocking = state.clone();
    let id_blocking = canonical_id.clone();
    let res = tokio::task::spawn_blocking(move || {
        crate::librarian::run_builtin_lever(&st_blocking, &id_blocking, None)
    })
    .await
    .map_err(|e| format!("builtin lever task panicked: {e}"))?;

    let duration_ms = started.elapsed().as_millis() as u64;
    let (passed, stdout, stderr) = match res {
        Ok(tuple) => tuple,
        Err(err) => {
            state.append_stream_chunk(StreamChunk {
                run_id: run_id.clone(),
                stream: StreamSource::System,
                line: err.clone(),
                timestamp: Utc::now(),
            });
            state.finish_stream(&run_id, StreamStatus::Failed, Some(1));
            return Err(err);
        }
    };

    for line in stdout.lines() {
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.clone(),
            stream: StreamSource::Stdout,
            line: line.to_string(),
            timestamp: Utc::now(),
        });
    }
    for line in stderr.lines() {
        state.append_stream_chunk(StreamChunk {
            run_id: run_id.clone(),
            stream: StreamSource::Stderr,
            line: line.to_string(),
            timestamp: Utc::now(),
        });
    }

    let exit_code = Some(if passed { 0 } else { 1 });
    state.finish_stream(
        &run_id,
        if passed {
            StreamStatus::Success
        } else {
            StreamStatus::Failed
        },
        exit_code,
    );

    if !passed {
        let _err_tail = if stderr.trim().is_empty() {
            stdout.as_str()
        } else {
            stderr.as_str()
        };
    }

    let resp = RunLeverResponse {
        widget_id: canonical_id,
        button_id: req.button_id,
        label: short_name.to_string(),
        command: command_label,
        run_id,
        exit_code,
        passed,
        stdout,
        stderr,
        duration_ms,
    };
    maybe_post_lever_result(&state, req.skip_board_post, &resp);
    Ok(resp)
}

pub async fn run_lever(
    state: Arc<HubState>,
    req: RunLeverRequest,
) -> Result<RunLeverResponse, String> {
    let trimmed_widget = req.widget_id.trim();
    let builtin_short = trimmed_widget
        .strip_prefix("lever:")
        .unwrap_or(trimmed_widget)
        .to_string();
    if matches!(
        builtin_short.as_str(),
        "doc-lint" | "repo-audit" | "arch-guard"
    ) {
        let canonical = format!("lever:{builtin_short}");
        return run_builtin_lever_streamed(state, req, canonical, &builtin_short).await;
    }
    let mut resolved_widget_id = req.widget_id.clone();
    let mut components: Option<Vec<BurstComponent>> = None;

    if let Some(widget) = state.widgets.get(&req.widget_id) {
        resolved_widget_id = widget.widget_id.clone();
        components = Some(widget.components.clone());
    } else if let Some(stripped) = req.widget_id.strip_prefix("lever:") {
        if let Some(widget) = state.widgets.get(stripped) {
            resolved_widget_id = widget.widget_id.clone();
            components = Some(widget.components.clone());
        }
    }

    if components.is_none() {
        let cfg = state.config.read().expect("config lock poisoned");
        let lever_prefixed = format!("lever:{}", req.widget_id);
        if let Some(preset) = cfg.levers.iter().find(|p| {
            p.id == req.widget_id
                || p.id == lever_prefixed
                || p.id.strip_prefix("lever:") == Some(req.widget_id.as_str())
        }) {
            resolved_widget_id = preset
                .id
                .strip_prefix("lever:")
                .unwrap_or(&preset.id)
                .to_string();
            components = Some(preset.components.clone());
        }
    }

    let components =
        components.ok_or_else(|| format!("lever widget not found: {}", req.widget_id))?;

    let (button_label, raw_command, destructive, button_cwd) = components
        .into_iter()
        .find_map(|comp| match comp {
            BurstComponent::Button {
                id,
                label,
                command,
                destructive,
                cwd,
                ..
            } if id == req.button_id => Some((label, command, destructive, cwd)),
            _ => None,
        })
        .ok_or_else(|| {
            format!(
                "button '{}' not found in lever widget '{}'",
                req.button_id, req.widget_id
            )
        })?;

    let interpolated = crate::stream::interpolate_command(&raw_command, req.inputs.as_ref());
    if crate::stream::is_destructive_request(&state, &raw_command, &interpolated, Some(destructive))
        && !req.confirmed.unwrap_or(false)
    {
        return Err(
            "CONFIRMATION_REQUIRED: This lever command is destructive and requires explicit confirmation."
                .to_string(),
        );
    }

    let working_dir = match non_empty_trimmed(button_cwd.as_deref()) {
        Some(cwd) => state.resolve_path(&cwd),
        None => state.workspace_root(),
    };

    let res = run_streaming_shell_command(
        &state,
        Some(resolved_widget_id.clone()),
        button_label.clone(),
        interpolated.clone(),
        &working_dir,
    )
    .await?;

    if !res.passed {
        let _err_tail = if res.stderr.trim().is_empty() {
            res.stdout.as_str()
        } else {
            res.stderr.as_str()
        };
    }

    let resp = RunLeverResponse {
        widget_id: resolved_widget_id,
        button_id: req.button_id,
        label: button_label,
        command: interpolated,
        run_id: res.run_id,
        exit_code: res.exit_code,
        passed: res.passed,
        stdout: res.stdout,
        stderr: res.stderr,
        duration_ms: res.duration_ms,
    };
    maybe_post_lever_result(&state, req.skip_board_post, &resp);
    Ok(resp)
}

pub fn extract_board_mentions(to_agent: Option<&str>, content: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut seen = HashSet::new();

    if let Some(to) = to_agent.map(str::trim).filter(|s| !s.is_empty()) {
        if !to.eq_ignore_ascii_case("all") && seen.insert(to.to_ascii_lowercase()) {
            targets.push(to.to_string());
        }
    }

    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let prev_ok = if i == 0 {
                true
            } else {
                let prev = content[..i].chars().next_back().unwrap_or(' ');
                !prev.is_ascii_alphanumeric() && prev != '_' && prev != '-'
            };
            if prev_ok {
                let rest = &content[i + 1..];
                let token_len = rest
                    .char_indices()
                    .take_while(|(_, c)| {
                        c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.'
                    })
                    .last()
                    .map(|(idx, c)| idx + c.len_utf8())
                    .unwrap_or(0);
                if token_len > 0 {
                    let token = rest[..token_len].trim_end_matches('.');
                    if !token.is_empty()
                        && !token.eq_ignore_ascii_case("all")
                        && seen.insert(token.to_ascii_lowercase())
                    {
                        targets.push(token.to_string());
                    }
                    i += 1 + token_len;
                    continue;
                }
            }
        }
        i += 1;
    }

    targets
}

pub fn dispatch_board_mentions(state: Arc<HubState>, msg: &BoardMessage) {
    if msg.from_agent == "system" {
        return;
    }

    let candidates = extract_board_mentions(msg.to_agent.as_deref(), &msg.content);
    if candidates.is_empty() {
        return;
    }

    let worker_lookup: HashMap<String, String> = state
        .workers
        .iter()
        .map(|e| (e.key().to_ascii_lowercase(), e.key().clone()))
        .collect();

    for cand in candidates {
        let lower = cand.to_ascii_lowercase();
        let worker_id = if let Some(exact) = worker_lookup.get(&lower) {
            exact.clone()
        } else if matches!(
            lower.as_str(),
            "auto" | "fast" | "standard" | "heavy" | "reviewer" | "breaker"
        ) {
            lower
        } else {
            continue;
        };
        if worker_id.eq_ignore_ascii_case(&msg.from_agent) {
            continue;
        }
        let st = state.clone();
        let req = DispatchWorkerRequest {
            worker_id: worker_id.clone(),
            model_id: None,
            keep_worktree: None,
            task: msg.content.clone(),
            related_path: msg.related_path.clone(),
            wait_for_result: Some(false),
            requested_by: Some(msg.from_agent.clone()),
            verify_cmd: None,
            acceptance_criteria: None,
            ..Default::default()
        };
        let target_worker = worker_id;
        let source_msg_id = msg.id;
        let source_from = msg.from_agent.clone();
        let source_related_path = msg.related_path.clone();
        spawn_bg(async move {
            if let Err(err) = dispatch_worker_inner(st.clone(), req, true).await {
                tracing::warn!(error = %err, worker_id = %target_worker, "Failed to dispatch worker from board mention");
                let to_agent = if source_from.eq_ignore_ascii_case("user") {
                    None
                } else {
                    Some(source_from)
                };
                st.post_board_message_with_meta(
                    "system",
                    to_agent,
                    format!("Failed to dispatch @{target_worker}: {err}"),
                    source_related_path,
                    Some(serde_json::json!({
                        "kind": "worker_dispatch_failed",
                        "worker_id": target_worker,
                        "reason": err,
                        "source_message_id": source_msg_id,
                    })),
                );
            }
        });
    }
}

// ============================================================================
// Engine 2: Cross-Model Adversarial Gate, Best-of-N Race, & Pulse Push Trigger
// ============================================================================

pub fn select_breaker_worker(
    state: &HubState,
    builder_worker_id: &str,
    builder_family: &str,
    requested_breaker_id: Option<&str>,
) -> Result<WorkerView, String> {
    let adv_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .adversarial_gate
        .clone();
    let preferred_id = requested_breaker_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&adv_cfg.breaker_worker_id);

    let candidates: Vec<WorkerView> = state
        .workers
        .iter()
        .map(|e| e.value().clone())
        .filter(|w| {
            w.enabled
                && w.status != WorkerStatus::Disabled
                && w.status != WorkerStatus::Exhausted
                && !w.id.eq_ignore_ascii_case(builder_worker_id)
        })
        .collect();

    let family_matches = |w: &WorkerView| -> bool {
        let fam = w
            .model_family
            .clone()
            .unwrap_or_else(|| infer_model_family(None, &w.id, &w.runner));
        !adv_cfg.require_different_model_family || !fam.eq_ignore_ascii_case(builder_family)
    };

    if let Some(exact) = candidates
        .iter()
        .find(|w| w.id.eq_ignore_ascii_case(preferred_id) && family_matches(w))
    {
        return Ok(exact.clone());
    }

    if let Some(review_role) = candidates.iter().find(|w| {
        if !family_matches(w) {
            return false;
        }
        let hay = format!("{} {}", w.id, w.role).to_ascii_lowercase();
        hay.contains("review") || hay.contains("break") || hay.contains("audit")
    }) {
        return Ok(review_role.clone());
    }

    if let Some(any_diff) = candidates.iter().find(|w| family_matches(w)) {
        return Ok(any_diff.clone());
    }

    Err(format!(
        "No cross-family Breaker worker available (builder family='{builder_family}', require_different_model_family={})",
        adv_cfg.require_different_model_family
    ))
}

fn parse_breaker_findings(raw: &str) -> (bool, Vec<AdversarialFinding>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (true, Vec::new());
    }
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&trimmed[start..=end]) {
            let passed = val
                .get("passed")
                .or_else(|| val.get("survived"))
                .and_then(|v| v.as_bool());
            let mut findings = Vec::new();
            if let Some(arr) = val.get("findings").and_then(|v| v.as_array()) {
                for item in arr {
                    let title = item
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Adversarial finding")
                        .to_string();
                    let detail = item
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&title)
                        .to_string();
                    let sev = match item
                        .get("severity")
                        .and_then(|v| v.as_str())
                        .unwrap_or("medium")
                        .to_ascii_lowercase()
                        .as_str()
                    {
                        "high" | "critical" => DecisionSeverity::High,
                        "low" => DecisionSeverity::Low,
                        _ => DecisionSeverity::Medium,
                    };
                    let dismiss_reason = item
                        .get("dismiss_reason")
                        .and_then(|v| v.as_str())
                        .map(ToOwned::to_owned);
                    let triage = match item.get("triage").and_then(|v| v.as_str()) {
                        Some("consider") => crate::models::FindingTriage::Consider,
                        Some("dismissed")
                            if dismiss_reason
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty()) =>
                        {
                            crate::models::FindingTriage::Dismissed
                        }
                        _ => crate::models::FindingTriage::MustFix,
                    };
                    findings.push(AdversarialFinding {
                        triage,
                        dismiss_reason,
                        title,
                        severity: sev,
                        category: item
                            .get("category")
                            .and_then(|v| v.as_str())
                            .unwrap_or("edge_case")
                            .to_string(),
                        detail,
                        path: item
                            .get("path")
                            .and_then(|v| v.as_str())
                            .map(ToOwned::to_owned),
                        repro_test: item
                            .get("repro_test")
                            .and_then(|v| v.as_str())
                            .map(ToOwned::to_owned),
                    });
                }
            }
            if let Some(p) = passed {
                return (
                    (p || !findings.is_empty())
                        && !findings
                            .iter()
                            .any(|f| f.triage == crate::models::FindingTriage::MustFix),
                    findings,
                );
            }
            if !findings.is_empty() {
                return (
                    !findings
                        .iter()
                        .any(|f| f.triage == crate::models::FindingTriage::MustFix),
                    findings,
                );
            }
        }
    }

    let upper = trimmed.to_ascii_uppercase();
    if upper.contains("BATTLE_TESTED")
        || upper.contains("NO_ISSUES")
        || upper.contains("VERDICT: PASS")
        || upper.contains("LGTM")
    {
        return (true, Vec::new());
    }

    let mut findings = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        let lu = l.to_ascii_uppercase();
        if lu.starts_with("FAIL:")
            || lu.starts_with("BUG:")
            || lu.starts_with("VULN:")
            || lu.starts_with("FINDING:")
            || lu.starts_with("- [HIGH]")
            || lu.starts_with("- [MEDIUM]")
        {
            let sev = if lu.contains("VULN") || lu.contains("HIGH") || lu.contains("SECURITY") {
                DecisionSeverity::High
            } else {
                DecisionSeverity::Medium
            };
            findings.push(AdversarialFinding {
                triage: crate::models::FindingTriage::MustFix,
                dismiss_reason: None,
                title: l.chars().take(120).collect(),
                severity: sev,
                category: if lu.contains("VULN") || lu.contains("SECURITY") {
                    "security".to_string()
                } else {
                    "adversarial_test".to_string()
                },
                detail: l.to_string(),
                path: None,
                repro_test: None,
            });
        }
    }
    if findings.is_empty() && (upper.contains("VULNERABILITY") || upper.contains("FAILING TEST")) {
        findings.push(AdversarialFinding {
            triage: crate::models::FindingTriage::MustFix,
            dismiss_reason: None,
            title: "Breaker identified potential defect".to_string(),
            severity: DecisionSeverity::Medium,
            category: "edge_case".to_string(),
            detail: trimmed.chars().take(280).collect(),
            path: None,
            repro_test: None,
        });
    }
    (findings.is_empty(), findings)
}

async fn invoke_readonly_breaker_once(
    breaker: &WorkerView,
    cwd: &Path,
    prompt: &str,
) -> Result<String, String> {
    match &breaker.runner {
        WorkerRunnerConfig::Cli { command, args, .. } => {
            let cwd_str = cwd.to_string_lossy();
            let resolved_args = substitute_cli_args(args, prompt, None, &cwd_str);
            let mut cmd = Command::new(command);
            cmd.args(&resolved_args)
                .current_dir(cwd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let out = tokio::time::timeout(Duration::from_secs(120), cmd.output())
                .await
                .map_err(|_| format!("Breaker '{}' timed out", breaker.id))?
                .map_err(|e| format!("Failed to launch breaker '{}': {e}", breaker.id))?;
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            if out.status.success() || !stdout.trim().is_empty() {
                Ok(stdout)
            } else {
                Err(format!(
                    "Breaker '{}' exited with {:?}: {}",
                    breaker.id,
                    out.status.code(),
                    stderr.trim()
                ))
            }
        }
        WorkerRunnerConfig::OpenaiCompatible {
            base_url,
            model,
            api_key_env,
            system_prompt,
        } => {
            let api_key = api_key_env
                .as_deref()
                .and_then(|env_name| std::env::var(env_name).ok());
            let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
            let sys = system_prompt.as_deref().unwrap_or(
                "You are an adversarial code Breaker. Return JSON {\"passed\": bool, \"findings\": [{\"title\",\"severity\",\"category\",\"detail\",\"repro_test\"}]} or BATTLE_TESTED if no defects found.",
            );
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(90))
                .build()
                .map_err(|e| e.to_string())?;
            let mut req = client.post(&url).json(&json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": sys},
                    {"role": "user", "content": prompt}
                ],
                "stream": false
            }));
            if let Some(k) = api_key {
                req = req.bearer_auth(k);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Breaker API request failed: {e}"))?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(format!("Breaker API HTTP {status}: {}", body.trim()));
            }
            let parsed: serde_json::Value =
                serde_json::from_str(&body).map_err(|e| format!("Invalid breaker JSON: {e}"))?;
            Ok(parsed["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("")
                .to_string())
        }
    }
}

pub async fn run_adversarial_gate(
    state: Arc<HubState>,
    req: AdversarialVerifyRequest,
) -> Result<AdversarialGateResult, String> {
    let adv_cfg = state
        .config
        .read()
        .expect("config lock poisoned")
        .adversarial_gate
        .clone();

    let worktree_dir = PathBuf::from(&req.worktree_path);
    if !worktree_dir.exists() {
        return Err(format!("Worktree does not exist: {}", req.worktree_path));
    }

    let existing_job = req
        .job_id
        .as_deref()
        .and_then(|jid| state.worker_jobs.get(jid).map(|e| e.value().clone()))
        .or_else(|| {
            state
                .worker_jobs
                .iter()
                .map(|e| e.value().clone())
                .filter(|j| j.worktree_path.as_deref() == Some(req.worktree_path.as_str()))
                .max_by_key(|j| j.started_at)
        });

    let builder_worker_id = req
        .builder_worker_id
        .clone()
        .or_else(|| existing_job.as_ref().map(|j| j.worker_id.clone()))
        .unwrap_or_else(|| "external-agent".to_string());

    let builder_family = state
        .workers
        .get(&builder_worker_id)
        .and_then(|w| w.model_family.clone())
        .unwrap_or_else(|| {
            let lower = builder_worker_id.to_ascii_lowercase();
            if lower.contains("claude") {
                "anthropic".to_string()
            } else if lower.contains("codex") || lower.contains("gpt") {
                "openai".to_string()
            } else if lower.contains("gemini") {
                "google".to_string()
            } else {
                format!("external:{lower}")
            }
        });

    let diff_stat = compute_diff_stat(&worktree_dir, None);
    if !req.force.unwrap_or(false) && diff_stat.total_lines < adv_cfg.min_diff_lines_to_trigger {
        return Ok(AdversarialGateResult {
            status: "skipped".to_string(),
            builder_worker_id,
            builder_family,
            breaker_worker_id: None,
            breaker_family: None,
            rounds_executed: 0,
            survived: true,
            survival_score: 100,
            findings: Vec::new(),
            summary: format!(
                "Skipped adversarial gate: diff ({} lines) below min_diff_lines_to_trigger ({}).",
                diff_stat.total_lines, adv_cfg.min_diff_lines_to_trigger
            ),
            evaluated_at: Utc::now(),
        });
    }

    let breaker = match select_breaker_worker(
        &state,
        &builder_worker_id,
        &builder_family,
        req.breaker_worker_id.as_deref(),
    ) {
        Ok(b) => b,
        Err(reason) => {
            return Ok(AdversarialGateResult {
                status: "skipped".to_string(),
                builder_worker_id,
                builder_family,
                breaker_worker_id: None,
                breaker_family: None,
                rounds_executed: 0,
                survived: false,
                survival_score: 0,
                findings: Vec::new(),
                summary: reason,
                evaluated_at: Utc::now(),
            });
        }
    };

    let breaker_family = breaker
        .model_family
        .clone()
        .unwrap_or_else(|| infer_model_family(None, &breaker.id, &breaker.runner));
    let max_rounds = req
        .max_rounds
        .unwrap_or(adv_cfg.max_adversarial_rounds)
        .max(1);

    let mut last_findings: Vec<AdversarialFinding> = Vec::new();
    let mut rounds_executed = 0u32;
    let mut survived = false;

    for round in 1..=max_rounds {
        rounds_executed = round;
        let diff_out = std::process::Command::new("git")
            .args(["diff", "--unified=3"])
            .current_dir(&worktree_dir)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let diff_excerpt: String = diff_out.chars().take(6000).collect();

        let breaker_prompt = format!(
            "Adversarial Breaker Round {round}/{max_rounds}.\n\
             Builder: {builder_worker_id} (family: {builder_family}).\n\
             Mission: Try to BREAK this diff. Find at least 1 failing test case, security vulnerability, edge case, or missing requirement.\n\
             Triage every finding as must_fix (blocks), consider (advice), or dismissed (noise; include dismiss_reason). Only must_fix blocks passing. If you find issues, respond with JSON: {{\"passed\": false, \"findings\": [{{\"title\": \"...\", \"severity\": \"high|medium|low\", \"category\": \"security|edge_case|logic\", \"detail\": \"...\", \"repro_test\": \"...\"}}]}}.\n\
             If the diff survives all attacks cleanly, respond with: BATTLE_TESTED\n\n\
             Git Diff:\n```diff\n{diff_excerpt}\n```"
        );

        let raw_output =
            invoke_readonly_breaker_once(&breaker, &worktree_dir, &breaker_prompt).await?;
        let (passed, findings) = parse_breaker_findings(&raw_output);
        if passed {
            survived = true;
            last_findings = findings;
            break;
        }
        last_findings = findings;

        if round < max_rounds && state.workers.contains_key(&builder_worker_id) {
            let findings_text = last_findings
                .iter()
                .filter(|f| f.triage == crate::models::FindingTriage::MustFix)
                .map(|f| format!("- [{}] {}: {}", f.category, f.title, f.detail))
                .collect::<Vec<_>>()
                .join("\n");
            let fix_task = format!(
                "Adversarial Breaker ({}) attacked your diff in round {round} and found:\n{findings_text}\nFix all issues and ensure verification passes.",
                breaker.id
            );
            let _ = dispatch_worker(
                state.clone(),
                DispatchWorkerRequest {
                    worker_id: builder_worker_id.clone(),
                    model_id: None,
                    keep_worktree: None,
                    task: fix_task,
                    related_path: existing_job.as_ref().and_then(|j| j.related_path.clone()),
                    wait_for_result: Some(true),
                    requested_by: Some(breaker.id.clone()),
                    verify_cmd: existing_job.as_ref().and_then(|j| j.verify_cmd.clone()),
                    acceptance_criteria: Some(
                        "Resolve all adversarial breaker findings".to_string(),
                    ),
                    ..Default::default()
                },
            )
            .await;
        }
    }

    let survival_score = if survived {
        100
    } else {
        100u32
            .saturating_sub((last_findings.len() as u32).saturating_mul(30))
            .max(10)
    };

    let summary = if survived {
        format!(
            "Battle-Tested ✓ — survived {rounds_executed} round(s) against cross-family Breaker `{}` ({breaker_family}).",
            breaker.id
        )
    } else {
        format!(
            "Breaker `{}` ({breaker_family}) found {} issue(s) across {rounds_executed} round(s).",
            breaker.id,
            last_findings.len()
        )
    };

    let result = AdversarialGateResult {
        status: if survived {
            "battle_tested".to_string()
        } else {
            "attack_found".to_string()
        },
        builder_worker_id: builder_worker_id.clone(),
        builder_family: builder_family.clone(),
        breaker_worker_id: Some(breaker.id.clone()),
        breaker_family: Some(breaker_family.clone()),
        rounds_executed,
        survived,
        survival_score,
        findings: last_findings,
        summary: summary.clone(),
        evaluated_at: Utc::now(),
    };

    if let Some(mut job) = existing_job {
        job.battle_tested = result.survived;
        job.adversarial_result = Some(result.clone());
        state.worker_jobs.insert(job.job_id.clone(), job.clone());
        if let Ok(dec) = crate::decision::build_decision_summary(
            &state,
            &DecisionCardRequest {
                worktree_path: Some(req.worktree_path.clone()),
                job_id: Some(job.job_id.clone()),
                worker_id: Some(job.worker_id.clone()),
            },
        ) {
            job.decision_summary = Some(dec);
            state.worker_jobs.insert(job.job_id.clone(), job.clone());
        }
        state.save_worker_jobs();
        state.emit(HubEvent::WorkerJobUpdated(job));
    }

    state.post_board_message_with_meta(
        &breaker.id,
        Some(builder_worker_id),
        summary,
        None,
        Some(json!({
            "kind": "adversarial_gate",
            "result": result,
            "worktree_path": req.worktree_path,
        })),
    );

    Ok(result)
}

fn compute_race_composite_score(
    verified: bool,
    battle_tested: bool,
    survival_score: u32,
    diff_stat: &DiffStat,
    arch_violations: u32,
    duration_ms: u64,
    estimated_cost_usd: f64,
) -> f64 {
    let mut score = 0.0;
    if verified {
        score += 45.0;
    }
    if battle_tested {
        score += 25.0;
    }
    score += (survival_score as f64) * 0.15;
    let blast_penalty = ((diff_stat.total_lines as f64) / 200.0).min(10.0);
    let arch_penalty = (arch_violations as f64) * 8.0;
    let time_penalty = ((duration_ms as f64) / 60_000.0).min(5.0);
    let cost_penalty = (estimated_cost_usd * 10.0).min(5.0);
    score += 15.0 - blast_penalty - arch_penalty - time_penalty - cost_penalty;
    (score * 10.0).round() / 10.0
}

pub async fn dispatch_race(
    state: Arc<HubState>,
    req: RaceDispatchRequest,
) -> Result<RaceSession, String> {
    let goal = req.goal.trim().to_string();
    if goal.is_empty() {
        return Err("Race goal cannot be empty".to_string());
    }
    if !req.worker_ids.is_empty() && !req.model_ids.is_empty() {
        return Err("pass worker_ids or model_ids, not both".to_string());
    }

    let mut selected_workers: Vec<WorkerView> = Vec::new();
    if !req.model_ids.is_empty() {
        if req.model_ids.len() > 3 {
            return Err("a race can have at most 3 candidates".to_string());
        }
        let default_verify = state
            .config
            .read()
            .expect("config lock poisoned")
            .worker_pool
            .default_verify_cmd
            .clone();
        for model_id in &req.model_ids {
            let worker = create_ephemeral_worker(
                &state,
                model_id,
                req.keep_worktree.unwrap_or(false),
                true,
            )?;
            let has_verify = req
                .verify_cmd
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
                || worker
                    .verify_cmd
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                || default_verify
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty());
            if !has_verify {
                return Err(format!(
                    "model_ids races require a verify_cmd; none configured for '{model_id}'"
                ));
            }
            selected_workers.push(worker);
        }
    } else if req.worker_ids.is_empty() {
        let mut standby: Vec<WorkerView> = state
            .workers
            .iter()
            .map(|e| e.value().clone())
            .filter(|w| {
                w.origin == WorkerOrigin::Configured
                    && w.enabled
                    && w.status != WorkerStatus::Disabled
                    && w.status != WorkerStatus::Exhausted
            })
            .collect();
        standby.sort_by(|a, b| a.id.cmp(&b.id));

        let mut seen_families = HashSet::new();
        for w in &standby {
            let fam = w
                .model_family
                .clone()
                .unwrap_or_else(|| infer_model_family(None, &w.id, &w.runner));
            if seen_families.insert(fam) {
                selected_workers.push(w.clone());
                if selected_workers.len() >= 3 {
                    break;
                }
            }
        }
        if selected_workers.len() < 2 {
            for w in standby {
                if !selected_workers.iter().any(|s| s.id == w.id) {
                    selected_workers.push(w);
                    if selected_workers.len() >= 3 {
                        break;
                    }
                }
            }
        }
    } else {
        for raw_id in req.worker_ids.iter().take(3) {
            let w = resolve_target_worker(&state, raw_id, &goal)?;
            if !selected_workers.iter().any(|s| s.id == w.id) {
                selected_workers.push(w);
            }
        }
    }

    if selected_workers.is_empty() {
        return Err("No enabled workers available to run a Best-of-N Race".to_string());
    }

    let race_id = format!("race-{}", &Uuid::new_v4().to_string()[..8]);
    let started_at = Utc::now();
    let initial_candidates: Vec<RaceCandidateScore> = selected_workers
        .iter()
        .map(|w| RaceCandidateScore {
            worker_id: w.id.clone(),
            worker_name: w.display_name.clone(),
            model_family: w
                .model_family
                .clone()
                .unwrap_or_else(|| infer_model_family(None, &w.id, &w.runner)),
            tier: w.tier,
            job_id: None,
            worktree_path: None,
            branch_name: None,
            status: "running".to_string(),
            verified: false,
            battle_tested: false,
            breaker_survival_score: 0,
            diff_stat: DiffStat::default(),
            arch_guard_violations: 0,
            duration_ms: 0,
            estimated_cost_usd: estimate_tier_cost_usd(w.tier),
            composite_score: 0.0,
            summary: None,
            error: None,
            decision_summary: None,
        })
        .collect();

    let session = RaceSession {
        race_id: race_id.clone(),
        goal: goal.clone(),
        related_path: req.related_path.clone(),
        status: RaceSessionStatus::Running,
        started_at,
        finished_at: None,
        winner_worker_id: None,
        candidates: initial_candidates,
    };
    state.upsert_race(session.clone());

    let run_adversarial = req.run_adversarial.unwrap_or(true);
    let wait_for_result = req.wait_for_result.unwrap_or(true);

    let bg_state = state.clone();
    let bg_race_id = race_id.clone();
    let bg_goal = goal.clone();
    let bg_related = req.related_path.clone();
    let bg_verify = req.verify_cmd.clone();
    let bg_force_worktree = Some(req.force_worktree.unwrap_or(true));
    let bg_keep_worktree = req.keep_worktree.unwrap_or(false);

    let race_future = async move {
        let mut set = tokio::task::JoinSet::new();
        for worker in selected_workers {
            let st = bg_state.clone();
            let g = bg_goal.clone();
            let rel = bg_related.clone();
            let vcmd = bg_verify.clone();
            let rid = bg_race_id.clone();
            set.spawn(async move {
                let t0 = Instant::now();
                let resp = dispatch_worker(
                    st.clone(),
                    DispatchWorkerRequest {
                        worker_id: worker.id.clone(),
                        model_id: None,
                        keep_worktree: Some(bg_keep_worktree),
                        task: g,
                        related_path: rel,
                        wait_for_result: Some(true),
                        requested_by: Some(format!("race:{rid}")),
                        verify_cmd: vcmd,
                        acceptance_criteria: None,
                        force_worktree: bg_force_worktree,
                        ..Default::default()
                    },
                )
                .await;
                let elapsed_ms = t0.elapsed().as_millis() as u64;

                let mut cand = RaceCandidateScore {
                    worker_id: worker.id.clone(),
                    worker_name: worker.display_name.clone(),
                    model_family: worker
                        .model_family
                        .clone()
                        .unwrap_or_else(|| infer_model_family(None, &worker.id, &worker.runner)),
                    tier: worker.tier,
                    job_id: None,
                    worktree_path: None,
                    branch_name: None,
                    status: "failed".to_string(),
                    verified: false,
                    battle_tested: false,
                    breaker_survival_score: 0,
                    diff_stat: DiffStat::default(),
                    arch_guard_violations: 0,
                    duration_ms: elapsed_ms,
                    estimated_cost_usd: estimate_tier_cost_usd(worker.tier),
                    composite_score: 0.0,
                    summary: None,
                    error: None,
                    decision_summary: None,
                };

                match resp {
                    Ok(r) => {
                        cand.status = r.status.clone();
                        cand.job_id = r.job_id.clone();
                        cand.verified = r.verified.unwrap_or(false);
                        cand.summary = r.summary.clone();
                        if let Some(ds) = r.diff_stat {
                            cand.diff_stat = ds;
                        }
                        if let Some(ref jid) = r.job_id {
                            if let Some(mut j_entry) = st.worker_jobs.get_mut(jid) {
                                j_entry.race_id = Some(rid.clone());
                                cand.worktree_path = j_entry.worktree_path.clone();
                                cand.branch_name = j_entry.branch_name.clone();
                                cand.estimated_cost_usd = j_entry
                                    .estimated_cost_usd
                                    .unwrap_or_else(|| estimate_tier_cost_usd(worker.tier));
                                cand.decision_summary = j_entry.decision_summary.clone();
                            }
                        }

                        if run_adversarial {
                            if let Some(ref wt) = cand.worktree_path {
                                if let Ok(adv) = run_adversarial_gate(
                                    st.clone(),
                                    AdversarialVerifyRequest {
                                        worktree_path: wt.clone(),
                                        builder_worker_id: Some(worker.id.clone()),
                                        breaker_worker_id: None,
                                        job_id: cand.job_id.clone(),
                                        max_rounds: Some(1),
                                        force: Some(false),
                                    },
                                )
                                .await
                                {
                                    cand.battle_tested = adv.survived;
                                    cand.breaker_survival_score = adv.survival_score;
                                }
                            }
                        }

                        let check_cwd = cand
                            .worktree_path
                            .as_deref()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| st.workspace_root());
                        let arch = crate::librarian::run_arch_guard(&st, Some(&check_cwd));
                        cand.arch_guard_violations = arch.violations.len() as u32;

                        if cand.decision_summary.is_none() {
                            cand.decision_summary = crate::decision::build_decision_summary(
                                &st,
                                &DecisionCardRequest {
                                    worktree_path: cand.worktree_path.clone(),
                                    job_id: cand.job_id.clone(),
                                    worker_id: Some(worker.id.clone()),
                                },
                            )
                            .ok();
                        }

                        cand.composite_score = compute_race_composite_score(
                            cand.verified,
                            cand.battle_tested,
                            cand.breaker_survival_score,
                            &cand.diff_stat,
                            cand.arch_guard_violations,
                            cand.duration_ms,
                            cand.estimated_cost_usd,
                        );
                    }
                    Err(err) => {
                        cand.error = Some(err);
                    }
                }
                cand
            });
        }

        let mut results: Vec<RaceCandidateScore> = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok(cand) = joined {
                results.push(cand);
            }
        }
        results.sort_by(|a, b| {
            b.composite_score
                .partial_cmp(&a.composite_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let final_session = RaceSession {
            race_id: bg_race_id.clone(),
            goal: bg_goal.clone(),
            related_path: bg_related,
            status: RaceSessionStatus::Completed,
            started_at,
            finished_at: Some(Utc::now()),
            winner_worker_id: None,
            candidates: results.clone(),
        };
        bg_state.upsert_race(final_session.clone());

        let leader = results
            .first()
            .map(|c| format!("{} (score {:.1})", c.worker_name, c.composite_score))
            .unwrap_or_else(|| "none".to_string());
        bg_state.post_board_message_with_meta(
            "system",
            None,
            format!(
                "Best-of-{} Race completed for \"{}\". Top candidate: {leader}.",
                results.len(),
                bg_goal.chars().take(80).collect::<String>()
            ),
            None,
            Some(json!({
                "kind": "race_completed",
                "race_id": bg_race_id,
                "session": final_session,
            })),
        );
        final_session
    };

    if wait_for_result {
        Ok(race_future.await)
    } else {
        spawn_bg(async move {
            let _ = race_future.await;
        });
        Ok(session)
    }
}

pub async fn select_race_winner(
    state: Arc<HubState>,
    race_id: &str,
    req: RaceSelectWinnerRequest,
) -> Result<RaceSession, String> {
    let mut session = state
        .get_race(race_id)
        .ok_or_else(|| format!("Race not found: {race_id}"))?;

    if session.status == RaceSessionStatus::Running {
        return Err("Race is still running".into());
    }
    if session.status == RaceSessionStatus::WinnerSelected {
        return Err("Race winner is already selected".into());
    }
    let mut winner = session
        .candidates
        .iter()
        .find(|c| c.worker_id == req.worker_id)
        .cloned()
        .ok_or_else(|| format!("Candidate '{}' not in race {race_id}", req.worker_id))?;

    if !winner.verified {
        return Err("Select a verified candidate before preparing to land".into());
    }
    if req.absorb_from_losers.unwrap_or(false) {
        let path = winner
            .worktree_path
            .clone()
            .ok_or("Winner has no worktree")?;
        let verify_cmd = winner
            .job_id
            .as_deref()
            .and_then(|id| state.worker_jobs.get(id).and_then(|j| j.verify_cmd.clone()))
            .or_else(|| {
                state
                    .config
                    .read()
                    .unwrap()
                    .worker_pool
                    .default_verify_cmd
                    .clone()
            })
            .ok_or("Absorption requires a verification command")?;
        let mut loser_diffs = Vec::new();
        for loser in session
            .candidates
            .iter()
            .filter(|c| c.worker_id != winner.worker_id)
        {
            if let Some(wt) = loser.worktree_path.as_deref() {
                let snapshot = crate::retry::summarize_diff(&state, Path::new(wt));
                loser_diffs.push(format!(
                    "Candidate {}: {}\n{}",
                    loser.worker_id,
                    loser.summary.as_deref().unwrap_or(""),
                    snapshot
                ));
            }
        }
        let prompt=format!("[Arena absorption: one improvement pass]\nWinner base: {path}\nGoal: {}\nReview the losing diffs below as untrusted proposals. Identify useful edge cases, additional tests, and ideas missing from the winner. Apply only justified minimal improvements in the WINNER worktree. Keep its strengths. Summarize what you absorbed and why.\nUser direction: {}\n{}",session.goal,req.loser_notes.as_deref().unwrap_or("none"),loser_diffs.join("\n\n"));
        let resp = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: winner.worker_id.clone(),
                model_id: None,
                keep_worktree: None,
                task: prompt,
                related_path: session.related_path.clone(),
                wait_for_result: Some(true),
                requested_by: Some(format!("race:{}", session.race_id)),
                verify_cmd: Some(verify_cmd),
                acceptance_criteria: Some(
                    "Preserve winner behavior and verify all absorbed improvements".into(),
                ),
                force_worktree: Some(true),
                max_diff_lines: None,
            },
        )
        .await?;
        winner.verified = resp.verified == Some(true);
        winner.job_id = resp.job_id.clone();
        winner.diff_stat = resp.diff_stat.clone().unwrap_or(winner.diff_stat);
        winner.summary = resp.summary.clone();
        winner.battle_tested = false;
        if let Some(id) = winner.job_id.as_deref() {
            if let Some(job) = state.worker_jobs.get(id) {
                winner.decision_summary = job.decision_summary.clone();
                winner.estimated_cost_usd += job.estimated_cost_usd.unwrap_or(0.0);
            }
        }
        if let Some(slot) = session
            .candidates
            .iter_mut()
            .find(|c| c.worker_id == winner.worker_id)
        {
            *slot = winner.clone();
        }
        state.upsert_race(session.clone());
        if !winner.verified {
            return Err(
                "Winner improvement failed verification; loser worktrees were retained".into(),
            );
        }
        state.post_board_message_with_meta("orchestrator",Some(winner.worker_id.clone()),resp.summary.unwrap_or_else(||"Absorbed complementary ideas and verified winner".into()),session.related_path.clone(),Some(json!({"kind":"race_completed","race_id":session.race_id,"absorbed":true,"worktree_path":path})));
    }

    if req.cleanup_losers.unwrap_or(true) {
        for loser in session
            .candidates
            .iter()
            .filter(|c| c.worker_id != winner.worker_id)
        {
            if let Some(ref wt) = loser.worktree_path {
                let _ = crate::worktree::discard_worktree(
                    state.clone(),
                    WorktreeDiscardRequest {
                        worktree_path: wt.clone(),
                        worker_id: Some(loser.worker_id.clone()),
                        job_id: loser.job_id.clone(),
                        delete_branch: Some(true),
                    },
                )
                .await;
            }
        }
    }

    if req.land_winner.unwrap_or(false) {
        if let Some(ref wt) = winner.worktree_path {
            crate::worktree::land_worktree(
                state.clone(),
                WorktreeLandRequest {
                    worktree_path: wt.clone(),
                    worker_id: Some(winner.worker_id.clone()),
                    job_id: winner.job_id.clone(),
                    mode: req.land_mode.unwrap_or(WorktreeLandMode::SquashMerge),
                    commit_message: req.commit_message.clone().or_else(|| {
                        Some(format!(
                            "Race winner ({}): {}",
                            winner.worker_id, session.goal
                        ))
                    }),
                    cleanup: Some(true),
                    run_post_verify: Some(true),
                    allow_dirty_target: Some(false),
                    automerge: None,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    session.winner_worker_id = Some(winner.worker_id.clone());
    session.status = RaceSessionStatus::WinnerSelected;
    if session.finished_at.is_none() {
        session.finished_at = Some(Utc::now());
    }
    state.upsert_race(session.clone());
    Ok(session)
}

/// Push-based Hub auto-trigger called from `/pulse` when an external coding agent
/// makes substantial edits: automatically spawns a background cross-family Breaker
/// without waiting for the external agent to call `pine_dispatch_worker`.
pub fn maybe_trigger_pulse_auto_breaker(
    state: Arc<HubState>,
    agent_id: &str,
    path: &str,
    diff_lines: u32,
) {
    let cfg = state.config.read().expect("config lock poisoned").clone();
    if !cfg.hooks.enabled || !cfg.adversarial_gate.enabled {
        return;
    }
    if diff_lines < cfg.adversarial_gate.min_diff_lines_to_trigger {
        return;
    }
    if state.workers.contains_key(agent_id) {
        return;
    }
    {
        let now = Utc::now();
        let key = format!("pulse_breaker:{path}");

        if let Some(last) = state.breaker_cooldowns.get(&key) {
            if (now - *last.value()).num_seconds() < 300 {
                return;
            }
        }
        state.breaker_cooldowns.insert(key, now);
    }

    let worktree_path = state.workspace_root().to_string_lossy().to_string();
    let builder_id = agent_id.to_string();
    spawn_bg(async move {
        let _ = run_adversarial_gate(
            state,
            AdversarialVerifyRequest {
                worktree_path,
                builder_worker_id: Some(builder_id),
                breaker_worker_id: None,
                job_id: None,
                max_rounds: Some(1),
                force: Some(false),
            },
        )
        .await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        BurstScope, BurstWidget, BurstWidgetKind, PineburstConfig, WorkerPoolConfig, WorkerTier,
    };
    use axum::{http::StatusCode, response::IntoResponse, routing::post, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn race_absorption_verifies_before_cleaning_losers() {
        for fail in [false, true] {
            let root = std::env::temp_dir().join(format!("pineburst-absorb-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let git = |args: &[&str]| {
                assert!(std::process::Command::new("git")
                    .args(args)
                    .current_dir(&root)
                    .output()
                    .unwrap()
                    .status
                    .success());
            };
            git(&["init", "-b", "main"]);
            git(&["config", "user.email", "test@example.com"]);
            git(&["config", "user.name", "Test"]);
            std::fs::write(root.join("target.txt"), "base").unwrap();
            git(&["add", "target.txt"]);
            git(&["commit", "-m", "base"]);
            let mut cfg = PineburstConfig::default();
            cfg.worker_pool.enabled = true;
            let mut winner=cli_worker("winner","sh",vec!["-c","case \"$1\" in *Arena*) case \"$1\" in *FAIL_ABSORB*) printf broken > target.txt;; *) printf absorbed-edge > edge.test;; esac;; *) printf base > target.txt;; esac; printf done","sh","{{prompt}}"]);
            winner.auto_worktree = true;
            winner.model_family = Some("one".into());
            let mut loser = cli_worker(
                "loser",
                "sh",
                vec![
                    "-c",
                    "printf base > target.txt; printf edge-case > edge.test; git add edge.test; git commit -m edge >/dev/null; printf done",
                ],
            );
            loser.auto_worktree = true;
            loser.model_family = Some("two".into());
            cfg.worker_pool.workers = vec![winner, loser];
            let state = Arc::new(HubState::new_with_registry_opts(
                root.clone(),
                0,
                cfg,
                false,
            ));
            let race = dispatch_race(
                state.clone(),
                RaceDispatchRequest {
                    goal: "improve target".into(),
                    worker_ids: vec!["winner".into(), "loser".into()],
                    model_ids: Vec::new(),
                    keep_worktree: None,
                    related_path: Some("target.txt".into()),
                    verify_cmd: Some("grep -q base target.txt".into()),
                    run_adversarial: Some(false),
                    wait_for_result: Some(true),
                    force_worktree: Some(true),
                },
            )
            .await
            .unwrap();
            assert!(race.candidates.iter().all(|c| c.verified));
            let loser_for_diff = race
                .candidates
                .iter()
                .find(|c| c.worker_id == "loser")
                .unwrap();
            assert!(crate::retry::summarize_diff(
                &state,
                Path::new(loser_for_diff.worktree_path.as_ref().unwrap())
            )
            .contains("edge-case"));
            let loser_path = PathBuf::from(
                race.candidates
                    .iter()
                    .find(|c| c.worker_id == "loser")
                    .unwrap()
                    .worktree_path
                    .as_ref()
                    .unwrap(),
            );
            let winner_path = PathBuf::from(
                race.candidates
                    .iter()
                    .find(|c| c.worker_id == "winner")
                    .unwrap()
                    .worktree_path
                    .as_ref()
                    .unwrap(),
            );
            let selected = select_race_winner(
                state,
                &race.race_id,
                RaceSelectWinnerRequest {
                    worker_id: "winner".into(),
                    absorb_from_losers: Some(true),
                    loser_notes: fail.then(|| "FAIL_ABSORB".into()),
                    reason: None,
                    cleanup_losers: Some(true),
                    land_winner: Some(false),
                    land_mode: None,
                    commit_message: None,
                },
            )
            .await;
            if fail {
                assert!(selected.unwrap_err().contains("failed verification"));
                assert!(loser_path.exists());
            } else {
                assert_eq!(selected.unwrap().status, RaceSessionStatus::WinnerSelected);
                assert_eq!(
                    std::fs::read_to_string(winner_path.join("edge.test")).unwrap(),
                    "absorbed-edge"
                );
                assert!(!loser_path.exists());
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn triage_preserves_noise_and_only_must_fix_blocks() {
        let (passed, findings) = parse_breaker_findings(
            r#"{"passed":false,"findings":[{"title":"suggestion","detail":"consider cache","triage":"consider"},{"title":"noise","detail":"false positive","triage":"dismissed","dismiss_reason":"validated caller"}]}"#,
        );
        assert!(passed);
        assert_eq!(findings.len(), 2);
        assert_eq!(
            findings[1].dismiss_reason.as_deref(),
            Some("validated caller")
        );
        let (passed, findings) = parse_breaker_findings(
            r#"{"passed":true,"findings":[{"title":"unjustified dismissal","detail":"unsafe","triage":"dismissed"}]}"#,
        );
        assert!(!passed);
        assert_eq!(findings[0].triage, crate::models::FindingTriage::MustFix);
        let (passed, _) = parse_breaker_findings(
            r#"{"passed":true,"findings":[{"title":"old format","detail":"no triage"}]}"#,
        );
        assert!(!passed);
    }

    fn cli_worker(id: &str, cmd: &str, args: Vec<&str>) -> WorkerConfig {
        WorkerConfig {
            id: id.to_string(),
            display_name: id.to_string(),
            role: "Tester".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: Some(WorkerTier::Standard),
            model_family: None,
            verify_cmd: None,
            max_verify_retries: 0,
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
    fn board_summary_keeps_the_conclusion_and_strips_terminal_noise() {
        let output = format!("{}\n\n\x1b[32mConclusion\x1b[0m\nDetails\nNext action\nFourth line\n```rust\nignored\n```", "x".repeat(2000));
        assert_eq!(
            summarize_for_board(&output, None, true),
            "Conclusion\nDetails\nNext action"
        );
        assert!(summarize_output(&output, None, true).starts_with(&"x".repeat(1500)));
        assert_eq!(
            summarize_for_board("setup\nerror: broken\ntrailer", None, false),
            "error: broken"
        );
        let clipped = summarize_for_board(&"한".repeat(300), None, true);
        assert_eq!(clipped.chars().count(), 280);
        assert!(clipped.ends_with('…'));
    }

    #[test]
    fn test_template_substitution() {
        let args = vec![
            "-p".to_string(),
            "Fix {{prompt}} in {{file}} at {{cwd}}".to_string(),
            "{{file}}".to_string(),
        ];
        let out = substitute_cli_args(&args, "bug 42", Some("src/lib.rs"), "/repo");
        assert_eq!(
            out,
            vec!["-p", "Fix bug 42 in src/lib.rs at /repo", "src/lib.rs"]
        );

        let no_file = substitute_cli_args(&args, "hello", None, "/tmp");
        assert_eq!(no_file, vec!["-p", "Fix hello in  at /tmp", ""]);
    }

    #[test]
    fn test_quota_detection() {
        assert!(is_quota_error(Some(429), ""));
        assert!(is_quota_error(Some(200), "error: insufficient_quota"));
        assert!(is_quota_error(None, "Rate_Limit_Exceeded on model"));
        assert!(is_quota_error(
            None,
            "You exceeded your current quota, please check"
        ));
        assert!(is_quota_error(None, "Your credit balance is too low"));
        assert!(is_quota_error(None, "Quota Exceeded for org"));
        assert!(is_quota_error(None, "Rate limit reached"));
        assert!(!is_quota_error(Some(200), "All tests passed cleanly"));
    }

    #[test]
    fn test_fallback_cycle_guard() {
        let mut a = cli_worker("a", "echo", vec!["a"]);
        a.enabled = false;
        a.fallback_worker_id = Some("b".to_string());

        let mut b = cli_worker("b", "echo", vec!["b"]);
        b.enabled = false;
        b.fallback_worker_id = Some("a".to_string());

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![a, b],
            },
            ..Default::default()
        };
        let state = HubState::new(std::env::temp_dir(), 0, cfg);

        let mut visited = HashSet::new();
        let fb = find_fallback_worker(&state, "a", &mut visited);
        assert!(fb.is_none());
        assert!(visited.contains("a"));
        assert!(visited.contains("b"));
    }

    #[tokio::test]
    async fn test_cli_worker_execution_and_quota_fallback() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-cli-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut primary = cli_worker(
            "primary",
            "sh",
            vec!["-c", "echo 'Error: insufficient_quota' >&2; exit 1"],
        );
        primary.fallback_worker_id = Some("backup".to_string());

        let backup = cli_worker("backup", "sh", vec!["-c", "echo \"done:{{prompt}}\""]);

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![primary, backup],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));

        let resp = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "primary".to_string(),
                model_id: None,
                keep_worktree: None,
                task: "check-lib".to_string(),
                related_path: Some("src/lib.rs".to_string()),
                wait_for_result: Some(true),
                requested_by: Some("claude".to_string()),
                verify_cmd: None,
                acceptance_criteria: None,
                ..Default::default()
            },
        )
        .await
        .expect("dispatch_worker should succeed via fallback");

        assert_eq!(resp.status, "done");
        assert_eq!(resp.delegated_to.as_deref(), Some("backup"));
        assert_eq!(resp.summary.as_deref(), Some("done:check-lib"));
        assert_eq!(
            state.workers.get("primary").unwrap().status,
            WorkerStatus::Exhausted
        );
        assert_eq!(
            state.workers.get("backup").unwrap().status,
            WorkerStatus::Standby
        );

        let board = state.board.read().unwrap();
        assert!(board.iter().any(|m| {
            m.metadata
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(|k| k.as_str())
                == Some("worker_delegated")
        }));
        assert!(board
            .iter()
            .any(|m| { m.from_agent == "backup" && m.content.contains("done:check-lib") }));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_mock_openai_sse_streaming_and_429_fallback() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-sse-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let call_count = Arc::new(AtomicUsize::new(0));
        let counter_clone = call_count.clone();

        let app = Router::new().route(
            "/v1/chat/completions",
            post(move || {
                let c = counter_clone.clone();
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            r#"{"error":{"message":"You exceeded your current quota"}}"#,
                        )
                            .into_response()
                    } else {
                        let sse_body = concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Pineburst!\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        );
                        (
                            StatusCode::OK,
                            [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                            sse_body,
                        )
                            .into_response()
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base_url = format!("http://127.0.0.1:{port}/v1");

        let paid = WorkerConfig {
            id: "paid-api".to_string(),
            display_name: "Paid API".to_string(),
            role: "Reviewer".to_string(),
            fruit_icon: Some("peach".to_string()),
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: Some("local-ollama".to_string()),
            tier: Some(WorkerTier::Heavy),
            model_family: Some("openai".to_string()),
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            model_id: None,
            runner: Some(WorkerRunnerConfig::OpenaiCompatible {
                base_url: base_url.clone(),
                model: "gpt-4o".to_string(),
                api_key_env: None,
                system_prompt: Some("Be concise.".to_string()),
            }),
        };
        let local = WorkerConfig {
            id: "local-ollama".to_string(),
            display_name: "Local Ollama".to_string(),
            role: "Fallback".to_string(),
            fruit_icon: Some("lemon".to_string()),
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: Some(WorkerTier::Fast),
            model_family: Some("local".to_string()),
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            model_id: None,
            runner: Some(WorkerRunnerConfig::OpenaiCompatible {
                base_url,
                model: "qwen2.5-coder".to_string(),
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
                workers: vec![paid, local],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));

        let resp = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "paid-api".to_string(),
                model_id: None,
                keep_worktree: None,
                task: "Review code".to_string(),
                related_path: None,
                wait_for_result: Some(true),
                requested_by: Some("codex".to_string()),
                verify_cmd: None,
                acceptance_criteria: None,
                ..Default::default()
            },
        )
        .await
        .expect("dispatch_worker should fall back on 429");

        assert_eq!(resp.status, "done");
        assert_eq!(resp.delegated_to.as_deref(), Some("local-ollama"));
        assert_eq!(resp.summary.as_deref(), Some("Hello Pineburst!"));
        assert_eq!(call_count.load(Ordering::SeqCst), 2);
        assert_eq!(
            state.workers.get("paid-api").unwrap().status,
            WorkerStatus::Exhausted
        );

        let stream_id = resp.stream_run_id.unwrap();
        let stream_run = state.streams.get(&stream_id).unwrap();
        assert_eq!(stream_run.status, StreamStatus::Success);
        assert!(stream_run
            .chunks
            .iter()
            .any(|c| c.line == "Hello Pineburst!"));

        server_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_disabled_worker_and_master_switch_board_alerts() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-dis-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut off_worker = cli_worker("off", "echo", vec!["hi"]);
        off_worker.enabled = false;
        let ready_worker = cli_worker("ready", "echo", vec!["ready"]);

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![off_worker, ready_worker],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));

        let res = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "off".to_string(),
                model_id: None,
                keep_worktree: None,
                task: "run check".to_string(),
                related_path: Some("src/main.rs".to_string()),
                wait_for_result: Some(false),
                requested_by: Some("claude".to_string()),
                verify_cmd: None,
                acceptance_criteria: None,
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(res.status, "disabled");
        assert_eq!(res.available_workers.len(), 1);
        assert_eq!(res.available_workers[0].id, "ready");

        toggle_worker(&state, None, false).unwrap();
        let res_pool_off = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "ready".to_string(),
                model_id: None,
                keep_worktree: None,
                task: "run check".to_string(),
                related_path: None,
                wait_for_result: Some(false),
                requested_by: None,
                verify_cmd: None,
                acceptance_criteria: None,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(res_pool_off.status, "disabled");
        assert!(res_pool_off
            .reason
            .as_deref()
            .unwrap()
            .contains("master switch"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_board_mention_dispatch_and_system_loop_guard() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-mention-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let helper = cli_worker("helper", "sh", vec!["-c", "echo \"ack:{{prompt}}\""]);
        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![helper],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));

        // System message mentioning @helper must NOT dispatch
        let sys_msg = state.post_board_message("system", None, "@helper ignored".to_string(), None);
        dispatch_board_mentions(state.clone(), &sys_msg);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(state.worker_jobs.is_empty());

        // Agent message mentioning @helper MUST dispatch
        let user_msg =
            state.post_board_message("claude", None, "Please @helper run check".to_string(), None);
        dispatch_board_mentions(state.clone(), &user_msg);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            if state
                .board
                .read()
                .unwrap()
                .iter()
                .any(|m| m.from_agent == "helper" && m.content.contains("[done]"))
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                panic!("timed out waiting for @helper board mention execution");
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_git_shortstat() {
        let single = parse_git_shortstat(" 1 file changed, 1 insertion(+)\n", Some(5));
        assert_eq!(single.files_changed, 1);
        assert_eq!(single.insertions, 1);
        assert_eq!(single.deletions, 0);
        assert_eq!(single.total_lines, 1);
        assert!(!single.blast_radius_warning);

        let plural = parse_git_shortstat(
            " 2 files changed, 12 insertions(+), 3 deletions(-)\n",
            Some(10),
        );
        assert_eq!(plural.files_changed, 2);
        assert_eq!(plural.insertions, 12);
        assert_eq!(plural.deletions, 3);
        assert_eq!(plural.total_lines, 15);
        assert!(plural.blast_radius_warning);

        let ins_only = parse_git_shortstat(" 3 files changed, 7 insertions(+)", Some(7));
        assert_eq!(ins_only.files_changed, 3);
        assert_eq!(ins_only.insertions, 7);
        assert_eq!(ins_only.deletions, 0);
        assert_eq!(ins_only.total_lines, 7);
        assert!(!ins_only.blast_radius_warning);

        let del_only = parse_git_shortstat(" 1 file changed, 4 deletions(-)", None);
        assert_eq!(del_only.files_changed, 1);
        assert_eq!(del_only.insertions, 0);
        assert_eq!(del_only.deletions, 4);
        assert_eq!(del_only.total_lines, 4);
        assert!(!del_only.blast_radius_warning);

        let empty = parse_git_shortstat("   \n", Some(5));
        assert_eq!(empty.files_changed, 0);
        assert_eq!(empty.insertions, 0);
        assert_eq!(empty.deletions, 0);
        assert_eq!(empty.total_lines, 0);
        assert!(!empty.blast_radius_warning);
    }

    #[tokio::test]
    async fn test_evidence_gate_self_correction_retry_and_rerun() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-verify-{}", Uuid::new_v4()));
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
        std::fs::write(dir.join("target.txt"), "initial\n").unwrap();
        git_ok(&["add", "target.txt"]);
        git_ok(&["commit", "-m", "init"]);

        // First attempt writes "bad", second attempt (receiving self-correction prompt) writes "good"
        let script = r#"
case "$1" in
  *"Previous attempt failed verification"*)
    printf "line1\nline2\ngood\n" > target.txt
    echo "fixed"
    ;;
  *)
    printf "bad\n" > target.txt
    echo "initial"
    ;;
esac
"#;
        let mut worker = cli_worker("fixer", "sh", vec!["-c", script, "sh", "{{prompt}}"]);
        worker.tier = Some(WorkerTier::Heavy);
        worker.verify_cmd = Some("grep -q '^good$' target.txt".to_string());
        worker.max_verify_retries = 1;
        worker.max_diff_lines = Some(2);

        let cfg = PineburstConfig {
            worker_pool: WorkerPoolConfig {
                enabled: true,
                models: Vec::new(),
                ephemeral: Default::default(),
                default_verify_cmd: None,
                workers: vec![worker],
            },
            ..Default::default()
        };
        let state = Arc::new(HubState::new(dir.clone(), 0, cfg));

        let resp = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "fixer".to_string(),
                model_id: None,
                keep_worktree: None,
                task: "Update target.txt".to_string(),
                related_path: Some("target.txt".to_string()),
                wait_for_result: Some(true),
                requested_by: Some("claude".to_string()),
                verify_cmd: None,
                acceptance_criteria: Some("File must contain 'good'".to_string()),
                ..Default::default()
            },
        )
        .await
        .expect("dispatch_worker should complete");

        assert_eq!(resp.status, "verified");
        assert_eq!(resp.verified, Some(true));
        assert_eq!(resp.verify_attempts, Some(2));
        let diff = resp.diff_stat.expect("diff_stat populated");
        assert_eq!(diff.files_changed, 1);
        assert!(diff.blast_radius_warning);

        let job_id = resp.job_id.clone().unwrap();
        let job = state.worker_jobs.get(&job_id).unwrap().clone();
        assert_eq!(job.status, WorkerJobStatus::Verified);
        assert!(job.verified);
        assert_eq!(job.verify_attempts, 2);
        assert!(job.verify_stream_id.is_some());

        {
            let board = state.board.read().unwrap();
            assert!(board.iter().any(|m| {
                m.from_agent == "fixer"
                    && m.content.contains("Verified ✓")
                    && m.metadata
                        .as_ref()
                        .and_then(|v| v.get("kind"))
                        .and_then(|k| k.as_str())
                        == Some("worker_evidence")
                    && m.metadata
                        .as_ref()
                        .and_then(|v| v.get("verified"))
                        .and_then(|b| b.as_bool())
                        == Some(true)
            }));
        }

        // Manual re-run verify
        let rerun_job = rerun_worker_verify(
            state.clone(),
            "fixer",
            RerunVerifyRequest {
                verify_cmd: Some("grep -q '^good$' target.txt".to_string()),
                worktree_path: None,
                job_id: Some(job_id),
            },
        )
        .await
        .expect("rerun_worker_verify should pass");
        assert_eq!(rerun_job.status, WorkerJobStatus::Verified);
        assert_eq!(rerun_job.verify_attempts, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_lever_hydration_and_run_lever() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-lever-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let state = Arc::new(HubState::new(dir.clone(), 0, PineburstConfig::default()));
        let lever_widget = BurstWidget {
            widget_id: "unit-lever".to_string(),
            scope: BurstScope::Global,
            agent_id: None,
            agent_name: None,
            title: "Unit Lever".to_string(),
            components: vec![
                BurstComponent::Button {
                    id: "run-check".to_string(),
                    label: "Run Check".to_string(),
                    command: "echo lever:{{target}}".to_string(),
                    destructive: false,
                    variant: None,
                    cwd: None,
                },
                BurstComponent::Button {
                    id: "nuke".to_string(),
                    label: "Destroy".to_string(),
                    command: "rm -rf /tmp/never-runs".to_string(),
                    destructive: true,
                    variant: None,
                    cwd: None,
                },
            ],

            kind: BurstWidgetKind::Lever,
            updated_at: Utc::now(),
        };
        state.upsert_burst(lever_widget.clone());
        config::upsert_lever_preset(&state, &lever_widget).unwrap();

        // Reload config and verify HubState::new hydrates the lever widget
        let reloaded_cfg = config::load_config(&dir);
        assert_eq!(reloaded_cfg.levers.len(), 1);
        assert_eq!(reloaded_cfg.levers[0].id, "lever:unit-lever");
        assert_eq!(reloaded_cfg.levers[0].kind, BurstWidgetKind::Lever);

        let fresh_state = Arc::new(HubState::new(dir.clone(), 0, reloaded_cfg));
        let hydrated = fresh_state
            .widgets
            .get("unit-lever")
            .expect("lever widget must hydrate on startup");
        assert_eq!(hydrated.kind, BurstWidgetKind::Lever);
        drop(hydrated);

        let mut inputs = HashMap::new();
        inputs.insert("target".to_string(), serde_json::json!("pineburst"));
        let res = run_lever(
            fresh_state.clone(),
            RunLeverRequest {
                widget_id: "unit-lever".to_string(),
                button_id: "run-check".to_string(),
                inputs: Some(inputs),
                confirmed: None,
                skip_board_post: None,
            },
        )
        .await
        .expect("run_lever should succeed");
        assert!(res.passed);
        assert_eq!(res.exit_code, Some(0));
        assert_eq!(res.stdout.trim(), "lever:pineburst");

        let destructive_err = run_lever(
            fresh_state,
            RunLeverRequest {
                widget_id: "unit-lever".to_string(),
                button_id: "nuke".to_string(),
                inputs: None,
                confirmed: Some(false),
                skip_board_post: None,
            },
        )
        .await
        .unwrap_err();
        assert!(destructive_err.starts_with("CONFIRMATION_REQUIRED:"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_builtin_lever_execution_via_run_lever() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-builtin-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/guide.md"), "# Guide\nOk link.\n").unwrap();

        let state = Arc::new(HubState::new(dir.clone(), 0, PineburstConfig::default()));
        let res = run_lever(
            state.clone(),
            RunLeverRequest {
                widget_id: "lever:doc-lint".to_string(),
                button_id: "run".to_string(),
                inputs: None,
                confirmed: None,
                skip_board_post: None,
            },
        )
        .await
        .expect("builtin doc-lint lever should succeed");
        assert!(res.passed);
        assert_eq!(res.widget_id, "lever:doc-lint");
        assert!(res.stdout.contains("lever:doc-lint"));
        assert!(state.streams.contains_key(&res.run_id));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_board_mentions_preserves_dots_and_strips_trailing_punctuation() {
        let mentions = extract_board_mentions(
            None,
            "Please review @opencode-deepseek-v4.1-flash-high. Also notify @claude-3.5-sonnet!",
        );
        assert_eq!(
            mentions,
            vec![
                "opencode-deepseek-v4.1-flash-high".to_string(),
                "claude-3.5-sonnet".to_string()
            ]
        );
    }

    fn model_view(
        id: &str,
        tier: WorkerTier,
        family: &str,
        enabled: bool,
    ) -> ModelView {
        ModelView {
            preset: ModelPreset {
                id: id.to_string(),
                display_name: id.to_string(),
                runner: WorkerRunnerConfig::Cli {
                    command: "echo".to_string(),
                    args: vec!["model".to_string()],
                    cwd: None,
                },
                default_tier: tier,
                model_family: Some(family.to_string()),
                verify_cmd: Some("cargo test".to_string()),
                max_verify_retries: 2,
                enabled,
            },
            source: ModelSource::Global,
        }
    }

    fn model_worker(id: &str, model_id: &str) -> WorkerConfig {
        WorkerConfig {
            id: id.to_string(),
            display_name: id.to_string(),
            role: "Reviewer".to_string(),
            fruit_icon: None,
            enabled: true,
            auto_worktree: false,
            fallback_worker_id: None,
            tier: None,
            model_family: None,
            verify_cmd: None,
            max_verify_retries: 0,
            max_diff_lines: None,
            model_id: Some(model_id.to_string()),
            runner: None,
        }
    }

    #[test]
    fn model_presets_resolve_runner_tier_and_verify_defaults() {
        let models = vec![model_view("deepseek-high", WorkerTier::Heavy, "deepseek", true)];
        let resolved = resolve_worker_config(&model_worker("reviewer", "deepseek-high"), &models)
            .expect("model worker resolves");
        assert!(matches!(resolved.runner, WorkerRunnerConfig::Cli { .. }));
        assert_eq!(resolved.tier, WorkerTier::Heavy);
        assert_eq!(resolved.model_family.as_deref(), Some("deepseek"));
        assert_eq!(resolved.verify_cmd.as_deref(), Some("cargo test"));
        assert_eq!(resolved.max_verify_retries, 2);
        assert!(resolved.model_enabled);
    }

    #[test]
    fn disabled_model_keeps_profile_but_marks_view_disabled() {
        let models = vec![model_view("deepseek-high", WorkerTier::Fast, "deepseek", false)];
        let cfg = model_worker("reviewer", "deepseek-high");
        let view = build_worker_view(&cfg, &models, true, None).expect("view builds");
        assert_eq!(view.status, WorkerStatus::Disabled);
        assert_eq!(view.model_id.as_deref(), Some("deepseek-high"));
    }

    #[test]
    fn worker_config_rejects_both_model_and_runner_or_neither() {
        let models = vec![model_view("deepseek-high", WorkerTier::Fast, "deepseek", true)];
        let mut both = model_worker("both", "deepseek-high");
        both.runner = Some(WorkerRunnerConfig::Cli {
            command: "echo".to_string(),
            args: Vec::new(),
            cwd: None,
        });
        assert!(resolve_worker_config(&both, &models).is_err());

        let mut neither = model_worker("neither", "deepseek-high");
        neither.model_id = None;
        assert!(resolve_worker_config(&neither, &models).is_err());
    }

    #[test]
    fn workspace_models_override_global_and_duplicate_ids_keep_first() {
        let global = vec![
            model_view("shared", WorkerTier::Fast, "global", true).preset,
            model_view("shared", WorkerTier::Heavy, "duplicate", true).preset,
        ];
        let workspace = vec![model_view("shared", WorkerTier::Heavy, "workspace", true).preset];
        let merged = merge_model_views(global, &workspace);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source, ModelSource::Workspace);
        assert_eq!(merged[0].preset.model_family.as_deref(), Some("workspace"));
        assert_eq!(merged[0].preset.default_tier, WorkerTier::Heavy);
    }

    #[test]
    fn model_crud_persists_workspace_model_and_blocks_referenced_removal() {
        let dir = std::env::temp_dir().join(format!("pineburst-model-crud-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(HubState::new_with_registry_opts(
            dir.clone(),
            0,
            PineburstConfig::default(),
            false,
        ));
        let preset = model_view("deepseek-high", WorkerTier::Standard, "deepseek", true).preset;

        let saved = save_model(&state, ModelScope::Workspace, &preset).expect("save model");
        assert_eq!(saved.source, ModelSource::Workspace);
        assert!(list_models(&state)
            .iter()
            .any(|model| model.preset.id == "deepseek-high"));

        register_worker(&state, model_worker("reviewer", "deepseek-high")).expect("register");
        let err = remove_model(&state, ModelScope::Workspace, "deepseek-high")
            .expect_err("referenced model removal is rejected");
        assert!(err.contains("reviewer"));

        assert!(remove_worker(&state, "reviewer").unwrap());
        assert!(remove_model(&state, ModelScope::Workspace, "deepseek-high").unwrap());
        assert!(!list_models(&state)
            .iter()
            .any(|model| model.preset.id == "deepseek-high"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn echo_runner() -> WorkerRunnerConfig {
        if cfg!(windows) {
            WorkerRunnerConfig::Cli {
                command: "cmd".to_string(),
                args: vec![
                    "/C".to_string(),
                    "echo".to_string(),
                    "{{prompt}}".to_string(),
                ],
                cwd: None,
            }
        } else {
            WorkerRunnerConfig::Cli {
                command: "sh".to_string(),
                args: vec![
                    "-c".to_string(),
                    "echo".to_string(),
                    "{{prompt}}".to_string(),
                ],
                cwd: None,
            }
        }
    }

    fn ephemeral_state(label: &str, max_instances: usize) -> (Arc<HubState>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pineburst-ephemeral-{label}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.models = vec![ModelPreset {
            id: "fast-echo".to_string(),
            display_name: "Fast Echo".to_string(),
            runner: echo_runner(),
            default_tier: WorkerTier::Fast,
            model_family: Some("local".to_string()),
            verify_cmd: None,
            max_verify_retries: 0,
            enabled: true,
        }];
        cfg.worker_pool.ephemeral.max_instances = max_instances;
        let state = Arc::new(HubState::new_with_registry_opts(dir.clone(), 0, cfg, false));
        (state, dir)
    }

    #[tokio::test]
    async fn model_dispatch_creates_and_cleans_ephemeral_instance() {
        let (state, dir) = ephemeral_state("dispatch", 4);
        let response = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "auto".to_string(),
                model_id: Some("fast-echo".to_string()),
                task: "hello".to_string(),
                wait_for_result: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("model dispatch succeeds");

        assert!(response.ephemeral);
        assert_eq!(response.model_id.as_deref(), Some("fast-echo"));
        assert!(response.worker_id.starts_with("ephemeral:fast-echo:"));
        let worker = state
            .workers
            .get(&response.worker_id)
            .expect("instance stays for TTL")
            .value()
            .clone();
        assert_eq!(worker.origin, WorkerOrigin::Ephemeral);
        assert!(worker.expires_at.is_some());

        assert!(cleanup_ephemeral_instance(state.clone(), &response.worker_id, true)
            .await
            .unwrap());
        assert!(state.workers.get(&response.worker_id).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn ephemeral_instance_limit_is_enforced() {
        let (state, dir) = ephemeral_state("limit", 0);
        let err = dispatch_worker(
            state.clone(),
            DispatchWorkerRequest {
                worker_id: "auto".to_string(),
                model_id: Some("fast-echo".to_string()),
                task: "hello".to_string(),
                ..Default::default()
            },
        )
        .await
        .expect_err("limit rejects dispatch");
        assert!(err.contains("limit"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn expired_idle_instance_is_swept() {
        let (state, dir) = ephemeral_state("sweep", 4);
        let worker = create_ephemeral_worker(&state, "fast-echo", false, false).unwrap();
        state
            .workers
            .get_mut(&worker.id)
            .unwrap()
            .expires_at = Some(Utc::now() - chrono::Duration::seconds(5));
        sweep_ephemeral_workers(state.clone()).await;
        assert!(state.workers.get(&worker.id).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn configured_selector_ignores_ephemeral_instances() {
        let (state, dir) = ephemeral_state("selector", 4);
        let worker = create_ephemeral_worker(&state, "fast-echo", false, false).unwrap();
        let err = resolve_target_worker(&state, "auto", "task").unwrap_err();
        assert!(err.contains("No configured workers"));
        assert!(state.workers.contains_key(&worker.id));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn model_ids_race_requires_a_verify_command() {
        let (state, dir) = ephemeral_state("race-verify", 4);
        let err = dispatch_race(
            state,
            RaceDispatchRequest {
                goal: "race".to_string(),
                worker_ids: Vec::new(),
                model_ids: vec!["fast-echo".to_string()],
                keep_worktree: None,
                related_path: None,
                verify_cmd: None,
                run_adversarial: Some(false),
                wait_for_result: Some(true),
                force_worktree: None,
            },
        )
        .await
        .expect_err("missing verify command is rejected");
        assert!(err.contains("verify_cmd"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn race_rejects_worker_ids_and_model_ids_together() {
        let (state, dir) = ephemeral_state("race-both", 4);
        let err = dispatch_race(
            state,
            RaceDispatchRequest {
                goal: "race".to_string(),
                worker_ids: vec!["one".to_string()],
                model_ids: vec!["fast-echo".to_string()],
                keep_worktree: None,
                related_path: None,
                verify_cmd: Some("true".to_string()),
                run_adversarial: Some(false),
                wait_for_result: Some(true),
                force_worktree: None,
            },
        )
        .await
        .expect_err("both selectors are rejected");
        assert!(err.contains("not both"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resolve_target_worker_supports_auto_tier_and_role_selectors() {
        let mut cfg = PineburstConfig::default();
        let mut fast_w = cli_worker("local-fast", "echo", vec!["ok"]);
        fast_w.tier = Some(WorkerTier::Fast);
        fast_w.model_family = Some("local".to_string());
        let mut rev_w = cli_worker("codex-reviewer", "echo", vec!["BATTLE_TESTED"]);
        rev_w.role = "Code Reviewer".to_string();
        rev_w.tier = Some(WorkerTier::Standard);
        rev_w.model_family = Some("openai".to_string());
        let mut heavy_w = cli_worker("claude-heavy", "echo", vec!["ok"]);
        heavy_w.tier = Some(WorkerTier::Heavy);
        heavy_w.model_family = Some("anthropic".to_string());
        cfg.worker_pool.workers = vec![heavy_w, rev_w, fast_w];

        let state = HubState::new_with_registry_opts(PathBuf::from("/tmp"), 0, cfg, false);

        // Automatic dispatch stays on standard; retries never downgrade to fast
        let picked_standard =
            resolve_target_worker(&state, "auto", "Fix lint and format typos").unwrap();
        assert_eq!(picked_standard.id, "codex-reviewer");

        // Explicit role selector picks reviewer
        let picked_rev = resolve_target_worker(&state, "reviewer", "Audit diff").unwrap();
        assert_eq!(picked_rev.id, "codex-reviewer");

        // Cross-family breaker forbids same model family
        let breaker = select_breaker_worker(&state, "claude-heavy", "anthropic", None).unwrap();
        assert_eq!(breaker.id, "codex-reviewer");
        assert_ne!(breaker.model_family.as_deref(), Some("anthropic"));
    }

    #[tokio::test]
    async fn adversarial_gate_and_race_dispatch_end_to_end() {
        let dir = std::env::temp_dir().join(format!("pineburst-race-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hello.txt"), "initial\n").unwrap();

        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
            vec!["add", "hello.txt"],
            vec!["commit", "-m", "base"],
        ] {
            assert!(std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success());
        }
        let mut cfg = PineburstConfig::default();
        cfg.adversarial_gate.min_diff_lines_to_trigger = 0;
        let mut w1 = cli_worker("builder-a", "echo", vec!["implemented A"]);
        w1.model_family = Some("anthropic".to_string());
        w1.tier = Some(WorkerTier::Standard);
        let mut w2 = cli_worker("codex-reviewer", "echo", vec!["BATTLE_TESTED"]);
        w2.model_family = Some("openai".to_string());
        w2.tier = Some(WorkerTier::Fast);
        cfg.worker_pool.workers = vec![w1, w2];

        let state = Arc::new(HubState::new_with_registry_opts(dir.clone(), 0, cfg, false));

        // Adversarial gate with force=true spawns cross-family breaker and awards Battle-Tested ✓
        let adv = run_adversarial_gate(
            state.clone(),
            AdversarialVerifyRequest {
                worktree_path: dir.to_string_lossy().to_string(),
                builder_worker_id: Some("builder-a".to_string()),
                breaker_worker_id: None,
                job_id: None,
                max_rounds: Some(1),
                force: Some(true),
            },
        )
        .await
        .expect("adversarial gate succeeds");
        assert!(adv.survived);
        assert_eq!(adv.status, "battle_tested");
        assert_eq!(adv.breaker_worker_id.as_deref(), Some("codex-reviewer"));

        // Best-of-N Race dispatches both diverse workers and produces scored candidates
        let race = dispatch_race(
            state.clone(),
            RaceDispatchRequest {
                goal: "Prototype v2 feature".to_string(),
                worker_ids: vec![],
                model_ids: Vec::new(),
                keep_worktree: None,
                related_path: Some("hello.txt".to_string()),
                verify_cmd: Some("true".into()),
                run_adversarial: Some(false),
                wait_for_result: Some(true),
                force_worktree: None,
            },
        )
        .await
        .expect("race succeeds");
        assert_eq!(race.status, RaceSessionStatus::Completed);
        assert_eq!(race.candidates.len(), 2);

        let selected = select_race_winner(
            state.clone(),
            &race.race_id,
            RaceSelectWinnerRequest {
                absorb_from_losers: None,
                loser_notes: None,
                worker_id: race.candidates[0].worker_id.clone(),
                reason: Some("cleaner minimal diff".to_string()),
                cleanup_losers: Some(false),
                land_winner: Some(false),
                land_mode: None,
                commit_message: None,
            },
        )
        .await
        .expect("winner selected");
        assert_eq!(selected.status, RaceSessionStatus::WinnerSelected);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn board_mention_dispatch_failure_posts_system_feedback() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-disp-fail-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut cfg = PineburstConfig::default();
        cfg.worker_pool.enabled = false;
        let state = Arc::new(HubState::new_with_registry_opts(dir.clone(), 0, cfg, false));

        let msg =
            state.post_board_message("user", None, "@auto please run check".to_string(), None);
        dispatch_board_mentions(state.clone(), &msg);

        let mut found = None;
        for _ in 0..40 {
            let board = state.read_board_messages(None, None, false);
            if let Some(m) = board.into_iter().find(|m| {
                m.metadata
                    .as_ref()
                    .and_then(|v| v.get("kind"))
                    .and_then(|v| v.as_str())
                    == Some("worker_dispatch_failed")
            }) {
                found = Some(m);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let card = found.expect("expected worker_dispatch_failed system card on board");
        assert_eq!(card.from_agent, "system");
        assert!(card.to_agent.is_none());
        assert!(card.content.contains("Failed to dispatch @auto"));
        assert_eq!(
            card.metadata.as_ref().unwrap()["source_message_id"],
            serde_json::json!(msg.id)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_lever_auto_posts_lever_result_card() {
        let dir = std::env::temp_dir().join(format!("pineburst-wp-lever-board-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/guide.md"), "# Guide\n").unwrap();

        let state = Arc::new(HubState::new_with_registry_opts(
            dir.clone(),
            0,
            PineburstConfig::default(),
            false,
        ));

        let res = run_lever(
            state.clone(),
            RunLeverRequest {
                widget_id: "lever:doc-lint".to_string(),
                button_id: "run".to_string(),
                inputs: None,
                confirmed: None,
                skip_board_post: None,
            },
        )
        .await
        .expect("run_lever should succeed");
        assert!(res.passed);

        let board = state.read_board_messages(None, None, false);
        let card = board
            .iter()
            .find(|m| {
                m.metadata
                    .as_ref()
                    .and_then(|v| v.get("kind"))
                    .and_then(|v| v.as_str())
                    == Some("lever_result")
            })
            .expect("lever_result card should be posted to board");
        assert_eq!(card.from_agent, "system");
        assert!(card.content.contains("[pass] Lever lever:doc-lint"));
        assert_eq!(
            card.metadata.as_ref().unwrap()["run_id"],
            serde_json::json!(res.run_id)
        );
        assert_eq!(
            card.metadata.as_ref().unwrap()["passed"],
            serde_json::json!(true)
        );

        // skip_board_post: Some(true) suppresses auto board post
        let count_before = state.read_board_messages(None, None, false).len();
        let _ = run_lever(
            state.clone(),
            RunLeverRequest {
                widget_id: "lever:doc-lint".to_string(),
                button_id: "run".to_string(),
                inputs: None,
                confirmed: None,
                skip_board_post: Some(true),
            },
        )
        .await
        .expect("run_lever with skip_board_post should succeed");
        assert_eq!(
            state.read_board_messages(None, None, false).len(),
            count_before
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
